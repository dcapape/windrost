//! Those that go by USB: the AR9271, and the AR7010 with an AR9280 or an AR9287 behind. They have a small
//! computer inside, which starts empty: it is given a program, and
//! from then on it is spoken to in messages. Some go to that program, which reads and writes the registers
//! when it is asked to, and the others are the frames. It is the one that gives the frames to the radio,
//! chooses their speeds and tries again.

use crate::link::{Arrival, Link, Outcome, Outgoing, Partner, WAYS};
use crate::old::registers::{AR_CR, AR_CR_RXE};
use crate::queue;
use crate::registers::AR_SREV;
use crate::{Failure, Model, Result};
use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;
use wifi::Mac;
use wifi::frame::kind;
use wifi_card::Clock;
use wifi_card::air::{header, is_data, priority};
use wifi_card::ends::{Ends, Setting, Way};

/// The file with the program of the AR9271. The others have another one: see [`program`].
pub const PROGRAM: &str = "ath9k_htc/htc_9271-1.4.0.fw";
const PROGRAM_7010: &str = "ath9k_htc/htc_7010-1.4.0.fw";

/// The file with the program that each one needs.
pub fn program(model: Model) -> &'static str {
    if is_7010(model) {
        PROGRAM_7010
    } else {
        PROGRAM
    }
}

fn is_7010(model: Model) -> bool {
    matches!(model, Model::Ar9280Usb | Model::Ar9287Usb)
}

/// How the adapter is reached.
pub trait Bus: Clock {
    type Error;
    /// A request to the control endpoint, with its eight bytes. Returns how many of data there were.
    fn control(
        &mut self,
        request: [u8; 8],
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error>;
    /// Sends something through one of the outputs, which are numbered in the order in which the card says
    /// them: the first one is for the frames and the second one for the orders. If there is no room, it
    /// waits for it.
    fn send(&mut self, output: usize, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// The next thing that has arrived, and through which of the inputs, numbered in the same way: a
    /// frame can come in several pieces, and between them there can be answers of the other one.
    fn receive(&mut self) -> core::result::Result<Option<(usize, Vec<u8>)>, Self::Error>;
}

/// Those of an interface that are used, first those of input, if it is the one of the wifi.
///
/// The frames go through the first ones of bulk, and the orders through those of interrupts.
pub fn ends(one: &Setting) -> Option<Ends> {
    let mut ends = Ends::of(one, Way::Bulk).first(1, 1)?;
    let orders = Ends::of(one, Way::Interrupt);
    ends.inputs.extend(orders.inputs);
    ends.outputs.extend(orders.outputs);
    (ends.counts() == (2, 2)).then_some(ends)
}

/// Which one an adapter with that maker and product is. They do not say it in any other way.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    const AR9271: [(u16, u16); 18] = [
        (0x0CF3, 0x9271),
        (0x0CF3, 0x1006),
        (0x0CF3, 0xB002),
        (0x0CF3, 0xB003),
        (0x0846, 0x9030),
        (0x07B8, 0x9271),
        (0x07D1, 0x3A10),
        (0x13D3, 0x3327),
        (0x13D3, 0x3328),
        (0x13D3, 0x3346),
        (0x13D3, 0x3348),
        (0x13D3, 0x3349),
        (0x13D3, 0x3350),
        (0x04CA, 0x4605),
        (0x040D, 0x3801),
        (0x057C, 0x8403),
        (0x0471, 0x209E),
        (0x1EDA, 0x2315),
    ];
    const WITH_9280: [(u16, u16); 7] = [
        (0x0CF3, 0x7010),
        (0x0846, 0x9018),
        (0x083A, 0xA704),
        (0x0411, 0x017F),
        (0x0411, 0x0197),
        (0x04DA, 0x3904),
        (0x0930, 0x0A08),
    ];
    const WITH_9287: (u16, u16) = (0x0CF3, 0x7015);
    let own = (vendor, product);
    if AR9271.contains(&own) {
        Some(Model::Ar9271)
    } else if WITH_9280.contains(&own) {
        Some(Model::Ar9280Usb)
    } else {
        (own == WITH_9287).then_some(Model::Ar9287Usb)
    }
}

