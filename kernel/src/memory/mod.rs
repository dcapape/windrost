//! Memory: physical frames, page tables and heap.
//!
//! The kernel keeps using the page tables that Limine creates, and its first stack is in the memory
//! of the bootloader: that is why that memory is not reclaimed.

pub mod frames;
pub mod heap;
pub mod paging;
pub mod swap;
pub mod user;

use crate::limine;
use core::sync::atomic::{AtomicU64, Ordering};

pub const PAGE_SIZE: u64 = 4096;

// Virtual areas of the kernel. Each one starts at its own entry of the top-level table, far from
// the physical memory (HHDM) and from the kernel image.
pub const HEAP_BASE: u64 = 0xFFFF_C000_0000_0000;
pub const STACKS_BASE: u64 = 0xFFFF_D000_0000_0000;
pub const APIC_BASE: u64 = 0xFFFF_E000_0000_0000;
/// Registers of the network card, in the same area as those of the APIC.
pub const NETWORK_BASE: u64 = APIC_BASE + (1 << 30);
/// And those of the sound card.
pub const SOUND_BASE: u64 = NETWORK_BASE + (1 << 30);
/// The memory of the graphics card.
pub const DISPLAY_BASE: u64 = SOUND_BASE + (1 << 30);
/// The registers of the USB controllers.
pub const USB_BASE: u64 = DISPLAY_BASE + (1 << 36);
/// The registers of the rest of the devices.
pub const DEVICES_BASE: u64 = USB_BASE + (1 << 30);
/// What the driver of the Radeon maps for itself (see `radeon`).
pub const RADEON_BASE: u64 = 0xFFFF_E800_0000_0000;
/// The images of the drivers, and what they map.
pub const DRIVERS_BASE: u64 = 0xFFFF_F800_0000_0000;
/// The registers of the devices that they map.
pub const DRIVERS_IO_BASE: u64 = DRIVERS_BASE + (1 << 38);
/// Where the drivers read the time (`KUSER_SHARED_DATA`), because Microsoft's headers do so.
pub const SHARED_DATA: u64 = 0xFFFF_F780_0000_0000;
/// For the paging tests.
pub const SCRATCH_BASE: u64 = 0xFFFF_F000_0000_0000;

#[derive(Debug, PartialEq, Eq)]
pub struct OutOfMemory;

static PHYSICAL_OFFSET: AtomicU64 = AtomicU64::new(0);

/// Virtual address through which a physical address is accessed. It is only valid for usable
/// memory, not for device registers.
pub fn phys_to_virt<T>(phys: u64) -> *mut T {
    (phys + PHYSICAL_OFFSET.load(Ordering::Relaxed)) as *mut T
}

/// # Safety
/// Only once, at boot.
pub unsafe fn init() {
    let offset = limine::physical_offset().expect("Limine no da el mapa directo de memoria");
    PHYSICAL_OFFSET.store(offset, Ordering::Relaxed);
    // SAFETY: the Limine map describes the memory that nobody uses.
    unsafe { frames::init() };
    paging::init(&[
        HEAP_BASE,
        STACKS_BASE,
        APIC_BASE,
        RADEON_BASE,
        SCRATCH_BASE,
        SHARED_DATA,
        DRIVERS_BASE,
    ])
    .expect("sin memoria para las tablas de páginas");
}
