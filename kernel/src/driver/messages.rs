//! The interrupts by message of the devices (MSI and MSI-X), for the drivers that ask for them in the
//! registry. Each device has as many messages as it can write, or as many as it is let: with MSI they
//! are a block that goes to a single processor, and with MSI-X each one is written in a table of the
//! device, which its driver can change.

use super::{hardware, registry};
use crate::arch::messages;
use crate::arch::pci::Device as Pci;
use crate::sync::SpinLock;
use alloc::format;
use alloc::vec::Vec;
use comun::nt::Status;

/// The capabilities.
const MSI: u32 = 0x05;
const MSIX: u32 = 0x11;
/// In both, the control is the upper half of the first register.
const CONTROL: u8 = 2;
/// What each entry of the table of MSI-X takes up: where, what, and its mask.
const ENTRY: usize = 16;

pub struct Message {
    pub vector: u8,
    pub processor: usize,
}

impl Message {
    /// Where it has to be written, and what.
    pub fn written(&self) -> (u64, u32) {
        messages::message(self.vector, self.processor)
    }

    pub fn level(&self) -> u8 {
        self.vector >> 4
    }

    /// The processor, as a mask.
    pub fn affinity(&self) -> u64 {
        1 << self.processor
    }
}

enum Way {
    /// MSI, and where its capability is.
    Block { at: u8 },
    /// MSI-X, and where its table has been mapped.
    Table { at: u8, entries: u64 },
}

/// What an entry of the table has.
struct Entry {
    message: usize,
    /// By the driver.
    is_masked: bool,
}

struct State {
    /// Between `start` and `stop`. Outside, the device may already be another driver's.
    is_on: bool,
    /// Of each message, whether someone attends it.
    connected: Vec<bool>,
    entries: Vec<Entry>,
}

/// Those of a device.
pub struct Messages {
    pci: Pci,
    way: Way,
    pub all: Vec<Message>,
    state: SpinLock<State>,
}

impl Messages {
    /// What is in the key of the device says whether its driver wants them, how many, and in which
    /// processors. `None`: it has to do with its line.
    pub fn choose(pci: Pci, key: &str) -> Option<Self> {
        /// So that there are some left for the others.
        const MOST: usize = 64;
        let key = format!(r"{key}\Device Parameters\Interrupt Management");
        let properties = format!(r"{key}\MessageSignaledInterruptProperties");
        let number = |name: &str| registry::number(&properties, name).ok().flatten();
        if number("MSISupported") != Some(1) {
            return None;
        }
        let limit = number("MessageNumberLimit").map_or(MOST, |limit| (limit as usize).max(1));
        let limit = limit.min(MOST);
        let capability = |kind: u32| {
            let mut all = pci.capabilities();
            all.find(|&at| pci.read(at) & 0xFF == kind)
        };
        let (way, size) = capability(MSIX)
            .and_then(|at| find_table(pci, at))
            .or_else(|| capability(MSI).map(|at| (Way::Block { at }, 0)))?;
        let (wanted, is_block) = match way {
            Way::Table { .. } => (size.min(limit), false),
            Way::Block { at } => {
                let control = (pci.read(at) >> 16) as u16;
                let able = 1 << ((control & block::ABLE) >> 1).min(5);
                let most: usize = limit.min(able);
                (1 << most.ilog2(), true)
            }
        };
        // All those that it wants, or a single one.
        let vectors = messages::reserve(wanted, is_block).or_else(|| messages::reserve(1, true));
        let Some(vectors) = vectors else {
            if let Way::Table { entries, .. } = way {
                hardware::unmap_io(entries, 0);
            }
            return None;
        };
        let (processors, is_spread) = policy(&key);
        let processors: Vec<usize> = (0..64).filter(|&at| processors >> at & 1 != 0).collect();
        let turn = |at: usize| match is_spread && !is_block {
            true => processors[at % processors.len()],
            false => processors[0],
        };
        let all: Vec<_> = (0..)
            .zip(vectors)
            .map(|(at, vector)| Message {
                vector,
                processor: turn(at),
            })
            .collect();
        // Those that are left over write the first message.
        let entry = |at: usize| Entry {
            message: if at < all.len() { at } else { 0 },
            is_masked: false,
        };
        let state = State {
            is_on: false,
            connected: alloc::vec![false; all.len()],
            entries: (0..size).map(entry).collect(),
        };
        Some(Self {
            pci,
            way,
            all,
            state: SpinLock::new(state),
        })
    }

