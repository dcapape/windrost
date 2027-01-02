//! The other processes: which ones there are, how much they use and what they have loaded. Gathers
//! the snapshots of `tlhelp32` and the `psapi` library, whose functions are also here in Windows
//! with the `K32` prefix.

use crate::leftover::*;
use crate::native::*;
use crate::power::K32EmptyWorkingSet;
use crate::remote::*;
use crate::sync::CreateEventW;
use crate::text::copy_text;
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, check, error, fail, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    ClientId, IoCounters, MemoryBasicInformation, ObjectAttributes, Peb, ProcessBasicInformation,
    ProcessTimes, ProcessorPerformanceInformation, Status, SystemBasicInformation,
    SystemPageFileInformation, SystemPerformanceInformation, SystemProcessInformation,
    SystemThreadInformation, UnicodeString, VmCounters, object, process, rights, system,
};
use comun::user::Lock;
use core::{ptr, slice};

type Result<T = ()> = core::result::Result<T, Status>;

// --- Queries to the kernel ---

/// Repeats a query with more room until the answer fits. It is stored in eight-byte integers so
/// that it is aligned, and the pointers inside point right there.
pub fn ask(mut question: impl FnMut(*mut u8, u32, *mut u32) -> Status) -> Result<Vec<u64>> {
    let mut needed = 1024;
    loop {
        let mut answer = alloc::vec![0u64; needed as usize / 8 + 1];
        let size = answer.len() as u32 * 8;
        match question(answer.as_mut_ptr().cast(), size, &mut needed) {
            // There may be more processes between one query and the next.
            Status::INFO_LENGTH_MISMATCH if needed > size => needed += needed / 4,
            status => return status.ok().map(|_| answer),
        }
    }
}

/// Asks the system for something of fixed size.
pub fn ask_system<T: Copy>(class: u32) -> Result<T> {
    let mut answer = core::mem::MaybeUninit::<T>::zeroed();
    let (buffer, size) = (answer.as_mut_ptr().cast(), size_of::<T>() as u32);
    // SAFETY: the size is that of the structure, which only has integers.
    unsafe {
        NtQuerySystemInformation(class, buffer, size, ptr::null_mut()).ok()?;
        Ok(answer.assume_init())
    }
}

/// Asks for something of fixed size about a process.
pub fn ask_process<T: Copy + Default>(process: u64, class: u32) -> Result<T> {
    let mut answer = T::default();
    let (buffer, size) = ((&raw mut answer).cast(), size_of::<T>() as u32);
    // SAFETY: same as above.
    unsafe { NtQueryInformationProcess(process, class, buffer, size, ptr::null_mut()) }.ok()?;
    Ok(answer)
}

/// What each processor has spent its time on.
pub fn processor_times() -> Result<Vec<ProcessorPerformanceInformation>> {
    let mut size = 0;
    let answer = ask(|buffer, room, needed| {
        // SAFETY: `ask` gives a buffer of that size.
        let class = system::PROCESSOR_PERFORMANCE;
        let status = unsafe { NtQuerySystemInformation(class, buffer, room, needed) };
        // SAFETY: igual.
        size = unsafe { *needed } as usize;
        status
    })?;
    let count = size / size_of::<ProcessorPerformanceInformation>();
    // SAFETY: the kernel has written those structures, which only have integers.
    Ok(unsafe { slice::from_raw_parts(answer.as_ptr().cast(), count) }.to_vec())
}

/// That of all of them together.
pub fn total_times(all: &[ProcessorPerformanceInformation]) -> ProcessorPerformanceInformation {
    let mut total = all[0];
    for one in &all[1..] {
        total.idle_time += one.idle_time;
        total.kernel_time += one.kernel_time;
        total.user_time += one.user_time;
        total.interrupts += one.interrupts;
    }
    total
}

fn units(string: &UnicodeString) -> Vec<u16> {
    match string.buffer.is_null() {
        true => Vec::new(),
        false => crate::text::units(string).to_vec(),
    }
}

pub struct Process {
    pub information: SystemProcessInformation,
    pub threads: Vec<SystemThreadInformation>,
    name: Vec<u16>,
}

impl Process {
    pub fn name(&self) -> &[u16] {
        &self.name
    }
}

