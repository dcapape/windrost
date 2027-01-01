//! The conversations with the program of the chip. Several go at the same time through the engines, and
//! each one has its number: with the part that comes to an agreement, with the one that takes orders and
//! with the one of the frames.

use crate::bus::Bus;
use crate::engines::{Engines, engine};
use crate::files::word;
use crate::messages::Messages;
use crate::pci::Family;
use crate::wmi::Order;
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi_card::Slot;
use wifi_card::network::Body;

/// Who says something.
#[derive(Clone, PartialEq, Debug)]
pub enum Told {
    Agreement(Vec<u8>),
    Orders(Vec<u8>),
    Frames(Vec<u8>),
    Nobody,
}

/// What goes before everything that is said.
pub const START: usize = 8;

/// Those of the agreement.
mod kind {
    pub const READY: u16 = 1;
    pub const CONNECT: u16 = 2;
    pub const CONNECTED: u16 = 3;
    pub const COMPLETE: u16 = 5;
}

pub mod service {
    pub const ORDERS: u16 = 0x100;
    pub const FRAMES: u16 = 0x300;
}

pub struct Link<S> {
    pub bus: Bus<S>,
    pub messages: Messages,
    /// They are there once the program works.
    pub engines: Option<Engines>,
    pub orders: u8,
    pub frames: u8,
    /// How many more things the part of the orders has room for, and of what size.
    credits: u32,
    credit: u32,
    turn: u8,
}

/// The start of something: whose it is, how it is, and how long.
fn start(whose: u8, flags: u8, size: usize, turn: u8) -> [u8; START] {
    let [low, high] = (size as u16).to_le_bytes();
    [whose, flags, low, high, 0, turn, 0, 0]
}

fn half(bytes: &[u8], at: usize) -> Option<u16> {
    let two = bytes.get(at..)?.first_chunk()?;
    Some(u16::from_le_bytes(*two))
}

impl<S: Slot> Link<S> {
    pub fn new(slot: S, family: Family) -> Self {
        Self {
            bus: Bus::new(slot, family),
            messages: Messages::new(),
            engines: None,
            orders: 0,
            frames: 0,
            credits: 0,
            credit: 1,
            turn: 0,
        }
    }

    /// Reads what somebody has said, and what there is at the end about the room that it has.
    fn read(&mut self, mut bytes: Vec<u8>) -> Option<(u8, Vec<u8>)> {
        const HAS_END: u8 = 1 << 1;
        const SHORTEST: usize = 4;
        const CREDITS: u8 = 1;
        let &[whose, flags, low, high, end, ..] = bytes.first_chunk::<START>()?;
        let size = usize::from(u16::from_le_bytes([low, high]));
        let mut body = bytes.get(START..START + size)?;
        if flags & HAS_END != 0 {
            let end = usize::from(end);
            if end < SHORTEST {
                return None;
            }
            let (rest, mut more) = body.split_at(size.checked_sub(end)?);
            body = rest;
            while let Some((&[kind, size, _, _], rest)) = more.split_first_chunk() {
                let (about, rest) = rest.split_at_checked(size.into())?;
                if kind == CREDITS {
                    let given = about.as_chunks::<4>().0.iter();
                    let given = given.filter(|one| one[0] == self.orders);
                    let count: u32 = given.map(|one| u32::from(one[1])).sum();
                    self.credits = self.credits.saturating_add(count);
                }
                more = rest;
            }
        }
        let size = body.len();
        bytes.truncate(START + size);
        bytes.drain(..START);
        (size != 0).then_some((whose, bytes))
    }

    /// The next thing that has been said. `None` if there is nothing.
    pub fn next(&mut self) -> Result<Option<Told>> {
        let Some(engines) = &mut self.engines else {
            return Ok(None);
        };
        let orders = engines.take(&mut self.bus, engine::ORDERS_IN)?;
        let bytes = match orders {
            None => engines.take(&mut self.bus, engine::FRAMES_IN)?,
            some => some,
        };
        let Some(bytes) = bytes else {
            return Ok(None);
        };
        Ok(Some(match self.read(bytes) {
            Some((0, body)) => Told::Agreement(body),
            Some((whose, body)) if whose == self.orders => Told::Orders(body),
            Some((whose, body)) if whose == self.frames => Told::Frames(body),
            _ => Told::Nobody,
        }))
    }

    /// What there is to do from time to time, when there is nothing else.
    pub fn tidy(&mut self) -> Result<()> {
        self.messages.look(&mut self.bus)?;
        self.messages.talk.check(&mut self.bus)?;
        if let Some(engines) = &mut self.engines {
            engines.tidy(&mut self.bus)?;
        }
        Ok(())
    }

