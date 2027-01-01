//! The chip through PCI Express, or the old PCI. Its registers are in the memory of the computer, and what goes and
//! comes is in memory that both share: each frame has before it what is said of it, and the chip is told
//! where each one is.
//!
//! It never interrupts: whoever uses it looks now and then.

use crate::link::{Answer, Arrival, Link, Outcome, Outgoing, Part, WAYS};
use crate::mci::NOTES;
use crate::old::rings::Rings;
use crate::queue;
use crate::registers::*;
use crate::{Failure, Kind, Model, Result};
use alloc::collections::VecDeque;
use alloc::vec;
use wifi_card::Clock;
pub use wifi_card::{Gone, Slot};

/// Which of its windows has the registers, and how much there is of them.
pub const WINDOW: u8 = 0;
/// Those that have Bluetooth have a bit more, and the window of the others ends before.
pub const fn registers(model: Model) -> u64 {
    match model {
        Model::Ar9462 | Model::Ar9565 => 0x2_1000,
        Model::Ar9300 | Model::Ar9580 | Model::Ar9485 => 0x2_0000,
        _ => 0x1_0000,
    }
}

/// How much memory is shared, in a row, and what its address has to be a multiple of.
pub const MEMORY: usize = LEFT + PLACES * queue::COUNT * SPACE;
pub const ALIGNMENT: usize = 4096;

/// What this makes of the shared memory: what it says of what was sent, the messages of Bluetooth, what
/// arrives, and what goes.
const SAID: usize = 512;
const SAID_SIZE: usize = 9 * 4;
const MESSAGES: usize = 0x5000;
/// The turns of Bluetooth, before its messages.
const TURNS: usize = 256;
pub(crate) const HEARD: usize = 0x6000;
pub(crate) const HEARD_SIZE: usize = 4096;
/// Those that arrive go to one of two places. The first one is for what is urgent.
const HEARD_PLACES: [usize; 2] = [16, 128];
const LEFT: usize = HEARD + (HEARD_PLACES[0] + HEARD_PLACES[1]) * HEARD_SIZE;
/// Of each queue. What is said of a frame goes before it.
pub(crate) const PLACES: usize = 64;
pub(crate) const SPACE: usize = 0xA00;
pub(crate) const BEFORE: usize = 128;
/// The longest frame that fits.
pub(crate) const LONGEST: usize = SPACE - BEFORE;
/// How many different things the chip can have pending in a queue, each one with several frames.
const DEPTH: usize = 8;
/// What it writes before what arrives.
const STATUS: usize = 48;

const MAKER: u32 = 0x168C;

/// Which one a card with that maker and product is. The chip says later which one it really is.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    if u32::from(vendor) != MAKER {
        return None;
    }
    match product {
        0x0023 => Some(Model::Ar5416),
        0x0024 => Some(Model::Ar5418),
        0x0027 => Some(Model::Ar9160),
        // Some come in two ways: for the old PCI and for PCI Express.
        0x0029 | 0x002A => Some(Model::Ar9280),
        0x002B => Some(Model::Ar9285),
        0x002C => Some(Model::Ar2427),
        0x002D | 0x002E => Some(Model::Ar9287),
        0x0030 => Some(Model::Ar9300),
        0x0032 | 0x0037 => Some(Model::Ar9485),
        0x0033 => Some(Model::Ar9580),
        0x0034 => Some(Model::Ar9462),
        0x0036 => Some(Model::Ar9565),
        _ => None,
    }
}

/// Where a frame goes in a row.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Turn {
    Alone,
    /// How long is everything, and how many gaps go after it.
    First(usize, u8),
    Middle(u8),
    Last,
}

impl Turn {
    /// That of one of the frames of a row.
    pub(crate) fn of(at: usize, parts: &[Part], size: usize) -> Self {
        match at {
            _ if parts.len() == 1 => Self::Alone,
            0 => Self::First(size, parts[0].gaps),
            at if at + 1 == parts.len() => Self::Last,
            at => Self::Middle(parts[at].gaps),
        }
    }

    /// As the chip wants to be told: with whether there are more, and with the sizes.
    pub(crate) fn words(self) -> (u32, u32) {
        const IS_IN_ROW: u32 = 1 << 30;
        const HAS_MORE: u32 = 1 << 29;
        let gaps = |own: u8| u32::from(own) << 18;
        match self {
            Self::Alone => (0, 0),
            Self::First(size, own) => (IS_IN_ROW | HAS_MORE, size as u32 & 0xFFFF | gaps(own)),
            Self::Middle(own) => (IS_IN_ROW | HAS_MORE, gaps(own)),
            Self::Last => (IS_IN_ROW, 0),
        }
    }
}

