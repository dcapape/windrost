//! What goes and comes in the cards of PCI from before 802.11n. As in the later ones, it goes around in
//! rings of notes in memory that both share, but here the notes themselves say whose they are, and what
//! was done with each frame.

use crate::link::{Became, Link};
use crate::model::Model;
use crate::pci::{Gone, Pci, Slot};
use crate::{Failure, Result};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi_card::Clock;

const QUEUES: usize = 4;
const SENT_COUNT: u16 = 32;
const RECEIVED_COUNT: u16 = 64;
/// The longest note, so that they always are in the same place.
const NOTE: usize = 64;
/// The longest that is sent.
const SENT_EACH: usize = 0xA00;
/// The longest that they can say that has arrived.
const RECEIVED_EACH: usize = 0x1000;
const RECEIVED_NOTES: usize = QUEUES * SENT_COUNT as usize * NOTE;
/// Those of the rings that are not used, which some want to have anyway. They are always empty.
const EMPTY_NOTES: usize = RECEIVED_NOTES + RECEIVED_COUNT as usize * NOTE;
const RECEIVED_DATA: usize = (EMPTY_NOTES + 0x400).next_multiple_of(0x1000);
const SENT_DATA: usize = RECEIVED_DATA + RECEIVED_COUNT as usize * RECEIVED_EACH;
/// How much memory is shared.
pub(crate) const MEMORY: usize = SENT_DATA + QUEUES * SENT_COUNT as usize * SENT_EACH;

/// How much is given of what is said of each thing that arrives.
pub(crate) const ABOUT: usize = 24;

/// Of the first number of each note: it belongs to the chip, and there is something in it.
const IS_ITS_OWN: u32 = 1 << 0;
const IS_THERE: u32 = 1 << 1;

/// How the notes of each one are.
#[derive(Clone, Copy)]
struct Shape {
    size: usize,
    /// In which number the place of the frame is, when it goes out and when it comes.
    sent: usize,
    received: usize,
    /// It is one of the RT61. The others only use the first ring, say in each note what became of it, and
    /// have other registers.
    is_new: bool,
}

pub(crate) struct Rings {
    model: Model,
    shape: Shape,
    /// The next note of each ring.
    next: [u16; QUEUES],
    received: u16,
    /// How many of the first ring are waiting for the chip to say what became of them.
    waiting: u16,
    /// With which mark each one went.
    marks: [[Option<u16>; SENT_COUNT as usize]; QUEUES],
    mark: Option<u16>,
    news: VecDeque<Became>,
    /// When there was last room to send something.
    moved: u64,
}

impl Rings {
    /// `None` if it is one of the later ones.
    pub fn new(model: Model) -> Option<Self> {
        let shape = match model {
            Model::Rt2561 | Model::Rt2561s | Model::Rt2661 => Shape {
                size: 64,
                sent: 6,
                received: 5,
                is_new: true,
            },
            Model::Rt2560 | Model::Rt2460 => Shape {
                size: if model == Model::Rt2560 { 44 } else { 32 },
                sent: 1,
                received: 1,
                is_new: false,
            },
            _ => return None,
        };
        Some(Self {
            model,
            shape,
            next: [0; QUEUES],
            received: 0,
            waiting: 0,
            marks: [[None; SENT_COUNT as usize]; QUEUES],
            mark: None,
            news: VecDeque::new(),
            moved: 0,
        })
    }

    pub fn model(&self) -> Model {
        self.model
    }

    pub fn mark(&mut self, mark: u16) {
        self.mark = Some(mark);
    }

    /// A register that can be read at any time.
    pub fn who(&self) -> u16 {
        if self.shape.is_new {
            new::WHO
        } else {
            old::WHO
        }
    }

    fn note(&self, queue: usize, at: u16) -> usize {
        queue * usize::from(SENT_COUNT) * NOTE + usize::from(at) * self.shape.size
    }

    fn received_note(&self, at: u16) -> usize {
        RECEIVED_NOTES + usize::from(at) * self.shape.size
    }

    fn say(&mut self, mark: Option<u16>, is_sent: bool, retries: u8) {
        /// If nobody asks for them, the oldest ones do not matter.
        const MOST: usize = 256;
        let Some(mark) = mark else {
            return;
        };
        if self.news.len() >= MOST {
            self.news.pop_front();
        }
        self.news.push_back(Became {
            mark,
            is_sent,
            retries,
        });
    }
}

/// The registers of the RT61 that are only for this.
mod new {
    pub const FIRST_RING: u16 = 0x3400;
    pub const COUNTS: u16 = 0x3418;
    pub const SIZES: u16 = 0x341C;
    pub const TARGETS: u16 = 0x342C;
    pub const STARTS: u16 = 0x3430;
    pub const LOADS: u16 = 0x3434;
    pub const RECEIVED: u16 = 0x3450;
    pub const RECEIVED_SHAPE: u16 = 0x3454;
    pub const RECEIVES: u16 = 0x3458;
    pub const NEWS: u16 = 0x30D0;
    pub const WHO: u16 = 0x3000;
}

