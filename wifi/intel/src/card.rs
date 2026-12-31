//! The card in its slot. Its registers are in the memory of the computer, and what goes and comes is
//! in memory that both share: it goes around in rings, and each place of them says where something is.
//!
//! It never interrupts: whoever uses it looks now and then.

use crate::{Failure, Gone, Kind, Result, Slot, find};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi_card::air::header;

pub mod register {
    pub const HOW: u32 = 0x000;
    pub const INTERRUPTS_TOGETHER: u32 = 0x004;
    pub const HAPPENED: u32 = 0x008;
    pub const INTERRUPTS: u32 = 0x00C;
    pub const HAPPENED_IN_RINGS: u32 = 0x010;
    pub const RESET: u32 = 0x020;
    pub const STATE: u32 = 0x024;
    pub const REVISION: u32 = 0x028;
    pub const LINK: u32 = 0x03C;
    pub const TABLE: u32 = 0x040;
    pub const NOT_BLOCKED: u32 = 0x05C;
    pub const COMPUTER: u32 = 0x088;
    pub const RADIO: u32 = 0x09C;
    pub const SHADOWS: u32 = 0x0A8;
    pub const LATENCY: u32 = 0x0D4;
    pub const LATENCY_SAID: u32 = 0x0DC;
    pub const LINK_MORE: u32 = 0x100;
    /// Where the new family looks for its table and its loader, and how long the loader is.
    pub const NEW_TABLE: u32 = 0x118;
    pub const LOADER: u32 = 0x120;
    pub const LOADER_SIZE: u32 = 0x128;
    pub const THRESHOLD: u32 = 0x240;
    pub const LINK_POWER: u32 = 0x250;
    /// Its address, which is in two places: the first one is what is used if the other says nothing.
    pub const OWN_ADDRESS: u32 = 0x380;
    pub const GIVEN_ADDRESS: u32 = 0x388;

    /// Its memory: where to read, and what is read, which goes on to the next one.
    pub const MEMORY_AT: u32 = 0x40C;
    pub const MEMORY: u32 = 0x41C;
    /// The registers that are further inside.
    pub const WRITE_AT: u32 = 0x444;
    pub const READ_AT: u32 = 0x448;
    pub const WRITTEN: u32 = 0x44C;
    pub const READ: u32 = 0x450;
    pub const SENT: u32 = 0x460;
    pub const OFFERED: u32 = 0x1C80;
    /// What has happened, as it is said to a computer that is called in another way.
    pub const HAPPENED_APART: u32 = 0x2808;
}

/// The bits of [`register::STATE`].
pub mod state {
    pub const CLOCK_WORKS: u32 = 1 << 0;
    pub const IS_STARTED: u32 = 1 << 2;
    pub const STAYS_AWAKE: u32 = 1 << 3;
    pub const FALLS_ASLEEP: u32 = 1 << 4;
    pub const IS_SWITCHED_ON: u32 = 1 << 27;
}

/// Those of [`register::HAPPENED`].
pub mod happened {
    pub const LOADED: u32 = 1 << 0;
    pub const SWITCH: u32 = 1 << 7;
    /// A piece of the program of an older card is already inside it.
    pub const MOVED: u32 = 1 << 27;
    pub const PROGRAM_FAILED: u32 = 1 << 25;
    pub const FAILED: u32 = 1 << 29;
}

/// How much there is of registers, except in the oldest ones.
pub const REGISTERS: u64 = 0x3000;
/// How much memory is shared, in a row, and what its address has to be a multiple of.
pub const MEMORY: usize = 0x47_0000;
pub const ALIGNMENT: usize = 4096;

/// Where each thing is in the shared memory.
pub mod place {
    /// What the card reads first, which says where the rest is.
    pub const TABLE: usize = 0;
    /// What the card of the new family writes about itself, which nobody reads.
    pub const ABOUT: usize = 0x1000;
    pub const TURN: usize = 0x2000;
    pub const SIZES: usize = 0x2800;
    /// There is only one order at a time.
    pub const ORDER: usize = 0x3000;
    pub const OFFERED: usize = 0x4000;
    /// Where the table of the new family says that the rest is.
    pub const MORE: usize = 0x6000;
    pub const ARRIVED: usize = 0x8000;
    pub const ORDERS: usize = 0x1_0000;
    /// The notes of the older cards are half as long, and what comes after them is only for those: how
    /// much there is in each place of each queue, and the notes of the queues that are not used.
    pub const OLD_SIZES: usize = 0x1_8000;
    pub const FRAMES: usize = 0x2_0000;
    pub const NO_NOTES: usize = 0x2_8000;
    pub const FRAME: usize = 0x3_0000;
    pub const PIECE: usize = 0xB_0000;
    pub const PROGRAM: usize = 0x2B_0000;
}

