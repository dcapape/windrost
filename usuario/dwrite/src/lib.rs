//! `dwrite.dll` de mi-os (DirectWrite): qué letras hay, cuánto miden, cómo se colocan en
//! una línea y qué píxeles tapan. Pintarlas es cosa del programa.
//!
//! Faltan las letras de colores, las ligaduras, juntar un acento suelto con su letra, la
//! escritura de derecha a izquierda y partir un texto por lo ancho. Las funciones que no
//! están contestan que no se puede.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod analysis;
mod collection;
mod face;
mod factory;
mod fallback;
mod fonts;
mod format;
mod layout;
#[path = "../../combase/src/object.rs"]
mod object;
mod raster;
mod strings;
mod text;

use core::ops::Deref;

comun::runtime!();

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const NO_ROOM: i32 = 0x8007_007A_u32 as i32;
/// `DWRITE_E_NOFONT`.
const NO_FONT: i32 = 0x8898_5002_u32 as i32;
/// `DWRITE_E_FILEFORMAT`.
const BAD_FILE: i32 = 0x8898_5000_u32 as i32;
/// `DWRITE_E_NOCOLOR`.
const NO_COLOR: i32 = 0x8898_500C_u32 as i32;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_dwrite(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// Lo que ocupa el sitio de las funciones que no están.
extern "system" fn not_done() -> i32 {
    E_NOTIMPL
}

/// Y el de las que preguntan por algo que aquí nunca se da, o cuyo valor normal es cero.
extern "system" fn nothing() -> u32 {
    0
}

/// Y el de las que cambian algo que aquí da igual.
extern "system" fn accepted() -> i32 {
    S_OK
}

/// Una referencia a un objeto, que se suelta sola.
struct Reference(u64);

impl Reference {
    /// Añade una propia. Vale con un puntero nulo.
    unsafe fn new(object: u64) -> Self {
        if object != 0 {
            unsafe { object::add_reference(object) };
        }
        Self(object)
    }

    /// La da a quien llama.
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
        // SAFETY: el objeto sigue vivo mientras exista esta referencia.
        unsafe { Self::new(self.0) }
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        // SAFETY: es la que se añadió al crearla.
        unsafe { object::release(self.0) };
    }
}

impl Deref for Reference {
    type Target = u64;
    fn deref(&self) -> &u64 {
        &self.0
    }
}

/// Da un objeto recién hecho si tiene la interfaz pedida.
unsafe fn hand_over(made: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    unsafe {
        let status = object::method::<Query>(made, 0)(made, id, target);
        object::release(made);
        status
    }
}
