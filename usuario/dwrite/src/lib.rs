//! windrost `dwrite.dll` (DirectWrite): what fonts there are, what glyphs measure, how they are laid
//! out on a line and which pixels they cover. Painting them is up to the program. It also provides
//! the colors of the glyphs that have them, opens WOFF and WOFF2 files and downloads fonts from the
//! Internet.
//!
//! As for colors, those of version 1 of `COLR`, which are drawings with gradients, are missing. The
//! functions that are missing answer that it cannot be done.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod analysis;
mod analyzer;
mod bold;
mod brotli;
mod collection;
mod colors;
mod draw;
mod face;
mod factory;
mod fallback;
mod features;
mod files;
#[path = "../../gdi32/src/folder.rs"]
mod folder;
mod fonts;
mod format;
mod hit;
mod interop;
mod layout;
#[path = "../../combase/src/lazy.rs"]
mod lazy;
mod names;
mod numbers;
#[path = "../../combase/src/object.rs"]
mod object;
mod outline;
mod parameters;
mod place;
mod queue;
mod raster;
mod remote;
mod scripts;
mod shape;
mod simple;
mod stretch;
mod strings;
mod text;
mod thick;
mod upright;
mod woff;

use core::ops::Deref;

comun::runtime!();

const S_OK: i32 = 0;
/// `E_NOTIMPL`: what is known to be missing.
const NOT_DONE: i32 = 0x8000_4001_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const NO_ROOM: i32 = 0x8007_007A_u32 as i32;
/// `DWRITE_E_NOFONT`.
const NO_FONT: i32 = 0x8898_5002_u32 as i32;
/// `DWRITE_E_TEXTRENDERERINCOMPATIBLE`: it cannot write in columns.
const OLD_RENDERER: i32 = 0x8898_500A_u32 as i32;
/// `DWRITE_E_FLOWDIRECTIONCONFLICTS`: the lines would follow in the direction of the letters.
const SAME_AXIS: i32 = 0x8898_500B_u32 as i32;
/// `DWRITE_E_FILEFORMAT`.
const BAD_FILE: i32 = 0x8898_5000_u32 as i32;
/// `DWRITE_E_NOCOLOR`.
const NO_COLOR: i32 = 0x8898_500C_u32 as i32;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_dwrite(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// What takes the place of the functions that are missing.
extern "system" fn not_done() -> i32 {
    NOT_DONE
}

/// And that of the ones that ask about something that never occurs here, or whose normal value is
/// zero.
extern "system" fn nothing() -> u32 {
    0
}

/// A reference to an object, which releases itself.
#[derive(PartialEq)]
struct Reference(u64);

impl Reference {
    /// Adds one of its own. It works with a null pointer.
    unsafe fn new(object: u64) -> Self {
        if object != 0 {
            unsafe { object::add_reference(object) };
        }
        Self(object)
    }

    /// Gives it to the caller.
    unsafe fn give(&self, target: *mut u64) {
        unsafe {
            if self.0 != 0 {
                object::add_reference(self.0);
            }
            *target = self.0;
        }
    }
}

impl Clone for Reference {
    fn clone(&self) -> Self {
        // SAFETY: the object stays alive while this reference exists.
        unsafe { Self::new(self.0) }
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        // SAFETY: it is the one added when creating it.
        unsafe { object::release(self.0) };
    }
}

impl Deref for Reference {
    type Target = u64;
    fn deref(&self) -> &u64 {
        &self.0
    }
}

/// Gives a newly made object if it has the requested interface.
unsafe fn hand_over(made: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    unsafe {
        let status = object::method::<Query>(made, 0)(made, id, target);
        object::release(made);
        status
    }
}
