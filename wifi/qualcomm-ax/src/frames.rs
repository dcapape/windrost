//! The way of the frames. Those that go out are given to the chip one by one, and it takes care of
//! their speed, of sending them together and of encrypting them. Those that come in are put in order by
//! a part of the chip, which notes for each priority which one it is waiting for.

use crate::bus::Bus;
use crate::files::word;
use crate::last::{self, Spot};
use crate::link::Link;
use crate::pci::{Family, Places};
use crate::place::{self, FRAME};
use crate::rings::{GOING_OUT, ORDER, Ring, Rings, Which};
use crate::wmi::channel_of;
use crate::{Failure, Result};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use wifi::Mac;
use wifi::frame::flag;
use wifi_card::air::{Received, header, is_data};
use wifi_card::network::Body;
use wifi_card::{Slot, ccmp};

/// To whom each piece of memory is given back.
mod owner {
    pub const LINKS: u32 = 1;
    pub const OUT: u32 = 3;
    pub const IN: u32 = 4;
    /// In the last family, where there are more.
    pub const LAST_OUT: u32 = 5;
    pub const LAST_IN: u32 = 6;
}

/// The kinds of the orders for the parts of the chip.
mod order {
    pub const SEND: u32 = 0x144;
    pub const CHANGE_QUEUE: u32 = 0x1A3;
    pub const FORGET: u32 = 0x134;
    /// In the last family.
    pub const LAST_CHANGE_QUEUE: u32 = 0x153;
    pub const LAST_FORGET: u32 = 0x11B;
}

/// What each part of the chip is told goes after what it is and how long it is.
const fn start(what: u32, size: u32) -> u32 {
    what << 1 | size << 10
}

/// The priority of what has none.
pub const WITHOUT_PRIORITY: u8 = 16;

/// What the program says of the frames.
#[derive(Clone, PartialEq, Debug)]
pub enum News {
    Version(u8),
    Peer { number: u16, mac: Mac },
    PeerGone(u16),
}

/// What is known of the frame of which some parts are still to come.
#[derive(Clone)]
struct Whole {
    start: Vec<u8>,
    was_protected: bool,
    key: u8,
    number: Option<u64>,
}

/// What the chip says of a part of a frame.
struct Part {
    place: Option<usize>,
    /// It is a piece of what was sent in several.
    is_piece: bool,
    is_first: bool,
    is_last: bool,
    /// It goes on in another place.
    goes_on: bool,
    is_right: bool,
    priority: u8,
}

pub struct Frames {
    places: &'static Places,
    family: Family,
    /// Where the tables of the last family are.
    tables: u32,
    /// There are some that are prepared later.
    rings: Rings,
    out: Box<Ring>,
    gone: Box<Ring>,
    given_back: Box<Ring>,
    orders: Box<Ring>,
    orders_done: Box<Ring>,
    refused: Box<Ring>,
    wrong: Box<Ring>,
    into: Vec<Ring>,
    room: Box<Ring>,
    radio_rooms: [Box<Ring>; 2],
    radio_wrong: Vec<Ring>,
    /// Which places the chip has for what comes.
    is_offered: Vec<bool>,
    /// Which places are full of what goes out: the data, and the rest.
    is_out: Vec<bool>,
    is_other_out: Vec<bool>,
    /// The next place where to look for one that is free.
    next: [usize; 2],
    /// The frames whose parts are coming, for each ring, and whether they have to be thrown away until
    /// the next piece that starts something.
    whole: Vec<(Option<Whole>, bool)>,
    /// How the chip knows the network.
    peer: [u32; 2],
    /// Which priorities have something noted.
    has_queue: [bool; place::QUEUE_COUNT],
    /// How many orders for that part of the chip have no answer yet.
    waiting: u32,
    /// What goes to everyone is encrypted with TKIP.
    pub has_old_keys: bool,
}

const IN_ROOM: u32 = 2048;
const RADIO_ROOM: u32 = 1024;

