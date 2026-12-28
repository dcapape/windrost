//! Lo que solo usaban los controladores de sonido de antes, que aquí no los hay, y las tareas,
//! que son hilos con otro nombre.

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

/// `MMIOERR_CANNOTOPEN`: solo se leen archivos corrientes, sin quien los cambie por el camino.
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
    // `MMSYSERR_NOTSUPPORTED`, que es lo que contesta un archivo a un mensaje que no conoce.
    NOT_SUPPORTED as i64 => i64 { mmioSendMessage }
}

/// El tamaño del sitio intermedio lo elige `mmioOpen`: cambiarlo no hace falta.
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
    // SAFETY: lo garantiza quien llama.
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
    // SAFETY: lo garantiza quien llama.
    if unsafe { MoveFileA(from, to) } != 0 {
        0
    } else {
        CANNOT
    }
}

/// `MMTIME` con los milisegundos desde que se encendió el equipo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn timeGetSystemTime(target: *mut u32, size: u32) -> u32 {
    const MILLISECONDS: u32 = 1;
    const SIZE: u32 = 12;
    if target.is_null() || size < SIZE {
        return 129; // TIMERR_STRUCT
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        target.write_unaligned(MILLISECONDS);
        target.add(1).write_unaligned(GetTickCount());
    }
    0
}

// --- Tareas ---

#[unsafe(no_mangle)]
pub extern "system" fn mmGetCurrentTask() -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { GetCurrentThreadId() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmTaskCreate(
    start: unsafe extern "system" fn(u64) -> u32,
    handle: *mut u64,
    context: u64,
) -> u32 {
    const NO_MEMORY: u32 = 7;
    // SAFETY: la función la garantiza quien llama.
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
    // SAFETY: no tiene requisitos.
    unsafe { Sleep(0) };
}

/// El semáforo con el que se despierta a un hilo, que se llama como él.
unsafe fn semaphore(thread: u32) -> u64 {
    let mut name = *b"Local\\mmTask00000000\0";
    for (at, place) in name[12..20].iter_mut().enumerate() {
        *place = b"0123456789ABCDEF"[(thread >> (28 - 4 * at) & 15) as usize];
    }
    // SAFETY: el nombre acaba en nulo.
    unsafe { CreateSemaphoreA(0, 0, i32::MAX, name.as_ptr()) }
}

/// Espera a que lo despierten. El semáforo se queda abierto: así un aviso no se pierde aunque
/// llegue entre una espera y otra.
#[unsafe(no_mangle)]
pub extern "system" fn mmTaskBlock(thread: u32) {
    // SAFETY: el semáforo es de aquí.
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
