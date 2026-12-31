//! windrost `d2d1.dll` (Direct2D): figures, brushes and images that are drawn smoothed in a window, in
//! a GDI context or in memory. The processor does the painting, with `tiny-skia`; the glyphs come
//! from `dwrite.dll`.
//!
//! There are also device contexts, with their effects and their lists, and Direct3D surfaces. Still
//! missing are each program's own effects, which are written with shaders, and printing.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod bitmap;
mod blocks;
mod brush;
mod context;
mod device;
mod effect;
mod effects;
mod factory;
mod formats;
mod geometry;
mod image;
mod ink;
#[path = "../../combase/src/lazy.rs"]
mod lazy;
mod lean;
mod list;
mod lookup;
mod maths;
mod metafile;
mod newer;
#[path = "../../combase/src/object.rs"]
mod object;
#[path = "../../shell32/src/owned.rs"]
mod owned;
mod paint;
mod patches;
mod picture;
mod shape;
mod sink;
mod source;
mod state;
mod stroke;
mod surface;
mod svg;
mod sweep;
mod target;
mod text;
mod types;

/// What `raster`, which is the one from `gdi32.dll`, needs.
mod matrix {
    pub use crate::shape::Spot;
}
mod path {
    pub use crate::shape::Line;
}
#[path = "../../gdi32/src/raster.rs"]
mod raster;

use object::Table;
use owned::Owned;

comun::runtime!();

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const NO_MEMORY: i32 = 0x8007_000E_u32 as i32;

/// Direct2D's own errors.
mod error {
    pub const WRONG_STATE: i32 = 0x8899_0001_u32 as i32;
    pub const UNSUPPORTED_OPERATION: i32 = 0x8899_0003_u32 as i32;
    pub const BAD_NUMBER: i32 = 0x8899_0011_u32 as i32;
    pub const POP_DID_NOT_MATCH: i32 = 0x8899_0014_u32 as i32;
    pub const UNBALANCED: i32 = 0x8899_0016_u32 as i32;
    pub const HAS_CLIP: i32 = 0x8899_0017_u32 as i32;
    pub const NOT_FOR_GDI: i32 = 0x8899_001A_u32 as i32;
    pub const WRONG_BRUSH: i32 = 0x8899_0018_u32 as i32;
    pub const INVALID_CALL: i32 = 0x8899_000A_u32 as i32;
    pub const TOO_BIG: i32 = 0x8899_001D_u32 as i32;
    pub const BAD_GRAPH: i32 = 0x8899_001E_u32 as i32;
    pub const CYCLIC: i32 = 0x8899_0020_u32 as i32;
    pub const CANNOT_DRAW: i32 = 0x8899_0021_u32 as i32;
    pub const INVALID_TARGET: i32 = 0x8899_0024_u32 as i32;
    pub const TOO_LARGE: i32 = 0x8899_0027_u32 as i32;
    pub const NOT_REGISTERED: i32 = 0x8899_0028_u32 as i32;
    pub const INVALID_PROPERTY: i32 = 0x8899_0029_u32 as i32;
    pub const NO_SUBPROPERTIES: i32 = 0x8899_002A_u32 as i32;
    /// `WINCODEC_ERR_UNSUPPORTEDPIXELFORMAT`: the format is not valid.
    pub const UNSUPPORTED: i32 = 0x8898_2F80_u32 as i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_d2d1(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// What takes the place of the functions that are missing.
extern "system" fn not_done() -> i32 {
    E_NOTIMPL
}

/// The table of an interface that extends another: the other's functions and its own.
const fn extend<const A: usize, const B: usize, const N: usize>(
    base: [*const (); A],
    own: [*const (); B],
) -> Table<N> {
    assert!(A + B == N);
    let mut all = [not_done as *const (); N];
    let mut at = 0;
    while at < N {
        all[at] = if at < A { base[at] } else { own[at - A] };
        at += 1;
    }
    Table(all)
}

/// Gives a new reference to an object, which can be null.
unsafe fn give(object: &Owned, target: *mut u64) {
    // SAFETY: the caller guarantees it.
    unsafe {
        if !target.is_null() {
            *target = core::mem::ManuallyDrop::new(object.clone()).0;
        }
    }
}

/// Gives a newly made object if it has the requested interface.
unsafe fn hand_over(made: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    let made = Owned(made);
    // SAFETY: the caller guarantees it.
    unsafe { object::method::<Query>(made.0, 0)(made.0, id, target) }
}
