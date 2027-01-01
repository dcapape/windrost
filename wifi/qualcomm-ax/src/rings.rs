//! The rings through which everything goes between the computer and the parts of the chip. They are lists
//! in the memory where one puts and the other takes, and each one says how far it has gone: the card,
//! in the memory; the computer, in a register, or also in the memory if the ring is for the radio.

use crate::bus::Bus;
use crate::pci::{Family, Places};
use crate::place;
use crate::{Failure, Result};
use alloc::boxed::Box;
use alloc::vec::Vec;
use wifi_card::Slot;

/// Where the parts that have rings start: that of the order of the frames, that of those that go out,
/// and that of the memory.
pub const ORDER: u32 = 0xA3_8000;
pub const GOING_OUT: u32 = 0xA4_4000;
pub const KEEPER: u32 = 0xA3_4000;

/// Each ring that is used.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Which {
    /// The frames that have arrived, in order. Four of them are used.
    In(u32),
    /// Those that have something wrong.
    Wrong,
    /// Those that go back to be put in order. It is not used, but it has to be there.
    Again,
    Orders,
    OrdersDone,
    /// The frames that go out.
    Out,
    OutOrders,
    OutOrdersDone,
    /// The memory of the chip to note which frames go together, and that which is given back.
    Idle,
    GivenBack,
    /// Whatever is no longer used: the first one is that of the frames that have gone out, and the
    /// fourth one that of those that could not come in.
    Released(u32),
    /// Those of the copy engines: what goes out, the room for what comes in, and what has come.
    EngineOut(u32),
    EngineRoom(u32),
    EngineIn(u32),
    /// The room for the frames, that its program takes, and that which it gives to each radio.
    Room,
    RadioRoom(u32),
    /// The frames that the radio could not take well.
    RadioWrong(u32),
}

/// The engines that are used, in order: those that take things out and those that bring them in.
const ENGINES: [Which; 10] = [
    Which::EngineOut(0),
    Which::EngineRoom(1),
    Which::EngineIn(1),
    Which::EngineRoom(2),
    Which::EngineIn(2),
    Which::EngineOut(3),
    Which::EngineOut(4),
    Which::EngineRoom(5),
    Which::EngineIn(5),
    Which::EngineOut(7),
];

/// The last family does not use all of them.
const LAST_ENGINES: [Which; 7] = [
    Which::EngineOut(0),
    Which::EngineRoom(1),
    Which::EngineIn(1),
    Which::EngineRoom(2),
    Which::EngineIn(2),
    Which::EngineOut(3),
    Which::EngineOut(4),
];

/// The first ring for a radio, and how many each one has.
const RADIO: u32 = 128;
const RADIO_RINGS: u32 = 15;
/// The same in the last family.
const LAST_RADIO: u32 = 160;
const LAST_RADIO_RINGS: u32 = 8;

/// What there is to know of a ring.
struct Shape {
    number: u32,
    /// How many numbers each element has.
    entry: u32,
    /// The computer puts, and the card takes.
    is_out: bool,
    /// Where it is set and where its pointer is. Those of the radio have none.
    registers: Option<[u32; 2]>,
    /// How many elements and how many microseconds it waits before it says that there is something.
    waits: [u32; 2],
    /// When there is so little room, it says it.
    has_least: bool,
}

/// Each ring has its registers this far from those of the previous one of its kind.
const STEP: u32 = 0x58;
/// And in the last family.
const LAST_STEP: u32 = 0x78;

/// The first ring whose pointers are all in the memory.
fn radio(family: Family) -> u32 {
    match family {
        Family::Qca6390 | Family::Wcn6855 => RADIO,
        Family::Wcn7850 => LAST_RADIO,
    }
}

impl Which {
    fn shape(self, places: &Places) -> Shape {
        match places.family {
            Family::Qca6390 | Family::Wcn6855 => self.first_shape(places),
            Family::Wcn7850 => self.last_shape(places),
        }
    }

