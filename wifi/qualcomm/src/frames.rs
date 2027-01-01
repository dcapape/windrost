//! The frames that go out and those that come in, which are in the shared memory: with the program there
//! are only messages that say which ones.

use crate::engines::{Engines, engine, place};
use crate::files::{Dialect, word};
use crate::link::{Link, START};
use crate::{Failure, Result};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi::frame::flag;
use wifi::{Channel, Mac};
use wifi_card::air::{Received, header, is_data};
use wifi_card::network::Body;
use wifi_card::{Slot, ccmp};

/// The places for what comes: how many, and how much fits in each one.
const PLACES: usize = 255;
const PLACE: usize = 2048;
/// The ring where they are said, which is always at least half empty.
const RING: usize = 512;
/// What the chip says of a frame, before it.
const ABOUT: usize = 300;

/// The frames that can be on their way out at the same time, and how much there is for each one.
const SENT: usize = 128;
const SENT_SIZE: usize = 2048;
/// What goes before a frame, in its place.
const BEFORE: usize = 64;
/// How much of the frame goes with what is said of it.
const TOGETHER: usize = 50;

/// How a message for this part starts.
mod kind {
    pub const VERSION: u8 = 0;
    pub const FRAME: u8 = 1;
    pub const RING: u8 = 2;
    pub const TOGETHER: u8 = 5;
    pub const MANAGEMENT: u8 = 7;
}

/// What it says.
mod said {
    pub const VERSION: u8 = 0;
    pub const FRAMES: u8 = 1;
    pub const PEER: u8 = 3;
    pub const PEER_GONE: u8 = 4;
    pub const BEGIN: u8 = 5;
    pub const SENT: u8 = 7;
    pub const PIECE: u8 = 0xA;
    pub const KEY: u8 = 0xB;
    pub const MANAGEMENT_SENT: u8 = 0xE;
    pub const IN_ORDER: u8 = 0x12;
    /// In the second dialect.
    pub const PLAIN_MANAGEMENT_SENT: u8 = 0x13;
}

/// Something that is known because of a message.
#[derive(Clone, PartialEq, Debug)]
pub enum News {
    Version {
        major: u8,
        minor: u8,
    },
    Peer {
        number: u16,
        mac: Mac,
    },
    PeerGone(u16),
    /// The key that it was told is already being used.
    Key,
    /// The network is going to send several frames in a row of a priority, up to so many.
    Begin {
        priority: u8,
        size: u8,
    },
    Frames(Vec<Received>),
}

/// How a frame goes out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    /// It is data: the program finds out what it needs.
    Data,
    /// Something else, which goes as it is.
    Other,
    /// The same, for the programs that take it in another way.
    OldOther,
}

pub struct Frames {
    pub dialect: Dialect,
    /// The version of this part.
    pub version: (u8, u8),
    /// Where the next place goes in the ring.
    next: usize,
    /// The places that the chip has, in the order in which they were given.
    given: VecDeque<u8>,
    free: Vec<u8>,
    /// The signal of the last ones that came together.
    signal: i8,
    /// The places of what goes out that are not being used.
    ready: Vec<u8>,
}

/// One of those that come, or one of its parts.
struct Piece {
    about: [u8; ABOUT],
    body: Vec<u8>,
}

/// What the chip says of a frame.
mod about {
    pub const STATE: usize = 4;
    /// How many more places it takes.
    pub const MORE: usize = 10;
    pub const FRAME: usize = 12;
    pub const SIZE: usize = 24;
    pub const FORM: usize = 32;
    pub const LAST: usize = 56;
    pub const SIGNAL: usize = 100;
    /// The first bytes, as they were in the air.
    pub const HEADER: usize = 236;
}

mod state {
    pub const IS_FIRST: u32 = 1 << 0;
    pub const HAS_NO_PEER: u32 = 1 << 3;
    pub const IS_NOT_DATA: u32 = 1 << 8 | 1 << 9;
    pub const IS_PIECE: u32 = 1 << 13;
    /// Its size, its signature, its encryption or its sum are wrong.
    pub const IS_BAD: u32 = 1 << 17 | 0b1111 << 27;
    pub const IS_DONE: u32 = 1 << 31;
}

impl Piece {
    fn word(&self, at: usize) -> u32 {
        word(&self.about, at).unwrap_or(0)
    }
}

