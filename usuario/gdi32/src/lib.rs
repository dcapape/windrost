//! `gdi32.dll` de mi-os: dibuja en mapas de bits de la memoria del programa. Los
//! contextos de una ventana usan el suyo, y `present` lo pasa al núcleo.
//!
//! Un píxel es `0xAARRGGBB`, como en los mapas de bits de 32 bits de Windows; un
//! `COLORREF` tiene el rojo y el azul al revés.

#![no_std]
#![allow(non_snake_case)]
// Las funciones exportadas siguen la documentación de Microsoft: quien llama
// responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod bitmap;
mod blit;
mod colors;
mod context;
mod draw;
mod face;
mod fonts;
mod glyphs;
mod leftover;
mod matrix;
mod metafile;
mod more;
mod objects;
mod old_metafile;
mod opengl;
mod path;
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
    // SAFETY: solo guarda un número.
    unsafe { SetLastError(error) };
    FALSE
}

/// Cambia el orden del rojo y el azul: de `COLORREF` a píxel y al revés.
const fn swap(color: u32) -> u32 {
    (color & 0xFF) << 16 | color & 0xFF00 | color >> 16 & 0xFF
}

/// Texto de una función acabada en `A`, que se interpreta como UTF-8.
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

/// Lo que se pregunta al controlador de la tarjeta gráfica, que no hay. Dan un
/// `NTSTATUS`.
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
    D3DKMTQueryResourceInfoFromNtHandle D3DKMTShareObjects
}
