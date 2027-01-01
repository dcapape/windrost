//! Those of Realtek: the RTL8169 and the RTL8168/8111 of a gigabit, the RTL8101 to RTL8106 of 100
//! megabits, and the RTL8125 and RTL8126, of 2.5 and 5 gigabits.
//!
//! Their rings are those of the RTL8139C+, whose data sheet is public. What changes in each one is how
//! it is started. For those of a gigabit, what each register does comes from the data sheets and from
//! what OpenBSD notes down about them in `re`. Those of 2.5 gigabits are started as in its `rge`, under
//! the license in `LICENSE-rge`.
//!
//! What is left out: saving power, letting the card do checksums, and the files with which Realtek
//! corrects its chips. The firmware of the computer usually loads some of them.

use super::*;

const VENDOR: u16 = 0x10EC;

/// How much there is of its registers, which are in its first region of memory.
pub const REGISTERS: u64 = 4096;
const FAST_REGISTERS: u64 = 64 * 1024;

pub fn registers(product: u16) -> u64 {
    match product {
        FIVE_GIGABITS | TWO_GIGABITS | 0x3000 => FAST_REGISTERS,
        // Those of the oldest one only take up 256 bytes, but nobody else has the rest of the page.
        _ => REGISTERS,
    }
}

const TWO_GIGABITS: u16 = 0x8125;
const FIVE_GIGABITS: u16 = 0x8126;
/// The oldest one with these rings, which QEMU has.
pub const OLDEST: (u16, u16) = (VENDOR, 0x8139);

/// Whether it is one of those that are known, without the oldest one.
pub fn is_one(vendor: u16, product: u16) -> bool {
    const ALL: [u16; 10] = [
        0x2502,
        0x2600,
        0x3000,
        TWO_GIGABITS,
        FIVE_GIGABITS,
        0x8136,
        0x8161,
        0x8167,
        0x8168,
        0x8169,
    ];
    vendor == VENDOR && ALL.contains(&product)
}

mod register {
    pub const ADDRESS: u32 = 0x00;
    pub const GROUPS: u32 = 0x08;
    pub const TRANSMIT_RING: u32 = 0x20;
    pub const COMMAND: u32 = 0x37;
    pub const TRANSMIT_CONTROL: u32 = 0x40;
    pub const RECEIVE_CONTROL: u32 = 0x44;
    pub const LOST: u32 = 0x4C;
    /// Lets the configuration be changed.
    pub const LOCK: u32 = 0x50;
    pub const CONFIGURATION: u32 = 0x51;
    /// The registers of the part that deals with the cable, in the older ones and in the newer ones.
    pub const CABLE: u32 = 0x60;
    pub const NEW_CABLE: u32 = 0xB8;
    pub const LINK: u32 = 0x6C;
    pub const POWER: u32 = 0x6F;
    /// Other registers inside the card.
    pub const INSIDE: u32 = 0xB0;
    pub const PROGRAM: u32 = 0xD3;
    pub const LONGEST: u32 = 0xDA;
    pub const MODE: u32 = 0xE0;
    pub const RECEIVE_RING: u32 = 0xE4;
    pub const EARLY: u32 = 0xEC;
    /// Among other things, bit 19 stops what arrives before it comes in.
    pub const GATE: u32 = 0xF0;
}
use register::*;

const RECEIVE_ENABLE: u8 = 1 << 3;
const TRANSMIT_ENABLE: u8 = 1 << 2;
const RESET: u8 = 1 << 4;
const STOP_ASKED: u8 = 1 << 7;

const UNLOCKED: u8 = 0b11 << 6;
const LINK_UP: u8 = 1 << 1;

const ACCEPTED: u32 = 0b1110;
const ALL_ACCEPTED: u32 = 0x3F;
/// As much as fits each time that it asks the memory for something.
const BURST: u32 = 0b111 << 8;
const NO_THRESHOLD: u32 = 0b111 << 13;
const LARGE_QUEUE: u32 = 0b11 << 11;
const GAP: u32 = 0b11 << 24;

/// Something has arrived, it was wrong, or there was no room for it.
const ARRIVALS: u32 = 1 << 0 | 1 << 1 | 1 << 4 | 1 << 6;
const CABLE_CHANGED: u32 = 1 << 5;
const REASONS: u32 = ARRIVALS | CABLE_CHANGED;