impl Frames {
    /// Prepares everything that does not need the program.
    pub fn open<S: Slot>(
        bus: &mut Bus<S>,
        mut rings: Rings,
        family: Family,
        places: &'static Places,
        inside: Option<[u32; 2]>,
    ) -> Result<Self> {
        let is_last = family == Family::Wcn7850;
        let mut add = |bus: &mut Bus<S>, which, count| rings.add(bus, places, which, count);
        let mut links = add(bus, Which::Idle, place::LINK_COUNT as u32)?;
        bus.clear(place::LINKS, place::LINK * place::LINK_COUNT);
        // One is always left out: if not, a full ring would look like an empty one.
        for which in 0..place::LINK_COUNT - 1 {
            let address = bus.address(place::LINKS + which * place::LINK);
            let number = match is_last {
                true => (place::FIRST_LINK + which as u32) << 3 << 12,
                false => 0,
            };
            links.put(bus, &[address, owner::LINKS << 8 | number])?;
        }
        links.tell(bus);
        let given_back = add(bus, Which::GivenBack, 64)?;
        if !is_last {
            add(bus, Which::OutOrders, 32)?;
            add(bus, Which::OutOrdersDone, 32)?;
        }
        let out = add(bus, Which::Out, 512)?;
        let gone = add(bus, Which::Released(0), 1024)?;
        add(bus, Which::Again, 32)?;
        let refused = add(bus, Which::Released(3), 1024)?;
        let wrong = add(bus, Which::Wrong, 128)?;
        let orders = add(bus, Which::Orders, 256)?;
        let orders_done = add(bus, Which::OrdersDone, 512)?;
        set_order(bus, family, places)?;
        set_priorities(bus, family)?;
        let room = add(bus, Which::Room, IN_ROOM)?;
        let radio_rooms = [
            add(bus, Which::RadioRoom(0), RADIO_ROOM)?,
            add(bus, Which::RadioRoom(1), RADIO_ROOM)?,
        ];
        let mut radio_wrong = Vec::new();
        for radio in 0..if is_last { 1 } else { 2 } {
            radio_wrong.push(*add(bus, Which::RadioWrong(radio), 1024)?);
        }
        let mut tables = 0;
        if is_last {
            tables = last::write_tables(bus, &mut rings, inside)?;
            last::set_way_out(bus);
        }
        Ok(Self {
            places,
            family,
            tables,
            rings,
            out,
            gone,
            given_back,
            orders,
            orders_done,
            refused,
            wrong,
            into: Vec::new(),
            room,
            radio_rooms,
            radio_wrong,
            is_offered: vec![false; place::FRAMES_IN_COUNT],
            is_out: vec![false; place::FRAMES_OUT_COUNT],
            is_other_out: vec![false; place::OTHERS_OUT_COUNT],
            next: [0; 2],
            whole: vec![(None, false); 4],
            peer: [0; 2],
            has_queue: [false; place::QUEUE_COUNT],
            waiting: 0,
            has_old_keys: false,
        })
    }

