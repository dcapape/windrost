//! `gdi32.dll` of windrost: draws on bitmaps in the program's memory. The contexts of a window use its
//! own, and `present` passes it to the kernel.
//!
//! A pixel is `0xAARRGGBB`, as in the 32-bit bitmaps of Windows; a `COLORREF` has red and blue
//! swapped.

#![no_std]
#![allow(non_snake_case)]
// The exported functions follow Microsoft's documentation: the caller is responsible for the
// pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod bitmap;
mod blit;
mod colors;
mod context;
mod draw;
mod face;
mod folder;
mod fonts;
mod glyphs;
#[allow(dead_code)] // the names are those of the functions
#[path = "../../combase/src/lazy.rs"]
mod lazy;
mod leftover;
mod matrix;
mod metafile;
mod more;
mod objects;
mod old_metafile;
mod opengl;
mod path;
mod pdf;
mod printer;
mod printing;
mod profiles;
mod raster;
mod record;
mod region;
mod spooler;
mod stroke;
mod text;

use alloc::vec::Vec;

type Bool = i32;
const TRUE: Bool = 1;
const FALSE: Bool = 0;

comun::runtime!();

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtUserWindowControl(
        operation: u32,
        window: u64,
        a: u64,
        b: u64,
        c: u64,
        d: u64,
    ) -> comun::nt::Status;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

const INVALID_HANDLE: u32 = 6;
const INVALID_PARAMETER: u32 = 87;

fn fail(error: u32) -> Bool {
    // SAFETY: it only stores a number.
    unsafe { SetLastError(error) };
    FALSE
}

/// Swaps the order of red and blue: from `COLORREF` to pixel and back.
const fn swap(color: u32) -> u32 {
    (color & 0xFF) << 16 | color & 0xFF00 | color >> 16 & 0xFF
}

/// Text of a function ending in `A`, which is interpreted as UTF-8.
unsafe fn wide(text: *const u8, length: usize) -> Vec<u16> {
    let bytes = unsafe { core::slice::from_raw_parts(text, length) };
    let mut units = Vec::new();
    for chunk in bytes.utf8_chunks() {
        units.extend(chunk.valid().encode_utf16());
        if !chunk.invalid().is_empty() {
            units.push(0xFFFD);
        }
    }
    units
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_gdi32(_module: u64, _reason: u32, _reserved: u64) -> Bool {
    TRUE
}

/// What is asked of the graphics card driver, which does not exist. They give an `NTSTATUS`.
macro_rules! no_adapter {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            comun::nt::Status::NOT_SUPPORTED.0
        }
    )* };
}

no_adapter! {
    D3DKMTOpenAdapterFromLuid D3DKMTQueryAdapterInfo D3DKMTCloseAdapter D3DKMTCreateDevice
    D3DKMTDestroyDevice D3DKMTEscape D3DKMTCreateDCFromMemory D3DKMTDestroyDCFromMemory
    D3DKMTCreateKeyedMutex2 D3DKMTDestroyKeyedMutex D3DKMTOpenKeyedMutex
    D3DKMTDestroyAllocation D3DKMTDestroySynchronizationObject D3DKMTOpenResource2
    D3DKMTOpenResourceFromNtHandle D3DKMTOpenSyncObjectFromNtHandle
    D3DKMTOpenSynchronizationObject D3DKMTQueryResourceInfo
    D3DKMTQueryResourceInfoFromNtHandle D3DKMTShareObjects D3DKMTOpenAdapterFromHdc
    D3DKMTOpenAdapterFromDeviceName D3DKMTOpenAdapterFromGdiDisplayName D3DKMTEnumAdapters
    D3DKMTEnumAdapters2 D3DKMTQueryStatistics D3DKMTWaitForVerticalBlankEvent
    D3DKMTWaitForVerticalBlankEvent2 D3DKMTGetScanLine
}