/// How many places the rings have: that of the orders and that of the frames, and that of what
/// arrives.
pub const SENDS: u32 = 256;
pub const ARRIVES: u32 = 512;
/// How long each place of the ring of what has arrived is, at most, and how much there is for the
/// sizes of the frames.
const LONGEST_ARRIVED: usize = 32;
const SIZES: usize = 2048;
const NOTE: usize = 256;
const LONGEST_ORDER: usize = 4096;
const LONGEST_FRAME: usize = 2048;
const PIECE: usize = 4096;
/// The first part of what is sent always goes apart, and is as long as this.
pub const FIRST: usize = 20;
/// What says what an order is.
const ORDER_HEADER: usize = 8;

/// What the older ones are told that there is where an order is, and where there is nothing left.
const OLD_ORDER_SIZE: u16 = 2;
const NOTHING_LEFT: u16 = 1;

/// A register that does not exist reads like this, and so does any of them if there is nobody there.
const NOTHING: u32 = !0;
/// What the card leaves after the last thing of each piece.
const NO_MORE: u32 = 0x5555_0000;

/// Something that the program of the card says.
#[derive(Clone, PartialEq, Debug)]
pub struct Packet {
    pub group: u8,
    pub code: u8,
    /// Which of the orders it answers.
    answers: Option<u8>,
    has_failed: bool,
    /// In which place of its queue what it speaks about was.
    pub place: u8,
    pub data: Vec<u8>,
}

impl Packet {
    /// The first group has two numbers.
    pub fn is(&self, group: u8, code: u8) -> bool {
        self.group.max(1) == group.max(1) && self.code == code
    }
}

pub struct Card<S> {
    pub slot: S,
    pub kind: Kind,
    /// The bus wants to know how long each thing may wait.
    pub has_latency: bool,
    pub heard: VecDeque<Packet>,
    ordered: u32,
    arrived: u32,
    /// The next piece is the rest of something that did not fit in the one before.
    is_cut: bool,
    /// Where nothing else is in the shared memory, once its program is there.
    pub free: usize,
    /// The queue of the frames, while there is one, up to which one they have been handed over and up
    /// to which one it has finished with them.
    queue: Option<u16>,
    sent: u32,
    done: u32,
    /// When there was last room for one.
    had_room: u64,
    /// Where its two processors write why they have failed, and what they have written.
    pub faults_at: [u32; 2],
    pub faults: Option<[u32; 2]>,
}

impl<S: Slot> Card<S> {
    pub fn new(slot: S, product: u16, has_latency: bool) -> Self {
        const INTEL: u16 = 0x8086;
        Self {
            slot,
            kind: find(INTEL, product).unwrap_or_default(),
            has_latency,
            heard: VecDeque::new(),
            ordered: 0,
            arrived: 0,
            is_cut: false,
            free: place::PROGRAM,
            queue: None,
            sent: 0,
            done: 0,
            had_room: 0,
            faults_at: [0; 2],
            faults: None,
        }
    }

    pub fn change(&mut self, register: u32, cleared: u32, set: u32) {
        let value = self.slot.read(register);
        self.slot.write(register, value & !cleared | set);
    }

    /// Waits until some bits of a register are as they should be.
    pub fn until(&mut self, register: u32, mask: u32, expected: u32, patience: u64) -> Result<()> {
        self.wait(patience, |card| {
            let value = card.slot.read(register);
            // Those that are waited for never have all of them at once.
            match value {
                NOTHING => Err(Gone.into()),
                _ => Ok((value & mask == expected).then_some(())),
            }
        })
    }

    /// Asks until there is something.
    pub fn wait<T>(
        &mut self,
        patience: u64,
        mut ask: impl FnMut(&mut Self) -> Result<Option<T>>,
    ) -> Result<T> {
        let start = self.slot.now();
        loop {
            // It is asked once more after the time is over: this may have been left aside.
            let waited = self.slot.now().saturating_sub(start);
            if let Some(found) = ask(self)? {
                return Ok(found);
            }
            if waited >= patience {
                return Err(Failure::Silent);
            }
            self.slot.rest(waited);
        }
    }

