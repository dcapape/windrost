//! What the VirtIO devices have in common: how they are started and their queues (Virtual I/O Device
//! specification 1.1, over PCI). The old way, from before version 1.0, is not supported.

use crate::arch::pci::{self, Device};
use crate::device::{Registers, Shared, wait};
use crate::inventory;
use crate::memory::OutOfMemory;
use alloc::vec::Vec;
use core::sync::atomic::{Ordering, fence};

const VENDOR: u16 = 0x1AF4;

// The common registers.
const FEATURES_PART: u64 = 0x00;
const FEATURES: u64 = 0x04;
const ACCEPTED_PART: u64 = 0x08;
const ACCEPTED: u64 = 0x0C;
const STATUS: u64 = 0x14;
const QUEUE: u64 = 0x16;
const QUEUE_SIZE: u64 = 0x18;
const QUEUE_MESSAGE: u64 = 0x1A;
const QUEUE_ENABLE: u64 = 0x1C;
const QUEUE_BELL: u64 = 0x1E;
const QUEUE_ENTRIES: u64 = 0x20;
const QUEUE_OFFERED: u64 = 0x28;
const QUEUE_USED: u64 = 0x30;

// Its status, which grows as it is started.
const SEEN: u8 = 1;
const KNOWN: u8 = 2;
const RUNNING: u8 = 4;
const AGREED: u8 = 8;

/// That it speaks as version 1.0 says.
const MODERN: u64 = 1 << 32;

pub struct Virtio {
    pub device: Device,
    /// Reading it says whether it has interrupted, and makes it stop.
    pub cause: Option<Registers>,
    common: Registers,
    bells: Registers,
    bell_step: u64,
    /// The registers of each kind of device.
    pub own: Registers,
    /// Those that it has from among those that were wanted.
    pub features: u64,
    /// It interrupts with the first message (MSI-X), and not with its line. It has to be said before asking
    /// for the queues.
    pub uses_messages: bool,
}

