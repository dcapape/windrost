//! AMD PCnet cards (Am79C970A and Am79C973). Based on AMD's public data sheet of the second one.
//!
//! It interrupts when something arrives, and then keeps quiet until the network stack has looked at the
//! rings.

use super::packet::{Mac, Nic};
use crate::arch::lines::Attend;
use crate::arch::pci::{self, Device};
use crate::arch::port::{inb, inw, outw};
use crate::device::{Shared, wait};
use crate::inventory;
use crate::memory::OutOfMemory;
use crate::scheduler;
use crate::sync::SpinLock;
use alloc::boxed::Box;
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
/// That it can interrupt.
const AWAKE: u16 = 1 << 6;
const INITIALIZED: u16 = 1 << 8;
/// Something has arrived. It is cleared by writing it.
const ARRIVED: u16 = 1 << 10;
/// None of its reasons to interrupt, except that one.
const ONLY_ARRIVALS: u16 = 0x5B00;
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

/// The register is chosen first and then it is used, and the interrupt also does it.
static REGISTERS: SpinLock<()> = SpinLock::new(());

fn write(ports: u16, register: u16, value: u16) {
    let _lock = REGISTERS.lock();
    // SAFETY: they are the ports of the card, which only this module uses.
    unsafe {
        outw(ports + REGISTER, register);
        outw(ports + DATA, value);
    }
}

fn status(ports: u16) -> u16 {
    let _lock = REGISTERS.lock();
    // SAFETY: as in `write`.
    unsafe {
        outw(ports + REGISTER, STATUS);
        inw(ports + DATA)
    }
}

pub struct Pcnet {
    device: Device,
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
        let is_it = |device: &Device| device.id() == MODEL && inventory::is_usable(device);
        let Some(device) = pci::devices().find(is_it) else {
            return Ok(None);
        };
        let Some(ports) = device.ports(0) else {
            return Ok(None);
        };
        device.enable_ports();
        let buffers = || Shared::new(COUNT * BUFFER);
        let card = Self {
            device,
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
        if is_low == [true; 3] && card.start() {
            inventory::attach(device, "pcnet");
            return Ok(Some(card));
        }
        inventory::fail(device, "pcnet");
        Ok(None)
    }

    fn write(&self, register: u16, value: u16) {
        write(self.ports, register, value);
    }

    fn status(&self) -> u16 {
        status(self.ports)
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
        self.write(INTERRUPTS, ONLY_ARRIVALS);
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

impl Drop for Pcnet {
    fn drop(&mut self) {
        self.stop();
        for memory in [self.rings, self.received, self.sent] {
            // SAFETY: the card can no longer reach it, and nobody else has it.
            unsafe { memory.free() };
        }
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
        // Whether it can interrupt is written each time. If it could not, whoever has to look at it has
        // already been told.
        self.write(STATUS, SEND_NOW | AWAKE);
        self.transmit_next = (index + 1) % COUNT;
        self.traffic.sent += 1;
        self.traffic.sent_bytes += frame.len() as u64;
    }

    fn device(&self) -> Option<Device> {
        Some(self.device)
    }

    fn stop(&mut self) {
        self.write(STATUS, STOP);
        self.device.disable();
    }

    fn interrupts(&self) -> Option<(Device, Attend)> {
        let ports = self.ports;
        let attend = move || {
            let is_own = status(ports) & ARRIVED != 0;
            if is_own {
                // And without `AWAKE`.
                write(ports, STATUS, ARRIVED);
            }
            is_own
        };
        Some((self.device, Box::new(attend)))
    }

    /// If something has arrived since the last interrupt, it calls right away.
    fn rearm(&mut self) -> bool {
        self.write(STATUS, AWAKE);
        true
    }
}
