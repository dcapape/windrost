//! `d2d1.dll` de mi-os (Direct2D): figuras, pinceles e imágenes que se dibujan suavizados en
//! una ventana, en un contexto de GDI o en la memoria. Pinta el procesador, con `tiny-skia`;
//! las letras las da `dwrite.dll`.
//!
//! También están los contextos de dispositivo, con sus efectos y sus listas, y las superficies de
//! Direct3D. Faltan los efectos propios de cada programa, que se escriben con sombreadores, los
//! metaarchivos, la impresión, SVG y las imágenes comprimidas (BC1 a BC3).

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod bitmap;
mod brush;
mod context;
mod device;
mod effect;
mod effects;
mod factory;
mod formats;
mod geometry;
mod image;
#[path = "../../combase/src/lazy.rs"]
mod lazy;
mod lean;
mod list;
mod maths;
#[path = "../../combase/src/object.rs"]
mod object;
#[path = "../../shell32/src/owned.rs"]
mod owned;
mod paint;
mod picture;
mod shape;
mod sink;
mod state;
mod stroke;
mod surface;
mod sweep;
mod target;
mod text;
mod types;

/// Lo que necesita `raster`, que es el de `gdi32.dll`.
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

/// Los errores propios de Direct2D.
mod error {
    pub const WRONG_STATE: i32 = 0x8899_0001_u32 as i32;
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
    /// `WINCODEC_ERR_UNSUPPORTEDPIXELFORMAT`: el formato no vale.
    pub const UNSUPPORTED: i32 = 0x8898_2F80_u32 as i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_d2d1(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// Lo que ocupa el sitio de las funciones que no están.
extern "system" fn not_done() -> i32 {
    E_NOTIMPL
}

/// La tabla de una interfaz que amplía otra: las funciones de la otra y las suyas.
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

/// Da una referencia nueva de un objeto, que puede ser nulo.
unsafe fn give(object: &Owned, target: *mut u64) {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if !target.is_null() {
            *target = core::mem::ManuallyDrop::new(object.clone()).0;
        }
    }
}

/// Da un objeto recién hecho si tiene la interfaz pedida.
unsafe fn hand_over(made: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    let made = Owned(made);
    // SAFETY: lo garantiza quien llama.
    unsafe { object::method::<Query>(made.0, 0)(made.0, id, target) }
}
