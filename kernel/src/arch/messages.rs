//! Interrupts that arrive as messages (MSI and MSI-X): the device writes in the memory of the local APIC
//! which vector it wants. They are not shared and do not go through the 8259s, so nobody has to be asked
//! whether it was its own.
//!
//! As with the lines, nobody has to trust that they arrive: until the first one does, `works` says no.

use super::pci::Device;
use super::processor;
use crate::device::Registers;
use crate::memory::OutOfMemory;
use crate::sync::SpinLock;
use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, Ordering};

/// Vector of the first message.
pub const FIRST: u8 = 0x40;
pub const LAST: u8 = FIRST + COUNT as u8 - 1;
const COUNT: usize = 16;

/// Attends the device. It is called with interrupts disabled.
pub type Attend = Box<dyn Fn() + Send>;

static LISTENERS: SpinLock<[Option<Attend>; COUNT]> = SpinLock::new([const { None }; COUNT]);
static WORKING: [AtomicBool; COUNT] = [const { AtomicBool::new(false) }; COUNT];

/// Which of the messages is that of a device.
#[derive(Clone, Copy)]
pub struct Message(u8);

impl Message {
    /// Whether it is known that it arrives.
    pub fn works(self) -> bool {
        WORKING[self.0 as usize].load(Ordering::Relaxed)
    }
}

/// From now on, `attend` is called when the device interrupts, always with its first message. `None` if it
/// cannot send them, or if there are none left: then its line can be used. It is for good.
pub fn listen(device: Device, attend: Attend) -> Result<Option<Message>, OutOfMemory> {
    let Some(target) = processor::first_apic_id() else {
        return Ok(None);
    };
    let Some(way) = Way::of(device)? else {
        return Ok(None);
    };
    let index = {
        let mut listeners = LISTENERS.lock();
        let Some(index) = listeners.iter().position(Option::is_none) else {
            return Ok(None);
        };
        listeners[index] = Some(attend);
        index as u8
    };
    // Fixed, by edge and to the first processor, which is the one that attends the devices.
    let address = 0xFEE0_0000 | (target as u32) << 12;
    let data = (FIRST + index) as u32;
    device.silence();
    match way {
        Way::Table(at, table) => {
            const MASKED: u32 = 1;
            table.write(0, address);
            table.write(4, 0_u32);
            table.write(8, data);
            table.write(12, table.read::<u32>(12) & !MASKED);
            device.allow_table(at);
        }
        Way::Single(at) => device.allow_message(at, address, data as u16),
    }
    Ok(Some(Message(index)))
}

/// How the device is told what to write, and where that capability is.
enum Way {
    /// MSI-X, with a table in one of its regions. It has at least one entry.
    Table(u8, Registers),
    /// MSI, in its configuration.
    Single(u8),
}

impl Way {
    fn of(device: Device) -> Result<Option<Self>, OutOfMemory> {
        const SINGLE: u8 = 0x05;
        const TABLE: u8 = 0x11;
        const ENTRY: u64 = 16;
        let find = |wanted: u8| {
            device
                .capabilities()
                .find(|&at| device.read(at) as u8 == wanted)
        };
        if let Some(at) = find(TABLE) {
            let place = device.read(at + 4);
            let (bar, offset) = ((place & 7) as u8, (place & !7) as u64);
            if let Some(table) = Registers::map(device, bar, offset, ENTRY)? {
                return Ok(Some(Self::Table(at, table)));
            }
        }
        Ok(find(SINGLE).map(Self::Single))
    }
}

/// Called by the interrupt.
pub fn serve(vector: u8) {
    let index = (vector - FIRST) as usize;
    if let Some(attend) = &LISTENERS.lock()[index] {
        attend();
        WORKING[index].store(true, Ordering::Relaxed);
    }
}
