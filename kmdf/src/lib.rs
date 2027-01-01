//! `wdfldr.sys`: what the drivers made with KMDF (the Kernel-Mode Driver Framework of Microsoft) find in
//! Windows. It is another driver, loaded when one of them asks for it, and it only uses what the kernel
//! offers to all of them. Most of the drivers of manufacturers are made like this.
//!
//! A driver asks for a table with the 458 functions (`table`), of which the numbers and the forms are
//! in the headers that Microsoft publishes. Those that are not here say so on the console and return an
//! error.
//!
//! - `object` has what is common to everything: the tree, the contexts and the references.
//! - `driver`, `device`, `pnp` and `interrupt` are what their names say.
//! - `children` has what a driver finds in its device, if it is a bus.
//! - `queue` and `request`, what the programs ask; `target`, what the driver asks of others, and
//!   `usb`, of a USB device.
//! - `work` has what is left for later, and `locks`, what they wait for.
//! - `memory`, `resources`, `registry` and `dma`, the rest.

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

mod children;
mod device;
mod dma;
mod driver;
mod guarded;
mod interrupt;
mod locks;
mod memory;
mod names;
mod nt;
mod object;
mod pnp;
mod properties;
mod queue;
mod registry;
mod request;
mod resources;
mod table;
mod target;
mod usb;
mod work;

use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;
use nt::*;

core::arch::global_asm!(".globl rust_eh_personality", "rust_eh_personality:", "ud2",);

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let line = info.location().map_or(0, |place| place.line());
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(WDF_VIOLATION, 0, line.into(), 0, 0) };
    loop {
        core::hint::spin_loop();
    }
}

/// `WDF_VIOLATION`: the driver has done something that it must not do.
const WDF_VIOLATION: u32 = 0x10D;

/// The same errors that Windows stops the system for.
fn violation(what: u64, which: u64) -> ! {
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(WDF_VIOLATION, what, which, 0, 0) };
    loop {
        core::hint::spin_loop();
    }
}

struct Pool;

#[global_allocator]
static POOL: Pool = Pool;

const TAG: u32 = u32::from_le_bytes(*b"KMDF");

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
///
/// # Safety
///
/// Only the kernel calls it.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn DriverEntry(_: *mut Driver, _: *const UnicodeString) -> i32 {
    SUCCESS
}

/// What a driver gives to ask for the table (`WDF_BIND_INFO`).
#[repr(C)]
pub struct BindInfo {
    size: u32,
    component: *const u16,
    version: [u32; 3],
    count: u32,
    table: *mut *const c_void,
    module: *const c_void,
}

/// # Safety
///
/// The driver calls it when it starts.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn WdfVersionBind(
    driver: *mut Driver,
    key: *const UnicodeString,
    info: *mut BindInfo,
    globals: *mut *mut driver::Globals,
) -> i32 {
    /// Up to 1.13 the driver has room for the whole table. Later, for where it is.
    const LAST_COPIED: usize = 438;
    const REVISION_MISMATCH: i32 = 0xC000_0059_u32 as i32;
    if info.is_null() || globals.is_null() || (*info).table.is_null() {
        return INVALID_PARAMETER;
    }
    let (count, [major, minor, _]) = ((*info).count as usize, (*info).version);
    if major != table::MAJOR || count > table::COUNT {
        DbgPrint(
            c"KMDF: el controlador es para la versión %u.%u, y esta es la %u.%u.\n".as_ptr(),
            major,
            minor,
            table::MAJOR,
            table::MINOR,
        );
        return REVISION_MISMATCH;
    }
    let own = table::address();
    if count <= LAST_COPIED {
        (*info).table.copy_from_nonoverlapping(own, count);
    } else {
        *(*info).table = own.cast();
    }
    *globals = driver::Globals::new(driver, key);
    SUCCESS
}

/// # Safety
///
/// The driver calls it when it ends.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn WdfVersionUnbind(
    _: *const UnicodeString,
    _: *mut BindInfo,
    globals: *mut driver::Globals,
) -> i32 {
    driver::Globals::free(globals);
    SUCCESS
}

/// The extensions of the framework are drivers that windrost does not have.
#[unsafe(no_mangle)]
pub extern "win64" fn WdfVersionBindClass(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> i32 {
    NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "win64" fn WdfVersionUnbindClass(_: *mut c_void, _: *mut c_void, _: *mut c_void) {}

#[unsafe(no_mangle)]
pub extern "win64" fn WdfLdrQueryInterface(_: *mut c_void) -> i32 {
    NOT_SUPPORTED
}
