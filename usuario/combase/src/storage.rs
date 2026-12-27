//! `CreateStreamOnHGlobal`: un flujo que guarda los datos en un bloque de memoria del
//! programa, que puede verlo por su cuenta.

use crate::{E_INVALIDARG, S_OK, stream};
use core::slice;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalFree(block: u64) -> u64;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalReAlloc(block: u64, size: usize, flags: u32) -> u64;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> i32;
}

const MOVABLE: u32 = 0x2;
const ZEROED: u32 = 0x40;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;

pub struct Storage {
    block: u64,
    size: usize,
    /// Se borra con el último flujo.
    is_own: bool,
}

impl Storage {
    /// En mi-os los bloques no se mueven, así que la dirección vale hasta que cambien de
    /// tamaño.
    fn start(&self) -> *mut u8 {
        // SAFETY: es un bloque que existe.
        unsafe {
            let start = GlobalLock(self.block);
            GlobalUnlock(self.block);
            start
        }
    }

    pub fn bytes(&self) -> &[u8] {
        match self.start() {
            start if start.is_null() => &[],
            // SAFETY: el bloque mide al menos eso.
            start => unsafe { slice::from_raw_parts(start, self.size) },
        }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        match self.start() {
            start if start.is_null() => &mut [],
            // SAFETY: igual que arriba.
            start => unsafe { slice::from_raw_parts_mut(start, self.size) },
        }
    }

    /// Lo que crece vale cero. `false` si no hay memoria.
    pub fn resize(&mut self, size: usize) -> bool {
        // SAFETY: es un bloque que existe.
        unsafe {
            if size > GlobalSize(self.block) {
                // Para no tener que copiarlo entero en cada escritura.
                let room = size.max(self.size.saturating_mul(3) / 2);
                match GlobalReAlloc(self.block, room, MOVABLE | ZEROED) {
                    0 => return false,
                    block => self.block = block,
                }
            }
        }
        let old = core::mem::replace(&mut self.size, size);
        if size > old {
            self.bytes_mut()[old..].fill(0);
        }
        true
    }

    /// Quita lo que sobra, porque hay quien mide los datos por el tamaño del bloque.
    fn trim(&mut self) {
        // SAFETY: es un bloque que existe.
        unsafe {
            if GlobalSize(self.block) > self.size {
                let block = GlobalReAlloc(self.block, self.size, MOVABLE);
                if block != 0 {
                    self.block = block;
                }
            }
        }
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        if self.is_own {
            // SAFETY: ya no lo usa ningún flujo.
            unsafe { GlobalFree(self.block) };
        }
    }
}

/// Sin bloque, crea uno vacío. Si se da uno y crece, puede cambiar de dirección: el bueno es
/// el que da `GetHGlobalFromStream`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateStreamOnHGlobal(
    block: u64,
    delete: i32,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        let (block, size) = match block {
            0 => (GlobalAlloc(MOVABLE, 0), 0),
            block => (block, GlobalSize(block)),
        };
        if block == 0 {
            return E_OUTOFMEMORY;
        }
        *target = stream::create(Storage {
            block,
            size,
            is_own: delete != 0,
        });
    }
    S_OK
}

/// El bloque de uno de los flujos de arriba.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetHGlobalFromStream(this: u64, target: *mut u64) -> i32 {
    if this == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    match unsafe { stream::storage(this) } {
        Some(storage) => {
            let mut storage = storage.lock();
            storage.trim();
            unsafe { *target = storage.block };
            S_OK
        }
        None => E_INVALIDARG,
    }
}
