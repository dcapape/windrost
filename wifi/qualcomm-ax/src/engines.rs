//! The copy engines: they take messages from the memory of the computer to that of the chip, and back.

use crate::bus::Bus;
use crate::pci::{Family, Places};
use crate::place::{self, MESSAGE};
use crate::rings::{Ring, Rings, Which};
use crate::{Failure, Result};
use alloc::boxed::Box;
use alloc::vec::Vec;
use wifi_card::Slot;

/// What each one is for.
pub mod engine {
    /// To come to an agreement, the orders, and what is said of the frames.
    pub const START_OUT: usize = 0;
    pub const ORDERS_OUT: usize = 1;
    pub const FRAMES_OUT: usize = 2;
    /// What is said of the frames, everything else, and notes that nobody reads.
    pub const FRAMES_IN: usize = 0;
    pub const ORDERS_IN: usize = 1;
    pub const NOTES_IN: usize = 2;
}

/// Which engine each one is, and how many messages there can be in it and how big.
const OUT: [(u32, u32, usize); 3] = [(0, 16, MESSAGE), (3, 32, MESSAGE), (4, 32, 256)];
const IN: [u32; 3] = [1, 2, 5];
/// The last family does not bring the notes out, nor does it have anything in the last engine.
const LAST_IN: [u32; 2] = [1, 2];
const IN_COUNT: u32 = place::MESSAGES_IN as u32;

struct Out {
    ring: Box<Ring>,
    count: u32,
    longest: usize,
    /// Where its messages are, and which is the next one.
    at: usize,
    next: u32,
}

struct In {
    room: Box<Ring>,
    done: Box<Ring>,
    at: usize,
    next: usize,
    /// Which one is offered next.
    offered: usize,
}

pub struct Engines {
    out: [Out; 3],
    into: Vec<In>,
}

impl Engines {
    pub fn open<S: Slot>(bus: &mut Bus<S>, places: &Places, rings: &mut Rings) -> Result<Self> {
        const CONTROL: u32 = 0xB0;
        const LONGEST: u32 = 0xFFFF;
        const LAST: u32 = 7;
        let mut at = place::MESSAGES_OUT;
        let mut open_out = |bus: &mut Bus<S>, (which, count, longest): (u32, u32, usize)| {
            let own = at;
            at += count as usize * MESSAGE;
            rings
                .add(bus, places, Which::EngineOut(which), count)
                .map(|ring| Out {
                    ring,
                    count,
                    longest,
                    at: own,
                    next: 0,
                })
        };
        let out = [
            open_out(bus, OUT[0])?,
            open_out(bus, OUT[1])?,
            open_out(bus, OUT[2])?,
        ];
        let mut at = place::MESSAGES;
        let mut open_in = |bus: &mut Bus<S>, which: u32| {
            let own = at;
            at += place::MESSAGES_IN * MESSAGE;
            let room = rings.add(bus, places, Which::EngineRoom(which), IN_COUNT)?;
            let control = places.engines[1] + which * 0x2000 + CONTROL;
            bus.change(control, LONGEST, MESSAGE as u32)?;
            let done = rings.add(bus, places, Which::EngineIn(which), IN_COUNT)?;
            Ok::<_, Failure<_>>(In {
                room,
                done,
                at: own,
                next: 0,
                offered: 0,
            })
        };
        let (all, has_last): (&[u32], bool) = match places.family {
            Family::Qca6390 | Family::Wcn6855 => (&IN, true),
            Family::Wcn7850 => (&LAST_IN, false),
        };
        let mut into = Vec::new();
        for &which in all {
            into.push(open_in(bus, which)?);
        }
        if has_last {
            // That of what is not used, which has to be there.
            rings.add(bus, places, Which::EngineOut(LAST), 32)?;
        }
        let mut own = Self { out, into };
        for one in &mut own.into {
            for _ in 0..IN_COUNT - 2 {
                one.offer(bus)?;
            }
            one.room.tell(bus);
        }
        Ok(own)
    }

    /// Whether there is room for one more message.
    pub fn has_room<S: Slot>(&self, bus: &mut Bus<S>, which: usize) -> Result<bool> {
        Ok(self.out[which].ring.room(bus)? != 0)
    }

    /// Sends a message, for which there is room.
    pub fn put<S: Slot>(&mut self, bus: &mut Bus<S>, which: usize, message: &[u8]) -> Result<()> {
        let one = &mut self.out[which];
        if message.len() > one.longest {
            return Err(Failure::Nonsense);
        }
        if one.ring.room(bus)? == 0 {
            return Err(Failure::Silent);
        }
        let at = one.at + one.next as usize * MESSAGE;
        bus.slot.store(at, message);
        let address = bus.address(at);
        let element = [address, (message.len() as u32) << 16, one.next, 0];
        one.ring.put(bus, &element)?;
        one.next = (one.next + 1) % one.count;
        one.ring.tell(bus);
        Ok(())
    }

    /// The next message that has arrived through one of them.
    pub fn take<S: Slot>(&mut self, bus: &mut Bus<S>, which: usize) -> Result<Option<Vec<u8>>> {
        let Some(one) = self.into.get_mut(which) else {
            return Ok(None);
        };
        while let Some([size, ..]) = one.done.take::<S, 4>(bus)? {
            let size = (size >> 16) as usize;
            let at = one.at + one.next * MESSAGE;
            one.next = (one.next + 1) % place::MESSAGES_IN;
            let mut message = Vec::new();
            if (1..=MESSAGE).contains(&size) {
                message.resize(size, 0);
                bus.slot.load(at, &mut message);
            }
            one.offer(bus)?;
            one.room.tell(bus);
            one.done.tell(bus);
            if !message.is_empty() {
                return Ok(Some(message));
            }
        }
        Ok(None)
    }

    /// Throws away what nobody reads, and tells again what may have been lost.
    pub fn tidy<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        while self.take(bus, engine::NOTES_IN)?.is_some() {}
        self.out[engine::FRAMES_OUT].ring.insist(bus)
    }
}

impl In {
    fn offer<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        let address = bus.address(self.at + self.offered * MESSAGE);
        if self.room.put(bus, &[address, 0])? {
            self.offered = (self.offered + 1) % place::MESSAGES_IN;
        }
        Ok(())
    }
}
