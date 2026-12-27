//! Volcados de memoria de un programa (`MiniDumpWriteDump` de `dbghelp.dll`): un archivo con
//! sus hilos, sus módulos y su memoria, que se abre después con un depurador.
//!
//! Es una cabecera y una lista de partes, cada una con su tipo y su sitio en el archivo. Los
//! sitios son de 32 bits, salvo en la memoria entera, que va al final y toda seguida.

use crate::file::SetFilePointerEx;
use crate::native::*;
use crate::overlapped::WriteFile;
use crate::process::{GetCurrentProcessId, GetPriorityClass};
use crate::processes::{self, ask_process, modules, open_thread, read, read_bytes};
use crate::{Bool, FALSE, TRUE, check};
use alloc::vec::Vec;
use comun::date::UNITS_PER_SECOND;
use comun::nt::{
    Context, ExceptionRecord, MemoryBasicInformation, ProcessTimes, Status, Teb, WINDOWS_VERSION,
    memory, process,
};
use core::ptr;

type Result<T = ()> = core::result::Result<T, Status>;

// Tipos de las partes.
const THREADS: u32 = 3;
const MODULES: u32 = 4;
const MEMORY: u32 = 5;
const EXCEPTION: u32 = 6;
const SYSTEM: u32 = 7;
const ALL_MEMORY: u32 = 9;
const MISCELLANEOUS: u32 = 15;
const MEMORY_MAP: u32 = 16;

// Lo que se puede pedir y se distingue.
const WITH_FULL_MEMORY: u32 = 0x2;
const WITH_MEMORY_MAP: u32 = 0x800;

/// `MINIDUMP_EXCEPTION_INFORMATION`, que no está alineada.
#[repr(C, packed(4))]
pub struct ExceptionSource {
    thread: u32,
    pointers: *const ExceptionPointers,
    /// Si los punteros son del programa volcado y no de quien lo vuelca.
    foreign: Bool,
}

/// `EXCEPTION_POINTERS`.
#[repr(C)]
#[derive(Clone, Copy)]
struct ExceptionPointers {
    record: u64,
    context: u64,
}

/// El principio del archivo, que se prepara entero antes de escribirlo.
struct Dump {
    bytes: Vec<u8>,
    /// Tipo, tamaño y sitio de cada parte.
    parts: Vec<[u32; 3]>,
}

fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: solo se usa con estructuras de enteros sin huecos.
    unsafe { core::slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) }
}

fn put_u16(to: &mut Vec<u8>, value: u16) {
    to.extend(value.to_le_bytes());
}

fn put(to: &mut Vec<u8>, value: u32) {
    to.extend(value.to_le_bytes());
}

fn put_u64(to: &mut Vec<u8>, value: u64) {
    to.extend(value.to_le_bytes());
}

impl Dump {
    /// Añade datos y dice dónde han quedado, como `MINIDUMP_LOCATION_DESCRIPTOR`.
    fn add(&mut self, data: &[u8]) -> [u32; 2] {
        self.bytes.resize(self.bytes.len().next_multiple_of(8), 0);
        let at = self.bytes.len() as u32;
        self.bytes.extend(data);
        [data.len() as u32, at]
    }

    fn add_part(&mut self, kind: u32, data: &[u8]) {
        let [size, at] = self.add(data);
        self.parts.push([kind, size, at]);
    }

    /// `MINIDUMP_STRING`: el tamaño en bytes, sin contar el nulo del final.
    fn add_text(&mut self, text: &[u16]) -> u32 {
        let mut data = Vec::new();
        put(&mut data, text.len() as u32 * 2);
        text.iter()
            .chain([&0])
            .for_each(|&unit| put_u16(&mut data, unit));
        self.add(&data)[1]
    }
}

fn is_readable(region: &MemoryBasicInformation) -> bool {
    const GUARD: u32 = 0x100;
    region.state == memory::COMMIT && region.protection & (memory::NO_ACCESS | GUARD) == 0
}

