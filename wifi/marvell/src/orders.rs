//! What the chip is told and what it answers, whatever the way. It only attends to one order at a time, so
//! they wait here for their turn.

use crate::{Failure, Result};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi::Mac;
use wifi_card::Clock;

/// What comes from the chip, without what each way puts in front of it.
pub(crate) enum Came {
    /// The answer to an order, from its header on.
    Answer(Vec<u8>),
    /// Something that has happened, from its number on.
    News(Vec<u8>),
    /// A frame, from its header on.
    Frame(Vec<u8>),
}

/// The way there is to the chip.
pub(crate) trait Carrier: Clock {
    type Error;
    /// Gives it an order, with its header. The previous one has been answered.
    fn order(&mut self, order: &[u8]) -> Result<(), Self::Error>;
    /// Gives it something to be sent, with its header. False if there is no room.
    fn send(&mut self, frame: &[u8]) -> Result<bool, Self::Error>;
    /// Looks at what has come, and says whether there was anything. Of frames, up to `room`.
    fn look(&mut self, room: usize, came: &mut Vec<Came>) -> Result<bool, Self::Error>;
    /// Fails if the program says that it is no longer working.
    fn check(&mut self) -> Result<(), Self::Error>;
}

pub(crate) mod number {
    pub const WHO: u16 = 0x03;
    pub const SEARCH: u16 = 0x06;
    pub const ENTER: u16 = 0x12;
    pub const SETTING: u16 = 0x16;
    pub const LEAVE: u16 = 0x24;
    pub const SWITCHES: u16 = 0x28;
    pub const KEY: u16 = 0x5E;
    pub const QUEUES: u16 = 0x71;
    pub const SIGNAL: u16 = 0xA4;
    pub const START: u16 = 0xA9;
    pub const STOP: u16 = 0xAA;
    pub const FASTER: u16 = 0xCD;
    pub const ASK_ROW: u16 = 0xCE;
    pub const ANSWER_ROW: u16 = 0xCF;
    pub const END_ROW: u16 = 0xD0;
    pub const LONGEST: u16 = 0xD9;
    pub const SEVERAL: u16 = 0xDF;
    pub const SAVING: u16 = 0xE4;
    pub const RINGS: u16 = 0xFA;
    pub const LONG_SEARCH: u16 = 0x107;
    pub const GIVE_FRAMES: u16 = 0x10C;
    pub const STAY: u16 = 0x10D;
    pub const CHANNELS: u16 = 0x242;
}

/// What is done with what an order is about.
pub(crate) mod action {
    pub const READ: u16 = 0;
    pub const SET: u16 = 1;
}

/// What has happened.
pub(crate) mod news {
    pub const LOST: u16 = 0x03;
    pub const PUT_OUT: u16 = 0x08;
    pub const LEFT: u16 = 0x09;
    pub const QUEUES: u16 = 0x17;
    pub const ROW_BEGINS: u16 = 0x33;
    pub const ROW_ENDS: u16 = 0x34;
    pub const ROW_IS_IDLE: u16 = 0x37;
    pub const NETWORK_MOVES: u16 = 0x50;
    pub const PAUSE: u16 = 0x55;
    pub const FOUND: u16 = 0x58;
    pub const NEVER_COME: u16 = 0x59;
    pub const STAY_IS_OVER: u16 = 0x5F;
    pub const HAS_FALLEN: u16 = 0x73;
    pub const HAS_GONE_OUT: u16 = 0x74;
}

#[derive(Debug, PartialEq)]
pub(crate) struct Answer {
    /// Which order it is of.
    pub id: u32,
    pub number: u16,
    pub is_right: bool,
    pub body: Vec<u8>,
}

/// What has come, already read.
pub(crate) enum Heard {
    Answer(Answer),
    News(u16, Vec<u8>),
    Frame(Vec<u8>),
}

struct Order {
    id: u32,
    number: u16,
    body: Vec<u8>,
}

/// The one that is being attended to.
struct Flight {
    id: u32,
    number: u16,
    since: u64,
}

#[derive(Default)]
pub(crate) struct Desk {
    waiting: VecDeque<Order>,
    flight: Option<Flight>,
    last: u32,
    counter: u8,
    came: VecDeque<Heard>,
    /// How many of those are frames.
    frames: usize,
    /// The marked frame that has not gone out yet, and since when.
    pub marked: Option<(u8, u64)>,
}

impl Desk {
    /// What was being done no longer matters.
    pub fn forget(&mut self) {
        *self = Self {
            last: self.last,
            ..Self::default()
        };
    }

    /// The next thing of what has already come.
    pub fn next(&mut self) -> Option<Heard> {
        let one = self.came.pop_front();
        if matches!(one, Some(Heard::Frame(_))) {
            self.frames -= 1;
        }
        one
    }

    /// Leaves an order for when its turn comes, and says with what number its answer will come.
    pub fn later(&mut self, number: u16, body: Vec<u8>) -> u32 {
        self.last = self.last.wrapping_add(1);
        let id = self.last;
        self.waiting.push_back(Order { id, number, body });
        id
    }

    /// Whether there are so many waiting that what a network asks for can be left undone.
    pub fn is_full(&self) -> bool {
        const MOST: usize = 32;
        self.waiting.len() >= MOST
    }

