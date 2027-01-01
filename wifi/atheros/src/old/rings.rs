//! How the frames go and come in the older chips: each one has a description, with where the next one is,
//! and what happened to it is left there too.

use super::registers::*;
use crate::link::{Arrival, Outcome, Outgoing, Part, WAYS};
use crate::pci::{
    BEFORE, HEARD, HEARD_SIZE, PLACES, RAN_LATE, RAN_OUT, Slot, Turn, answer, sent_at,
};
use crate::queue;
use alloc::collections::VecDeque;
use alloc::vec;

/// The descriptions of what arrives, at the start of the memory.
const HEARD_PLACES: usize = 144;
const ABOUT: usize = 64;
/// How much fits in each place, as a multiple of 4: the chip counts it with twelve bits.
const FITS: usize = HEARD_SIZE - 4;
/// Every description starts with where the next one is, and where its frame is.
const LINK: usize = 0;
const FRAME: usize = 4;
const CHECK: usize = 4;

#[derive(Default)]
struct Queue {
    /// The next place to use.
    next: usize,
    /// Those that have not finished: how many go together, and what they were sent with.
    given: VecDeque<(usize, u32)>,
    /// Where the first of them is.
    first: usize,
    /// The last one that was given. The chip looks in it for the next one, even after it has finished.
    last: Option<usize>,
}

#[derive(Default)]
pub struct Rings {
    heard: usize,
    /// One that has been looked at, but where the chip can still look for the next one.
    held: Option<usize>,
    /// What comes next is the rest of something that is not wanted.
    is_skipping: bool,
    sent: [Queue; queue::COUNT],
    /// How much more of a frame it needs before it starts to send it, if the computer has been slow to give
    /// it the rest.
    more: u32,
    /// The most that it can wait for.
    most: u32,
}

fn heard_at(place: usize) -> usize {
    place * ABOUT
}

impl Rings {
    /// What was found out about the computer is still true.
    pub fn new(is_small: bool, before: Option<Self>) -> Self {
        Self {
            more: before.map_or(0, |own| own.more),
            most: if is_small { 31 } else { 63 },
            ..Self::default()
        }
    }

    /// After it is told where it starts from.
    pub fn prepare<S: Slot>(&mut self, slot: &mut S) {
        if self.more > 0 {
            self.wait_for_more(slot, self.more);
        }
    }

    fn wait_for_more<S: Slot>(&self, slot: &mut S, more: u32) {
        let place = AR_FTRIG.trailing_zeros();
        let before = slot.read(AR_TXCFG);
        let level = ((before & AR_FTRIG) >> place) + more;
        slot.write(AR_TXCFG, before & !AR_FTRIG | level.min(self.most) << place);
    }

    /// Gives the chip all of the places.
    pub fn open<S: Slot>(&mut self, slot: &mut S) {
        self.heard = 0;
        self.held = None;
        self.is_skipping = false;
        for place in 0..HEARD_PLACES {
            Self::lend(slot, place);
            if place > 0 {
                Self::join(slot, place);
            }
        }
        slot.write(AR_RXDP, slot.address());
        slot.write(AR_CR, AR_CR_RXE);
    }

    /// Leaves one empty, as the last of all.
    fn lend<S: Slot>(slot: &mut S, place: usize) {
        const SIZE: usize = 12;
        const STATUS: core::ops::Range<usize> = 16..52;
        let at = heard_at(place);
        let base = slot.address();
        slot.set_word(at + LINK, 0);
        slot.set_word(at + FRAME, base + (HEARD + place * HEARD_SIZE) as u32);
        slot.set_word(at + 8, 0);
        slot.set_word(at + SIZE, FITS as u32);
        for word in STATUS.step_by(4) {
            slot.set_word(at + word, 0);
        }
    }

    /// And says so in the one before.
    fn join<S: Slot>(slot: &mut S, place: usize) {
        let before = (place + HEARD_PLACES - 1) % HEARD_PLACES;
        let address = slot.address() + heard_at(place) as u32;
        slot.set_word(heard_at(before) + LINK, address);
    }

    fn is_done<S: Slot>(slot: &mut S, place: usize) -> bool {
        const DONE: u32 = 1 << 0;
        slot.word(heard_at(place) + STATE) & DONE != 0
    }

    /// `Some(None)` if what has arrived is worth nothing.
    pub fn look<S: Slot>(&mut self, slot: &mut S) -> Option<Option<Arrival>> {
        const IS_RIGHT: u32 = 1 << 1;
        const IS_NOT_LAST: u32 = 1 << 16;
        const GOES_ON: u32 = 1 << 12;
        const NOTHING: u8 = 0x80;
        const SHORTEST: usize = 10;
        let place = self.heard;
        let next = (place + 1) % HEARD_PLACES;
        // Sometimes the chip forgets to say that it has finished with one, and goes on with the next one.
        // Neither of them can be trusted.
        let is_forgotten = !Self::is_done(slot, place);
        if is_forgotten && (!Self::is_done(slot, next) || Self::is_done(slot, place)) {
            return None;
        }
        let at = heard_at(place);
        let state = slot.word(at + STATE);
        let how = slot.word(at + 5 * 4);
        let size = (how & 0xFFF) as usize;
        let goes_on = is_forgotten || how & GOES_ON != 0;
        let is_piece = goes_on || self.is_skipping;
        self.is_skipping = goes_on;
        let fits = (SHORTEST..=FITS).contains(&size);
        let arrival = (!is_piece && state & IS_RIGHT != 0 && fits).then(|| {
            let strength = (slot.word(at + 8 * 4) >> 24) as u8;
            let mut frame = vec![0; size - CHECK];
            slot.load(HEARD + place * HEARD_SIZE, &mut frame);
            let says = state & IS_NOT_LAST == 0 && strength != NOTHING;
            Arrival {
                frame,
                strength: says.then_some(strength as i8),
            }
        });
        if let Some(held) = self.held.replace(place) {
            Self::lend(slot, held);
            Self::join(slot, held);
            // If it had run out of them, it goes on.
            slot.write(AR_CR, AR_CR_RXE);
        }
        self.heard = next;
        Some(arrival)
    }

