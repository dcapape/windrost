//! Lista de huecos de memoria ordenada por dirección, que junta los vecinos al
//! liberar. Es la base del montón del núcleo y del de los procesos.

use core::ptr;

/// Tamaño y alineación mínimos: en cualquier hueco cabe un `Hole`.
pub const UNIT: usize = 16;

#[repr(C, align(16))]
struct Hole {
    size: usize,
    next: *mut Hole,
}

pub struct HoleList {
    first: *mut Hole,
}

// SAFETY: la lista es dueña de sus huecos; el acceso exclusivo lo da `&mut`.
unsafe impl Send for HoleList {}

impl HoleList {
    pub const fn new() -> Self {
        Self {
            first: ptr::null_mut(),
        }
    }

    /// Saca un bloque del primer hueco en el que quepa, o devuelve un puntero
    /// nulo. `size` debe ser múltiplo de `UNIT` y `align`, una potencia de dos no
    /// menor. Lo que sobre por delante y por detrás es múltiplo de `UNIT`, así
    /// que siempre puede volver a ser un hueco.
    pub fn take(&mut self, size: usize, align: usize) -> *mut u8 {
        let mut link = &raw mut self.first;
        // SAFETY: los huecos son memoria válida que nadie más usa (ver `insert`).
        unsafe {
            while !(*link).is_null() {
                let hole = *link;
                let start = hole as usize;
                let end = start + (*hole).size;
                let block = start.next_multiple_of(align);
                if block + size > end {
                    link = &raw mut (*hole).next;
                    continue;
                }
                let mut next = (*hole).next;
                if block + size < end {
                    let tail = (block + size) as *mut Hole;
                    tail.write(Hole {
                        size: end - (block + size),
                        next,
                    });
                    next = tail;
                }
                if block > start {
                    hole.write(Hole {
                        size: block - start,
                        next,
                    });
                } else {
                    *link = next;
                }
                return block as *mut u8;
            }
        }
        ptr::null_mut()
    }

    /// Añade un hueco y lo junta con sus vecinos.
    ///
    /// # Safety
    /// El rango debe ser memoria válida que nadie use, con inicio y tamaño
    /// múltiplos de `UNIT`.
    pub unsafe fn insert(&mut self, start: usize, mut size: usize) {
        let mut previous: *mut Hole = ptr::null_mut();
        let mut next = self.first;
        // SAFETY: lo garantiza quien llama.
        unsafe {
            while !next.is_null() && (next as usize) < start {
                previous = next;
                next = (*next).next;
            }
            assert!(
                next.is_null() || start + size <= next as usize,
                "bloque liberado dos veces"
            );
            if !next.is_null() && start + size == next as usize {
                size += (*next).size;
                next = (*next).next;
            }
            if previous.is_null() {
                self.first = start as *mut Hole;
            } else {
                let previous_end = previous as usize + (*previous).size;
                assert!(previous_end <= start, "bloque liberado dos veces");
                if previous_end == start {
                    (*previous).size += size;
                    (*previous).next = next;
                    return;
                }
                (*previous).next = start as *mut Hole;
            }
            (start as *mut Hole).write(Hole { size, next });
        }
    }
}

impl Default for HoleList {
    fn default() -> Self {
        Self::new()
    }
}
