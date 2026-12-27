//! Marcos de memoria física de 4 KiB: un bit por marco, a uno si está ocupado.

use super::{OutOfMemory, PAGE_SIZE, phys_to_virt};
use crate::limine;
use crate::sync::SpinLock;

struct Frames {
    bitmap: &'static mut [u64],
    free: usize,
    total: usize,
    /// Palabra del mapa por la que empezar a buscar.
    hint: usize,
}

static FRAMES: SpinLock<Frames> = SpinLock::new(Frames {
    bitmap: &mut [],
    free: 0,
    total: 0,
    hint: 0,
});

/// # Safety
/// Una sola vez; la memoria que Limine marca como utilizable debe estar sin usar.
pub(super) unsafe fn init() {
    let usable = || limine::memory_map().filter(|r| r.kind == limine::MEMORY_USABLE);
    // También los archivos de la ISO, que se liberan más tarde (ver `reclaim`).
    let end = limine::memory_map()
        .filter(|r| matches!(r.kind, limine::MEMORY_USABLE | limine::MEMORY_MODULES))
        .map(|r| r.base + r.length)
        .max()
        .expect("no hay memoria utilizable");
    let words = (end / PAGE_SIZE).div_ceil(64) as usize;
    let bitmap_size = (words as u64 * 8).next_multiple_of(PAGE_SIZE);
    // La dirección 0 se evita: su puntero sería indistinguible de uno nulo.
    let place = usable()
        .find(|r| r.base != 0 && r.length >= bitmap_size)
        .expect("no hay sitio para el mapa de marcos")
        .base;

    // SAFETY: la región es utilizable, cabe el mapa y se marca ocupada más abajo.
    let bitmap = unsafe {
        let pointer = phys_to_virt::<u64>(place);
        pointer.write_bytes(0xFF, words);
        core::slice::from_raw_parts_mut(pointer, words)
    };

    let mut frames = FRAMES.lock();
    frames.bitmap = bitmap;
    for region in usable() {
        for phys in (region.base..region.base + region.length).step_by(PAGE_SIZE as usize) {
            if phys != 0 && !(place..place + bitmap_size).contains(&phys) {
                frames.release(phys);
            }
        }
    }
    frames.total = frames.free;
    frames.hint = 0;
}

impl Frames {
    fn take(&mut self) -> Option<u64> {
        let words = self.bitmap.len();
        let word = (0..words)
            .map(|i| (self.hint + i) % words)
            .find(|&w| self.bitmap[w] != u64::MAX)?;
        let bit = self.bitmap[word].trailing_ones() as usize;
        self.bitmap[word] |= 1 << bit;
        self.hint = word;
        self.free -= 1;
        Some((word * 64 + bit) as u64 * PAGE_SIZE)
    }

    fn release(&mut self, phys: u64) {
        assert!(
            phys.is_multiple_of(PAGE_SIZE),
            "marco sin alinear: {phys:#x}"
        );
        let frame = (phys / PAGE_SIZE) as usize;
        let (word, mask) = (frame / 64, 1 << (frame % 64));
        assert!(
            self.bitmap[word] & mask != 0,
            "marco {phys:#x} liberado dos veces"
        );
        self.bitmap[word] &= !mask;
        self.hint = self.hint.min(word);
        self.free += 1;
    }
}

/// Reserva un marco lleno de ceros y devuelve su dirección física.
pub fn allocate() -> Result<u64, OutOfMemory> {
    let phys = FRAMES.lock().take().ok_or(OutOfMemory)?;
    // SAFETY: el marco acaba de quedar reservado y está en el mapa directo.
    unsafe { phys_to_virt::<u8>(phys).write_bytes(0, PAGE_SIZE as usize) };
    Ok(phys)
}

/// Marcos que no se dan a los programas, para que el núcleo no se quede sin nada.
pub const KERNEL_RESERVE: usize = 1024;

/// Como `allocate`, pero solo si quedan bastantes para el núcleo.
pub fn allocate_spare() -> Result<u64, OutOfMemory> {
    if stats().0 <= KERNEL_RESERVE {
        return Err(OutOfMemory);
    }
    allocate()
}

/// Añade la memoria de un archivo de los que carga Limine.
///
/// # Safety
/// Nadie puede volver a usarlo.
pub unsafe fn reclaim(module: &'static [u8]) {
    let start = module.as_ptr() as u64 - phys_to_virt::<u8>(0) as u64;
    let end = (start + module.len() as u64).next_multiple_of(PAGE_SIZE);
    // Limine pone cada uno al principio de una página.
    for phys in (start.next_multiple_of(PAGE_SIZE)..end).step_by(PAGE_SIZE as usize) {
        let mut frames = FRAMES.lock();
        frames.release(phys);
        frames.total += 1;
    }
}

/// # Safety
/// El marco debe venir de `allocate` y no puede quedar nadie usándolo.
pub unsafe fn free(phys: u64) {
    FRAMES.lock().release(phys);
}

/// Marcos libres y totales.
pub fn stats() -> (usize, usize) {
    let frames = FRAMES.lock();
    (frames.free, frames.total)
}
