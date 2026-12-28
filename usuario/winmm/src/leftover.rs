//! What only the old sound drivers used, which do not exist here, and tasks, which are threads
//! under another name.

use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        context: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn GetCurrentThreadId() -> u32;
    fn GetTickCount() -> u32;
    fn MoveFileA(from: *const u8, to: *const u8) -> i32;
    fn MoveFileW(from: *const u16, to: *const u16) -> i32;
}

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

/// `MMIOERR_CANNOTOPEN`: only ordinary files are read, with nobody changing them along the way.
const CANNOT: u32 = 256 + 2;
const NOT_SUPPORTED: u32 = 8;

answers! {
    0 => u64 {
        GetDriverModuleHandle mciGetYieldProc mciGetDriverData mciGetCreatorTask
        mmioInstallIOProcA mmioInstallIOProcW
    }
    0 => u32 {
        DriverCallback mciGetDeviceIDFromElementIDA mciGetDeviceIDFromElementIDW mciDriverYield
        mciDriverNotify mciFreeCommandResource mciSetDriverData mciSetYieldProc mmDrvInstall
        joyConfigChanged
    }
    // `MCI_NO_COMMAND_TABLE`
    u32::MAX => u32 { mciLoadCommandResource }
    NOT_SUPPORTED => u32 { midiOutCacheDrumPatches midiOutCachePatches }
    // `MMSYSERR_NOTSUPPORTED`, which is what a file answers to a message it does not know.
    NOT_SUPPORTED as i64 => i64 { mmioSendMessage }
}

/// `mmioOpen` chooses the size of the intermediate buffer: there is no need to change it.
#[unsafe(no_mangle)]
pub extern "system" fn mmioSetBuffer(file: u64, _data: u64, _size: i32, _flags: u32) -> u32 {
    if file == 0 { crate::INVALID_HANDLE } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioRenameW(
    from: *const u16,
    to: *const u16,
    _information: u64,
    _flags: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    if unsafe { MoveFileW(from, to) } != 0 {
        0
    } else {
        CANNOT
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioRenameA(
    from: *const u8,
    to: *const u8,
    _information: u64,
    _flags: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    if unsafe { MoveFileA(from, to) } != 0 {
        0
    } else {
        CANNOT
    }
}

/// `MMTIME` with the milliseconds since the computer was turned on.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn timeGetSystemTime(target: *mut u32, size: u32) -> u32 {
    const MILLISECONDS: u32 = 1;
    const SIZE: u32 = 12;
    if target.is_null() || size < SIZE {
        return 129; // TIMERR_STRUCT
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        target.write_unaligned(MILLISECONDS);
        target.add(1).write_unaligned(GetTickCount());
    }
    0
}

// --- Tareas ---

#[unsafe(no_mangle)]
pub extern "system" fn mmGetCurrentTask() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { GetCurrentThreadId() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmTaskCreate(
    start: unsafe extern "system" fn(u64) -> u32,
    handle: *mut u64,
    context: u64,
) -> u32 {
    const NO_MEMORY: u32 = 7;
    // SAFETY: the caller guarantees the function.
    unsafe {
        let thread = CreateThread(0, 0, start, context, 0, ptr::null_mut());
        if thread == 0 {
            return NO_MEMORY;
        }
        match handle.is_null() {
            true => _ = CloseHandle(thread),
            false => *handle = thread,
        }
    }
    0
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn Sleep(ms: u32);
    fn WaitForSingleObject(object: u64, ms: u32) -> u32;
    fn CreateSemaphoreA(security: u64, count: i32, maximum: i32, name: *const u8) -> u64;
    fn ReleaseSemaphore(semaphore: u64, count: i32, previous: *mut i32) -> i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn mmTaskYield() {
    // SAFETY: it has no requirements.
    unsafe { Sleep(0) };
}

/// The semaphore a thread is woken with, which is named after it.
unsafe fn semaphore(thread: u32) -> u64 {
    let mut name = *b"Local\\mmTask00000000\0";
    for (at, place) in name[12..20].iter_mut().enumerate() {
        *place = b"0123456789ABCDEF"[(thread >> (28 - 4 * at) & 15) as usize];
    }
    // SAFETY: the name ends in a null.
    unsafe { CreateSemaphoreA(0, 0, i32::MAX, name.as_ptr()) }
}

/// Waits to be woken. The semaphore stays open: this way a notification is not lost even if it
/// arrives between one wait and another.
#[unsafe(no_mangle)]
pub extern "system" fn mmTaskBlock(thread: u32) {
    // SAFETY: the semaphore is from here.
    unsafe {
        let waited = semaphore(thread);
        WaitForSingleObject(waited, u32::MAX);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn mmTaskSignal(thread: u32) -> i32 {
    // SAFETY: igual.
    unsafe { ReleaseSemaphore(semaphore(thread), 1, ptr::null_mut()) }
}
