//! Las que toman los textos en bytes de funciones que ya están, las de poner un trabajo en la
//! cola de una impresora, que no la hay, y alguna antigua.

use crate::{Bool, FALSE};
use alloc::string::String;
use alloc::vec::Vec;

/// El texto con su nulo.
unsafe fn wide(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return alloc::vec![0];
    }
    // SAFETY: lo garantiza quien llama.
    let text = unsafe { core::ffi::CStr::from_ptr(text.cast()) };
    text.to_string_lossy().encode_utf16().chain([0]).collect()
}

macro_rules! refusals {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            crate::fail($error) as u64
        }
    )*)* };
}

refusals! {
    // No hay impresoras ni archivos suyos.
    crate::INVALID_HANDLE => {
        GdiDeleteSpoolFileHandle GdiEndDocEMF GdiEndPageEMF GdiGetDC GdiGetDevmodeForPage
        GdiGetPageCount GdiGetPageHandle GdiGetSpoolFileHandle GdiPlayPageEMF GdiResetDCEMF
        GdiStartDocEMF GdiStartPageEMF
    }
    // Ni perfiles de color, ni fuentes instaladas a mano, ni paletas de medios tonos.
    2015 => { CreateColorSpaceA GetLogColorSpaceA SetICMProfileA UpdateICMRegKeyA UpdateICMRegKeyW }
    120 => { CreateScalableFontResourceA }
    0 => { HT_Get8BPPFormatPalette HT_Get8BPPMaskPalette GetEnhMetaFilePixelFormat }
}

/// `-1`: no hay ninguno que contar.
#[unsafe(no_mangle)]
pub extern "system" fn EnumICMProfilesA(_: u64, _: u64, _: u64) -> i32 {
    -1
}

/// Ya no hace nada tampoco en Windows.
#[unsafe(no_mangle)]
pub extern "system" fn FixBrushOrgEx(_: u64, _: i32, _: i32, _: u64) -> Bool {
    FALSE
}

/// Uno que el sistema podía tirar si le hacía falta sitio: no le hace falta.
#[unsafe(no_mangle)]
pub extern "system" fn CreateDiscardableBitmap(context: u64, width: i32, height: i32) -> u64 {
    crate::bitmap::CreateCompatibleBitmap(context, width, height)
}

/// `ENUMLOGFONTEXDVW` empieza por la letra; los ejes que van detrás no se usan.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontIndirectExW(font: *const crate::text::LogFont) -> u64 {
    if font.is_null() {
        return 0;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::text::CreateFontIndirectW(font) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontIndirectExA(
    font: *const crate::text::AnyLogFont<u8>,
) -> u64 {
    if font.is_null() {
        return 0;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::text::CreateFontIndirectA(font) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMetaFileA(name: *const u8) -> u64 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let path = wide(name);
        let path = if name.is_null() {
            core::ptr::null()
        } else {
            path.as_ptr()
        };
        crate::old_metafile::GetMetaFileW(path)
    }
}

/// La descripción son dos textos seguidos, cada uno con su nulo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnhMetaFileDescriptionA(
    metafile: u64,
    size: u32,
    target: *mut u8,
) -> u32 {
    use crate::metafile::GetEnhMetaFileDescriptionW as get;
    // SAFETY: caben los que se han contado; lo demás lo garantiza quien llama.
    unsafe {
        let count = get(metafile, 0, core::ptr::null_mut());
        if matches!(count, 0 | u32::MAX) {
            return count;
        }
        let mut units = alloc::vec![0; count as usize];
        get(metafile, count, units.as_mut_ptr());
        let text = String::from_utf16_lossy(&units);
        if target.is_null() {
            return text.len() as u32;
        }
        let count = text.len().min(size as usize);
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        count as u32
    }
}

/// Los textos en bytes no miden lo mismo que en `u16`: con alguna letra que no sea de ASCII,
/// las distancias que dé el programa no cuadran, y se dejan las de la letra.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyTextOutA(
    context: u64,
    all: *const crate::more::PolyText,
    count: i32,
) -> Bool {
    for index in 0..count.max(0) as usize {
        // SAFETY: quien llama garantiza que hay `count`.
        let done = unsafe {
            let (one, bytes) = (&*all.add(index)).narrow();
            let text = String::from_utf8_lossy(bytes);
            let units: Vec<u16> = text.encode_utf16().collect();
            let has_spacing = units.len() == bytes.len();
            crate::more::PolyTextOutW(context, &one.with(&units, has_spacing), 1)
        };
        if done == FALSE {
            return FALSE;
        }
    }
    1
}
