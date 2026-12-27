//! Estructuras con punteros a datos que van detrás, en el mismo bloque del programa.

use crate::{Bool, Result, error, finish};
use alloc::vec::Vec;

/// El bloque según se va llenando. Los punteros se guardan como distancias desde el
/// principio hasta que se sabe dónde va a quedar.
#[derive(Default)]
pub struct Layout {
    bytes: Vec<u8>,
    pointers: Vec<usize>,
}

impl Layout {
    /// Reserva sitio para una estructura, a ceros, y dice dónde empieza.
    pub fn reserve(&mut self, size: usize) -> usize {
        let at = self.bytes.len().next_multiple_of(8);
        self.bytes.resize(at + size, 0);
        at
    }

    /// Unos bytes sueltos, que son toda la respuesta.
    pub fn bytes(&mut self, data: &[u8]) {
        self.append(data);
    }

    fn append(&mut self, data: &[u8]) -> usize {
        let at = self.reserve(data.len());
        self.bytes[at..].copy_from_slice(data);
        at
    }

    pub fn number(&mut self, at: usize, value: u32) {
        self.bytes[at..][..4].copy_from_slice(&value.to_le_bytes());
    }

    pub fn point(&mut self, at: usize, target: usize) {
        self.bytes[at..][..8].copy_from_slice(&(target as u64).to_le_bytes());
        self.pointers.push(at);
    }

    /// Un texto acabado en nulo.
    pub fn text(&mut self, at: usize, text: &str) {
        let target = self.append(text.as_bytes());
        self.point(at, target);
    }

    /// Un `Blob` en `at`. Vacío no señala a nada.
    pub fn blob(&mut self, at: usize, data: &[u8]) {
        self.number(at, data.len() as u32);
        if !data.is_empty() {
            let target = self.append(data);
            self.point(at + 8, target);
        }
    }

    /// Un texto de dos bytes por letra, acabado en nulo.
    pub fn wide(&mut self, at: usize, text: &str) {
        let units = text.encode_utf16().chain([0]);
        let bytes: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
        let target = self.append(&bytes);
        self.point(at, target);
    }

    /// Un `CRYPT_BIT_BLOB` en `at`, con el contenido de un `BIT STRING`.
    pub fn bits(&mut self, at: usize, content: &[u8]) {
        let (unused, data) = content.split_first().unwrap_or((&0, &[]));
        self.blob(at, data);
        self.number(at + 16, *unused as u32);
    }

    pub fn size(&self) -> usize {
        self.bytes.len()
    }

    /// Los bytes, si van a quedar en `target`.
    pub fn place(mut self, target: *mut u8) -> Vec<u8> {
        for &at in &self.pointers {
            let place = &mut self.bytes[at..][..8];
            let distance = place.iter().rev().fold(0, |all, &b| all << 8 | b as u64);
            place.copy_from_slice(&(target as u64).wrapping_add(distance).to_le_bytes());
        }
        self.bytes
    }

    /// Lo copia en el bloque del programa, si cabe.
    pub unsafe fn give(self, target: *mut u8, size: *mut u32) -> Bool {
        let bytes = self.place(target);
        // SAFETY: lo garantiza quien llama.
        finish(unsafe { give(&bytes, target, size) })
    }
}

/// Copia unos bytes si caben. En `size` queda lo que ocupan, y sin `target` solo eso.
pub unsafe fn give(bytes: &[u8], target: *mut u8, size: *mut u32) -> Result {
    if size.is_null() {
        return Err(error::INVALID_ARGUMENT);
    }
    // SAFETY: lo garantiza quien llama, y `size` dice cuánto cabe.
    unsafe {
        let room = size.replace(bytes.len() as u32);
        if target.is_null() {
            return Ok(());
        }
        if (room as usize) < bytes.len() {
            return Err(error::MORE_DATA);
        }
        target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    }
    Ok(())
}
