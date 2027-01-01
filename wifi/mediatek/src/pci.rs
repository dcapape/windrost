//! The chip through PCI Express. Its registers are in the memory of the computer, and what goes and
//! comes is in memory that both share: it goes around in rings of notes, and each one says where
//! something is and how long it is.
//!
//! It never interrupts: whoever uses it looks now and then.

use crate::air::{self, Before};
use crate::link::{Link, SOON, register as common};
use crate::newer::{self, Family};
use crate::{Failure, Result};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi_card::Clock;
pub use wifi_card::{Gone, Slot};

mod register {
    pub use super::common::*;

    /// Whose the chip is: of this computer, or of its own program, which lets it sleep.
    pub const OWNER: u32 = 0x7C06_0010;
    /// The same, for its program before it has one.
    pub const LOADER_OWNER: u32 = 0x1806_0010;
    pub const RESET: u32 = 0x1800_0140;
    /// With one of its bits, an MT7921 is really another model.
    pub const VARIANT: u32 = 0x7001_0020;

    pub const PCI_INTERRUPTS: u32 = 0x7403_0188;
    pub const PCI_POWER: u32 = 0x7403_0194;
    /// The same two, in the MT7928.
    pub const LAST_INTERRUPTS: u32 = 0x7404_0188;
    pub const LAST_POWER: u32 = 0x7404_0194;

    /// Only of the newer ones.
    pub const NEWER_RESET: u32 = 0x7C00_0140;
    pub const MEMORY_SLEEP: u32 = 0x1801_1100;
    pub const FORGET_RECEIVED: u32 = 0x7C02_4280;
    pub const RECEIVED_FIRST: u32 = 0x7C02_4298;
    pub const SENT_FIRST: u32 = 0x7C02_429C;
    pub const QUEUES_HOW: u32 = 0x7C02_42B4;

    /// Only of the MT7927: its reset, whose its program is, and what it says when it is new.
    pub const DOUBLE_RESET: u32 = 0x7002_8600;
    pub const DOUBLE_OWNER: u32 = 0x7002_5034;
    pub const DOUBLE_STATE: u32 = 0x8102_1604;
    pub const AHEAD: u32 = 0x7C02_7030;
    pub const AHEAD_HOW: u32 = 0x7C02_70F0;

    /// Only of the MT7928: when it stops receiving, and how it shares out what is sent.
    pub const STOPS: u32 = 0x7C02_4260;
    pub const SHARE: u32 = 0x7C02_6200;

    pub const QUEUES_RESET: u32 = 0x7C02_4100;
    pub const CALLS: u32 = 0x7C02_41F0;
    pub const CALLS_ALLOWED: u32 = 0x7C02_41F4;
    pub const INTERRUPTS: u32 = 0x7C02_4204;
    pub const FORGET_SENT: u32 = 0x7C02_420C;
    pub const QUEUES_MORE: u32 = 0x7C02_42B0;
    pub const DELAYS: u32 = 0x7C02_42F0;
    pub const SHARING: u32 = 0x7C02_6004;
}

/// How much there is of registers in those of [`is_one`]. The others have more: [`registers`] says it.
pub const REGISTERS: u64 = 0x10_0000;
const NEWER_REGISTERS: u64 = 0x20_0000;
/// How much memory is shared, in a row, and what its address has to be a multiple of.
pub const MEMORY: usize = 0x1D_C000;
pub const ALIGNMENT: usize = 4096;

/// Whether a card with that maker and product is one of these. Some have a model that is not known:
/// they can be asked, and then it is said which one it is.
pub fn is_one(vendor: u16, product: u16) -> bool {
    const ALL: [(u16, u16); 7] = [
        (0x14C3, 0x7961),
        (0x14C3, 0x0608),
        (0x14C3, 0x7922),
        (0x14C3, 0x0616),
        // From ITTIM.
        (0x0B48, 0x7922),
        (0x14C3, 0x7920),
        (0x14C3, 0x7902),
    ];
    ALL.contains(&(vendor, product))
}

/// The same, with the newer ones: how much there is of registers, if it is one of these. Whoever uses
/// it has to have that much at hand, and create it with [`Pci::of`]: these also have in another place
/// the window through which the rest is seen, and nothing can be asked of them without knowing it.
pub fn registers(vendor: u16, product: u16) -> Option<u64> {
    match (vendor, product) {
        (0x14C3, _) if newer_of(product).is_some() => Some(NEWER_REGISTERS),
        _ => is_one(vendor, product).then_some(REGISTERS),
    }
}

/// Those of the MT7925, the MT7927 and the MT7928.
fn newer_of(product: u16) -> Option<&'static Layout> {
    match product {
        0x7925 | 0x0717 => Some(&NEWER),
        0x7927 | 0x6639 | 0x0738 => Some(&DOUBLE),
        0x7928 | 0x7935 => Some(&LAST),
        _ => None,
    }
}

/// A register that does not exist reads like this, and so does any of them if there is nobody there.
const NOTHING: u32 = !0;

/// A ring: its registers, and where its notes and what they speak of are in the shared memory.
struct Place {
    register: u32,
    notes: usize,
    count: u32,
    data: usize,
    /// How much fits in each one.
    each: usize,
}