const OWNED: u32 = 1 << 31;
const LAST_OF_RING: u32 = 1 << 30;
const WHOLE: u32 = 0b11 << 28;

/// The longest frame that is let in, with its checksum and room for a label of a virtual network.
const LONGEST_FRAME: u16 = 1536;

/// Of 2.5 gigabits or more.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fast {
    Rtl8125,
    Rtl8125B,
    Rtl8125Bp,
    Rtl8125D,
    Rtl8126,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Oldest,
    Gigabit(Gigabit),
    Fast(Fast),
}

/// What has to be known about those of a gigabit, and of those of 100 megabits that are like them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Gigabit {
    /// Those of PCI.
    is_old: bool,
    is_slow: bool,
    /// It needs to be asked to stop, and the newest of them, to be waited for.
    asks_to_stop: bool,
    waits_for_queue: bool,
    /// The bits with which it tells the processor about a frame before it is whole.
    early: u32,
    /// From the RTL8168G on, what arrives is stopped until it is let in.
    has_gate: bool,
    wakes_power: bool,
}

/// Which one it is, as it says itself.
fn kind(version: u32, is_slow_product: bool) -> Option<Kind> {
    let fast = match version & 0x7CF0_0000 {
        0x6090_0000 => Some(Fast::Rtl8125),
        0x6410_0000 => Some(Fast::Rtl8125B),
        0x6810_0000 => Some(Fast::Rtl8125Bp),
        0x6880_0000 | 0x6890_0000 => Some(Fast::Rtl8125D),
        0x6490_0000 | 0x64A0_0000 => Some(Fast::Rtl8126),
        _ => None,
    };
    if let Some(fast) = fast {
        return Some(Kind::Fast(fast));
    }
    let base = Gigabit {
        is_old: false,
        is_slow: is_slow_product,
        asks_to_stop: true,
        waits_for_queue: false,
        early: 0,
        has_gate: false,
        wakes_power: false,
    };
    let gigabit = match version & 0x7C80_0000 {
        0x7480_0000 => return Some(Kind::Oldest),
        // 8169, 8169S, 8110S, 8169SB and 8169SC.
        0x0000_0000 | 0x0080_0000 | 0x0400_0000 | 0x1000_0000 | 0x1800_0000 | 0x7C80_0000 => {
            Gigabit {
                is_old: true,
                asks_to_stop: false,
                ..base
            }
        }
        // 8168B, 8100E and 8101E.
        0x3000_0000 | 0x3800_0000 | 0x3080_0000 | 0x3400_0000 | 0x3880_0000 => Gigabit {
            asks_to_stop: false,
            ..base
        },
        // 8102E, 8103E, 8168C and 8168CP.
        0x2480_0000 | 0x3480_0000 | 0x3C00_0000 | 0x3C80_0000 => base,
        // 8168DP.
        0x2880_0000 => Gigabit {
            asks_to_stop: false,
            ..base
        },
        // 8401E, 8105E, 8106E, 8168D and 8168E.
        0x2400_0000 | 0x4080_0000 | 0x4480_0000 | 0x2800_0000 | 0x2C00_0000 => Gigabit {
            wakes_power: true,
            ..base
        },
        // 8402.
        0x4400_0000 => Gigabit {
            wakes_power: true,
            waits_for_queue: true,
            ..base
        },
        // 8168E-VL and 8168F.
        0x2C80_0000 | 0x4800_0000 => Gigabit {
            waits_for_queue: true,
            early: 0b111 << 11,
            ..base
        },
        // 8411.
        0x4880_0000 => Gigabit {
            waits_for_queue: true,
            ..base
        },
        // 8168G, EP, GU, H and FP, 8411B, and the 8106E and 8107E that are like them.
        0x4C00_0000 | 0x5000_0000 | 0x5080_0000 | 0x5400_0000 | 0x5480_0000 | 0x5C80_0000 => {
            Gigabit {
                waits_for_queue: true,
                early: 1 << 11,
                has_gate: true,
                wakes_power: true,
                ..base
            }
        }
        _ => return None,
    };
    Some(Kind::Gigabit(gigabit))
}