/// Toda la memoria del proceso, trozo a trozo.
fn regions(process: u64) -> Vec<MemoryBasicInformation> {
    let mut found = Vec::new();
    let mut at = 0u64;
    loop {
        let mut region = MemoryBasicInformation::default();
        let (buffer, size) = (
            (&raw mut region).cast(),
            size_of::<MemoryBasicInformation>(),
        );
        // SAFETY: el tamaño es el de la estructura.
        let status =
            unsafe { NtQueryVirtualMemory(process, at, 0, buffer, size as u64, ptr::null_mut()) };
        if !status.is_success() || region.size == 0 {
            return found;
        }
        at = region.base + region.size;
        found.push(region);
    }
}

/// De un ejecutable cargado: cuándo se hizo, su suma y dónde dice que están sus símbolos.
fn image_details(process: u64, base: u64) -> Result<(u32, u32, Vec<u8>)> {
    const DEBUG_DIRECTORY: u64 = 24 + 112 + 6 * 8;
    const CODEVIEW: u32 = 2;
    const LARGEST: u32 = 4096;
    // SAFETY: enteros en todos los casos.
    unsafe {
        let header = base + read::<u32>(process, base + 0x3C)? as u64;
        let time = read(process, header + 8)?;
        let checksum = read(process, header + 24 + 64)?;
        let [at, size]: [u32; 2] = read(process, header + DEBUG_DIRECTORY)?;
        let mut symbols = Vec::new();
        for index in 0..(size / 28).min(16) as u64 {
            let entry: [u32; 7] = read(process, base + at as u64 + index * 28)?;
            if entry[3] == CODEVIEW && entry[4] <= LARGEST {
                symbols = alloc::vec![0; entry[4] as usize];
                read_bytes(process, base + entry[5] as u64, &mut symbols)?;
                break;
            }
        }
        Ok((time, checksum, symbols))
    }
}

fn module_part(dump: &mut Dump, process: u64) {
    /// `VS_FIXEDFILEINFO` y, más abajo, un sitio sin usar y dos números reservados.
    const VERSION: usize = 52;
    // Uno que aún esté arrancando no tiene la lista.
    let modules = modules(process).unwrap_or_default();
    let mut part = Vec::new();
    put(&mut part, modules.len() as u32);
    for module in &modules {
        let details = image_details(process, module.base).unwrap_or_default();
        let (time, checksum, symbols) = details;
        let name = dump.add_text(&module.path);
        let symbols = match symbols.is_empty() {
            true => [0; 2],
            false => dump.add(&symbols),
        };
        put_u64(&mut part, module.base);
        for value in [module.size, checksum, time, name] {
            put(&mut part, value);
        }
        part.resize(part.len() + VERSION, 0);
        symbols.iter().for_each(|&value| put(&mut part, value));
        part.resize(part.len() + 24, 0);
    }
    dump.add_part(MODULES, &part);
}

/// Los hilos con sus registros y lo que usan de su pila.
fn thread_part(dump: &mut Dump, process: u64, id: u64) -> Result {
    let all = processes::all()?;
    let own = all.iter().filter(|other| other.information.id == id);
    let mut threads = Vec::new();
    let mut stacks: Vec<(u64, [u32; 2])> = Vec::new();
    let mut count = 0;
    let class = GetPriorityClass(process);
    for thread in own.flat_map(|process| &process.threads) {
        // Si termina mientras tanto, no se cuenta.
        let Ok(handle) = open_thread(0, FALSE, thread.id.thread as u32) else {
            continue;
        };
        // SAFETY: es una estructura de enteros, y la llamada la rellena.
        let mut context: Context = unsafe { core::mem::zeroed() };
        // SAFETY: el identificador se acaba de abrir y nadie más lo tiene.
        let status = unsafe { NtGetContextThread(handle, &mut context) };
        let information = crate::thread::information(handle);
        // SAFETY: igual que arriba.
        unsafe { NtClose(handle) };
        let (Ok(information), true) = (information, status.is_success()) else {
            continue;
        };
        let top = context.registers[Context::RSP];
        // SAFETY: es una estructura de enteros.
        let teb: Result<Teb> = unsafe { read(process, information.teb) };
        let mut stack = Vec::new();
        if let Ok(teb) = &teb
            && (teb.stack_limit..teb.stack_base).contains(&top)
        {
            stack.resize((teb.stack_base - top) as usize, 0);
            if read_bytes(process, top, &mut stack).is_err() {
                stack.clear();
            }
        }
        let place = dump.add(&stack);
        let context = dump.add(bytes_of(&context));
        put(&mut threads, thread.id.thread as u32);
        put(&mut threads, 0); // ya no está parado
        put(&mut threads, class);
        put(&mut threads, information.base_priority as u32);
        put_u64(&mut threads, information.teb);
        put_u64(&mut threads, top);
        place.iter().for_each(|&value| put(&mut threads, value));
        context.iter().for_each(|&value| put(&mut threads, value));
        if !stack.is_empty() {
            stacks.push((top, place));
        }
        count += 1;
    }
    threads.splice(0..0, u32::to_le_bytes(count));
    dump.add_part(THREADS, &threads);
    let mut part = Vec::new();
    put(&mut part, stacks.len() as u32);
    for (start, place) in stacks {
        put_u64(&mut part, start);
        place.iter().for_each(|&value| put(&mut part, value));
    }
    dump.add_part(MEMORY, &part);
    Ok(())
}