impl Frames {
    pub fn new() -> Self {
        Self {
            dialect: Dialect::Tagged,
            version: (0, 0),
            next: 0,
            given: VecDeque::new(),
            free: Vec::new(),
            signal: 0,
            ready: Vec::new(),
        }
    }

    /// Nothing is on its way.
    pub fn forget(&mut self, dialect: Dialect) {
        *self = Self::new();
        self.dialect = dialect;
        self.free = (0..PLACES as u8).rev().collect();
        self.ready = (0..SENT as u8).rev().collect();
    }

    /// Gives the chip all the places that are free.
    pub fn give<S: Slot>(&mut self, engines: &mut Engines<S>) {
        if self.free.is_empty() {
            return;
        }
        let address = engines.slot.address();
        while let Some(which) = self.free.pop() {
            let own = place::HEARD + usize::from(which) * PLACE;
            engines.slot.set_word(own + about::STATE, 0);
            let note = place::AIR + self.next * 4;
            engines.slot.set_word(note, address + own as u32);
            self.next = (self.next + 1) % RING;
            self.given.push_back(which);
        }
        engines.slot.set_word(place::FILLED, self.next as u32);
    }

    /// Sends a message that is not of a frame. They are only sent one at a time, while it starts.
    fn say<S: Slot>(link: &mut Link<S>, at: usize, body: &Body) -> Result<()> {
        const EACH: usize = 256;
        let own = place::ORDERS + at * EACH;
        let start = link.frames_start(body.0.len());
        link.engines.slot.store(own, &start);
        link.engines.slot.store(own + START, &body.0);
        let size = START + body.0.len();
        link.engines.hand_over(engine::FRAMES_OUT, &[(own, size)])
    }

    pub fn ask_version<S: Slot>(link: &mut Link<S>) -> Result<()> {
        Self::say(link, 0, &Body::new(&[kind::VERSION, 0, 0, 0]))
    }

    /// Tells the chip where the ring is and what it has to say of each frame.
    pub fn tell_ring<S: Slot>(&self, link: &mut Link<S>) -> Result<()> {
        const EVERYTHING: u16 = 0xFFFF;
        /// Where each thing that it says goes, in units of four bytes.
        const WHERE: [u16; 10] = [59, 75, 21, 31, 3, 20, 6, 10, 1, 2];
        const FRAMES: u8 = 64;
        const PARTS: u8 = 3;
        let address = link.engines.slot.address();
        let body = Body::new(&[kind::RING, 1, 0, 0])
            .word(address + place::FILLED as u32)
            .word(address + place::AIR as u32)
            .half(RING as u16)
            .half(PLACE as u16)
            .half(EVERYTHING)
            .half(self.next as u16);
        let body = WHERE.iter().fold(body, |body, &one| body.half(one));
        Self::say(link, 1, &body)?;
        // How many frames may go together, and how many parts in each one.
        Self::say(link, 2, &Body::new(&[kind::TOGETHER, FRAMES, PARTS]))
    }

    /// Whether there is a place for a frame to go out.
    pub fn has_room(&self) -> bool {
        !self.ready.is_empty()
    }

    /// Whether everything has gone out.
    pub fn is_idle(&self) -> bool {
        self.ready.len() == SENT
    }

    /// Whether what is not data goes as the rest.
    pub fn is_new(&self) -> bool {
        self.version.0 >= 3
    }

