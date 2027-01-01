//! Intel PRO/1000 cards (82540EM and similar), which is the one VirtualBox emulates. Based on
//! Intel's public manual for programmers (PCI/PCI-X Family of Gigabit Ethernet Controllers).
//!
//! It interrupts when something arrives, and then keeps quiet until the network stack has looked at the
//! rings.

use super::packet::{Mac, Nic};
use crate::arch::lines::Attend;
use crate::arch::pci::{self, Device};
use crate::device::map_in_place;
use crate::inventory;
use crate::memory::{NETWORK_BASE, OutOfMemory, frames, phys_to_virt};
use crate::scheduler;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::Traffic;
use core::ptr;
use core::sync::atomic::{Ordering, fence};

const INTEL: u16 = 0x8086;
/// 82540EM, 82545EM and 82543GC, the three that VirtualBox has always had, and 82574L and 82583V,
/// which it has added later.
const MODELS: [u16; 5] = [0x100E, 0x100F, 0x1004, 0x10D3, 0x150C];
const REGISTERS_SIZE: u64 = 128 * 1024;

const CONTROL: u64 = 0x0000;
/// Why it has interrupted. It is cleared by reading it or by writing the same.
const INTERRUPT_CAUSE: u64 = 0x00C0;
const INTERRUPT_MASK_SET: u64 = 0x00D0;
const INTERRUPT_MASK_CLEAR: u64 = 0x00D8;
const RECEIVE_CONTROL: u64 = 0x0100;
const TRANSMIT_CONTROL: u64 = 0x0400;
const TRANSMIT_GAP: u64 = 0x0410;
/// Base of the registers of each ring.
const RECEIVE_RING: u64 = 0x2800;
const TRANSMIT_RING: u64 = 0x3800;
const MULTICAST_TABLE: u64 = 0x5200;
const ADDRESS_LOW: u64 = 0x5400;
const ADDRESS_HIGH: u64 = 0x5404;

// Within a ring.
const BASE_LOW: u64 = 0x00;
const BASE_HIGH: u64 = 0x04;
const LENGTH: u64 = 0x08;
const HEAD: u64 = 0x10;
const TAIL: u64 = 0x18;

/// Something has arrived, there is little room left or there was none.
const ARRIVALS: u32 = 1 << 7 | 1 << 4 | 1 << 6;

const CONTROL_AUTO_SPEED: u32 = 1 << 5;
const CONTROL_LINK_UP: u32 = 1 << 6;
const CONTROL_RESET: u32 = 1 << 26;

const RECEIVE_ENABLE: u32 = 1 << 1;
const RECEIVE_BROADCAST: u32 = 1 << 15;
const RECEIVE_STRIP_CRC: u32 = 1 << 26;

const TRANSMIT_ENABLE: u32 = 1 << 1;
const TRANSMIT_PAD_SHORT: u32 = 1 << 3;
// Values that the manual recommends for full duplex.
const TRANSMIT_COLLISIONS: u32 = 0x10 << 4 | 0x40 << 12;
const TRANSMIT_GAP_COPPER: u32 = 10 | 8 << 10 | 6 << 20;

const DONE: u8 = 1 << 0;
const END_OF_PACKET: u8 = 1 << 1;
/// End of packet, with the CRC added by the card and a notification on completion.
const COMMAND_SEND: u8 = 1 << 0 | 1 << 1 | 1 << 3;

const BUFFER_SIZE: usize = 2048;
const RECEIVE_COUNT: usize = 256;
const TRANSMIT_COUNT: usize = 64;