const FRAMES: usize = 0;
const ORDERS: usize = 1;

/// What each message says of itself: for whom it is, how it is, how much there is, and something more.
const HEADER: usize = 8;
const HAS_TAIL: u8 = 1 << 1;
/// Before each one that goes with the frames.
const TAG: usize = 4;
const GOES: u16 = 0x697E;
const COMES: u16 = 0x4E00;
/// Each order has its number, and which one it is.
const ORDER: usize = 4;
/// What is said of a frame that arrives.
const STATUS: usize = 40;
/// More than the longest message.
const LONGEST: usize = 8192;

/// What the program does.
mod order {
    pub const VERSION: u16 = 3;
    pub const STOP_TELLING: u16 = 4;
    pub const TELL: u16 = 5;
    pub const BEGIN: u16 = 6;
    pub const EMPTY: u16 = 11;
    pub const LISTEN: u16 = 12;
    pub const STOP_LISTENING: u16 = 13;
    pub const FORGET_HEARD: u16 = 14;
    pub const SET_MODE: u16 = 15;
    pub const ADD_NODE: u16 = 16;
    pub const REMOVE_NODE: u16 = 17;
    pub const REMOVE_SELF: u16 = 18;
    pub const ADD_SELF: u16 = 19;
    pub const READ: u16 = 20;
    pub const WRITE: u16 = 21;
    pub const SET_SPEEDS: u16 = 23;
    pub const SET_LIMITS: u16 = 24;
}

/// What it says without being asked.
mod event {
    pub const ANY: u16 = 0x1000;
    pub const FALLEN: u16 = 0x1003;
    pub const SENT: u16 = 0x1007;
}

/// To whom each thing goes. Which number each one has, the program says it.
mod service {
    pub const ORDERS: u16 = 0x100;
    pub const BEACONS: u16 = 0x101;
    pub const AFTER_BEACONS: u16 = 0x102;
    pub const POWER: u16 = 0x103;
    pub const MANAGEMENT: u16 = 0x104;
    pub const VOICE: u16 = 0x105;
    pub const VIDEO: u16 = 0x106;
    pub const NORMAL: u16 = 0x107;
    pub const BACKGROUND: u16 = 0x108;
}

/// This computer, and the network, as the program knows them.
const OWN_NODE: u8 = 0;
const NETWORK_NODE: u8 = 1;

/// How many frames can be on their way: what is said of them has place for this.
const COOKIES: usize = 256;
/// How many registers are written at once.
const TOGETHER: usize = 62;

/// Something that comes in pieces.
struct Piece {
    data: Vec<u8>,
    size: usize,
    /// How much comes after it that is nothing.
    gap: usize,
}

pub struct Usb<B> {
    bus: B,
    model: Model,
    is_five: bool,
    speaks: u8,
    program: Vec<u8>,
    /// It has its program, and has said so.
    is_up: bool,
    has_been_up: bool,
    /// It knows that this computer is there.
    is_known: bool,
    /// It says that something has gone wrong with it.
    has_fallen: bool,
    number: u16,
    /// For the orders, for the frames of each queue, and for those about the network.
    orders: u8,
    queues: [u8; queue::COUNT],
    management: u8,
    /// Registers that have not been written yet.
    pending: Vec<[u32; 2]>,
    answer: Option<(u16, Vec<u8>)>,
    greeting: Option<Vec<u8>>,
    piece: Option<Piece>,
    is_skipping: bool,
    heard: VecDeque<Arrival>,
    /// Those that are on their way: what they were sent with, and when.
    sent: Vec<Option<(u32, u64)>>,
    next: usize,
    finished: VecDeque<Outcome>,
    network: Option<Mac>,
}

fn half(data: &[u8], at: usize) -> u16 {
    let own = data.get(at..at + 2);
    own.map_or(0, |own| u16::from_be_bytes([own[0], own[1]]))
}

