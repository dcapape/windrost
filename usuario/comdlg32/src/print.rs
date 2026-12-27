//! Imprimir y preparar la página. En mi-os no hay impresoras: contestan lo mismo que
//! Windows cuando no hay ninguna instalada.

use crate::dialog::wide;
use crate::error::{NO_DEFAULT_PRINTER, STRUCT_SIZE, fail, set};
use crate::native::MessageBoxW;

/// El principio de `PRINTDLG`, igual en sus dos formas.
#[repr(C)]
pub struct Print {
    size: u32,
    owner: u64,
    mode: u64,
    names: u64,
    context: u64,
    flags: u32,
}

/// El principio de `PAGESETUPDLG`.
#[repr(C)]
pub struct Page {
    size: u32,
    owner: u64,
    mode: u64,
    names: u64,
    flags: u32,
}

/// No avisa: solo lo dice el error.
const QUIET: u32 = 0x80;
/// Pide los datos de la impresora de siempre, sin cuadro.
const RETURN_DEFAULT: u32 = 0x400;

fn no_printers(owner: u64, flags: u32) -> i32 {
    const WARNING: u32 = 0x30;
    if flags & (QUIET | RETURN_DEFAULT) == 0 {
        let (text, title) = (
            wide("No hay ninguna impresora instalada."),
            wide("Imprimir"),
        );
        // SAFETY: los textos acaban en nulo.
        unsafe { MessageBoxW(owner, text.as_ptr(), title.as_ptr(), WARNING) };
    }
    fail(NO_DEFAULT_PRINTER)
}

pub unsafe extern "system" fn PrintDlgW(asked: *const Print) -> i32 {
    match unsafe { asked.as_ref() } {
        Some(asked) if asked.size != 0 => no_printers(asked.owner, asked.flags),
        _ => fail(STRUCT_SIZE),
    }
}

pub unsafe extern "system" fn PrintDlgA(asked: *const Print) -> i32 {
    unsafe { PrintDlgW(asked) }
}

pub unsafe extern "system" fn PageSetupDlgW(asked: *const Page) -> i32 {
    match unsafe { asked.as_ref() } {
        Some(asked) if asked.size != 0 => no_printers(asked.owner, asked.flags),
        _ => fail(STRUCT_SIZE),
    }
}

pub unsafe extern "system" fn PageSetupDlgA(asked: *const Page) -> i32 {
    unsafe { PageSetupDlgW(asked) }
}

/// Este da un `HRESULT`.
pub extern "system" fn PrintDlgExW(_asked: u64) -> i32 {
    const E_FAIL: i32 = 0x8000_4005_u32 as i32;
    set(NO_DEFAULT_PRINTER);
    E_FAIL
}

pub extern "system" fn PrintDlgExA(asked: u64) -> i32 {
    PrintDlgExW(asked)
}