/// What the chip says that the network has answered, if it has.
pub(crate) fn answer(says: u32, end: u32, which: [u32; 2]) -> Option<Answer> {
    const HAS_ANSWER: u32 = 1 << 30;
    (says & HAS_ANSWER != 0).then(|| Answer {
        priority: (end >> 28) as u8,
        first: (end >> 1 & 0xFFF) as u16,
        which: u64::from(which[0]) | u64::from(which[1]) << 32,
    })
}

/// Its time for speaking ran out before it finished.
pub(crate) const RAN_LATE: u32 = 1 << 17;
/// It had nothing more to send in the middle of a frame, because the computer was slow to give it the rest.
pub(crate) const RAN_OUT: u32 = 1 << 2 | 1 << 16 | 1 << 17;

/// One, or several in a row.
#[derive(Clone, Copy)]
struct Lot {
    first: usize,
    count: usize,
    /// What it was sent with.
    tag: u32,
    /// The last one of those that were given together.
    is_last: bool,
}

/// The frames of a queue, in order.
#[derive(Default)]
struct Sent {
    /// The next place to use.
    next: usize,
    /// Those that the chip has not finished with.
    given: VecDeque<Lot>,
    /// Those that have not been given to it yet.
    held: VecDeque<Lot>,
    /// How many lots the chip has.
    lots: usize,
}

impl Sent {
    fn used(&self) -> usize {
        self.given
            .iter()
            .chain(&self.held)
            .map(|lot| lot.count)
            .sum()
    }
}

pub struct Pci<S> {
    slot: S,
    has_bluetooth: bool,
    /// The chip knows where everything is. Before that, what there is in the memory is anything.
    is_open: bool,
    /// Which of the statuses is the next one.
    said: usize,
    heard: [usize; 2],
    /// A frame that came in several pieces is coming, and it is not wanted.
    is_skipping: bool,
    sent: [Sent; queue::COUNT],
    /// The older ones do it in another way.
    old: Option<Rings>,
}

/// Where the place of a frame to send is.
pub(crate) fn sent_at(queue: usize, place: usize) -> usize {
    LEFT + (queue * PLACES + place) * SPACE
}

impl<S: Slot> Pci<S> {
    pub fn new(slot: S) -> Self {
        Self {
            slot,
            has_bluetooth: false,
            is_open: false,
            said: 0,
            heard: [0; 2],
            is_skipping: false,
            sent: Default::default(),
            old: None,
        }
    }

    pub fn slot(&mut self) -> &mut S {
        &mut self.slot
    }

    fn empty(&mut self, at: usize, size: usize) {
        for at in (at..at + size).step_by(4) {
            self.slot.set_word(at, 0);
        }
    }

    fn heard_at(which: usize, place: usize) -> usize {
        HEARD + (which * HEARD_PLACES[0] + place) * HEARD_SIZE
    }

    /// Gives the chip a place where to leave something.
    fn lend(&mut self, which: usize, place: usize) -> Result<(), Gone> {
        const REGISTERS: [u32; 2] = [AR_HP_RXDP, AR_LP_RXDP];
        let at = Self::heard_at(which, place);
        self.empty(at, STATUS);
        let address = self.slot.address() + at as u32;
        self.write(REGISTERS[which], address)
    }

    /// Gives the chip those that are held, one after another.
    fn give(&mut self, queue: usize) -> Result<(), Gone> {
        let base = self.slot.address();
        let own = &mut self.sent[queue];
        if own.held.is_empty() || own.lots >= DEPTH {
            return Ok(());
        }
        let held = core::mem::take(&mut own.held);
        own.lots += 1;
        let first = held[0].first;
        for (at, &lot) in held.iter().enumerate() {
            let next = held.get(at + 1).map(|next| next.first);
            let is_last = next.is_none();
            self.sent[queue].given.push_back(Lot { is_last, ..lot });
            for more in 0..lot.count {
                let place = |more: usize| (lot.first + more) % PLACES;
                let next = if more + 1 < lot.count {
                    Some(place(more + 1))
                } else {
                    next
                };
                let link = next.map_or(0, |next| base + sent_at(queue, next) as u32);
                self.finish(sent_at(queue, place(more)), link);
            }
        }
        let address = base + sent_at(queue, first) as u32;
        self.write(AR_QTXDP(queue as u32), address)
    }

