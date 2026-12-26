//! Procesos de usuario.

use crate::arch::interrupts::TrapFrame;
use crate::fs;
use crate::memory::user::AddressSpace;
use crate::object::{self, HandleTable};
use crate::pe::Image;
use crate::println;
use crate::scheduler::{self, ThreadId, UserEntry};
use crate::sync::Mutex;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Peb, ProcessParameters, Status, Teb, UnicodeString, memory};
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub struct Process {
    pub name: String,
    /// Tabla de páginas, para el planificador, que no puede tomar un `Mutex`.
    pub root: u64,
    pub space: Mutex<AddressSpace>,
    pub handles: Mutex<HandleTable>,
    /// Inicio de la reserva de la pila.
    stack_region: u64,
    finished: AtomicBool,
    exit_status: AtomicU32,
}

impl Process {
    pub fn new(name: &str, space: AddressSpace, stack_region: u64) -> Arc<Self> {
        Arc::new(Self {
            name: name.into(),
            root: space.root(),
            space: Mutex::new(space),
            handles: Mutex::new(HandleTable::with_console()),
            stack_region,
            finished: AtomicBool::new(false),
            exit_status: AtomicU32::new(0),
        })
    }

    pub fn start(self: &Arc<Self>, entry: UserEntry) -> Result<ThreadId, Status> {
        scheduler::spawn_user(self.clone(), entry).map_err(|_| Status::NO_MEMORY)
    }

