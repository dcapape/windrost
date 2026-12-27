//! Estaciones y escritorios. Hay uno de cada, donde están todos los programas: se abren por su
//! nombre, y no se pueden hacer otros.

use crate::native::*;
use crate::system::{GetProcessWindowStation, GetThreadDesktop, GetUserObjectInformationW};
use crate::text::{is_number, lower, units, wide};
use crate::{Bool, FALSE, TRUE};
use alloc::string::String;
use alloc::vec::Vec;

const STATION: &str = "WinSta0";
const DESKTOP: &str = "Default";

fn station() -> u64 {
    GetProcessWindowStation()
}

fn desktop() -> u64 {
    GetThreadDesktop(0)
}

fn is_named(name: *const u16, expected: &str) -> bool {
    let expected: Vec<u16> = expected.encode_utf16().collect();
    // SAFETY: quien llama da un texto acabado en nulo, o nada.
    lower(unsafe { units(name) }) == lower(&expected)
}

/// El objeto si es el que hay. Si no, el error de cuando no existe.
fn open(name: *const u16, expected: &str, object: u64) -> u64 {
    const NOT_FOUND: u32 = 2;
    if is_named(name, expected) {
        return object;
    }
    set_error(NOT_FOUND);
    0
}

/// Hacer el que ya hay lo abre. Para otros no hay permiso, como en una cuenta limitada.
fn make(name: *const u16, expected: &str, object: u64) -> u64 {
    const ACCESS_DENIED: u32 = 5;
    if is_named(name, expected) {
        return object;
    }
    set_error(ACCESS_DENIED);
    0
}

fn is_object(object: u64, expected: u64) -> Bool {
    if object == expected {
        return TRUE;
    }
    set_error(error::INVALID_HANDLE);
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenWindowStationW(name: *const u16, _inherit: Bool, _access: u32) -> u64 {
    open(name, STATION, station())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenWindowStationA(
    name: *const u8,
    inherit: Bool,
    access: u32,
) -> u64 {
    OpenWindowStationW(unsafe { wide(name) }.as_ptr(), inherit, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateWindowStationW(
    name: *const u16,
    _flags: u32,
    _access: u32,
    _security: u64,
) -> u64 {
    make(name, STATION, station())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWindowStationA(
    name: *const u8,
    flags: u32,
    access: u32,
    security: u64,
) -> u64 {
    let name = unsafe { wide(name) };
    CreateWindowStationW(name.as_ptr(), flags, access, security)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessWindowStation(object: u64) -> Bool {
    is_object(object, station())
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseWindowStation(object: u64) -> Bool {
    is_object(object, station())
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenDesktopW(
    name: *const u16,
    _flags: u32,
    _inherit: Bool,
    _access: u32,
) -> u64 {
    open(name, DESKTOP, desktop())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenDesktopA(
    name: *const u8,
    flags: u32,
    inherit: Bool,
    access: u32,
) -> u64 {
    OpenDesktopW(unsafe { wide(name) }.as_ptr(), flags, inherit, access)
}

/// El que se ve en la pantalla.
#[unsafe(no_mangle)]
pub extern "system" fn OpenInputDesktop(_flags: u32, _inherit: Bool, _access: u32) -> u64 {
    desktop()
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateDesktopW(
    name: *const u16,
    _device: u64,
    _mode: u64,
    _flags: u32,
    _access: u32,
    _security: u64,
) -> u64 {
    make(name, DESKTOP, desktop())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDesktopA(
    name: *const u8,
    device: u64,
    mode: u64,
    flags: u32,
    access: u32,
    security: u64,
) -> u64 {
    let name = unsafe { wide(name) };
    CreateDesktopW(name.as_ptr(), device, mode, flags, access, security)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadDesktop(object: u64) -> Bool {
    is_object(object, desktop())
}

#[unsafe(no_mangle)]
pub extern "system" fn SwitchDesktop(object: u64) -> Bool {
    is_object(object, desktop())
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseDesktop(object: u64) -> Bool {
    is_object(object, desktop())
}

type Told = unsafe extern "system" fn(*const u16, u64) -> Bool;

fn tell(name: &str, told: Told, parameter: u64) -> Bool {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: es la función del programa, y el nombre vive hasta que vuelve.
    unsafe { told(name.as_ptr(), parameter) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumWindowStationsW(told: Told, parameter: u64) -> Bool {
    tell(STATION, told, parameter)
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumDesktopsW(object: u64, told: Told, parameter: u64) -> Bool {
    match object == 0 || object == station() {
        true => tell(DESKTOP, told, parameter),
        false => is_object(object, station()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDesktopWindows(
    object: u64,
    told: unsafe extern "system" fn(u64, u64) -> Bool,
    parameter: u64,
) -> Bool {
    if object != 0 && is_object(object, desktop()) == FALSE {
        return FALSE;
    }
    unsafe { crate::window::EnumWindows(told, parameter) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserObjectInformationA(
    object: u64,
    what: i32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    const NAME: i32 = 2;
    const KIND: i32 = 3;
    if !matches!(what, NAME | KIND) {
        return unsafe { GetUserObjectInformationW(object, what, target, size, needed) };
    }
    let mut text = [0u16; 32];
    let mut bytes = 0;
    let room = size_of_val(&text) as u32;
    // SAFETY: lo garantiza quien llama; los nombres que hay son cortos.
    unsafe {
        let wide = text.as_mut_ptr().cast();
        GetUserObjectInformationW(object, what, wide, room, &mut bytes);
        let text = String::from_utf16_lossy(&text[..bytes as usize / 2]);
        if !needed.is_null() {
            *needed = text.len() as u32;
        }
        if target.is_null() || (size as usize) < text.len() {
            set_error(error::INSUFFICIENT_BUFFER);
            return FALSE;
        }
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
    }
    TRUE
}

/// Solo se pueden cambiar las opciones, que aquí no cambian nada.
#[unsafe(no_mangle)]
pub extern "system" fn SetUserObjectInformationW(
    object: u64,
    what: i32,
    _data: u64,
    _size: u32,
) -> Bool {
    const FLAGS: i32 = 1;
    if what != FLAGS {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    (object == station() || is_object(object, desktop()) != FALSE) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn SetUserObjectInformationA(
    object: u64,
    what: i32,
    data: u64,
    size: u32,
) -> Bool {
    SetUserObjectInformationW(object, what, data, size)
}

/// Un nombre que puede ser también un número pequeño, convertido.
pub unsafe fn wide_name(name: u64) -> (Vec<u16>, u64) {
    if is_number(name) {
        return (Vec::new(), name);
    }
    let text = unsafe { wide(name as *const u8) };
    let address = text.as_ptr() as u64;
    (text, address)
}