    /// Looks at what has come and gives the chip the next order, if it can be. Says whether there was
    /// anything new.
    pub fn pump<C: Carrier>(&mut self, chip: &mut C) -> Result<bool, C::Error> {
        /// The frames that can be waiting while nobody takes them.
        const MOST: usize = 1024;
        let mut came = Vec::new();
        let is_new = chip.look(MOST.saturating_sub(self.frames), &mut came)?;
        for one in came {
            self.sort(one)?;
        }
        let now = chip.now();
        if let Some(flight) = &self.flight {
            /// It is what the slowest one can take. If it does not answer, its program is dead.
            const PATIENCE: u64 = 10_000;
            if now.saturating_sub(flight.since) >= PATIENCE {
                return Err(Failure::Silent);
            }
        }
        self.launch(chip)?;
        Ok(is_new)
    }

    /// Gives the chip the next order, if it is not doing another one.
    pub fn launch<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        if self.flight.is_none()
            && let Some(order) = self.waiting.pop_front()
        {
            self.give(chip, &order)?;
        }
        Ok(())
    }

    fn give<C: Carrier>(&mut self, chip: &mut C, order: &Order) -> Result<(), C::Error> {
        const HEADER: usize = 8;
        const MOST: usize = 2048;
        let size = HEADER + order.body.len();
        if size > MOST {
            return Err(Failure::Nonsense);
        }
        self.counter = self.counter.wrapping_add(1);
        let mut all = Vec::with_capacity(size);
        for half in [order.number, size as u16, self.counter.into(), 0] {
            all.extend(half.to_le_bytes());
        }
        all.extend(&order.body);
        chip.order(&all)?;
        self.flight = Some(Flight {
            id: order.id,
            number: order.number,
            since: chip.now(),
        });
        Ok(())
    }

    fn sort<E>(&mut self, came: Came) -> Result<(), E> {
        /// While nobody takes them, memory has an end. The frames have their own.
        const MOST: usize = 4096;
        match came {
            Came::Frame(data) => {
                self.frames += 1;
                self.came.push_back(Heard::Frame(data));
            }
            Came::Answer(data) => {
                if let Some(answer) = self.answered(&data) {
                    self.came.push_back(Heard::Answer(answer));
                }
            }
            Came::News(data) => {
                let Some((what, body)) = data.split_first_chunk::<4>() else {
                    return Ok(());
                };
                // The rest says of which interface, and there is only one.
                let what = u16::from_le_bytes([what[0], what[1]]);
                match what {
                    news::HAS_FALLEN => return Err(Failure::Fallen),
                    news::HAS_GONE_OUT => {
                        if self
                            .marked
                            .is_some_and(|(mark, _)| body.get(1) == Some(&mark))
                        {
                            self.marked = None;
                        }
                    }
                    _ if self.came.len() >= MOST => {}
                    _ => self.came.push_back(Heard::News(what, body.to_vec())),
                }
            }
        }
        Ok(())
    }

    /// `None` if it is not the answer to what has been asked.
    fn answered(&mut self, data: &[u8]) -> Option<Answer> {
        const OWN: u16 = 0xFFF;
        let size = usize::from(half(data, 2)?);
        let (number, result) = (half(data, 0)?, half(data, 6)?);
        let body = data.get(8..size)?.to_vec();
        let flight = self
            .flight
            .take_if(|one| (one.number ^ number) & OWN == 0)?;
        Some(Answer {
            id: flight.id,
            number: flight.number,
            is_right: result == 0,
            body,
        })
    }

    /// Gives it an order and waits for its answer. What was waiting goes before.
    pub fn ask<C: Carrier>(
        &mut self,
        chip: &mut C,
        number: u16,
        body: Vec<u8>,
    ) -> Result<Answer, C::Error> {
        let id = self.later(number, body);
        let begun = chip.now();
        loop {
            let is_new = self.pump(chip)?;
            let is_it = |one: &Heard| matches!(one, Heard::Answer(answer) if answer.id == id);
            if let Some(at) = self.came.iter().rposition(is_it)
                && let Some(Heard::Answer(answer)) = self.came.remove(at)
            {
                return Ok(answer);
            }
            if !is_new {
                chip.rest(chip.now().saturating_sub(begun));
            }
        }
    }

    /// The same, but it has to want.
    pub fn must<C: Carrier>(
        &mut self,
        chip: &mut C,
        number: u16,
        body: Vec<u8>,
    ) -> Result<Vec<u8>, C::Error> {
        let answer = self.ask(chip, number, body)?;
        match answer.is_right {
            true => Ok(answer.body),
            false => Err(Failure::Refused),
        }
    }
}

pub(crate) fn halves(all: &[u16]) -> Vec<u8> {
    all.iter().flat_map(|one| one.to_le_bytes()).collect()
}

/// Something that goes attached to an order: what it is, its size and it.
pub(crate) fn attach(target: &mut Vec<u8>, kind: u16, value: &[u8]) {
    target.extend(kind.to_le_bytes());
    target.extend((value.len() as u16).to_le_bytes());
    target.extend(value);
}

/// What comes attached. A cut one ends the list.
pub(crate) fn attached(mut data: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    core::iter::from_fn(move || {
        let (kind, size) = (half(data, 0)?, half(data, 2)?);
        let (value, rest) = data[4..].split_at_checked(size.into())?;
        data = rest;
        Some((kind, value))
    })
}

pub(crate) fn half(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

pub(crate) fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

pub(crate) fn long(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

pub(crate) fn address(data: &[u8], at: usize) -> Option<Mac> {
    data.get(at..)?.first_chunk().copied()
}