const NOTE: usize = 16;

/// The rings through which something is sent.
const ORDERS: usize = 0;
const PROGRAM: usize = 1;
const FRAMES: usize = 2;

/// Where the rings of a model are.
struct Layout {
    outputs: [Place; 3],
    /// In the order in which they are looked at: first what its program says, and then what comes from
    /// the air.
    inputs: &'static [Place],
    /// How many notes of each queue it reads beforehand, and where it keeps them.
    ahead: &'static [(u32, u32)],
    is_newer: bool,
    family: Family,
    /// What else is seen without the window, as in [`find`].
    parts: &'static [(u32, u32, u32)],
    /// It says another model, or it may: it is known by its product.
    model: Option<u32>,
}

/// The register of a queue that sends, and what goes in it.
const fn sent(queue: u32, start: u32, count: u32) -> (u32, u32) {
    (queue * 4, start << 16 | count)
}

/// The same, with one that receives.
const fn received(queue: u32, start: u32, count: u32) -> (u32, u32) {
    let (register, value) = sent(queue, start, count);
    (0x80 + register, value)
}

const fn orders(register: u32) -> Place {
    Place {
        register,
        notes: 0,
        count: 16,
        data: 0x0_8000,
        each: 2048,
    }
}

const OUTPUT_OF_PROGRAM: Place = Place {
    register: 0x7C02_4400,
    notes: 0x1000,
    count: 8,
    data: 0x1_0000,
    each: 4096,
};
/// Here what is sent is not in the place of its note, but in that of its number.
const OUTPUT_OF_FRAMES: Place = Place {
    register: 0x7C02_4300,
    notes: 0x2000,
    count: 256,
    data: 0x15_C000,
    each: 2048,
};
const INPUT_OF_AIR: Place = Place {
    register: 0x7C02_4520,
    notes: 0x5000,
    count: 512,
    data: 0x5_C000,
    each: 2048,
};

/// That of the MT7920, MT7921 and MT7922: the one that loads the program has a ring only to answer, and
/// the program has another.
static USUAL: Layout = Layout {
    outputs: [orders(0x7C02_4410), OUTPUT_OF_PROGRAM, OUTPUT_OF_FRAMES],
    inputs: &[
        Place {
            register: 0x7C02_4540,
            notes: 0x4000,
            count: 128,
            data: 0x1_C000,
            each: 2048,
        },
        Place {
            register: 0x7C02_4500,
            notes: 0x3000,
            count: 8,
            data: 0x1_8000,
            each: 2048,
        },
        INPUT_OF_AIR,
    ],
    ahead: &[
        sent(0, 0x140, 4),
        sent(1, 0x180, 4),
        sent(2, 0x1C0, 4),
        sent(3, 0x200, 4),
        sent(4, 0x240, 4),
        sent(5, 0x280, 4),
        sent(6, 0x2C0, 4),
        sent(16, 0x340, 4),
        sent(17, 0x380, 4),
        received(0, 0, 4),
        received(2, 0x40, 4),
        received(3, 0x80, 4),
        received(4, 0xC0, 4),
        received(5, 0x100, 4),
    ],
    is_newer: false,
    family: Family::First,
    parts: &[],
    model: None,
};

/// Everything that is told comes through the same ring, before and after it has its program.
const INPUT_OF_ALL: Place = Place {
    register: 0x7C02_4500,
    notes: 0x4000,
    count: 128,
    data: 0x1_C000,
    each: 2048,
};

/// That of the MT7902.
static SINGLE: Layout = Layout {
    outputs: [orders(0x7C02_43F0), OUTPUT_OF_PROGRAM, OUTPUT_OF_FRAMES],
    inputs: &[INPUT_OF_ALL, INPUT_OF_AIR],
    ahead: &[
        received(0, 0, 4),
        received(1, 0x40, 4),
        received(2, 0x80, 4),
        received(3, 0xC0, 4),
        sent(0, 0x100, 4),
        sent(1, 0x140, 4),
        sent(2, 0x180, 4),
        sent(3, 0x1C0, 4),
        sent(4, 0x200, 4),
        sent(5, 0x240, 4),
        sent(6, 0x280, 4),
        sent(15, 0x2C0, 4),
        sent(16, 0x300, 4),
    ],
    is_newer: false,
    family: Family::First,
    parts: &[],
    model: None,
};

/// That of the MT7925, which has them in the same places as the MT7902.
static NEWER: Layout = Layout {
    outputs: [orders(0x7C02_43F0), OUTPUT_OF_PROGRAM, OUTPUT_OF_FRAMES],
    inputs: &[INPUT_OF_ALL, INPUT_OF_AIR],
    ahead: &[
        received(0, 0, 4),
        received(1, 0x40, 4),
        received(2, 0x80, 4),
        received(3, 0xC0, 4),
        sent(0, 0x100, 16),
        sent(1, 0x200, 16),
        sent(2, 0x300, 16),
        sent(3, 0x400, 16),
        sent(15, 0x500, 4),
        sent(16, 0x540, 4),
    ],
    is_newer: true,
    family: Family::First,
    parts: &[],
    model: None,
};

