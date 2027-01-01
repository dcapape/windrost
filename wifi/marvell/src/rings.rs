//! How the computer and a card of PCI Express talk: three rings in the memory that they share, for what is
//! sent, what is received and the news, and a place for the order and another one for its answer.

use crate::card::{ALL_EVENTS, Card, WORKS, bell, register};
use crate::files::Program;
use crate::orders::{Came, Carrier};
use crate::pci::Slot;
use crate::{Failure, Result};
use alloc::vec;
use alloc::vec::Vec;
use wifi_card::Clock;

/// How many there are in the rings of the frames, and in that of the news.
const FRAMES: u16 = 32;
const NEWS: u16 = 8;
const FRAME_ENTRY: usize = 20;
const NEWS_ENTRY: usize = 12;

/// The sizes of the buffers. What is sent is never longer than what fits in a page.
const FRAME: usize = 4096;
const PIECE_OF_NEWS: usize = 2048;
const ANSWER: usize = 2312;

const PAGE: usize = 4096;
const SENT_RING: usize = 0;
const RECEIVED_RING: usize = 1024;
const NEWS_RING: usize = 2048;
const ORDER_AT: usize = PAGE;
const ANSWER_AT: usize = 2 * PAGE;
const SENT_AT: usize = 3 * PAGE;
const RECEIVED_AT: usize = SENT_AT + FRAMES as usize * FRAME;
const NEWS_AT: usize = RECEIVED_AT + FRAMES as usize * FRAME;
/// How much memory the card and the computer share.
pub const MEMORY: usize = NEWS_AT + NEWS as usize * PIECE_OF_NEWS;

/// What goes before everything: its size, with this, and what it is.
const FRONT: usize = 4;

mod kind {
    pub const FRAME: u16 = 0;
    pub const ORDER: u16 = 1;
    pub const NEWS: u16 = 3;
}

/// How far somebody has got in a ring. It counts two turns: that is how a full ring is told from an empty
/// one.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Place {
    count: u16,
    /// How many there are in the ring.
    size: u16,
}

impl Place {
    fn new(size: u16) -> Self {
        Self { count: 0, size }
    }

    fn index(self) -> usize {
        usize::from(self.count % self.size)
    }

    fn advance(&mut self) {
        self.count = (self.count + 1) % (2 * self.size);
    }

    /// As it is written: the number, and in the bit `turn` whether it is in the second turn.
    fn write(self, turn: u32) -> u32 {
        self.index() as u32 | u32::from(self.count / self.size) << turn
    }

    /// The same, for the one that gives the empty buffers: it is always one turn ahead.
    fn write_ahead(self, turn: u32) -> u32 {
        self.write(turn) ^ 1 << turn
    }

    /// What the card has written. `None` if there is no such place.
    fn read(value: u32, turn: u32, size: u16) -> Option<Self> {
        let index = (value & ((1 << turn) - 1)) as u16;
        let turns = (value >> turn & 1) as u16;
        (index < size).then(|| Self {
            count: index + turns * size,
            size,
        })
    }

    /// How far it is from another one that goes behind. `None` if it is more than the ring has.
    fn after(self, other: Self) -> Option<u16> {
        let turns = 2 * self.size;
        let ahead = (self.count + turns - other.count) % turns;
        (ahead <= self.size).then_some(ahead)
    }
}

/// In that of the news, the bit of the turn.
const NEWS_TURN: u32 = 7;

pub(crate) struct Rings<S> {
    pub card: Card<S>,
    sent: Place,
    /// The first one that the card has not finished with.
    unfinished: Place,
    received: Place,
    news: Place,
    is_asking: bool,
}

impl<S: Slot> Rings<S> {
    pub fn new(card: Card<S>) -> Self {
        Self {
            card,
            sent: Place::new(FRAMES),
            unfinished: Place::new(FRAMES),
            received: Place::new(FRAMES),
            news: Place::new(NEWS),
            is_asking: false,
        }
    }

    fn place(&self, at: usize) -> u32 {
        self.card.slot.address() + at as u32
    }

    /// Says that the computer is there, and what it wants to know.
    pub fn greet(&mut self) {
        self.card.write(register::OTHER_MASK, ALL_EVENTS);
        self.card.write(register::COMPUTER_IS_THERE, WORKS);
    }

    /// What the program says of itself: nothing if it is not there, and [`WORKS`] if it is.
    pub fn state(&mut self) -> Result<u32> {
        self.card.read(register::STATE)
    }

