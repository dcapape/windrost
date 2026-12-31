//! Reads the page that the system shares with all the programs, as those made with Go do, and calls
//! what `ntdll` needs for the largest ones to start, and those made with Go to wait. It ends with 0 if everything is right.

#![no_std]
#![no_main]

use comun::nt::{CURRENT_PROCESS, Status, UnicodeString, WINDOWS_VERSION};
use core::ptr;
use programas::{say, w};

programas::comun::crt!();

const PAGE: u64 = 0x7FFE_0000;
const INTERRUPT_TIME: u64 = PAGE + 0x008;
const SYSTEM_TIME: u64 = PAGE + 0x014;

#[repr(C)]
struct RelativeName {
    name: UnicodeString,
    folder: u64,
    reference: u64,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlFreeUnicodeString(string: *mut UnicodeString);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateIoCompletionPort(file: u64, port: u64, key: u64, threads: u32) -> u64;
    fn CreateThread(s: u64, n: u64, f: Routine, arg: u64, flags: u32, id: u64) -> u64;
    fn CreateWaitableTimerW(security: u64, manual: i32, name: *const u16) -> u64;
    fn GetQueuedCompletionStatusEx(
        port: u64,
        entries: *mut Entry,
        capacity: u32,
        count: *mut u32,
        ms: u32,
        alertable: i32,
    ) -> i32;
    fn GetExitCodeThread(thread: u64, code: *mut u32) -> i32;
    fn SetEvent(event: u64) -> i32;
    fn SetWaitableTimer(t: u64, due: *const i64, period: i32, f: u64, a: u64, r: i32) -> i32;
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn CreateEventW(security: u64, manual: i32, set: i32, name: *const u16) -> u64;
    fn CompareObjectHandles(a: u64, b: u64) -> i32;
    fn DuplicateHandle(p: u64, h: u64, q: u64, t: *mut u64, a: u32, i: i32, o: u32) -> i32;
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn GetSystemTimeAsFileTime(time: *mut i64);
    fn GetTickCount64() -> u64;
    fn Sleep(ms: u32);
    fn VirtualProtect(address: u64, size: u64, protection: u32, old: *mut u32) -> i32;
}

type Convert = unsafe extern "system" fn(
    *const u16,
    *mut UnicodeString,
    *mut *mut u16,
    *mut RelativeName,
) -> Status;
/// `OVERLAPPED_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Entry {
    key: u64,
    context: u64,
    status: u64,
    information: u64,
}
type Create = unsafe extern "system" fn(*mut u64, u32, u64) -> Status;
type Associate = unsafe extern "system" fn(u64, u64, u64, u64, u64, u32, u64, *mut u8) -> Status;
type Cancel = unsafe extern "system" fn(u64, u8) -> Status;
type Release = unsafe extern "system" fn(*mut RelativeName);

fn read<T>(address: u64) -> T {
    // SAFETY: the page is always there, and can be read.
    unsafe { ptr::with_exposed_provenance::<T>(address as usize).read_unaligned() }
}

fn times() -> bool {
    const MS: i64 = 10_000;
    /// The page only changes on each tick, and the program may be stopped in between.
    const MARGIN: i64 = 200 * MS;
    let mut now = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    let system = (read::<i64>(SYSTEM_TIME) - now).abs() < MARGIN;
    // SAFETY: it only returns a number.
    let since_boot = unsafe { GetTickCount64() } as i64 * MS;
    let interrupt = (read::<i64>(INTERRUPT_TIME) - since_boot).abs() < MARGIN;
    let halves = [INTERRUPT_TIME, SYSTEM_TIME]
        .iter()
        .all(|&at| (0..100_000).any(|_| read::<u32>(at + 4) == read::<u32>(at + 8)));

    let before: [i64; 2] = [read(INTERRUPT_TIME), read(SYSTEM_TIME)];
    // SAFETY: it only waits.
    unsafe { Sleep(50) };
    let after: [i64; 2] = [read(INTERRUPT_TIME), read(SYSTEM_TIME)];
    let moves = (0..2).all(|i| (30 * MS..5000 * MS).contains(&(after[i] - before[i])));
    let mut last = 0;
    let forward = (0..1_000_000).all(|_| {
        let now: i64 = read(INTERRUPT_TIME);
        core::mem::replace(&mut last, now) <= now
    });
    say!("hora: {system} {interrupt} {halves} {moves} {forward}");
    system && interrupt && halves && moves && forward
}

fn facts() -> bool {
    let version: [u32; 3] = [read(PAGE + 0x26C), read(PAGE + 0x270), read(PAGE + 0x260)];
    let root: [u16; 11] = read(PAGE + 0x30);
    let is_root = root.into_iter().eq("C:\\Windows\0".encode_utf16());
    // Nobody can change it.
    const READ_WRITE: u32 = 4;
    // SAFETY: the page is not touched if it is refused, and it has to be.
    let is_safe = unsafe { VirtualProtect(PAGE, 0x1000, READ_WRITE, &mut 0) } == 0;
    say!("datos: {version:?} {is_root} {is_safe}");
    version == WINDOWS_VERSION && is_root && is_safe
}

fn handles() -> bool {
    const SAME_ACCESS: u32 = 2;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let [one, other] = [(); 2].map(|()| CreateEventW(0, 0, 0, ptr::null()));
        let mut copy = 0;
        DuplicateHandle(
            CURRENT_PROCESS,
            one,
            CURRENT_PROCESS,
            &mut copy,
            0,
            0,
            SAME_ACCESS,
        );
        let same = copy != one && CompareObjectHandles(one, copy) != 0;
        let different = CompareObjectHandles(one, other) == 0;
        [one, other, copy].map(|handle| CloseHandle(handle));
        say!("identificadores: {same} {different}");
        same && different
    }
}