/// How the interrupts are attended to: in those of 2.5 gigabits, the registers are others.
#[derive(Clone, Copy)]
pub struct How {
    is_fast: bool,
}

impl How {
    fn allow(self, slot: &impl Slot, reasons: u32) {
        if self.is_fast {
            slot.write(0x38, reasons);
        } else {
            slot.write_half(0x3C, reasons as u16);
        }
    }

    /// Why it has interrupted. It is forgotten.
    fn take(self, slot: &impl Slot) -> u32 {
        if self.is_fast {
            let cause = slot.read(0x3C);
            slot.write(0x3C, cause);
            cause
        } else {
            let cause = slot.read_half(0x3E);
            slot.write_half(0x3E, cause);
            cause.into()
        }
    }
}

/// Whether it has interrupted. If so, it keeps quiet.
pub fn attend(slot: &impl Slot, how: How) -> bool {
    let is_own = how.take(slot) & REASONS != 0;
    if is_own {
        how.allow(slot, 0);
    }
    is_own
}

pub struct Realtek<S: Slot> {
    slot: S,
    kind: Kind,
    mac: Mac,
    receive_next: usize,
    transmit_next: usize,
}

impl<S: Slot> Realtek<S> {
    /// Starts it. Nothing if it is not known which one it is or if it does not answer.
    pub fn start(slot: S, product: u16) -> Option<Self> {
        let is_slow = product == 0x8136;
        let kind = kind(slot.read(TRANSMIT_CONTROL), is_slow)?;
        let mut card = Self {
            slot,
            kind,
            mac: [0; 6],
            receive_next: 0,
            transmit_next: 0,
        };
        let works = match kind {
            Kind::Oldest => card.start_oldest(),
            Kind::Gigabit(which) => card.start_gigabit(which),
            Kind::Fast(which) => card.start_fast(which),
        };
        works.then_some(card)
    }

    pub fn how(&self) -> How {
        How {
            is_fast: matches!(self.kind, Kind::Fast(_)),
        }
    }

    fn change(&self, register: u32, clear: u32, set: u32) {
        let value = self.slot.read(register);
        self.slot.write(register, value & !clear | set);
    }

    fn change_half(&self, register: u32, clear: u16, set: u16) {
        let value = self.slot.read_half(register);
        self.slot.write_half(register, value & !clear | set);
    }

    fn change_byte(&self, register: u32, clear: u8, set: u8) {
        let value = self.slot.read_byte(register);
        self.slot.write_byte(register, value & !clear | set);
    }

    /// Lets the configuration be changed while it does something.
    fn unlocked(&self, action: impl FnOnce()) {
        self.change_byte(LOCK, 0, UNLOCKED);
        action();
        self.change_byte(LOCK, UNLOCKED, 0);
    }

    fn reset(&self) -> bool {
        self.slot.write_byte(COMMAND, RESET);
        let is_done = || self.slot.read_byte(COMMAND) & RESET == 0;
        wait(&self.slot, 1000, 100, is_done)
    }

    /// It is read from where it has been left when the card was turned on.
    fn find_address(&mut self, from: u32) -> bool {
        let low = self.slot.read(from).to_le_bytes();
        let high = self.slot.read(from + 4).to_le_bytes();
        self.mac = [low[0], low[1], low[2], low[3], high[0], high[1]];
        // One of a group is not that of a card.
        self.mac != [0; 6] && self.mac[0] & 1 == 0
    }

    fn set_address(&self) {
        let [a, b, c, d, e, f] = self.mac;
        self.unlocked(|| {
            self.slot
                .write(ADDRESS + 4, u32::from_le_bytes([e, f, 0, 0]));
            self.slot.write(ADDRESS, u32::from_le_bytes([a, b, c, d]));
        });
    }

    /// Gives the card a place for something to arrive.
    fn offer(&self, index: usize) {
        let at = RECEIVE_ENTRIES + index * ENTRY;
        let end = (index == RECEIVE_COUNT - 1) as u32 * LAST_OF_RING;
        self.slot.set_word(at, OWNED | end | BUFFER as u32);
    }

