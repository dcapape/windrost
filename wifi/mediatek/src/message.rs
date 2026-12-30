//! The orders that the program of the chip is given, and what it answers and tells.

use crate::chip::Chip;
use crate::{Bus, Failure, Result};
use alloc::vec::Vec;

/// What is sent through each output.
pub mod output {
    pub const ORDERS: usize = 0;
    /// Also the firmware.
    pub const DATA: usize = 1;
    pub const MANAGEMENT: usize = 5;
}

/// An order. There are several sets, each with its numbers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    /// Of the program that comes in the chip itself, which loads the other one.
    Loader(u8),
    Extended(u8),
    Common(u8),
    /// One of the common ones that only asks.
    Question(u8),
    Unified(u16),
}

impl Order {
    pub const ADDRESS: Self = Self::Loader(0x01);
    pub const START: Self = Self::Loader(0x02);
    pub const START_PATCH: Self = Self::Loader(0x05);
    pub const FINISH_PATCH: Self = Self::Loader(0x07);
    pub const PATCH_TURN: Self = Self::Loader(0x10);

    pub const SWITCH_CHANNEL: Self = Self::Extended(0x08);
    pub const CALIBRATION: Self = Self::Extended(0x21);
    pub const PROTECTION: Self = Self::Extended(0x3E);
    pub const ENABLE: Self = Self::Extended(0x46);
    pub const RECEPTION: Self = Self::Extended(0x4E);

    pub const SCAN: Self = Self::Common(0x03);
    pub const FILTER: Self = Self::Common(0x0A);
    pub const CHANNELS: Self = Self::Common(0x0F);
    pub const CANCEL_SCAN: Self = Self::Common(0x1B);
    pub const PRIORITIES: Self = Self::Common(0x1D);
    pub const POWER: Self = Self::Common(0x5D);
    pub const ABILITIES: Self = Self::Common(0x8A);
    pub const LOG: Self = Self::Common(0xC5);
    pub const SETTING: Self = Self::Common(0xCA);
    /// The value of a register, as its program sees it.
    pub const VALUE: Self = Self::Question(0xC0);

    pub const CARD: Self = Self::Unified(0x01);
    pub const NETWORK: Self = Self::Unified(0x02);
    pub const STATION: Self = Self::Unified(0x03);
}

/// What goes before everything that is sent and received.
const WORDS: usize = 32;
/// The same, with the rest of the header of what the chip tells.
const TOLD: usize = 36;

/// With what USB needs around it: the size at the start, and zeros at the end up to a multiple of
/// four and four more.
pub fn wrap(parts: &[&[u8]]) -> Vec<u8> {
    let size: usize = parts.iter().map(|part| part.len()).sum();
    let mut whole = Vec::with_capacity(size + 12);
    whole.extend((size as u32).to_le_bytes());
    parts.iter().for_each(|part| whole.extend(*part));
    whole.resize(whole.len().next_multiple_of(4) + 4, 0);
    whole
}

/// Writes an order, without what USB needs.
fn write(order: Order, turn: u8, body: &[u8]) -> Vec<u8> {
    const IS_ORDER: u32 = 2 << 23 | 0x20 << 25;
    const IS_LONG: u32 = 1 << 31 | 1 << 16;
    const FROM_HERE: u8 = 0xA0;
    let more = match order {
        Order::Unified(_) => 16,
        _ => 32,
    };
    let size = WORDS + more + body.len();
    let mut message = Vec::with_capacity(size);
    message.extend((size as u32 | IS_ORDER).to_le_bytes());
    message.extend(IS_LONG.to_le_bytes());
    message.resize(WORDS, 0);
    message.extend(((size - WORDS) as u16).to_le_bytes());
    if let Order::Unified(number) = order {
        /// It has to be answered, it is one of these and it changes something.
        const FLAGS: u8 = 0b111;
        message.extend(number.to_le_bytes());
        message.extend([0, FROM_HERE, 0, turn, 0, 0, 0, FLAGS]);
    } else {
        const QUEUE: u16 = 0x8000;
        const EXTENDED: u8 = 0xED;
        const ASKS: u8 = 0;
        const CHANGES: u8 = 1;
        const NEITHER: u8 = 3;
        let (number, extended, what) = match order {
            Order::Extended(number) => (EXTENDED, number, CHANGES),
            Order::Common(number) => (number, 0, CHANGES),
            Order::Question(number) => (number, 0, ASKS),
            Order::Loader(number) => (number, 0, NEITHER),
            Order::Unified(_) => unreachable!("it is written above"),
        };
        message.extend(QUEUE.to_le_bytes());
        message.extend([number, FROM_HERE, what, turn]);
        message.extend([0, extended, 0, u8::from(extended != 0)]);
    }
    message.resize(WORDS + more, 0);
    message.extend(body);
    message
}