/// Those that the last two have instead of [`INPUT_OF_AIR`], which leaves room for a third one.
const fn input_of_air(register: u32) -> Place {
    Place {
        register,
        count: 384,
        ..INPUT_OF_AIR
    }
}

const fn input_of_more(register: u32) -> Place {
    Place {
        register,
        notes: 0x3000,
        count: 128,
        data: 0x11_C000,
        each: 2048,
    }
}

/// That of the MT7927, which receives in other rings.
static DOUBLE: Layout = Layout {
    outputs: [orders(0x7C02_43F0), OUTPUT_OF_PROGRAM, OUTPUT_OF_FRAMES],
    inputs: &[
        Place {
            register: 0x7C02_4560,
            ..INPUT_OF_ALL
        },
        input_of_more(0x7C02_4570),
        input_of_air(0x7C02_4540),
    ],
    ahead: &[
        received(4, 0, 8),
        received(6, 0x80, 8),
        received(7, 0x100, 4),
        sent(16, 0x140, 4),
        sent(15, 0x180, 16),
        sent(0, 0x280, 4),
    ],
    is_newer: true,
    family: Family::Double,
    parts: &[
        (0x7002_0000, 0x1_0000, 0x1F_0000),
        (0x8102_0000, 0x1_0000, 0xC_0000),
    ],
    model: Some(0x7927),
};

/// That of the MT7928, which has one more to say what it has done with what is sent.
static LAST: Layout = Layout {
    outputs: [orders(0x7C02_43F0), OUTPUT_OF_PROGRAM, OUTPUT_OF_FRAMES],
    inputs: &[
        Place {
            register: 0x7C02_4530,
            ..INPUT_OF_ALL
        },
        input_of_more(0x7C02_4510),
        input_of_air(0x7C02_4500),
    ],
    ahead: &[
        received(0, 0, 8),
        received(1, 0x80, 4),
        received(2, 0xC0, 8),
        received(3, 0x140, 4),
        received(4, 0x180, 4),
        received(5, 0x1C0, 4),
        received(6, 0x200, 4),
        sent(0, 0x240, 16),
        sent(1, 0x340, 16),
        sent(2, 0x440, 16),
        sent(3, 0x540, 16),
        sent(4, 0x640, 16),
        sent(5, 0x740, 16),
        sent(15, 0x840, 4),
        sent(16, 0x880, 4),
    ],
    is_newer: true,
    family: Family::Last,
    parts: &[
        (0x7001_0000, 0x1_0000, 0x1C_0000),
        (0x7404_0000, 0x1_0000, 0x1D_0000),
        (0x1801_0000, 0x1_0000, 0x10_0000),
    ],
    model: Some(0x7928),
};

fn layout_of(model: u32) -> &'static Layout {
    match model {
        0x7902 => &SINGLE,
        0x7925 => &NEWER,
        0x7927 => &DOUBLE,
        0x7928 => &LAST,
        _ => &USUAL,
    }
}

/// The registers of each ring: where its notes are, how many there are, which is the first one that the
/// chip may not touch, and which one it is at.
mod ring {
    pub const START: u32 = 0;
    pub const COUNT: u32 = 4;
    pub const LIMIT: u32 = 8;
    pub const TURN: u32 = 12;
}

/// What the second number of a note says, besides the size, which is in its upper half.
mod note {
    pub const IS_LAST: u32 = 1 << 30;
    pub const IS_DONE: u32 = 1 << 31;
    pub const SIZE: u32 = 0x3FFF;
}

/// The numbers of the frames that are being sent. There is always a note for each one.
const NUMBERS: u16 = 255;

/// What goes before a frame: what is said of it, and where it is.
const BEFORE: usize = 64;

/// Something that is arriving in several pieces.
#[derive(Default)]
struct Arriving {
    data: Vec<u8>,
    /// Something of it is wrong, and what is left of it is not wanted.
    is_broken: bool,
}

pub struct Pci<S> {
    slot: S,
    layout: &'static Layout,
    /// It has already been taken from its program once.
    is_known: bool,
    /// What the window showed before, if it has to be left as it was.
    window: Option<u32>,
    sent: [u32; 3],
    received: [u32; 3],
    arriving: [Arriving; 3],
    /// What arrived while there was no room to send something.
    kept: VecDeque<Vec<u8>>,
    /// The numbers that no frame has, and when the last one was taken.
    free: VecDeque<u16>,
    taken: u64,
}

