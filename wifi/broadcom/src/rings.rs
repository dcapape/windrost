//! How the computer and the card talk: through rings in the memory that they share, where one writes and
//! the other reads. There are two to give the card orders and buffers, three where it answers, and one
//! for each priority with the frames to be sent.

use crate::cores::Card;
use crate::orders::{Answer, Came, Carrier};
use crate::pci::Slot;
use crate::{Failure, Result};
use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;
use wifi_card::Clock;

/// How each ring is, in order: those of the orders and of the empty buffers, and those of the answers, of
/// what has been sent and of what has been received.
const COUNTS: [u16; 5] = [64, 2048, 64, 1024, 2048];
const SIZES: [usize; 5] = [40, 32, 24, 24, 40];
/// The ones that the oldest programs write are shorter.
const OLD_SIZES: [usize; 5] = [40, 32, 24, 16, 32];
const FLOW_COUNT: u16 = 512;
const FLOW_SIZE: usize = 48;
const FLOWS: usize = 4;

/// Of each frame.
const FRAME: usize = 2048;
/// Of each answer and each piece of news.
const NEWS: usize = 8192;
const RECEIVED: usize = 256;
const SENT: usize = 128;
/// Half of them for the answers and the other half for the news.
const TOLD: usize = 16;
/// Where the numbers of these begin.
const TOLD_NUMBER: u32 = 0x1000;
/// The most that the computer can give with an order.
const ORDER: usize = 1518;

const PAGE: usize = 4096;
const RINGS_AT: usize = 0;
const FLOWS_AT: usize = RINGS_AT + PAGE + 0x1_0000 + PAGE + 0x6000 + 0x1_4000;
const SCRATCH_AT: usize = FLOWS_AT + FLOWS * 0x6000;
const UPDATES_AT: usize = SCRATCH_AT + 1024;
const ORDER_AT: usize = SCRATCH_AT + 2048;
const MARKS_AT: usize = SCRATCH_AT + PAGE;
const MARKS: usize = 2 * PAGE;
const SENT_AT: usize = MARKS_AT + MARKS;
const RECEIVED_AT: usize = SENT_AT + SENT * FRAME;
const TOLD_AT: usize = RECEIVED_AT + RECEIVED * FRAME;
/// How much memory the card and the computer share.
pub const MEMORY: usize = TOLD_AT + TOLD * NEWS;

/// The registers of the part that talks with the computer.
struct Doors {
    /// Where they begin in the window.
    start: u32,
    /// What has happened, and what of it interrupts.
    events: u32,
    mask: u32,
    /// The bits of the events that say that there is a message apart from the rings.
    has_message: u32,
}

const OLD_DOORS: Doors = Doors {
    start: 0,
    events: 0x48,
    mask: 0x4C,
    has_message: 0x300,
};
const NEW_DOORS: Doors = Doors {
    start: 0x2000,
    events: 0xC30,
    mask: 0xC34,
    has_message: 0,
};

impl Doors {
    fn of(revision: u8) -> &'static Self {
        if revision >= 64 {
            &NEW_DOORS
        } else {
            &OLD_DOORS
        }
    }
}

/// What the program says of itself in the memory of the card.
struct Shared {
    version: u8,
    flags: u32,
    /// How many empty buffers it wants.
    wanted: usize,
    /// Where what is in a buffer begins, if it does not say it with each one.
    skip: usize,
    /// Where the words that are said apart from the rings go: to the card, and from it.
    to_card: u32,
    from_card: u32,
}

mod flag {
    /// How far each one has got in the rings is written by the card in the memory of the computer.
    pub const MARKS_IN_COMPUTER: u32 = 1 << 16;
    pub const SHORT_MARKS: u32 = 1 << 20;
    pub const USES_WORDS: u32 = 1 << 25;
    pub const WAITS_FOR_COMPUTER: u32 = 1 << 28;
    pub const OTHER_BELLS: u32 = 1 << 31;
}

