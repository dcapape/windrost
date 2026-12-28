//! Impresión, con las funciones de `winspool.drv`. No hay impresoras, así que ningún contexto
//! es de una y nada de esto puede funcionar: lo dicen como un Windows que no tiene ninguna.

use crate::objects::table;
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, TRUE, fail};

const FAILED: i32 = -1;

/// El número del documento, si hubiera dónde imprimirlo.
#[unsafe(no_mangle)]
pub extern "system" fn StartDocW(context: u64, _document: u64) -> i32 {
    if table().context(context).is_none() {
        fail(INVALID_HANDLE);
    }
    FAILED
}

/// Sin un documento empezado, no hay páginas que empezar ni que terminar.
macro_rules! without_document {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(_context: u64) -> i32 {
            fail(INVALID_HANDLE);
            FAILED
        }
    )* };
}

without_document! { StartPage EndPage EndDoc AbortDoc }

// `winspool.drv`.

const FILE_NOT_FOUND: u32 = 2;
const INVALID_PRINTER_NAME: u32 = 1801;

/// Una lista vacía, que se consigue siempre.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumPrintersW(
    _flags: u32,
    _name: *const u16,
    _level: u32,
    _target: *mut u8,
    _size: u32,
    needed: *mut u32,
    count: *mut u32,
) -> Bool {
    if needed.is_null() || count.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { (*needed, *count) = (0, 0) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenPrinterW(
    _name: *const u16,
    printer: *mut u64,
    _defaults: u64,
) -> Bool {
    if printer.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *printer = 0 };
    fail(INVALID_PRINTER_NAME)
}

#[unsafe(no_mangle)]
pub extern "system" fn ClosePrinter(_printer: u64) -> Bool {
    fail(INVALID_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPrinterW(
    _printer: u64,
    _level: u32,
    _target: u64,
    _size: u32,
    _needed: u64,
) -> Bool {
    fail(INVALID_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPrinterDriverW(
    _printer: u64,
    _environment: u64,
    _level: u32,
    _target: u64,
    _size: u32,
    _needed: u64,
) -> Bool {
    fail(INVALID_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn DocumentPropertiesW(
    _window: u64,
    _printer: u64,
    _name: u64,
    _output: u64,
    _input: u64,
    _mode: u32,
) -> i32 {
    fail(INVALID_HANDLE);
    FAILED
}

#[unsafe(no_mangle)]
pub extern "system" fn DeviceCapabilitiesW(
    _name: u64,
    _port: u64,
    _what: u16,
    _output: u64,
    _mode: u64,
) -> i32 {
    fail(INVALID_PRINTER_NAME);
    FAILED
}

/// No hay ninguna que sea la de siempre.
pub extern "system" fn GetDefaultPrinterW(_name: u64, _size: u64) -> Bool {
    fail(FILE_NOT_FOUND);
    FALSE
}

comun::numbered! {
    GetDefaultPrinterW: GetDefaultPrinterW = 203;
}