pub fn all() -> Result<Vec<Process>> {
    let answer = ask(|buffer, size, needed| {
        // SAFETY: `ask` gives a buffer of that size.
        unsafe { NtQuerySystemInformation(system::PROCESSES, buffer, size, needed) }
    })?;
    let mut found = Vec::new();
    let mut at = answer.as_ptr() as usize;
    loop {
        // SAFETY: it is the list of the kernel, with the threads after each process.
        let (information, threads) = unsafe {
            let entry = at as *const SystemProcessInformation;
            let threads = slice::from_raw_parts(entry.add(1).cast(), (*entry).threads as usize);
            (*entry, threads.to_vec())
        };
        found.push(Process {
            information,
            threads,
            name: units(&information.name),
        });
        if information.next == 0 {
            return Ok(found);
        }
        at += information.next as usize;
    }
}

/// Path of the program of a process.
pub fn image_path(process: u64) -> Result<Vec<u16>> {
    let answer = ask(|buffer, size, needed| {
        let class = process::WIN32_IMAGE_NAME;
        // SAFETY: as in `all`.
        unsafe { NtQueryInformationProcess(process, class, buffer, size, needed) }
    })?;
    // SAFETY: the answer starts with the text, which points to what follows it.
    Ok(units(unsafe { &*answer.as_ptr().cast() }))
}

pub fn read_bytes(process: u64, address: u64, target: &mut [u8]) -> Result {
    let (buffer, size) = (target.as_mut_ptr(), target.len() as u64);
    // SAFETY: the size is that of the buffer.
    let status = unsafe { NtReadVirtualMemory(process, address, buffer, size, ptr::null_mut()) };
    match status {
        Status::SUCCESS => Ok(()),
        error => Err(error),
    }
}

/// # Safety
/// Any combination of bytes must be a valid `T`.
pub unsafe fn read<T: Copy>(process: u64, address: u64) -> Result<T> {
    let mut value = core::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: the bytes are those of the value, and the caller guarantees the rest.
    unsafe {
        let bytes = slice::from_raw_parts_mut(value.as_mut_ptr().cast(), size_of::<T>());
        read_bytes(process, address, bytes)?;
        Ok(value.assume_init())
    }
}

#[derive(Clone)]
pub struct Module {
    pub base: u64,
    entry: u64,
    pub size: u32,
    pub path: Vec<u16>,
}

impl Module {
    fn name(&self) -> &[u16] {
        self.path
            .rsplit(|&unit| unit == b'\\' as u16)
            .next()
            .unwrap_or_default()
    }
}

/// The modules of a process, the program first. They are in its memory, in the list maintained by
/// its `ntdll`.
pub fn modules(process: u64) -> Result<Vec<Module>> {
    /// From `PEB_LDR_DATA`, the list in load order.
    const LOAD_ORDER: u64 = 0x10;
    /// In case the list is halfway through a change.
    const MAXIMUM: usize = 4096;
    /// What is used of `LDR_DATA_TABLE_ENTRY`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Entry {
        next: u64,
        links: [u64; 5],
        base: u64,
        entry: u64,
        size: u64,
        path: UnicodeString,
    }
    let basic: ProcessBasicInformation = ask_process(process, process::BASIC)?;
    // SAFETY: they are structures of integers and pointers.
    let peb: Peb = unsafe { read(process, basic.peb)? };
    if peb.loader_data == 0 {
        // It is still starting.
        return Err(Status::PARTIAL_COPY);
    }
    let list = peb.loader_data + LOAD_ORDER;
    let mut found = Vec::new();
    // SAFETY: same as above.
    let mut link: u64 = unsafe { read(process, list)? };
    while link != list && found.len() < MAXIMUM {
        // SAFETY: same as above.
        let entry: Entry = unsafe { read(process, link)? };
        let mut bytes = alloc::vec![0; entry.path.length as usize & !1];
        read_bytes(process, entry.path.buffer as u64, &mut bytes)?;
        let pairs = bytes.as_chunks().0.iter();
        found.push(Module {
            base: entry.base,
            entry: entry.entry,
            size: entry.size as u32,
            path: pairs.map(|&pair| u16::from_le_bytes(pair)).collect(),
        });
        link = entry.next;
    }
    Ok(found)
}

// --- Processes one by one ---

/// What it takes to find out the modules of a process.
const QUERY_AND_READ: u32 = rights::process::QUERY_LIMITED | rights::process::READ_MEMORY;