    /// Brings it its program. The loader of the chip says how much of the file it wants each time.
    pub fn bring(&mut self, program: &Program) -> Result<()> {
        const MOST: usize = 2312;
        const PIECE: usize = 256;
        const TRIES: u32 = 2;
        /// In milliseconds. It usually takes less than one.
        const PATIENCE: u64 = 100;
        const ONLY_WIFI: u32 = 0xFEDC_BABA;
        self.card.write(register::MASK, 0);
        // Its Bluetooth may be working already: then its part is not brought.
        let is_only_wifi = self.card.read(register::HAS_BEEN_RESET)? == ONLY_WIFI;
        let data = match is_only_wifi {
            true => &program.data[program.wifi..],
            false => program.data,
        };
        let mut buffer = vec![0; MOST.next_multiple_of(PIECE)];
        let (mut done, mut last, mut tries) = (0, 0, 0);
        while done + last < data.len() {
            let wanted = self.wait(PATIENCE, |card| {
                let wanted = card.read(register::SIZE)?;
                Ok((wanted != 0).then_some(wanted))
            })?;
            // It no longer wants anything: perhaps it already works.
            let Some(wanted) = wanted else {
                return Ok(());
            };
            let wanted = usize::try_from(wanted).unwrap_or(usize::MAX);
            if wanted > MOST {
                return Err(Failure::Nonsense);
            }
            if wanted & 1 != 0 {
                // The last piece has arrived damaged, and it is brought again as it was.
                tries += 1;
                if tries > TRIES || last == 0 {
                    return Err(Failure::Refused);
                }
            } else {
                done += last;
                tries = 0;
                last = wanted.min(data.len() - done);
            }
            let size = last.next_multiple_of(PIECE);
            buffer[..last].copy_from_slice(&data[done..done + last]);
            buffer[last..size].fill(0);
            self.card.slot.store(ORDER_AT, &buffer[..size]);
            self.ring_order(size as u32);
            let is_taken = self.wait(PATIENCE, |card| {
                let waiting = card.read(register::NOT_ATTENDED)?;
                Ok((waiting & bell::ORDER == 0).then_some(()))
            })?;
            if is_taken.is_none() {
                return Err(Failure::Silent);
            }
        }
        Ok(())
    }

    /// Looks until there is something, or until it has been long enough.
    fn wait<T>(
        &mut self,
        patience: u64,
        mut look: impl FnMut(&mut Card<S>) -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        let begun = self.now();
        loop {
            if let Some(found) = look(&mut self.card)? {
                return Ok(Some(found));
            }
            let waited = self.now().saturating_sub(begun);
            if waited >= patience {
                return Ok(None);
            }
            self.rest(waited);
        }
    }

    fn ring_order(&mut self, size: u32) {
        let order = self.place(ORDER_AT);
        self.card.write(register::ORDER, order);
        self.card.write(register::ORDER_HIGH, 0);
        self.card.write(register::SIZE, size);
        self.card.write(register::BELL, bell::ORDER);
    }

    /// Waits for the program to begin.
    pub fn wait_for_program(&mut self) -> Result<()> {
        const TRIES: u32 = 150;
        self.greet();
        for _ in 0..TRIES {
            if self.state()? == WORKS {
                return Ok(());
            }
            self.sleep(100);
        }
        Err(Failure::Silent)
    }

    /// One that was already working may be asleep. If it says nothing it may be that it was not, and that is
    /// known with the first order.
    pub fn wake(&mut self) -> Result<()> {
        for tries in 0..50 {
            self.card.write(register::STATE, WORKS);
            if self.card.read(register::EVENTS)? != 0 {
                break;
            }
            match tries {
                0..15 => self.sleep(1),
                _ => self.sleep(10),
            }
        }
        Ok(())
    }

    /// Leaves the rings empty and all their buffers for the card, which does not know them yet.
    pub fn prepare(&mut self) -> Result<()> {
        (self.sent, self.unfinished) = (Place::new(FRAMES), Place::new(FRAMES));
        (self.received, self.news) = (Place::new(FRAMES), Place::new(NEWS));
        self.is_asking = false;
        self.card.slot.store(0, &vec![0; PAGE]);
        for index in 0..FRAMES.into() {
            self.give_received(index);
        }
        for index in 0..NEWS.into() {
            self.give_news(index);
        }
        self.card.write(register::MASK, ALL_EVENTS);
        Ok(())
    }

    /// What the card has to know of the rings, which is the first thing that it is told.
    pub fn about(&self) -> Vec<u8> {
        let mut about = Vec::new();
        for (ring, count) in [
            (SENT_RING, FRAMES),
            (RECEIVED_RING, FRAMES),
            (NEWS_RING, NEWS),
        ] {
            for one in [self.place(ring), 0, count.into()] {
                about.extend(one.to_le_bytes());
            }
        }
        // There is no word to say that it is awake: only an older chip has it.
        about.extend([0; 8]);
        about
    }

