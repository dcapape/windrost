//! Memory dumps of a program (`MiniDumpWriteDump` from `dbghelp.dll`): a file with its threads, its
//! modules and its memory, which is later opened with a debugger.
//!
//! It is a header and a list of parts, each with its type and its position in the file. Positions
//! are 32-bit, except in the full memory, which goes at the end and all in a row.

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
    memory, process, rights,
};
use core::ptr;

type Result<T = ()> = core::result::Result<T, Status>;

// Types of the parts.
const THREADS: u32 = 3;
const MODULES: u32 = 4;
const MEMORY: u32 = 5;
const EXCEPTION: u32 = 6;
const SYSTEM: u32 = 7;
const ALL_MEMORY: u32 = 9;
const MISCELLANEOUS: u32 = 15;
const MEMORY_MAP: u32 = 16;

// What can be requested and is told apart.
const WITH_FULL_MEMORY: u32 = 0x2;
const WITH_MEMORY_MAP: u32 = 0x800;

/// `MINIDUMP_EXCEPTION_INFORMATION`, which is not aligned.
#[repr(C, packed(4))]
pub struct ExceptionSource {
    thread: u32,
    pointers: *const ExceptionPointers,
    /// Whether the pointers belong to the dumped program and not to the one dumping it.
    foreign: Bool,
}

/// `EXCEPTION_POINTERS`.
#[repr(C)]
#[derive(Clone, Copy)]
struct ExceptionPointers {
    record: u64,
    context: u64,
}

/// The beginning of the file, which is prepared whole before writing it.
struct Dump {
    bytes: Vec<u8>,
    /// Type, size and position of each part.
    parts: Vec<[u32; 3]>,
}

fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: it is only used with structures of integers without gaps.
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
    /// Appends data and says where it has ended up, as a `MINIDUMP_LOCATION_DESCRIPTOR`.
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

    /// `MINIDUMP_STRING`: the size in bytes, without counting the final null.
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

/// All the memory of the process, piece by piece.
fn regions(process: u64) -> Vec<MemoryBasicInformation> {
    let mut found = Vec::new();
    let mut at = 0u64;
    loop {
        let mut region = MemoryBasicInformation::default();
        let (buffer, size) = (
            (&raw mut region).cast(),
            size_of::<MemoryBasicInformation>(),
        );
        // SAFETY: the size is that of the structure.
        let status =
            unsafe { NtQueryVirtualMemory(process, at, 0, buffer, size as u64, ptr::null_mut()) };
        if !status.is_success() || region.size == 0 {
            return found;
        }
        at = region.base + region.size;
        found.push(region);
    }
}

/// Of a loaded executable: when it was made, its checksum and where it says its symbols are.
fn image_details(process: u64, base: u64) -> Result<(u32, u32, Vec<u8>)> {
    const OPTIONAL: u64 = 24;
    const MAGIC_32: u16 = 0x10B;
    const CODEVIEW: u32 = 2;
    const LARGEST: u32 = 4096;
    // SAFETY: integers in all cases.
    unsafe {
        let header = base + read::<u32>(process, base + 0x3C)? as u64;
        let time = read(process, header + 8)?;
        let checksum = read(process, header + 24 + 64)?;
        let directories = match read(process, header + OPTIONAL)? {
            MAGIC_32 => 96,
            _ => 112,
        };
        let debug = header + OPTIONAL + directories + 6 * 8;
        let [at, size]: [u32; 2] = read(process, debug)?;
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
    /// `VS_FIXEDFILEINFO` and, further down, an unused location and two reserved numbers.
    const VERSION: usize = 52;
    // One that is still starting does not have the list.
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

/// The threads with their registers and what they use of their stack.
/// What it takes to find out where a thread is.
const GET_CONTEXT: u32 = rights::thread::GET_CONTEXT | rights::thread::QUERY_LIMITED;

fn thread_part(dump: &mut Dump, process: u64, id: u64) -> Result {
    let all = processes::all()?;
    let own = all.iter().filter(|other| other.information.id == id);
    let mut threads = Vec::new();
    let mut stacks: Vec<(u64, [u32; 2])> = Vec::new();
    let mut count = 0;
    let class = GetPriorityClass(process);
    for thread in own.flat_map(|process| &process.threads) {
        // If it ends in the meantime, it is not counted.
        let Ok(handle) = open_thread(GET_CONTEXT, FALSE, thread.id.thread as u32) else {
            continue;
        };
        // SAFETY: it is a structure of integers, and the call fills it in.
        let mut context: Context = unsafe { core::mem::zeroed() };
        // SAFETY: the handle has just been opened and nobody else has it.
        let status = unsafe { NtGetContextThread(handle, &mut context) };
        let information = crate::thread::information(handle);
        // SAFETY: same as above.
        unsafe { NtClose(handle) };
        let (Ok(information), true) = (information, status.is_success()) else {
            continue;
        };
        let top = context.registers[Context::RSP];
        // SAFETY: it is a structure of integers.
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
        put(&mut threads, 0); // no longer stopped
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

/// The seconds since 1970 of a system time.
fn unix_seconds(time: i64) -> u32 {
    /// From 1601 to 1970.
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

/// The exception for which the dump is made, if there is one.
unsafe fn exception_part(dump: &mut Dump, process: u64, source: &ExceptionSource) -> Result {
    let from = match source.foreign {
        FALSE => comun::nt::CURRENT_PROCESS,
        _ => process,
    };
    // SAFETY: they are structures of integers, and if the address is not valid the read fails.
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
    // Each entry is the same structure.
    regions
        .iter()
        .for_each(|region| part.extend(bytes_of(region)));
    dump.add_part(MEMORY_MAP, &part);
}

fn write(file: u64, data: &[u8]) -> Result {
    let mut written = 0;
    // SAFETY: the size is that of the data.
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

/// Prepares it and writes it from the beginning of the file.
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
        // The memory goes after this part, which is the last one.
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
                // If it has freed it in the meantime, its place is left as zeros.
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

/// The program is stopped in the meantime, unless it is the calling one. Of what can be requested,
/// the full memory and its map are honored. The program's own parts are not added, nor is its
/// function called.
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
