//! Cómo se escriben los valores de COM para mandárselos a otro programa (`BSTR_User*`): lo
//! que describe MS-OAUT. Los textos se escriben; los demás no, porque ninguna llamada sale
//! del programa y nadie llega a pedirlo.

use crate::{SysAllocStringByteLen, SysFreeString, SysStringByteLen};
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const u64);
}

/// Tres números: cuántas letras hay reservadas, los bytes y cuántas letras van.
const HEADER: usize = 12;
/// Lo que se pone en los bytes de un texto nulo.
const NONE: u32 = u32::MAX;

unsafe extern "system" fn text_size(_flags: u64, start: u32, text: *const *const u16) -> u32 {
    // SAFETY: lo garantiza quien llama.
    let bytes = unsafe { SysStringByteLen(*text) };
    start.next_multiple_of(4) + HEADER as u32 + bytes.next_multiple_of(2)
}

fn aligned(place: *mut u8) -> *mut u8 {
    place.wrapping_add(place.align_offset(4))
}

unsafe extern "system" fn text_write(
    _flags: u64,
    target: *mut u8,
    text: *const *const u16,
) -> *mut u8 {
    // SAFETY: quien llama ha reservado lo que dice `text_size`.
    unsafe {
        let target = aligned(target);
        let bytes = SysStringByteLen(*text);
        let units = bytes.div_ceil(2);
        let declared = if (*text).is_null() { NONE } else { bytes };
        target.cast::<[u32; 3]>().write([units, declared, units]);
        let body = target.add(HEADER);
        body.write_bytes(0, units as usize * 2);
        if bytes > 0 {
            body.copy_from_nonoverlapping((*text).cast(), bytes as usize);
        }
        body.add(units as usize * 2)
    }
}

unsafe extern "system" fn text_read(
    _flags: u64,
    source: *mut u8,
    target: *mut *mut u16,
) -> *mut u8 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let source = aligned(source);
        let [reserved, declared, units] = source.cast::<[u32; 3]>().read();
        let body = source.add(HEADER);
        SysFreeString(target.replace(ptr::null_mut()));
        if declared == NONE {
            return body;
        }
        if reserved != units || declared.div_ceil(2) != units {
            bad_data();
        }
        *target = SysAllocStringByteLen(body, declared);
        body.add(units as usize * 2)
    }
}

unsafe extern "system" fn text_free(_flags: u64, text: *mut *mut u16) {
    // SAFETY: lo garantiza quien llama.
    unsafe { SysFreeString(text.replace(ptr::null_mut())) };
}

/// Lo que va delante de una ventana: el número es suyo y vale en todos los programas.
const SAME_COMPUTER: u32 = 0x4874_6457;

extern "system" fn window_size(_flags: u64, start: u32, _window: u64) -> u32 {
    start.next_multiple_of(4) + size_of::<[u32; 2]>() as u32
}

unsafe extern "system" fn window_write(
    _flags: u64,
    target: *mut u8,
    window: *const u64,
) -> *mut u8 {
    // SAFETY: quien llama ha reservado lo que dice `window_size`.
    unsafe {
        let target = aligned(target).cast::<[u32; 2]>();
        target.write([SAME_COMPUTER, *window as u32]);
        target.add(1).cast()
    }
}

unsafe extern "system" fn window_read(_flags: u64, source: *mut u8, target: *mut u64) -> *mut u8 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let source = aligned(source).cast::<[u32; 2]>();
        let [context, window] = source.read();
        if context != SAME_COMPUTER {
            bad_data();
        }
        *target = window as u64;
        source.add(1).cast()
    }
}

extern "system" fn window_free(_flags: u64, _window: u64) {}

/// Estas funciones no devuelven errores: los lanzan.
fn bad_data() {
    const BAD_STUB_DATA: u32 = 1783;
    // SAFETY: no lleva argumentos.
    unsafe { RaiseException(BAD_STUB_DATA, 0, 0, ptr::null()) };
}

extern "system" fn cannot_write(_flags: u64) -> u64 {
    bad_data();
    0
}

comun::numbered! {
    BSTR_UserSize: text_size = 283;
    BSTR_UserMarshal: text_write = 284;
    BSTR_UserUnmarshal: text_read = 285;
    BSTR_UserFree: text_free = 286;
    VARIANT_UserSize: cannot_write = 287;
    VARIANT_UserMarshal: cannot_write = 288;
    VARIANT_UserUnmarshal: cannot_write = 289;
    VARIANT_UserFree: cannot_write = 290;
    LPSAFEARRAY_UserSize: cannot_write = 291;
    LPSAFEARRAY_UserMarshal: cannot_write = 292;
    LPSAFEARRAY_UserUnmarshal: cannot_write = 293;
    LPSAFEARRAY_UserFree: cannot_write = 294;
    LPSAFEARRAY_Size: cannot_write = 295;
    LPSAFEARRAY_Marshal: cannot_write = 296;
    LPSAFEARRAY_Unmarshal: cannot_write = 297;
    HWND_UserFree: window_free = 445;
    HWND_UserMarshal: window_write = 446;
    HWND_UserSize: window_size = 447;
    HWND_UserUnmarshal: window_read = 448;
    HWND_UserFree64: window_free = 449;
    HWND_UserMarshal64: window_write = 450;
    HWND_UserSize64: window_size = 451;
    HWND_UserUnmarshal64: window_read = 452;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BSTR_UserSize64(
    flags: u64,
    start: u32,
    text: *const *const u16,
) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { text_size(flags, start, text) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BSTR_UserMarshal64(
    flags: u64,
    target: *mut u8,
    text: *const *const u16,
) -> *mut u8 {
    // SAFETY: lo garantiza quien llama.
    unsafe { text_write(flags, target, text) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BSTR_UserUnmarshal64(
    flags: u64,
    source: *mut u8,
    target: *mut *mut u16,
) -> *mut u8 {
    // SAFETY: lo garantiza quien llama.
    unsafe { text_read(flags, source, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BSTR_UserFree64(flags: u64, text: *mut *mut u16) {
    // SAFETY: lo garantiza quien llama.
    unsafe { text_free(flags, text) }
}

macro_rules! cannot_write {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(flags: u64) -> u64 {
            cannot_write(flags)
        }
    )* };
}

cannot_write! { VARIANT_UserSize64 VARIANT_UserMarshal64 VARIANT_UserUnmarshal64
VARIANT_UserFree64 LPSAFEARRAY_UserSize64 LPSAFEARRAY_UserMarshal64
LPSAFEARRAY_UserUnmarshal64 LPSAFEARRAY_UserFree64 }