    /// In the last family the rings have other numbers and other sizes.
    fn last_shape(self, places: &Places) -> Shape {
        const WRONG: u32 = 186;
        const NEXT: u32 = 8;
        let (order, out, keeper) = (ORDER, GOING_OUT, KEEPER);
        let (number, entry, registers) = match self {
            Self::In(which) => {
                let set = order + 0x4E4 + which * LAST_STEP;
                (1 + which, 8, [set, order + 0x3048 + which * NEXT])
            }
            Self::Wrong => (0, 8, [order + places.wrong, order + places.wrong_pointer]),
            Self::Again => (16, 8, [order + 0x304, order + 0x3028]),
            Self::Orders => (20, 12, [order + 0x28C, order + 0x3020]),
            Self::OrdersDone => {
                let pointer = order + places.in_status_pointer;
                (21, 28, [order + places.in_status, pointer])
            }
            Self::Out => (24, 8, [out + places.out, out + 0x2000]),
            Self::OutOrders => (40, 7, [out + places.out_orders, out + 0x2028]),
            Self::OutOrdersDone => (42, 9, [out + places.out_status, out + 0x2048]),
            Self::Idle => (120, 2, [keeper + places.idle, keeper + 0x30B8]),
            Self::GivenBack => (121, 8, [keeper + places.given_back, keeper + 0x3010]),
            Self::Released(which) => {
                let set = keeper + places.released + which * LAST_STEP;
                (128 + which, 8, [set, keeper + 0x30C8 + which * NEXT])
            }
            // These are as those of the others, but for their numbers and how long they wait.
            _ => {
                let shape = self.first_shape(places);
                let number = match self {
                    Self::EngineOut(which) => 64 + which,
                    Self::EngineRoom(which) => 81 + which,
                    Self::EngineIn(which) => 100 + which,
                    Self::RadioRoom(which) => LAST_RADIO + 1 + which * LAST_RADIO_RINGS,
                    Self::RadioWrong(which) => WRONG + which * LAST_RADIO_RINGS,
                    _ => LAST_RADIO,
                };
                let waits = match self {
                    Self::Room | Self::RadioRoom(_) => [0, 200],
                    _ => shape.waits,
                };
                return Shape {
                    number,
                    waits,
                    ..shape
                };
            }
        };
        let is_in = matches!(
            self,
            Self::In(_) | Self::Wrong | Self::OrdersDone | Self::OutOrdersDone | Self::Released(_)
        );
        Shape {
            number,
            entry,
            is_out: !is_in,
            registers: Some(registers),
            waits: match self {
                Self::In(_) => [128, 200],
                Self::Released(0..3) => [256, 1000],
                _ => [1, 256],
            },
            has_least: false,
        }
    }

    fn first_shape(self, places: &Places) -> Shape {
        const OTHERS: [u32; 2] = [1, 256];
        let of = |number, entry, is_out, set, pointer| Shape {
            number,
            entry,
            is_out,
            registers: Some([set, pointer]),
            waits: OTHERS,
            has_least: false,
        };
        let engine = |which: u32, side: usize| places.engines[side] + which * 0x2000;
        let radio = |radio: u32, number: u32, entry, is_out| Shape {
            number: RADIO + radio * RADIO_RINGS + number,
            entry,
            is_out,
            registers: None,
            waits: OTHERS,
            has_least: false,
        };
        let room = |shape: Shape| Shape {
            waits: [0, 500],
            has_least: true,
            ..shape
        };
        match self {
            Self::In(which) => Shape {
                waits: [128, 500],
                ..of(
                    which,
                    16,
                    false,
                    ORDER + 0x244 + which * STEP,
                    ORDER + 0x3030 + which * 8,
                )
            },
            Self::Wrong => of(
                4,
                16,
                false,
                ORDER + places.wrong,
                ORDER + places.wrong_pointer,
            ),
            Self::Again => of(5, 8, true, ORDER + 0x1EC, ORDER + 0x3028),
            Self::Orders => of(8, 10, true, ORDER + 0x194, ORDER + 0x3020),
            Self::OrdersDone => of(
                9,
                26,
                false,
                ORDER + places.in_status,
                ORDER + places.in_status_pointer,
            ),
            Self::Out => of(16, 8, true, GOING_OUT + places.out, GOING_OUT + 0x2000),
            Self::OutOrders => of(
                24,
                8,
                true,
                GOING_OUT + places.out_orders,
                GOING_OUT + 0x2018,
            ),
            Self::OutOrdersDone => of(
                25,
                9,
                false,
                GOING_OUT + places.out_status,
                GOING_OUT + 0x2030,
            ),
            Self::Idle => of(104, 2, true, KEEPER + places.idle, KEEPER + 0x30B0),
            Self::GivenBack => of(105, 8, true, KEEPER + places.given_back, KEEPER + 0x3018),
            Self::Released(which) => Shape {
                waits: if which < 3 { [256, 1000] } else { OTHERS },
                ..of(
                    106 + which,
                    8,
                    false,
                    KEEPER + places.released + which * STEP,
                    KEEPER + 0x30C0 + which * 8,
                )
            },
            Self::EngineOut(which) => {
                let at = engine(which, 0);
                Shape {
                    waits: if which == 4 { [0; 2] } else { [1, 0] },
                    ..of(32 + which, 4, true, at, at + 0x400)
                }
            }
            Self::EngineRoom(which) => {
                let at = engine(which, 1);
                Shape {
                    waits: [0, 1024],
                    has_least: true,
                    ..of(56 + which, 2, true, at, at + 0x400)
                }
            }
            Self::EngineIn(which) => {
                let at = engine(which, 1);
                Shape {
                    waits: [1, 0x1000],
                    ..of(80 + which, 4, false, at + 0x58, at + 0x408)
                }
            }
            Self::Room => room(radio(0, 0, 2, true)),
            Self::RadioRoom(which) => room(radio(which, 1, 2, true)),
            Self::RadioWrong(which) => radio(which, 5, 8, false),
        }
    }