    /// The rings of what comes in, once the program has said what it can do.
    pub fn open_in<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        if self.is_last() {
            last::use_tables(bus, self.tables)?;
        }
        for which in 0..4 {
            let ring = self.rings.add(bus, self.places, Which::In(which), 1024)?;
            self.into.push(*ring);
        }
        self.fill(bus)
    }

    fn is_last(&self) -> bool {
        self.family == Family::Wcn7850
    }

    /// Asks which version the program speaks.
    pub fn ask<S: Slot>(&self, link: &mut Link<S>) -> Result<()> {
        const VERSION: u32 = 0;
        /// And says which numbers will go with each frame: those of the second version.
        const NUMBERS: u32 = 5 | 4 << 8 | 2 << 16;
        let mut body = Body::default().word(VERSION);
        if self.is_last() {
            body = body.word(NUMBERS);
        }
        link.tell_frames(&body.0)
    }

    /// Tells the program where the rings for the radios are: it is the one that prepares them.
    pub fn tell<S: Slot>(&self, link: &mut Link<S>) -> Result<()> {
        const FROM_ITS_PROGRAM: u32 = 2;
        const INTO: u32 = 1;
        const FROM: u32 = 0;
        const ROOM: u32 = 5;
        const RADIO_ROOM: u32 = 0;
        const WRONG: u32 = 7;
        self.tell_one(link, &self.room, FROM_ITS_PROGRAM, ROOM, 0)?;
        for (radio, ring) in (1..).zip(&self.radio_rooms) {
            self.tell_one(link, ring, INTO, RADIO_ROOM, radio)?;
        }
        for (radio, ring) in (1..).zip(&self.radio_wrong) {
            self.tell_one(link, ring, FROM, WRONG, radio)?;
        }
        if self.is_last() {
            let about = &self.places.about;
            for (radio, _) in (1..).zip(&self.radio_rooms) {
                Self::tell_all(link, &last::wanted(radio, about.size, about.start))?;
            }
        }
        Ok(())
    }

    /// Says something when there is room for it.
    fn tell_all<S: Slot>(link: &mut Link<S>, body: &[u32]) -> Result<()> {
        const PATIENCE: u64 = 1000;
        let body = body
            .iter()
            .fold(Body::default(), |body, &one| body.word(one));
        // The engine is small, and nothing else is going on.
        let begun = link.bus.slot.now();
        while !link.has_room_for_frames()? {
            let waited = link.bus.slot.now().saturating_sub(begun);
            if waited >= PATIENCE {
                return Err(Failure::Silent);
            }
            link.bus.slot.rest(waited);
        }
        link.tell_frames(&body.0)
    }

    fn tell_one<S: Slot>(
        &self,
        link: &mut Link<S>,
        ring: &Ring,
        kind: u32,
        which: u32,
        radio: u32,
    ) -> Result<()> {
        const SET_RING: u32 = 0xB;
        const WITHOUT_COUNT: u32 = 1 << 25;
        const INTO: u32 = 1;
        let [entry, size, waits, least] = ring.words();
        let count = if kind == INTO { WITHOUT_COUNT } else { 0 };
        let [head, tail] = ring.pointers().map(|at| link.bus.address(at));
        let body = [
            SET_RING | radio << 8 | which << 16 | kind << 24,
            link.bus.address(ring.at),
            0,
            size | entry << 16 | count,
            head,
            0,
            tail,
            0,
            0,
            0,
            0,
            waits,
            least,
        ];
        Self::tell_all(link, &body)
    }

    /// Reads what the program says of the frames.
    pub fn read(&mut self, message: &[u8]) -> Option<News> {
        const VERSION: u8 = 0;
        const PEER: u8 = 3;
        const PEER_GONE: u8 = 4;
        const NEW_PEER: u8 = 0x1E;
        const NEW_PEER_GONE: u8 = 0x1F;
        const LAST_PEER: u8 = 0x2B;
        let &[kind, _, low, high] = message.first_chunk()?;
        let number = u16::from_le_bytes([low, high]);
        match kind {
            VERSION => Some(News::Version(low)),
            PEER | NEW_PEER | LAST_PEER => {
                let mac = message.get(4..)?.first_chunk().copied()?;
                let [index, sum] = [8, 12].map(|at| word(message, at));
                self.peer = match kind {
                    NEW_PEER => [index? >> 16, sum? & 0xFFFF],
                    LAST_PEER => [sum? & 0xFFFF, sum? >> 16],
                    _ => [0; 2],
                };
                Some(News::Peer { number, mac })
            }
            PEER_GONE | NEW_PEER_GONE => Some(News::PeerGone(number)),
            _ => None,
        }
    }

    /// Gives the chip all the places that are free.
    fn fill<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        let mut has_given = false;
        for which in 0..self.is_offered.len() {
            if self.is_offered[which] {
                continue;
            }
            // What was there before cannot look like something that has just come.
            let at = place::FRAMES_IN + which * FRAME;
            bus.slot.set_word(at + self.places.about.wrong + 4, 0);
            let about = match self.is_last() {
                true => owner::LAST_IN << 8 | last::cookie(Spot::In(which)) << 12,
                false => owner::IN << 8 | (which as u32) << 11,
            };
            let element = [bus.address(at), about];
            if !self.room.put(bus, &element)? {
                break;
            }
            self.is_offered[which] = true;
            has_given = true;
        }
        if has_given {
            self.room.tell(bus);
        }
        Ok(())
    }

    /// Which place for what comes it is, as it goes with its address.
    fn which(&self, about: u32) -> Option<usize> {
        const WHICH: u32 = 0x3_FFFF;
        match self.is_last() {
            true => which_in(last::spot(about >> 12)),
            false => Some((about >> 11 & WHICH) as usize),
        }
    }

    /// The chip gives back a place. `None` if it did not have it.
    fn take_place(&mut self, which: Option<usize>) -> Option<usize> {
        let is_offered = self.is_offered.get_mut(which?)?;
        core::mem::take(is_offered).then_some(which)?
    }

    /// Everything that has come in or gone out. It returns whether there was something.
    pub fn look<S: Slot>(&mut self, bus: &mut Bus<S>, given: &mut Vec<Received>) -> Result<bool> {
        /// So that the others also have their turn.
        const MOST: usize = 64;
        let mut has_some = self.look_at_gone(bus)?;
        let mut has_come = false;
        for which in 0..self.into.len() {
            let mut count = 0;
            while count < MOST
                && let Some(element) = self.into[which].take(bus)?
            {
                self.hear(bus, which, &element, given);
                count += 1;
            }
            if count != 0 {
                self.into[which].tell(bus);
                has_come = true;
            }
        }
        has_come |= self.look_at_refused(bus, given)?;
        has_come |= self.look_at_wrong(bus)?;
        if has_come {
            self.fill(bus)?;
            has_some = true;
        }
        has_some |= self.look_at_done(bus)?;
        self.out.insist(bus)?;
        Ok(has_some)
    }

    /// The answers to the orders for the part that puts the frames in order.
    fn look_at_done<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<bool> {
        let mut has_some = false;
        while self.orders_done.take::<S, 1>(bus)?.is_some() {
            self.waiting = self.waiting.saturating_sub(1);
            has_some = true;
        }
        if has_some {
            self.orders_done.tell(bus);
        }
        self.orders.insist(bus)?;
        Ok(has_some)
    }

    /// What has already gone out.
    fn look_at_gone<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<bool> {
        const WHO: u32 = 0b111;
        const PROGRAM: u32 = 3;
        /// It speaks of an address that has moved, and nothing has gone out.
        const MOVED: u32 = 5;
        /// The chip has looked at the tables.
        const IS_READ: u32 = 1 << 30;
        let is_last = self.is_last();
        let reason = if is_last { 13 } else { 9 };
        let mut has_some = false;
        while let Some([low, about, how]) = self.gone.take(bus)? {
            has_some = true;
            if how & WHO == PROGRAM && how >> reason & 0xF == MOVED {
                continue;
            }
            let which = match is_last {
                false => Some((about >> 13 & 0xFFFF) as usize),
                true => match how & IS_READ != 0 {
                    true => which_out(last::read(low, about, !0)),
                    false => which_out(last::spot(about >> 12)),
                },
            };
            if let Some(is_out) = which.and_then(|which| self.is_out.get_mut(which)) {
                *is_out = false;
            }
        }
        if has_some {
            self.gone.tell(bus);
        }
        Ok(has_some)
    }

    fn part(&self, element: &[u32; 8]) -> Part {
        const IS_PIECE: u32 = 1 << 20;
        const LAST_IS_PIECE: u32 = 1 << 8;
        const IS_FIRST: u32 = 1 << 0;
        const IS_LAST: u32 = 1 << 1;
        const GOES_ON: u32 = 1 << 2;
        const IS_RIGHT: u32 = 1;
        let (frame, part, end) = (element[2], element[4], element[7]);
        let [is_first, is_last, goes_on] = [IS_FIRST, IS_LAST, GOES_ON].map(|bit| part & bit != 0);
        let (place, is_piece, how, priority) = match self.is_last() {
            false => (
                self.which(element[1]),
                frame & IS_PIECE != 0,
                end >> 9,
                end >> 16,
            ),
            true => (
                which_in(last::read(element[5], element[6], element[1] >> 12)),
                frame & LAST_IS_PIECE != 0,
                end >> 1,
                frame >> 28,
            ),
        };
        Part {
            place,
            is_piece,
            is_first,
            is_last,
            goes_on,
            is_right: how & 0b11 == IS_RIGHT,
            priority: (priority & 0xF) as u8,
        }
    }

    /// A part of a frame, that is in the order in which it has to be.
    fn hear<S: Slot>(
        &mut self,
        bus: &mut Bus<S>,
        ring: usize,
        element: &[u32; 8],
        given: &mut Vec<Received>,
    ) {
        let Part {
            place,
            is_piece,
            is_first,
            is_last,
            goes_on,
            is_right,
            priority,
        } = self.part(element);
        let Some(place) = self.take_place(place) else {
            return;
        };
        // What does not fit in one place is lost, and so is what comes in pieces.
        let is_rest = core::mem::replace(&mut self.whole[ring].1, goes_on);
        let is_whole = !goes_on && !is_rest && !is_piece;
        if is_first {
            self.whole[ring].0 = None;
        }
        if is_whole && is_right {
            let mut whole = self.whole[ring].0.take();
            given.extend(self.see(bus, place, is_first, priority, &mut whole));
            self.whole[ring].0 = whole;
        }
        if is_last {
            self.whole[ring].0 = None;
        }
    }

    /// Reads what there is in a place, and leaves it as it was in the air.
    fn see<S: Slot>(
        &self,
        bus: &mut Bus<S>,
        place: usize,
        is_first: bool,
        priority: u8,
        whole: &mut Option<Whole>,
    ) -> Option<Received> {
        /// Its length, its parts, how much has come, its length in the air, its signature, what
        /// encrypts it or its sum are wrong.
        const IS_BAD: u32 = 1 << 12 | 1 << 16 | 1 << 17 | 1 << 27 | 1 << 28 | 1 << 29 | 1 << 31;
        const IS_DONE: u32 = 1 << 31;
        const HOW_DECRYPTED: u32 = 0b111 << 10;
        const SIZE: u32 = 0x3FFF;
        const NATIVE: u32 = 1;
        const FLOOR: i32 = -95;
        const HEADER: usize = 24;
        const IS_TOGETHER: u8 = 1 << 7;
        const HAS_PRIORITY: u8 = 1 << 7;
        /// What goes before the data, which cannot be an address.
        const PROTOCOL: [u8; 6] = [0xAA, 0xAA, 3, 0, 0, 0];
        let about = &self.places.about;
        let at = place::FRAMES_IN + place * FRAME;
        let mut start = vec![0; about.size];
        bus.slot.load(at, &mut start);
        let read = |at: usize| word(&start, at);
        let (wrong, state) = (read(about.wrong)?, read(about.wrong + 4)?);
        if wrong & IS_BAD != 0 || state & IS_DONE == 0 {
            return None;
        }
        let size = (read(about.length)? & SIZE) as usize;
        let form = read(about.length + 4)? >> 8 & 0b11;
        let padding = (read(about.end)? & about.padding) >> about.padding.trailing_zeros();
        let from = about.size + padding as usize;
        if form != NATIVE || size < HEADER || from + size > FRAME {
            return None;
        }
        let mut body = vec![0; size];
        bus.slot.load(at + from, &mut body);
        if !is_from_network(&body) {
            return None;
        }

        let mut own;
        if is_first && self.is_last() {
            let noted = last::start(&start, about.start)?;
            own = noted.own;
            if !is_from_network(&own) {
                return None;
            }
            let was_protected = own[1] & flag::PROTECTED != 0;
            if was_protected && state & HOW_DECRYPTED != 0 {
                return None;
            }
            if own.len() > HEADER && own[HEADER] & IS_TOGETHER != 0 {
                own[HEADER] &= !IS_TOGETHER;
                // Somebody has changed what it is, to pass off a part of it as another frame.
                if body[4..10] == PROTOCOL {
                    return None;
                }
            }
            *whole = Some(Whole {
                start: own.clone(),
                was_protected,
                key: if was_protected { noted.key } else { 0 },
                number: was_protected.then_some(noted.number),
            });
        } else if is_first {
            let air = start.get(about.start..)?;
            let size = header(air)?;
            own = Vec::from(&air[..size]);
            if !is_from_network(&own) {
                return None;
            }
            let was_protected = own[1] & flag::PROTECTED != 0;
            let (mut key, mut number) = (0, None);
            if was_protected {
                if state & HOW_DECRYPTED != 0 {
                    return None;
                }
                let said: [u8; ccmp::START] = *air.get(size..)?.first_chunk()?;
                // In those of TKIP the first two are the other way around.
                let is_for_all = own[4] & 1 != 0;
                number = Some(match is_for_all && self.has_old_keys {
                    true => {
                        ccmp::number([said[2], said[0], 0, 0, said[4], said[5], said[6], said[7]])
                    }
                    false => ccmp::number(said),
                });
                key = said[3] >> 6;
            }
            if size > HEADER && own[HEADER] & IS_TOGETHER != 0 {
                own[HEADER] &= !IS_TOGETHER;
                let before = if was_protected { ccmp::START } else { 0 };
                // Somebody has changed what it is, to pass off a part of it as another frame.
                if air.get(size + before..)?.starts_with(&PROTOCOL) {
                    return None;
                }
            }
            *whole = Some(Whole {
                start: own.clone(),
                was_protected,
                key,
                number,
            });
        } else {
            own = whole.as_ref()?.start.clone();
            if own[0] & HAS_PRIORITY != 0 && own.len() > HEADER {
                own[HEADER] = own[HEADER] & 0xF0 | priority;
            }
        }
        let whole = whole.as_ref()?;
        // Who has to hear it, and who said it.
        for place in [4..10, 16..22] {
            own[place.clone()].copy_from_slice(&body[place]);
        }
        own.extend(&body[HEADER..]);
        let above = read(about.strength)? & 0xFF;
        let signal = FLOOR.saturating_add_unsigned(above);
        Some(Received {
            frame: own,
            channel: channel_of(read(about.channel)? & 0xFF)?,
            signal: signal.clamp(-127, 0) as i8,
            was_protected: whole.was_protected,
            key: whole.key,
            number: whole.number,
            is_next: !is_first,
        })
    }

    /// Those that could not go through the usual way. The only ones that are right are those of a
    /// priority of which nothing was noted yet.
    fn look_at_refused<S: Slot>(
        &mut self,
        bus: &mut Bus<S>,
        given: &mut Vec<Received>,
    ) -> Result<bool> {
        const WHO: u32 = 0b111;
        const ORDER: u32 = 2;
        const KIND: u32 = 0b111 << 6;
        const IS_WRONG: u32 = 0;
        const WITHOUT_QUEUE: u32 = 0;
        /// The chip has looked at the tables of the last family.
        const IS_READ: u32 = 1 << 16;
        let (mut has_some, mut whole) = (false, None);
        while let Some([low, about, how]) = self.refused.take(bus)? {
            has_some = true;
            if how & KIND != 0 {
                continue;
            }
            let which = match self.is_last() && how & IS_READ != 0 {
                true => which_in(last::read(low, about, !0)),
                false => self.which(about),
            };
            let Some(place) = self.take_place(which) else {
                continue;
            };
            let is_right = how & WHO == ORDER
                && how >> 24 & 0b11 == IS_WRONG
                && how >> 26 & 0x1F == WITHOUT_QUEUE;
            if !is_right {
                whole = None;
                continue;
            }
            let end = place::FRAMES_IN + place * FRAME + self.places.about.end;
            let end = bus.slot.word(end);
            let is_first = end & self.places.about.is_first != 0;
            if is_first {
                whole = None;
            }
            let priority = whole
                .as_ref()
                .and_then(|one: &Whole| one.start.get(24).copied())
                .unwrap_or(0);
            given.extend(self.see(bus, place, is_first, priority & 0xF, &mut whole));
            if end & self.places.about.is_last != 0 {
                whole = None;
            }
        }
        if has_some {
            self.refused.tell(bus);
        }
        Ok(has_some)
    }

    /// Those that are wrong come in groups, and all their places are given back.
    fn look_at_wrong<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<bool> {
        let is_group: u32 = if self.is_last() { 1 << 0 } else { 1 << 8 };
        let mut has_some = false;
        while let Some(element) = self.wrong.take::<S, 8>(bus)? {
            has_some = true;
            if element[7] & is_group != 0 {
                self.give_back(bus, [element[0], element[1]])?;
            } else {
                let which = self.part(&element).place;
                self.take_place(which);
            }
        }
        if has_some {
            self.wrong.tell(bus);
        }
        for which in 0..self.radio_wrong.len() {
            let mut has_more = false;
            while let Some(link) = self.radio_wrong[which].take(bus)? {
                has_more = true;
                self.give_back(bus, link)?;
            }
            if has_more {
                self.radio_wrong[which].tell(bus);
                has_some = true;
            }
        }
        if has_some {
            self.given_back.tell(bus);
        }
        Ok(has_some)
    }

    fn give_back<S: Slot>(&mut self, bus: &mut Bus<S>, link: [u32; 2]) -> Result<()> {
        const FIRST: usize = 32;
        const EACH: usize = 16;
        const COUNT: usize = 6;
        const FROM_COMPUTER: u32 = 4;
        const IS_LINK: u32 = 1 << 6;
        let first = bus.address(place::LINKS);
        let at = link[0].wrapping_sub(first) as usize;
        let is_inside = at < place::LINK * place::LINK_COUNT && at.is_multiple_of(place::LINK);
        if !is_inside || link[1] & 0xFF != 0 {
            // It has written where it should not.
            return Err(Failure::Nonsense);
        }
        for which in 0..COUNT {
            let one = place::LINKS + at + FIRST + which * EACH;
            if bus.slot.word(one) == 0 {
                break;
            }
            let about = bus.slot.word(one + 4);
            self.take_place(self.which(about));
        }
        let element = [link[0], link[1], FROM_COMPUTER | IS_LINK, 0, 0, 0, 0, 0];
        if !self.given_back.put(bus, &element)? {
            // It has to see the ones before.
            self.given_back.tell(bus);
            const PATIENCE: u64 = 100;
            let has_room = bus.until(PATIENCE, |bus| Ok(self.given_back.room(bus)? != 0))?;
            if !has_room || !self.given_back.put(bus, &element)? {
                return Err(Failure::Silent);
            }
        }
        Ok(())
    }

    /// Whether another frame fits.
    pub fn has_room<S: Slot>(&self, bus: &mut Bus<S>, is_data: bool) -> Result<bool> {
        Ok(match is_data {
            true => self.is_out.contains(&false) && self.out.room(bus)? != 0,
            false => self.is_other_out.contains(&false),
        })
    }

    /// Whether everything that was given to the chip has gone out.
    pub fn is_idle(&self) -> bool {
        !self.is_out.contains(&true) && !self.is_other_out.contains(&true)
    }

    fn free(places: &mut [bool], next: &mut usize) -> Option<usize> {
        let count = places.len();
        let mut all = (0..count).map(|one| (*next + one) % count);
        let which = all.find(|&one| !places[one])?;
        places[which] = true;
        *next = (which + 1) % count;
        Some(which)
    }

    /// Sends a frame of data, for which there is room.
    pub fn send<S: Slot>(&mut self, bus: &mut Bus<S>, frame: &[u8], priority: u8) -> Result<()> {
        const NATIVE: u32 = 1 << 2;
        /// It looks for the network by the address that has to hear it.
        const BY_ADDRESS: u32 = 2 << 14;
        const IS_FOR_PROGRAM: u32 = 1 << 16;
        const HAS_PRIORITY: u32 = 1 << 21;
        if frame.len() > FRAME {
            return Ok(());
        }
        let Some(which) = Self::free(&mut self.is_out, &mut self.next[0]) else {
            return Ok(());
        };
        let at = place::FRAMES_OUT + which * FRAME;
        bus.slot.store(at, frame);
        let [index, sum] = self.peer;
        if self.is_last() {
            /// It is for the only interface, and not for its program.
            const FOR_INTERFACE: u32 = 1 << 16;
            const HAS_PRIORITY: u32 = 1 << 0;
            // Those without a priority go as those of the first one.
            let priority = u32::from(priority & 0xF);
            let element = [
                bus.address(at),
                owner::LAST_OUT << 8 | last::cookie(Spot::Out(which)) << 12,
                0,
                FOR_INTERFACE,
                frame.len() as u32,
                HAS_PRIORITY | priority << 4,
                index & 0xF_FFFF | (sum & 0xF) << 20,
                0,
            ];
            self.out.put(bus, &element)?;
            self.out.tell(bus);
            return Ok(());
        }
        let element = [
            start(order::SEND, 28),
            bus.address(at),
            owner::OUT << 8 | (which as u32) << 13,
            NATIVE | BY_ADDRESS | IS_FOR_PROGRAM,
            frame.len() as u32,
            HAS_PRIORITY | u32::from(priority) << 22,
            (index & 0xF_FFFF) << 6 | (sum & 0xF) << 26,
            0,
        ];
        self.out.put(bus, &element)?;
        self.out.tell(bus);
        Ok(())
    }

    /// Leaves something that is not data where the program can take it, and returns its number and its
    /// address.
    pub fn leave<S: Slot>(&mut self, bus: &mut Bus<S>, frame: &[u8]) -> Option<(u32, u32)> {
        if frame.len() > FRAME {
            return None;
        }
        let which = Self::free(&mut self.is_other_out, &mut self.next[1])?;
        let at = place::OTHERS_OUT + which * FRAME;
        bus.slot.store(at, frame);
        Some((which as u32, bus.address(at)))
    }

    /// Something that is not data has gone out.
    pub fn release(&mut self, number: u32) {
        if let Some(is_out) = self.is_other_out.get_mut(number as usize) {
            *is_out = false;
        }
    }

    fn order<S: Slot>(&mut self, bus: &mut Bus<S>, what: u32, about: &[u32]) -> Result<()> {
        const SAYS: u32 = 1 << 16;
        const SIZE: u32 = 36;
        const LAST_SIZE: u32 = 40;
        const PATIENCE: u64 = 1000;
        let is_last = self.is_last();
        let orders = &mut self.orders;
        if !bus.until(PATIENCE, |bus| Ok(orders.room(bus)? != 0))? {
            return Err(Failure::Silent);
        }
        let number = orders.index() + 1;
        let mut element = [0; 12];
        // In the last one, what goes before has 64 bits.
        let (size, from) = if is_last { (LAST_SIZE, 2) } else { (SIZE, 1) };
        element[0] = start(what, size);
        element[from] = number | SAYS;
        element[from + 1..][..about.len()].copy_from_slice(about);
        orders.put(bus, &element)?;
        orders.tell(bus);
        self.waiting += 1;
        Ok(())
    }

    fn queue<S: Slot>(bus: &Bus<S>, priority: u8) -> u32 {
        bus.address(place::QUEUES + usize::from(priority) * place::QUEUE)
    }

    /// Notes the frames of a priority of the network, that for now come one by one. Returns where.
    pub fn begin<S: Slot>(&mut self, bus: &mut Bus<S>, priority: u8) -> u32 {
        const IS_THEIRS: u32 = 4;
        const IS_QUEUE: u32 = 8 << 4;
        const IS_MORE: u32 = 9 << 4;
        /// What there is in those that have not been used, for whoever looks at them.
        const EMPTY: [u32; 4] = [0xDD_BEEF, 0xAD_BEEF, 0xBD_BEEF, 0xCD_BEEF];
        const PART: usize = 128;
        const WORKS: u32 = 1 << 0;
        const ONE_LINK: u32 = 1 << 1;
        const AGAIN: u32 = 1 << 8;
        const ONE_BY_ONE: u32 = 1 << 25;
        const LAST_ONE_BY_ONE: u32 = 1 << 27;
        let at = place::QUEUES + usize::from(priority) * place::QUEUE;
        bus.clear(at, place::QUEUE);
        for (part, empty) in EMPTY.into_iter().enumerate() {
            let kind = if part == 0 { IS_QUEUE } else { IS_MORE };
            let start = IS_THEIRS | kind | empty << 8;
            bus.slot.set_word(at + part * PART, start);
        }
        bus.slot.set_word(at + 4, priority.into());
        let traffic = traffic(priority) << 5;
        let mut how = WORKS | ONE_LINK | traffic;
        // The least that it knows how to handle is two, except for those that have no priority.
        how |= match (priority == WITHOUT_PRIORITY, self.is_last()) {
            (true, false) => AGAIN,
            (true, true) => AGAIN | LAST_ONE_BY_ONE,
            (false, false) => 1 << 11 | ONE_BY_ONE,
            (false, true) => 1 << 11 | LAST_ONE_BY_ONE,
        };
        bus.slot.set_word(at + 8, how);
        self.has_queue[usize::from(priority)] = true;
        Self::queue(bus, priority)
    }

    /// From now on so many of a priority can come in a row, from that one.
    pub fn change<S: Slot>(
        &mut self,
        bus: &mut Bus<S>,
        priority: u8,
        size: u16,
        first: Option<u16>,
    ) -> Result<u32> {
        const HAS_SIZE: u32 = 1 << 18;
        const HAS_FIRST: u32 = 1 << 26;
        let queue = Self::queue(bus, priority);
        let how = HAS_SIZE | if first.is_some() { HAS_FIRST } else { 0 };
        let size = u32::from(size).max(2) - 1;
        let first = u32::from(first.unwrap_or(0) & 0xFFF);
        let (what, from) = match self.is_last() {
            true => (order::LAST_CHANGE_QUEUE, 13),
            false => (order::CHANGE_QUEUE, 11),
        };
        let about = [queue, how, 0, size | first << from];
        self.order(bus, what, &about)?;
        Ok(queue)
    }

    /// From now on the number that the encryption gives to each frame has to be greater than the one
    /// before.
    pub fn check_numbers<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        /// The number, how long it is, that it is right, that it is checked, and that the order is.
        const CHANGES: u32 = 1 << 30 | 1 << 23 | 1 << 29 | 1 << 19 | 1 << 25;
        const CHECKS: u32 = 1 << 27;
        const LONG: u32 = 1 << 8;
        const LAST_LONG: u32 = 1 << 10;
        let (what, long) = match self.is_last() {
            true => (order::LAST_CHANGE_QUEUE, LAST_LONG),
            false => (order::CHANGE_QUEUE, LONG),
        };
        for priority in 0..WITHOUT_PRIORITY {
            if self.has_queue[usize::from(priority)] {
                let queue = Self::queue(bus, priority);
                let about = [queue, CHANGES, CHECKS, 1 | long];
                self.order(bus, what, &about)?;
            }
        }
        Ok(())
    }

    /// Forgets everything that was noted of the network, and waits until the chip no longer looks at it.
    pub fn end<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        const STOPS_WORKING: u32 = 1 << 9;
        const PART: u32 = 128;
        const PARTS: u32 = 4;
        const PATIENCE: u64 = 1000;
        /// The last family does not always forget those that do not work, and it is not told that this
        /// one no longer does until it has been forgotten.
        const STILL_WORKS: u32 = 1 << 16;
        /// What was waiting there for others is given.
        const GIVES_ALL: u32 = 1 << 8;
        let (what, forget, works, gives) = match self.is_last() {
            true => (
                order::LAST_CHANGE_QUEUE,
                order::LAST_FORGET,
                STILL_WORKS,
                GIVES_ALL,
            ),
            false => (order::CHANGE_QUEUE, order::FORGET, 0, 0),
        };
        let mut has_some = false;
        for priority in 0..=WITHOUT_PRIORITY {
            if !core::mem::take(&mut self.has_queue[usize::from(priority)]) {
                continue;
            }
            has_some = true;
            let queue = Self::queue(bus, priority);
            let about = [queue, STOPS_WORKING, works, 1];
            self.order(bus, what, &about)?;
            for part in (0..PARTS).rev() {
                let how = if part == 0 { gives } else { 0 };
                self.order(bus, forget, &[queue + part * PART, how])?;
            }
        }
        if has_some {
            let is_done = bus.until(PATIENCE, |bus| {
                self.look_at_done(bus)?;
                Ok(self.waiting == 0)
            })?;
            if !is_done {
                return Err(Failure::Silent);
            }
        }
        for whole in &mut self.whole {
            whole.0 = None;
        }
        self.peer = [0; 2];
        self.has_old_keys = false;
        Ok(())
    }
}

