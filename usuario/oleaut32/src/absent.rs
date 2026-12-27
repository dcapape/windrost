//! Lo que depende de algo que mi-os no tiene, como los tipos descritos en un archivo, y los
//! objetos que un programa deja para que otro los encuentre.

use crate::object::{add_reference, guid, release};
use crate::variant::{VariantChangeType, kind};
use crate::{E_INVALIDARG, S_OK, lazy::lazy};
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const NOT_REGISTERED: i32 = 0x8002_801D_u32 as i32;

lazy! { c"user32.dll":
    fn GetSysColor(which: i32) -> u32;
}

lazy! { c"gdi32.dll":
    fn GetNearestPaletteIndex(palette: u64, color: u32) -> u32;
}

/// Los meses en genitivo: solo los hay en algunos idiomas, y el de aquí no es uno.
pub unsafe extern "system" fn GetAltMonthNames(_language: u32, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    S_OK
}

pub unsafe extern "system" fn GetRecordInfoFromTypeInfo(information: u64, target: *mut u64) -> i32 {
    if information == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// Escribir valores con un formato como el de `Format` de Visual Basic no está.
pub extern "system" fn VarTokenizeFormatString(
    _format: u64,
    _tokens: u64,
    _size: i32,
    _first_day: i32,
    _first_week: i32,
    _language: u32,
    _needed: u64,
) -> i32 {
    E_NOTIMPL
}

pub unsafe extern "system" fn VarFormatFromTokens(
    _value: u64,
    _format: u64,
    _tokens: u64,
    _flags: u32,
    target: *mut u64,
    _language: u32,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

pub unsafe extern "system" fn QueryPathOfRegTypeLib(
    _id: u64,
    _major: u16,
    _minor: u16,
    _language: u32,
    target: *mut u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    NOT_REGISTERED
}

pub unsafe extern "system" fn CreateDispTypeInfo(_: u64, _language: u32, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

pub unsafe extern "system" fn CreateStdDispatch(
    _outer: u64,
    _object: u64,
    _information: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

pub unsafe extern "system" fn CreateTypeLib2(_system: u32, _file: u64, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// Las dibujaría la biblioteca de imágenes de COM, que no está.
pub unsafe extern "system" fn OleLoadPicture(
    _stream: u64,
    _size: i32,
    _runs: i32,
    _id: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

pub unsafe extern "system" fn OleCreatePictureIndirect(
    _description: u64,
    _id: u64,
    _owned: i32,
    target: *mut u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// Las hojas de propiedades de un control: ninguna está registrada.
pub extern "system" fn OleCreatePropertyFrame() -> i32 {
    const NO_CLASS: i32 = 0x8004_0154_u32 as i32;
    NO_CLASS
}

/// Un color normal, uno de los del sistema o uno de una paleta.
pub unsafe extern "system" fn OleTranslateColor(color: u32, palette: u64, target: *mut u32) -> i32 {
    const SYSTEM: u32 = 0x8000_0000;
    const LAST_SYSTEM: u32 = 30;
    const INDEX: u32 = 0x0100_0000;
    // SAFETY: lo garantiza quien llama.
    let found = unsafe {
        match color >> 24 {
            0x80 if color & 0xFF_FFFF <= LAST_SYSTEM => GetSysColor((color & !SYSTEM) as i32),
            0 | 2 if palette != 0 => INDEX | GetNearestPaletteIndex(palette, color),
            0..=2 => color,
            _ => return E_INVALIDARG,
        }
    };
    if !target.is_null() {
        // SAFETY: igual que arriba.
        unsafe { *target = found };
    }
    S_OK
}

// --- Objetos en marcha ---

/// La clase, el objeto y con qué número se quita. Solo los ve este programa.
static ACTIVE: Lock<Vec<(u128, u64, u32)>> = Lock::new(Vec::new());

pub unsafe extern "system" fn RegisterActiveObject(
    object: u64,
    class: *const u8,
    _flags: u32,
    cookie: *mut u32,
) -> i32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if object == 0 || class.is_null() || cookie.is_null() {
        return E_INVALIDARG;
    }
    let number = NEXT.fetch_add(1, Relaxed);
    // SAFETY: lo garantiza quien llama.
    unsafe {
        add_reference(object);
        ACTIVE.lock().push((guid(class), object, number));
        *cookie = number;
    }
    S_OK
}

pub extern "system" fn RevokeActiveObject(cookie: u32, _reserved: u64) -> i32 {
    let mut active = ACTIVE.lock();
    let Some(at) = active.iter().position(|one| one.2 == cookie) else {
        return E_INVALIDARG;
    };
    let (_, object, _) = active.remove(at);
    // Puede llamar al programa.
    drop(active);
    // SAFETY: es la referencia que se guardó.
    unsafe { release(object) };
    S_OK
}

pub unsafe extern "system" fn GetActiveObject(
    class: *const u8,
    _reserved: u64,
    target: *mut u64,
) -> i32 {
    const UNAVAILABLE: i32 = 0x8004_01E3_u32 as i32;
    if class.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama. El objeto sigue apuntado, así que vive.
    unsafe {
        *target = 0;
        let class = guid(class);
        let active = ACTIVE.lock();
        let Some(found) = active.iter().rev().find(|one| one.0 == class) else {
            return UNAVAILABLE;
        };
        add_reference(found.1);
        *target = found.1;
    }
    S_OK
}

/// `DISPPARAMS`.
#[repr(C)]
pub struct Parameters {
    values: *const [u64; 3],
    named: *const u32,
    count: u32,
    named_count: u32,
}

/// Un argumento por su posición o por su nombre, ya con el tipo que se quiere. Van del
/// último al primero, y los que llevan nombre, delante.
pub unsafe extern "system" fn DispGetParam(
    parameters: *const Parameters,
    position: u32,
    wanted: u16,
    target: *mut u8,
    wrong: *mut u32,
) -> i32 {
    const NOT_FOUND: i32 = 0x8002_0004_u32 as i32;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(parameters) = parameters.as_ref() else {
            return E_INVALIDARG;
        };
        let (count, named) = (parameters.count, parameters.named_count);
        let index = match position < count.saturating_sub(named) {
            true => Some(count - 1 - position),
            false => (0..named).find(|&at| *parameters.named.add(at as usize) == position),
        };
        let Some(index) = index else {
            return NOT_FOUND;
        };
        let source = parameters.values.add(index as usize).cast();
        target.cast::<[u64; 3]>().write([kind::EMPTY as u64; 3]);
        let done = VariantChangeType(target, source, 0, wanted);
        if done != S_OK && !wrong.is_null() {
            *wrong = index;
        }
        done
    }
}