/// Where a register is, among those that can be seen. `Err` with the part of the chip where it is, if
/// that part has to be brought to the window first.
fn find(register: u32, more: &[(u32, u32, u32)]) -> core::result::Result<u32, Option<u16>> {
    /// Where each part starts, how much there is of it, and where it is seen.
    const PARTS: [(u32, u32, u32); 25] = [
        (0x0040_0000, 0x1_0000, 0x8_0000),
        (0x0041_0000, 0x1_0000, 0x9_0000),
        (0x5400_0000, 0x1000, 0x0_2000),
        (0x7403_0000, 0x1_0000, 0x1_0000),
        (0x7C00_0000, 0x1_0000, 0xF_0000),
        (0x7C02_0000, 0x1_0000, 0xD_0000),
        (0x7C06_0000, 0x1_0000, 0xE_0000),
        (0x820C_8000, 0x2000, 0x0_C000),
        (0x820C_C000, 0x1000, 0x0_E000),
        (0x820C_D000, 0x1000, 0x0_F000),
        (0x820D_0000, 0x1_0000, 0x3_0000),
        (0x820E_2000, 0x400, 0x2_0800),
        (0x820E_3000, 0x400, 0x2_0C00),
        (0x820E_4000, 0x400, 0x2_1000),
        (0x820E_5000, 0x800, 0x2_1400),
        (0x820E_7000, 0x200, 0x2_1E00),
        (0x820E_9000, 0x200, 0x2_3400),
        (0x820E_D000, 0x800, 0x2_4800),
        (0x820F_2000, 0x400, 0xA_0800),
        (0x820F_3000, 0x400, 0xA_0C00),
        (0x820F_4000, 0x400, 0xA_1000),
        (0x820F_5000, 0x800, 0xA_1400),
        (0x820F_7000, 0x200, 0xA_1E00),
        (0x820F_9000, 0x200, 0xA_3400),
        (0x820F_D000, 0x800, 0xA_4800),
    ];
    for &(start, size, seen) in more.iter().chain(&PARTS) {
        if (start..start + size).contains(&register) {
            return Ok(seen + (register - start));
        }
    }
    let can_be_brought = matches!(
        register,
        0x1800_0000..0x18C0_0000 | 0x7000_0000..0x7800_0000 | 0x7C00_0000..0x7C40_0000
    );
    Err(can_be_brought.then_some((register >> 16) as u16))
}

impl<S: Slot> Pci<S> {
    /// One of those of [`is_one`].
    pub fn new(slot: S) -> Self {
        Self {
            slot,
            layout: &USUAL,
            is_known: false,
            window: None,
            sent: [0; 3],
            received: [0; 3],
            arriving: Default::default(),
            kept: VecDeque::new(),
            free: VecDeque::new(),
            taken: 0,
        }
    }

    /// With that product, which has to be one of those of [`registers`].
    pub fn of(slot: S, product: u16) -> Self {
        let mut own = Self::new(slot);
        if let Some(layout) = newer_of(product) {
            own.layout = layout;
        }
        own
    }

    /// Where a register is seen, now that it can be.
    fn place(&mut self, register: u32) -> Result<u32, Gone> {
        const WHICH: u32 = 0xF_E24C;
        const WINDOW: u32 = 0x4_0000;
        const NEWER_WHICH: u32 = 0x15_5024;
        const NEWER_WINDOW: u32 = 0x13_0000;
        if let Some(before) = self.window.take() {
            self.slot.write(NEWER_WHICH, before);
        }
        match find(register, self.layout.parts) {
            Ok(place) => Ok(place),
            Err(Some(part)) if self.layout.is_newer => {
                let value = self.slot.read(NEWER_WHICH);
                // Its own program also looks through it.
                self.window = (value != 0).then_some(value);
                let part = u32::from(part) << 16;
                self.slot.write(NEWER_WHICH, value & 0xFFFF | part);
                // It does not change until it is read.
                self.slot.read(NEWER_WHICH);
                Ok(NEWER_WINDOW + (register & 0xFFFF))
            }
            Err(Some(part)) => {
                let value = self.slot.read(WHICH);
                self.slot
                    .write(WHICH, value & 0xFFFF_0000 | u32::from(part));
                // It does not change until it is read.
                self.slot.read(WHICH);
                Ok(WINDOW + (register & 0xFFFF))
            }
            Err(None) => Err(Failure::Nonsense),
        }
    }

    /// Asks for something several times, until some bits say that it is done.
    fn insist(&mut self, value: u32, mask: u32, expected: u32) -> Result<(), Gone> {
        const TRIES: u32 = 10;
        /// To wake up the link, if it was saving power.
        const TO_WAKE_UP: u64 = 3;
        let mut tries = 1;
        loop {
            self.write(register::OWNER, value)?;
            self.slot.sleep(TO_WAKE_UP);
            match self.until(register::OWNER, mask, expected, 50) {
                Err(Failure::Silent) if tries < TRIES => tries += 1,
                Err(Failure::Silent) if self.read(register::OWNER)? == NOTHING => {
                    return Err(Gone.into());
                }
                result => return result,
            }
        }
    }

    /// Makes the chip belong to this computer: otherwise, it does not answer.
    fn take(&mut self) -> Result<(), Gone> {
        const GIVES: u32 = 1 << 0;
        const TAKES: u32 = 1 << 1;
        const IS_OF_PROGRAM: u32 = 1 << 2;
        if !self.is_known {
            // Nobody knows whose it was, and what matters is the change.
            self.insist(GIVES, IS_OF_PROGRAM, IS_OF_PROGRAM)?;
        }
        self.insist(TAKES, IS_OF_PROGRAM, 0)?;
        self.is_known = true;
        Ok(())
    }