    /// Sends a frame, for which there is a place.
    pub fn send<S: Slot>(
        &mut self,
        link: &mut Link<S>,
        frame: &[u8],
        way: Way,
        priority: u8,
        is_protected: bool,
    ) -> Result<()> {
        const HAS_HEADER: u8 = 1 << 0;
        const WITHOUT_ENCRYPTION: u8 = 1 << 2;
        const NATIVE: u8 = 1 << 5;
        const AS_IT_IS: u8 = 3 << 5;
        /// If it cannot be sent, it is said, and it is not given back.
        const IS_NOT_GIVEN_BACK: u16 = 1 << 11;
        const ANY_PEER: u32 = 0xFFFF;
        const SAID: usize = 16;
        /// Where the frame is, in two pieces of which the second one is empty.
        const PIECES: usize = 16;
        // No frame is so long: it would be a mistake of whoever writes it.
        if frame.len() > SENT_SIZE - BEFORE - 4 {
            return Ok(());
        }
        let Some(number) = self.ready.pop() else {
            return Ok(());
        };
        let own = place::SAID + usize::from(number) * SENT_SIZE;
        let data = own + BEFORE;
        let address = link.engines.slot.address();
        let [own_address, data_address] = [own, data].map(|at| address + at as u32);
        // It is read in groups of four bytes.
        let padding = frame.len().next_multiple_of(4) - frame.len();
        link.engines.slot.store(data, frame);
        link.engines
            .slot
            .store(data + frame.len(), &[0; 4][..padding]);

        if way == Way::OldOther {
            const START_OF_IT: usize = 32;
            let first = &frame[..frame.len().min(START_OF_IT)];
            let body = Body::new(&[kind::MANAGEMENT, 0, 0, 0])
                .word(data_address)
                .word(number.into())
                .word(frame.len() as u32)
                .word(0)
                .bytes(first)
                .zeros(START_OF_IT - first.len() + 4);
            let whole = Body::new(&link.frames_start(body.0.len())).bytes(&body.0);
            link.engines.slot.store(own, &whole.0);
            let pieces = [(own, whole.0.len())];
            return link.engines.hand_over(engine::FRAMES_OUT, &pieces);
        }

        let (kind, pieces) = match way {
            Way::Data => (NATIVE, own_address),
            Way::Other | Way::OldOther => (AS_IT_IS, data_address),
        };
        let together = TOGETHER.min(frame.len()).next_multiple_of(4);
        let how = if is_protected { 0 } else { WITHOUT_ENCRYPTION };
        let about = u16::from(priority) << 6 | IS_NOT_GIVEN_BACK;
        let body = Body::default()
            .word(data_address)
            .word(frame.len() as u32)
            .zeros(PIECES - 8)
            .bytes(&link.frames_start(SAID + together))
            .bytes(&[kind::FRAME, HAS_HEADER | kind | how])
            .half(about)
            .half(frame.len() as u16)
            .half(number.into())
            .word(pieces)
            .word(ANY_PEER);
        link.engines.slot.store(own, &body.0);
        let pieces = [(own + PIECES, START + SAID), (data, together)];
        link.engines.hand_over(engine::FRAMES_OUT, &pieces)
    }

    fn release(&mut self, number: u32) {
        if let Ok(number) = u8::try_from(number)
            && usize::from(number) < SENT
            && !self.ready.contains(&number)
        {
            self.ready.push(number);
        }
    }

    /// Reads a message. The frames that it speaks of are only given if it is known in which channel the
    /// card is. `Err` if what it says cannot be, and then it has to be started again.
    pub fn read<S: Slot>(
        &mut self,
        engines: &mut Engines<S>,
        message: &[u8],
        channel: Option<Channel>,
    ) -> Result<Option<News>> {
        let Some((&[what, second, third, fourth], rest)) = message.split_first_chunk() else {
            return Ok(None);
        };
        Ok(match what {
            said::VERSION => Some(News::Version {
                major: third,
                minor: second,
            }),
            said::PEER => {
                let number = u16::from_le_bytes([third, fourth]);
                let mac = rest.first_chunk().copied();
                mac.map(|mac| News::Peer { number, mac })
            }
            said::PEER_GONE => Some(News::PeerGone(u16::from_le_bytes([third, fourth]))),
            said::KEY => Some(News::Key),
            said::BEGIN => Some(News::Begin {
                priority: third & 0xF,
                size: second,
            }),
            said::SENT => {
                let numbers = rest.as_chunks::<2>().0.iter();
                for &number in numbers.take(third.into()) {
                    self.release(u16::from_le_bytes(number).into());
                }
                None
            }
            said::MANAGEMENT_SENT if self.dialect == Dialect::Tagged => {
                self.release(word(rest, 0).unwrap_or(u32::MAX));
                None
            }
            said::PLAIN_MANAGEMENT_SENT if self.dialect == Dialect::Plain => {
                self.release(word(rest, 0).unwrap_or(u32::MAX));
                None
            }
            said::IN_ORDER if self.dialect == Dialect::Tagged => {
                let frames = self.read_in_order(engines, message, channel)?;
                Some(News::Frames(frames))
            }
            said::FRAMES => {
                let count = count(message);
                Some(News::Frames(self.read_next(engines, count, channel)?))
            }
            said::PIECE => Some(News::Frames(self.read_next(engines, 1, channel)?)),
            _ => None,
        })
    }