    fn set_rings(&self) {
        let place = |at: usize, to: usize| {
            let address = self.slot.address() + to as u64;
            self.slot.set_word(at + 4, 0);
            self.slot.set_word(at + 8, address as u32);
            self.slot.set_word(at + 12, (address >> 32) as u32);
        };
        for index in 0..RECEIVE_COUNT {
            place(RECEIVE_ENTRIES + index * ENTRY, RECEIVED + index * BUFFER);
            self.offer(index);
        }
        for index in 0..TRANSMIT_COUNT {
            let at = TRANSMIT_ENTRIES + index * ENTRY;
            place(at, SENT + index * BUFFER);
            self.slot.set_word(at, 0);
        }
        let rings = [
            (RECEIVE_RING, RECEIVE_ENTRIES),
            (TRANSMIT_RING, TRANSMIT_ENTRIES),
        ];
        for (register, at) in rings {
            let address = self.slot.address() + at as u64;
            // The older ones want the upper half first.
            self.slot.write(register + 4, (address >> 32) as u32);
            self.slot.write(register, address as u32);
        }
    }

    /// All the groups: those of no interest are discarded later.
    fn accept(&self) {
        self.slot.write(GROUPS, u32::MAX);
        self.slot.write(GROUPS + 4, u32::MAX);
        self.change(RECEIVE_CONTROL, ALL_ACCEPTED, ACCEPTED);
    }

    fn start_oldest(&mut self) -> bool {
        const BOTH_RINGS: u16 = 0b11;
        if !self.reset() || !self.find_address(ADDRESS) {
            return false;
        }
        self.slot.write_half(MODE, BOTH_RINGS | 1 << 3);
        self.set_rings();
        self.slot
            .write_byte(COMMAND, TRANSMIT_ENABLE | RECEIVE_ENABLE);
        self.slot.write(TRANSMIT_CONTROL, GAP | BURST);
        self.slot
            .write(RECEIVE_CONTROL, NO_THRESHOLD | BURST | LARGE_QUEUE);
        self.accept();
        true
    }

    fn start_gigabit(&mut self, which: Gigabit) -> bool {
        const TRANSMIT: u16 = 1 << 0;
        const RECEIVE: u16 = 1 << 1;
        const SEVERAL_TIMES: u16 = 1 << 3;
        const NO_COUNTERS: u16 = 1 << 7;
        const CLOSED: u32 = 1 << 19;
        const LOADED: u8 = 1 << 5;
        self.stop();
        if !self.reset() || !self.find_address(ADDRESS) {
            return false;
        }
        if which.is_old {
            /// It does not save power without a cable.
            const REST: u32 = 0x82;
            self.slot.write_byte(REST, 1);
        }
        let mode = if which.is_old { RECEIVE } else { NO_COUNTERS };
        self.slot.write_half(MODE, TRANSMIT | SEVERAL_TIMES | mode);
        self.set_address();
        if which.has_gate {
            // It is no longer its program that attends to what arrives.
            const PROGRAM_ATTENDS: u8 = 1 << 7;
            self.change_byte(PROGRAM, PROGRAM_ATTENDS, 0);
        }
        self.set_rings();
        if which.has_gate {
            self.change(GATE, CLOSED, 0);
        }
        self.slot.write(TRANSMIT_CONTROL, GAP | BURST);
        self.slot.write_byte(EARLY, 16);
        self.slot.write_half(LONGEST, LONGEST_FRAME);
        let queue = NO_THRESHOLD | BURST | LARGE_QUEUE;
        self.slot.write(RECEIVE_CONTROL, queue | which.early);
        self.slot
            .write_byte(COMMAND, TRANSMIT_ENABLE | RECEIVE_ENABLE);
        self.accept();
        self.slot.write(LOST, 0);
        self.unlocked(|| self.change_byte(CONFIGURATION + 1, 0, LOADED));
        if which.wakes_power {
            self.change_byte(POWER, 0, if which.has_gate { 0xC0 } else { 0x80 });
        }
        self.agree(which.is_slow);
        true
    }

