//! `ndis.sys`: what the drivers of network cards find in Windows. As `wdfldr.sys`, it is another
//! driver, loaded when one of them asks for it, and it only uses what the kernel offers to all of them,
//! besides four functions with which it gives the card to the network of windrost.
//!
//! It is for the drivers of cards (miniports) of NDIS 6. Those of protocols can register, but they are
//! not joined to any card, and those of filters cannot. The cards do no work for the network: neither
//! sums nor large frames.
//!
//! - `layout` has the structures that both sides share, and `nt`, what the kernel offers.
//! - `driver` is what a driver registers, and its devices: plug and play, and energy.
//! - `adapter` is each card: starting it, pausing it, asking it things, and its frames.
//! - `buffers` has what carries the frames (`NET_BUFFER_LIST`), and `dma`, how the card reaches them.
//! - `interrupt`, `hardware`, `config`, `locks`, `later` and `support` are what their names say.

#![no_std]
#![allow(
    unsafe_op_in_unsafe_fn,
    reason = "all of it is between a driver and the kernel"
)]
#![allow(
    clippy::missing_safety_doc,
    reason = "the safety of each function is that of the documentation of Microsoft"
)]

extern crate alloc;

mod adapter;
mod buffers;
mod config;
mod dma;
mod driver;
#[path = "../../kmdf/src/guarded.rs"]
mod guarded;
mod hardware;
mod interrupt;
mod kernel;
mod later;
mod layout;
mod locks;
#[allow(dead_code, reason = "`kmdf` uses the rest")]
#[path = "../../kmdf/src/nt.rs"]
mod nt;
mod support;

use core::alloc::{GlobalAlloc, Layout};
use nt::*;

core::arch::global_asm!(".globl rust_eh_personality", "rust_eh_personality:", "ud2",);

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    /// `BUGCODE_NDIS_DRIVER`.
    const NDIS_DRIVER: u32 = 0x7C;
    let line = info.location().map_or(0, |place| place.line());
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(NDIS_DRIVER, 0, line.into(), 0, 0) };
    loop {
        core::hint::spin_loop();
    }
}

struct Pool;

#[global_allocator]
static POOL: Pool = Pool;

const TAG: u32 = u32::from_le_bytes(*b"NDIS");

// SAFETY: the memory of the kernel is aligned to 16 bytes, and nothing here asks for more.
unsafe impl GlobalAlloc for Pool {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ExAllocatePoolWithTag(NON_PAGED, layout.size(), TAG)
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        ExFreePoolWithTag(block, TAG);
    }
}

/// It is not started as the others: it is loaded for its functions.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn DriverEntry(_: *mut Driver, _: *const UnicodeString) -> i32 {
    SUCCESS
}
