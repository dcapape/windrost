//! What is said to the part of the program that takes care of starting: which board it is, what memory it
//! can use and how the rest is going to be talked to. It is one of the services that there could be in
//! the card, and whoever wants it has to wait until it is announced.

use crate::bus::Bus;
use crate::files::word;
use crate::pci::Family;
use crate::place;
use crate::talk::Talk;
use crate::{Failure, Result};
use alloc::vec;
use alloc::vec::Vec;
use wifi_card::Slot;
use wifi_card::network::Body;

/// This computer and the card, as they are called there, and the one that says who there is.
const OWN: u32 = 1;
const CARD: u32 = 7;
const PORT: u32 = 0x4000;
const TELLS: u32 = 0xFFFF_FFFE;
/// What starts before everything that is said.
const START: usize = 32;

mod kind {
    pub const DATA: u32 = 1;
    pub const HELLO: u32 = 2;
    pub const NEW_SERVICE: u32 = 4;
    pub const GO_ON: u32 = 7;
}

/// Each thing that is asked, and what it says without being asked.
mod about {
    pub const TELL: u16 = 0x20;
    pub const MODE: u16 = 0x22;
    pub const SETTINGS: u16 = 0x23;
    pub const CARD: u16 = 0x24;
    pub const RADIOS: u16 = 0x57;
    pub const BOARD: u16 = 0x25;
    pub const NOTES: u16 = 0x2F;
    pub const COMPUTER: u16 = 0x34;
    pub const WANTS: u16 = 0x35;
    pub const LENT: u16 = 0x36;
    pub const HAS_MEMORY: u16 = 0x37;
    pub const HAS_STARTED: u16 = 0x38;
    pub const SECOND: u16 = 0x3C;
}

const PATIENCE: u64 = 5000;
const LONGER: u64 = 10_000;

/// Some memory that it wants, and what for.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Wanted {
    size: u32,
    what: u32,
}

/// What is given to it about the board.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Given {
    Board,
    Rules,
}

/// What it says that it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Card {
    pub chip: u32,
    pub board: u32,
    /// Where the memory of its own that the computer can use starts, and how much there is, if it says
    /// so.
    pub inside: Option<[u32; 2]>,
}

pub struct Messages {
    pub talk: Talk,
    turn: u16,
    /// Where the service is.
    service: Option<(u32, u32)>,
    wants: Option<Vec<Wanted>>,
    has_memory: bool,
    has_started: bool,
    /// What it has answered, and to which question.
    answer: Option<(u16, Vec<u8>)>,
}

/// One of the parts of a message.
fn part(kind: u8, body: Body) -> Body {
    Body::new(&[kind]).half(body.0.len() as u16).bytes(&body.0)
}

/// The parts of a message. `None` if one of them is cut.
fn find(mut bytes: &[u8], wanted: u8) -> Option<&[u8]> {
    while let Some((&[kind, low, high], rest)) = bytes.split_first_chunk() {
        let size = usize::from(u16::from_le_bytes([low, high]));
        let (body, rest) = rest.split_at_checked(size)?;
        if kind == wanted {
            return Some(body);
        }
        bytes = rest;
    }
    None
}

/// The memory that it wants. `None` if it does not make sense.
fn wants(body: &[u8]) -> Option<Vec<Wanted>> {
    const MOST: u8 = 52;
    /// What it says of each place where it would like it, which does not matter here.
    const PLACE: usize = 13;
    let (&count, mut rest) = find(body, 1)?.split_first()?;
    if count > MOST {
        return None;
    }
    let mut all = Vec::new();
    for _ in 0..count {
        let (one, more) = rest.split_first_chunk::<9>()?;
        let [size, what] = [0, 4].map(|at| word(one, at).unwrap_or(0));
        all.push(Wanted { size, what });
        rest = more.get(usize::from(one[8]) * PLACE..)?;
    }
    Some(all)
}