    /// Writes which one goes after it, and the sum, without which the chip does not believe it.
    fn finish(&mut self, at: usize, link: u32) {
        const LINK: usize = 1;
        const SUM: usize = 10;
        self.slot.set_word(at + LINK * 4, link);
        let sum = (0..SUM).fold(0_u32, |sum, word| {
            sum.wrapping_add(self.slot.word(at + word * 4))
        });
        // As the maker adds it: the upper half counts as if it had a sign.
        let sum = (sum & 0xFFFF).wrapping_add((sum as i32 >> 16) as u32) & 0xFFFF;
        self.slot.set_word(at + SUM * 4, sum);
    }

    /// What is said of a frame before it.
    fn describe(
        &self,
        outgoing: &Outgoing,
        part: &Part,
        turn: Turn,
        address: u32,
    ) -> [u32; BEFORE / 4] {
        const OF_COMPUTER: u32 = 1 << 15 | 1 << 14;
        const FULL: u32 = 0x3F;
        const WARNS: u32 = 1 << 31;
        const COUNTS_TIME: u32 = 1 << 15;
        const IS_NOT_ANSWERED: u32 = 1 << 24;
        const TRIES_ANYWAY: u32 = 1 << 24;
        const HAS_CORRECTION: u32 = 1 << 31;
        const IS_NOT_MEASURE: u32 = 1 << 29;
        let mut words = [0; BEFORE / 4];
        let size = if self.has_bluetooth { 0x18 } else { 0x17 };
        words[0] = MAKER << 16 | OF_COMPUTER | (outgoing.queue as u32) << 8 | size;
        words[2] = address;
        words[3] = (part.frame.len() as u32 & 0xFFF) << 16;
        let ways = outgoing.ways;
        let warns = ways.iter().any(|way| way.warns);
        words[11] =
            part.size as u32 & 0xFFF | FULL << 16 | TRIES_ANYWAY | if warns { WARNS } else { 0 };
        let (how, sizes) = turn.words();
        words[12] = how
            | if outgoing.is_answered {
                0
            } else {
                IS_NOT_ANSWERED
            };
        words[13] = COUNTS_TIME;
        for (at, way) in ways.into_iter().enumerate() {
            words[13] |= u32::from(way.times & 0xF) << (16 + 4 * at);
            words[14] |= u32::from(way.rate) << (8 * at);
            let lasts = u32::from(way.lasts & 0x7FFF) | u32::from(way.warns) << 15;
            words[15 + at / 2] |= lasts << (16 * (at % 2));
            let how = u32::from(way.has_short_pause) << 1 | u32::from(way.chains & 7) << 2;
            words[18] |= how << (5 * at);
        }
        words[17] = sizes
            | if outgoing.has_correction {
                HAS_CORRECTION
            } else {
                0
            };
        words[18] |= u32::from(outgoing.warning) << 20;
        words[19] = IS_NOT_MEASURE;
        for word in &mut words[20..23] {
            *word = FULL << 24;
        }
        words
    }

    /// It starts to send a frame when it has a bit more of it.
    fn wait_for_more(&mut self) -> Result<(), Gone> {
        const HOW_MUCH: u32 = 0x3F0;
        const EACH: u32 = 1 << 4;
        let before = self.read(AR_TXCFG)?;
        if before & HOW_MUCH != HOW_MUCH {
            self.write(AR_TXCFG, before + EACH)?;
        }
        Ok(())
    }