#[repr(C)]
#[derive(Clone, Copy)]
struct ReceiveDescriptor {
    address: u64,
    length: u16,
    checksum: u16,
    status: u8,
    errors: u8,
    special: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TransmitDescriptor {
    address: u64,
    length: u16,
    checksum_offset: u8,
    command: u8,
    status: u8,
    checksum_start: u8,
    special: u16,
}

pub struct E1000 {
    device: Device,
    mac: Mac,
    traffic: Traffic,
    receive: *mut ReceiveDescriptor,
    receive_next: usize,
    transmit: *mut TransmitDescriptor,
    transmit_next: usize,
    /// The frames of the rings and of the buffers.
    frames: Vec<u64>,
}

// SAFETY: the rings are only touched through this structure, which has a single owner.
unsafe impl Send for E1000 {}

fn read(register: u64) -> u32 {
    // SAFETY: `find` has mapped the registers before any use.
    unsafe { ptr::read_volatile((NETWORK_BASE + register) as *const u32) }
}

fn write(register: u64, value: u32) {
    // SAFETY: same as `read`.
    unsafe { ptr::write_volatile((NETWORK_BASE + register) as *mut u32, value) };
}

/// Allocates the buffers of a ring, two per frame, and returns their addresses. The frames are added to
/// `all`.
fn buffers(count: usize, all: &mut Vec<u64>) -> Result<Vec<u64>, OutOfMemory> {
    let mut addresses = Vec::with_capacity(count);
    for _ in 0..count / 2 {
        let frame = frames::allocate()?;
        all.push(frame);
        addresses.extend([frame, frame + BUFFER_SIZE as u64]);
    }
    Ok(addresses)
}

fn set_ring(ring: u64, phys: u64, bytes: usize) {
    write(ring + BASE_LOW, phys as u32);
    write(ring + BASE_HIGH, (phys >> 32) as u32);
    write(ring + LENGTH, bytes as u32);
    write(ring + HEAD, 0);
    write(ring + TAIL, 0);
}

impl E1000 {
    /// Finds a card and starts it. There can only be one at a time.
    pub fn find() -> Result<Option<Self>, OutOfMemory> {
        let known = |device: &Device| {
            let (vendor, model) = device.id();
            vendor == INTEL && MODELS.contains(&model) && inventory::is_usable(device)
        };
        let Some(device) = pci::devices().find(known) else {
            return Ok(None);
        };
        let Some(phys) = device.memory(0) else {
            return Ok(None);
        };
        device.enable();
        map_in_place(NETWORK_BASE, phys, REGISTERS_SIZE)?;
        let card = Self::start(device)?;
        inventory::attach(device, "e1000");
        Ok(Some(card))
    }

    fn start(device: Device) -> Result<Self, OutOfMemory> {
        write(INTERRUPT_MASK_CLEAR, u32::MAX);
        write(CONTROL, read(CONTROL) | CONTROL_RESET);
        scheduler::sleep_ms(10);
        write(INTERRUPT_MASK_CLEAR, u32::MAX);
        write(CONTROL, CONTROL_AUTO_SPEED | CONTROL_LINK_UP);
        for index in 0..128 {
            // All the groups: those of no interest are discarded later.
            write(MULTICAST_TABLE + index * 4, u32::MAX);
        }
        // On reset, the card copies the address from its memory here.
        let (low, high) = (read(ADDRESS_LOW).to_le_bytes(), read(ADDRESS_HIGH));
        let high = high.to_le_bytes();
        let mac = [low[0], low[1], low[2], low[3], high[0], high[1]];

        // One frame per ring: 256 descriptors fit.
        let ring = frames::allocate()?;
        let mut all = Vec::from([ring]);
        let receive = phys_to_virt::<ReceiveDescriptor>(ring);
        for (index, address) in buffers(RECEIVE_COUNT, &mut all)?.into_iter().enumerate() {
            let descriptor = ReceiveDescriptor {
                address,
                length: 0,
                checksum: 0,
                status: 0,
                errors: 0,
                special: 0,
            };
            // SAFETY: the frame is ours and `index` does not exceed 256.
            unsafe { receive.add(index).write_volatile(descriptor) };
        }
        set_ring(
            RECEIVE_RING,
            ring,
            RECEIVE_COUNT * size_of::<ReceiveDescriptor>(),
        );

        let ring = frames::allocate()?;
        all.push(ring);
        let transmit = phys_to_virt::<TransmitDescriptor>(ring);
        for (index, address) in buffers(TRANSMIT_COUNT, &mut all)?.into_iter().enumerate() {
            let descriptor = TransmitDescriptor {
                address,
                length: 0,
                checksum_offset: 0,
                command: 0,
                status: DONE,
                checksum_start: 0,
                special: 0,
            };
            // SAFETY: same as above.
            unsafe { transmit.add(index).write_volatile(descriptor) };
        }
        set_ring(
            TRANSMIT_RING,
            ring,
            TRANSMIT_COUNT * size_of::<TransmitDescriptor>(),
        );

        fence(Ordering::SeqCst);
        write(TRANSMIT_GAP, TRANSMIT_GAP_COPPER);
        write(
            TRANSMIT_CONTROL,
            TRANSMIT_ENABLE | TRANSMIT_PAD_SHORT | TRANSMIT_COLLISIONS,
        );
        write(
            RECEIVE_CONTROL,
            RECEIVE_ENABLE | RECEIVE_BROADCAST | RECEIVE_STRIP_CRC,
        );
        // The last descriptor is left free: with the tail equal to the head, the card would think
        // there are none.
        write(RECEIVE_RING + TAIL, RECEIVE_COUNT as u32 - 1);

        Ok(Self {
            device,
            mac,
            traffic: Traffic::default(),
            receive,
            receive_next: 0,
            transmit,
            transmit_next: 0,
            frames: all,
        })
    }
}

impl Drop for E1000 {
    fn drop(&mut self) {
        self.stop();
        for &frame in &self.frames {
            // SAFETY: it was ours, and the card can no longer reach the memory.
            unsafe { frames::free(frame) };
        }
    }
}

impl Nic for E1000 {
    fn mac(&self) -> Mac {
        self.mac
    }