    /// How many can arrive before it is seen again.
    pub const fn places() -> usize {
        HEARD_PLACES
    }

    /// How many places of a queue have something.
    pub fn used(&self, queue: usize) -> usize {
        self.sent[queue].given.iter().map(|one| one.0).sum()
    }

    /// There has to be room for them.
    pub fn send<S: Slot>(
        &mut self,
        slot: &mut S,
        queue: usize,
        outgoing: &Outgoing,
        parts: &[Part],
    ) {
        let own = &mut self.sent[queue];
        let first = own.next;
        let place = |more: usize| (first + more) % PLACES;
        own.next = place(parts.len());
        own.given.push_back((parts.len(), outgoing.tag));
        let base = slot.address();
        for (more, part) in parts.iter().enumerate() {
            let at = sent_at(queue, place(more));
            slot.store(at + BEFORE, part.frame);
            let turn = Turn::of(more, parts, outgoing.size);
            let mut words = describe(outgoing, part, turn, base + (at + BEFORE) as u32);
            if more + 1 < parts.len() {
                words[LINK / 4] = base + sent_at(queue, place(more + 1)) as u32;
            }
            for (word, at) in words.into_iter().zip((at..).step_by(4)) {
                slot.set_word(at, word);
            }
        }
        // Once it knows of the first one it can go on until the last one.
        let address = base + sent_at(queue, first) as u32;
        match own.last.replace(place(parts.len() - 1)) {
            Some(last) => slot.set_word(sent_at(queue, last) + LINK, address),
            None => slot.write(AR_QTXDP(queue as u32), address),
        }
        slot.write(AR_Q_TXE, 1 << queue);
    }

    pub fn outcome<S: Slot>(&mut self, slot: &mut S) -> Option<Outcome> {
        const DONE: u32 = 1 << 0;
        const IS_SENT: u32 = 1 << 0;
        const TOOK_LONG: u32 = 1 << 19;
        const SAYS: usize = 14;
        const HOW: usize = 15;
        const WHICH: [usize; 2] = [17, 18];
        const END: usize = 23;
        for (queue, own) in self.sent.iter_mut().enumerate() {
            let Some(&(count, tag)) = own.given.front() else {
                continue;
            };
            // What happened to all of them is said in the last one.
            let at = sent_at(queue, (own.first + count - 1) % PLACES);
            let end = slot.word(at + END * 4);
            if end & DONE == 0 {
                continue;
            }
            let how = slot.word(at + HOW * 4);
            let says = slot.word(at + SAYS * 4);
            let which = WHICH.map(|word| slot.word(at + word * 4));
            own.given.pop_front();
            own.first = (own.first + count) % PLACES;
            if how & RAN_OUT != 0 && self.more < self.most {
                self.more += 1;
                self.wait_for_more(slot, 1);
            }
            return Some(Outcome {
                tag,
                is_sent: how & (IS_SENT | TOOK_LONG) == IS_SENT && end & RAN_LATE == 0,
                way: (end >> 21 & 3) as usize % WAYS,
                failures: (how >> 8 & 0xF) as u8,
                answer: answer(says, end, which),
            });
        }
        None
    }

    pub fn waiting(&self) -> usize {
        self.sent.iter().map(|own| own.given.len()).sum()
    }
}

/// Where what happened to it is said.
const STATE: usize = 12 * 4;

fn describe(outgoing: &Outgoing, part: &Part, turn: Turn, address: u32) -> [u32; BEFORE / 4] {
    const FULL: u32 = 0x3F;
    const TRIES_ANYWAY: u32 = 1 << 24;
    const WARNS: u32 = 1 << 31;
    const IS_NOT_ANSWERED: u32 = 1 << 24;
    const COUNTS_TIME: u32 = 1 << 15;
    let mut words = [0; BEFORE / 4];
    let ways = outgoing.ways;
    let warns = ways.iter().any(|way| way.warns);
    words[1] = address;
    words[2] = part.size as u32 & 0xFFF | FULL << 16 | TRIES_ANYWAY | if warns { WARNS } else { 0 };
    let (how, sizes) = turn.words();
    words[3] = part.frame.len() as u32 & 0xFFF
        | how
        | if outgoing.is_answered {
            0
        } else {
            IS_NOT_ANSWERED
        };
    words[8] = sizes;
    if matches!(turn, Turn::Middle(_) | Turn::Last) {
        // The first one has already said the rest.
        return words;
    }
    words[4] = COUNTS_TIME;
    for (at, way) in ways.into_iter().enumerate() {
        words[4] |= u32::from(way.times & 0xF) << (16 + 4 * at);
        words[5] |= u32::from(way.rate) << (8 * at);
        let lasts = u32::from(way.lasts & 0x7FFF) | u32::from(way.warns) << 15;
        words[6 + at / 2] |= lasts << (16 * (at % 2));
        let how = u32::from(way.has_short_pause) << 1 | u32::from(way.chains & 7) << 2;
        words[9] |= how << (5 * at);
    }
    words[9] |= u32::from(outgoing.warning) << 20;
    for word in &mut words[11..14] {
        *word = FULL << 24;
    }
    words
}
