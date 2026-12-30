//! AMD PCnet cards (Am79C970A and Am79C973). Based on AMD's public data sheet of the second one.
//!
//! It does not use interrupts: the network stack looks at the rings on every tick.

use super::packet::{Mac, Nic};
use crate::arch::pci;
use crate::arch::port::{inb, inw, outw};
use crate::device::{Shared, wait};
use crate::memory::OutOfMemory;
use crate::scheduler;
use alloc::vec::Vec;
use comun::nt::Traffic;
use core::sync::atomic::{Ordering, fence};

const MODEL: (u16, u16) = (0x1022, 0x2000);

// Its ports, after the address of the card.
const DATA: u16 = 0x10;
const REGISTER: u16 = 0x12;
const RESET: u16 = 0x14;
const BUS_DATA: u16 = 0x16;

const STATUS: u16 = 0;
const START_LOW: u16 = 1;
const START_HIGH: u16 = 2;
const INTERRUPTS: u16 = 3;
const FEATURES: u16 = 4;
/// Of the bus: how the rings are.
const STYLE: u16 = 20;

const INITIALIZE: u16 = 1 << 0;
const START: u16 = 1 << 1;
const STOP: u16 = 1 << 2;
const SEND_NOW: u16 = 1 << 3;
const INITIALIZED: u16 = 1 << 8;
/// None of its reasons to interrupt.
const NO_INTERRUPTS: u16 = 0x5F00;
/// Fills in the frames that are too short.
const PAD_SHORT: u16 = 1 << 11;
/// With 32-bit addresses.
const LONG_ADDRESSES: u16 = 2;

/// Of an entry of the rings: the card has it, and the first and the last piece of a frame.
const OWNED: u32 = 1 << 31;
const FAILED: u32 = 1 << 30;
const WHOLE: u32 = 0b11 << 24;
const ALWAYS: u32 = 0xF000;

const BUFFER: usize = 2048;
/// How many entries each ring has, as a power of two.
const COUNT_BITS: u32 = 6;
const COUNT: usize = 1 << COUNT_BITS;
const ENTRY: usize = 16;
const CHECKSUM: usize = 4;

// Where each thing is in the memory for the card.
const RECEIVE_AT: usize = 0x40;
const TRANSMIT_AT: usize = RECEIVE_AT + COUNT * ENTRY;

pub struct Pcnet {
    ports: u16,
    mac: Mac,
    traffic: Traffic,
    rings: Shared,
    received: Shared,
    sent: Shared,
    receive_next: usize,
    transmit_next: usize,
}

/// How many bytes there are in a buffer, as the card wants it.
fn size(bytes: usize) -> u32 {
    ALWAYS | (bytes as u32).wrapping_neg() & 0xFFF
}

impl Pcnet {
    /// Finds a card and starts it.
    pub fn find() -> Result<Option<Self>, OutOfMemory> {
        let Some(device) = pci::devices().find(|device| device.id() == MODEL) else {
            return Ok(None);
        };
        let Some(ports) = device.ports(0) else {
            return Ok(None);
        };
        device.enable_ports();
        let buffers = || Shared::new(COUNT * BUFFER);
        let card = Self {
            ports,
            // SAFETY: they are the ports of the card, and reading them changes nothing.
            mac: core::array::from_fn(|at| unsafe { inb(ports + at as u16) }),
            traffic: Traffic::default(),
            rings: Shared::new(TRANSMIT_AT + COUNT * ENTRY)?,
            received: buffers()?,
            sent: buffers()?,
            receive_next: 0,
            transmit_next: 0,
        };
        let is_low = [card.rings, card.received, card.sent].map(|memory| memory.is_low());
        Ok((is_low == [true; 3] && card.start()).then_some(card))
    }

    fn write(&self, register: u16, value: u16) {
        // SAFETY: they are the ports of the card, which only this structure uses.
        unsafe {
            outw(self.ports + REGISTER, register);
            outw(self.ports + DATA, value);
        }
    }