    /// They come together, one after another.
    pub fn is_block(&self) -> bool {
        matches!(self.way, Way::Block { .. })
    }

    /// Tells the device where to write them, now that it answers in memory. It writes none until
    /// somebody attends them.
    pub fn start(&self) {
        let mut state = self.state.lock();
        state.is_on = true;
        // Nobody listens to its line.
        self.pci.silence();
        match self.way {
            Way::Block { at } => {
                let (place, data) = self.all[0].written();
                let control = self.control(at) & !(block::ENABLED | block::COUNT);
                let count = (self.all.len().ilog2() as u16) << block::COUNT.trailing_zeros();
                self.set_control(at, control | count);
                self.write(at + 4, place as u32);
                let mut next = at + 8;
                if control & block::IS_LONG != 0 {
                    self.write(next, (place >> 32) as u32);
                    next += 4;
                }
                let data = (data as u16).to_le_bytes();
                self.pci.write_bytes(next.into(), &data);
                self.refresh_block(&state, at);
            }
            Way::Table { at, .. } => {
                let control = self.control(at) | table::ENABLED | table::ALL_MASKED;
                self.set_control(at, control);
                for index in 0..state.entries.len() {
                    self.write_entry(&state, index);
                }
                self.set_control(at, control & !table::ALL_MASKED);
            }
        }
    }

    /// The device no longer writes any.
    pub fn stop(&self) {
        let mut state = self.state.lock();
        if !core::mem::take(&mut state.is_on) {
            return;
        }
        match self.way {
            Way::Block { at } => self.set_control(at, self.control(at) & !block::ENABLED),
            Way::Table { at, .. } => self.set_control(at, self.control(at) & !table::ENABLED),
        }
    }

    /// `attend` is called when that one arrives, until `leave`.
    pub fn attend(&self, message: usize, attend: messages::Attend) {
        messages::attend(self.all[message].vector, attend);
        self.connect(message, true);
    }

    pub fn leave(&self, message: usize) {
        self.connect(message, false);
        messages::leave(self.all[message].vector);
    }

    fn connect(&self, message: usize, is_connected: bool) {
        let mut state = self.state.lock();
        state.connected[message] = is_connected;
        if !state.is_on {
            return;
        }
        match self.way {
            Way::Block { at } => self.refresh_block(&state, at),
            Way::Table { .. } => {
                for index in 0..state.entries.len() {
                    if state.entries[index].message == message {
                        self.write_mask(&state, index);
                    }
                }
            }
        }
    }

    // What the driver changes in the table, from any priority.

    /// From now on, that entry writes that message.
    pub fn set_entry(&self, entry: u32, message: u32) -> Status {
        let (index, message) = (entry as usize, message as usize);
        let mut state = self.state.lock();
        if !state.is_on || index >= state.entries.len() || message >= self.all.len() {
            return Status::INVALID_PARAMETER;
        }
        state.entries[index].message = message;
        self.write_entry(&state, index);
        Status::SUCCESS
    }

    pub fn mask_entry(&self, entry: u32, is_masked: bool) -> Status {
        let index = entry as usize;
        let mut state = self.state.lock();
        if !state.is_on || index >= state.entries.len() {
            return Status::INVALID_PARAMETER;
        }
        state.entries[index].is_masked = is_masked;
        self.write_mask(&state, index);
        Status::SUCCESS
    }

    // The registers, always with the lock of the state.

    fn control(&self, at: u8) -> u16 {
        (self.pci.read(at) >> 16) as u16
    }

    fn set_control(&self, at: u8, value: u16) {
        let place = usize::from(at + CONTROL);
        self.pci.write_bytes(place, &value.to_le_bytes());
    }

    fn write(&self, register: u8, value: u32) {
        self.pci.write_bytes(register.into(), &value.to_le_bytes());
    }