    /// Which of the registers that are copied is that of this ring.
    fn seen(self, family: Family) -> Option<u32> {
        let all = all_seen(family);
        let at = all.iter().position(|one| *one == Some(self));
        at.map(|at| at as u32)
    }
}

/// Those that are copied, in the order in which the card is told. Of some of them there are more than
/// what is used.
fn all_seen(family: Family) -> Vec<Option<Which>> {
    match family {
        Family::Qca6390 | Family::Wcn6855 => all_seen_first(),
        Family::Wcn7850 => all_seen_last(),
    }
}

fn all_seen_last() -> Vec<Option<Which>> {
    let middle = [
        Some(Which::Wrong),
        Some(Which::Again),
        Some(Which::Orders),
        Some(Which::OrdersDone),
        Some(Which::Out),
        // The rest of those that go out.
        None,
        None,
        None,
        None,
        Some(Which::OutOrders),
        Some(Which::OutOrdersDone),
        Some(Which::Idle),
        Some(Which::GivenBack),
    ];
    let all = (0..8).map(|which| Some(Which::In(which))).chain(middle);
    let all = all.chain((0..8).map(|which| Some(Which::Released(which))));
    all.chain(LAST_ENGINES.map(Some)).collect()
}

fn all_seen_first() -> Vec<Option<Which>> {
    let first = [
        Some(Which::In(0)),
        Some(Which::In(1)),
        Some(Which::In(2)),
        Some(Which::In(3)),
        Some(Which::Wrong),
        Some(Which::Again),
        Some(Which::Orders),
        Some(Which::OrdersDone),
        Some(Which::Out),
        // The second and the third one of those that go out.
        None,
        None,
        Some(Which::OutOrders),
        Some(Which::OutOrdersDone),
        Some(Which::Idle),
        Some(Which::GivenBack),
    ];
    let released = (0..5).map(|which| Some(Which::Released(which)));
    let first = first.into_iter().chain(released);
    first.chain(ENGINES.map(Some)).collect()
}

/// The register that is copied in each place.
pub fn seen(places: &Places) -> Vec<u32> {
    let mut all = Vec::new();
    let mut before = 0;
    for which in all_seen(places.family) {
        let shape = which.map(|which| which.shape(places));
        before = match shape.and_then(|one| Some((one.registers?, one.is_out))) {
            Some(([_, pointer], true)) => pointer,
            Some(([_, pointer], false)) => pointer + 4,
            None => before + 8,
        };
        all.push(before);
    }
    all
}

/// Where the computer says how far it has gone.
#[derive(Clone, Copy)]
enum Bell {
    Register(u32),
    Memory(usize),
}

pub struct Ring {
    pub at: usize,
    entry: u32,
    /// In numbers, like the pointers.
    size: u32,
    is_out: bool,
    own: u32,
    theirs: usize,
    bell: Bell,
    /// Since when the card has not taken what it was told.
    told: Option<u64>,
    number: u32,
    waits: [u32; 2],
    least: u32,
}

/// Where the rings go in their part of the memory.
#[derive(Default)]
pub struct Rings {
    used: usize,
}