/// Where each piece goes, if there is room for all of them. Each one is aligned to the power of two that
/// contains it: its program fails if it is not.
fn share(wanted: &[Wanted], start: u32, size: u32) -> Option<Vec<u32>> {
    const LEAST: u32 = 4096;
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    // The big ones first, so that less is lost between them.
    order.sort_unstable_by_key(|&at| (core::cmp::Reverse(wanted[at].size), at));
    let mut places = vec![0; wanted.len()];
    let mut taken: Vec<(u32, u32)> = Vec::new();
    let end = start.checked_add(size)?;
    for at in order {
        let size = wanted[at].size;
        let alignment = size.max(LEAST).checked_next_power_of_two()?;
        let mut place = start.checked_next_multiple_of(alignment)?;
        // The first hole where it fits.
        while let Some(&(_, last)) = taken
            .iter()
            .find(|one| place < one.1 && one.0 < place.saturating_add(size))
        {
            place = last.checked_next_multiple_of(alignment)?;
        }
        if place.checked_add(size)? > end {
            return None;
        }
        taken.push((place, place + size));
        places[at] = place;
    }
    Some(places)
}

/// Which engines the program has to use, in which direction, how many things there can be in each one
/// and how big, and what else there is to know of them.
const ENGINES: [[u32; 5]; 9] = [
    [0, 2, 32, 2048, 0],
    [1, 1, 32, 2048, 0],
    [2, 1, 32, 2048, 0],
    [3, 2, 32, 2048, 0],
    [4, 2, 256, 256, 8],
    [5, 1, 32, 2048, 0],
    [6, 3, 32, 16384, 0],
    [7, 4, 0, 0, 8],
    [8, 3, 32, 16384, 0],
];

/// Through which engine each kind of thing goes out (2) and comes in (1).
const WAYS: [[u32; 3]; 14] = [
    [0x104, 2, 3],
    [0x104, 1, 2],
    [0x102, 2, 3],
    [0x102, 1, 2],
    [0x101, 2, 3],
    [0x101, 1, 2],
    [0x103, 2, 3],
    [0x103, 1, 2],
    [0x100, 2, 3],
    [0x100, 1, 2],
    [1, 2, 0],
    [1, 1, 2],
    [0x300, 2, 4],
    [0x300, 1, 1],
];

fn list<const N: usize>(all: &[[u32; N]]) -> Body {
    let body = Body::new(&[all.len() as u8]);
    all.as_flattened()
        .iter()
        .fold(body, |body, &one| body.word(one))
}

impl Messages {
    pub fn new() -> Self {
        Self {
            talk: Talk::new(),
            turn: 0,
            service: None,
            wants: None,
            has_memory: false,
            has_started: false,
            answer: None,
        }
    }

