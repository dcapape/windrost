use crate::environment;
use crate::native::*;
use crate::processes::ask_process;
use crate::system::processor_mask;
use crate::text::{copy_text, pointer, to_wide, units, wide};
use crate::thread::teb;
use crate::{Bool, FALSE, TRUE, check, error, fail, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    self, CURRENT_PROCESS, NewProcess, ProcessBasicInformation, Status, UnicodeString,
};
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

#[unsafe(no_mangle)]
pub extern "system" fn ExitProcess(code: u32) -> ! {
    // SAFETY: no tiene requisitos.
    unsafe { RtlExitUserProcess(code) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcess() -> u64 {
    CURRENT_PROCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn TerminateProcess(process: u64, code: u32) -> Bool {
    if process == 0 {
        return fail(error::INVALID_HANDLE);
    }
    // SAFETY: si el identificador no es válido, el núcleo lo rechaza.
    check(unsafe { NtTerminateProcess(process, code) })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcessId() -> u32 {
    // SAFETY: el bloque de entorno siempre es válido.
    unsafe { (*teb()).process_id as u32 }
}

fn information(process: u64) -> Result<ProcessBasicInformation, Status> {
    let mut information = ProcessBasicInformation::default();
    let size = size_of::<ProcessBasicInformation>() as u32;
    let buffer = (&raw mut information).cast();
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe { NtQueryInformationProcess(process, 0, buffer, size, ptr::null_mut()) }.ok()?;
    Ok(information)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExitCodeProcess(process: u64, code: *mut u32) -> Bool {
    let information = information(process);
    finish(information.map(|found| unsafe { *code = found.exit_status as u32 }))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessId(process: u64) -> u32 {
    match information(process) {
        Ok(found) => found.process_id as u32,
        Err(status) => check(status) as u32,
    }
}

static ERROR_MODE: AtomicU32 = AtomicU32::new(0);

/// Un error siempre termina el proceso sin preguntar, así que solo se recuerda.
#[unsafe(no_mangle)]
pub extern "system" fn SetErrorMode(mode: u32) -> u32 {
    ERROR_MODE.swap(mode, Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetErrorMode() -> u32 {
    ERROR_MODE.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadErrorMode() -> u32 {
    GetErrorMode()
}

/// Las clases de prioridad de Win32, que sirven también para `CreateProcessW`, y las del
/// núcleo.
const PRIORITY_CLASSES: [(u32, u8); 6] = [
    (0x20, nt::priority::NORMAL),
    (0x40, nt::priority::IDLE),
    (0x80, nt::priority::HIGH),
    (0x100, nt::priority::REAL_TIME),
    (0x4000, nt::priority::BELOW_NORMAL),
    (0x8000, nt::priority::ABOVE_NORMAL),
];

#[unsafe(no_mangle)]
pub extern "system" fn GetPriorityClass(process: u64) -> u32 {
    match ask_process::<[u8; 2]>(process, nt::process::PRIORITY_CLASS) {
        Ok([_, class]) => {
            let found = PRIORITY_CLASSES.iter().find(|(_, native)| *native == class);
            found.map_or(0, |&(own, _)| own)
        }
        Err(status) => check(status) as u32,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetPriorityClass(process: u64, class: u32) -> Bool {
    /// `PROCESS_MODE_BACKGROUND_BEGIN` y `END`: cambian también el orden en el disco, que
    /// aquí es el de llegada.
    const BACKGROUND: [u32; 2] = [0x10_0000, 0x20_0000];
    if BACKGROUND.contains(&class) {
        return TRUE;
    }
    let Some(&(_, native)) = PRIORITY_CLASSES.iter().find(|(own, _)| *own == class) else {
        return fail(error::INVALID_PARAMETER);
    };
    let (class, asked) = (nt::process::PRIORITY_CLASS, [0, native]);
    // SAFETY: el puntero es válido durante la llamada.
    check(unsafe { NtSetInformationProcess(process, class, asked.as_ptr(), 2) })
}

/// Se acepta, pero no hay modo de ahorro ni otras cosas que cambiar.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessInformation(_process: u64, _: u32, _: u64, _size: u32) -> Bool {
    TRUE
}

/// Ninguno se lleva el sistema por delante al terminar.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsProcessCritical(_process: u64, critical: *mut Bool) -> Bool {
    unsafe { *critical = FALSE };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessAffinityMask(
    process: u64,
    process_mask: *mut u64,
    system_mask: *mut u64,
) -> Bool {
    let found = ask_process::<ProcessBasicInformation>(process, nt::process::BASIC);
    finish(found.map(|found| {
        // SAFETY: lo garantiza quien llama.
        unsafe { (*process_mask, *system_mask) = (found.affinity, processor_mask()) }
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessAffinityMask(process: u64, mask: u64) -> Bool {
    let (class, size) = (nt::process::AFFINITY, size_of::<u64>() as u32);
    // SAFETY: el puntero es válido durante la llamada.
    check(unsafe { NtSetInformationProcess(process, class, (&raw const mask).cast(), size) })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCommandLineW() -> *const u16 {
    // SAFETY: el núcleo la termina en nulo.
    unsafe { (*parameters()).command_line.buffer }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCommandLineA() -> *const u8 {
    static CONVERTED: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());
    if CONVERTED.load(Ordering::Acquire).is_null() {
        // SAFETY: igual que arriba.
        let text = units(unsafe { &(*parameters()).command_line });
        let mut text = String::from_utf16_lossy(text).into_bytes();
        text.push(0);
        // Si dos hilos coinciden, vale la de cualquiera.
        CONVERTED.store(text.leak().as_mut_ptr(), Ordering::Release);
    }
    CONVERTED.load(Ordering::Acquire)
}

/// `STARTUPINFO`; las versiones `A` y `W` solo cambian el tipo de los punteros.
#[repr(C)]
pub struct StartupInfo {
    size: u32,
    texts: [u64; 3],
    window: [u32; 7],
    flags: u32,
    show: [u16; 2],
    reserved: u64,
    standard: [u64; 3],
}

const _: () = assert!(size_of::<StartupInfo>() == 104);

unsafe fn startup_info(target: *mut StartupInfo) {
    unsafe {
        *target = StartupInfo {
            size: size_of::<StartupInfo>() as u32,
            texts: [0; 3],
            window: [0; 7],
            flags: 0,
            show: [0; 2],
            reserved: 0,
            standard: [0; 3],
        };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStartupInfoW(target: *mut StartupInfo) {
    unsafe { startup_info(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStartupInfoA(target: *mut StartupInfo) {
    unsafe { startup_info(target) }
}

/// `PROCESS_INFORMATION`.
#[repr(C)]
pub struct ProcessInformation {
    process: u64,
    thread: u64,
    process_id: u32,
    thread_id: u32,
}

const SEPARATOR: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;

fn is_file(path: &[u16]) -> bool {
    const DIRECTORY: u32 = 0x10;
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    // SAFETY: la ruta acaba en nulo.
    let attributes = unsafe { crate::file::GetFileAttributesW(path.as_ptr()) };
    attributes != u32::MAX && attributes & DIRECTORY == 0
}

fn full(path: &[u16]) -> Vec<u16> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut buffer = alloc::vec![0; path.len() + 600];
    // SAFETY: el tamaño es el de la zona.
    let length = unsafe {
        crate::file::GetFullPathNameW(
            path.as_ptr(),
            buffer.len() as u32,
            buffer.as_mut_ptr(),
            ptr::null_mut(),
        )
    };
    buffer.truncate(length as usize);
    buffer
}

fn has_folder(name: &[u16]) -> bool {
    name.iter()
        .any(|&c| c == SEPARATOR || c == b'/' as u16 || c == b':' as u16)
}

/// Busca un archivo donde lo haría Windows: junto al programa, en la carpeta actual,
/// en las del sistema y en las de `PATH`.
fn search(folders: Option<&[u16]>, name: &[u16], extension: &[u16]) -> Option<Vec<u16>> {
    let file_name = name
        .rsplit(|&c| c == SEPARATOR || c == b'/' as u16)
        .next()?;
    let mut name = name.to_vec();
    if !file_name.contains(&DOT) {
        name.extend(extension);
    }
    if has_folder(&name) {
        return is_file(&name).then(|| full(&name));
    }
    let mut candidates: Vec<Vec<u16>> = Vec::new();
    match folders {
        Some(folders) => {
            candidates.extend(folders.split(|&c| c == b';' as u16).map(<[u16]>::to_vec))
        }
        None => {
            // SAFETY: el núcleo rellena los parámetros.
            let program = units(unsafe { &(*parameters()).image_path });
            let end = program.iter().rposition(|&c| c == SEPARATOR).unwrap_or(0);
            candidates.push(program[..end].to_vec());
            candidates.push([DOT].to_vec());
            for folder in ["C:\\Windows\\System32", "C:\\Windows"] {
                candidates.push(folder.encode_utf16().collect());
            }
            if let Some(path) = environment::find(&"PATH".encode_utf16().collect::<Vec<_>>()) {
                candidates.extend(path.split(|&c| c == b';' as u16).map(<[u16]>::to_vec));
            }
        }
    }
    candidates
        .into_iter()
        .filter(|c| !c.is_empty())
        .find_map(|mut candidate| {
            if candidate.last() != Some(&SEPARATOR) {
                candidate.push(SEPARATOR);
            }
            candidate.extend(&name);
            is_file(&candidate).then(|| full(&candidate))
        })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SearchPathW(
    folders: *const u16,
    name: *const u16,
    extension: *const u16,
    size: u32,
    buffer: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    let folders = (!folders.is_null()).then(|| unsafe { wide(folders) });
    let Some(found) = search(folders, unsafe { wide(name) }, unsafe { wide(extension) }) else {
        return fail(error::FILE_NOT_FOUND) as u32;
    };
    let length = unsafe { copy_text(&found, buffer, size) };
    if !file_part.is_null() && length < size {
        let name = found
            .iter()
            .rposition(|&c| c == SEPARATOR)
            .map_or(0, |i| i + 1);
        unsafe { *file_part = buffer.add(name) };
    }
    length
}

/// Encuentra el programa de una línea de órdenes.
fn program_of(line: &[u16]) -> Option<Vec<u16>> {
    const QUOTE: u16 = b'"' as u16;
    let extension: Vec<u16> = ".exe".encode_utf16().collect();
    let line = &line[line.iter().take_while(|&&c| c == 32 || c == 9).count()..];
    if let Some(rest) = line.strip_prefix(&[QUOTE]) {
        let end = rest.iter().position(|&c| c == QUOTE).unwrap_or(rest.len());
        return search(None, &rest[..end], &extension);
    }
    // Sin comillas, el nombre puede llevar espacios: se prueba cada corte.
    let is_space = |c: u16| c == 32 || c == 9;
    let mut cuts = (1..=line.len()).filter(|&i| i == line.len() || is_space(line[i]));
    cuts.find_map(|end| search(None, &line[..end], &extension))
}

fn string(text: &[u16]) -> UnicodeString {
    UnicodeString {
        length: text.len() as u16 * 2,
        maximum_length: text.len() as u16 * 2,
        buffer: text.as_ptr().cast_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessW(
    program: *const u16,
    line: *const u16,
    _process_security: u64,
    _thread_security: u64,
    inherit: Bool,
    flags: u32,
    variables: *const u16,
    directory: *const u16,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    const SUSPENDED: u32 = 0x4;
    const UNICODE_ENVIRONMENT: u32 = 0x400;
    const USE_STANDARD: u32 = 0x100;
    const NEW_GROUP: u32 = 0x200;
    /// `DETACHED_PROCESS` y `CREATE_NO_WINDOW`: el proceso se queda sin consola.
    const NO_CONSOLE: u32 = 0x8 | 0x0800_0000;
    const NEW_CONSOLE: u32 = 0x10;
    let line = unsafe { wide(line) };
    let path = if program.is_null() {
        program_of(line)
    } else {
        // Aquí no se busca en ningún sitio ni se añade la extensión.
        let program = unsafe { wide(program) };
        is_file(program).then(|| full(program))
    };
    let Some(path) = path else {
        return fail(error::FILE_NOT_FOUND);
    };
    let line = if line.is_empty() {
        [&[34], &path[..], &[34]].concat()
    } else {
        line.to_vec()
    };
    if line.len() > 32767 {
        return fail(error::INVALID_PARAMETER);
    }
    let environment = if variables.is_null() {
        environment::block()
    } else if flags & UNICODE_ENVIRONMENT != 0 {
        unsafe { environment::copy(variables) }
    } else {
        let mut next = variables.cast::<u8>();
        let mut block = Vec::new();
        loop {
            let variable = unsafe { to_wide(next) };
            block.extend(&variable);
            if variable.len() <= 1 {
                break block;
            }
            next = unsafe { next.add(crate::text::lstrlenA(next) as usize + 1) };
        }
    };
    let directory = if directory.is_null() {
        full(&[DOT])
    } else {
        full(unsafe { wide(directory) })
    };
    let attributes = {
        let path: Vec<u16> = directory.iter().copied().chain([0]).collect();
        unsafe { crate::file::GetFileAttributesW(path.as_ptr()) }
    };
    if attributes == u32::MAX || attributes & 0x10 == 0 {
        return fail(error::DIRECTORY);
    }
    let mut directory = directory;
    if directory.last() != Some(&SEPARATOR) {
        directory.push(SEPARATOR);
    }

    let own = unsafe { &*parameters() };
    let standard = match unsafe { startup.as_ref() } {
        Some(startup) if startup.flags & USE_STANDARD != 0 => startup.standard,
        _ => [own.standard_input, own.standard_output, own.standard_error],
    };
    let mut request = NewProcess {
        image_path: string(&path),
        command_line: string(&line),
        current_directory: string(&directory),
        environment: environment.as_ptr(),
        environment_length: environment.len() as u64,
        standard,
        inherit: (inherit != FALSE) as u32,
        suspended: (flags & SUSPENDED != 0) as u32,
        flags: if flags & NEW_GROUP != 0 {
            NewProcess::NEW_GROUP
        } else {
            0
        } | if flags & NO_CONSOLE != 0 {
            NewProcess::NO_CONSOLE
        } else if flags & NEW_CONSOLE != 0 {
            NewProcess::NEW_CONSOLE
        } else {
            0
        } | {
            let class = PRIORITY_CLASSES.iter().find(|(own, _)| flags & own != 0);
            class.map_or(0, |&(_, native)| (native as u64) << NewProcess::PRIORITY)
        },
        process: 0,
        thread: 0,
        process_id: 0,
        thread_id: 0,
        console: 0,
    };
    if check(unsafe { NtCreateProcessFromRequest(&mut request) }) == FALSE {
        return FALSE;
    }
    unsafe {
        *result = ProcessInformation {
            process: request.process,
            thread: request.thread,
            process_id: request.process_id as u32,
            thread_id: request.thread_id as u32,
        }
    };
    if request.console != 0 {
        show_console(request.console as u32);
    }
    TRUE
}

/// Abre la ventana de una consola nueva. Si no se puede, el programa sigue sin que se le vea.
pub fn show_console(console: u32) {
    let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
    let line = units(&alloc::format!("consola.exe {console}"));
    let path = units(r"C:\Windows\System32\consola.exe");
    let folder = units(r"C:\Windows\System32\");
    let environment = environment::block();
    let mut request = NewProcess {
        image_path: string(&path),
        command_line: string(&line),
        current_directory: string(&folder),
        environment: environment.as_ptr(),
        environment_length: environment.len() as u64,
        standard: [0; 3],
        inherit: 0,
        suspended: 0,
        flags: 0,
        process: 0,
        thread: 0,
        process_id: 0,
        thread_id: 0,
        console: 0,
    };
    // SAFETY: los textos duran lo que la llamada, y los identificadores son de este proceso.
    unsafe {
        if NtCreateProcessFromRequest(&mut request) == Status::SUCCESS {
            crate::file::CloseHandle(request.process);
            crate::file::CloseHandle(request.thread);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessA(
    program: *const u8,
    line: *const u8,
    process_security: u64,
    thread_security: u64,
    inherit: Bool,
    flags: u32,
    variables: *const u16,
    directory: *const u8,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    let (program, line) = unsafe { (to_wide(program), to_wide(line)) };
    let directory = unsafe { to_wide(directory) };
    unsafe {
        CreateProcessW(
            pointer(&program),
            pointer(&line),
            process_security,
            thread_security,
            inherit,
            flags,
            variables,
            pointer(&directory),
            startup,
            result,
        )
    }
}

// Los atributos adicionales de un proceso nuevo se aceptan y no se usan.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeProcThreadAttributeList(
    list: *mut u8,
    _count: u32,
    _flags: u32,
    size: *mut usize,
) -> Bool {
    let enough = !list.is_null();
    unsafe { *size = 64 };
    if enough {
        TRUE
    } else {
        fail(error::INSUFFICIENT_BUFFER)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn UpdateProcThreadAttribute(
    _list: u64,
    _flags: u32,
    _attribute: u64,
    _value: u64,
    _size: u64,
    _previous: u64,
    _returned: u64,
) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteProcThreadAttributeList(_list: u64) {}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateHandle(
    source_process: u64,
    source: u64,
    target_process: u64,
    target: *mut u64,
    access: u32,
    inherit: Bool,
    options: u32,
) -> Bool {
    let attributes = if inherit != FALSE {
        comun::nt::object::INHERIT
    } else {
        0
    };
    check(unsafe {
        NtDuplicateObject(
            source_process,
            source,
            target_process,
            target,
            access,
            attributes,
            options,
        )
    })
}

const HANDLE_FLAG_INHERIT: u32 = 1;

#[unsafe(no_mangle)]
pub extern "system" fn SetHandleInformation(handle: u64, mask: u32, flags: u32) -> Bool {
    let inherit = match mask & HANDLE_FLAG_INHERIT {
        0 => 2, // sin cambios
        _ => flags & HANDLE_FLAG_INHERIT,
    };
    // SAFETY: si el identificador no es válido, el núcleo lo rechaza.
    check(unsafe { NtSetHandleInherit(handle, inherit, ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetHandleInformation(handle: u64, flags: *mut u32) -> Bool {
    check(unsafe { NtSetHandleInherit(handle, 2, flags) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadErrorMode(mode: u32, old: *mut u32) -> Bool {
    let before = SetErrorMode(mode);
    if !old.is_null() {
        unsafe { *old = before };
    }
    TRUE
}

/// La máquina no se duerme. Devuelve el estado anterior, que es el normal.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadExecutionState(_state: u32) -> u32 {
    0x8000_0000
}

/// Sin preguntar al núcleo: solo reconoce el mismo identificador.
#[unsafe(no_mangle)]
pub extern "system" fn CompareObjectHandles(a: u64, b: u64) -> Bool {
    const NOT_SAME_OBJECT: u32 = 1656;
    if a == b { TRUE } else { fail(NOT_SAME_OBJECT) }
}

// --- Trabajos ---
//
// Un trabajo agrupa procesos para limitarlos o acabar con todos a la vez. Aquí se
// pueden crear, pero los límites no se aplican.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateJobObjectW(
    security: *const crate::sync::Security,
    name: *const u16,
) -> u64 {
    unsafe { crate::sync::CreateEventW(security, TRUE, FALSE, name) }
}

#[unsafe(no_mangle)]
pub extern "system" fn AssignProcessToJobObject(_job: u64, _process: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetInformationJobObject(_: u64, _: u32, _: u64, _: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn QueryInformationJobObject(_: u64, _: u32, _: u64, _: u32, _: u64) -> Bool {
    fail(error::NOT_SUPPORTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn TerminateJobObject(_job: u64, _code: u32) -> Bool {
    fail(error::NOT_SUPPORTED)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsProcessInJob(_process: u64, _job: u64, result: *mut Bool) -> Bool {
    unsafe { *result = FALSE };
    TRUE
}