impl<B: Bus> Usb<B> {
    pub fn new(bus: B) -> Self {
        Self {
            bus,
            model: Model::Ar9271,
            is_five: false,
            speaks: 1,
            program: Vec::new(),
            is_up: false,
            has_been_up: false,
            is_known: false,
            has_fallen: false,
            number: 0,
            orders: 0,
            queues: [0; queue::COUNT],
            management: 0,
            pending: Vec::new(),
            answer: None,
            greeting: None,
            piece: None,
            is_skipping: false,
            heard: VecDeque::new(),
            sent: vec![None; COOKIES],
            next: 0,
            finished: VecDeque::new(),
            network: None,
        }
    }

    pub fn bus(&mut self) -> &mut B {
        &mut self.bus
    }

    /// What is in its file. It is needed before it starts.
    pub fn give(&mut self, program: Vec<u8>) {
        self.program = program;
    }

    /// Nothing that was on its way matters.
    fn forget(&mut self) {
        self.pending.clear();
        self.answer = None;
        self.greeting = None;
        self.piece = None;
        self.is_skipping = false;
        self.heard.clear();
        self.sent.fill(None);
        self.finished.clear();
        self.network = None;
        self.is_known = false;
        self.has_fallen = false;
    }

    /// Reads one of the things that have arrived. `false` if there was nothing.
    fn listen(&mut self) -> Result<bool, B::Error> {
        let Some((input, data)) = self.bus.receive()? else {
            return Ok(false);
        };
        if input == FRAMES {
            self.split(&data);
        } else {
            self.take(&data);
        }
        Ok(true)
    }

    /// Those with frames bring several messages, and the last one can go on in the next one.
    fn split(&mut self, mut data: &[u8]) {
        if let Some(mut piece) = self.piece.take() {
            let part = data.len().min(piece.size - piece.data.len());
            piece.data.extend_from_slice(&data[..part]);
            if piece.data.len() < piece.size {
                self.piece = Some(piece);
                return;
            }
            self.take(&piece.data);
            data = data.get(part + piece.gap..).unwrap_or(&[]);
        }
        while let Some((&[a, b, c, d], rest)) = data.split_first_chunk::<TAG>() {
            let size = usize::from(u16::from_le_bytes([a, b]));
            if u16::from_le_bytes([c, d]) != COMES || size > LONGEST {
                // From here on it is not known where the next one starts.
                return;
            }
            let gap = size.wrapping_neg() & 3;
            let Some(own) = rest.get(..size) else {
                self.piece = Some(Piece {
                    data: rest.to_vec(),
                    size,
                    gap,
                });
                return;
            };
            self.take(own);
            data = rest.get(size + gap..).unwrap_or(&[]);
        }
    }

    /// One message.
    fn take(&mut self, data: &[u8]) {
        const BROKEN: u8 = 0x99;
        const WATCHED: [u8; 4] = [0, 0xC6, 0, 0];
        const READY: u16 = 1;
        const CONNECTED: u16 = 3;
        // Its program may have started again by itself, and then says so before.
        let data = data.strip_prefix(&WATCHED).unwrap_or(data);
        let Some((header, body)) = data.split_first_chunk::<HEADER>() else {
            return;
        };
        let whom = header[0];
        if whom == BROKEN {
            self.has_fallen = true;
            return;
        }
        if whom == 0 {
            if matches!(half(body, 0), READY | CONNECTED) {
                self.greeting = Some(body.to_vec());
            }
            return;
        }
        let size = usize::from(half(header, 2)).min(body.len());
        let tail = if header[1] & HAS_TAIL != 0 {
            usize::from(header[4])
        } else {
            0
        };
        let Some(body) = body[..size].get(..size.saturating_sub(tail)) else {
            return;
        };
        if whom == self.orders {
            self.take_answer(body);
        } else {
            self.take_frame(body);
        }
    }

    fn take_answer(&mut self, body: &[u8]) {
        let Some((about, body)) = body.split_first_chunk::<ORDER>() else {
            return;
        };
        match half(about, 0) {
            event::FALLEN => self.has_fallen = true,
            event::SENT => self.take_sent(body),
            what if what & event::ANY == 0 => {
                self.answer = Some((half(about, 2), body.to_vec()));
            }
            _ => {}
        }
    }

