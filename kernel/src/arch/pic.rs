//! The two 8259s, through which the keyboard, mouse and disk interrupts arrive. Their requests go
//! to the local APIC through the LINT0 pin, as in an old PC.

use super::port::{inb, outb};

/// Vector of the first of the 16 lines.
pub const FIRST: u8 = 0x30;
pub const LAST: u8 = FIRST + 15;
/// The disk's.
pub const DISK: u8 = FIRST + 14;

const MASTER: u16 = 0x20;
const SLAVE: u16 = 0xA0;
const CASCADE: u16 = 1 << 2;
const KEYBOARD: u16 = 1 << 1;
const MOUSE: u16 = 1 << 12;
const PRIMARY_IDE: u16 = 1 << 14;

/// Lets through only the lines that are handled.
pub fn init() {
    let enabled = CASCADE | KEYBOARD | MOUSE | PRIMARY_IDE;
    let sequence = [
        (MASTER, 0x11), // begins the configuration, in cascade
        (SLAVE, 0x11),
        (MASTER + 1, FIRST),
        (SLAVE + 1, FIRST + 8),
        (MASTER + 1, 4), // the slave is on line 2
        (SLAVE + 1, 2),
        (MASTER + 1, 1), // modo 8086
        (SLAVE + 1, 1),
        (MASTER + 1, !enabled as u8),
        (SLAVE + 1, (!enabled >> 8) as u8),
    ];
    for (port, value) in sequence {
        // SAFETY: it is the 8259 startup sequence. Reading port 0x80, which nobody uses, gives it
        // time.
        unsafe {
            outb(port, value);
            inb(0x80);
        }
    }
}

/// Acknowledges the interrupt of a vector.
pub fn end_of_interrupt(vector: u8) {
    const IN_SERVICE: u8 = 0x0B;
    const END: u8 = 0x20;
    let line = vector - FIRST;
    let chip = if line < 8 { MASTER } else { SLAVE };
    // SAFETY: they are the normal 8259 commands.
    unsafe {
        // Lines 7 and 15 are also used for spurious interrupts.
        let spurious = line % 8 == 7 && {
            outb(chip, IN_SERVICE);
            inb(chip) & 0x80 == 0
        };
        if !spurious {
            outb(chip, END);
        }
        if chip == SLAVE {
            outb(MASTER, END);
        }
    }
}