impl Rings {
    /// Prepares one, with so many elements. There are many, and the stack is small: they are kept apart.
    pub fn add<S: Slot>(
        &mut self,
        bus: &mut Bus<S>,
        places: &Places,
        which: Which,
        count: u32,
    ) -> Result<Box<Ring>> {
        const SEEN: u32 = 0x8FC;
        const ALIGNMENT: usize = 128;
        let shape = which.shape(places);
        let size = shape.entry * count;
        let at = place::RINGS + self.used;
        self.used += (size as usize * 4).next_multiple_of(ALIGNMENT);
        if self.used > place::RINGS_SIZE {
            return Err(Failure::Refused);
        }
        let bell = match which.seen(places.family) {
            Some(at) => Bell::Register(SEEN + at * 4),
            None => {
                let at = place::OWN + (shape.number - radio(places.family)) as usize * 4;
                bus.slot.set_word(at, 0);
                Bell::Memory(at)
            }
        };
        let ring = Box::new(Ring {
            at,
            entry: shape.entry,
            size,
            is_out: shape.is_out,
            own: 0,
            theirs: place::THEIRS + shape.number as usize * 4,
            bell,
            told: None,
            number: shape.number,
            waits: shape.waits,
            least: match (which, shape.has_least) {
                (_, false) => 0,
                (Which::EngineRoom(_), true) => (count - 3) * shape.entry,
                _ => (count >> 3) * shape.entry,
            },
        });
        bus.clear(at, size as usize * 4);
        bus.slot.set_word(ring.theirs, 0);
        if let Some([set, pointer]) = shape.registers {
            ring.set(bus, places.family, which, set, pointer);
        }
        Ok(ring)
    }

    /// Some whole pages that are not for a ring. Returns where they are.
    pub fn pages(&mut self, count: usize) -> Result<usize> {
        const PAGE: usize = 4096;
        let at = (place::RINGS + self.used).next_multiple_of(PAGE);
        self.used = at + count * PAGE - place::RINGS;
        match self.used <= place::RINGS_SIZE {
            true => Ok(at),
            false => Err(Failure::Refused),
        }
    }
}

impl Ring {
    /// Tells the card where it is and how it is.
    fn set<S: Slot>(&self, bus: &mut Bus<S>, family: Family, which: Which, set: u32, pointer: u32) {
        const WORKS: u32 = 1 << 6;
        const WITHOUT_COUNT: u32 = 1 << 1;
        const WITHOUT_NUMBER: u32 = 1 << 0;
        let address = bus.address(self.at);
        let theirs = bus.address(self.theirs);
        let [elements, time] = self.waits;
        let elements = elements * self.entry;
        let is_idle = which == Which::Idle;
        for _ in 0..if is_idle { 2 } else { 1 } {
            bus.write(set, address);
            bus.write(set + 0x04, self.size << 8);
            if is_idle {
                bus.write(set + 0x08, self.entry);
            }
        }
        if self.is_out {
            bus.write(set + 0x08, self.entry);
            bus.write(set + 0x30, time << 16 | elements);
            bus.write(set + 0x34, self.least);
            // Nobody has to know how far the card goes with that one.
            if !is_idle {
                bus.write(set + 0x1C, theirs);
                bus.write(set + 0x20, 0);
            }
        } else {
            bus.write(set + 0x08, self.number << 8 | self.entry);
            bus.write(set + 0x24, time >> 3 << 16 | elements);
            bus.write(set + 0x14, theirs);
            bus.write(set + 0x18, 0);
        }
        bus.write(pointer, 0);
        bus.write(pointer + 4, 0);
        bus.slot.set_word(self.theirs, 0);
        let mut how = if self.is_out { WITHOUT_COUNT } else { 0 };
        if is_idle && family == Family::Wcn7850 {
            how |= WITHOUT_NUMBER;
        }
        bus.write(set + 0x10, WORKS | how);
    }

    /// How far the card has gone.
    fn theirs<S: Slot>(&self, bus: &mut Bus<S>) -> Result<u32> {
        let theirs = bus.slot.word(self.theirs);
        match theirs < self.size && theirs.is_multiple_of(self.entry) {
            true => Ok(theirs),
            false => Err(Failure::Nonsense),
        }
    }

    /// How many more elements fit, in one where the computer puts.
    pub fn room<S: Slot>(&self, bus: &mut Bus<S>) -> Result<u32> {
        let taken = (self.own + self.size - self.theirs(bus)?) % self.size;
        Ok((self.size - taken) / self.entry - 1)
    }

    /// Whether the card has taken everything.
    pub fn is_idle<S: Slot>(&self, bus: &mut Bus<S>) -> Result<bool> {
        Ok(self.theirs(bus)? == self.own)
    }