    /// Agrees on a speed with whoever is on the other end of the cable.
    fn agree(&self, is_slow: bool) {
        // Of the standard: what it offers, what it offers of a gigabit, and to start.
        const OFFER: u32 = 4;
        const GIGABIT_OFFER: u32 = 9;
        const CONTROL: u32 = 0;
        /// 10 and 100 megabits in both ways, and that it knows how to be told to wait.
        const ALL: u16 = 0xC00 | 0x1E0 | 1;
        // The first page, and awake.
        self.set_cable(0x1F, 0);
        self.set_cable(0x0E, 0);
        self.set_cable(OFFER, ALL);
        if !is_slow {
            self.set_cable(GIGABIT_OFFER, 0b10 << 8);
        }
        self.set_cable(CONTROL, 1 << 12 | 1 << 9);
    }

    /// A register of the part of the cable.
    fn set_cable(&self, number: u32, value: u16) {
        const IS_BUSY: u32 = 1 << 31;
        self.slot
            .write(CABLE, IS_BUSY | number << 16 | u32::from(value));
        let is_done = || self.slot.read(CABLE) & IS_BUSY == 0;
        wait(&self.slot, 100, 25, is_done);
        self.slot.pause(20);
    }

    /// One of those inside the card.
    fn inside(&self, register: u16) -> u16 {
        self.slot.write(INSIDE, u32::from(register) << 15);
        self.slot.read(INSIDE) as u16
    }

    fn set_inside(&self, register: u16, value: u16) {
        let order = 1 << 31 | u32::from(register) << 15 | u32::from(value);
        self.slot.write(INSIDE, order);
    }

    fn change_inside(&self, register: u16, clear: u16, set: u16) {
        let value = self.inside(register);
        self.set_inside(register, value & !clear | set);
    }

    /// One of the part of the cable, in those of 2.5 gigabits.
    fn new_cable(&self, register: u16) -> u16 {
        self.slot.write(NEW_CABLE, u32::from(register) << 15);
        let is_ready = || self.slot.read(NEW_CABLE) >> 31 != 0;
        wait(&self.slot, 2000, 10, is_ready);
        self.slot.read(NEW_CABLE) as u16
    }

    fn set_new_cable(&self, register: u16, value: u16) {
        let order = 1 << 31 | u32::from(register) << 15 | u32::from(value);
        self.slot.write(NEW_CABLE, order);
        let is_done = || self.slot.read(NEW_CABLE) >> 31 == 0;
        wait(&self.slot, 2000, 10, is_done);
    }

    fn change_new_cable(&self, register: u16, clear: u16, set: u16) {
        let value = self.new_cable(register);
        self.set_new_cable(register, value & !clear | set);
    }

    /// Stops it with nothing halfway.
    fn reset_fast(&self, which: Fast) -> bool {
        const EMPTY: u8 = 0b11 << 4;
        const AT_REST: u16 = 0x0103;
        self.change(RECEIVE_CONTROL, ALL_ACCEPTED, 0);
        self.change_byte(GATE + 2, 0, 1 << 3);
        self.change_byte(COMMAND, 0, STOP_ASKED);
        self.slot.pause(200);
        let is_empty = || self.slot.read_byte(PROGRAM) & EMPTY == EMPTY;
        wait(&self.slot, 3000, 50, is_empty);
        if which != Fast::Rtl8125 {
            let is_resting = || self.slot.read_half(MODE + 2) & AT_REST == AT_REST;
            wait(&self.slot, 3000, 50, is_resting);
        }
        self.change_byte(COMMAND, !(TRANSMIT_ENABLE | RECEIVE_ENABLE), 0);
        self.reset()
    }

    /// It no longer saves power in the bus: it takes too long to come back.
    fn stay_awake(&self, which: Fast) {
        self.unlocked(|| {
            if which == Fast::Rtl8126 {
                self.change_byte(0x34, 1 << 3, 0);
            } else {
                self.change_byte(CONFIGURATION + 2, 1 << 7, 0);
            }
            self.change_byte(CONFIGURATION + 5, 1, 0);
        });
    }