fn system_part(dump: &mut Dump) {
    const X64: u16 = 9;
    const WORKSTATION: u8 = 1;
    const WINDOWS_NT: u32 = 2;
    let service_pack = dump.add_text(&[]);
    let mut part = Vec::new();
    for value in [X64, 6, 0] {
        put_u16(&mut part, value);
    }
    part.push(crate::system::processors() as u8);
    part.push(WORKSTATION);
    WINDOWS_VERSION
        .iter()
        .for_each(|&value| put(&mut part, value));
    put(&mut part, WINDOWS_NT);
    put(&mut part, service_pack);
    part.resize(56, 0);
    dump.add_part(SYSTEM, &part);
}

/// Los segundos desde 1970 de una hora del sistema.
fn unix_seconds(time: i64) -> u32 {
    /// De 1601 a 1970.
    const UNIX_EPOCH: i64 = 11_644_473_600;
    (time / UNITS_PER_SECOND - UNIX_EPOCH).max(0) as u32
}

fn miscellaneous_part(dump: &mut Dump, process: u64, id: u32) {
    const KNOWS_ID: u32 = 1;
    const KNOWS_TIMES: u32 = 2;
    let times: ProcessTimes = ask_process(process, process::TIMES).unwrap_or_default();
    let mut part = Vec::new();
    for value in [
        24,
        KNOWS_ID | KNOWS_TIMES,
        id,
        unix_seconds(times.created),
        (times.user / UNITS_PER_SECOND) as u32,
        (times.kernel / UNITS_PER_SECOND) as u32,
    ] {
        put(&mut part, value);
    }
    dump.add_part(MISCELLANEOUS, &part);
}

/// La excepción por la que se hace el volcado, si la hay.
unsafe fn exception_part(dump: &mut Dump, process: u64, source: &ExceptionSource) -> Result {
    let from = match source.foreign {
        FALSE => comun::nt::CURRENT_PROCESS,
        _ => process,
    };
    // SAFETY: son estructuras de enteros, y si la dirección no vale la lectura falla.
    let (record, context) = unsafe {
        let pointers: ExceptionPointers = read(from, source.pointers as u64)?;
        let record: ExceptionRecord = read(from, pointers.record)?;
        (record, read::<Context>(from, pointers.context)?)
    };
    let context = dump.add(bytes_of(&context));
    let mut part = Vec::new();
    for value in [source.thread, 0, record.code, record.flags] {
        put(&mut part, value);
    }
    put_u64(&mut part, record.next);
    put_u64(&mut part, record.address);
    put(&mut part, record.parameter_count);
    put(&mut part, 0);
    record
        .parameters
        .iter()
        .for_each(|&value| put_u64(&mut part, value));
    context.iter().for_each(|&value| put(&mut part, value));
    dump.add_part(EXCEPTION, &part);
    Ok(())
}

fn memory_map_part(dump: &mut Dump, regions: &[MemoryBasicInformation]) {
    let mut part = Vec::new();
    put(&mut part, 16);
    put(&mut part, size_of::<MemoryBasicInformation>() as u32);
    put_u64(&mut part, regions.len() as u64);
    // Cada entrada es la misma estructura.
    regions
        .iter()
        .for_each(|region| part.extend(bytes_of(region)));
    dump.add_part(MEMORY_MAP, &part);
}