fn which_in(spot: Option<Spot>) -> Option<usize> {
    match spot? {
        Spot::In(which) => Some(which),
        Spot::Out(_) => None,
    }
}

fn which_out(spot: Option<Spot>) -> Option<usize> {
    match spot? {
        Spot::Out(which) => Some(which),
        Spot::In(_) => None,
    }
}

/// Which of the four kinds of traffic a priority is.
fn traffic(priority: u8) -> u32 {
    match priority {
        1 | 2 => 1,
        4 | 5 => 2,
        6 | 7 => 3,
        _ => 0,
    }
}

fn is_from_network(frame: &[u8]) -> bool {
    is_data(frame) && frame.len() >= 24 && frame[1] & (flag::TO | flag::FROM) == flag::FROM
}

/// How the part that puts the frames in order works. Here all of them go through the first ring, so that
/// those that came together are given together.
fn set_order<S: Slot>(bus: &mut Bus<S>, family: Family, places: &Places) -> Result<()> {
    const WORKS: u32 = ORDER;
    const DROPS_OLD: u32 = 1 << 2 | 1 << 3;
    const PIECES: u32 = 0x380_0000;
    const SECOND_PIECES: u32 = 0x1E_0000;
    /// Here that ring is the one of those that have something wrong, and what asks to go on from
    /// another one also goes there.
    const LAST_PIECES: u32 = 0x1FE_0000;
    /// In microseconds.
    const PATIENCE: u32 = 40_000;
    const LONGER: u32 = 100_000;
    let is_last = family == Family::Wcn7850;
    bus.change(WORKS, 0, DROPS_OLD)?;
    // Through the ring where the pieces go to, which is the first one.
    match places.pieces {
        Some(register) if is_last => bus.change(ORDER + register, LAST_PIECES, 0)?,
        Some(register) => bus.change(ORDER + register, SECOND_PIECES, 0)?,
        None => bus.change(WORKS, PIECES, 0)?,
    }
    for which in 0..4 {
        // The last one is that of voice.
        let patience = if is_last && which < 3 {
            LONGER
        } else {
            PATIENCE
        };
        bus.write(ORDER + places.patience + which * 4, patience);
    }
    match family {
        Family::Qca6390 => {
            /// Eight times the first one, with three bits each.
            const FIRST: u32 = 0o1111_1111 << 8;
            for register in [0x4, 0x8, 0xC, 0x10] {
                bus.write(ORDER + register, FIRST);
            }
        }
        Family::Wcn6855 | Family::Wcn7850 => {
            const FIRST: u32 = 0x1111_1111;
            for register in [0xC, 0x10] {
                bus.write(ORDER + register, FIRST);
            }
        }
    }
    Ok(())
}