    /// What has happened to some of those that were sent.
    fn take_sent(&mut self, body: &[u8]) {
        const IS_ANSWERED: u8 = 1 << 0;
        const EACH: usize = 3;
        const MOST: usize = 12;
        let Some((&count, all)) = body.split_first() else {
            return;
        };
        let all = all.as_chunks::<EACH>().0.iter();
        for &[cookie, _, how] in all.take(usize::from(count).min(MOST)) {
            if let Some((tag, _)) = self.sent[usize::from(cookie)].take() {
                self.finished.push_back(Outcome {
                    tag,
                    is_sent: how & IS_ANSWERED != 0,
                    way: 0,
                    failures: 0,
                    answer: None,
                });
            }
        }
    }

    fn take_frame(&mut self, body: &[u8]) {
        const SIZE: usize = 8;
        const HOW: usize = 10;
        const STRENGTH: usize = 12;
        const GOES_ON: usize = 22;
        const IS_NOT_LAST: usize = 24;
        const IS_WRONG: u8 = 1 << 0 | 1 << 1 | 1 << 2;
        const NOTHING: u8 = 0x80;
        const SHORTEST: usize = 10;
        const CHECK: usize = 4;
        /// If nobody takes them, the first ones are lost.
        const MOST: usize = 512;
        let Some((about, frame)) = body.split_first_chunk::<STATUS>() else {
            return;
        };
        let goes_on = about[GOES_ON] != 0;
        let is_piece = goes_on || self.is_skipping;
        self.is_skipping = goes_on;
        let is_whole = usize::from(half(about, SIZE)) == frame.len();
        let is_good = is_whole && about[HOW] & IS_WRONG == 0 && !is_piece;
        if !is_good || frame.len() < SHORTEST + CHECK {
            return;
        }
        if self.heard.len() >= MOST {
            self.heard.pop_front();
        }
        let strength = about[STRENGTH];
        let says = about[IS_NOT_LAST] == 0 && strength != NOTHING;
        self.heard.push_back(Arrival {
            frame: frame[..frame.len() - CHECK].to_vec(),
            strength: says.then_some(strength as i8),
        });
    }

    /// Sends a message by the way of the orders.
    fn say(&mut self, whom: u8, body: &[u8]) -> Result<(), B::Error> {
        let mut data = Vec::with_capacity(HEADER + body.len());
        data.extend([whom, 0]);
        data.extend((body.len() as u16).to_be_bytes());
        data.extend([0; 4]);
        data.extend(body);
        Ok(self.bus.send(ORDERS, &data)?)
    }

    /// Waits for what the program says when it starts, or when something is connected.
    fn greeted(&mut self, what: u16) -> Result<Vec<u8>, B::Error> {
        const PATIENCE: u64 = 1000;
        let start = self.bus.now();
        loop {
            if let Some(own) = self.greeting.take_if(|own| half(own, 0) == what) {
                return Ok(own);
            }
            let waited = self.bus.now().saturating_sub(start);
            if !self.listen()? {
                if waited > PATIENCE {
                    return Err(Failure::Silent);
                }
                self.bus.rest(waited);
            }
        }
    }

    /// Asks the program for something, and waits for it to say that it has done it.
    fn ask(&mut self, what: u16, body: &[u8]) -> Result<Vec<u8>, B::Error> {
        self.write_pending()?;
        self.ask_now(what, body)
    }

    fn ask_now(&mut self, what: u16, body: &[u8]) -> Result<Vec<u8>, B::Error> {
        const PATIENCE: u64 = 2000;
        if self.orders == 0 {
            return Err(Failure::Silent);
        }
        // Zero is never used.
        self.number = self.number.checked_add(1).unwrap_or(1);
        let number = self.number;
        let mut data = Vec::with_capacity(ORDER + body.len());
        data.extend(what.to_be_bytes());
        data.extend(number.to_be_bytes());
        data.extend(body);
        self.answer = None;
        self.say(self.orders, &data)?;
        let start = self.bus.now();
        loop {
            // Late answers to others do not count.
            if let Some((_, own)) = self.answer.take_if(|(own, _)| *own == number) {
                return Ok(own);
            }
            if self.has_fallen {
                return Err(Failure::Fallen);
            }
            let waited = self.bus.now().saturating_sub(start);
            if waited > PATIENCE {
                return Err(Failure::Silent);
            }
            if !self.listen()? {
                self.bus.rest(waited);
            }
        }
    }