fn write(file: u64, data: &[u8]) -> Result {
    let mut written = 0;
    // SAFETY: el tamaño es el de los datos.
    let done = unsafe {
        WriteFile(
            file,
            data.as_ptr(),
            data.len() as u32,
            &mut written,
            ptr::null_mut(),
        )
    };
    match done != FALSE && written as usize == data.len() {
        true => Ok(()),
        false => Err(Status::DISK_FULL),
    }
}

/// Lo prepara y lo escribe desde el principio del archivo.
unsafe fn write_dump(
    process: u64,
    id: u32,
    file: u64,
    kind: u32,
    exception: *const ExceptionSource,
) -> Result {
    const MAXIMUM_PARTS: usize = 9;
    const HEADER: usize = 32;
    let mut dump = Dump {
        bytes: alloc::vec![0; HEADER + MAXIMUM_PARTS * 12],
        parts: Vec::new(),
    };
    system_part(&mut dump);
    miscellaneous_part(&mut dump, process, id);
    thread_part(&mut dump, process, id as u64)?;
    module_part(&mut dump, process);
    if let Some(source) = unsafe { exception.as_ref() } {
        unsafe { exception_part(&mut dump, process, source)? };
    }
    let regions = regions(process);
    if kind & WITH_MEMORY_MAP != 0 {
        memory_map_part(&mut dump, &regions);
    }
    let readable: Vec<_> = regions
        .iter()
        .filter(|region| is_readable(region))
        .collect();
    let is_full = kind & WITH_FULL_MEMORY != 0;
    if is_full {
        let mut part = Vec::new();
        put_u64(&mut part, readable.len() as u64);
        // La memoria va detrás de esta parte, que es la última.
        let size = 16 + readable.len() * 16;
        let base = dump.bytes.len().next_multiple_of(8) + size;
        put_u64(&mut part, base as u64);
        for region in &readable {
            put_u64(&mut part, region.base);
            put_u64(&mut part, region.size);
        }
        dump.add_part(ALL_MEMORY, &part);
    }

    let mut header = b"MDMP".to_vec();
    let time = unix_seconds(crate::time::now());
    for value in [
        0xA793,
        dump.parts.len() as u32,
        HEADER as u32,
        0,
        time,
        kind,
        0,
    ] {
        put(&mut header, value);
    }
    dump.parts
        .iter()
        .flatten()
        .for_each(|&value| put(&mut header, value));
    dump.bytes[..header.len()].copy_from_slice(&header);

    if unsafe { SetFilePointerEx(file, 0, ptr::null_mut(), 0) } == FALSE {
        return Err(Status::INVALID_HANDLE);
    }
    write(file, &dump.bytes)?;
    if is_full {
        const CHUNK: usize = 1 << 20;
        let mut chunk = alloc::vec![0u8; CHUNK];
        for region in readable {
            let mut done = 0;
            while done < region.size {
                let count = CHUNK.min((region.size - done) as usize);
                let part = &mut chunk[..count];
                // Si la ha soltado mientras tanto, su sitio va a cero.
                if read_bytes(process, region.base + done, part).is_err() {
                    part.fill(0);
                }
                write(file, part)?;
                done += count as u64;
            }
        }
    }
    Ok(())
}

/// El programa se para mientras tanto, salvo que sea el propio. De lo que se puede pedir se
/// atienden la memoria entera y su mapa. No se añaden las partes del programa ni se llama a
/// su función.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiniDumpWriteDump(
    process: u64,
    id: u32,
    file: u64,
    kind: u32,
    exception: *const ExceptionSource,
    _user_parts: u64,
    _callback: u64,
) -> Bool {
    let is_own = id == GetCurrentProcessId();
    if !is_own {
        let status = unsafe { NtSuspendProcess(process) };
        if !status.is_success() {
            return check(status);
        }
    }
    let result = unsafe { write_dump(process, id, file, kind, exception) };
    if !is_own {
        unsafe { NtResumeProcess(process) };
    }
    match result {
        Ok(()) => TRUE,
        Err(error) => check(error),
    }
}
