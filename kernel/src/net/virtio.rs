//! The VirtIO network card.
//!
//! It interrupts when something arrives, and then keeps quiet until the network stack has looked at the
//! queues.

use super::packet::{Mac, Nic};
use crate::arch::lines::Attend;
use crate::arch::pci::Device;
use crate::device::Shared;
use crate::inventory;
use crate::memory::OutOfMemory;
use crate::virtio::{Queue, Virtio};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::Traffic;

const MODELS: [u16; 2] = [0x1041, 0x1000];
/// That it says its address.
const HAS_ADDRESS: u64 = 1 << 5;

const RECEIVE: u16 = 0;
const TRANSMIT: u16 = 1;

/// Before each frame, about things that are not used.
const HEADER: usize = 12;
const BUFFER: usize = 2048;
/// How many frames are being received or sent at once, at most.
const COUNT: usize = 128;

pub struct VirtioNet {
    device: Virtio,
    mac: Mac,
    traffic: Traffic,
    receive: Queue,
    transmit: Queue,
    /// The memory of the frames, and which one each request has.
    received: (Shared, Vec<usize>),
    sent: (Shared, Vec<usize>),
    /// The ones that are not being sent.
    free: Vec<usize>,
    is_stopped: bool,
}

impl VirtioNet {
    /// Finds a card and starts it.
    pub fn find() -> Result<Option<Self>, OutOfMemory> {
        let Some(device) = Virtio::find(&MODELS, HAS_ADDRESS)? else {
            return Ok(None);
        };
        let mac = core::array::from_fn(|at| device.own.read(at as u64));
        let (Some(receive), Some(transmit)) = (device.queue(RECEIVE)?, device.queue(TRANSMIT)?)
        else {
            return Ok(None);
        };
        device.run();
        inventory::attach(device.device, "virtio-net");
        // The number of a request is always less than that.
        let owners = || alloc::vec![0; 256];
        let mut card = Self {
            device,
            mac,
            traffic: Traffic::default(),
            receive,
            transmit,
            received: (Shared::new(COUNT * BUFFER)?, owners()),
            sent: (Shared::new(COUNT * BUFFER)?, owners()),
            free: (0..COUNT).collect(),
            is_stopped: false,
        };
        for index in 0..COUNT {
            card.expect(index);
        }
        // Those that have been sent are looked at before sending another one.
        card.transmit.set_notices(false);
        card.receive.ring();
        Ok(Some(card))
    }

    /// Leaves one of the buffers for the next frame that arrives.
    fn expect(&mut self, index: usize) {
        let address = self.received.0.address + (index * BUFFER) as u64;
        if let Some(number) = self.receive.offer(&[(address, BUFFER as u32, true)]) {
            self.received.1[number as usize] = index;
        }
    }
}

impl Drop for VirtioNet {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: the card can no longer reach any of it, and whoever attended its interrupts has
        // already been told to leave.
        unsafe {
            self.receive.free();
            self.transmit.free();
            self.received.0.free();
            self.sent.0.free();
        }
    }
}

impl Nic for VirtioNet {
    fn mac(&self) -> Mac {
        self.mac
    }

    fn traffic(&self) -> Traffic {
        self.traffic
    }

    fn receive(&mut self, target: &mut Vec<u8>) -> bool {
        while let Some((number, length)) = self.receive.take() {
            let index = self.received.1[number as usize];
            let is_valid = (HEADER + 1..=BUFFER).contains(&length);
            if is_valid {
                target.clear();
                target.resize(length - HEADER, 0);
                self.received.0.copy_to(index * BUFFER + HEADER, target);
                self.traffic.received += 1;
                self.traffic.received_bytes += target.len() as u64;
            }
            self.expect(index);
            self.receive.ring();
            if is_valid {
                return true;
            }
        }
        false
    }

    /// If there is no room left it is lost, as on any network.
    fn send(&mut self, frame: &[u8]) {
        while let Some((number, _)) = self.transmit.take() {
            self.free.push(self.sent.1[number as usize]);
        }
        if HEADER + frame.len() > BUFFER {
            return;
        }
        let Some(index) = self.free.pop() else { return };
        let memory = &self.sent.0;
        memory.fill(index * BUFFER, &[0; HEADER]);
        memory.fill(index * BUFFER + HEADER, frame);
        let address = memory.address + (index * BUFFER) as u64;
        let size = (HEADER + frame.len()) as u32;
        let Some(number) = self.transmit.offer(&[(address, size, false)]) else {
            self.free.push(index);
            return;
        };
        self.sent.1[number as usize] = index;
        self.transmit.ring();
        self.traffic.sent += 1;
        self.traffic.sent_bytes += frame.len() as u64;
    }

    fn device(&self) -> Option<Device> {
        Some(self.device.device)
    }

    fn stop(&mut self) {
        if !core::mem::replace(&mut self.is_stopped, true) {
            self.device.stop();
        }
    }

    fn interrupts(&self) -> Option<(Device, Attend)> {
        const FROM_QUEUE: u8 = 1;
        let (cause, notices) = (self.device.cause?, self.receive.notices());
        let attend = move || {
            let is_own = cause.read::<u8>(0) & FROM_QUEUE != 0;
            if is_own {
                notices.set(false);
            }
            is_own
        };
        Some((self.device.device, Box::new(attend)))
    }

    fn rearm(&mut self) -> bool {
        self.receive.set_notices(true);
        !self.receive.has_answers()
    }
}