    /// Reads what there is in a place. `None` if the chip has not finished with it.
    fn load<S: Slot>(engines: &mut Engines<S>, which: u8, size: Option<usize>) -> Option<Piece> {
        const SIZE: usize = 0x3FFF;
        let own = place::HEARD + usize::from(which) * PLACE;
        if engines.slot.word(own + about::STATE) & state::IS_DONE == 0 {
            return None;
        }
        let mut piece = Piece {
            about: [0; ABOUT],
            body: Vec::new(),
        };
        engines.slot.load(own, &mut piece.about);
        let size = size.unwrap_or(piece.word(about::SIZE) as usize & SIZE);
        // What does not fit is left empty, and is not used.
        if size <= PLACE - ABOUT {
            piece.body.resize(size, 0);
            engines.slot.load(own + ABOUT, &mut piece.body);
        }
        Some(piece)
    }

    /// Those that the program has already put in order: it says where each one is.
    fn read_in_order<S: Slot>(
        &mut self,
        engines: &mut Engines<S>,
        message: &[u8],
        channel: Option<Channel>,
    ) -> Result<Vec<Received>> {
        const ALREADY_OUT: u8 = 1 << 5;
        const IS_PIECE: u8 = 1 << 6;
        const EACH: usize = 8;
        let Some((start, rest)) = message.split_first_chunk::<8>() else {
            return Err(Failure::Nonsense);
        };
        let how = start[1];
        let count = usize::from(u16::from_le_bytes([start[6], start[7]]));
        let all = rest.get(..count * EACH).ok_or(Failure::Nonsense)?;
        let first = engines.slot.address() + place::HEARD as u32;
        let mut frames = Vec::new();
        let mut group = Vec::new();
        for one in all.as_chunks::<EACH>().0 {
            let at = word(one, 0).unwrap_or(0).wrapping_sub(first) as usize;
            let size = usize::from(u16::from_le_bytes([one[4], one[5]]));
            let which = u8::try_from(at / PLACE)
                .ok()
                .filter(|_| at.is_multiple_of(PLACE));
            let found = self.given.iter().position(|&one| Some(one) == which);
            let which = found.and_then(|at| self.given.remove(at));
            // It has written where it should not.
            let which = which.ok_or(Failure::Nonsense)?;
            self.free.push(which);
            if how & ALREADY_OUT != 0 {
                frames.extend(channel.and_then(|on| self.read_out(engines, which, on)));
                continue;
            }
            let piece = Self::load(engines, which, Some(size)).ok_or(Failure::Nonsense)?;
            let is_last = piece.word(about::LAST) & IS_LAST != 0;
            group.push(piece);
            if is_last {
                let group = core::mem::take(&mut group);
                if how & IS_PIECE == 0 {
                    self.open(&group, channel, &mut frames);
                }
            }
        }
        self.give(engines);
        Ok(frames)
    }

    /// One that the program has kept for a while, and of which it does not say everything. If it was
    /// encrypted there is no way of knowing whether it is a repeated one.
    fn read_out<S: Slot>(
        &mut self,
        engines: &mut Engines<S>,
        which: u8,
        channel: Channel,
    ) -> Option<Received> {
        const START: usize = 8;
        let own = place::HEARD + usize::from(which) * PLACE;
        let size = engines.slot.word(own) as usize & 0xFFFF;
        if size > PLACE - START {
            return None;
        }
        let mut frame = alloc::vec![0; size];
        engines.slot.load(own + START, &mut frame);
        header(&frame)?;
        (is_from_network(&frame) && frame[1] & flag::PROTECTED == 0).then_some(Received {
            frame,
            channel,
            signal: self.signal,
            was_protected: false,
            key: 0,
            number: None,
            is_next: false,
        })
    }

    /// The next ones, in the order in which the places were given.
    fn read_next<S: Slot>(
        &mut self,
        engines: &mut Engines<S>,
        count: usize,
        channel: Option<Channel>,
    ) -> Result<Vec<Received>> {
        let mut frames = Vec::new();
        for _ in 0..count {
            let (mut group, mut is_whole) = (Vec::new(), true);
            loop {
                let which = self.given.pop_front().ok_or(Failure::Nonsense)?;
                self.free.push(which);
                let piece = Self::load(engines, which, None).ok_or(Failure::Nonsense)?;
                // None that is for here takes more than one place.
                for _ in 0..piece.about[about::MORE] {
                    let which = self.given.pop_front().ok_or(Failure::Nonsense)?;
                    self.free.push(which);
                    is_whole = false;
                }
                let is_last = piece.word(about::LAST) & IS_LAST != 0;
                group.push(piece);
                if is_last {
                    break;
                }
            }
            if is_whole {
                self.open(&group, channel, &mut frames);
            }
        }
        self.give(engines);
        Ok(frames)
    }