fn names() -> bool {
    // SAFETY: the functions have those arguments, and the pointers are valid during the calls.
    unsafe {
        let library = GetModuleHandleW(w("ntdll.dll").ptr());
        let find = |name: &[u8]| GetProcAddress(library, name.as_ptr());
        let convert = find(b"RtlDosPathNameToRelativeNtPathName_U_WithStatus\0");
        let release = find(b"RtlReleaseRelativeName\0");
        if convert == 0 || release == 0 || find(b"NtCompareObjects\0") == 0 {
            say!("nombres: faltan funciones");
            return false;
        }
        let convert: Convert = core::mem::transmute(convert);
        let release: Release = core::mem::transmute(release);
        let mut full = core::mem::zeroed::<UnicodeString>();
        let mut relative = core::mem::MaybeUninit::<RelativeName>::uninit();
        let path = w(r"C:\Windows\..\Temp");
        let status = convert(
            path.ptr(),
            &mut full,
            ptr::null_mut(),
            relative.as_mut_ptr(),
        );
        if status != Status::SUCCESS {
            say!("nombres: {:#x}", status.0);
            return false;
        }
        let text = core::slice::from_raw_parts(full.buffer, full.length as usize / 2);
        let right = text.iter().copied().eq(r"\??\C:\Temp".encode_utf16());
        let relative = relative.assume_init_mut();
        let is_empty = relative.name.length == 0 && relative.folder == 0;
        release(relative);
        RtlFreeUnicodeString(&mut full);
        say!("nombres: {right} {is_empty}");
        right && is_empty
    }
}

type Routine = extern "system" fn(u64) -> u32;

/// What the port notifies within that time.
fn next(port: u64, ms: u32) -> Option<u64> {
    let mut entries = [Entry::default(); 4];
    let mut count = 0;
    // SAFETY: the pointers are valid during the call.
    let ok =
        unsafe { GetQueuedCompletionStatusEx(port, entries.as_mut_ptr(), 4, &mut count, ms, 0) };
    (ok != 0 && count == 1).then_some(entries[0].key)
}

/// Waits in another thread, so that what it waits for is associated afterwards.
extern "system" fn waiter(port: u64) -> u32 {
    next(port, 5000).unwrap_or(0) as u32
}

/// Ports that are notified of events and timers.
fn waits() -> bool {
    // SAFETY: the functions have those arguments, and the pointers are valid during the calls.
    unsafe {
        let library = GetModuleHandleW(w("ntdll.dll").ptr());
        let find = |name: &[u8]| GetProcAddress(library, name.as_ptr());
        let create: Create = core::mem::transmute(find(b"NtCreateWaitCompletionPacket\0"));
        let associate: Associate = core::mem::transmute(find(b"NtAssociateWaitCompletionPacket\0"));
        let cancel: Cancel = core::mem::transmute(find(b"NtCancelWaitCompletionPacket\0"));
        let port = CreateIoCompletionPort(u64::MAX, 0, 0, 0);
        let event = CreateEventW(0, 0, 0, ptr::null());
        let timer = CreateWaitableTimerW(0, 0, ptr::null());
        let mut packet = 0;
        let mut signaled = 9;
        let created = create(&mut packet, 0x1000_0000, 0) == Status::SUCCESS;
        let mut join = |object, key| {
            let status = associate(packet, port, object, key, 0, 0, 0, &mut signaled);
            (status, signaled)
        };
        let unused = cancel(packet, 1) == Status::CANCELLED;

        // It notifies once, and turns the event off.
        let first = join(event, 1) == (Status::SUCCESS, 0)
            && join(event, 2).0 == Status::INVALID_PARAMETER
            && next(port, 0).is_none()
            && SetEvent(event) != 0
            && next(port, 1000) == Some(1)
            && WaitForSingleObject(event, 0) != 0
            && cancel(packet, 1) == Status::CANCELLED;

        // Already active.
        SetEvent(event);
        let active = join(event, 3) == (Status::SUCCESS, 1)
            && cancel(packet, 0) == Status::PENDING
            && cancel(packet, 1) == Status::SUCCESS
            && next(port, 0).is_none();

        // Cancelled: the event stays for whoever wants it.
        let cancelled = join(event, 4) == (Status::SUCCESS, 0)
            && cancel(packet, 1) == Status::SUCCESS
            && SetEvent(event) != 0
            && next(port, 0).is_none()
            && WaitForSingleObject(event, 0) == 0;

        // Of what someone who is already waiting did not know.
        let thread = CreateThread(0, 0, waiter, port, 0, 0);
        Sleep(50);
        SetWaitableTimer(timer, &-300_000, 0, 0, 0, 0);
        let mut code = 0;
        let late = join(timer, 5) == (Status::SUCCESS, 0)
            && WaitForSingleObject(thread, 3000) == 0
            && GetExitCodeThread(thread, &mut code) != 0
            && code == 5;
        [thread, port, event, timer, packet].map(|handle| CloseHandle(handle));
        say!("avisos: {created} {unused} {first} {active} {cancelled} {late}");
        created && unused && first && active && cancelled && late
    }
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> u32 {
    let results = [times(), facts(), handles(), names(), waits()];
    results.contains(&false) as u32
}