    fn status(&self) -> u16 {
        // SAFETY: as in `write`.
        unsafe {
            outw(self.ports + REGISTER, STATUS);
            inw(self.ports + DATA)
        }
    }

    fn start(&self) -> bool {
        // SAFETY: as in `write`. Reading that port restarts it.
        unsafe { inw(self.ports + RESET) };
        scheduler::sleep_ms(1);
        self.write(STATUS, STOP);
        // SAFETY: as in `write`.
        unsafe {
            outw(self.ports + REGISTER, STYLE);
            outw(self.ports + BUS_DATA, LONG_ADDRESSES);
        }
        self.write(INTERRUPTS, NO_INTERRUPTS);
        self.write(FEATURES, PAD_SHORT);
        for index in 0..COUNT {
            let address = (self.received.address + (index * BUFFER) as u64) as u32;
            let entry = [address, OWNED | size(BUFFER), 0, 0];
            self.rings.write(RECEIVE_AT + index * ENTRY, entry);
        }
        let [a, b, c, d, e, f] = self.mac;
        let place = |at: usize| (self.rings.address + at as u64) as u32;
        let start = [
            COUNT_BITS << 20 | COUNT_BITS << 28,
            u32::from_le_bytes([a, b, c, d]),
            u32::from_le_bytes([e, f, 0, 0]),
            // All the groups: those of no interest are discarded later.
            u32::MAX,
            u32::MAX,
            place(RECEIVE_AT),
            place(TRANSMIT_AT),
        ];
        self.rings.write(0, start);
        fence(Ordering::SeqCst);
        self.write(START_LOW, self.rings.address as u16);
        self.write(START_HIGH, (self.rings.address >> 16) as u16);
        self.write(STATUS, INITIALIZE);
        if !wait(1000, || self.status() & INITIALIZED != 0) {
            return false;
        }
        self.write(STATUS, INITIALIZED | START);
        true
    }
}

impl Nic for Pcnet {
    fn mac(&self) -> Mac {
        self.mac
    }

    fn traffic(&self) -> Traffic {
        self.traffic
    }

    fn receive(&mut self, target: &mut Vec<u8>) -> bool {
        loop {
            let index = self.receive_next;
            let at = RECEIVE_AT + index * ENTRY;
            let state: u32 = self.rings.read(at + 4);
            if state & OWNED != 0 {
                return false;
            }
            fence(Ordering::SeqCst);
            let length = (self.rings.read::<u32>(at + 8) & 0xFFF) as usize;
            let is_whole = state & (WHOLE | FAILED) == WHOLE;
            let is_valid = is_whole && (CHECKSUM + 1..=BUFFER).contains(&length);
            if is_valid {
                target.clear();
                target.resize(length - CHECKSUM, 0);
                self.received.copy_to(index * BUFFER, target);
            }
            // It is given back to the card.
            self.rings.write(at + 8, 0_u32);
            fence(Ordering::SeqCst);
            self.rings.write(at + 4, OWNED | size(BUFFER));
            self.receive_next = (index + 1) % COUNT;
            if is_valid {
                self.traffic.received += 1;
                self.traffic.received_bytes += target.len() as u64;
                return true;
            }
        }
    }

    /// If there is no room left it is lost, as on any network.
    fn send(&mut self, frame: &[u8]) {
        let index = self.transmit_next;
        let at = TRANSMIT_AT + index * ENTRY;
        if self.rings.read::<u32>(at + 4) & OWNED != 0 || frame.len() > BUFFER {
            return;
        }
        self.sent.fill(index * BUFFER, frame);
        let address = (self.sent.address + (index * BUFFER) as u64) as u32;
        self.rings.write(at, address);
        self.rings.write(at + 8, 0_u32);
        fence(Ordering::SeqCst);
        self.rings.write(at + 4, OWNED | WHOLE | size(frame.len()));
        fence(Ordering::SeqCst);
        self.write(STATUS, SEND_NOW);
        self.transmit_next = (index + 1) % COUNT;
        self.traffic.sent += 1;
        self.traffic.sent_bytes += frame.len() as u64;
    }
}
