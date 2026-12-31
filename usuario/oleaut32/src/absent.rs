//! What depends on something windrost does not have, the objects a program leaves for another to find
//! and other assorted functions.

use crate::object::{add_reference, guid, release};
use crate::variant::{VariantChangeType, kind};
use crate::{E_INVALIDARG, S_OK, lazy::lazy};
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

lazy! { c"user32.dll":
    fn GetSysColor(which: i32) -> u32;
}

lazy! { c"gdi32.dll":
    fn GetNearestPaletteIndex(palette: u64, color: u32) -> u32;
}

/// Months in the genitive, for the languages that have them. Without them, the usual ones count.
pub unsafe extern "system" fn GetAltMonthNames(_language: u32, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    S_OK
}

/// The property pages of a control: none is registered.
pub extern "system" fn OleCreatePropertyFrame() -> i32 {
    const NO_CLASS: i32 = 0x8004_0154_u32 as i32;
    NO_CLASS
}

/// A normal color, one of the system ones or one from a palette.
pub unsafe extern "system" fn OleTranslateColor(color: u32, palette: u64, target: *mut u32) -> i32 {
    const SYSTEM: u32 = 0x8000_0000;
    const LAST_SYSTEM: u32 = 30;
    const INDEX: u32 = 0x0100_0000;
    // SAFETY: the caller guarantees it.
    let found = unsafe {
        match color >> 24 {
            0x80 if color & 0xFF_FFFF <= LAST_SYSTEM => GetSysColor((color & !SYSTEM) as i32),
            0 | 2 if palette != 0 => INDEX | GetNearestPaletteIndex(palette, color),
            0..=2 => color,
            _ => return E_INVALIDARG,
        }
    };
    if !target.is_null() {
        // SAFETY: same as above.
        unsafe { *target = found };
    }
    S_OK
}

// --- Running objects ---

/// The class, the object and the number used to remove it. Only this program sees them.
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
    // SAFETY: the caller guarantees it.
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
    // It may call the program.
    drop(active);
    // SAFETY: it is the reference that was stored.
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
    // SAFETY: the caller guarantees it. The object is still registered, so it is alive.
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

/// An argument by its position or by its name, already with the wanted type. They go from last to
/// first, and the named ones, in front.
pub unsafe extern "system" fn DispGetParam(
    parameters: *const Parameters,
    position: u32,
    wanted: u16,
    target: *mut u8,
    wrong: *mut u32,
) -> i32 {
    const NOT_FOUND: i32 = 0x8002_0004_u32 as i32;
    // SAFETY: the caller guarantees it.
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

// --- Ajustes ---

/// Texts are not kept for reuse, so there is nothing to stop keeping.
pub extern "system" fn SetOaNoCache() {}

/// What changes nothing here: each program already has its own classes and libraries.
pub extern "system" fn OaEnablePerUserTLibRegistration() {}

pub extern "system" fn OACleanup() {}

/// Its objects live even if nobody holds them, so the library cannot be released.
pub extern "system" fn DllCanUnloadNow() -> i32 {
    crate::S_FALSE
}

/// The classes here are made with their functions, not with a factory.
pub unsafe extern "system" fn DllGetClassObject(
    _class: *const u8,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    const NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    NOT_AVAILABLE
}

/// Everything is already registered.
pub extern "system" fn DllRegisterServer() -> i32 {
    S_OK
}

static CONVERSION: AtomicU32 = AtomicU32::new(0);

/// Whether the language of the user counts in the conversions that do not say it: here, always.
pub extern "system" fn SetVarConversionLocaleSetting(setting: u32) -> i32 {
    CONVERSION.store(setting, Relaxed);
    S_OK
}

pub unsafe extern "system" fn GetVarConversionLocaleSetting(target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = CONVERSION.load(Relaxed) };
    S_OK
}