/// And those of the first ones.
mod old {
    pub const WHO: u16 = 0x00;
    pub const STARTS: u16 = 0x60;
    pub const SHAPES: u16 = 0x68;
    /// The usual ring, two that are not used and the first one, which goes before the others.
    pub const USUAL: u16 = 0x6C;
    pub const FOR_THOSE_ASLEEP: u16 = 0x70;
    pub const FIRST: u16 = 0x74;
    pub const BEACONS: u16 = 0x78;
    pub const RECEIVES: u16 = 0x80;
    pub const RECEIVED_SHAPE: u16 = 0x84;
    pub const RECEIVED: u16 = 0x88;
    pub const GIVES_UP: u32 = 1 << 3;
}

impl<S: Slot> Pci<S> {
    /// Nothing more goes or comes: it has to stop writing in the memory before it is prepared again.
    pub(crate) fn stop_rings(&mut self, rings: &mut Rings) -> Result<(), Gone> {
        const RECEIVES: u32 = 1 << 0;
        const GIVES_UP: u32 = 0xF << 16;
        const IS_DEAF: u32 = 1 << 0;
        if !rings.shape.is_new {
            self.change(old::STARTS, 0, old::GIVES_UP)?;
            return self.change(old::RECEIVES, 0, IS_DEAF);
        }
        self.change(new::STARTS, 0, GIVES_UP)?;
        self.change(new::RECEIVES, RECEIVES, 0)
    }

    pub(crate) fn open_rings(&mut self, rings: &mut Rings) -> Result<(), Gone> {
        for at in (0..RECEIVED_DATA).step_by(4) {
            self.slot.set_word(at, 0);
        }
        for at in 0..RECEIVED_COUNT {
            self.offer_note(rings, at);
        }
        if let Some(clean) = Rings::new(rings.model) {
            *rings = clean;
        }
        rings.moved = self.now();
        let start = self.slot.address();
        let ring = |queue: usize| start + rings.note(queue, 0) as u32;
        let four = |one: u32| one * 0x0101_0101;
        let size = rings.shape.size as u32;
        if !rings.shape.is_new {
            /// How many of the beacons and of those that wait for who is asleep, which never have
            /// anything.
            const EMPTY: u32 = 8;
            let count = u32::from(SENT_COUNT);
            self.write(old::SHAPES, size | count << 8 | EMPTY << 16 | count << 24)?;
            self.write(old::USUAL, ring(1))?;
            self.write(old::FIRST, ring(0))?;
            let empty = start + EMPTY_NOTES as u32;
            self.write(old::FOR_THOSE_ASLEEP, empty)?;
            self.write(old::BEACONS, empty + EMPTY * size)?;
            let received = size | u32::from(RECEIVED_COUNT) << 8;
            self.change(old::RECEIVED_SHAPE, 0xFFFF, received)?;
            return self.write(old::RECEIVED, start + RECEIVED_NOTES as u32);
        }
        for queue in 0..QUEUES {
            self.write(new::FIRST_RING + 4 * queue as u16, ring(queue))?;
        }
        self.write(new::COUNTS, four(SENT_COUNT.into()))?;
        self.put(new::SIZES, 0x3F << 16, size / 4)?;
        let received = u32::from(RECEIVED_COUNT) | (size / 4) << 8;
        const WRITTEN_BACK: u32 = 4 << 16;
        self.change(new::RECEIVED_SHAPE, 0x7_3FFF, received | WRITTEN_BACK)?;
        self.write(new::RECEIVED, start + RECEIVED_NOTES as u32)?;
        self.put(new::TARGETS, 0xFF, 0b10_10_10_10)?;
        self.change(new::LOADS, 0, 0xF)?;
        self.change(new::RECEIVES, 0, 1 << 1)
    }

    /// Leaves a place for something to arrive.
    fn offer_note(&mut self, rings: &Rings, at: u16) {
        let note = rings.received_note(at);
        let data = RECEIVED_DATA + usize::from(at) * RECEIVED_EACH;
        let address = self.slot.address() + data as u32;
        self.slot.set_word(note + 4 * rings.shape.received, address);
        if rings.model == Model::Rt2460 {
            /// The most that it can leave there.
            const ROOM: u32 = 2432;
            self.slot.set_word(note + 8, ROOM);
        }
        self.slot.set_word(note, IS_ITS_OWN);
    }

    /// Finds out what became of what has been sent.
    fn collect(&mut self, rings: &mut Rings) -> Result<(), Gone> {
        const IS_NEW: u32 = 1 << 0;
        if !rings.shape.is_new {
            return self.collect_old(rings);
        }
        for _ in 0..SENT_COUNT {
            let news = self.read(new::NEWS)?;
            if news == !0 {
                return Err(Gone.into());
            }
            if news & IS_NEW == 0 {
                break;
            }
            let [queue, at] = [news >> 13 & 0b111, news >> 8 & 0x1F].map(|one| one as usize);
            let marks = rings.marks.get_mut(queue);
            let mark = marks.and_then(|own| own.get_mut(at)?.take());
            rings.say(mark, news >> 1 & 0b111 == 0, (news >> 4 & 0xF) as u8);
        }
        Ok(())
    }