/// The kinds of message.
mod kind {
    pub const CREATE: u8 = 0x03;
    pub const CREATED: u8 = 0x04;
    pub const ORDER: u8 = 0x09;
    pub const ROOM_FOR_ANSWER: u8 = 0x0B;
    pub const ANSWER: u8 = 0x0C;
    pub const ROOM_FOR_NEWS: u8 = 0x0D;
    pub const NEWS: u8 = 0x0E;
    pub const SEND: u8 = 0x0F;
    pub const SENT: u8 = 0x10;
    pub const ROOM_FOR_FRAME: u8 = 0x11;
    pub const FRAME: u8 = 0x12;
    pub const WORD_TO_CARD: u8 = 0x23;
    pub const WORD_FROM_CARD: u8 = 0x24;
}

/// Where how far somebody has got is written.
#[derive(Clone, Copy)]
enum Mark {
    Card(u32),
    Computer(usize),
    ShortInComputer(usize),
}

#[derive(Clone, Copy)]
struct Ring {
    at: usize,
    count: u16,
    size: usize,
    write: u16,
    read: u16,
    writes: Mark,
    reads: Mark,
}

impl Ring {
    /// Whether there is room to write: one is always left empty, to tell a full ring from an empty one.
    fn has_room(&self) -> bool {
        self.next(self.write) != self.read
    }