    /// Resets the half of the wifi, which leaves that of Bluetooth as it is.
    fn reset(&mut self) -> Result<(), Gone> {
        const WORKS: u32 = 1 << 0;
        const IS_DONE: u32 = 1 << 4;
        let mut register = register::RESET;
        if self.layout.is_newer {
            /// Its memory is not left asleep in the middle.
            const IS_PROTECTED: u32 = 1 << 1;
            self.change(register::MEMORY_SLEEP, 0, IS_PROTECTED)?;
            if self.layout.family == Family::Double {
                return self.reset_double();
            }
            register = register::NEWER_RESET;
        }
        self.change(register, WORKS, 0)?;
        self.slot.sleep(50);
        self.change(register, 0, WORKS)?;
        self.until(register, IS_DONE, IS_DONE, 500)
    }

    /// The MT7927 is reset from the part that it shares with Bluetooth.
    fn reset_double(&mut self) -> Result<(), Gone> {
        const WHOLE: u32 = 1 << 4;
        const IS_STARTED: u32 = 0x1D1E;
        const TURNS: [u32; 2] = [0x4_0000, 0x4_0400];
        self.look_at_turn(TURNS[0])?;
        self.change(register::DOUBLE_RESET, 0, WHOLE)?;
        self.slot.sleep(1);
        self.change(register::DOUBLE_RESET, WHOLE, 0)?;
        self.slot.sleep(5);
        self.write(register::DOUBLE_OWNER, 1)?;
        self.until(register::DOUBLE_STATE, 0xFFFF, IS_STARTED, 200)?;
        self.look_at_turn(TURNS[1])
    }

    /// Reads whose turn it is to touch what is shared, through a window that has to be left as it was.
    /// What matters is that it is read. These places are of the window, and not of the chip.
    fn look_at_turn(&mut self, place: u32) -> Result<(), Gone> {
        const WHICH: u32 = 0x2_1008;
        const OF_TURNS: u32 = 0x1807;
        // The other window has to be left as it was before.
        self.read(register::QUEUES)?;
        let before = self.slot.read(WHICH);
        if before == NOTHING {
            return Err(Gone.into());
        }
        self.slot.write(WHICH, before & 0xFFFF_0000 | OF_TURNS);
        self.slot.sleep(1);
        self.slot.read(place);
        self.slot.write(WHICH, before);
        self.slot.sleep(1);
        Ok(())
    }

    /// The chip stops touching the memory.
    fn close_rings(&mut self) -> Result<(), Gone> {
        const WORKS: u32 = 1 << 0 | 1 << 2;
        const IS_BUSY: u32 = 1 << 1 | 1 << 3;
        const HOW: u32 = 1 << 15 | 1 << 21 | 1 << 27 | 1 << 28;
        const SHARES: u32 = 1 << 6;
        const WITHOUT_SHARING: u32 = 1 << 28;
        const WHOLE: u32 = 0b11 << 4;
        self.change(register::QUEUES, WORKS | HOW, 0)?;
        self.until(register::QUEUES, IS_BUSY, 0, 100)?;
        if self.layout.family == Family::Double {
            self.write(register::FORGET_SENT, NOTHING)?;
            self.write(register::FORGET_RECEIVED, NOTHING)?;
        }
        self.change(register::QUEUES_MORE, SHARES, 0)?;
        self.change(register::SHARING, 0, WITHOUT_SHARING)?;
        self.change(register::QUEUES_RESET, WHOLE, 0)?;
        self.change(register::QUEUES_RESET, 0, WHOLE)
    }

    /// Tells the chip where a ring is, and returns which note it starts at.
    fn place_ring(&mut self, place: &Place) -> Result<u32, Gone> {
        let address = self.slot.address() + place.notes as u32;
        self.write(place.register + ring::LIMIT, 0)?;
        self.write(place.register + ring::TURN, 0)?;
        self.write(place.register + ring::COUNT, place.count)?;
        self.write(place.register + ring::START, address)?;
        self.turn(place)
    }

    /// Which note the chip is at.
    fn turn(&mut self, place: &Place) -> Result<u32, Gone> {
        let turn = self.read(place.register + ring::TURN)?;
        match turn < place.count {
            true => Ok(turn),
            false => Err(Gone.into()),
        }
    }

    fn write_note(&mut self, place: &Place, at: u32, address: u32, about: u32) {
        let note = place.notes + at as usize * NOTE;
        self.slot.set_word(note, address);
        self.slot.set_word(note + 8, 0);
        self.slot.set_word(note + 12, 0);
        // It is with this one that it is seen that it is new.
        self.slot.set_word(note + 4, about);
    }

    fn place_rings(&mut self) -> Result<(), Gone> {
        for (which, place) in self.layout.outputs.iter().enumerate() {
            for at in 0..place.count {
                self.write_note(place, at, 0, note::IS_DONE);
            }
            self.sent[which] = self.place_ring(place)?;
        }
        for (which, place) in self.layout.inputs.iter().enumerate() {
            for at in 0..place.count {
                self.offer(place, at);
            }
            let turn = self.place_ring(place)?;
            self.received[which] = turn;
            // All of them but one: if not, a full ring would be like an empty one.
            let limit = (turn + place.count - 1) % place.count;
            self.write(place.register + ring::LIMIT, limit)?;
        }
        Ok(())
    }