    /// Does something with the inside of the card, which meanwhile does not sleep.
    pub fn awake<T>(&mut self, work: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.change(register::STATE, 0, state::STAYS_AWAKE);
        if !self.is_early() {
            // It takes a moment to stop saying what it said before.
            self.slot.rest(0);
        }
        let mask = state::CLOCK_WORKS | state::FALLS_ASLEEP;
        let result = match self.until(register::STATE, mask, state::CLOCK_WORKS, 150) {
            Ok(()) => work(self),
            Err(failure) => Err(failure),
        };
        self.change(register::STATE, state::STAYS_AWAKE, 0);
        result
    }

    /// A register from further inside.
    pub fn read_inside(&mut self, register: u32) -> u32 {
        self.slot.write(register::READ_AT, self.inside(register));
        self.slot.read(register::READ)
    }

    pub fn write_inside(&mut self, register: u32, value: u32) {
        self.slot.write(register::WRITE_AT, self.inside(register));
        self.slot.write(register::WRITTEN, value);
    }

    fn inside(&self, register: u32) -> u32 {
        const WHOLE: u32 = 0b11 << 24;
        let mask = if self.kind.is_new {
            0xFF_FFFF
        } else {
            0xF_FFFF
        };
        register & mask | WHOLE
    }

    pub fn address(&self, place: usize) -> u32 {
        self.slot.address() + place as u32
    }

    /// Leaves the rings as new. The card has to be still.
    pub fn clear_rings(&mut self) {
        for at in 0..self.arrives() {
            self.offer(at, at);
        }
        let ring = [0; ARRIVES as usize * LONGEST_ARRIVED];
        self.slot.store(place::ARRIVED, &ring);
        self.slot.store(place::TURN, &[0; 16]);
        for ring in [place::ORDERS, place::FRAMES] {
            for at in 0..SENDS as usize {
                self.slot.store(ring + at * NOTE, &[0; NOTE]);
            }
        }
        (self.ordered, self.arrived, self.is_cut) = (0, 0, false);
        self.heard.clear();
        self.close_queue();
    }

    /// Leaves one of the pieces for something to arrive.
    fn offer(&mut self, at: u32, piece: u32) {
        let own = place::PIECE + piece as usize * PIECE;
        self.slot.set_word(own, NO_MORE);
        // It says by its number which one it has used.
        let (address, number) = (self.address(own), piece + 1);
        if self.uses_pieces_in_order() {
            let note = place::OFFERED + at as usize * 4;
            self.slot.set_word(note, address >> 8);
        } else if self.kind.is_new {
            let note = place::OFFERED + at as usize * 16;
            for (which, word) in [number, 0, address, 0].into_iter().enumerate() {
                self.slot.set_word(note + which * 4, word);
            }
        } else {
            let note = place::OFFERED + at as usize * 8;
            self.slot.set_word(note, address | number);
            self.slot.set_word(note + 4, 0);
        }
    }

    /// Its program has just begun: it can already use the pieces.
    pub fn open_rings(&mut self) {
        /// It takes them eight at a time.
        const FIRST_ONES: u32 = 8;
        self.slot.write(register::OFFERED, FIRST_ONES);
    }

    /// Takes apart the next piece that has arrived. False if there is none.
    fn collect(&mut self) -> Result<bool> {
        const COUNT: u32 = 0xFFF;
        let arrives = self.arrives();
        let turn = (self.slot.word(place::TURN) & COUNT) % arrives;
        let at = self.arrived;
        if turn == at {
            return Ok(false);
        }
        // What does not fit in a piece goes on in the next one, and nothing that is used here is so
        // long.
        const GOES_ON: u32 = 1 << 16;
        let (number, goes_on) = if self.uses_pieces_in_order() {
            (at + 1, false)
        } else if self.kind.is_new {
            let note = place::ARRIVED + at as usize * LONGEST_ARRIVED + 4;
            let about = self.slot.word(note);
            (about & 0xFFFF, about & GOES_ON != 0)
        } else {
            let note = place::ARRIVED + at as usize * 4;
            (self.slot.word(note) & COUNT, false)
        };
        let piece = number.wrapping_sub(1);
        if piece >= arrives {
            return Err(Failure::Nonsense);
        }
        let was_cut = core::mem::replace(&mut self.is_cut, goes_on);
        if !was_cut && !goes_on {
            self.take_apart(place::PIECE + piece as usize * PIECE);
        }
        self.offer(at, piece);
        self.arrived = (at + 1) % arrives;
        let offered = self.offered();
        self.slot.write(offered, at & !7);
        Ok(true)
    }

