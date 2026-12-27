//! Lo que en Windows hacen la barra de tareas, el explorador y el registro. mi-os no los
//! tiene: casi todo contesta que no hay.

use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, S_OK};
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

/// No hay ningún programa asociado.
const NO_ASSOCIATION: i32 = 0x8007_0483_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoGetMalloc(context: u32, target: *mut u64) -> i32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetMalloc(target: *mut u64) -> i32 {
    unsafe { CoGetMalloc(1, target) }
}

/// No hay zona de avisos: falla, como en Windows cuando no está la barra de tareas.
#[unsafe(no_mangle)]
pub extern "system" fn Shell_NotifyIconW(_message: u32, _data: u64) -> i32 {
    const NOT_SUPPORTED: u32 = 50;
    // SAFETY: no tiene requisitos.
    unsafe { SetLastError(NOT_SUPPORTED) };
    0
}

/// Avisa de un cambio a quien esté mirando la carpeta: nadie, porque no hay explorador.
#[unsafe(no_mangle)]
pub extern "system" fn SHChangeNotify(_event: i32, _flags: u32, _first: u64, _second: u64) {}

/// No hay lista de documentos recientes en la que apuntarlo.
#[unsafe(no_mangle)]
pub extern "system" fn SHAddToRecentDocs(_flags: u32, _item: u64) {}

/// -1: ningún icono lleva otro encima.
#[unsafe(no_mangle)]
pub extern "system" fn SHGetIconOverlayIndexW(_path: u64, _index: i32) -> i32 {
    -1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocQueryStringW(
    _flags: u32,
    _kind: u32,
    name: *const u16,
    _extra: *const u16,
    _target: *mut u16,
    size: *mut u32,
) -> i32 {
    if name.is_null() || size.is_null() {
        return E_INVALIDARG;
    }
    NO_ASSOCIATION
}

/// Con qué nombre agrupa la barra de tareas las ventanas del programa.
static APPLICATION: Lock<Vec<u16>> = Lock::new(Vec::new());

/// Nadie lo usa todavía, pero el programa puede volver a preguntarlo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetCurrentProcessExplicitAppUserModelID(name: *const u16) -> i32 {
    const LONGEST: usize = 128;
    let name = unsafe { units(name) };
    if name.is_empty() || name.len() > LONGEST {
        return E_INVALIDARG;
    }
    *APPLICATION.lock() = name.to_vec();
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentProcessExplicitAppUserModelID(
    target: *mut *mut u16,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let name = APPLICATION.lock().clone();
    unsafe {
        *target = ptr::null_mut();
        if name.is_empty() {
            return E_FAIL;
        }
        *target = allocated(&name);
        match (*target).is_null() {
            true => E_OUTOFMEMORY,
            false => S_OK,
        }
    }
}

/// No hay barra de tareas a la que preguntar.
#[unsafe(no_mangle)]
pub extern "system" fn SHAppBarMessage(_message: u32, _data: u64) -> usize {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn Shell_NotifyIconGetRect(_icon: u64, _target: u64) -> i32 {
    E_FAIL
}

/// Se puede molestar a quien usa el equipo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryUserNotificationState(state: *mut u32) -> i32 {
    const ACCEPTS_NOTIFICATIONS: u32 = 5;
    unsafe { *state = ACCEPTS_NOTIFICATIONS };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPropertyStoreForWindow(
    _window: u64,
    _interface: u64,
    target: *mut u64,
) -> i32 {
    unsafe { *target = 0 };
    E_FAIL
}

/// Un texto que puede estar dentro de una DLL (`@archivo,-número`). Esos no se buscan;
/// los demás se devuelven como están.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHLoadIndirectString(
    source: *const u16,
    target: *mut u16,
    size: u32,
    _reserved: u64,
) -> i32 {
    let text = unsafe { units(source) };
    if text.first() == Some(&(b'@' as u16)) {
        return E_FAIL;
    }
    if size == 0 {
        return E_INVALIDARG;
    }
    unsafe { put(target, &text[..text.len().min(size as usize - 1)]) };
    S_OK
}