    /// Leaves a place for something to arrive.
    fn offer(&mut self, place: &Place, at: u32) {
        let address = self.slot.address() + (place.data + at as usize * place.each) as u32;
        self.write_note(place, at, address, (place.each as u32) << 16);
    }

    /// How the MT7928 shares out its memory among what is sent, in groups.
    fn share_out(&mut self) -> Result<(), Gone> {
        const STARTS_AGAIN: u32 = 1 << 18;
        /// Which group each queue is of.
        const GROUPS: [u32; 8] = [
            0x0400_0000,
            0x0401_0101,
            0x0402_0202,
            0x0403_0303,
            5,
            5,
            0,
            5,
        ];
        const COUNT: u32 = 64;
        /// The first ones and another one, which are those that are used.
        const UNUSED: [u32; 2] = [0xFFFF_7FC0, !0];
        let mut write = |at, value| self.write(register::SHARE + at, value);
        write(0x04, STARTS_AGAIN)?;
        // How large each page is, and how many fit in the largest frame.
        write(0x08, 0x10 << 16 | 0x7E0)?;
        write(0x0C, 8 << 16 | 1)?;
        for at in [0x18, 0x1C, 0x20, 0x24] {
            write(at, !0)?;
        }
        for (at, group) in (0..).zip(GROUPS) {
            write(0x28 + at * 4, group)?;
        }
        write(0x10, UNUSED[0])?;
        write(0x14, UNUSED[1])?;
        for group in 0..COUNT {
            // The most in the upper half, and the least that is kept for it.
            let share = match group {
                0..=5 => 0x3F0 << 16 | 0x10,
                15 => 0x30 << 16,
                _ => 0,
            };
            write(0x100 + group * 4, share)?;
        }
        Ok(())
    }

    fn open_rings(&mut self) -> Result<(), Gone> {
        let family = self.layout.family;
        if family == Family::Double {
            const HOW: [u32; 4] = [0x66_0077, 0x1100, 0x30_004F, 0x54_2200];
            // It takes note of it when it is written, even if it is the same.
            self.change(register::AHEAD, 0, 0)?;
            for (at, value) in (0..).zip(HOW) {
                self.write(register::AHEAD_HOW + at * 4, value)?;
            }
        }
        if family == Family::Last {
            self.share_out()?;
        }
        for &(at, value) in self.layout.ahead {
            self.write(register::QUEUE + at, value)?;
        }
        self.write(register::FORGET_SENT, NOTHING)?;
        if self.layout.is_newer && family != Family::Double {
            self.write(register::FORGET_RECEIVED, NOTHING)?;
        }
        self.write(register::DELAYS, 0)?;

        const SAYS_WHEN_DONE: u32 = 1 << 6 | 1 << 13;
        const WITHOUT_NOTES: u32 = 1 << 21 | 1 << 28;
        const LITTLE_ENDIAN: u32 = 1 << 12;
        const WITHOUT_CHECKING: u32 = 1 << 11;
        const LARGEST_BURST: u32 = 0b11 << 4;
        const IN_CHAIN: u32 = 1 << 15;
        const WITH_CLOCK: u32 = 1 << 30;
        const HOW: u32 = SAYS_WHEN_DONE
            | WITHOUT_NOTES
            | LITTLE_ENDIAN
            | WITHOUT_CHECKING
            | LARGEST_BURST
            | IN_CHAIN
            | WITH_CLOCK;
        const WORKS: u32 = 1 << 0 | 1 << 2;
        const IS_NEW: u32 = 1 << 1;
        const TO_LOOK: u32 = 1 << 0;
        const WITH_LONG_ADDRESSES: u32 = 1 << 26;
        const COMES_BACK: u32 = 1 << 20;
        if family == Family::Last {
            const SMALLER_BURST: u32 = 0b01 << 4;
            const WITHOUT_RECEIVED_NOTES: u32 = 1 << 21;
            const OTHERS: u32 = HOW & !(LARGEST_BURST | WITHOUT_RECEIVED_NOTES);
            const LEAST: u32 = 2 << 16 | 2;
            const MORE: u32 = 1 << 29
                | 8 << 24
                | 1 << 23
                | 1 << 22
                | 1 << 10
                | 1 << 7
                | 1 << 4
                | 0b11 << 2
                | 0b11;
            let how = OTHERS | SMALLER_BURST | WITH_LONG_ADDRESSES | COMES_BACK;
            self.write(register::QUEUES, how)?;
            for at in 0..4 {
                self.write(register::STOPS + at * 4, LEAST)?;
            }
            self.write(register::QUEUES_MORE, MORE)?;
        } else {
            self.change(register::QUEUES, 0, HOW)?;
        }
        self.change(register::QUEUES, 0, WORKS)?;
        if family == Family::Double {
            const LOADS_DIRECTLY: u32 = 1 << 9;
            self.change(register::QUEUES, 0, WITH_LONG_ADDRESSES | LOADS_DIRECTLY)?;
            self.change(register::QUEUES, COMES_BACK, 0)?;
        }
        if family == Family::Last {
            self.write(register::RECEIVED_FIRST, 0)?;
            self.write(register::SENT_FIRST, 0)?;
        } else if self.layout.is_newer {
            self.change(register::QUEUES_HOW, 0, 1 << 28)?;
            self.change(register::RECEIVED_FIRST, 0, 0x0F00)?;
            self.change(register::SENT_FIRST, 0, 0x7F00)?;
        }
        self.change(register::IS_NEW, 0, IS_NEW)?;
        self.change(register::CALLS_ALLOWED, 0, TO_LOOK)
    }