    /// Leaves the parts of a frame as if each one had arrived alone.
    fn open(&mut self, group: &[Piece], channel: Option<Channel>, frames: &mut Vec<Received>) {
        const FLOOR: i32 = -95;
        const NO_SIGNAL: i32 = 0x80;
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            return;
        };
        if first.word(about::STATE) & state::IS_FIRST != 0 {
            let signal = i32::from(first.about[about::SIGNAL]);
            if signal != NO_SIGNAL {
                self.signal = (FLOOR + signal).clamp(-127, 0) as i8;
            }
        }
        let state = first.word(about::STATE) | last.word(about::STATE);
        if state & (state::IS_BAD | state::IS_NOT_DATA | state::IS_PIECE) != 0 {
            return;
        }
        let read = || {
            open(
                group,
                state & state::HAS_NO_PEER == 0,
                channel?,
                self.signal,
            )
        };
        frames.extend(read().into_iter().flatten());
    }
}

/// In `about::LAST`: there are no more parts of the same frame.
const IS_LAST: u32 = 1 << 15;

/// How many frames a message of the first kind speaks of.
fn count(message: &[u8]) -> usize {
    const RANGES: usize = 8 + 36;
    let sizes = message.get(RANGES..RANGES + 2);
    let more = sizes.map_or(0, |two| usize::from(u16::from_le_bytes([two[0], two[1]])));
    let ranges = usize::from(message.get(7).copied().unwrap_or(0));
    let start = RANGES + 4 + more.next_multiple_of(4);
    let all = message.get(start..).unwrap_or(&[]).as_chunks::<4>().0;
    all.iter().take(ranges).map(|one| usize::from(one[0])).sum()
}

fn is_from_network(frame: &[u8]) -> bool {
    is_data(frame) && frame[1] & (flag::TO | flag::FROM) == flag::FROM
}

fn open(group: &[Piece], has_peer: bool, channel: Channel, signal: i8) -> Option<Vec<Received>> {
    const TKIP: u32 = 4;
    const CCMP: u32 = 6;
    const NOTHING: u32 = 7;
    const NATIVE: u32 = 1;
    const HEADER: usize = 24;
    const IS_TOGETHER: u8 = 1 << 7;
    /// What goes before the data, which cannot be an address.
    const PROTOCOL: [u8; 6] = [0xAA, 0xAA, 3, 0, 0, 0];
    let first = group.first()?;
    let start = &first.about[about::HEADER..];
    let size = header(start)?;
    let mut own = Vec::from(&start[..size]);
    if !is_from_network(&own) {
        return None;
    }
    let was_protected = own[1] & flag::PROTECTED != 0;
    // What the encryption puts goes after the header, which fills whole groups of four bytes.
    let at = size.next_multiple_of(4);
    let (mut key, mut number) = (0, None);
    let mut before = 0;
    let kind = first.word(about::FRAME) >> 28;
    if was_protected {
        let said: [u8; ccmp::START] = *start[at..].first_chunk()?;
        number = Some(match kind {
            CCMP if has_peer => ccmp::number(said),
            // The first two are the other way around.
            // It is only used for what goes to everyone.
            TKIP if has_peer && own[4] & 1 != 0 => {
                ccmp::number([said[2], said[0], 0, 0, said[4], said[5], said[6], said[7]])
            }
            _ => return None,
        });
        (key, before) = (said[3] >> 6, ccmp::START);
    } else if kind != NOTHING {
        return None;
    }
    let is_together = size > HEADER && own[HEADER] & IS_TOGETHER != 0;
    if is_together {
        if start[at + before..].starts_with(&PROTOCOL) {
            return None;
        }
        own[HEADER] &= !IS_TOGETHER;
    }
    let mut frames = Vec::new();
    for (at, piece) in group.iter().enumerate() {
        let (now, rest) = piece.body.split_at_checked(HEADER)?;
        if piece.word(about::FORM) >> 8 & 0b11 != NATIVE || !is_from_network(now) {
            return None;
        }
        let mut frame = own.clone();
        // Who has to hear it, and who said it.
        for place in [4..10, 16..22] {
            frame[place.clone()].copy_from_slice(&now[place]);
        }
        frame.extend(rest);
        frames.push(Received {
            frame,
            channel,
            signal,
            was_protected,
            key,
            number,
            is_next: at != 0,
        });
    }
    Some(frames)
}