/// Which priority the frames that say another thing inside have. The computer always says it, but the
/// tables have to be there.
fn set_priorities<S: Slot>(bus: &mut Bus<S>, family: Family) -> Result<()> {
    let (control, tables, can_be_written) = match family {
        Family::Qca6390 | Family::Wcn6855 => (GOING_OUT + 0x14, GOING_OUT + 0x2C, 1 << 17),
        Family::Wcn7850 => (GOING_OUT + 0x20, GOING_OUT + 0x240, 1 << 23),
    };
    const COUNT: u32 = 48;
    const SIZE: u32 = 24;
    // Each value of eight in a row, with three bits each, is of the same priority.
    let mut table = [0u8; SIZE as usize];
    for value in 0..64 {
        let (at, bit) = (value * 3 / 8, value * 3 % 8);
        let priority = (value as u16 / 8) << bit;
        table[at] |= priority as u8;
        if let Some(next) = table.get_mut(at + 1) {
            *next |= (priority >> 8) as u8;
        }
    }
    for which in 0..COUNT {
        bus.change(control, 0, can_be_written)?;
        for (at, four) in (0..).step_by(4).zip(table.as_chunks::<4>().0) {
            let register = tables + which * SIZE + at;
            bus.write(register, u32::from_le_bytes(*four));
        }
        bus.change(control, can_be_written, 0)?;
    }
    Ok(())
}