    /// From here on what is received arrives.
    pub fn open(&mut self) {
        self.say_places();
    }

    /// Both places go in the same register.
    fn say_places(&mut self) {
        let places = self.card.model.places();
        let sent = self.sent.write(places.turn);
        let received = self.received.write_ahead(places.turn);
        self.card.write(places.own, sent << 16 | received);
    }

    /// How far the card has got: in what is sent, and in what is received.
    fn card_places(&mut self) -> Result<(Place, Place)> {
        let places = self.card.model.places();
        let value = self.card.read(places.card)?;
        let read = |value| Place::read(value, places.turn, FRAMES).ok_or(Failure::Nonsense);
        Ok((read(value >> 16)?, read(value & 0xFFFF)?))
    }

    fn give_received(&mut self, index: usize) {
        let buffer = RECEIVED_AT + index * FRAME;
        let entry = entry(self.place(buffer), FRAME as u16);
        self.card.slot.store(buffer, &[0; FRONT]);
        let at = RECEIVED_RING + index * FRAME_ENTRY;
        self.card.slot.store(at, &entry);
    }

    fn give_news(&mut self, index: usize) {
        let buffer = NEWS_AT + index * PIECE_OF_NEWS;
        let mut entry = [0; NEWS_ENTRY];
        entry[..4].copy_from_slice(&self.place(buffer).to_le_bytes());
        entry[8..10].copy_from_slice(&(PIECE_OF_NEWS as u16).to_le_bytes());
        self.card.slot.store(buffer, &[0; FRONT]);
        self.card.slot.store(NEWS_RING + index * NEWS_ENTRY, &entry);
    }

    /// What there is in a buffer of so many bytes, if it is of that kind.
    fn load(&mut self, at: usize, most: usize, wanted: u16) -> Option<Vec<u8>> {
        let front = self.card.slot.word(at);
        let size = (front & 0xFFFF) as usize;
        if !(FRONT + 1..=most).contains(&size) || front >> 16 != u32::from(wanted) {
            return None;
        }
        let mut data = vec![0; size - FRONT];
        self.card.slot.load(at + FRONT, &mut data);
        Some(data)
    }

    fn look_at_received(&mut self, room: usize, came: &mut Vec<Came>) -> Result<bool> {
        let mut count = 0;
        while count < room {
            let (_, card) = self.card_places()?;
            let ready = card.after(self.received).ok_or(Failure::Nonsense)?;
            let ready = usize::from(ready).min(room - count);
            if ready == 0 {
                break;
            }
            for _ in 0..ready {
                let index = self.received.index();
                let at = RECEIVED_AT + index * FRAME;
                came.extend(self.load(at, FRAME, kind::FRAME).map(Came::Frame));
                self.give_received(index);
                self.received.advance();
            }
            self.say_places();
            count += ready;
        }
        Ok(count > 0)
    }

    fn look_at_news(&mut self, came: &mut Vec<Came>) -> Result<bool> {
        /// So that a card that has gone mad does not keep the computer here.
        const MOST: usize = 64;
        let mut count = 0;
        while count < MOST {
            let card = self.card.read(register::NEWS_CARD)?;
            let card = Place::read(card & 0x8F, NEWS_TURN, NEWS).ok_or(Failure::Nonsense)?;
            if card.after(self.news).ok_or(Failure::Nonsense)? == 0 {
                break;
            }
            let index = self.news.index();
            let at = NEWS_AT + index * PIECE_OF_NEWS;
            came.extend(self.load(at, PIECE_OF_NEWS, kind::NEWS).map(Came::News));
            self.give_news(index);
            self.news.advance();
            let place = self.news.write_ahead(NEWS_TURN);
            self.card.write(register::NEWS_OWN, place);
            count += 1;
        }
        if count > 0 {
            self.card.write(register::BELL, bell::NEWS_ARE_READ);
        }
        Ok(count > 0)
    }

    fn look_at_answer(&mut self, came: &mut Vec<Came>) -> Result<()> {
        self.is_asking = false;
        // So that it cannot write there again.
        self.card.write(register::ANSWER, 0);
        self.card.write(register::ANSWER_HIGH, 0);
        let answer = self.load(ANSWER_AT, ANSWER, kind::ORDER);
        came.push(Came::Answer(answer.ok_or(Failure::Nonsense)?));
        Ok(())
    }