/// Something that the program of the chip tells.
#[derive(Debug)]
pub struct Told<'a> {
    kind: u8,
    turn: u8,
    flags: u8,
    /// How an order of the loader has gone.
    outcome: u8,
    pub body: &'a [u8],
}

/// What it can tell without having been asked, among other things that do not matter.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum News {
    Scanned,
    /// Its program has failed: what follows says where.
    Fallen,
    Other,
}

impl<'a> Told<'a> {
    pub fn read(packet: &'a [u8]) -> Option<Self> {
        // Those of the loader may end before their data.
        const LEAST: usize = TOLD - 3;
        let size = usize::from(u16::from_le_bytes([*packet.first()?, *packet.get(1)?]));
        let packet = packet.get(..size).unwrap_or(packet);
        if packet.len() < LEAST {
            return None;
        }
        Some(Self {
            kind: packet[28],
            turn: packet[29],
            flags: packet[30],
            outcome: packet[32],
            body: packet.get(TOLD..).unwrap_or(&[]),
        })
    }

    /// `None` if it is the answer to an order.
    pub fn news(&self) -> Option<News> {
        const SCANNED: u8 = 0x0D;
        const FALLEN: u8 = 0xF0;
        /// The others that come on their own: networks that are lost, searches, power, records.
        const OTHERS: [u8; 6] = [0x13, 0x23, 0x96, 0x0F, 0x27, 0x07];
        const ON_ITS_OWN: u8 = 1 << 2;
        match self.kind {
            _ if self.flags & ON_ITS_OWN != 0 => Some(News::Other),
            SCANNED => Some(News::Scanned),
            FALLEN => Some(News::Fallen),
            kind if self.turn == 0 || OTHERS.contains(&kind) => Some(News::Other),
            _ => None,
        }
    }
}

/// What is known of the answer that is being waited for.
pub struct Waited {
    order: Order,
    turn: u8,
    /// The byte of the outcome, and the data.
    answer: Option<(u8, Vec<u8>)>,
}

impl Waited {
    /// Keeps what has been told, if it is what was waited for.
    pub fn take(&mut self, told: &Told) {
        if told.turn != self.turn {
            return;
        }
        if let Order::Unified(number) = self.order {
            // These say of which order they are and, further on, how it has gone.
            if told.body.len() < 8 || u16::from(told.body[0]) != number {
                return;
            }
        }
        self.answer = Some((told.outcome, told.body.into()));
    }
}

impl<B: Bus> Chip<B> {
    /// Gives an order, without waiting for anything. Returns the number with which it is answered.
    pub fn tell(&mut self, order: Order, body: &[u8]) -> Result<u8, B::Error> {
        self.turn = self.turn % 15 + 1;
        let message = wrap(&[&write(order, self.turn, body)]);
        self.bus.send(output::ORDERS, &message)?;
        Ok(self.turn)
    }

    /// Gives an order and waits for its answer. What arrives meanwhile is not lost.
    fn wait(&mut self, order: Order, body: &[u8]) -> Result<(u8, Vec<u8>), B::Error> {
        const PATIENCE: u64 = 3000;
        let turn = self.tell(order, body)?;
        let start = self.bus.now();
        self.waited = Some(Waited {
            order,
            turn,
            answer: None,
        });
        loop {
            let waited = self.bus.now().saturating_sub(start);
            let has_arrived = self.look()?;
            let answer = self.waited.as_mut().and_then(|one| one.answer.take());
            if let Some(answer) = answer {
                self.waited = None;
                return Ok(answer);
            }
            if waited >= PATIENCE {
                self.waited = None;
                return Err(Failure::Silent);
            }
            if !has_arrived {
                self.bus.rest(waited);
            }
        }
    }

    pub fn ask(&mut self, order: Order, body: &[u8]) -> Result<Vec<u8>, B::Error> {
        let (_, answer) = self.wait(order, body)?;
        if let Order::Unified(_) = order
            && answer[4..8] != [0; 4]
        {
            // What is told of the network matters as a whole: if one of them is really missing, it
            // will not be possible to come into it, and that is already told.
            self.refusals += 1;
        }
        Ok(answer)
    }

    /// The same, with one of those of the loader that answer with a number.
    pub fn ask_loader(&mut self, order: Order, body: &[u8]) -> Result<u8, B::Error> {
        Ok(self.wait(order, body)?.0)
    }
}