    fn take_apart(&mut self, piece: usize) {
        const SIZE: u32 = 0x3FFF;
        const HEADER: usize = 4;
        const EACH: usize = 64;
        const HAS_FAILED: u8 = 0x40;
        const IS_NEWS: u8 = 0x80;
        const ORDERS: u8 = 0;
        let mut at = 0;
        while at + 4 + HEADER <= PIECE {
            let about = self.slot.word(piece + at);
            let size = (about & SIZE) as usize;
            if about == NO_MORE || size < HEADER || at + 4 + size > PIECE {
                break;
            }
            let what = self.slot.word(piece + at + 4);
            let [code, group, number, queue] = what.to_le_bytes();
            if code == 0 && number == 0 && queue & !IS_NEWS == 0 {
                break;
            }
            let mut data = alloc::vec![0; size - HEADER];
            self.slot.load(piece + at + 4 + HEADER, &mut data);
            // What was here is not to be read again if the next time less arrives.
            self.slot.set_word(piece + at, NO_MORE);
            at += (4 + size).next_multiple_of(EACH);
            let packet = Packet {
                group: group & !(HAS_FAILED | IS_NEWS),
                code,
                answers: (queue == ORDERS).then_some(number),
                has_failed: group & HAS_FAILED != 0,
                place: number,
                data,
            };
            match self.queue {
                Some(own) if packet.is(1, code::SEND) => {
                    if queue == own as u8 {
                        self.release(&packet.data);
                        // With this the computer chooses the speeds of the older ones.
                        if self.kind.old.is_some() {
                            self.heard.push_back(packet);
                        }
                    }
                }
                _ => self.heard.push_back(packet),
            }
            // The new family never puts anything else in the same piece.
            if self.kind.is_new {
                break;
            }
        }
    }

    /// What has happened, besides what arrives. It is only said once.
    pub fn check(&mut self) -> Result<u32> {
        use happened::{FAILED, PROGRAM_FAILED, SWITCH};
        let happened = self.slot.read(register::HAPPENED);
        if happened == NOTHING {
            return Err(Gone.into());
        }
        if happened & (PROGRAM_FAILED | FAILED) != 0 {
            self.faults = self.read_faults();
            return Err(Failure::Fallen);
        }
        if happened != 0 {
            self.slot.write(register::HAPPENED, happened);
        }
        if happened & SWITCH != 0 {
            self.check_switch()?;
        }
        Ok(happened)
    }

    pub fn check_switch(&mut self) -> Result<()> {
        match self.slot.read(register::STATE) & state::IS_SWITCHED_ON {
            0 => Err(Failure::SwitchedOff),
            _ => Ok(()),
        }
    }

    /// Why each processor says that it has failed.
    fn read_faults(&mut self) -> Option<[u32; 2]> {
        /// Before this there is nothing of its memory.
        const START: u32 = 0x40_0000;
        let places = self.faults_at;
        let read = self.awake(|card| {
            Ok(places.map(|at| {
                if at < START {
                    return 0;
                }
                // The first number says whether there is anything.
                card.slot.write(register::MEMORY_AT, at);
                let has_any = card.slot.read(register::MEMORY) != 0;
                let fault = card.slot.read(register::MEMORY);
                if has_any { fault } else { 0 }
            }))
        });
        read.ok()
    }

    /// The next thing that has arrived.
    pub fn next(&mut self) -> Result<Option<Packet>> {
        loop {
            if let Some(packet) = self.heard.pop_front() {
                return Ok(Some(packet));
            }
            if !self.collect()? {
                self.check()?;
                return Ok(None);
            }
        }
    }

    /// Waits for something that it says on its own.
    pub fn listen(&mut self, group: u8, code: u8, patience: u64) -> Result<Vec<u8>> {
        self.wait_for(patience, |packet| packet.is(group, code))
            .map(|packet| packet.data)
    }