    /// Writes the registers that are waiting, all together.
    fn write_pending(&mut self) -> Result<(), B::Error> {
        let all = core::mem::take(&mut self.pending);
        for some in all.chunks(TOGETHER) {
            let words = some.as_flattened().iter();
            let body: Vec<u8> = words.flat_map(|word| word.to_be_bytes()).collect();
            self.ask_now(order::WRITE, &body)?;
        }
        Ok(())
    }

    fn load(&mut self) -> Result<(), B::Error> {
        const OUT: u8 = 0x40;
        const LOAD: u8 = 0x30;
        const RUN: u8 = 0x31;
        const PLACE: usize = 0x50_1000;
        const START: usize = 0x90_3000;
        const START_7010: usize = 0x90_6000;
        const EACH: usize = 4096;
        /// What it has of memory.
        const MOST: usize = 160 * 1024;
        /// How its makers call the AR7010, which its program says.
        const NAME: &[u8] = b"magpie";
        if self.program.is_empty() || self.program.len() > MOST {
            return Err(Failure::File);
        }
        // With that of the other one, nobody knows what it would do.
        let is_7010 = is_7010(self.model);
        if self.program.windows(NAME.len()).any(|own| own == NAME) != is_7010 {
            return Err(Failure::File);
        }
        let start = if is_7010 { START_7010 } else { START };
        let ask = |what: u8, place: usize, size: usize| {
            let [low, high] = ((place >> 8) as u16).to_le_bytes();
            let [short, long] = (size as u16).to_le_bytes();
            [OUT, what, low, high, 0, 0, short, long]
        };
        for (part, place) in self.program.chunks_mut(EACH).zip((PLACE..).step_by(EACH)) {
            let size = part.len();
            self.bus.control(ask(LOAD, place, size), part)?;
        }
        self.bus.control(ask(RUN, start, 0), &mut [])?;
        Ok(())
    }

    /// Says to whom each thing goes.
    fn connect(&mut self) -> Result<(), B::Error> {
        const READY: u16 = 1;
        const CONNECT: [u8; 2] = [0, 2];
        const CONNECTED: u16 = 3;
        const DONE: [u8; 2] = [0, 4];
        const ROOM: [u8; 2] = [0, 5];
        const FOR_FRAMES: [u8; 2] = [2, 1];
        const FOR_ORDERS: [u8; 2] = [3, 4];
        const HOW_MANY: u8 = 33;
        const HOW_MANY_7010: u8 = 45;
        const LAST: u8 = 21;
        const ALL: [u16; 9] = [
            service::ORDERS,
            service::BEACONS,
            service::AFTER_BEACONS,
            service::POWER,
            service::MANAGEMENT,
            service::NORMAL,
            service::BACKGROUND,
            service::VIDEO,
            service::VOICE,
        ];
        self.greeted(READY)?;
        for which in ALL {
            let pipes = if which == service::ORDERS {
                FOR_ORDERS
            } else {
                FOR_FRAMES
            };
            let mut body = Vec::from(CONNECT);
            body.extend(which.to_be_bytes());
            body.extend([0; 2]);
            body.extend(pipes);
            body.extend([0; 2]);
            self.say(0, &body)?;
            let answer = self.greeted(CONNECTED)?;
            if half(&answer, 2) != which {
                return Err(Failure::Nonsense);
            }
            let Some(&[status, whom]) = answer.get(4..6) else {
                return Err(Failure::Nonsense);
            };
            if status != 0 {
                return Err(Failure::Refused);
            }
            if !(1..=LAST).contains(&whom) {
                return Err(Failure::Nonsense);
            }
            match which {
                service::ORDERS => self.orders = whom,
                service::MANAGEMENT => self.management = whom,
                service::NORMAL => self.queues[queue::NORMAL] = whom,
                service::BACKGROUND => self.queues[queue::BACKGROUND] = whom,
                service::VIDEO => self.queues[queue::VIDEO] = whom,
                service::VOICE => self.queues[queue::VOICE] = whom,
                _ => {}
            }
        }
        let mut body = Vec::from(ROOM);
        body.extend([
            1,
            if is_7010(self.model) {
                HOW_MANY_7010
            } else {
                HOW_MANY
            },
        ]);
        self.say(0, &body)?;
        self.say(0, &DONE)
    }