    /// Hands over something that is already in the memory.
    fn hand_over(&mut self, which: usize, address: u32, size: usize) -> Result<(), Gone> {
        let (place, at) = (&self.layout.outputs[which], self.sent[which]);
        self.write_note(place, at, address, (size as u32) << 16 | note::IS_LAST);
        self.sent[which] = (at + 1) % place.count;
        self.write(place.register + ring::LIMIT, self.sent[which])
    }

    /// Sends something that goes whole in its place, when there is room for it.
    fn put(&mut self, which: usize, data: &[u8]) -> Result<(), Gone> {
        let place = &self.layout.outputs[which];
        if data.len() > place.each {
            return Err(Failure::Nonsense);
        }
        let (at, start) = (self.sent[which], self.now());
        while self.turn(place)? == (at + 1) % place.count {
            let waited = self.now().saturating_sub(start);
            if waited >= SOON {
                return Err(Failure::Silent);
            }
            self.rest(waited);
        }
        let own = place.data + at as usize * place.each;
        self.slot.store(own, data);
        self.hand_over(which, self.slot.address() + own as u32, data.len())
    }

    /// A number for a frame. If there is none for a while, that frame is lost, as so many are in the
    /// air; but if it is always so, the chip has stopped sending.
    fn take_number(&mut self) -> Result<Option<u16>, Gone> {
        const PATIENCE: u64 = 100;
        const TOO_LONG: u64 = 10_000;
        let start = self.now();
        loop {
            let now = self.now();
            if let Some(number) = self.free.pop_front() {
                self.taken = now;
                return Ok(Some(number));
            }
            if now.saturating_sub(self.taken) >= TOO_LONG {
                return Err(Failure::Silent);
            }
            let waited = now.saturating_sub(start);
            if waited >= PATIENCE {
                return Ok(None);
            }
            match self.next()? {
                Some(packet) => self.kept.push_back(packet),
                None => self.rest(waited),
            }
        }
    }

    /// The chip says which frames it has finished with, whether they have arrived or not.
    fn release(&mut self, packet: &[u8]) {
        if self.layout.is_newer {
            for number in newer::released(packet) {
                self.give_back(number);
            }
            return;
        }
        const START: usize = 8;
        const IS_OF_WHOM: u32 = 1 << 31;
        let count = packet.get(2..4).map_or(0, |two| {
            usize::from(u16::from_le_bytes([two[0], two[1]]) & 0x3FF)
        });
        let words = packet.get(START..).unwrap_or(&[]).as_chunks().0;
        let words = words.iter().map(|&word| u32::from_le_bytes(word));
        // Among them it says of whom they are, which does not count.
        for word in words.filter(|word| word & IS_OF_WHOM == 0).take(count) {
            self.give_back((word >> 16) as u16);
        }
    }

    /// No frame has that number any more.
    fn give_back(&mut self, number: u16) {
        if number < NUMBERS && !self.free.contains(&number) {
            self.free.push_back(number);
        }
    }

    /// The next whole thing of a ring.
    fn collect(&mut self, which: usize) -> Result<Option<Vec<u8>>, Gone> {
        /// More than any that makes sense.
        const LONGEST: usize = 16 << 10;
        let place = &self.layout.inputs[which];
        loop {
            let at = self.received[which];
            let about = self.slot.word(place.notes + at as usize * NOTE + 4);
            if about & note::IS_DONE == 0 {
                return Ok(None);
            }
            let size = (about >> 16 & note::SIZE) as usize;
            let arriving = &mut self.arriving[which];
            let start = arriving.data.len();
            arriving.is_broken |= size > place.each || start + size > LONGEST;
            if !arriving.is_broken {
                arriving.data.resize(start + size, 0);
                let own = place.data + at as usize * place.each;
                self.slot.load(own, &mut arriving.data[start..]);
            }
            let whole = (about & note::IS_LAST != 0).then(|| core::mem::take(arriving));
            self.offer(place, at);
            // This one is now the one that it may not touch.
            self.write(place.register + ring::LIMIT, at)?;
            self.received[which] = (at + 1) % place.count;
            if let Some(whole) = whole.filter(|one| !one.is_broken) {
                return Ok(Some(whole.data));
            }
        }
    }

