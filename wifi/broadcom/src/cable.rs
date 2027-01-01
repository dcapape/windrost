//! How the computer and the chip talk through USB. The orders go through the control endpoint, with their
//! answer, and the frames and the news through one endpoint in each direction, with a small header.

use crate::orders::{Answer, Came, Carrier, half, word};
use crate::usb::Bus;
use crate::{Failure, Result, event};
use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;
use wifi_card::Clock;

const FROM_CARD: u8 = 0x80;
const TO_INTERFACE: u8 = 0x01;
const OF_CLASS: u8 = 0x20;
const OF_MAKER: u8 = 0x40;

/// What the chip says of itself before it has its program, which is little.
mod early {
    pub const STATE: u8 = 0;
    pub const GO: u8 = 2;
    pub const START: u8 = 3;
    pub const WHO: u8 = 5;
    pub const SETTLE: u8 = 8;
}

/// How far the chip has got with its program.
mod state {
    pub const WAITS: u32 = 0;
    pub const BAD_HEADER: u32 = 2;
    pub const BAD_SUM: u32 = 3;
    pub const CAN_GO: u32 = 4;
}

pub(crate) struct Cable<B> {
    bus: B,
    came: VecDeque<Came>,
    order: u16,
    /// When the last message about keys was sent.
    keys_sent: Option<u64>,
}

impl<B: Bus> Cable<B> {
    pub fn new(bus: B) -> Self {
        Self {
            bus,
            came: VecDeque::new(),
            order: 0,
            keys_sent: None,
        }
    }

    pub fn forget(&mut self) {
        self.came.clear();
        self.keys_sent = None;
    }

    fn control(&mut self, kind: u8, order: u8, data: &mut [u8]) -> Result<usize, B::Error> {
        let interface = match kind & OF_CLASS {
            0 => 0,
            _ => self.bus.interface(),
        };
        let size = (data.len() as u16).to_le_bytes();
        let request = [
            kind | TO_INTERFACE,
            order,
            0,
            0,
            interface,
            0,
            size[0],
            size[1],
        ];
        let count = self.bus.control(request, data).map_err(Failure::Bus)?;
        Ok(count.min(data.len()))
    }

    /// One of the orders that it knows before it has its program.
    fn early<const SIZE: usize>(&mut self, order: u8) -> Result<[u8; SIZE], B::Error> {
        let mut answer = [0; SIZE];
        self.control(FROM_CARD | OF_MAKER, order, &mut answer)?;
        Ok(answer)
    }

    /// Which chip it is and its revision, or `None` if its program is already working.
    pub fn who(&mut self) -> Result<Option<(u32, u32)>, B::Error> {
        const HAS_PROGRAM: u32 = 0xA123;
        let answer = self.early::<24>(early::WHO)?;
        let chip = word(&answer, 0).unwrap_or_default();
        let revision = word(&answer, 4).unwrap_or_default();
        Ok((chip != HAS_PROGRAM).then_some((chip, revision)))
    }

    /// Tells it that whoever was going to look for it already knows that it has its program.
    pub fn settle(&mut self) -> Result<(), B::Error> {
        self.early::<24>(early::SETTLE)?;
        Ok(())
    }

    fn state(&mut self, order: u8) -> Result<(u32, usize), B::Error> {
        let answer = self.early::<8>(order)?;
        let [state, count] = [0, 4].map(|at| word(&answer, at).unwrap_or_default());
        Ok((state, count as usize))
    }

    /// Brings it its program and lets it begin.
    pub fn bring(&mut self, program: &[u8]) -> Result<(), B::Error> {
        const PIECE: usize = 1500;
        const PACKET: usize = 64;
        const PATIENCE: u64 = 2000;
        let (state, mut arrived) = self.state(early::START)?;
        if state != state::WAITS || arrived != 0 {
            return Err(Failure::Nonsense);
        }
        let mut sent = 0;
        let mut since = self.now();
        while arrived != program.len() {
            if arrived == sent {
                let rest = &program[sent..];
                let mut size = rest.len().min(PIECE);
                // A piece of only whole packets would seem to go on.
                if size.is_multiple_of(PACKET) {
                    size -= 4;
                }
                self.bus.send(&rest[..size]).map_err(Failure::Bus)?;
                sent += size;
                since = self.now();
            } else {
                let waited = self.now().saturating_sub(since);
                if waited >= PATIENCE {
                    return Err(Failure::Silent);
                }
                self.rest(waited);
            }
            let (state, count) = self.state(early::STATE)?;
            if matches!(state, state::BAD_HEADER | state::BAD_SUM) {
                return Err(Failure::File);
            }
            if count > sent {
                return Err(Failure::Nonsense);
            }
            arrived = count;
        }
        if self.state(early::STATE)?.0 != state::CAN_GO {
            return Err(Failure::Refused);
        }
        self.state(early::GO)?;
        for _ in 0..10 {
            self.sleep(100);
            if self.who()?.is_none() {
                return self.settle();
            }
        }
        Err(Failure::Silent)
    }