    /// Marca el proceso como terminado y cierra lo que tuviera abierto. Su hilo
    /// debe acabar a continuación.
    pub fn finish(&self, status: Status) {
        self.exit_status.store(status.0, Ordering::Relaxed);
        self.finished.store(true, Ordering::Relaxed);
        self.handles.lock().close_all();
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    pub fn exit_status(&self) -> Status {
        Status(self.exit_status.load(Ordering::Relaxed))
    }
}

/// Espera a que acabe un proceso y devuelve su código de salida.
pub fn wait(process: Arc<Process>, thread: ThreadId) -> Status {
    scheduler::join(thread);
    process.exit_status()
}

/// Termina el proceso actual por un error de su código.
pub fn crash(status: Status, address: Option<u64>, frame: &TrapFrame) -> ! {
    {
        let process = scheduler::current_process().expect("un hilo de usuario tiene proceso");
        // Con la página presente (bit 0) el fallo es de permisos.
        let overflow = status == Status::ACCESS_VIOLATION
            && frame.error & 1 == 0
            && address.is_some_and(|a| {
                process.space.lock().region_of(a) == Some(process.stack_region)
                    && a < frame.rsp + 4096
            });
        let status = if overflow {
            Status::STACK_OVERFLOW
        } else {
            status
        };
        println!(
            "{}: error {:#x} en {:#x}",
            process.name, status.0, frame.rip
        );
        if let Some(address) = address {
            println!("  al acceder a {address:#x}");
        }
        process.finish(status);
    }
    scheduler::exit()
}

const SYSTEM_DLL: &str = r"C:\Windows\System32\ntdll.dll";
/// Tamaño de la zona con el PEB, el TEB, los parámetros y sus textos.
const ENVIRONMENT_SIZE: u64 = 0x1_0000;
const TEB_OFFSET: u64 = 0x1000;
const PARAMETERS_OFFSET: u64 = 0x3000;
const TEXTS_OFFSET: u64 = 0x4000;
const MAX_PATH_BYTES: u16 = 520;
/// Páginas sin memoria al final de la pila, para detectar que se desborda.
const STACK_GUARD: u64 = 0x1000;
const STACK_SIZES: core::ops::RangeInclusive<u64> = 0x1_0000..=0x80_0000;

/// Crea un proceso a partir de un `.exe` y espera a que termine.
pub fn run(path: &str, arguments: &str) -> Result<Status, Status> {
    let (process, thread) = create(path, arguments)?;
    Ok(wait(process, thread))
}

/// Como en NT, el núcleo solo mapea el programa y `ntdll`; esta carga lo demás.
pub fn create(path: &str, arguments: &str) -> Result<(Arc<Process>, ThreadId), Status> {
    let program = Image::parse(&fs::read_file(path)?)?;
    let library = Image::parse(&fs::read_file(SYSTEM_DLL)?)?;
    let start = library.find_export("LdrInitializeThunk")?;
    let stack_size = program
        .stack_size
        .clamp(*STACK_SIZES.start(), *STACK_SIZES.end());

    let mut space = AddressSpace::new()?;
    let program = program.map(&mut space)?;
    let library = library.map(&mut space)?;

    let (stack, stack_size) = space.reserve(None, stack_size)?;
    let stack_top = stack + stack_size;
    let stack_limit = stack + STACK_GUARD;
    space.commit(stack_limit, stack_size - STACK_GUARD, memory::READ_WRITE)?;

    let (environment, _) = space.reserve(None, ENVIRONMENT_SIZE)?;
    space.commit(environment, ENVIRONMENT_SIZE, memory::READ_WRITE)?;
    let peb_at = environment;
    let teb_at = environment + TEB_OFFSET;
    let parameters_at = environment + PARAMETERS_OFFSET;

    let mut next_text = environment + TEXTS_OFFSET;
    let mut add_text = |text: &str, reserved: u16| -> Result<UnicodeString, Status> {
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let maximum = (bytes.len() + 2).max(reserved as usize);
        if next_text + maximum as u64 > environment + ENVIRONMENT_SIZE {
            return Err(Status::INVALID_PARAMETER);
        }
        // El nulo final ya está: la memoria nueva viene a cero.
        space.write(next_text, &bytes)?;
        let string = UnicodeString {
            length: bytes.len() as u16,
            maximum_length: maximum as u16,
            buffer: next_text as *mut u16,
        };
        next_text = (next_text + maximum as u64).next_multiple_of(8);
        Ok(string)
    };
    let command_line = if arguments.is_empty() {
        alloc::format!("\"{path}\"")
    } else {
        alloc::format!("\"{path}\" {arguments}")
    };
    let mut parameters = ProcessParameters {
        maximum_length: size_of::<ProcessParameters>() as u32,
        length: size_of::<ProcessParameters>() as u32,
        flags: 1, // las direcciones ya son absolutas
        debug_flags: 0,
        console: 0,
        console_flags: 0,
        standard_input: object::STANDARD_INPUT,
        standard_output: object::STANDARD_OUTPUT,
        standard_error: object::STANDARD_ERROR,
        current_directory: add_text(r"C:\", MAX_PATH_BYTES)?,
        current_directory_handle: 0,
        dll_path: add_text(r"C:\Windows\System32", 0)?,
        image_path: add_text(path, 0)?,
        command_line: add_text(&command_line, 0)?,
        environment: core::ptr::null_mut(),
    };
    // Cada variable acaba en nulo, y la lista, en otro más.
    let variables = "PATH=C:\\Windows\\System32\0SystemRoot=C:\\Windows\0";
    parameters.environment = add_text(variables, 0)?.buffer;
    space.write_value(parameters_at, &parameters)?;
    space.write_value(
        peb_at,
        &Peb {
            flags: 0,
            mutant: u64::MAX,
            image_base: program.base,
            loader_data: 0,
            parameters: parameters_at as *mut ProcessParameters,
            sub_system_data: 0,
            process_heap: 0,
        },
    )?;

    static NEXT_ID: AtomicU32 = AtomicU32::new(1);
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed) as u64 * 8;
    space.write_value(
        teb_at,
        &Teb {
            exception_list: 0,
            stack_base: stack_top,
            stack_limit,
            reserved0: [0; 3],
            self_pointer: teb_at,
            environment: 0,
            process_id: id,
            thread_id: id + 4,
            rpc_handle: 0,
            tls_pointer: 0,
            peb: peb_at,
            last_error: 0,
        },
    )?;

    let name = path.rsplit('\\').next().unwrap_or(path);
    let process = Process::new(name, space, stack);
    let thread = process.start(UserEntry {
        rip: library.base + start,
        // Como tras un `call`: con sitio para la vuelta y los 32 bytes del convenio.
        rsp: stack_top - 0x28,
        rcx: program.entry,
        rdx: peb_at,
        teb: teb_at,
    })?;
    Ok((process, thread))
}