    /// Whether its program still works, and then leaves it as if it had just started.
    fn is_reused(&mut self) -> Result<bool, B::Error> {
        if !self.is_up || self.has_fallen {
            return Ok(false);
        }
        let (is_known, had_network) = (self.is_known, self.network.is_some());
        self.forget();
        let mut all = vec![
            (order::STOP_TELLING, vec![]),
            (order::EMPTY, vec![]),
            (order::STOP_LISTENING, vec![]),
        ];
        if had_network {
            all.push((order::REMOVE_NODE, vec![NETWORK_NODE]));
        }
        if is_known {
            all.push((order::REMOVE_NODE, vec![OWN_NODE]));
            all.push((order::REMOVE_SELF, OWN.to_vec()));
        }
        // If something fails half way, it starts from nothing.
        self.is_up = false;
        for (what, body) in all {
            match self.ask(what, &body) {
                Ok(_) => {}
                Err(failure @ Failure::Bus(_)) => return Err(failure),
                Err(_) => return Ok(false),
            }
        }
        self.is_up = true;
        Ok(true)
    }

    fn add_node(&mut self, node: u8, mac: Mac) -> Result<(), B::Error> {
        let is_own = node == OWN_NODE;
        let network = if is_own { [0; 6] } else { mac };
        let most: u16 = if is_own { 0xFFFF } else { 1 << 13 };
        let mut body = Vec::with_capacity(22);
        body.extend(mac);
        body.extend(network);
        body.extend([node, 0, is_own.into()]);
        body.extend([0; 4]);
        body.extend(most.to_be_bytes());
        body.push(0);
        self.ask(order::ADD_NODE, &body)?;
        Ok(())
    }

    fn set_speeds(&mut self, partner: &Partner) -> Result<(), B::Error> {
        const MOST: usize = 30;
        const IS_FASTER: u32 = 1 << 3;
        const HAS_TWO: u32 = 1 << 0;
        const HAS_SHORT_PAUSE: u32 = 1 << 2;
        const SIZE: usize = 72;
        let list = |all: &[u8]| {
            let mut own = [0; 1 + MOST];
            let count = all.len().min(MOST);
            own[0] = count as u8;
            own[1..=count].copy_from_slice(&all[..count]);
            own
        };
        let is_faster = !partner.faster.is_empty();
        let how = match (is_faster, partner.has_short_pause) {
            (false, _) => 0,
            (true, false) => IS_FASTER,
            (true, true) => IS_FASTER | HAS_SHORT_PAUSE,
        };
        let has_two = partner.faster.iter().any(|&which| which >= 8);
        let how = how | if has_two { HAS_TWO } else { 0 };
        let mut body = vec![NETWORK_NODE, 1, 0, 0];
        body.extend(how.to_be_bytes());
        body.extend(list(&partner.speeds));
        body.extend(list(&partner.faster));
        body.resize(SIZE, 0);
        self.ask(order::SET_SPEEDS, &body)?;
        Ok(())
    }

    fn set_mode(&mut self) -> Result<(), B::Error> {
        const FIVE: [u8; 2] = [0, 0];
        const TWO: [u8; 2] = [0, 1];
        let mode = if self.is_five { FIVE } else { TWO };
        self.ask(order::SET_MODE, &mode)?;
        Ok(())
    }
}