    /// What has to be done to take it from whoever had it while the computer was off.
    fn take_over(&self, which: Fast) -> bool {
        const PROGRAM_ATTENDS: u8 = 1 << 7;
        const SAVED: u16 = 1 << 8;
        const STATE: u16 = 0xA420;
        self.set_inside(0xC0BC, 0x00FF);
        if !self.reset_fast(which) {
            return false;
        }
        self.change_byte(PROGRAM, PROGRAM_ATTENDS, 0);
        self.change_inside(0xE8DE, 1 << 14, 0);
        let is_listed = || self.slot.read_half(PROGRAM - 1) & 1 << 9 != 0;
        wait(&self.slot, 10, 100, is_listed);
        // How full its queue has to be to ask the other end to wait.
        let (empty, full) = match which {
            Fast::Rtl8126 => QUEUE_8126,
            _ => QUEUE,
        };
        self.set_inside(0xC0AA, empty);
        self.set_inside(0xC0A6, full);
        self.set_inside(0xC01E, 0x5555);
        wait(&self.slot, 10, 100, is_listed);
        let state = || self.new_cable(STATE) & 0b111;
        if self.inside(0xD42C) & SAVED != 0 {
            wait(&self.slot, 100, 1000, || state() == 2);
            self.change_inside(0xD42C, SAVED, 0);
            if which != Fast::Rtl8125 {
                self.change_new_cable(0xA466, 1, 0);
            }
            self.change_new_cable(0xA468, 0xA, 0);
        }
        // The part of the cable, turned on.
        self.change_byte(POWER, 0, 0xC0);
        self.set_new_cable(NEW_CONTROL, 1 << 12);
        wait(&self.slot, 100, 1000, || state() == 3);
        self.stay_awake(which);
        self.change_byte(0xF1, 1 << 7, 0);
        if which == Fast::Rtl8125D {
            self.change_inside(0xD434, 0, 1 << 1);
        }
        self.change_inside(0xD40A, 1 << 4, 0);
        // Without the corrections of its program that whoever had it may have left halfway.
        self.set_inside(0xFC48, 0);
        for register in (0xFC28..0xFC48).step_by(2) {
            self.set_inside(register, 0);
        }
        self.slot.pause(3000);
        self.set_inside(0xFC26, 0);
        self.quiet_fast(which)
    }

    fn quiet_fast(&self, which: Fast) -> bool {
        const TIMERS: [u32; 4] = [0x58, 0x5C, 0x8C, 0xF4];
        self.how().allow(&self.slot, 0);
        self.how().take(&self.slot);
        for timer in TIMERS {
            self.slot.write(timer, 0);
        }
        self.reset_fast(which)
    }

    fn start_fast(&mut self, which: Fast) -> bool {
        /// A copy of its address that nobody changes.
        const KEPT_ADDRESS: u32 = 0x19E0;
        self.how().allow(&self.slot, 0);
        if !self.find_address(KEPT_ADDRESS) && !self.find_address(ADDRESS) {
            return false;
        }
        if !self.take_over(which) {
            return false;
        }
        self.set_address();
        self.change_byte(LOCK, 0, UNLOCKED);
        self.change_byte(0xF1, 1 << 7, 0);
        self.slot.write_half(0x6048, LONGEST_FRAME + 32);
        self.set_rings();
        /// How many entries it reads at once, and room to be told to wait.
        const READ_AHEAD: u32 = 1 << 30;
        const CAN_WAIT: u32 = 1 << 11;
        let wait_bit = if which == Fast::Rtl8125 { 0 } else { CAN_WAIT };
        self.slot
            .write(RECEIVE_CONTROL, READ_AHEAD | BURST | wait_bit);
        self.slot.write(TRANSMIT_CONTROL, GAP | BURST);
        if matches!(which, Fast::Rtl8125 | Fast::Rtl8125B) {
            self.slot.write_half(0x0382, 0x221B);
        }
        // A single queue.
        self.slot.write(0x4500, 0);
        self.change_half(0x4800, 0x001C, 0);
        self.change_byte(CONFIGURATION + 1, 1 << 4, 0);
        self.tune(which);
        self.set_interrupts(which);
        self.change_half(MODE, 1 << 5 | 1 << 6, 0);
        self.slot.write_half(LONGEST, LONGEST_FRAME);
        self.change_byte(GATE + 2, 1 << 3, 0);
        self.accept();
        self.change_byte(LOCK, UNLOCKED, 0);
        self.stay_awake(which);
        self.slot.pause(10);
        self.agree_fast(which);
        self.slot
            .write_byte(COMMAND, TRANSMIT_ENABLE | RECEIVE_ENABLE);
        true
    }