impl Virtio {
    /// Looks for one of the kinds with those numbers and starts it with the features it has from
    /// among those that are wanted.
    pub fn find(models: &[u16], wanted: u64) -> Result<Option<Self>, OutOfMemory> {
        let is_known = |device: &Device| {
            let (vendor, model) = device.id();
            vendor == VENDOR && models.contains(&model) && inventory::is_usable(device)
        };
        for device in pci::devices().filter(is_known) {
            device.enable();
            if let Some(mut found) = Self::open(device)?
                && let Some(features) = found.agree(wanted)
            {
                found.features = features;
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// The device says in its capabilities where each group of registers is.
    fn open(device: Device) -> Result<Option<Self>, OutOfMemory> {
        const COMMON: u8 = 1;
        const BELLS: u8 = 2;
        const CAUSE: u8 = 3;
        const OWN: u8 = 4;
        const VENDOR_KIND: u8 = 0x09;
        let find = |wanted: u8| {
            let mut all = device.capabilities();
            all.find(|&at| {
                let start = device.read(at);
                start as u8 == VENDOR_KIND && (start >> 24) as u8 == wanted
            })
        };
        let map = |at: u8| {
            let bar = device.read(at + 4) as u8;
            let (offset, size) = (device.read(at + 8), device.read(at + 12));
            // Not all of them say the size of theirs.
            Registers::map(device, bar, offset as u64, size.max(64) as u64)
        };
        let (Some(common), Some(bells), Some(own)) = (find(COMMON), find(BELLS), find(OWN)) else {
            return Ok(None);
        };
        let bell_step = device.read(bells + 16) as u64;
        let (Some(common), Some(bells), Some(own)) = (map(common)?, map(bells)?, map(own)?) else {
            return Ok(None);
        };
        let cause = match find(CAUSE) {
            Some(at) => map(at)?,
            None => None,
        };
        Ok(Some(Self {
            device,
            cause,
            common,
            bells,
            bell_step,
            own,
            features: 0,
            uses_messages: false,
        }))
    }

    /// The physical address and the size of one of the regions of memory that it shares.
    pub fn shared_region(&self, number: u8) -> Option<(u64, u64)> {
        const VENDOR_KIND: u8 = 0x09;
        const SHARED: u8 = 8;
        let device = self.device;
        let at = device.capabilities().find(|&at| {
            let start = device.read(at);
            let is_shared = start as u8 == VENDOR_KIND && (start >> 24) as u8 == SHARED;
            is_shared && (device.read(at + 4) >> 8) as u8 == number
        })?;
        let long = |low: u8, high: u8| {
            (device.read(at + high) as u64) << 32 | device.read(at + low) as u64
        };
        let (offset, size) = (long(8, 16), long(12, 20));
        let region = device.memory(device.read(at + 4) as u8)?;
        (size != 0).then_some((region + offset, size))
    }

    /// Returns the features it accepts.
    fn agree(&self, wanted: u64) -> Option<u64> {
        let common = self.common;
        common.write(STATUS, 0_u8);
        if !wait(1000, || common.read::<u8>(STATUS) == 0) {
            return None;
        }
        common.write(STATUS, SEEN);
        common.write(STATUS, SEEN | KNOWN);
        let mut offered = 0;
        for part in 0..2 {
            common.write(FEATURES_PART, part as u32);
            offered |= (common.read::<u32>(FEATURES) as u64) << (part * 32);
        }
        if offered & MODERN == 0 {
            return None;
        }
        let accepted = offered & (wanted | MODERN);
        for part in 0..2 {
            common.write(ACCEPTED_PART, part as u32);
            common.write(ACCEPTED, (accepted >> (part * 32)) as u32);
        }
        common.write(STATUS, SEEN | KNOWN | AGREED);
        (common.read::<u8>(STATUS) & AGREED != 0).then_some(accepted)
    }

    /// Once the queues are there.
    pub fn run(&self) {
        self.common.write(STATUS, SEEN | KNOWN | AGREED | RUNNING);
    }

    /// It no longer does anything, nor touches the memory.
    pub fn stop(&self) {
        self.common.write(STATUS, 0_u8);
        // One that does not answer stops reaching the memory all the same.
        _ = wait(1000, || self.common.read::<u8>(STATUS) == 0);
        self.device.disable();
    }

    pub fn queue(&self, number: u16) -> Result<Option<Queue>, OutOfMemory> {
        let common = self.common;
        common.write(QUEUE, number);
        let size = common.read::<u16>(QUEUE_SIZE).min(Queue::MOST);
        if size == 0 {
            return Ok(None);
        }
        common.write(QUEUE_SIZE, size);
        let memory = Shared::new(Queue::MEMORY)?;
        for (register, offset) in [
            (QUEUE_ENTRIES, 0),
            (QUEUE_OFFERED, Queue::OFFERED),
            (QUEUE_USED, Queue::USED),
        ] {
            common.write_long(register, memory.address + offset as u64);
        }
        if self.uses_messages {
            common.write(QUEUE_MESSAGE, 0_u16);
        }
        let bell = common.read::<u16>(QUEUE_BELL) as u64 * self.bell_step;
        common.write(QUEUE_ENABLE, 1_u16);
        Ok(Some(Queue {
            number,
            size,
            memory,
            bell: self.bells.from(bell),
            free: (0..size).rev().collect(),
            offered: 0,
            seen: 0,
        }))
    }
}

/// Whether the device interrupts for a queue.
#[derive(Clone, Copy)]
pub struct Notices(Shared);

impl Notices {
    pub fn set(self, are_wanted: bool) {
        const NONE: u16 = 1;
        self.0
            .write(Queue::OFFERED, if are_wanted { 0 } else { NONE });
        fence(Ordering::SeqCst);
    }
}

/// A piece of memory of a request: its address, its size and whether the device writes in it.
pub type Piece = (u64, u32, bool);

/// A queue of requests. Each one is a chain of pieces.
pub struct Queue {
    number: u16,
    size: u16,
    memory: Shared,
    bell: Registers,
    /// The entries that are in no request.
    free: Vec<u16>,
    offered: u16,
    seen: u16,
}

impl Queue {
    const MOST: u16 = 256;
    const ENTRY: usize = 16;
    const OFFERED: usize = Self::MOST as usize * Self::ENTRY;
    const USED: usize = Self::OFFERED + 1024;
    const MEMORY: usize = Self::USED + 4 + Self::MOST as usize * 8 + 4;

    const CONTINUES: u16 = 1;
    const WRITTEN: u16 = 2;

    /// Gives back its memory.
    ///
    /// # Safety
    /// The device has stopped, and nobody uses the queue or its `notices` again.
    pub unsafe fn free(&mut self) {
        // SAFETY: the caller guarantees it.
        unsafe { self.memory.free() };
    }

    /// Hands over a request, and returns the number with which it will come back, or nothing if
    /// there is no room.
    pub fn offer(&mut self, pieces: &[Piece]) -> Option<u16> {
        if self.free.len() < pieces.len() {
            return None;
        }
        let entries = self.free.split_off(self.free.len() - pieces.len());
        for (index, &(address, size, is_written)) in pieces.iter().enumerate() {
            let next = entries.get(index + 1);
            let mut flags = if is_written { Self::WRITTEN } else { 0 };
            if next.is_some() {
                flags |= Self::CONTINUES;
            }
            let at = entries[index] as usize * Self::ENTRY;
            self.memory.write(at, address);
            self.memory.write(at + 8, size);
            self.memory.write(at + 12, flags);
            self.memory.write(at + 14, next.copied().unwrap_or(0));
        }
        let slot = (self.offered % self.size) as usize;
        self.memory.write(Self::OFFERED + 4 + slot * 2, entries[0]);
        fence(Ordering::SeqCst);
        self.offered = self.offered.wrapping_add(1);
        self.memory.write(Self::OFFERED + 2, self.offered);
        fence(Ordering::SeqCst);
        Some(entries[0])
    }

    /// Asks the device to interrupt, or not to, when it finishes with a request.
    pub fn set_notices(&self, are_wanted: bool) {
        self.notices().set(are_wanted);
    }

    /// The same, for the interrupt.
    pub fn notices(&self) -> Notices {
        Notices(self.memory)
    }

    /// Whether it has finished with some that have not been taken.
    pub fn has_answers(&self) -> bool {
        fence(Ordering::SeqCst);
        self.memory.read::<u16>(Self::USED + 2) != self.seen
    }

    /// Tells the device that there is something new.
    pub fn ring(&self) {
        self.bell.write(0, self.number);
    }

    /// The next request with which it has finished, and how much it has written.
    pub fn take(&mut self) -> Option<(u16, usize)> {
        if self.memory.read::<u16>(Self::USED + 2) == self.seen {
            return None;
        }
        fence(Ordering::SeqCst);
        let slot = (self.seen % self.size) as usize;
        let [first, length]: [u32; 2] = self.memory.read(Self::USED + 4 + slot * 8);
        self.seen = self.seen.wrapping_add(1);
        let first = first as u16 % self.size;
        let mut entry = first;
        loop {
            self.free.push(entry);
            let at = entry as usize * Self::ENTRY;
            if self.memory.read::<u16>(at + 12) & Self::CONTINUES == 0 {
                break;
            }
            entry = self.memory.read(at + 14);
        }
        Some((first, length as usize))
    }
}