    fn wait_for(&mut self, patience: u64, is_it: impl Fn(&Packet) -> bool) -> Result<Packet> {
        self.wait(patience, |card| {
            loop {
                if let Some(at) = card.heard.iter().position(&is_it) {
                    return Ok(card.heard.remove(at));
                }
                if !card.collect()? {
                    card.check()?;
                    return Ok(None);
                }
            }
        })
    }

    /// After how many the count of what is sent starts again. The new family counts on, although its
    /// rings are as long as those of the other one.
    fn lap(&self) -> u32 {
        if self.kind.is_new { 1 << 16 } else { SENDS }
    }

    /// Tells it to do something, and returns what it answers.
    pub fn order(&mut self, group: u8, code: u8, data: &[u8]) -> Result<Vec<u8>> {
        // The first families fall asleep even with an order pending.
        match self.is_early() {
            true => self.awake(|card| card.order_awake(group, code, data)),
            false => self.order_awake(group, code, data),
        }
    }

    fn order_awake(&mut self, group: u8, code: u8, data: &[u8]) -> Result<Vec<u8>> {
        const PATIENCE: u64 = 2000;
        const QUEUE: u8 = 0;
        // Its program no longer wants the number that the first group had.
        let group = group.max(1);
        let size = ORDER_HEADER + data.len();
        if size > LONGEST_ORDER {
            return Err(Failure::Nonsense);
        }
        let at = self.ordered % SENDS;
        let [low, high] = (data.len() as u16).to_le_bytes();
        let header = [code, group, at as u8, QUEUE, low, high, 0, 0];
        self.slot.store(place::ORDER, &header);
        self.slot.store(place::ORDER + ORDER_HEADER, data);
        self.write_note(place::ORDERS, at, place::ORDER, &[size]);
        if self.kind.old.is_some() {
            self.set_old_size(QUEUE, at, OLD_ORDER_SIZE);
        }
        self.ordered = (self.ordered + 1) % self.lap();
        self.say_sent(QUEUE.into(), self.ordered);
        let answer = self.wait_for(PATIENCE, |packet| {
            packet.answers == Some(at as u8)
                && (packet.is(group, code) || packet.is(1, code::ERROR))
        })?;
        // It does not want it, or does not know what it is.
        if answer.has_failed || !answer.is(group, code) {
            return Err(Failure::Nonsense);
        }
        Ok(answer.data)
    }

    /// Writes where something that is sent is: its first bytes, which go apart, and the rest, in pieces
    /// of those sizes one after another.
    fn write_note(&mut self, ring: usize, at: u32, own: usize, sizes: &[usize]) {
        if self.kind.old.is_some() {
            return self.write_old_note(ring, at, own, sizes);
        }
        let mut note = Vec::with_capacity(NOTE);
        note.extend([0, 0]);
        let (mut from, mut count) = (own, 0_u16);
        let mut add = |size: usize| {
            if size > 0 {
                note.extend((size as u16).to_le_bytes());
                note.extend(u64::from(self.slot.address() + from as u32).to_le_bytes());
                from += size;
                count += 1;
            }
        };
        let (first, rest) = sizes.split_first().expect("there is always one");
        add((*first).min(FIRST));
        add(first.saturating_sub(FIRST));
        for &size in rest {
            add(size);
        }
        note[..2].copy_from_slice(&count.to_le_bytes());
        self.slot.store(ring + at as usize * NOTE, &note);
    }

    /// Something else has been left in that queue, up to there.
    fn say_sent(&mut self, queue: u16, up_to: u32) {
        let shift = if self.kind.old.is_some() { 8 } else { 16 };
        let which = u32::from(queue) << shift | up_to;
        self.slot.write(register::SENT, which);
    }

    /// From now on the frames go through this queue, which starts there.
    pub fn open_queue(&mut self, queue: u16, start: u16) {
        let start = u32::from(start) % self.lap();
        self.queue = Some(queue);
        (self.sent, self.done) = (start, start);
        self.had_room = self.slot.now();
    }

    pub fn close_queue(&mut self) {
        self.queue = None;
        self.slot.store(place::SIZES, &[0; SIZES]);
    }

