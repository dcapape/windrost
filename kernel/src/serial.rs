//! Serial port COM1 (16550 UART). VirtualBox dumps it to a file.

use crate::arch::port::{inb, outb};
use core::sync::atomic::{AtomicBool, Ordering};

const COM1: u16 = 0x3F8;
const TRANSMIT_EMPTY: u8 = 1 << 5;

static PRESENT: AtomicBool = AtomicBool::new(false);

pub fn init() {
    // SAFETY: standard initialization sequence of a 16550 at the fixed address of COM1.
    unsafe {
        outb(COM1 + 1, 0x00); // no interrupts
        outb(COM1 + 3, 0x80); // divisor access
        outb(COM1, 0x01); // 115200 baudios
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x03); // 8 bits, no parity, 1 stop bit
        outb(COM1 + 2, 0xC7); // FIFO enabled and empty
        outb(COM1 + 4, 0x0F); // DTR, RTS and auxiliary outputs
        // The scratch register returns what was written only if there is a port.
        outb(COM1 + 7, 0xAE);
        if inb(COM1 + 7) != 0xAE {
            return;
        }
    }
    PRESENT.store(true, Ordering::Relaxed);
}

pub fn is_present() -> bool {
    PRESENT.load(Ordering::Relaxed)
}

pub fn write_str(s: &str) {
    if !PRESENT.load(Ordering::Relaxed) {
        return;
    }
    for byte in s.bytes() {
        // SAFETY: `init` has checked that the port exists.
        unsafe {
            while inb(COM1 + 5) & TRANSMIT_EMPTY == 0 {
                core::hint::spin_loop();
            }
            outb(COM1, byte);
        }
    }
}