    /// Reads everything that has been said.
    pub fn look<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        self.talk.look(bus)?;
        self.attend(bus)
    }

    fn attend<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        while let Some(heard) = self.talk.next() {
            if self.hear(bus, &heard)? {
                let place = Body::default().word(kind::GO_ON).word(OWN).word(PORT);
                let to = self.service.unwrap_or((CARD, 1));
                self.send(bus, kind::GO_ON, PORT, to, &place.zeros(8).0)?;
            }
        }
        Ok(())
    }

    /// Returns whether it waits for something before it goes on speaking.
    fn hear<S: Slot>(&mut self, bus: &mut Bus<S>, heard: &[u8]) -> Result<bool> {
        const SERVICE: u32 = 0x45;
        const SHORT: usize = 16;
        let number = |at: usize| word(heard, at).unwrap_or(0);
        // There are two ways of starting.
        let (what, waits, size, start) = match heard.first() {
            Some(1) if heard.len() >= START => (number(4), number(16) != 0, number(20), START),
            Some(3) if heard.len() >= SHORT => {
                (heard[1].into(), heard[2] & 1 != 0, number(4), SHORT)
            }
            _ => return Ok(false),
        };
        let body = heard[start..].get(..size as usize);
        let Some(body) = body else {
            return Ok(false);
        };
        match what {
            kind::DATA => self.hear_message(body),
            kind::HELLO => {
                let body = Body::default().word(kind::HELLO).zeros(16);
                self.send(bus, kind::HELLO, TELLS, (CARD, TELLS), &body.0)?;
            }
            kind::NEW_SERVICE => {
                let [service, node, port] = [4, 12, 16].map(|at| word(body, at));
                if service == Some(SERVICE) {
                    self.service = node.zip(port);
                }
            }
            _ => {}
        }
        Ok(waits)
    }

    fn hear_message(&mut self, message: &[u8]) {
        const ANSWER: u8 = 2;
        const TELLS: u8 = 4;
        let Some((&[kind, a, b, c, d, e, f], body)) = message.split_first_chunk() else {
            return;
        };
        let [turn, what, size] = [[a, b], [c, d], [e, f]].map(u16::from_le_bytes);
        if body.len() != usize::from(size) {
            return;
        }
        match (kind, what) {
            (ANSWER, _) => self.answer = Some((turn, body.into())),
            (TELLS, about::WANTS) => self.wants = Some(wants(body).unwrap_or_default()),
            (TELLS, about::HAS_MEMORY) => self.has_memory = true,
            (TELLS, about::HAS_STARTED) => self.has_started = true,
            _ => {}
        }
    }

    fn send<S: Slot>(
        &mut self,
        bus: &mut Bus<S>,
        kind: u32,
        from: u32,
        to: (u32, u32),
        body: &[u8],
    ) -> Result<()> {
        const VERSION: u32 = 1;
        let start = Body::default().word(VERSION).word(kind).word(OWN);
        let start = start.word(from).word(0).word(body.len() as u32);
        let whole = start.word(to.0).word(to.1).bytes(body);
        let rest = body.len().next_multiple_of(4) - body.len();
        self.talk.say(bus, &whole.zeros(rest).0)
    }

    fn wait<S: Slot>(
        &mut self,
        bus: &mut Bus<S>,
        patience: u64,
        is_so: impl Fn(&Self) -> bool,
    ) -> Result<()> {
        let is_so = bus.until(patience, |bus| {
            self.look(bus)?;
            Ok(is_so(self))
        })?;
        match is_so {
            true => Ok(()),
            false => {
                self.talk.check(bus)?;
                Err(Failure::Silent)
            }
        }
    }

    /// Asks something, and returns whether it wants to, and what it says.
    fn ask<S: Slot>(&mut self, bus: &mut Bus<S>, what: u16, body: Body) -> Result<(bool, Vec<u8>)> {
        const ASKS: u8 = 0;
        const HOW: u8 = 2;
        let to = self.service.ok_or(Failure::Silent)?;
        self.turn = self.turn.wrapping_add(1).max(1);
        let turn = self.turn;
        let message = Body::new(&[ASKS]).half(turn).half(what);
        let message = message.half(body.0.len() as u16).bytes(&body.0);
        self.answer = None;
        self.send(bus, kind::DATA, PORT, to, &message.0)?;
        self.wait(bus, PATIENCE, |own| {
            own.answer.as_ref().is_some_and(|one| one.0 == turn)
        })?;
        let (_, body) = self.answer.take().ok_or(Failure::Silent)?;
        let how = find(&body, HOW).and_then(|how| word(how, 0));
        let how = how.ok_or(Failure::Nonsense)?;
        Ok((how & 0xFFFF == 0, body))
    }

    fn order<S: Slot>(&mut self, bus: &mut Bus<S>, what: u16, body: Body) -> Result<Vec<u8>> {
        match self.ask(bus, what, body)? {
            (true, body) => Ok(body),
            (false, _) => Err(Failure::Refused),
        }
    }

    /// Waits for the service, and says what this computer is and what it wants to be told.
    pub fn meet<S: Slot>(&mut self, bus: &mut Bus<S>, family: Family) -> Result<()> {
        const OWN: u32 = 0x4B4E_454C;
        /// Which of the messages of the start it understands.
        const HOW: u8 = 0x04 | 0x02 | 0x08;
        const MORE: u8 = 0x10;
        /// What the computer knows how to do, in the last family.
        const KNOWS: u32 = 0x18;
        let is_last = family == Family::Wcn7850;
        let how = if is_last { HOW } else { HOW | MORE };
        let one = |kind: u8| part(kind, Body::new(&[1])).0;
        self.wait(bus, LONGER, |own| own.service.is_some())?;
        if is_last {
            // It is always asked how many radios it has, and it does not matter if it does not want to
            // say it.
            match self.ask(bus, about::RADIOS, Body::default()) {
                Ok(_) | Err(Failure::Silent | Failure::Nonsense) => {}
                Err(error) => return Err(error),
            }
        }
        let body = Body::new(&one(0x10)).bytes(&part(0x15, Body::default().word(OWN)).0);
        let body = [0x16, 0x17, 0x18, 0x1B]
            .iter()
            .fold(body, |body, &kind| body.bytes(&one(kind)));
        self.order(bus, about::TELL, body)?;

        let body = part(0x10, Body::default().word(1));
        let body = body.bytes(&part(0x13, Body::new(&[how])).0);
        let body = [0x14, 0x16, 0x17]
            .iter()
            .fold(body, |body, &kind| body.bytes(&one(kind)));
        // It has not been measured before, and it chooses how to use its memory.
        let body = body.bytes(&part(0x1A, Body::new(&[0])).0);
        let mut body = body.bytes(&part(0x1C, Body::new(&[0])).0);
        if is_last {
            // It is not told that the computer could use several radios as one. In `qwz` a comment says
            // that, with that, its program failed even sooner after coming into a network. So, without
            // it, it also failed there at that time: whether that is still so, or comes from something
            // else that `qwz` does in another way, only a real card can tell.
            body = body.bytes(&part(0x27, Body::default().word(KNOWS).word(0)).0);
        }
        self.order(bus, about::COMPUTER, body)?;
        Ok(())
    }

    /// Gives it the memory that it wants. If the pieces are too big it is told that there is none, and
    /// then it asks for it in smaller ones.
    pub fn lend<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        const TRIES: u32 = 3;
        for _ in 0..TRIES {
            self.wait(bus, LONGER, |own| own.wants.is_some())?;
            let wanted = self.wants.take().unwrap_or_default();
            if wanted.is_empty() {
                return Err(Failure::Nonsense);
            }
            let start = bus.address(place::LENT);
            let places = share(&wanted, start, place::LENT_SIZE as u32);
            let mut body = Body::new(&[places.as_ref().map_or(0, |_| wanted.len() as u8)]);
            for (one, place) in wanted.iter().zip(places.iter().flatten()) {
                body = body.word(*place).word(0).word(one.size).word(one.what);
                body = body.bytes(&[0]);
            }
            if places.is_some() {
                bus.clear(place::LENT, place::LENT_SIZE);
            }
            let (is_taken, _) = self.ask(bus, about::LENT, part(1, body))?;
            match (places, is_taken) {
                (Some(_), true) => return self.wait(bus, LONGER, |own| own.has_memory),
                (Some(_), false) => return Err(Failure::Refused),
                // It says that it is not right, and asks again.
                (None, _) => {}
            }
        }
        Err(Failure::Refused)
    }

    /// Asks it which one it is.
    pub fn card<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<Card> {
        /// The board of those that do not say it.
        const UNKNOWN: u32 = 0xFF;
        let said = self.order(bus, about::CARD, Body::default())?;
        let number = |kind: u8| find(&said, kind).and_then(|body| word(body, 0));
        // The first one of those that it has. Its numbers have 64 bits.
        let inside = find(&said, 0x1C).and_then(|all| {
            let [start, high, size, more] = [0, 4, 8, 12].map(|at| word(all, at));
            (high? == 0 && more? == 0).then_some([start?, size?])
        });
        Ok(Card {
            inside,
            chip: number(0x10).unwrap_or(0),
            board: number(0x11).unwrap_or(UNKNOWN),
        })
    }

    /// Gives it what is known of the board, or the rules of the countries, in pieces.
    pub fn give<S: Slot>(
        &mut self,
        bus: &mut Bus<S>,
        what: Given,
        board: u32,
        data: &[u8],
    ) -> Result<()> {
        const PIECE: usize = 6144;
        const PROGRAM: &[u8] = b"\x7FELF";
        let kind = match what {
            Given::Board if data.starts_with(PROGRAM) => 1,
            Given::Board => 0,
            Given::Rules => 4,
        };
        if data.is_empty() {
            return Err(Failure::File);
        }
        let number = |kind: u8, value: usize| part(kind, Body::default().word(value as u32)).0;
        for (at, piece) in data.chunks(PIECE).enumerate() {
            // How much is left, with this one.
            let left = data.len() - at * PIECE;
            let is_last = left <= PIECE;
            let body = part(1, Body::new(&[1])).bytes(&number(0x10, board as usize));
            let body = body.bytes(&number(0x11, left)).bytes(&number(0x12, at));
            let data = Body::default().half(piece.len() as u16).bytes(piece);
            let body = body.bytes(&part(0x13, data).0);
            let body = body.bytes(&part(0x14, Body::new(&[is_last.into()])).0);
            let body = body.bytes(&part(0x15, Body::new(&[kind])).0);
            self.order(bus, about::BOARD, body)?;
        }
        Ok(())
    }

    /// Tells it where the program of the other part of the chip is, and waits until everything works.
    pub fn give_second<S: Slot>(&mut self, bus: &mut Bus<S>, file: &[u8]) -> Result<()> {
        if file.is_empty() || file.len() > place::SECOND_SIZE {
            return Err(Failure::File);
        }
        let start = bus.address(place::SECOND);
        let address = start.next_multiple_of(place::SECOND_ALIGNMENT as u32);
        let at = place::SECOND + (address - start) as usize;
        bus.slot.store(at, file);
        let body = Body::default().word(address).word(0);
        let body = part(1, body).bytes(&part(2, Body::default().word(file.len() as u32)).0);
        self.order(bus, about::SECOND, body)?;
        self.wait(bus, LONGER, |own| own.has_started)
    }

    /// How the rest is going to be talked to, and that it begins. It copies the registers of `seen` where
    /// they can be written even if it is resting.
    pub fn begin<S: Slot>(&mut self, bus: &mut Bus<S>, family: Family, seen: &[u32]) -> Result<()> {
        self.order(bus, about::NOTES, part(0x10, Body::new(&[1])))?;
        let seen: Vec<[u32; 1]> = seen.iter().map(|&one| [one]).collect();
        let body = part(0x10, Body::new(b"WIN"));
        let body = body.bytes(&part(0x11, list(&ENGINES)).0);
        let body = body.bytes(&part(0x12, list(&WAYS)).0);
        let kind = match family {
            Family::Qca6390 | Family::Wcn6855 => 0x14,
            Family::Wcn7850 => 0x17,
        };
        let body = body.bytes(&part(kind, list(&seen)).0);
        self.order(bus, about::SETTINGS, body)?;
        self.set_mode(bus, 0)
    }

    fn set_mode<S: Slot>(&mut self, bus: &mut Bus<S>, mode: u32) -> Result<()> {
        let body = part(1, Body::default().word(mode));
        let body = body.bytes(&part(0x10, Body::new(&[0])).0);
        self.order(bus, about::MODE, body)?;
        Ok(())
    }

    /// Whether it can still be spoken to, it is told to stop working.
    pub fn end<S: Slot>(&mut self, bus: &mut Bus<S>) {
        const OFF: u32 = 4;
        if self.has_started {
            // It may no longer answer, and it is going to be restarted.
            let _ = self.set_mode(bus, OFF);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_memory_is_shared() {
        let of = |size| Wanted { size, what: 1 };
        let all = [of(4096), of(0x20_0000), of(0x18_0000), of(0x1_0000)];
        let start = 0x1234_5000;
        let places = share(&all, start, 12 << 20).unwrap();
        for (at, (one, place)) in all.iter().zip(&places).enumerate() {
            assert!(place.is_multiple_of(one.size.next_power_of_two()));
            assert!(*place >= start && place + one.size <= start + (12 << 20));
            for (other, more) in all.iter().zip(&places).skip(at + 1) {
                assert!(place + one.size <= *more || more + other.size <= *place);
            }
        }
        assert_eq!(share(&[of(9 << 20)], start, 12 << 20), None);
        assert_eq!(share(&[of(!0)], start, 12 << 20), None);
        assert_eq!(share(&[of(0x20_0000); 7], start, 12 << 20), None);
    }

    #[test]
    fn what_is_cut() {
        let one = |count: u8| {
            let body = Body::new(&[count]).word(4096).word(3).bytes(&[1]);
            part(1, body.zeros(13)).0
        };
        let all = [Wanted {
            size: 4096,
            what: 3,
        }];
        assert_eq!(wants(&one(1)), Some(all.into()));
        for count in [2, 53, 255] {
            assert_eq!(wants(&one(count)), None);
        }
        let whole = one(1);
        for size in 0..whole.len() {
            assert_eq!(wants(&whole[..size]), None);
        }
    }
}
