//! The second serial port (COM2). In a virtual machine, whoever is on the other side can be a
//! made-up Bluetooth radio or wifi card: that is how they are tested.

use crate::arch::port::{inb, outb};
use crate::time;
use alloc::collections::VecDeque;
use core::hint::spin_loop;

const COM2: u16 = 0x2F8;
const LINE: u16 = COM2 + 5;
const HAS_DATA: u8 = 1 << 0;
const HAS_ROOM: u8 = 1 << 5;
/// Bytes that fit in it.
const ROOM: usize = 16;

/// What it is given to receive something else after the last byte: 100 µs, in units of the clock.
const GRACE: i64 = 1_000;

pub struct Second {
    /// What has not been sent yet.
    waiting: VecDeque<u8>,
}

impl Second {
    /// Whether there is a port. That says nothing about what is on the other side.
    pub fn find() -> Option<Self> {
        // SAFETY: the same sequence as that of COM1, at the fixed address of COM2.
        let is_there = unsafe {
            outb(COM2 + 7, 0x5A);
            inb(COM2 + 7) == 0x5A
        };
        if !is_there {
            return None;
        }
        // SAFETY: same as above.
        unsafe {
            outb(COM2 + 1, 0x00);
            outb(COM2 + 3, 0x80);
            outb(COM2, 0x01); // 115200 bauds
            outb(COM2 + 1, 0x00);
            outb(COM2 + 3, 0x03);
            outb(COM2 + 2, 0xC7);
            outb(COM2 + 4, 0x03);
        }
        Some(Self {
            waiting: VecDeque::new(),
        })
    }

    pub fn read(&mut self, mut take: impl FnMut(u8)) {
        /// More than what arrives in a tick: nobody can keep it here.
        const MOST: usize = 16 * 1024;
        let mut last = time::uptime();
        let mut count = 0;
        while count < MOST {
            // SAFETY: the port is there, and reading takes out what has arrived.
            unsafe {
                if inb(LINE) & HAS_DATA != 0 {
                    take(inb(COM2));
                    count += 1;
                    last = time::uptime();
                    continue;
                }
            }
            if count == 0 || time::uptime() - last > GRACE {
                break;
            }
            spin_loop();
        }
    }

    pub fn queue(&mut self, bytes: &[u8]) {
        self.waiting.extend(bytes);
    }

    /// Sends what fits in the time that there is. The rest stays for the next time: half a packet
    /// would leave the other side not knowing where the next one starts.
    pub fn write(&mut self) {
        /// Of the 10 ms of a tick.
        const TURN: i64 = 80_000;
        let start = time::uptime();
        while !self.waiting.is_empty() && time::uptime() - start < TURN {
            // SAFETY: the port is there.
            if unsafe { inb(LINE) } & HAS_ROOM == 0 {
                spin_loop();
                continue;
            }
            let count = self.waiting.len().min(ROOM);
            for byte in self.waiting.drain(..count) {
                // SAFETY: there is room for all of them.
                unsafe { outb(COM2, byte) };
            }
        }
    }
}
