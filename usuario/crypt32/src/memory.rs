//! La memoria que se da al programa cuando pide que se la reserven.

use crate::layout::{Layout, give};
use crate::{Bool, error, finish};
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    fn LocalFree(block: *mut u8) -> *mut u8;
    fn LocalReAlloc(block: *mut u8, size: usize, flags: u32) -> *mut u8;
}

const ZEROED: u32 = 0x40;

/// El programa lo suelta con `LocalFree`.
pub fn local(data: &[u8]) -> *mut u8 {
    // SAFETY: el bloque es del tamaño que se copia.
    unsafe {
        let block = LocalAlloc(ZEROED, data.len().max(1));
        if !block.is_null() {
            block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        block
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CryptMemAlloc(size: u32) -> *mut u8 {
    // SAFETY: no tiene requisitos.
    unsafe { LocalAlloc(0, size as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMemFree(block: *mut u8) {
    // SAFETY: lo garantiza quien llama.
    unsafe { LocalFree(block) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptMemRealloc(block: *mut u8, size: u32) -> *mut u8 {
    const MOVEABLE: u32 = 2;
    match block.is_null() {
        true => CryptMemAlloc(size),
        // SAFETY: lo garantiza quien llama.
        false => unsafe { LocalReAlloc(block, size as usize, MOVEABLE) },
    }
}

/// `CRYPT_DECODE_PARA` y `CRYPT_ENCODE_PARA`.
#[repr(C)]
pub struct Parameters {
    size: u32,
    allocate: Option<unsafe extern "system" fn(usize) -> *mut u8>,
    free: Option<unsafe extern "system" fn(*mut u8)>,
}

/// Da el resultado en el bloque del programa o, si lo pide, en uno nuevo: entonces
/// `target` es dónde dejar el puntero.
pub unsafe fn deliver(
    layout: Layout,
    flags: u32,
    parameters: *const Parameters,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    const ALLOCATE: u32 = 0x8000;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if flags & ALLOCATE == 0 {
            return layout.give(target, size);
        }
        if target.is_null() || size.is_null() {
            return finish(Err(error::INVALID_ARGUMENT));
        }
        let allocate = parameters.as_ref().and_then(|own| own.allocate);
        let mut count = layout.size() as u32;
        let block = match allocate {
            Some(allocate) => allocate(count as usize),
            None => LocalAlloc(0, count as usize),
        };
        target.cast::<*mut u8>().write_unaligned(block);
        *size = count;
        if block.is_null() {
            return finish(Err(NOT_ENOUGH_MEMORY));
        }
        let bytes = layout.place(block);
        finish(give(&bytes, block, &mut count))
    }
}

const NOT_ENOUGH_MEMORY: u32 = 8;

/// Un número, o un identificador escrito: las dos cosas van en el mismo parámetro.
pub enum Name<'a> {
    Number(u32),
    Text(&'a str),
}

pub unsafe fn name<'a>(name: *const u8) -> Name<'a> {
    match name.addr() {
        number @ 0..=0xFFFF => Name::Number(number as u32),
        // SAFETY: lo garantiza quien llama.
        _ => Name::Text(str::from_utf8(unsafe { crate::ansi(name) }).unwrap_or_default()),
    }
}

/// Copia un texto con su nulo. Da lo que mide, o lo que haría falta si no hay sitio.
pub unsafe fn give_narrow(text: &str, target: *mut u8, size: u32) -> u32 {
    if target.is_null() || size == 0 {
        return text.len() as u32 + 1;
    }
    let count = text.len().min(size as usize - 1);
    // SAFETY: caben `size`.
    unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), target, count);
        *target.add(count) = 0;
    }
    count as u32 + 1
}