    fn collect_old(&mut self, rings: &mut Rings) -> Result<(), Gone> {
        if self.read(old::WHO)? == !0 {
            return Err(Gone.into());
        }
        while rings.waiting > 0 {
            let at = (rings.next[0] + SENT_COUNT - rings.waiting) % SENT_COUNT;
            let note = rings.note(0, at);
            let first = self.slot.word(note);
            if first & IS_ITS_OWN != 0 {
                break;
            }
            let mark = rings.marks[0][usize::from(at)].take();
            // The first time, or after some more.
            let is_sent = first >> 2 & 0b111 <= 1;
            if first & IS_THERE != 0 {
                rings.say(mark, is_sent, (first >> 5 & 0b111) as u8);
            }
            self.slot.set_word(note, 0);
            rings.waiting -= 1;
        }
        Ok(())
    }

    /// Whether there is room, or there is soon.
    fn has_place(&mut self, rings: &mut Rings, note: usize) -> Result<bool, Gone> {
        const PATIENCE: u64 = 100;
        const TOO_LONG: u64 = 10_000;
        let start = self.now();
        loop {
            let now = self.now();
            self.collect(rings)?;
            if self.slot.word(note) & IS_ITS_OWN == 0 {
                rings.moved = now;
                return Ok(true);
            }
            if now.saturating_sub(rings.moved) >= TOO_LONG {
                return Err(Failure::Silent);
            }
            let waited = now.saturating_sub(start);
            if waited >= PATIENCE {
                return Ok(false);
            }
            self.rest(waited);
        }
    }

    /// `before` is the note, without what only is known here.
    pub(crate) fn send_note(
        &mut self,
        rings: &mut Rings,
        queue: u8,
        before: &[u8],
        frame: &[u8],
    ) -> Result<(), Gone> {
        const IS_ONE: u32 = 1 << 29;
        let mark = rings.mark.take();
        let queue = match rings.shape.is_new {
            true => usize::from(queue).min(QUEUES - 1),
            false => 0,
        };
        let at = rings.next[queue];
        let note = rings.note(queue, at);
        // No frame is so long: it would be a mistake of whoever writes it.
        if frame.len() > SENT_EACH || !self.has_place(rings, note)? {
            return Ok(());
        }
        let data = SENT_DATA + (queue * usize::from(SENT_COUNT) + usize::from(at)) * SENT_EACH;
        self.slot.store(data, frame);
        let mut words = [0; NOTE / 4];
        for (word, four) in words.iter_mut().zip(before.as_chunks().0) {
            *word = u32::from_le_bytes(*four);
        }
        words[rings.shape.sent] = self.slot.address() + data as u32;
        if rings.shape.is_new {
            words[1] |= IS_ONE;
            words[5] |= (queue as u32) << 13 | u32::from(at) << 8;
            words[11] = frame.len() as u32;
        }
        // The first one gives it to the chip, so it goes the last.
        let own = words.iter().enumerate().take(rings.shape.size / 4);
        for (which, word) in own.skip(1) {
            self.slot.set_word(note + 4 * which, *word);
        }
        self.slot.set_word(note, words[0] | IS_ITS_OWN | IS_THERE);
        rings.marks[queue][usize::from(at)] = mark;
        rings.next[queue] = (at + 1) % SENT_COUNT;
        if !rings.shape.is_new {
            const FIRST: u32 = 1 << 2;
            rings.waiting += 1;
            return self.change(old::STARTS, old::GIVES_UP, FIRST);
        }
        self.change(new::STARTS, 0, 1 << queue)
    }

    pub(crate) fn became_note(&mut self, rings: &mut Rings) -> Result<Option<Became>, Gone> {
        if rings.news.is_empty() {
            self.collect(rings)?;
        }
        Ok(rings.news.pop_front())
    }

    /// The next thing that has arrived, with the beginning of its note before.
    pub(crate) fn receive_note(&mut self, rings: &mut Rings) -> Result<Option<Vec<u8>>, Gone> {
        let at = rings.received;
        let note = rings.received_note(at);
        let first = self.slot.word(note);
        if first & IS_ITS_OWN != 0 {
            // Nothing in the memory says whether the card is still there.
            return match self.read(rings.who())? {
                value if value == !0 => Err(Gone.into()),
                _ => Ok(None),
            };
        }
        let size = match rings.model {
            // It could say more than there is.
            Model::Rt2460 => (first >> 16) as usize,
            _ => (first >> 16 & 0xFFF) as usize,
        };
        let size = size.min(RECEIVED_EACH);
        let mut packet = Vec::with_capacity(ABOUT + size);
        for which in 0..ABOUT / 4 {
            packet.extend(self.slot.word(note + 4 * which).to_le_bytes());
        }
        packet.resize(ABOUT + size, 0);
        let data = RECEIVED_DATA + usize::from(at) * RECEIVED_EACH;
        self.slot.load(data, &mut packet[ABOUT..]);
        self.offer_note(rings, at);
        rings.received = (at + 1) % RECEIVED_COUNT;
        Ok(Some(packet))
    }
}
