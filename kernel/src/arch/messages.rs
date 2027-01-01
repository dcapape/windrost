//! The interrupts that a PCI device writes to memory (MSI), instead of pulling from a line. Each one
//! reaches the APIC of a processor with its own number, which is the same one in all of them, and
//! nobody shares it.

use super::pci::Device;
use super::{apic, processor};
use crate::device::Registers;
use crate::memory::OutOfMemory;
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

/// Above the rest: what goes between processors does not depend on them.
pub const FIRST: u8 = 0x60;
pub const LAST: u8 = FIRST + (COUNT - 1) as u8;
pub const COUNT: usize = 128;

/// It is called with interrupts disabled.
pub type Attend = Box<dyn Fn() + Send>;

/// Each lock is held while its interrupt is attended: whoever stops listening waits for it.
static ATTENDED: [SpinLock<Option<Attend>>; COUNT] = [const { SpinLock::new(None) }; COUNT];

struct Numbers {
    /// One bit for each one that is taken.
    taken: u128,
    /// Where it is looked from. The ones that have just been left are the last to be given again: one
    /// of their interrupts may still be on its way.
    next: usize,
}

static NUMBERS: SpinLock<Numbers> = SpinLock::new(Numbers { taken: 0, next: 0 });

/// Takes so many numbers, or none. In a block, they are a power of two and the first one is a
/// multiple of it: the device only changes the low bits.
pub fn reserve(count: usize, is_block: bool) -> Option<Vec<u8>> {
    let mut numbers = NUMBERS.lock();
    let step = if is_block { count } else { 1 };
    let whole = match is_block {
        true => u128::MAX >> (COUNT - count),
        false => 1,
    };
    let from = numbers.next.next_multiple_of(step);
    let places = (0..COUNT).step_by(step).map(|at| (from + at) % COUNT);
    let free = places.filter(|&at| numbers.taken & whole << at == 0);
    let found: Vec<usize> = match is_block {
        true => free.take(1).flat_map(|at| at..at + count).collect(),
        false => free.take(count).collect(),
    };
    if found.len() != count {
        return None;
    }
    numbers.taken |= found.iter().fold(0, |all, &at| all | 1 << at);
    numbers.next = found.last().map_or(0, |&last| (last + 1) % COUNT);
    Some(found.iter().map(|&at| FIRST + at as u8).collect())
}

/// Nobody attends them any more.
pub fn free(numbers: &[u8]) {
    let bits = numbers
        .iter()
        .fold(0, |all, &number| all | 1 << (number - FIRST));
    NUMBERS.lock().taken &= !bits;
}

/// From now on, and until `leave`, it is called when that one arrives.
pub fn attend(number: u8, attend: Attend) {
    *ATTENDED[usize::from(number - FIRST)].lock() = Some(attend);
}

/// When it returns, it is not being attended.
pub fn leave(number: u8) {
    let before = ATTENDED[usize::from(number - FIRST)].lock().take();
    // Without the lock.
    drop(before);
}

/// It may be nobody's: it was on its way when they stopped listening.
pub fn serve(number: u8) {
    if let Some(attend) = &*ATTENDED[usize::from(number - FIRST)].lock() {
        attend();
    }
}

/// What a device has to write, and where, so that a processor gets that number.
pub fn message(number: u8, processor: usize) -> (u64, u32) {
    const APICS: u64 = 0xFEE0_0000;
    let target = u64::from(processor::apic_id(processor));
    (APICS | target << 12, number.into())
}

/// The processors that a device can interrupt, one bit for each: it only has eight bits to say which.
pub fn reachable() -> u64 {
    const EVERYONE: u32 = 0xFF;
    let all = 0..processor::count();
    let all = all.filter(|&index| processor::apic_id(index) < EVERYONE);
    all.fold(0, |all, index| all | 1 << index)
}

/// As if a device had written it, for the tests.
pub fn imitate(number: u8) {
    apic::send(apic::id(), number);
}

/// Whether the messages of `listen` have been seen to arrive.
static WORKING: [AtomicBool; COUNT] = [const { AtomicBool::new(false) }; COUNT];

/// That of a device that is attended for good.
#[derive(Clone, Copy)]
pub struct Message(u8);

impl Message {
    /// Nobody has to trust that they arrive: until the first one does, it says no.
    pub fn works(self) -> bool {
        WORKING[usize::from(self.0 - FIRST)].load(Ordering::Relaxed)
    }
}

/// From now on, `attend` is called when the device interrupts, always with its first message. `None` if it
/// cannot send them, or if there are none left: then its line can be used. It is for good.
pub fn listen(device: Device, attend_device: Attend) -> Result<Option<Message>, OutOfMemory> {
    // The first processor is the one that attends the devices.
    if processor::first_apic_id().is_none() {
        return Ok(None);
    }
    let Some(way) = Way::of(device)? else {
        return Ok(None);
    };
    let Some(&[number]) = reserve(1, true).as_deref() else {
        return Ok(None);
    };
    attend(
        number,
        Box::new(move || {
            attend_device();
            WORKING[usize::from(number - FIRST)].store(true, Ordering::Relaxed);
        }),
    );
    let (address, data) = message(number, 0);
    device.silence();
    match way {
        Way::Table(at, table) => {
            const MASKED: u32 = 1;
            table.write(0, address as u32);
            table.write(4, (address >> 32) as u32);
            table.write(8, data);
            table.write(12, table.read::<u32>(12) & !MASKED);
            device.allow_table(at);
        }
        Way::Single(at) => device.allow_message(at, address as u32, data as u16),
    }
    Ok(Some(Message(number)))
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
