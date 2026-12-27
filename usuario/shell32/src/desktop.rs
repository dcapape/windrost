//! Lo que en Windows hacen la barra de tareas, el explorador y el registro. mi-os no los
//! tiene: casi todo contesta que no hay.

use crate::lazy::lazy;
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, S_OK};
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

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

lazy! { c"user32.dll":
    fn LoadStringW(module: u64, number: u32, target: *mut u16, size: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ExpandEnvironmentStringsW(source: *const u16, target: *mut u16, size: u32) -> u32;
    fn FreeLibrary(module: u64) -> i32;
    fn LoadLibraryExW(path: *const u16, file: u64, flags: u32) -> u64;
}

/// Un texto de una biblioteca. Devuelve lo que mide, o cero si no está.
unsafe fn load_text(place: &[u16], target: *mut u16, size: u32) -> i32 {
    const AS_DATA: u32 = 2;
    let place = alloc::string::String::from_utf16_lossy(place);
    // Detrás del número puede ir un comentario.
    let place = place.split(';').next().unwrap_or_default();
    let Some((file, number)) = place.rsplit_once(",-") else {
        return 0;
    };
    let Ok(number) = number.trim().parse() else {
        return 0;
    };
    let mut path = [0; 1024];
    let file: Vec<u16> = file.encode_utf16().chain([0]).collect();
    // SAFETY: los textos acaban en nulo, y el sitio lo garantiza quien llama.
    unsafe {
        ExpandEnvironmentStringsW(file.as_ptr(), path.as_mut_ptr(), path.len() as u32);
        let module = LoadLibraryExW(path.as_ptr(), 0, AS_DATA);
        if module == 0 {
            return 0;
        }
        let length = LoadStringW(module, number, target, size as i32);
        FreeLibrary(module);
        length
    }
}

comun::numbered! {
    SHLoadIndirectString: SHLoadIndirectString = 487;
}

/// Un texto que puede estar dentro de una DLL, para cada idioma: `@archivo,-número`. Los
/// demás se devuelven como están.
unsafe extern "system" fn SHLoadIndirectString(
    source: *const u16,
    target: *mut u16,
    size: u32,
    _reserved: u64,
) -> i32 {
    let text = unsafe { units(source) };
    if size == 0 {
        return E_INVALIDARG;
    }
    if let Some(place) = text.strip_prefix(&[b'@' as u16]) {
        return match unsafe { load_text(place, target, size) } {
            0 => E_FAIL,
            _ => S_OK,
        };
    }
    unsafe { put(target, &text[..text.len().min(size as usize - 1)]) };
    S_OK
}