    /// Values that Realtek gives without saying what they are for. The first of the list is the one that
    /// tells it that the entries of the rings are the short ones, of 16 bytes.
    fn tune(&self, which: Fast) {
        let is_later = matches!(which, Fast::Rtl8125Bp | Fast::Rtl8125D | Fast::Rtl8126);
        self.set_inside(0xC140, 0xFFFF);
        self.set_inside(0xC142, 0xFFFF);
        self.change_inside(0xEB58, 0b11, 0);
        if is_later {
            self.change_byte(0xD8, 0b11, 0);
        }
        let reads = if which == Fast::Rtl8125B {
            0x200
        } else {
            0x300
        };
        let last = match which {
            Fast::Rtl8125D => 0x4403,
            Fast::Rtl8126 => 0x4000,
            _ => 0x4400,
        };
        self.change_inside(0xE614, 0x0700, reads);
        self.change_inside(0xE63E, 0x0C30, 0x0020);
        self.change_inside(0xC0B4, 0x0001, 0);
        self.change_inside(0xC0B4, 0, 0x000D);
        self.change_inside(0xEB6A, 0x00FF, 0x0033);
        self.change_inside(0xEB50, 0x03E0, 0x0040);
        self.change_inside(0xE056, 0x00F0, 0);
        self.slot.write_byte(0x57, 0x10);
        self.change_inside(0xE040, 0x1000, 0);
        self.change_inside(0xEA1C, 0x0003, 0x0001);
        self.set_inside(0xE0C0, last);
        self.change_inside(0xE052, 0x0088, 0x0060);
        self.change_inside(0xD430, 0x0FFF, 0x045F);
        self.change_byte(0xD0, 0, 0b11 << 6);
        self.change_byte(GATE + 2, 0, 1 << 6);
        if which == Fast::Rtl8125 {
            self.change_byte(PROGRAM, 0, 1);
        }
        self.change_inside(0xE080, 0x0002, 0);
        let clear = if which == Fast::Rtl8126 {
            0x0304
        } else {
            0x0004
        };
        self.change_inside(0xEA1C, clear, 0);
        self.change_inside(0xEB54, 0, 0x0001);
        self.slot.pause(1);
        self.change_inside(0xEB54, 0x0001, 0);
        self.change_half(0x1880, 0x0030, 0);
        self.change_inside(0xC0AC, 0, 0x1F80);
        self.set_inside(0xE098, 0xC302);
        self.change_inside(0xE032, 0x0003, 0);
        self.change_inside(0xE092, 0x00FF, 0);
        if which == Fast::Rtl8125D {
            self.change_inside(0xD3F0, 1, 0);
            self.change_inside(0xD3F2, 1, 0);
            self.change_inside(0xE85A, 0x0040, 0);
        }
    }

    /// As those of a gigabit do it: a single one for everything, and without waiting.
    fn set_interrupts(&self, which: Fast) {
        const HOW: u32 = 0x34;
        const DELAYS: u32 = 0x0A00;
        let (clear, delays) = match which {
            Fast::Rtl8125 => (0, 64),
            Fast::Rtl8125B => (0b111, 32),
            Fast::Rtl8125Bp | Fast::Rtl8125D => (1 | 1 << 5, 64),
            Fast::Rtl8126 => (0b111 | 1 << 4, 32),
        };
        if clear != 0 {
            self.change_byte(HOW, clear, 0);
        }
        for index in 0..delays {
            self.slot.write(DELAYS + index * 4, 0);
        }
        if matches!(which, Fast::Rtl8125B | Fast::Rtl8126) {
            self.slot.write_half(0x7A, 0);
        }
    }

    fn agree_fast(&self, which: Fast) {
        const OFFER: u16 = 0xA408;
        const GIGABIT_OFFER: u16 = 0xA412;
        const FAST_OFFER: u16 = 0xA5D4;
        const TWO: u16 = 1 << 7;
        const FIVE: u16 = 1 << 8;
        let five = if which == Fast::Rtl8126 { FIVE } else { 0 };
        self.change_new_cable(0xA428, 1 << 9, 0);
        let lite = if which == Fast::Rtl8126 { 0b111 } else { 1 };
        self.change_new_cable(0xA5EA, lite, 0);
        self.set_new_cable(OFFER, 0xC00 | 0x1E0 | 1);
        self.set_new_cable(GIGABIT_OFFER, 0b10 << 8);
        self.change_new_cable(FAST_OFFER, FIVE | TWO, TWO | five);
        self.set_new_cable(NEW_CONTROL, 1 << 15 | 1 << 12 | 1 << 9);
    }