fn open(access: u32, inherit: Bool, id: u32) -> Result<u64> {
    let mut handle = 0;
    let who = ClientId {
        process: id as u64,
        thread: 0,
    };
    let attributes = inheritable(inherit);
    // SAFETY: the pointers are valid during the call.
    unsafe { NtOpenProcess(&mut handle, access, &attributes, &who) }.ok()?;
    Ok(handle)
}

pub fn open_thread(access: u32, inherit: Bool, id: u32) -> Result<u64> {
    let mut handle = 0;
    let who = ClientId {
        process: 0,
        thread: id as u64,
    };
    let attributes = inheritable(inherit);
    // SAFETY: the pointers are valid during the call.
    unsafe { NtOpenThread(&mut handle, access, &attributes, &who) }.ok()?;
    Ok(handle)
}

fn inheritable(inherit: Bool) -> ObjectAttributes {
    ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: ptr::null(),
        attributes: if inherit != 0 { object::INHERIT } else { 0 },
        security_descriptor: 0,
        security_quality_of_service: 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenProcess(access: u32, inherit: Bool, id: u32) -> u64 {
    open(access, inherit, id).unwrap_or_else(|error| finish(Err(error)) as u64)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadProcessMemory(
    process: u64,
    address: u64,
    buffer: *mut u8,
    size: usize,
    read: *mut usize,
) -> Bool {
    let status = unsafe { NtReadVirtualMemory(process, address, buffer, size as u64, read.cast()) };
    match status {
        Status::SUCCESS => TRUE,
        error => finish(Err(error)),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualQueryEx(
    process: u64,
    address: u64,
    buffer: *mut MemoryBasicInformation,
    length: usize,
) -> usize {
    let mut written = 0;
    check(unsafe {
        NtQueryVirtualMemory(
            process,
            address,
            0,
            buffer.cast(),
            length as u64,
            &mut written,
        )
    });
    written as usize
}

unsafe fn give_times(
    times: Result<ProcessTimes>,
    [created, exited, kernel, user]: [*mut i64; 4],
) -> Bool {
    finish(times.map(|times| unsafe {
        created.write_unaligned(times.created);
        exited.write_unaligned(times.exited);
        kernel.write_unaligned(times.kernel);
        user.write_unaligned(times.user);
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessTimes(
    process: u64,
    created: *mut i64,
    exited: *mut i64,
    kernel: *mut i64,
    user: *mut i64,
) -> Bool {
    let times = ask_process(process, process::TIMES);
    unsafe { give_times(times, [created, exited, kernel, user]) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadTimes(
    thread: u64,
    created: *mut i64,
    exited: *mut i64,
    kernel: *mut i64,
    user: *mut i64,
) -> Bool {
    const TIMES: u32 = 1;
    let mut times = ProcessTimes::default();
    let (buffer, size) = ((&raw mut times).cast(), size_of::<ProcessTimes>() as u32);
    // SAFETY: the size is that of the structure.
    let status = unsafe { NtQueryInformationThread(thread, TIMES, buffer, size, ptr::null_mut()) };
    unsafe { give_times(status.ok().map(|_| times), [created, exited, kernel, user]) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessIoCounters(process: u64, target: *mut IoCounters) -> Bool {
    let counters = ask_process(process, process::IO_COUNTERS);
    finish(counters.map(|counters| unsafe { *target = counters }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessHandleCount(process: u64, target: *mut u32) -> Bool {
    let count = ask_process(process, process::HANDLE_COUNT);
    finish(count.map(|count| unsafe { *target = count }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProcessIdToSessionId(id: u32, target: *mut u32) -> Bool {
    let session = || -> Result<u32> {
        let found = all()?
            .into_iter()
            .find(|p| p.information.id == id as u64)
            .ok_or(Status::INVALID_CID)?;
        Ok(found.information.session)
    };
    finish(session().map(|session| unsafe { *target = session }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryFullProcessImageNameW(
    process: u64,
    _flags: u32,
    buffer: *mut u16,
    size: *mut u32,
) -> Bool {
    let path = match image_path(process) {
        Ok(path) => path,
        Err(error) => return finish(Err(error)),
    };
    unsafe {
        if path.len() >= *size as usize {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        *size = copy_text(&path, buffer, *size);
    }
    TRUE
}

// --- Snapshots (`tlhelp32`) ---

const SNAPSHOT_PROCESSES: u32 = 2;
const SNAPSHOT_THREADS: u32 = 4;
const SNAPSHOT_MODULES: u32 = 8;
/// `TH32CS_SNAPMODULE32`: only the 32-bit ones, of which there are none.
const SNAPSHOT_MODULES_32: u32 = 0x10;

struct Snapshot {
    handle: u64,
    /// Whose modules they are.
    owner: u32,
    processes: Vec<Process>,
    threads: Vec<SystemThreadInformation>,
    modules: Vec<Module>,
    /// How far along each of the three lists is.
    next: [usize; 3],
}

static SNAPSHOTS: Lock<Vec<Snapshot>> = Lock::new(Vec::new());

fn snapshot(flags: u32, id: u32) -> Result<Snapshot> {
    let owner = match id {
        0 => crate::process::GetCurrentProcessId(),
        id => id,
    };
    let mut new = Snapshot {
        handle: 0,
        owner,
        processes: Vec::new(),
        threads: Vec::new(),
        modules: Vec::new(),
        next: [0; 3],
    };
    if flags & SNAPSHOT_MODULES != 0 {
        let process = open(QUERY_AND_READ, FALSE, owner)?;
        let modules = modules(process);
        // SAFETY: it has just been opened.
        unsafe { NtClose(process) };
        new.modules = modules?;
    }
    if flags & (SNAPSHOT_PROCESSES | SNAPSHOT_THREADS) != 0 {
        new.processes = all()?;
        let threads = new.processes.iter().flat_map(|process| &process.threads);
        new.threads = threads.copied().collect();
    }
    Ok(new)
}

/// The handle is that of an arbitrary object; the list is kept here until it is closed.
#[unsafe(no_mangle)]
pub extern "system" fn CreateToolhelp32Snapshot(flags: u32, id: u32) -> u64 {
    const KNOWN: u32 =
        SNAPSHOT_PROCESSES | SNAPSHOT_THREADS | SNAPSHOT_MODULES | SNAPSHOT_MODULES_32 | 1;
    if flags & KNOWN == 0 {
        fail(error::INVALID_PARAMETER);
        return INVALID_HANDLE;
    }
    let mut new = match snapshot(flags, id) {
        Ok(new) => new,
        Err(error) => {
            finish(Err(error));
            return INVALID_HANDLE;
        }
    };
    // SAFETY: no pointer is passed to it.
    let handle = unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) };
    if handle == 0 {
        return INVALID_HANDLE;
    }
    new.handle = handle;
    SNAPSHOTS.lock().push(new);
    handle
}

/// `CloseHandle` calls it.
pub fn closed(handle: u64) {
    let mut snapshots = SNAPSHOTS.lock();
    let found = snapshots.iter().position(|s| s.handle == handle);
    let removed = found.map(|index| snapshots.swap_remove(index));
    drop(snapshots);
    drop(removed);
}

#[derive(Clone, Copy)]
enum List {
    Processes,
    Threads,
    Modules,
}

/// Gives the first element of a list, or the next one.
fn step<T>(
    handle: u64,
    list: List,
    first: bool,
    get: impl FnOnce(&Snapshot, usize) -> Option<T>,
) -> Option<T> {
    let mut snapshots = SNAPSHOTS.lock();
    let Some(snapshot) = snapshots.iter_mut().find(|s| s.handle == handle) else {
        fail(error::INVALID_HANDLE);
        return None;
    };
    let index = if first {
        0
    } else {
        snapshot.next[list as usize]
    };
    let found = get(snapshot, index);
    match found {
        Some(_) => snapshot.next[list as usize] = index + 1,
        None => {
            fail(error::NO_MORE_FILES);
        }
    }
    found
}

/// Copies a text into a field of fixed size, cut if it does not fit, and ending in a null.
fn fixed<T: Copy + Default, const SIZE: usize>(text: &[T]) -> [T; SIZE] {
    let mut field = [T::default(); SIZE];
    let length = text.len().min(SIZE - 1);
    field[..length].copy_from_slice(&text[..length]);
    field
}

fn narrow(text: &[u16]) -> Vec<u8> {
    String::from_utf16_lossy(text).into_bytes()
}

/// `PROCESSENTRY32`, with the name in `u8` or in `u16`.
#[repr(C)]
pub struct ProcessEntry<T> {
    size: u32,
    usage: u32,
    id: u32,
    heap: u64,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    name: [T; 260],
}

/// `MODULEENTRY32`.
#[repr(C)]
pub struct ModuleEntry<T> {
    size: u32,
    id: u32,
    process: u32,
    global_usage: u32,
    process_usage: u32,
    base: u64,
    base_size: u32,
    handle: u64,
    name: [T; 256],
    path: [T; 260],
}

/// `THREADENTRY32`.
#[repr(C)]
pub struct ThreadEntry {
    size: u32,
    usage: u32,
    id: u32,
    process: u32,
    base_priority: i32,
    delta_priority: i32,
    flags: u32,
}

const _: () = {
    assert!(size_of::<ProcessEntry<u16>>() == 568 && size_of::<ProcessEntry<u8>>() == 304);
    assert!(size_of::<ModuleEntry<u16>>() == 1080 && size_of::<ModuleEntry<u8>>() == 568);
    assert!(size_of::<ThreadEntry>() == 28);
};

unsafe fn step_process<T: Copy + Default>(
    handle: u64,
    target: *mut ProcessEntry<T>,
    first: bool,
    convert: fn(&[u16]) -> Vec<T>,
) -> Bool {
    let size = size_of::<ProcessEntry<T>>() as u32;
    if unsafe { (*target).size } < size {
        return fail(error::BAD_LENGTH);
    }
    let entry = step(handle, List::Processes, first, |snapshot, index| {
        let Process {
            information, name, ..
        } = snapshot.processes.get(index)?;
        // This is what Windows calls the one that counts the idle time of the CPU.
        let idle: Vec<u16> = "[System Process]".encode_utf16().collect();
        let name = if name.is_empty() { &idle } else { name };
        Some(ProcessEntry {
            size,
            usage: 0,
            id: information.id as u32,
            heap: 0,
            module: 0,
            threads: information.threads,
            parent: information.parent as u32,
            priority: information.base_priority as i32,
            flags: 0,
            name: fixed(&convert(name)),
        })
    });
    entry.map_or(FALSE, |entry| {
        unsafe { target.write(entry) };
        TRUE
    })
}

unsafe fn step_module<T: Copy + Default>(
    handle: u64,
    target: *mut ModuleEntry<T>,
    first: bool,
    convert: fn(&[u16]) -> Vec<T>,
) -> Bool {
    let size = size_of::<ModuleEntry<T>>() as u32;
    if unsafe { (*target).size } < size {
        return fail(error::BAD_LENGTH);
    }
    let entry = step(handle, List::Modules, first, |snapshot, index| {
        let module = snapshot.modules.get(index)?;
        Some(ModuleEntry {
            size,
            id: 1,
            process: snapshot.owner,
            global_usage: 1,
            process_usage: 1,
            base: module.base,
            base_size: module.size,
            handle: module.base,
            name: fixed(&convert(module.name())),
            path: fixed(&convert(&module.path)),
        })
    });
    entry.map_or(FALSE, |entry| {
        unsafe { target.write(entry) };
        TRUE
    })
}

macro_rules! steps {
    ($($name:ident: $step:ident($entry:ty, $first:expr, $convert:expr);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(snapshot: u64, target: *mut $entry) -> Bool {
            unsafe { $step(snapshot, target, $first, $convert) }
        }
    )* };
}

steps! {
    Process32First: step_process(ProcessEntry<u8>, true, narrow);
    Process32Next: step_process(ProcessEntry<u8>, false, narrow);
    Process32FirstW: step_process(ProcessEntry<u16>, true, <[u16]>::to_vec);
    Process32NextW: step_process(ProcessEntry<u16>, false, <[u16]>::to_vec);
    Module32First: step_module(ModuleEntry<u8>, true, narrow);
    Module32Next: step_module(ModuleEntry<u8>, false, narrow);
    Module32FirstW: step_module(ModuleEntry<u16>, true, <[u16]>::to_vec);
    Module32NextW: step_module(ModuleEntry<u16>, false, <[u16]>::to_vec);
}

unsafe fn step_thread(handle: u64, target: *mut ThreadEntry, first: bool) -> Bool {
    let size = size_of::<ThreadEntry>() as u32;
    if unsafe { (*target).size } < size {
        return fail(error::BAD_LENGTH);
    }
    let entry = step(handle, List::Threads, first, |snapshot, index| {
        let thread = snapshot.threads.get(index)?;
        Some(ThreadEntry {
            size,
            usage: 0,
            id: thread.id.thread as u32,
            process: thread.id.process as u32,
            base_priority: thread.base_priority,
            delta_priority: 0,
            flags: 0,
        })
    });
    entry.map_or(FALSE, |entry| {
        unsafe { target.write(entry) };
        TRUE
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Thread32First(snapshot: u64, target: *mut ThreadEntry) -> Bool {
    unsafe { step_thread(snapshot, target, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Thread32Next(snapshot: u64, target: *mut ThreadEntry) -> Bool {
    unsafe { step_thread(snapshot, target, false) }
}

// --- `psapi` ---

/// Fills a list with whatever fits. `needed` receives the bytes of all of them.
unsafe fn fill<T: Copy>(items: &[T], target: *mut T, size: u32) {
    let count = items.len().min(size as usize / size_of::<T>());
    unsafe { target.copy_from_nonoverlapping(items.as_ptr(), count) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32EnumProcesses(
    target: *mut u32,
    size: u32,
    written: *mut u32,
) -> Bool {
    finish(all().map(|found| {
        let ids: Vec<u32> = found.iter().map(|p| p.information.id as u32).collect();
        unsafe {
            fill(&ids, target, size);
            // It does not say how many there are, only how many it has given.
            *written = (ids.len() as u32 * 4).min(size & !3);
        }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32EnumProcessModules(
    process: u64,
    target: *mut u64,
    size: u32,
    needed: *mut u32,
) -> Bool {
    finish(modules(process).map(|found| {
        let bases: Vec<u64> = found.iter().map(|module| module.base).collect();
        unsafe {
            fill(&bases, target, size);
            *needed = bases.len() as u32 * 8;
        }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32EnumProcessModulesEx(
    process: u64,
    target: *mut u64,
    size: u32,
    needed: *mut u32,
    _filter: u32,
) -> Bool {
    unsafe { K32EnumProcessModules(process, target, size, needed) }
}

/// The module that starts there; zero is the program.
fn module(process: u64, base: u64) -> Result<Module> {
    let mut found = modules(process)?.into_iter();
    let module = match base {
        0 => found.next(),
        _ => found.find(|module| module.base == base),
    };
    module.ok_or(Status::INVALID_HANDLE)
}

/// Copies a name, cut if it does not fit. Returns how much it has copied, without the null.
unsafe fn give_name<T: Copy + Default>(name: Result<Vec<T>>, target: *mut T, size: u32) -> u32 {
    let name = match name {
        Ok(name) => name,
        Err(error) => return finish(Err(error)) as u32,
    };
    if size == 0 {
        return fail(error::INSUFFICIENT_BUFFER) as u32;
    }
    let length = name.len().min(size as usize - 1);
    unsafe { copy_text(&name[..length], target, size) }
}

fn base_name(process: u64, base: u64) -> Result<Vec<u16>> {
    module(process, base).map(|module| module.name().to_vec())
}

fn file_name(process: u64, base: u64) -> Result<Vec<u16>> {
    match base {
        0 => image_path(process),
        _ => module(process, base).map(|module| module.path),
    }
}

macro_rules! names {
    ($($wide:ident $ansi:ident = $get:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wide(process: u64, module: u64, target: *mut u16, size: u32) -> u32 {
            unsafe { give_name($get(process, module), target, size) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ansi(process: u64, module: u64, target: *mut u8, size: u32) -> u32 {
            unsafe { give_name($get(process, module).map(|name| narrow(&name)), target, size) }
        }
    )* };
}

names! {
    K32GetModuleBaseNameW K32GetModuleBaseNameA = base_name;
    K32GetModuleFileNameExW K32GetModuleFileNameExA = file_name;
}

/// `MODULEINFO`.
#[repr(C)]
pub struct ModuleInformation {
    base: u64,
    size: u32,
    entry: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetModuleInformation(
    process: u64,
    base: u64,
    target: *mut ModuleInformation,
    size: u32,
) -> Bool {
    if (size as usize) < size_of::<ModuleInformation>() {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    finish(module(process, base).map(|module| unsafe {
        *target = ModuleInformation {
            base: module.base,
            size: module.size,
            entry: module.entry,
        }
    }))
}

/// `PROCESS_MEMORY_COUNTERS_EX`; the last field is only given if there is room.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryCounters {
    size: u32,
    page_faults: u32,
    peak_working_set: u64,
    working_set: u64,
    quota: [u64; 4],
    pagefile: u64,
    peak_pagefile: u64,
    private: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetProcessMemoryInfo(
    process: u64,
    target: *mut MemoryCounters,
    size: u32,
) -> Bool {
    const WITHOUT_PRIVATE: usize = size_of::<MemoryCounters>() - 8;
    if (size as usize) < WITHOUT_PRIVATE {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    let counters = ask_process::<VmCounters>(process, process::MEMORY);
    finish(counters.map(|counters| {
        let size = (size as usize).min(size_of::<MemoryCounters>());
        let counters = MemoryCounters {
            size: size as u32,
            page_faults: counters.page_faults as u32,
            peak_working_set: counters.peak_working_set,
            working_set: counters.working_set,
            quota: counters.quota,
            pagefile: counters.pagefile,
            peak_pagefile: counters.peak_pagefile,
            private: counters.private,
        };
        // SAFETY: the caller gives room for that size.
        unsafe {
            ptr::copy_nonoverlapping((&raw const counters).cast::<u8>(), target.cast(), size)
        };
    }))
}

/// `PERFORMANCE_INFORMATION`. Almost everything is counted in pages.
#[repr(C)]
pub struct PerformanceInformation {
    size: u32,
    commit_total: u64,
    commit_limit: u64,
    commit_peak: u64,
    physical_total: u64,
    physical_available: u64,
    cache: u64,
    /// The kernel memory: total, paged and nonpaged.
    kernel: [u64; 3],
    page_size: u64,
    handles: u32,
    processes: u32,
    threads: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetPerformanceInfo(
    target: *mut PerformanceInformation,
    size: u32,
) -> Bool {
    if (size as usize) < size_of::<PerformanceInformation>() {
        return fail(error::BAD_LENGTH);
    }
    let gather = || -> Result<PerformanceInformation> {
        let memory: SystemPerformanceInformation = ask_system(system::PERFORMANCE)?;
        let processes = all()?;
        let basic: SystemBasicInformation = ask_system(system::BASIC)?;
        let kernel = [memory.paged_pool as u64, memory.non_paged_pool as u64];
        Ok(PerformanceInformation {
            size: size_of::<PerformanceInformation>() as u32,
            commit_total: memory.committed_pages as u64,
            commit_limit: memory.commit_limit as u64,
            commit_peak: memory.peak_commitment as u64,
            physical_total: basic.physical_pages as u64,
            physical_available: memory.available_pages as u64,
            cache: memory.cached_pages() as u64,
            kernel: [kernel[0] + kernel[1], kernel[0], kernel[1]],
            page_size: 4096,
            handles: processes.iter().map(|p| p.information.handles).sum(),
            processes: processes.len() as u32,
            threads: processes.iter().map(|p| p.information.threads).sum(),
        })
    };
    finish(gather().map(|information| unsafe { *target = information }))
}

/// `ENUM_PAGE_FILE_INFORMATION`. The sizes are in pages.
#[repr(C)]
pub struct PageFile {
    size: u32,
    reserved: u32,
    total: u64,
    used: u64,
    peak: u64,
}

type PageFileVisitorA = extern "system" fn(u64, *mut PageFile, *const u8) -> Bool;
type PageFileVisitorW = extern "system" fn(u64, *mut PageFile, *const u16) -> Bool;

/// There is at most one. Its name goes with a null.
fn page_file() -> Result<Option<(PageFile, Vec<u16>)>> {
    const HEADER: usize = size_of::<SystemPageFileInformation>();
    // With room for the longest name.
    let mut answer = alloc::vec![0_u64; (HEADER + 0x1_0000).div_ceil(8)];
    let (buffer, room) = (answer.as_mut_ptr(), (8 * answer.len()) as u32);
    let mut size = 0;
    // SAFETY: the room is given, and the name is inside it.
    unsafe {
        NtQuerySystemInformation(system::PAGE_FILE, buffer.cast(), room, &mut size).ok()?;
        if (size as usize) < HEADER {
            return Ok(None);
        }
        let found = &*buffer.cast::<SystemPageFileInformation>();
        let name = slice::from_raw_parts(found.name.buffer, found.name.length as usize / 2);
        let file = PageFile {
            size: size_of::<PageFile>() as u32,
            reserved: 0,
            total: found.total.into(),
            used: found.used.into(),
            peak: found.peak.into(),
        };
        Ok(Some((file, name.iter().copied().chain([0]).collect())))
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn K32EnumPageFilesW(visit: PageFileVisitorW, context: u64) -> Bool {
    let found = page_file().map(|found| {
        if let Some((mut file, name)) = found {
            visit(context, &mut file, name.as_ptr());
        }
    });
    finish(found)
}

#[unsafe(no_mangle)]
pub extern "system" fn K32EnumPageFilesA(visit: PageFileVisitorA, context: u64) -> Bool {
    let found = page_file().map(|found| {
        if let Some((mut file, name)) = found {
            // The name of the file has no accents.
            let name: Vec<u8> = name.iter().map(|&unit| unit as u8).collect();
            visit(context, &mut file, name.as_ptr());
        }
    });
    finish(found)
}

/// In `psapi.dll` they have the same name, without the prefix.
macro_rules! old_names {
    ($($name:ident = $new:ident($($arg:ident: $kind:ty),*) -> $result:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: $kind),*) -> $result {
            // Some of those of the drivers do not touch any pointer.
            #[allow(unused_unsafe)]
            unsafe {
                $new($($arg),*)
            }
        }
    )* };
}

old_names! {
    EnumProcesses = K32EnumProcesses(target: *mut u32, size: u32, written: *mut u32) -> Bool;
    EnumProcessModules = K32EnumProcessModules(process: u64, target: *mut u64, size: u32,
        needed: *mut u32) -> Bool;
    EnumProcessModulesEx = K32EnumProcessModulesEx(process: u64, target: *mut u64, size: u32,
        needed: *mut u32, filter: u32) -> Bool;
    GetModuleBaseNameW = K32GetModuleBaseNameW(process: u64, module: u64, target: *mut u16,
        size: u32) -> u32;
    GetModuleBaseNameA = K32GetModuleBaseNameA(process: u64, module: u64, target: *mut u8,
        size: u32) -> u32;
    GetModuleFileNameExW = K32GetModuleFileNameExW(process: u64, module: u64, target: *mut u16,
        size: u32) -> u32;
    GetModuleFileNameExA = K32GetModuleFileNameExA(process: u64, module: u64, target: *mut u8,
        size: u32) -> u32;
    GetModuleInformation = K32GetModuleInformation(process: u64, module: u64,
        target: *mut ModuleInformation, size: u32) -> Bool;
    GetProcessMemoryInfo = K32GetProcessMemoryInfo(process: u64, target: *mut MemoryCounters,
        size: u32) -> Bool;
    GetPerformanceInfo = K32GetPerformanceInfo(target: *mut PerformanceInformation, size: u32)
        -> Bool;
    EnumDeviceDrivers = K32EnumDeviceDrivers(target: *mut u64, size: u32, needed: *mut u32)
        -> Bool;
    GetProcessImageFileNameW = K32GetProcessImageFileNameW(process: u64, target: *mut u16,
        size: u32) -> u32;
    GetProcessImageFileNameA = K32GetProcessImageFileNameA(process: u64, target: *mut u8,
        size: u32) -> u32;
    GetMappedFileNameW = K32GetMappedFileNameW(process: u64, address: u64, target: *mut u16,
        size: u32) -> u32;
    GetMappedFileNameA = K32GetMappedFileNameA(process: u64, address: u64, target: *mut u8,
        size: u32) -> u32;
    EmptyWorkingSet = K32EmptyWorkingSet(process: u64) -> Bool;
    InitializeProcessForWsWatch = K32InitializeProcessForWsWatch() -> u32;
    GetWsChanges = K32GetWsChanges() -> u32;
    GetWsChangesEx = K32GetWsChangesEx() -> u32;
    GetDeviceDriverFileNameA = K32GetDeviceDriverFileNameA() -> u32;
    EnumPageFilesA = K32EnumPageFilesA(visit: PageFileVisitorA, context: u64) -> Bool;
    EnumPageFilesW = K32EnumPageFilesW(visit: PageFileVisitorW, context: u64) -> Bool;
    QueryWorkingSetEx = K32QueryWorkingSetEx(process: u64, pages: *mut PageInformation,
        size: u32) -> Bool;
    QueryWorkingSet = K32QueryWorkingSet(process: u64, target: *mut u64, size: u32) -> Bool;
    GetDeviceDriverBaseNameW = K32GetDeviceDriverBaseNameW(address: u64, target: *mut u16,
        size: u32) -> u32;
    GetDeviceDriverBaseNameA = K32GetDeviceDriverBaseNameA(address: u64, target: *mut u8,
        size: u32) -> u32;
    GetDeviceDriverFileNameW = K32GetDeviceDriverFileNameW(address: u64, target: *mut u16,
        size: u32) -> u32;
}