    /// The computer goes: the card does not touch its memory any more.
    pub fn close(&mut self) {
        self.card.write(register::COMPUTER_IS_THERE, 0);
        self.card.write(register::MASK, 0);
        self.card.allow(false);
    }
}

/// One of the rings of frames. Each frame goes in only one buffer, which is the first and the last one.
fn entry(address: u32, size: u16) -> [u8; FRAME_ENTRY] {
    const IS_WHOLE: u8 = 0b11;
    let mut entry = [0; FRAME_ENTRY];
    entry[0] = IS_WHOLE;
    entry[4..6].copy_from_slice(&size.to_le_bytes());
    entry[6..8].copy_from_slice(&size.to_le_bytes());
    entry[8..12].copy_from_slice(&address.to_le_bytes());
    entry
}

fn front(size: usize, kind: u16) -> [u8; FRONT] {
    let [a, b] = ((FRONT + size) as u16).to_le_bytes();
    let [c, d] = kind.to_le_bytes();
    [a, b, c, d]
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

    fn order(&mut self, order: &[u8]) -> Result<()> {
        let slot = &mut self.card.slot;
        slot.store(ORDER_AT, &front(order.len(), kind::ORDER));
        slot.store(ORDER_AT + FRONT, order);
        slot.set_word(ANSWER_AT, 0);
        let answer = self.place(ANSWER_AT);
        self.card.write(register::ANSWER, answer);
        self.card.write(register::ANSWER_HIGH, 0);
        self.is_asking = true;
        self.ring_order((FRONT + order.len()) as u32);
        Ok(())
    }

    fn send(&mut self, frame: &[u8]) -> Result<bool> {
        let size = FRONT + frame.len();
        if size > FRAME {
            // It is not going to fit later either.
            return Ok(true);
        }
        let waiting = self.sent.after(self.unfinished);
        if waiting.ok_or(Failure::Nonsense)? >= FRAMES {
            self.card.write(register::BELL, bell::FRAMES);
            return Ok(false);
        }
        let index = self.sent.index();
        let buffer = SENT_AT + index * FRAME;
        let entry = entry(self.place(buffer), size as u16);
        let slot = &mut self.card.slot;
        slot.store(buffer, &front(frame.len(), kind::FRAME));
        slot.store(buffer + FRONT, frame);
        slot.store(SENT_RING + index * FRAME_ENTRY, &entry);
        self.sent.advance();
        self.say_places();
        // The program of some dies if nothing is read before calling it, when the connection can sleep.
        self.card.read(0)?;
        self.card.write(register::BELL, bell::FRAMES);
        Ok(true)
    }

    fn look(&mut self, room: usize, came: &mut Vec<Came>) -> Result<bool> {
        const ANSWERED: u32 = 1 << 2;
        let events = self.card.read(register::EVENTS)?;
        if events != 0 {
            // They are cleared with zeros, and only those that have been seen.
            self.card.write(register::EVENTS, !events);
        }
        let is_answered = events & ANSWERED != 0 && self.is_asking;
        if is_answered {
            self.look_at_answer(came)?;
        }
        // The events are only a hint: the places are what is believed.
        let has_news = self.look_at_news(came)?;
        let has_frames = self.look_at_received(room, came)?;
        let (sent, _) = self.card_places()?;
        // It cannot have finished with more than it has been given.
        let left = self.sent.after(sent).ok_or(Failure::Nonsense)?;
        let before = self.sent.after(self.unfinished);
        if before.is_none_or(|before| left > before) {
            return Err(Failure::Nonsense);
        }
        self.unfinished = sent;
        Ok(is_answered || has_news || has_frames)
    }

    fn check(&mut self) -> Result<()> {
        match self.state()? {
            WORKS => Ok(()),
            _ => Err(Failure::Fallen),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        let mut one = Place::new(8);
        let start = one;
        assert_eq!((one.write(7), one.write_ahead(7)), (0, 0x80));
        assert_eq!(one.after(start), Some(0));
        for count in 1..=8 {
            one.advance();
            assert_eq!(one.after(start), Some(count));
        }
        assert_eq!((one.write(7), one.write_ahead(7)), (0x80, 0));
        assert_eq!(Place::read(0x80, 7, 8), Some(one));
        one.advance();
        assert_eq!(one.after(start), None);
        for _ in 9..16 {
            one.advance();
        }
        assert_eq!(one, start);
        for value in 0..=0xFFFF {
            let read = Place::read(value, 10, 32);
            assert_eq!(read.is_some(), value & 0x3FF < 32);
        }
    }
}