    fn send_now(&self) {
        match self.kind {
            Kind::Oldest => self.slot.write_byte(0xD9, 1 << 6),
            Kind::Gigabit(_) => self.slot.write_byte(0x38, 1 << 6),
            Kind::Fast(_) => self.slot.write_half(0x90, 1),
        }
    }
}

/// The first register of the standard, as those of 2.5 gigabits number them.
const NEW_CONTROL: u16 = 0xA400;
const QUEUE: (u16, u16) = (0x06BE, ((14125 + 1500) >> 4) as u16);
const QUEUE_8126: (u16, u16) = (0x107C, ((14447 + 1500) >> 4) as u16);

impl<S: Slot> Card for Realtek<S> {
    fn mac(&self) -> Mac {
        self.mac
    }

    fn is_up(&self) -> bool {
        match self.kind {
            // It says it backwards, in another place.
            Kind::Oldest => self.slot.read_byte(0x58) & 1 << 2 == 0,
            _ => {
                let state = self.slot.read_byte(LINK);
                // All ones: it is no longer there.
                state != u8::MAX && state & LINK_UP != 0
            }
        }
    }

    fn receive(&mut self, target: &mut Vec<u8>) -> bool {
        // Since the RTL8169, the length has one more bit, and those of the errors are one further up.
        let (longest, failed) = match self.kind {
            Kind::Oldest => (0x1FFF, 1 << 20),
            _ => (0x3FFF, 1 << 21),
        };
        loop {
            let index = self.receive_next;
            let state = self.slot.word(RECEIVE_ENTRIES + index * ENTRY);
            if state & OWNED != 0 {
                return false;
            }
            let length = (state & longest) as usize;
            let is_right =
                state & (WHOLE | failed) == WHOLE && (CHECKSUM..=BUFFER).contains(&length);
            if is_right {
                take(&self.slot, index, length - CHECKSUM, target);
            }
            self.offer(index);
            self.receive_next = (index + 1) % RECEIVE_COUNT;
            if is_right {
                return true;
            }
        }
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        let index = self.transmit_next;
        let at = TRANSMIT_ENTRIES + index * ENTRY;
        if self.slot.word(at) & OWNED != 0 || frame.len() > BUFFER {
            return false;
        }
        let length = put(&self.slot, index, frame) as u32;
        let end = (index == TRANSMIT_COUNT - 1) as u32 * LAST_OF_RING;
        self.slot.set_word(at, OWNED | end | WHOLE | length);
        self.transmit_next = (index + 1) % TRANSMIT_COUNT;
        self.send_now();
        true
    }

    fn rearm(&self) {
        self.how().allow(&self.slot, REASONS);
    }

    fn stop(&mut self) {
        let how = self.how();
        how.allow(&self.slot, 0);
        match self.kind {
            Kind::Fast(which) => {
                self.quiet_fast(which);
                self.change_inside(0xC0AC, 0x1F80, 0);
            }
            Kind::Oldest => self.slot.write_byte(COMMAND, 0),
            Kind::Gigabit(which) => {
                const QUEUE_EMPTY: u32 = 1 << 11;
                self.change(RECEIVE_CONTROL, ALL_ACCEPTED, 0);
                if which.asks_to_stop {
                    let both = TRANSMIT_ENABLE | RECEIVE_ENABLE;
                    self.slot.write_byte(COMMAND, STOP_ASKED | both);
                }
                if which.waits_for_queue {
                    let is_empty = || self.slot.read(TRANSMIT_CONTROL) & QUEUE_EMPTY != 0;
                    wait(&self.slot, 1000, 100, is_empty);
                }
                if !which.asks_to_stop {
                    self.slot.write_byte(COMMAND, 0);
                }
            }
        }
        self.slot.pause(1000);
        how.take(&self.slot);
    }
}
