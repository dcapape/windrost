//! La corriente y la memoria física: mi-os no se suspende ni usa la batería, y no quita
//! memoria a los programas, así que casi todo está ya como lo piden.

use crate::memory::{VirtualAlloc, VirtualProtect};
use crate::sync::{CreateEventW, WaitForSingleObject};
use crate::{Bool, TRUE, error, fail};
use comun::user::Lock;
use core::ptr;

/// `SYSTEM_POWER_STATUS`.
#[repr(C)]
pub struct PowerStatus {
    is_plugged: u8,
    battery: u8,
    percent: u8,
    is_saving: u8,
    /// Lo que queda y lo que dura llena, en segundos.
    left: u32,
    full: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemPowerStatus(target: *mut PowerStatus) -> Bool {
    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u32 = u32::MAX;
    unsafe {
        target.write(PowerStatus {
            is_plugged: 1,
            battery: NO_BATTERY,
            percent: u8::MAX,
            is_saving: 0,
            left: UNKNOWN,
            full: UNKNOWN,
        });
    }
    TRUE
}

/// Un aviso sin nombre, solo para que haya algo que cerrar con `CloseHandle`.
fn event(is_set: bool) -> u64 {
    // SAFETY: no se le pasa ningún puntero.
    unsafe { CreateEventW(ptr::null(), TRUE, is_set as Bool, ptr::null()) }
}

/// Pedir que no se suspenda el equipo o no se apague la pantalla: nunca lo hacen.
#[unsafe(no_mangle)]
pub extern "system" fn PowerCreateRequest(_reason: u64) -> u64 {
    event(false)
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerSetRequest(_request: u64, _kind: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerClearRequest(_request: u64, _kind: u32) -> Bool {
    TRUE
}

/// Avisa cuando falta memoria (0) o cuando sobra (1). Aquí nunca se dice que falte.
#[unsafe(no_mangle)]
pub extern "system" fn CreateMemoryResourceNotification(kind: u32) -> u64 {
    match kind {
        0 | 1 => event(kind == 1),
        _ => fail(error::INVALID_PARAMETER) as u64,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryMemoryResourceNotification(
    notification: u64,
    is_so: *mut Bool,
) -> Bool {
    const FAILED: u32 = u32::MAX;
    let state = WaitForSingleObject(notification, 0);
    unsafe { *is_so = (state == 0) as Bool };
    (state != FAILED) as Bool
}

/// Es solo un consejo: las páginas llegan cuando se usan.
#[unsafe(no_mangle)]
pub extern "system" fn PrefetchVirtualMemory(
    _process: u64,
    _count: usize,
    _ranges: u64,
    _flags: u32,
) -> Bool {
    TRUE
}

/// Lo que un programa puede ocupar no tiene límite.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessWorkingSetSizeEx(
    _process: u64,
    least: *mut usize,
    most: *mut usize,
    flags: *mut u32,
) -> Bool {
    /// Los que trae Windows si no se cambian.
    const LEAST: usize = 200 << 10;
    const MOST: usize = 1380 << 10;
    /// Son orientativos.
    const NOT_ENFORCED: u32 = 0b1010;
    unsafe {
        *least = LEAST;
        *most = MOST;
        if !flags.is_null() {
            *flags = NOT_ENFORCED;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessWorkingSetSizeEx(
    _process: u64,
    _least: usize,
    _most: usize,
    _flags: u32,
) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn K32EmptyWorkingSet(_process: u64) -> Bool {
    TRUE
}

/// Hace que los demás procesadores terminen de escribir lo que tengan a medias. Cambiar los
/// permisos de una página que está en uso les obliga a pararse, y pararse vale.
#[unsafe(no_mangle)]
pub extern "system" fn FlushProcessWriteBuffers() {
    const COMMIT: u32 = 0x3000;
    const READ_ONLY: u32 = 2;
    const READ_WRITE: u32 = 4;
    const PAGE: u64 = 4096;
    static PAGE_USED: Lock<u64> = Lock::new(0);
    let mut page = PAGE_USED.lock();
    if *page == 0 {
        *page = VirtualAlloc(0, PAGE, COMMIT, READ_WRITE);
    }
    let mut old = 0;
    // SAFETY: la página es solo de aquí, y se escribe mientras se puede.
    unsafe {
        if *page != 0 {
            ptr::write_volatile(*page as *mut u8, 1);
        }
        VirtualProtect(*page, PAGE, READ_ONLY, &mut old);
        VirtualProtect(*page, PAGE, READ_WRITE, &mut old);
    }
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
}

/// Hace que otro hilo deje de esperar a una tubería o a una consola. Las del disco no esperan.
#[unsafe(no_mangle)]
pub extern "system" fn CancelSynchronousIo(thread: u64) -> Bool {
    let mut io = comun::nt::IoStatus::default();
    // SAFETY: si el identificador no es válido, el núcleo lo rechaza.
    crate::check(unsafe {
        crate::native::NtCancelSynchronousIoFile(thread, core::ptr::null(), &mut io)
    })
}