    fn take(&mut self, data: &[u8]) {
        const HEADER: usize = 4;
        const VERSION: u8 = 2;
        /// While an order is waited for nobody takes them, and memory has an end.
        const MOST: usize = 1024;
        let Some((header, rest)) = data.split_first_chunk::<HEADER>() else {
            return;
        };
        if header[0] >> 4 != VERSION || header[2] & 0xF != 0 || self.came.len() >= MOST {
            return;
        }
        let Some(frame) = rest.get(usize::from(header[3]) * 4..) else {
            return;
        };
        let is_news = frame.get(12..14) == Some(&event::PROTOCOL);
        self.came.push_back(match is_news {
            true => Came::News(frame.to_vec()),
            false => Came::Frame(frame.to_vec()),
        });
    }
}

impl<B: Bus> Clock for Cable<B> {
    fn now(&self) -> u64 {
        self.bus.now()
    }

    fn rest(&mut self, waited: u64) {
        self.bus.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.bus.sleep(milliseconds);
    }
}

impl<B: Bus> Carrier for Cable<B> {
    type Error = B::Error;

    fn ask(
        &mut self,
        number: u32,
        is_change: bool,
        data: &[u8],
        size: usize,
    ) -> Result<Answer, B::Error> {
        const HEADER: usize = 16;
        const PATIENCE: u64 = 2000;
        /// The most that goes with an order, with its header.
        const MOST: usize = 1518;
        const HAS_FAILED: u32 = 1 << 0;
        const CHANGES: u32 = 1 << 1;
        const SEND: u8 = 0;
        const RECEIVE: u8 = 1;
        self.order = self.order.wrapping_add(1);
        let size = size.max(data.len());
        let about = u32::from(self.order) << 16 | if is_change { CHANGES } else { 0 };
        let mut message = Vec::new();
        for one in [number, size as u32, about, 0] {
            message.extend(one.to_le_bytes());
        }
        message.extend(data);
        message.resize((HEADER + size).min(MOST), 0);
        self.control(OF_CLASS, SEND, &mut message)?;

        let begun = self.now();
        loop {
            let mut answer = vec![0; HEADER + size];
            let count = self.control(FROM_CARD | OF_CLASS, RECEIVE, &mut answer)?;
            // The answer to one of before may still be there.
            if count >= HEADER && half(&answer, 10) == Some(self.order) {
                if word(&answer, 8).unwrap_or_default() & HAS_FAILED != 0 {
                    return Ok(Err(word(&answer, 12).unwrap_or_default() as i32));
                }
                answer.truncate(count);
                return Ok(Ok(answer.split_off(HEADER)));
            }
            let waited = self.now().saturating_sub(begun);
            if waited >= PATIENCE {
                return Err(Failure::Silent);
            }
            self.rest(waited);
        }
    }

    fn send(&mut self, frame: &[u8], priority: u8) -> Result<(), B::Error> {
        const VERSION: u8 = 2 << 4;
        const MOST: usize = 1600;
        let mut message = Vec::from([VERSION, priority & 7, 0, 0]);
        message.extend(frame);
        if message.len() > MOST {
            return Ok(());
        }
        self.bus.send(&message).map_err(Failure::Bus)?;
        // Whole packets do not say that they are the last ones.
        if message.len().is_multiple_of(self.bus.packet().max(1)) {
            self.bus.send(&[]).map_err(Failure::Bus)?;
        }
        if frame.get(12..14) == Some(&[0x88, 0x8E]) {
            self.keys_sent = Some(self.now());
        }
        Ok(())
    }

    fn look(&mut self) -> Result<bool, B::Error> {
        /// So that the others also have their turn.
        const MOST: usize = 256;
        for count in 0..MOST {
            match self.bus.receive().map_err(Failure::Bus)? {
                Some(data) => self.take(&data),
                None => return Ok(count > 0),
            }
        }
        Ok(true)
    }

    fn next(&mut self) -> Option<Came> {
        self.came.pop_front()
    }

    /// The chip does not say when what it has been given has gone out, so it is given some time.
    fn has_keys_to_send(&self) -> bool {
        const ENOUGH: u64 = 20;
        self.keys_sent
            .is_some_and(|since| self.now().saturating_sub(since) < ENOUGH)
    }

    fn is_idle(&self) -> bool {
        true
    }
}
