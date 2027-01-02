//! What the drivers of the wifi cards have in common. Each one is a file of its own (`.sys`), with the
//! library of its maker, in `wifi/drivers`. windrost only loads that of the card that there is.
//!
//! They are drivers of Windows as far as Plug and Play goes, but what they need of their card, and the
//! network that they give, go through functions that only windrost has (`wifi::apart`).
//!
//! - `device` is Plug and Play: each device has a thread of its own, which starts its card.
//! - `card` starts the card, offers it to the kernel, and starts it again if it fails.
//! - `pci` and `usb` are how the libraries reach it.
//! - `host` has the functions of the kernel.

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

mod card;
mod device;
#[allow(dead_code, reason = "`kmdf` uses it")]
#[path = "../../../kmdf/src/guarded.rs"]
mod guarded;
mod host;
#[allow(dead_code, reason = "`kmdf` uses the rest")]
#[path = "../../../kmdf/src/nt.rs"]
pub mod nt;
pub mod pci;
pub mod usb;

pub use card::attend;
pub use device::{Found, entry};
pub use host::{Computer, computer, now, random_mac, rest, say, sleep};

use core::alloc::{GlobalAlloc, Layout};
use nt::*;

// Nothing unwinds here, but without `lto` the code of `alloc` mentions it, and what comes with the
// compiler for that asks `kernel32.dll` for functions that the kernel does not have.
core::arch::global_asm!(
    ".globl rust_eh_personality",
    "rust_eh_personality:",
    ".globl _Unwind_Resume",
    "_Unwind_Resume:",
    "ud2",
);

/// Makes `DriverEntry`, with the function that attends to each device: it is called on a thread of its own
/// and returns when it is over, saying whether it has worked.
#[macro_export]
macro_rules! driver {
    ($attend:path) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "win64" fn DriverEntry(
            driver: *mut $crate::nt::Driver,
            _: *const $crate::nt::UnicodeString,
        ) -> i32 {
            unsafe { $crate::entry(driver, $attend) }
        }
    };
}

/// `println!`, for the console of the kernel.
#[macro_export]
macro_rules! say {
    ($($text:tt)*) => { $crate::say(&$crate::format!($($text)*)) };
}

#[doc(hidden)]
pub use alloc::format;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    /// `DRIVER_VIOLATION`.
    const VIOLATION: u32 = 0xC4;
    let line = info.location().map_or(0, |place| place.line());
    host::say(&format!("Wifi: el controlador ha fallado: {info}"));
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(VIOLATION, 0, line.into(), 0, 0) };
    loop {
        core::hint::spin_loop();
    }
}

struct Pool;

#[global_allocator]
static POOL: Pool = Pool;

const TAG: u32 = u32::from_le_bytes(*b"WiFi");

// SAFETY: the memory of the kernel is aligned to 16 bytes, and nothing here asks for more.
unsafe impl GlobalAlloc for Pool {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ExAllocatePoolWithTag(NON_PAGED, layout.size(), TAG)
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        ExFreePoolWithTag(block, TAG);
    }
}