    /// It says up to where it has finished, whether they have arrived or not.
    fn release(&mut self, answer: &[u8]) {
        let at = if self.kind.old.is_some() { 40 } else { 44 };
        let Some(up_to) = answer.get(at..at + 4) else {
            return;
        };
        let lap = self.lap();
        let up_to = u32::from_le_bytes([up_to[0], up_to[1], up_to[2], up_to[3]]) % lap;
        let from = |at: u32| (at + lap - self.done) % lap;
        if from(up_to) > from(self.sent) {
            return;
        }
        while self.done != up_to {
            match (self.kind.old, self.queue) {
                (Some(_), Some(queue)) => self.set_old_size(queue as u8, self.done, NOTHING_LEFT),
                _ => self.set_size(self.done, 0),
            }
            self.done = (self.done + 1) % lap;
        }
    }

    fn set_size(&mut self, at: u32, size: u16) {
        let place = place::SIZES + (at % SENDS) as usize * 2;
        self.slot.store(place, &size.to_le_bytes());
    }

    /// Waits until it has finished with everything that had been handed over.
    pub fn finish_sending(&mut self) -> Result<()> {
        const PATIENCE: u64 = 2000;
        self.wait(PATIENCE, |card| {
            loop {
                if card.sent == card.done {
                    return Ok(Some(()));
                }
                if !card.collect()? {
                    card.check()?;
                    return Ok(None);
                }
            }
        })
    }

    /// Waits until there is room for a frame. If there is none for a while, that frame is lost, as so
    /// many are in the air; but if it is always so, the card has stopped sending.
    fn make_room(&mut self) -> Result<bool> {
        const PATIENCE: u64 = 100;
        const TOO_LONG: u64 = 10_000;
        /// A full ring would be like an empty one.
        const MOST: u32 = SENDS - 32;
        let lap = self.lap();
        let result = self.wait(PATIENCE, |card| {
            loop {
                if (card.sent + lap - card.done) % lap < MOST {
                    return Ok(Some(()));
                }
                if !card.collect()? {
                    card.check()?;
                    return Ok(None);
                }
            }
        });
        let now = self.slot.now();
        match result {
            Ok(()) => {
                self.had_room = now;
                Ok(true)
            }
            Err(Failure::Silent) if now.saturating_sub(self.had_room) < TOO_LONG => Ok(false),
            Err(failure) => Err(failure),
        }
    }

    /// Sends a frame, with what is said of it. Returns in which place of the queue it is, if it has not
    /// been lost.
    pub fn send(&mut self, about: &[u8], frame: &[u8]) -> Result<Option<u8>> {
        const HEADER: usize = 4;
        let before = HEADER + about.len();
        let (Some(queue), Some(header)) = (self.queue, header(frame)) else {
            return Ok(None);
        };
        let Some((header, body)) = frame.split_at_checked(header) else {
            return Ok(None);
        };
        // What follows starts at a multiple of four.
        let filled = header.len().next_multiple_of(4);
        // No frame is so long: it would be a mistake of whoever writes it.
        if before + filled + body.len() > LONGEST_FRAME || !self.make_room()? {
            return Ok(None);
        }
        let at = self.sent % SENDS;
        let own = place::FRAME + at as usize * LONGEST_FRAME;
        self.slot
            .store(own, &[code::SEND, 0, at as u8, queue as u8]);
        self.slot.store(own + HEADER, about);
        self.slot.store(own + before, header);
        let filling = &[0; 4][..filled - header.len()];
        self.slot.store(own + before + header.len(), filling);
        self.slot.store(own + before + filled, body);
        let sizes = [before + filled, body.len()];
        self.write_note(place::FRAMES, at, own, &sizes);
        if self.kind.old.is_some() {
            self.finish_old_frame(queue as u8, at, own + HEADER, about);
        } else {
            self.say_size(at, frame.len(), 2 + usize::from(!body.is_empty()));
        }
        self.sent = (self.sent + 1) % self.lap();
        self.say_sent(queue, self.sent);
        Ok(Some(at as u8))
    }

    /// How long the frame that is in that place is, and in how many parts it goes.
    fn say_size(&mut self, at: u32, size: usize, parts: usize) {
        // It reads the note in blocks, and wants to know how many there are besides the first one.
        const BLOCK: usize = 64;
        let blocks = (2 + 10 * parts).div_ceil(BLOCK) - 1;
        // The new family counts bytes, and the other one groups of four.
        let size = match self.kind.is_new {
            true => size | blocks << 14,
            false => size.div_ceil(4) | blocks << 12,
        };
        self.set_size(at, size as u16);
    }
}

mod code {
    /// It does not know what the order is.
    pub const ERROR: u8 = 0x02;
    pub const SEND: u8 = 0x1C;
}
