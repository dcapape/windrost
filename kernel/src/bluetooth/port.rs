//! A radio on the second serial port (COM2), as in the boards that have one soldered. In a virtual
//! machine, whoever is on the other side can be a made-up one: that is how it is tested.

use super::exchange;
use crate::arch::port::{inb, outb};
use crate::scheduler;
use crate::time;
use ::bluetooth::hci::{self, Assembler, happening, order};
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

pub struct Port {
    assembler: Assembler,
    /// What has not been sent yet.
    waiting: VecDeque<u8>,
}

impl Port {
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
            assembler: Assembler::default(),
            waiting: VecDeque::new(),
        })
    }

    /// Tells it to start afresh: only a radio answers that it has done it.
    pub fn is_radio(&mut self) -> bool {
        const TRIES: u32 = 50;
        self.queue(&hci::command(order::RESET, &[]));
        for _ in 0..TRIES {
            self.write();
            scheduler::sleep_ms(10);
            self.read();
            while let Some(packet) = self.assembler.take() {
                let [low, high] = order::RESET.to_le_bytes();
                if matches!(packet.data[..], [happening::COMMAND_COMPLETE, _, _, a, b, ..] if [a, b] == [low, high])
                {
                    return true;
                }
            }
        }
        false
    }

    fn read(&mut self) {
        /// More than what arrives in a tick: nobody can keep it here.
        const MOST: usize = 16 * 1024;
        let mut last = time::uptime();
        let mut count = 0;
        while count < MOST {
            // SAFETY: the port is there, and reading takes out what has arrived.
            unsafe {
                if inb(LINE) & HAS_DATA != 0 {
                    self.assembler.push(&[inb(COM2)]);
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

    fn queue(&mut self, packet: &hci::Packet) {
        self.waiting.push_back(packet.kind as u8);
        self.waiting.extend(&packet.data);
    }

    /// Sends what fits in the time that there is. The rest stays for the next time: half a packet
    /// would leave the other side not knowing where the next one starts.
    fn write(&mut self) {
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

    pub fn serve(&mut self) {
        self.read();
        let mut received = alloc::vec::Vec::new();
        received.extend(core::iter::from_fn(|| self.assembler.take()));
        for packet in exchange(&received) {
            self.queue(&packet);
        }
        self.write();
    }
}