/// How this computer is said to be there: its number, that it is one of a network, its address, and from
/// which size on it asks before it speaks.
const OWN: [u8; 12] = [0, 1, 0, 0, 0, 0, 0, 0, 0, 0x09, 0, 0];

impl<B: Bus> Clock for Usb<B> {
    fn now(&self) -> u64 {
        self.bus.now()
    }

    fn rest(&mut self, waited: u64) {
        // If it is not there, it is seen in the next question.
        let _ = self.write_pending();
        self.bus.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        let _ = self.write_pending();
        self.bus.sleep(milliseconds);
    }
}

impl<B: Bus> Link for Usb<B> {
    type Error = B::Error;

    fn read(&mut self, register: u32) -> Result<u32, B::Error> {
        let answer = self.ask(order::READ, &register.to_be_bytes())?;
        let value = answer.first_chunk().ok_or(Failure::Nonsense)?;
        Ok(u32::from_be_bytes(*value))
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), B::Error> {
        self.pending.push([register, value]);
        if self.pending.len() >= TOGETHER {
            self.write_pending()?;
        }
        Ok(())
    }

    fn pause(&mut self, microseconds: u32) -> Result<(), B::Error> {
        // Each question takes at least two turns of the bus, of an eighth of a millisecond.
        const SHORT: u32 = 200;
        self.write_pending()?;
        if microseconds <= SHORT {
            self.read(AR_SREV)?;
        } else {
            self.bus.sleep(u64::from(microseconds.div_ceil(1000)));
        }
        Ok(())
    }

    fn prepare(&mut self) -> Result<(), B::Error> {
        self.write_pending()
    }

    fn open(&mut self) -> Result<(), B::Error> {
        if !self.is_known {
            self.set_mode()?;
            self.ask(order::BEGIN, &[])?;
        }
        self.ask(order::LISTEN, &[])?;
        self.write(AR_CR, AR_CR_RXE)
    }

    fn receive(&mut self) -> Result<Option<Arrival>, B::Error> {
        const MOST: usize = 64;
        self.write_pending()?;
        for _ in 0..MOST {
            if self.has_fallen {
                return Err(Failure::Fallen);
            }
            if let Some(arrival) = self.heard.pop_front() {
                return Ok(Some(arrival));
            }
            if !self.listen()? {
                break;
            }
        }
        Ok(self.heard.pop_front())
    }

    fn send(&mut self, outgoing: &Outgoing) -> Result<bool, B::Error> {
        const OF_DATA: u8 = 2;
        const WARNS: u32 = 1 << 0;
        const NO_KEY: u8 = 0xFF;
        self.write_pending()?;
        let frame = outgoing.frame;
        let free = (0..COOKIES).map(|more| (self.next + more) % COOKIES);
        let free = free.into_iter().find(|&at| self.sent[at].is_none());
        let Some(cookie) = free else {
            return Ok(false);
        };
        if !self.is_known || header(frame).is_none() {
            return Ok(false);
        }
        self.next = (cookie + 1) % COOKIES;
        let is_for_network = self.network.is_some_and(|own| frame[4..10] == own);
        let node = if is_for_network {
            NETWORK_NODE
        } else {
            OWN_NODE
        };
        let mut about = Vec::with_capacity(12);
        let whom = if is_data(frame) || frame[0] == kind::EMPTY {
            let flags = if outgoing.ways[0].warns { WARNS } else { 0 };
            about.extend([OF_DATA, node, 0, priority(frame).unwrap_or(0)]);
            about.extend(flags.to_be_bytes());
            about.extend([0, NO_KEY, cookie as u8, 0]);
            self.queues[outgoing.queue.min(queue::COUNT - 1)]
        } else {
            about.extend([node, 0, 0, 0, 0, NO_KEY, cookie as u8, 0]);
            self.management
        };
        let size = about.len() + frame.len();
        let mut data = Vec::with_capacity(TAG + HEADER + size);
        data.extend(((HEADER + size) as u16).to_le_bytes());
        data.extend(GOES.to_le_bytes());
        data.extend([whom, 0]);
        data.extend((size as u16).to_be_bytes());
        data.extend([0; 4]);
        data.extend(about);
        data.extend(frame);
        self.bus.send(FRAMES, &data)?;
        self.sent[cookie] = Some((outgoing.tag, self.bus.now()));
        Ok(true)
    }