    /// Which one is the next element.
    pub fn index(&self) -> u32 {
        self.own / self.entry
    }

    fn advance(&mut self) -> usize {
        let at = self.at + self.own as usize * 4;
        self.own = (self.own + self.entry) % self.size;
        at
    }

    /// Puts an element. False if it does not fit. The card does not see it until it is told.
    pub fn put<S: Slot>(&mut self, bus: &mut Bus<S>, element: &[u32]) -> Result<bool> {
        if self.room(bus)? == 0 {
            return Ok(false);
        }
        let at = self.advance();
        for (place, &one) in element.iter().take(self.entry as usize).enumerate() {
            bus.slot.set_word(at + place * 4, one);
        }
        Ok(true)
    }

    /// Takes the next element. `None` if there is none.
    pub fn take<S: Slot, const N: usize>(&mut self, bus: &mut Bus<S>) -> Result<Option<[u32; N]>> {
        if self.is_idle(bus)? {
            return Ok(None);
        }
        let at = self.advance();
        let count = N.min(self.entry as usize);
        let mut element = [0; N];
        for (place, one) in element[..count].iter_mut().enumerate() {
            *one = bus.slot.word(at + place * 4);
        }
        Ok(Some(element))
    }

    /// Tells the card how far the computer has gone.
    pub fn tell<S: Slot>(&mut self, bus: &mut Bus<S>) {
        match self.bell {
            Bell::Register(register) => bus.write(register, self.own),
            Bell::Memory(at) => bus.slot.set_word(at, self.own),
        }
        self.told = Some(bus.slot.now());
    }

    /// If the card was falling asleep when it was told, it may not have seen it: it is told again.
    pub fn insist<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        const PATIENCE: u64 = 20;
        let now = bus.slot.now();
        let is_late = |since: u64| now.saturating_sub(since) >= PATIENCE;
        if self.told.is_some_and(is_late) {
            self.told = None;
            if !self.is_idle(bus)? {
                self.tell(bus);
            }
        }
        Ok(())
    }

    /// Where it is and how it is, for its program, which prepares those of the radio.
    pub fn words(&self) -> [u32; 4] {
        let [elements, time] = self.waits;
        [
            self.entry,
            self.size,
            (elements * self.entry) | time >> 3 << 16,
            self.least,
        ]
    }

    /// Where the pointer of whoever puts is, and that of whoever takes.
    pub fn pointers(&self) -> [usize; 2] {
        let own = match self.bell {
            Bell::Memory(at) => at,
            Bell::Register(_) => 0,
        };
        if self.is_out {
            [own, self.theirs]
        } else {
            [self.theirs, own]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_that_are_copied() {
        let all = seen(Family::Wcn6855.places());
        assert_eq!(all.len(), 30);
        assert_eq!(
            all[..6],
            [0xA3B034, 0xA3B03C, 0xA3B044, 0xA3B04C, 0xA3B064, 0xA3B028]
        );
        assert_eq!(all[8..12], [0xA46000, 0xA46008, 0xA46010, 0xA46018]);
        assert_eq!(all[15], 0xA370C4);
        assert_eq!(all[20..23], [0x1B80400, 0x1B83400, 0x1B8340C]);
        assert_eq!(seen(Family::Qca6390.places())[4], 0xA3B054);
        assert_eq!(Which::EngineOut(7).seen(Family::Wcn6855), Some(29));
        assert_eq!(Which::Room.seen(Family::Wcn6855), None);

        let all = seen(Family::Wcn7850.places());
        assert_eq!(all.len(), 36);
        assert_eq!(all[..2], [0xA3B04C, 0xA3B054]);
        assert_eq!(
            all[7..12],
            [0xA3B084, 0xA3B08C, 0xA3B028, 0xA3B020, 0xA3B0AC]
        );
        assert_eq!(
            all[12..17],
            [0xA46000, 0xA46008, 0xA46010, 0xA46018, 0xA46020]
        );
        assert_eq!(
            all[17..22],
            [0xA46028, 0xA4604C, 0xA370B8, 0xA37010, 0xA370CC]
        );
        assert_eq!(all[28..31], [0xA37104, 0x1B80400, 0x1B83400]);
        assert_eq!(all[35], 0x1B88400);
        assert_eq!(Which::EngineOut(4).seen(Family::Wcn7850), Some(35));
        assert_eq!(Which::RadioWrong(0).seen(Family::Wcn7850), None);
    }
}