    fn put(&mut self, engine: usize, message: &[u8]) -> Result<()> {
        let engines = self.engines.as_mut().ok_or(Failure::Silent)?;
        engines.put(&mut self.bus, engine, message)
    }

    /// Waits for something of the agreement.
    fn wait(&mut self, kind: u16, size: usize) -> Result<Vec<u8>> {
        const PATIENCE: u64 = 5000;
        let begun = self.bus.slot.now();
        loop {
            match self.next()? {
                Some(Told::Agreement(body)) if half(&body, 0) == Some(kind) => {
                    return if body.len() < size {
                        Err(Failure::Nonsense)
                    } else {
                        Ok(body)
                    };
                }
                Some(_) => {}
                None => {
                    self.tidy()?;
                    let waited = self.bus.slot.now().saturating_sub(begun);
                    self.bus.slot.rest(waited);
                }
            }
            if self.bus.slot.now().saturating_sub(begun) >= PATIENCE {
                return Err(Failure::Silent);
            }
        }
    }

    fn agree(&mut self, body: Body) -> Result<()> {
        let start = start(0, 0, body.0.len(), 0);
        let whole = Body::new(&start).bytes(&body.0);
        self.put(engine::START_OUT, &whole.0)
    }

    /// Asks for a conversation, and returns its number.
    fn connect(&mut self, service: u16, credits: u8) -> Result<u8> {
        const WITHOUT_CREDITS: u16 = 1 << 3;
        const LAST: u8 = 8;
        let flags = match credits {
            0 => WITHOUT_CREDITS,
            some => u16::from(some) << 8,
        };
        let body = Body::default().half(kind::CONNECT).half(service);
        self.agree(body.half(flags).half(0))?;
        let answer = self.wait(kind::CONNECTED, 8)?;
        let is_that_one = half(&answer, 2) == Some(service);
        match (answer[4], answer[5]) {
            (0, number @ 1..=LAST) if is_that_one => Ok(number),
            (0, _) => Err(Failure::Nonsense),
            _ => Err(Failure::Refused),
        }
    }

    /// Comes to an agreement with the program that has just started.
    pub fn open(&mut self) -> Result<()> {
        const REST: usize = 10;
        (self.orders, self.frames, self.credits, self.turn) = (0, 0, 0, 0);
        let ready = self.wait(kind::READY, 8)?;
        let [credits, size] = [2, 4].map(|at| half(&ready, at).unwrap_or(0));
        if credits == 0 || size == 0 {
            return Err(Failure::Nonsense);
        }
        self.credit = size.into();
        self.frames = self.connect(service::FRAMES, 0)?;
        // It takes the orders one by one: with more, it does not always see all of them.
        self.orders = self.connect(service::ORDERS, 1)?;
        if self.orders == self.frames {
            return Err(Failure::Nonsense);
        }
        self.credits = 1;
        self.agree(Body::default().half(kind::COMPLETE).zeros(REST))
    }

    /// Whether there is room for an order.
    pub fn has_room(&mut self, order: &Order) -> Result<bool> {
        let has_credits = self.credits >= self.cost(order);
        match &self.engines {
            Some(engines) if has_credits => engines.has_room(&mut self.bus, engine::ORDERS_OUT),
            _ => Ok(false),
        }
    }

    fn cost(&self, order: &Order) -> u32 {
        ((START + 4 + order.body.len()) as u32).div_ceil(self.credit)
    }

    /// Sends an order, for which there is room.
    pub fn order(&mut self, order: &Order) -> Result<()> {
        const SAY_ROOM: u8 = 1 << 0;
        self.credits = self.credits.saturating_sub(self.cost(order));
        let size = 4 + order.body.len();
        let body = Body::new(&start(self.orders, SAY_ROOM, size, self.turn));
        self.turn = self.turn.wrapping_add(1);
        let body = body.word(order.number).bytes(&order.body);
        self.put(engine::ORDERS_OUT, &body.0)
    }

    pub fn has_room_for_frames(&mut self) -> Result<bool> {
        let engines = self.engines.as_ref().ok_or(Failure::Silent)?;
        engines.has_room(&mut self.bus, engine::FRAMES_OUT)
    }

    /// Says something to the part of the frames.
    pub fn tell_frames(&mut self, body: &[u8]) -> Result<()> {
        let start = start(self.frames, 0, body.len(), 0);
        let body = Body::new(&start).bytes(body);
        self.put(engine::FRAMES_OUT, &body.0)
    }
}

/// What the program says is preceded by its number.
pub fn split(body: &[u8]) -> Option<(u32, &[u8])> {
    const NUMBER: u32 = 0xFF_FFFF;
    Some((word(body, 0)? & NUMBER, &body[4..]))
}