    fn outcome(&mut self) -> Result<Option<Outcome>, B::Error> {
        /// After this, it is not going to say it.
        const LATE: u64 = 1500;
        if let Some(outcome) = self.finished.pop_front() {
            return Ok(Some(outcome));
        }
        let now = self.bus.now();
        let is_late = |own: &mut (u32, u64)| now.saturating_sub(own.1) > LATE;
        let mut all = self.sent.iter_mut();
        let lost = all.find_map(|own| own.take_if(is_late));
        Ok(lost.map(|(tag, _)| Outcome {
            tag,
            is_sent: false,
            way: WAYS - 1,
            failures: 0,
            answer: None,
        }))
    }

    fn waiting(&self) -> usize {
        self.sent.iter().flatten().count()
    }

    fn is_for(&mut self, model: Model) {
        self.model = model;
    }

    fn goes_to(&mut self, is_five: bool, speaks: u8) {
        (self.is_five, self.speaks) = (is_five, speaks);
    }

    fn begin(&mut self) -> Result<(), B::Error> {
        const RESTART: [u8; 4] = [0xFF; 4];
        /// What it takes to be as new.
        const WAIT: u64 = 100;
        /// The oldest program that speaks in this way.
        const OLDEST: (u16, u16) = (1, 3);
        const MOST: usize = 1024;
        if self.is_reused()? {
            return Ok(());
        }
        let has_been_up = self.has_been_up;
        self.is_up = false;
        self.orders = 0;
        self.forget();
        if has_been_up {
            self.bus.send(ORDERS, &RESTART)?;
            self.bus.sleep(WAIT);
        }
        // What it had said before does not count.
        for _ in 0..MOST {
            if self.bus.receive()?.is_none() {
                break;
            }
        }
        self.has_been_up = true;
        self.load()?;
        self.connect()?;
        self.is_up = true;
        let version = self.ask(order::VERSION, &[])?;
        let version = (half(&version, 0), half(&version, 2));
        if version.0 != OLDEST.0 || version < OLDEST {
            // The next time it is not taken as good.
            self.is_up = false;
            return Err(Failure::File);
        }
        Ok(())
    }

    fn quiet(&mut self) -> Result<(), B::Error> {
        if !self.is_known {
            self.ask(order::FORGET_HEARD, &[])?;
            return Ok(());
        }
        self.ask(order::STOP_TELLING, &[])?;
        self.ask(order::EMPTY, &[])?;
        self.ask(order::STOP_LISTENING, &[])?;
        self.sent.fill(None);
        self.finished.clear();
        self.heard.clear();
        self.is_skipping = false;
        Ok(())
    }

    fn go_on(&mut self, mac: Mac) -> Result<(), B::Error> {
        if self.is_known {
            self.set_mode()?;
        } else {
            // How many it takes in a row, and with which antennas it speaks.
            let limits = [0, 0, 0xFF, 0xFF, 0xFF, 0, self.speaks, 0];
            self.ask(order::SET_LIMITS, &limits)?;
            let mut own = OWN;
            own[2..8].copy_from_slice(&mac);
            self.ask(order::ADD_SELF, &own)?;
            self.add_node(OWN_NODE, mac)?;
            self.is_known = true;
        }
        self.ask(order::TELL, &[])?;
        Ok(())
    }

    fn meet(&mut self, partner: &Partner) -> Result<(), B::Error> {
        if self.network.is_some_and(|own| own != partner.mac) {
            self.part()?;
        }
        if self.network.is_none() {
            self.add_node(NETWORK_NODE, partner.mac)?;
            self.network = Some(partner.mac);
        }
        self.set_speeds(partner)
    }

    fn part(&mut self) -> Result<(), B::Error> {
        if self.network.take().is_some() {
            self.ask(order::REMOVE_NODE, &[NETWORK_NODE])?;
        }
        Ok(())
    }
}
