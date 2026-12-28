//! Those that take the texts in bytes of functions already present, those that put a job in the
//! queue of a printer, of which there are none, and the odd old one.

use crate::{Bool, FALSE};
use alloc::string::String;
use alloc::vec::Vec;

/// The text with its null.
unsafe fn wide(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return alloc::vec![0];
    }
    // SAFETY: the caller guarantees it.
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
    // There are no printers or files for them.
    crate::INVALID_HANDLE => {
        GdiDeleteSpoolFileHandle GdiEndDocEMF GdiEndPageEMF GdiGetDC GdiGetDevmodeForPage
        GdiGetPageCount GdiGetPageHandle GdiGetSpoolFileHandle GdiPlayPageEMF GdiResetDCEMF
        GdiStartDocEMF GdiStartPageEMF
    }
    // Nor color profiles, nor fonts installed by hand, nor halftone palettes.
    2015 => { CreateColorSpaceA GetLogColorSpaceA SetICMProfileA UpdateICMRegKeyA UpdateICMRegKeyW }
    120 => { CreateScalableFontResourceA }
    0 => { HT_Get8BPPFormatPalette HT_Get8BPPMaskPalette GetEnhMetaFilePixelFormat }
}

/// `-1`: there are none to enumerate.
#[unsafe(no_mangle)]
pub extern "system" fn EnumICMProfilesA(_: u64, _: u64, _: u64) -> i32 {
    -1
}

/// It no longer does anything in Windows either.
#[unsafe(no_mangle)]
pub extern "system" fn FixBrushOrgEx(_: u64, _: i32, _: i32, _: u64) -> Bool {
    FALSE
}

/// One the system could discard if it needed room: it does not need it.
#[unsafe(no_mangle)]
pub extern "system" fn CreateDiscardableBitmap(context: u64, width: i32, height: i32) -> u64 {
    crate::bitmap::CreateCompatibleBitmap(context, width, height)
}

/// `ENUMLOGFONTEXDVW` starts with the font; the axes that follow are not used.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontIndirectExW(font: *const crate::text::LogFont) -> u64 {
    if font.is_null() {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    unsafe { crate::text::CreateFontIndirectW(font) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontIndirectExA(
    font: *const crate::text::AnyLogFont<u8>,
) -> u64 {
    if font.is_null() {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    unsafe { crate::text::CreateFontIndirectA(font) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMetaFileA(name: *const u8) -> u64 {
    // SAFETY: the caller guarantees it.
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

/// The description is two consecutive texts, each with its null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnhMetaFileDescriptionA(
    metafile: u64,
    size: u32,
    target: *mut u8,
) -> u32 {
    use crate::metafile::GetEnhMetaFileDescriptionW as get;
    // SAFETY: those that have been counted fit; the caller guarantees the rest.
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

/// Texts in bytes do not measure the same as in `u16`: with any non-ASCII letter, the distances
/// given by the program do not match, and those of the font are kept.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyTextOutA(
    context: u64,
    all: *const crate::more::PolyText,
    count: i32,
) -> Bool {
    for index in 0..count.max(0) as usize {
        // SAFETY: the caller guarantees that there are `count`.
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