    /// The next thing that has arrived and is not only for here.
    fn next(&mut self) -> Result<Option<Vec<u8>>, Gone> {
        for which in 0..self.layout.inputs.len() {
            while let Some(packet) = self.collect(which)? {
                if !air::is_release(&packet) {
                    return Ok(Some(packet));
                }
                self.release(&packet);
            }
        }
        // It calls when it wants to be looked at, which is what has just been done.
        match self.read(register::CALLS)? {
            0 => {}
            NOTHING => return Err(Gone.into()),
            calls => self.write(register::CALLS, calls)?,
        }
        Ok(None)
    }
}

impl<S: Slot> Link for Pci<S> {
    type Error = Gone;

    fn read(&mut self, register: u32) -> Result<u32, Gone> {
        let place = self.place(register)?;
        Ok(self.slot.read(place))
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), Gone> {
        let place = self.place(register)?;
        self.slot.write(place, value);
        Ok(())
    }

    fn model(&mut self) -> Result<u32, Gone> {
        const IS_OTHER: u32 = 1 << 7;
        self.take()?;
        let model = self.read(register::MODEL)?;
        if let Some(own) = self.layout.model {
            return match model {
                NOTHING => Err(Gone.into()),
                _ => Ok(own),
            };
        }
        let model = model & 0xFFFF;
        // It says that it is an MT7921, but it needs another program.
        let is_other = model == 0x7961 && self.read(register::VARIANT)? & IS_OTHER != 0;
        let model = if is_other { 0x7920 } else { model };
        let layout = layout_of(model);
        // Its product said something else: it is not known how it has to be spoken to.
        let said = (layout.is_newer, layout.family);
        if said != (self.layout.is_newer, self.layout.family) {
            return Err(Failure::Model(model));
        }
        self.layout = layout;
        Ok(model)
    }

    /// It is always left as new: there is no way of knowing who has used it.
    fn open(&mut self, _: bool) -> Result<(), Gone> {
        const USUAL: u32 = 0;
        const IS_OF_LOADER: u32 = 1 << 0;
        const TAKES: u32 = 1 << 1;
        const WITHOUT_SHORT_SLEEPS: u32 = 1 << 8;
        let (interrupts, power) = match self.layout.family {
            Family::Last => (register::LAST_INTERRUPTS, register::LAST_POWER),
            _ => (register::PCI_INTERRUPTS, register::PCI_POWER),
        };
        self.take()?;
        self.reset()?;
        self.write(register::INTERRUPTS, 0)?;
        self.write(interrupts, 0)?;
        self.close_rings()?;
        self.place_rings()?;
        self.arriving = Default::default();
        self.kept.clear();
        self.free = (0..NUMBERS).collect();
        self.open_rings()?;

        if self.layout.is_newer {
            // It is let go and taken again, now that it is another one.
            self.is_known = false;
            self.take()?;
        } else {
            self.write(register::PROGRAM_MODE, USUAL)?;
            self.write(register::LOADER_OWNER, TAKES)?;
            self.until(register::LOADER_OWNER, IS_OF_LOADER, 0, 500)?;
        }
        self.change(power, 0, WITHOUT_SHORT_SLEEPS)
    }

    fn loaded(&mut self) -> Result<(), Gone> {
        Ok(())
    }

    fn order(&mut self, message: &[u8]) -> Result<(), Gone> {
        self.put(ORDERS, message)
    }

    fn load(&mut self, piece: &[u8]) -> Result<(), Gone> {
        self.put(PROGRAM, piece)
    }

    fn send(&mut self, before: &Before, frame: &[u8]) -> Result<(), Gone> {
        /// How many of the first bytes are what is said of it.
        const OWN: usize = 32;
        const KIND: usize = 7;
        const HAS_NUMBER: u16 = 1 << 15;
        const IS_LAST: u16 = 1 << 15;
        let place = &self.layout.outputs[FRAMES];
        // No frame is so long: it would be a mistake of whoever writes it.
        if BEFORE + frame.len() > place.each {
            return Ok(());
        }
        let Some(number) = self.take_number()? else {
            return Ok(());
        };
        let own = place.data + usize::from(number) * place.each;
        let address = self.slot.address() + own as u32;
        let mut words = before.words;
        words[0] |= (OWN + frame.len()) as u32;
        words[KIND] |= before.kind << 16;
        let mut start = [0; BEFORE];
        start[..OWN].copy_from_slice(words.map(u32::to_le_bytes).as_flattened());
        // There is room for four numbers, and for four pieces.
        start[OWN..OWN + 2].copy_from_slice(&(number | HAS_NUMBER).to_le_bytes());
        let size = frame.len() as u16 | IS_LAST;
        start[OWN + 8..OWN + 12].copy_from_slice(&(address + BEFORE as u32).to_le_bytes());
        start[OWN + 12..OWN + 14].copy_from_slice(&size.to_le_bytes());
        self.slot.store(own, &start);
        self.slot.store(own + BEFORE, frame);
        self.hand_over(FRAMES, address, BEFORE)
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Gone> {
        match self.kept.pop_front() {
            None => self.next(),
            packet => Ok(packet),
        }
    }
}

impl<S: Slot> Clock for Pci<S> {
    fn now(&self) -> u64 {
        self.slot.now()
    }

    fn rest(&mut self, waited: u64) {
        self.slot.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.slot.sleep(milliseconds);
    }
}