    /// With some attended, they are on, and the rest are masked if the device knows how to.
    fn refresh_block(&self, state: &State, at: u8) {
        let control = self.control(at);
        if control & block::HAS_MASKS != 0 {
            let masks = at
                + if control & block::IS_LONG != 0 {
                    16
                } else {
                    12
                };
            let pairs = state.connected.iter().zip(0..);
            let connected = pairs.fold(0, |all, (&is, bit)| all | u32::from(is) << bit);
            self.write(masks, !connected);
        }
        let enabled = match state.connected.contains(&true) {
            true => block::ENABLED,
            false => 0,
        };
        self.set_control(at, control & !block::ENABLED | enabled);
    }

    fn register(&self, index: usize, which: usize) -> *mut u32 {
        let Way::Table { entries, .. } = self.way else {
            unreachable!("solo MSI-X tiene tabla");
        };
        (entries as usize + index * ENTRY + which * 4) as *mut u32
    }

    /// It cannot be changed while the device may be reading it.
    fn write_entry(&self, state: &State, index: usize) {
        let (place, data) = self.all[state.entries[index].message].written();
        // SAFETY: the table is mapped as long as `self` lasts, and the index is one of its own.
        unsafe {
            self.register(index, 3).write_volatile(table::MASKED);
            self.register(index, 0).write_volatile(place as u32);
            self.register(index, 1).write_volatile((place >> 32) as u32);
            self.register(index, 2).write_volatile(data);
        }
        self.write_mask(state, index);
    }

    fn write_mask(&self, state: &State, index: usize) {
        let entry = &state.entries[index];
        let is_masked = entry.is_masked || !state.connected[entry.message];
        let value = if is_masked { table::MASKED } else { 0 };
        // SAFETY: as above.
        unsafe {
            self.register(index, 3).write_volatile(value);
            // So that it has arrived when this returns.
            self.register(index, 3).read_volatile();
        }
    }
}

impl Drop for Messages {
    fn drop(&mut self) {
        self.stop();
        let vectors: Vec<u8> = self.all.iter().map(|one| one.vector).collect();
        messages::free(&vectors);
        if let Way::Table { entries, .. } = self.way {
            hardware::unmap_io(entries, 0);
        }
    }
}

/// Finds the table of MSI-X. With how many entries it has.
fn find_table(pci: Pci, at: u8) -> Option<(Way, usize)> {
    const SIZE: u32 = 0x7FF;
    const REGION: u32 = 0b111;
    const REGIONS: u32 = 6;
    const NO_CACHE: u32 = 0;
    let size = (pci.read(at) >> 16 & SIZE) as usize + 1;
    let place = pci.read(at + 4);
    let region = place & REGION;
    if region >= REGIONS {
        return None;
    }
    let start = pci.memory(region as u8)? + u64::from(place & !REGION);
    let entries = hardware::map_io(start, size * ENTRY, NO_CACHE);
    (entries != 0).then_some((Way::Table { at, entries }, size))
}

/// The processors that can be interrupted, as a mask with at least one, and whether the messages are
/// shared out among them.
fn policy(key: &str) -> (u64, bool) {
    /// `IRQ_DEVICE_POLICY`.
    const SPECIFIED: u32 = 4;
    const SPREAD: u32 = 5;
    let key = format!(r"{key}\Affinity Policy");
    let all = messages::reachable();
    let only = |mask: u64| if all & mask != 0 { all & mask } else { all };
    match registry::number(&key, "DevicePolicy").ok().flatten() {
        Some(SPECIFIED) => {
            let mask = registry::raw(&key, "AssignmentSetOverride").ok().flatten();
            let mut bytes = [0; 8];
            for (to, from) in bytes.iter_mut().zip(mask.iter().flat_map(|one| &one.1)) {
                *to = *from;
            }
            (only(u64::from_le_bytes(bytes)), true)
        }
        Some(SPREAD) => (all, true),
        _ => (only(1), false),
    }
}

/// The bits of the control of MSI.
mod block {
    pub const ENABLED: u16 = 1;
    /// How many it can write, as a power of two.
    pub const ABLE: u16 = 0b111 << 1;
    /// How many it has been let.
    pub const COUNT: u16 = 0b111 << 4;
    pub const IS_LONG: u16 = 1 << 7;
    pub const HAS_MASKS: u16 = 1 << 8;
}

/// Those of MSI-X, and that of each entry.
mod table {
    pub const ENABLED: u16 = 1 << 15;
    pub const ALL_MASKED: u16 = 1 << 14;
    pub const MASKED: u32 = 1;
}