    fn next(&self, one: u16) -> u16 {
        if one + 1 >= self.count { 0 } else { one + 1 }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum FlowState {
    Closed,
    /// Since when the card has been told of it.
    Opening(u64),
    Open,
}

struct Flow {
    ring: Ring,
    state: FlowState,
    /// With the priority of each one.
    waiting: VecDeque<(u8, Vec<u8>)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Use {
    Computer,
    Card,
}

pub(crate) struct Rings<S> {
    pub card: Card<S>,
    doors: &'static Doors,
    revision: u8,
    shared: Shared,
    rings: [Ring; 5],
    flows: Vec<Flow>,
    received: [Use; RECEIVED],
    told: [Use; TOLD],
    /// What each buffer that is being sent is: whether it is about keys.
    sent: [Option<bool>; SENT],
    came: VecDeque<Came>,
    answer: Option<(u16, Answer)>,
    order: u16,
}

impl<S: Slot> Rings<S> {
    /// Before the program is started: nothing of this is believed yet.
    pub fn new(card: Card<S>) -> Self {
        let mark = Mark::Computer(MARKS_AT);
        let ring = Ring {
            at: 0,
            count: 1,
            size: 0,
            write: 0,
            read: 0,
            writes: mark,
            reads: mark,
        };
        Self {
            card,
            doors: &OLD_DOORS,
            revision: 0,
            shared: Shared {
                version: 0,
                flags: 0,
                wanted: 0,
                skip: 0,
                to_card: 0,
                from_card: 0,
            },
            rings: [ring; 5],
            flows: Vec::new(),
            received: [Use::Computer; RECEIVED],
            told: [Use::Computer; TOLD],
            sent: [None; SENT],
            came: VecDeque::new(),
            answer: None,
            order: 0,
        }
    }

    /// What was being done no longer matters.
    pub fn forget(&mut self) {
        self.flows.clear();
        self.received = [Use::Computer; RECEIVED];
        self.told = [Use::Computer; TOLD];
        self.sent = [None; SENT];
        self.came.clear();
        self.answer = None;
    }

    pub fn set_revision(&mut self, revision: u8) {
        (self.doors, self.revision) = (Doors::of(revision), revision);
    }

    fn check_place(&self, at: u32, size: u32) -> Result<()> {
        let is_right = at & 3 == 0
            && at
                .checked_add(size)
                .is_some_and(|end| end <= self.card.slot.size());
        match is_right {
            true => Ok(()),
            false => Err(Failure::Nonsense),
        }
    }

    pub fn number(&mut self, at: u32) -> Result<u32> {
        self.check_place(at, 4)?;
        let value = self.card.slot.number(at);
        self.card.check(value)
    }

    pub fn set_number(&mut self, at: u32, value: u32) -> Result<()> {
        self.check_place(at, 4)?;
        self.card.slot.set_number(at, value);
        Ok(())
    }

    fn half(&mut self, at: u32) -> Result<u16> {
        self.check_place(at & !3, 4)?;
        let value = self.card.slot.half(at);
        if value == !0 {
            self.card.check(!0)?;
        }
        Ok(value)
    }

    fn door(&mut self, at: u32) -> Result<u32> {
        let value = self.card.slot.read(self.doors.start + at);
        self.card.check(value)
    }

    fn set_door(&mut self, at: u32, value: u32) {
        self.card.slot.write(self.doors.start + at, value);
    }

    /// Nothing interrupts, and what had happened is forgotten.
    pub fn silence(&mut self) -> Result<()> {
        self.card.look_at_pci()?;
        self.set_door(self.doors.mask, 0);
        let events = self.door(self.doors.events)?;
        if events != !0 {
            self.set_door(self.doors.events, events);
        }
        Ok(())
    }

    /// One of the registers of its configuration, through the part that talks with the computer. Writing
    /// what they already have makes the card notice.
    pub fn renew(&mut self, at: u32) -> Result<()> {
        self.set_inner(at, None)
    }

    pub fn set_inner(&mut self, at: u32, value: Option<u32>) -> Result<()> {
        const WHICH: u32 = 0x120;
        const DATA: u32 = 0x124;
        self.card.look_at_pci()?;
        self.set_door(WHICH, at);
        let value = match value {
            Some(value) => value,
            None => self.door(DATA)?,
        };
        self.set_door(DATA, value);
        Ok(())
    }

    /// What the newer ones need before their program is brought.
    pub fn prepare_doors(&mut self) -> Result<()> {
        const INTERRUPTS: u32 = 0x94;
        const ERRORS: u32 = 0x814;
        if self.doors.start == 0 {
            return Ok(());
        }
        self.card.look_at_pci()?;
        self.set_door(self.doors.mask, 0);
        self.set_door(self.doors.events, !0);
        self.card.slot.set_configuration(INTERRUPTS, 0);
        self.set_inner(ERRORS, Some(!0))
    }

    /// Comes to an agreement with the program, that has just said where it has what it says of itself.
    pub fn open(&mut self, at: u32) -> Result<()> {
        const VERSIONS: core::ops::RangeInclusive<u8> = 5..=7;
        const USUAL: usize = 255;
        const COMPUTER_CAN: u32 = 84;
        const COMPUTER_ALSO_CAN: u32 = 112;
        const SIZE: u32 = 116;
        self.check_place(at, SIZE)?;
        let flags = self.number(at)?;
        let version = flags as u8;
        if !VERSIONS.contains(&version) {
            return Err(Failure::Model(version.into()));
        }
        let wanted = match self.half(at + 34)? {
            0 => USUAL,
            count => usize::from(count),
        };
        let skip = self.number(at + 36)? as usize;
        if skip > FRAME / 2 {
            return Err(Failure::Nonsense);
        }
        let (to_card, from_card) = (self.number(at + 40)?, self.number(at + 44)?);
        self.shared = Shared {
            version,
            flags,
            wanted: wanted.min(RECEIVED),
            skip,
            to_card,
            from_card,
        };
        if self.uses_words() {
            self.check_place(to_card, 4)?;
            self.check_place(from_card, 4)?;
        }
        if version >= 6 {
            const WAITS: u32 = 1 << 10;
            const BELLS: u32 = 1 << 16;
            /// It is not told to sleep through a wire of its own.
            const NO_WIRE: u32 = 1 << 12;
            let has = |bit| flags & bit != 0;
            let waits = if has(flag::WAITS_FOR_COMPUTER) {
                WAITS
            } else {
                0
            };
            let bells = if has(flag::OTHER_BELLS) { BELLS } else { 0 };
            let can = u32::from(version) | waits | bells | NO_WIRE;
            self.set_number(at + COMPUTER_CAN, can)?;
            self.set_number(at + COMPUTER_ALSO_CAN, 0)?;
        }
        let rings = self.number(at + 48)?;
        self.open_rings(rings)?;
        // Two pieces of memory for the card to do its things.
        for (place, start, size) in [(52, SCRATCH_AT, 8), (64, UPDATES_AT, 1024)] {
            let (size_at, address_at) = (at + place, at + place + 4);
            let address = self.card.slot.address() + start as u32;
            self.set_number(address_at, address)?;
            self.set_number(address_at + 4, 0)?;
            self.set_number(size_at, size)?;
        }
        self.card.look_at_pci()?;
        self.fill_received()?;
        self.fill_told()?;
        if flags & flag::WAITS_FOR_COMPUTER != 0 {
            let bell = if flags & flag::OTHER_BELLS != 0 {
                0xA24
            } else {
                0x144
            };
            self.set_door(bell, 1);
        }
        Ok(())
    }

    /// Whether what is said apart from the rings goes in two words of the memory of the card.
    fn uses_words(&self) -> bool {
        self.shared.version < 6 || self.shared.flags & flag::USES_WORDS != 0
    }

    fn open_rings(&mut self, at: u32) -> Result<()> {
        /// Where, inside of what it says of the rings, it is told where the marks are.
        const MARKS_FROM: u32 = 20;
        self.check_place(at, 60)?;
        let memory = self.number(at)?;
        let mut marks = [0; 4];
        for (number, mark) in marks.iter_mut().enumerate() {
            *mark = self.number(at + 4 + 4 * number as u32)?;
        }
        let said: Vec<u32> = (0..3)
            .map(|one| self.half(at + 52 + 2 * one).map(u32::from))
            .collect::<Result<_>>()?;
        let (flows, to_card, from_card) = match self.shared.version {
            6.. => (said[0], said[1], said[2]),
            // It counts all of those that go to the card together.
            _ => (said[0].saturating_sub(2), said[0], 3),
        };
        if !(1..=512).contains(&flows) || to_card < 2 + flows.min(FLOWS as u32) || from_card < 3 {
            return Err(Failure::Nonsense);
        }

        let is_in_computer = self.shared.flags & flag::MARKS_IN_COMPUTER != 0;
        let step = match self.shared.flags & flag::SHORT_MARKS != 0 {
            true if is_in_computer => 2,
            _ => 4,
        };
        // Those that the computer writes of what goes to the card, those that the card has read of it,
        // and the same with what comes.
        let parts = [to_card, to_card, from_card, from_card];
        if is_in_computer {
            if parts.iter().sum::<u32>() * step > MARKS as u32 {
                return Err(Failure::Nonsense);
            }
            self.card.slot.store(MARKS_AT, &[0; MARKS]);
            let mut start = 0;
            for number in 0..4 {
                marks[number] = start;
                let address = self.card.slot.address() + MARKS_AT as u32 + start;
                let place = at + MARKS_FROM + 8 * number as u32;
                self.set_number(place, address)?;
                self.set_number(place + 4, 0)?;
                start += parts[number] * step;
            }
        } else {
            for (mark, count) in marks.into_iter().zip(parts) {
                self.check_place(mark, count * 4)?;
            }
        }
        let mark = |which: usize, number: u32| {
            let place = marks[which] + step * number;
            match (is_in_computer, step) {
                (false, _) => Mark::Card(place),
                (true, 2) => Mark::ShortInComputer(MARKS_AT + place as usize),
                (true, _) => Mark::Computer(MARKS_AT + place as usize),
            }
        };

        let sizes = if self.shared.version < 7 {
            OLD_SIZES
        } else {
            SIZES
        };
        self.check_place(memory, 16 * 5)?;
        let mut start = RINGS_AT;
        for number in 0..5 {
            let which = number as u32;
            let (writes, reads) = match number {
                0 | 1 => (mark(0, which), mark(1, which)),
                _ => (mark(2, which - 2), mark(3, which - 2)),
            };
            let (count, size) = (COUNTS[number], sizes[number]);
            self.rings[number] = Ring {
                at: start,
                count,
                size,
                write: 0,
                read: 0,
                writes,
                reads,
            };
            let place = memory + 16 * which;
            let address = self.card.slot.address() + start as u32;
            self.set_number(place + 8, address)?;
            self.set_number(place + 12, 0)?;
            self.card.slot.set_half(place + 4, count);
            self.card.slot.set_half(place + 6, size as u16);
            start += (usize::from(count) * SIZES[number]).next_multiple_of(PAGE);
        }
        // What was there from the last time is not to be taken as new.
        self.card
            .slot
            .store(RINGS_AT, &vec![0; FLOWS_AT - RINGS_AT]);
        self.flows = (0..flows.min(FLOWS as u32))
            .map(|number| Flow {
                ring: Ring {
                    at: FLOWS_AT + number as usize * 0x6000,
                    count: FLOW_COUNT,
                    size: FLOW_SIZE,
                    write: 0,
                    read: 0,
                    writes: mark(0, 2 + number),
                    reads: mark(1, 2 + number),
                },
                state: FlowState::Closed,
                waiting: VecDeque::new(),
            })
            .collect();
        Ok(())
    }

    fn mark(&mut self, mark: Mark) -> Result<u16> {
        Ok(match mark {
            Mark::Card(at) => self.half(at)?,
            Mark::Computer(at) => self.card.slot.word(at) as u16,
            Mark::ShortInComputer(at) => {
                let word = self.card.slot.word(at & !3);
                (word >> (8 * (at & 2))) as u16
            }
        })
    }

    fn set_mark(&mut self, mark: Mark, value: u16) {
        match mark {
            Mark::Card(at) => self.card.slot.set_half(at, value),
            Mark::Computer(at) => self.card.slot.set_word(at, value.into()),
            Mark::ShortInComputer(at) => self.card.slot.store(at, &value.to_le_bytes()),
        }
    }

    /// Finds out how far the card has read, if it seems that there is no room.
    fn make_room(&mut self, mut ring: Ring) -> Result<Ring> {
        if !ring.has_room() {
            ring.read = self.mark(ring.reads)?;
            if ring.read >= ring.count {
                return Err(Failure::Nonsense);
            }
        }
        Ok(ring)
    }

    /// Writes some messages one after another, and tells the card. Returns how many there was room for.
    fn put(&mut self, mut ring: Ring, all: &[Vec<u8>]) -> Result<(Ring, usize)> {
        let mut count = 0;
        for one in all {
            ring = self.make_room(ring)?;
            if !ring.has_room() {
                break;
            }
            let mut item = one.clone();
            item.resize(ring.size, 0);
            let at = ring.at + usize::from(ring.write) * ring.size;
            self.card.slot.store(at, &item);
            ring.write = ring.next(ring.write);
            count += 1;
        }
        if count > 0 {
            self.set_mark(ring.writes, ring.write);
            let bell = if self.shared.flags & flag::OTHER_BELLS != 0 {
                0xA20
            } else {
                0x140
            };
            self.set_door(bell, 1);
        }
        Ok((ring, count))
    }

    fn put_order(&mut self, message: Vec<u8>) -> Result<bool> {
        let (ring, count) = self.put(self.rings[0], &[message])?;
        self.rings[0] = ring;
        Ok(count == 1)
    }

    fn address(&self, at: usize) -> [u8; 8] {
        u64::from(self.card.slot.address() + at as u32).to_le_bytes()
    }

    /// Gives the card empty buffers for the frames, when there are enough to be worth it.
    fn fill_received(&mut self) -> Result<()> {
        const ENOUGH: usize = 32;
        let given = self
            .received
            .iter()
            .filter(|one| **one == Use::Card)
            .count();
        if given > self.shared.wanted.saturating_sub(ENOUGH) {
            return Ok(());
        }
        let free = (0..RECEIVED).filter(|one| self.received[*one] == Use::Computer);
        let free: Vec<usize> = free.take(self.shared.wanted - given).collect();
        let messages: Vec<Vec<u8>> = free
            .iter()
            .map(|number| {
                let mut message = start(kind::ROOM_FOR_FRAME, *number as u32);
                message.extend([0; 2]);
                message.extend((FRAME as u16).to_le_bytes());
                message.extend([0; 12]);
                message.extend(self.address(RECEIVED_AT + number * FRAME));
                message
            })
            .collect();
        let (ring, count) = self.put(self.rings[1], &messages)?;
        self.rings[1] = ring;
        for number in &free[..count] {
            self.received[*number] = Use::Card;
        }
        Ok(())
    }

    /// And those of the answers and the news.
    fn fill_told(&mut self) -> Result<()> {
        for number in 0..TOLD {
            if self.told[number] == Use::Card {
                continue;
            }
            let kind = match number < TOLD / 2 {
                true => kind::ROOM_FOR_ANSWER,
                false => kind::ROOM_FOR_NEWS,
            };
            let mut message = start(kind, TOLD_NUMBER + number as u32);
            message.extend((NEWS as u16).to_le_bytes());
            message.extend([0; 6]);
            message.extend(self.address(TOLD_AT + number * NEWS));
            if !self.put_order(message)? {
                break;
            }
            self.told[number] = Use::Card;
        }
        Ok(())
    }

    /// Says something to the card apart from the rings.
    fn say(&mut self, word: u32) -> Result<()> {
        const TRIES: u32 = 100;
        const BELL: u32 = 0x98;
        if !self.uses_words() {
            let mut message = start(kind::WORD_TO_CARD, 0);
            message[1] = 0xFF;
            message.extend(word.to_le_bytes());
            self.put_order(message)?;
            return Ok(());
        }
        let mut tries = 0;
        while self.number(self.shared.to_card)? != 0 {
            if tries == TRIES {
                return Err(Failure::Silent);
            }
            tries += 1;
            self.card.slot.sleep(10);
        }
        self.set_number(self.shared.to_card, word)?;
        self.card.slot.set_configuration(BELL, 1);
        // The old ones do not always hear the first one.
        if self.revision <= 13 {
            self.card.slot.set_configuration(BELL, 1);
        }
        Ok(())
    }

    fn hear(&mut self, word: u32) -> Result<()> {
        const WANTS_SLEEP: u32 = 1 << 1;
        const MAY_SLEEP: u32 = 1 << 1;
        const HAS_FALLEN: u32 = 1 << 28;
        if word & HAS_FALLEN != 0 {
            return Err(Failure::Fallen);
        }
        if word & WANTS_SLEEP != 0 {
            self.say(MAY_SLEEP)?;
        }
        Ok(())
    }

    /// Looks at everything that the card has said since the last time.
    fn look_at_all(&mut self) -> Result<bool> {
        let events = self.door(self.doors.events)?;
        if events != 0 {
            self.set_door(self.doors.events, events);
        }
        if self.uses_words() && self.doors.has_message != 0 {
            let word = self.number(self.shared.from_card)?;
            if word != 0 {
                self.set_number(self.shared.from_card, 0)?;
                self.hear(word)?;
            }
        }
        let mut has_any = false;
        for number in [4, 3, 2] {
            has_any |= self.look_at(number)?;
        }
        self.fill_received()?;
        self.fill_told()?;
        for number in 0..self.flows.len() {
            self.push(number)?;
        }
        Ok(has_any)
    }

    fn look_at(&mut self, number: usize) -> Result<bool> {
        let ring = self.rings[number];
        let write = self.mark(ring.writes)?;
        if write >= ring.count {
            return Err(Failure::Nonsense);
        }
        let mut read = ring.read;
        // It can only go round once, because where it has to stop is already known.
        while read != write {
            let mut message = [0; 40];
            let message = &mut message[..ring.size];
            let at = ring.at + usize::from(read) * ring.size;
            self.card.slot.load(at, message);
            read = ring.next(read);
            self.take(message)?;
        }
        if read != ring.read {
            self.rings[number].read = read;
            self.set_mark(ring.reads, read);
        }
        Ok(read != ring.read)
    }

    fn take(&mut self, message: &[u8]) -> Result<()> {
        // Those that skip something in the buffers also skip it here.
        let Some(message) = message
            .get(self.shared.skip..)
            .filter(|one| one.len() >= 16)
        else {
            return Err(Failure::Nonsense);
        };
        let half = |at: usize| u16::from_le_bytes([message[at], message[at + 1]]);
        let word = |at: usize| u32::from(half(at)) | u32::from(half(at + 2)) << 16;
        let number = word(4);
        let is_own = message[1] == 0;
        match message[0] {
            kind::ANSWER => {
                let size = usize::from(half(12));
                let data = self.take_told(number, 0, size, true).unwrap_or_default();
                let status = i32::from(half(8) as i16);
                let answer = if status < 0 { Err(status) } else { Ok(data) };
                self.answer = Some((half(14), answer));
            }
            kind::NEWS => {
                let size = usize::from(half(12));
                let data = self.take_told(number, self.shared.skip, size, false);
                if let Some(data) = data.filter(|_| is_own) {
                    self.came.push_back(Came::News(data));
                }
            }
            kind::FRAME if message.len() >= 20 => {
                const IS_802_11: u16 = 2;
                let skip = match usize::from(half(16)) {
                    0 => self.shared.skip,
                    skip => skip,
                };
                let size = usize::from(half(14));
                let is_raw = half(18) & 7 == IS_802_11;
                let data = self.take_received(number, skip, size);
                if let Some(data) = data.filter(|_| is_own && !is_raw) {
                    self.keep(data);
                }
            }
            kind::SENT => {
                let slot = (number as usize).checked_sub(1);
                if let Some(slot) = slot.and_then(|one| self.sent.get_mut(one)) {
                    *slot = None;
                }
            }
            kind::CREATED => {
                let flow = usize::from(half(10)).checked_sub(2);
                let Some(flow) = flow.and_then(|one| self.flows.get_mut(one)) else {
                    return Ok(());
                };
                if !matches!(flow.state, FlowState::Opening(_)) {
                    return Ok(());
                }
                if half(8) == 0 {
                    flow.state = FlowState::Open;
                } else {
                    flow.state = FlowState::Closed;
                    flow.waiting.clear();
                }
            }
            kind::WORD_FROM_CARD => self.hear(word(12))?,
            _ => {}
        }
        Ok(())
    }

    fn keep(&mut self, data: Vec<u8>) {
        /// While an order is waited for nobody takes them, and memory has an end.
        const MOST: usize = 1024;
        if self.came.len() < MOST {
            self.came.push_back(Came::Frame(data));
        }
    }

    fn take_told(
        &mut self,
        number: u32,
        skip: usize,
        size: usize,
        is_answer: bool,
    ) -> Option<Vec<u8>> {
        let number = number.checked_sub(TOLD_NUMBER)? as usize;
        let is_right = (number < TOLD / 2) == is_answer;
        let state = self.told.get_mut(number).filter(|one| **one == Use::Card)?;
        if !is_right {
            return None;
        }
        *state = Use::Computer;
        self.copy(TOLD_AT + number * NEWS, NEWS, skip, size)
    }

    fn take_received(&mut self, number: u32, skip: usize, size: usize) -> Option<Vec<u8>> {
        let number = number as usize;
        let state = self
            .received
            .get_mut(number)
            .filter(|one| **one == Use::Card)?;
        *state = Use::Computer;
        self.copy(RECEIVED_AT + number * FRAME, FRAME, skip, size)
    }

    fn copy(&mut self, at: usize, most: usize, skip: usize, size: usize) -> Option<Vec<u8>> {
        if skip + size > most {
            return None;
        }
        let mut data = vec![0; size];
        self.card.slot.load(at + skip, &mut data);
        Some(data)
    }

    /// Gives the card what waits for one of the priorities.
    fn push(&mut self, number: usize) -> Result<()> {
        const PATIENCE: u64 = 5000;
        let now = self.card.slot.now();
        let Some((_, first)) = self.flows[number].waiting.front() else {
            return Ok(());
        };
        match self.flows[number].state {
            FlowState::Open => {}
            FlowState::Opening(since) if now.saturating_sub(since) < PATIENCE => return Ok(()),
            FlowState::Opening(_) => return Err(Failure::Silent),
            FlowState::Closed => {
                let mut message = start(kind::CREATE, 0);
                message.extend(&first[..12]);
                message.extend([number as u8, 0]);
                message.extend((number as u16 + 2).to_le_bytes());
                message.extend([0; 4]);
                message.extend(FLOW_COUNT.to_le_bytes());
                message.extend((FLOW_SIZE as u16).to_le_bytes());
                message.extend(self.address(self.flows[number].ring.at));
                // A new one begins at the beginning.
                let ring = &mut self.flows[number].ring;
                (ring.write, ring.read) = (0, 0);
                if self.put_order(message)? {
                    self.flows[number].state = FlowState::Opening(now);
                }
                return Ok(());
            }
        }
        let mut messages = Vec::new();
        let mut used = Vec::new();
        let ring = self.make_room(self.flows[number].ring)?;
        let taken = (ring.write + ring.count - ring.read) % ring.count;
        let room = usize::from(ring.count - 1 - taken);
        while messages.len() < room {
            let Some(slot) = self.sent.iter().position(Option::is_none) else {
                break;
            };
            let Some((priority, frame)) = self.flows[number].waiting.pop_front() else {
                break;
            };
            let (header, body) = frame.split_at(HEADER);
            let at = SENT_AT + slot * FRAME;
            self.card.slot.store(at, body);
            self.sent[slot] = Some(is_of_keys(&frame));
            used.push(slot);
            let mut message = start(kind::SEND, slot as u32 + 1);
            message.extend(header);
            message.extend([1 | (priority & 7) << 5, 1]);
            message.extend([0; 8]);
            message.extend(self.address(at));
            message.extend([0; 2]);
            message.extend((body.len() as u16).to_le_bytes());
            messages.push(message);
        }
        let (ring, count) = self.put(ring, &messages)?;
        self.flows[number].ring = ring;
        // It does not happen, because the room was already known.
        for slot in &used[count..] {
            self.sent[*slot] = None;
        }
        Ok(())
    }
}

/// What every message begins with.
fn start(kind: u8, number: u32) -> Vec<u8> {
    let mut message = vec![kind, 0, 0, 0];
    message.extend(number.to_le_bytes());
    message
}

const HEADER: usize = 14;

fn is_of_keys(ethernet: &[u8]) -> bool {
    ethernet.get(12..14) == Some(&[0x88, 0x8E])
}

/// The ring of each priority: the one of nothing in particular, the ones that can wait, video and voice.
fn flow_of(priority: u8) -> usize {
    [0, 1, 1, 0, 2, 2, 3, 3][usize::from(priority & 7)]
}

impl<S: Slot> Clock for Rings<S> {
    fn now(&self) -> u64 {
        self.card.slot.now()
    }

    fn rest(&mut self, waited: u64) {
        self.card.slot.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.card.slot.sleep(milliseconds);
    }
}

impl<S: Slot> Carrier for Rings<S> {
    type Error = crate::Gone;

    fn ask(&mut self, number: u32, _: bool, data: &[u8], size: usize) -> Result<Answer> {
        const PATIENCE: u64 = 2000;
        let size = size.max(data.len()).min(NEWS);
        let mut given = data.to_vec();
        given.resize(size.min(ORDER), 0);
        self.order = self.order.wrapping_add(1);
        self.answer = None;
        self.card.slot.store(ORDER_AT, &given);
        let mut message = start(kind::ORDER, 0xFFFE);
        message.extend(number.to_le_bytes());
        for half in [self.order, given.len() as u16, size as u16, 0, 0, 0] {
            message.extend(half.to_le_bytes());
        }
        message.extend(self.address(ORDER_AT));
        let begun = self.now();
        let mut is_given = false;
        loop {
            is_given = is_given || self.put_order(message.clone())?;
            let has_more = self.look()?;
            let own = self.order;
            if let Some((_, answer)) = self.answer.take_if(|one| one.0 == own) {
                return Ok(answer);
            }
            let waited = self.now().saturating_sub(begun);
            if waited >= PATIENCE {
                return Err(Failure::Silent);
            }
            if !has_more {
                self.rest(waited);
            }
        }
    }

    fn send(&mut self, frame: &[u8], priority: u8) -> Result<()> {
        const MOST: usize = 256;
        if frame.len() < HEADER || frame.len() - HEADER > FRAME {
            return Ok(());
        }
        // Some programs have fewer rings than priorities.
        let number = flow_of(priority).min(self.flows.len().saturating_sub(1));
        let Some(flow) = self.flows.get_mut(number) else {
            return Err(Failure::Silent);
        };
        if flow.waiting.len() >= MOST && !is_of_keys(frame) {
            return Ok(());
        }
        flow.waiting.push_back((priority, frame.to_vec()));
        self.push(number)
    }

    fn look(&mut self) -> Result<bool> {
        self.look_at_all()
    }

    fn next(&mut self) -> Option<Came> {
        self.came.pop_front()
    }

    fn has_keys_to_send(&self) -> bool {
        let mut waiting = self.flows.iter().flat_map(|flow| &flow.waiting);
        waiting.any(|one| is_of_keys(&one.1)) || self.sent.contains(&Some(true))
    }

    fn is_idle(&self) -> bool {
        let mut flows = self.flows.iter();
        flows.all(|flow| flow.waiting.is_empty()) && self.sent.iter().all(Option::is_none)
    }
}