    /// The next one that has arrived in one of the two places. `Some(None)` if it is worth nothing.
    fn look(&mut self, which: usize) -> Result<Option<Option<Arrival>>, Gone> {
        const IS_DONE: u32 = 1 << 0;
        const IS_RIGHT: u32 = 1 << 1;
        const HAS_ERROR: u32 = 1 << 2 | 1 << 4;
        const OF_COMPUTER: u32 = 1 << 15 | 1 << 14;
        const GOES_ON: u32 = 1 << 12;
        const IS_NOT_LAST: u32 = 1 << 16;
        const NOTHING: u8 = 0x80;
        const SHORTEST: usize = 10;
        const CHECK: usize = 4;
        let place = self.heard[which];
        let at = Self::heard_at(which, place);
        let end = self.slot.word(at + 11 * 4);
        if end & IS_DONE == 0 {
            return Ok(None);
        }
        let about = self.slot.word(at);
        if about >> 16 == MAKER && about & OF_COMPUTER != 0 {
            return Ok(None);
        }
        let how = self.slot.word(at + 2 * 4);
        let size = (how & 0xFFF) as usize;
        let goes_on = how & GOES_ON != 0;
        let is_piece = goes_on || self.is_skipping;
        self.is_skipping = goes_on;
        let has_error = end & IS_RIGHT == 0 && end & HAS_ERROR != 0;
        let fits = (SHORTEST..=HEARD_SIZE - STATUS).contains(&size);
        let arrival = if about >> 16 == MAKER && !is_piece && !has_error && fits {
            let strength = (self.slot.word(at + 5 * 4) >> 24) as u8;
            let mut frame = vec![0; size - CHECK];
            self.slot.load(at + STATUS, &mut frame);
            // Of those that come in a row, only the last one says it.
            let says = end & IS_NOT_LAST == 0 && strength != NOTHING;
            Some(Arrival {
                frame,
                strength: says.then_some(strength as i8),
            })
        } else {
            None
        };
        self.lend(which, place)?;
        let mut next = (place + 1) % HEARD_PLACES[which];
        if about >> 16 != MAKER {
            // When one is broken, the next one is not to be trusted either.
            self.lend(which, next)?;
            next = (next + 1) % HEARD_PLACES[which];
        }
        self.heard[which] = next;
        Ok(Some(arrival))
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

/// What a register says when there is nobody there.
const NOTHING: u32 = !0;

impl<S: Slot> Link for Pci<S> {
    type Error = Gone;

    fn read(&mut self, register: u32) -> Result<u32, Gone> {
        let value = self.slot.read(register);
        // Some registers can have that value.
        if value == NOTHING && self.slot.read(AR_SREV) == NOTHING {
            return Err(Failure::Bus(Gone));
        }
        Ok(value)
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), Gone> {
        self.slot.write(register, value);
        Ok(())
    }

    fn pause(&mut self, microseconds: u32) -> Result<(), Gone> {
        const LONG: u32 = 1000;
        if microseconds >= LONG {
            self.slot.sleep(u64::from(microseconds.div_ceil(LONG)));
            return Ok(());
        }
        // Each question takes about a microsecond, or a little less.
        for _ in 0..2 * microseconds {
            self.read(AR_SREV)?;
        }
        Ok(())
    }

    fn begin(&mut self) -> Result<(), Gone> {
        self.is_open = false;
        Ok(())
    }

    fn prepare(&mut self) -> Result<(), Gone> {
        self.is_open = false;
        let kind = Kind::of(self.read(AR_SREV)?);
        self.has_bluetooth = kind.is_some_and(Kind::has_bluetooth);
        self.said = 0;
        self.heard = [0; 2];
        self.is_skipping = false;
        self.sent = Default::default();
        let before = self.old.take();
        if let Some(kind) = kind.filter(|kind| kind.is_old()) {
            let mut old = Rings::new(kind.has_small_board(), before);
            old.prepare(&mut self.slot);
            self.old = Some(old);
            return Ok(());
        }
        self.empty(0, SAID * SAID_SIZE);
        let start = self.slot.address();
        self.write(AR_Q_STATUS_RING_START, start)?;
        self.write(AR_Q_STATUS_RING_END, start + (SAID * SAID_SIZE) as u32)?;
        self.write(AR_DATABUF_SIZE, (HEARD_SIZE - STATUS) as u32)
    }

    fn open(&mut self) -> Result<(), Gone> {
        self.is_open = true;
        if let Some(old) = &mut self.old {
            old.open(&mut self.slot);
            return Ok(());
        }
        for (which, places) in HEARD_PLACES.into_iter().enumerate() {
            self.heard[which] = 0;
            for place in 0..places {
                self.lend(which, place)?;
            }
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Arrival>, Gone> {
        const MOST: usize = HEARD_PLACES[0] + HEARD_PLACES[1];
        if !self.is_open {
            return Ok(None);
        }
        if let Some(old) = &mut self.old {
            for _ in 0..Rings::places() {
                match old.look(&mut self.slot) {
                    None => break,
                    Some(None) => {}
                    Some(arrival) => return Ok(arrival),
                }
            }
            return Ok(None);
        }
        for _ in 0..MOST {
            let mut found = self.look(0)?;
            if found.is_none() {
                found = self.look(1)?;
            }
            match found {
                None => break,
                Some(None) => {}
                Some(arrival) => return Ok(arrival),
            }
        }
        Ok(None)
    }

    fn send(&mut self, outgoing: &Outgoing) -> Result<bool, Gone> {
        let part = Part {
            frame: outgoing.frame,
            size: outgoing.size,
            gaps: 0,
        };
        self.send_row(outgoing, &[part])
    }

    fn room(&self, queue: usize) -> usize {
        // One of them is always free: the chip may still be looking at the last one that it has finished.
        let used = match &self.old {
            Some(old) => old.used(queue),
            None => self.sent[queue].used(),
        };
        (PLACES - 1).saturating_sub(used)
    }

    fn send_row(&mut self, outgoing: &Outgoing, parts: &[Part]) -> Result<bool, Gone> {
        let queue = outgoing.queue.min(queue::COUNT - 1);
        let is_long = parts.iter().any(|part| part.frame.len() > LONGEST);
        if parts.is_empty() || parts.len() > self.room(queue) || is_long {
            return Ok(false);
        }
        if let Some(old) = &mut self.old {
            old.send(&mut self.slot, queue, outgoing, parts);
            return Ok(true);
        }
        let own = &mut self.sent[queue];
        let first = own.next;
        own.next = (first + parts.len()) % PLACES;
        own.held.push_back(Lot {
            first,
            count: parts.len(),
            tag: outgoing.tag,
            is_last: false,
        });
        for (more, part) in parts.iter().enumerate() {
            let at = sent_at(queue, (first + more) % PLACES);
            self.slot.store(at + BEFORE, part.frame);
            let address = self.slot.address() + (at + BEFORE) as u32;
            let turn = Turn::of(more, parts, outgoing.size);
            let words = self.describe(outgoing, part, turn, address);
            for (word, at) in words.into_iter().zip((at..).step_by(4)) {
                self.slot.set_word(at, word);
            }
        }
        self.give(queue)?;
        Ok(true)
    }

    fn outcome(&mut self) -> Result<Option<Outcome>, Gone> {
        const IS_DONE: u32 = 1 << 0;
        const OF_SENT: u32 = 1 << 15;
        const FAILED: u32 = 1 << 1 | 1 << 2 | 1 << 3 | 1 << 19;
        if !self.is_open {
            return Ok(None);
        }
        if let Some(old) = &mut self.old {
            return Ok(old.outcome(&mut self.slot));
        }
        for _ in 0..SAID {
            let at = self.said * SAID_SIZE;
            let end = self.slot.word(at + 8 * 4);
            if end & IS_DONE == 0 {
                break;
            }
            let about = self.slot.word(at);
            let how = self.slot.word(at + 3 * 4);
            let says = self.slot.word(at + 2 * 4);
            let which = [5, 6].map(|word| self.slot.word(at + word * 4));
            self.empty(at, SAID_SIZE);
            self.said = (self.said + 1) % SAID;
            let queue = (about >> 8 & 0xF) as usize;
            if about >> 16 != MAKER || about & OF_SENT == 0 || queue >= queue::COUNT {
                continue;
            }
            let own = &mut self.sent[queue];
            let Some(Lot { tag, is_last, .. }) = own.given.pop_front() else {
                continue;
            };
            if is_last {
                own.lots = own.lots.saturating_sub(1);
                self.give(queue)?;
            }
            if how & RAN_OUT != 0 {
                self.wait_for_more()?;
            }
            return Ok(Some(Outcome {
                tag,
                is_sent: how & FAILED == 0 && end & RAN_LATE == 0,
                way: (end >> 21 & 3) as usize % WAYS,
                failures: (how >> 8 & 0xF) as u8,
                answer: answer(says, end, which),
            }));
        }
        Ok(None)
    }

    fn waiting(&self) -> usize {
        let of = |own: &Sent| own.given.len() + own.held.len();
        let old = self.old.as_ref().map_or(0, Rings::waiting);
        old + self.sent.iter().map(of).sum::<usize>()
    }

    fn notes(&mut self) -> u32 {
        const EMPTY: u32 = 0xFEFE_FEFE;
        for at in (MESSAGES..MESSAGES + TURNS + NOTES as usize * 16).step_by(4) {
            self.slot.set_word(at, EMPTY);
        }
        self.slot.address() + MESSAGES as u32
    }

    fn take_note(&mut self, which: u32) -> [u32; 4] {
        const EMPTY: u32 = 0xFEFE_FEFE;
        let at = MESSAGES + TURNS + (which % NOTES) as usize * 16;
        let note = core::array::from_fn(|word| self.slot.word(at + word * 4));
        self.slot.set_word(at + 4, EMPTY);
        note
    }
}
