//! Memoria: marcos físicos, tablas de páginas y montón.
//!
//! El núcleo sigue usando las tablas de páginas que crea Limine, y su primera
//! pila está en la memoria del arrancador: por eso esa memoria no se recupera.

pub mod frames;
pub mod heap;
pub mod paging;
pub mod user;

use crate::limine;
use core::sync::atomic::{AtomicU64, Ordering};

pub const PAGE_SIZE: u64 = 4096;

// Zonas virtuales del núcleo. Cada una empieza en su propia entrada de la tabla
// de primer nivel, lejos de la memoria física (HHDM) y de la imagen del núcleo.
pub const HEAP_BASE: u64 = 0xFFFF_C000_0000_0000;
pub const STACKS_BASE: u64 = 0xFFFF_D000_0000_0000;
pub const APIC_BASE: u64 = 0xFFFF_E000_0000_0000;
/// Registros de la tarjeta de red, en la misma zona que los del APIC.
pub const NETWORK_BASE: u64 = APIC_BASE + (1 << 30);
/// Para las pruebas de paginación.
pub const SCRATCH_BASE: u64 = 0xFFFF_F000_0000_0000;

#[derive(Debug, PartialEq, Eq)]
pub struct OutOfMemory;

static PHYSICAL_OFFSET: AtomicU64 = AtomicU64::new(0);

/// Dirección virtual por la que se accede a una dirección física. Solo vale para
/// memoria utilizable, no para registros de dispositivos.
pub fn phys_to_virt<T>(phys: u64) -> *mut T {
    (phys + PHYSICAL_OFFSET.load(Ordering::Relaxed)) as *mut T
}

/// # Safety
/// Una sola vez, al arrancar.
pub unsafe fn init() {
    let offset = limine::physical_offset().expect("Limine no da el mapa directo de memoria");
    PHYSICAL_OFFSET.store(offset, Ordering::Relaxed);
    // SAFETY: el mapa de Limine describe la memoria que nadie usa.
    unsafe { frames::init() };
    paging::init(&[HEAP_BASE, STACKS_BASE, APIC_BASE, SCRATCH_BASE])
        .expect("sin memoria para las tablas de páginas");
}