    fn traffic(&self) -> Traffic {
        self.traffic
    }

    fn receive(&mut self, target: &mut Vec<u8>) -> bool {
        loop {
            // SAFETY: `receive_next` is always within the ring.
            let slot = unsafe { self.receive.add(self.receive_next) };
            // SAFETY: the card writes the status last, and it is the first thing looked at.
            let (descriptor, length) = unsafe {
                if (&raw const (*slot).status).read_volatile() & DONE == 0 {
                    return false;
                }
                fence(Ordering::Acquire);
                let descriptor = slot.read_volatile();
                (descriptor, descriptor.length as usize)
            };
            let complete = descriptor.status & END_OF_PACKET != 0 && descriptor.errors == 0;
            let valid = complete && length <= BUFFER_SIZE;
            if valid {
                // SAFETY: the buffer belongs to this descriptor, which is now ours.
                let data = unsafe {
                    core::slice::from_raw_parts(phys_to_virt::<u8>(descriptor.address), length)
                };
                target.clear();
                target.extend_from_slice(data);
            }
            // It is given back to the card. SAFETY: as above.
            unsafe { (&raw mut (*slot).status).write_volatile(0) };
            fence(Ordering::Release);
            write(RECEIVE_RING + TAIL, self.receive_next as u32);
            self.receive_next = (self.receive_next + 1) % RECEIVE_COUNT;
            if valid {
                self.traffic.received += 1;
                self.traffic.received_bytes += length as u64;
                return true;
            }
        }
    }

    /// Sends a frame. If there is no room left it is lost, as on any network: whoever needs it to
    /// arrive will repeat it.
    fn send(&mut self, frame: &[u8]) {
        // SAFETY: `transmit_next` is always within the ring.
        let slot = unsafe { self.transmit.add(self.transmit_next) };
        // SAFETY: it is memory of the ring.
        let mut descriptor = unsafe { slot.read_volatile() };
        if descriptor.status & DONE == 0 || frame.len() > BUFFER_SIZE {
            return;
        }
        // SAFETY: the card has already finished with this buffer, and the frame fits.
        unsafe {
            phys_to_virt::<u8>(descriptor.address)
                .copy_from_nonoverlapping(frame.as_ptr(), frame.len());
        }
        descriptor.length = frame.len() as u16;
        descriptor.command = COMMAND_SEND;
        descriptor.status = 0;
        // SAFETY: same as above.
        unsafe { slot.write_volatile(descriptor) };
        fence(Ordering::Release);
        self.traffic.sent += 1;
        self.traffic.sent_bytes += frame.len() as u64;
        self.transmit_next = (self.transmit_next + 1) % TRANSMIT_COUNT;
        write(TRANSMIT_RING + TAIL, self.transmit_next as u32);
    }

    fn device(&self) -> Option<Device> {
        Some(self.device)
    }

    fn stop(&mut self) {
        // The second time it no longer answers.
        write(INTERRUPT_MASK_CLEAR, u32::MAX);
        write(RECEIVE_CONTROL, 0);
        write(TRANSMIT_CONTROL, 0);
        // What it was doing.
        scheduler::sleep_ms(1);
        self.device.disable();
    }

    fn interrupts(&self) -> Option<(Device, Attend)> {
        let attend = || {
            let cause = read(INTERRUPT_CAUSE);
            write(INTERRUPT_CAUSE, cause);
            let is_own = cause & ARRIVALS != 0;
            if is_own {
                write(INTERRUPT_MASK_CLEAR, u32::MAX);
            }
            is_own
        };
        Some((self.device, Box::new(attend)))
    }

    /// If something has arrived since the last interrupt, it calls right away.
    fn rearm(&mut self) -> bool {
        write(INTERRUPT_MASK_SET, ARRIVALS);
        true
    }
}
