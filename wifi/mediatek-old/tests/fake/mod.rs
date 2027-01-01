//! A made-up chip of the MT76x2 family. It demands what the real ones need, written from what the
//! driver of Linux does, and it keeps what goes out.
#![allow(dead_code)]

pub mod board;
pub mod single;

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_mediatek_old::usb::{Bus, Usb};
use wifi_mediatek_old::{CONFIG, Chip, Clock, Link};

pub const OWN: Mac = [0, 0, 0, 0, 0, 1];

/// A card that there is: its chip, and what it has around it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Card {
    pub who: u32,
    /// Which bands it has, and whether the amplifiers of what is sent are inside.
    pub first: u16,
    /// Whether there are others for what is heard, and with what the power is corrected.
    pub second: u16,
}

pub const INSIDE_ALL: u16 = 0x0322;
pub const OUTSIDE_ALL: u16 = 0x0022;
pub const ONLY_TWO: u16 = 1 << 12;
pub const BY_POWER: u16 = 1 << 13;
pub const BY_HEAT: u16 = 1 << 1;
pub const HEARERS: u16 = 0b11 << 2;

const fn card(who: u32, first: u16, second: u16) -> Card {
    Card { who, first, second }
}

pub const BY_USB: [Card; 4] = [
    card(0x7612_0044, INSIDE_ALL, BY_POWER),
    card(0x7632_0044, OUTSIDE_ALL, HEARERS),
    card(0x7662_0022, INSIDE_ALL | ONLY_TWO, 0),
    card(0x7602_0011, OUTSIDE_ALL, BY_POWER | HEARERS),
];

impl Card {
    pub fn is_7612(&self) -> bool {
        self.who >> 16 == 0x7612
    }

    pub fn version(&self) -> u32 {
        self.who & 0xFFFF
    }

    pub fn has_five(&self) -> bool {
        self.first & ONLY_TWO == 0 && self.who >> 16 != 0x7630
    }

    pub fn has_ac(&self) -> bool {
        self.who != 0x7632_0044
    }

    fn inside(&self) -> [u8; 512] {
        if self.is_single() {
            return self.inside_single();
        }
        let mut inside = [0; 512];
        let mut half = |at: usize, value: u16| {
            inside[at..at + 2].copy_from_slice(&value.to_le_bytes());
        };
        half(0, 0x7662);
        half(4, 0);
        half(8, 0x0100);
        half(0x34, self.first);
        half(0x36, self.second);
        // How much what is heard is amplified: 4 in 2.4 GHz, and 3 and 5 in 5 GHz.
        half(0x44, 0x8384);
        half(0x48, 0x8500);
        half(0x4C, 0x8500);
        // Half a dB more with 40 MHz, and a whole one less with 80.
        half(0x50, 0xC1C1);
        half(0x52, 0x2282);
        half(0x54, 1 << 15 | 0x2822);
        for (at, slope) in [(0x56, 0x11), (0x5C, 0x12)] {
            half(at, 0x3000 | slope);
            half(at + 2, 0xC200 | 20);
            half(at + 4, 0);
        }
        for group in 0..6 {
            for (at, slope) in [(0x62, 0x21), (0x80, 0x22)] {
                let at = at + group * 5;
                inside[at..at + 5].copy_from_slice(&[slope, 0x40, 24, 0, 0]);
            }
        }
        let mut half = |at: usize, value: u16| {
            inside[at..at + 2].copy_from_slice(&value.to_le_bytes());
        };
        half(0x9E, 0x2283);
        // The slowest ones go louder.
        for at in (0xA0..0xB6).step_by(2) {
            half(at, 0xC0C6);
        }
        half(0xBE, 0x8200);
        half(0xF2, 0x0504);
        half(0xF4, 0x0504);
        half(0xF6, 20 << 8);
        half(0xF8, 0x9B << 8 | 24);
        half(0xFA, 0x9B9B);
        half(0xFC, 0x9B9B);
        half(0xFE, 0x9B9B);
        inside[0x138] = 7;
        inside
    }
}

/// The files, as those of the card but with other things inside.
pub fn patch() -> Vec<u8> {
    let body = (0..5000_u32).map(|at| (at * 7 % 251) as u8);
    b"20140408060640a\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"
        .iter()
        .copied()
        .chain(body)
        .collect()
}

pub fn program() -> Vec<u8> {
    let (code, data) = (20_000_u32, 9000_u32);
    let mut file = [code.to_le_bytes(), data.to_le_bytes()].concat();
    file.resize(32, 0);
    file.extend((0..code + data).map(|at| (at * 11 % 241) as u8));
    file
}

/// One of the files of `linux-firmware`, if they are at hand.
pub fn real(name: &str) -> Option<Vec<u8>> {
    let folder = std::env::var("WIFI_FIRMWARE").ok()?;
    let folder = std::path::Path::new(&folder);
    let places = [folder.join(name), folder.join("mediatek").join(name)];
    let found = places.iter().find_map(|place| std::fs::read(place).ok());
    Some(found.unwrap_or_else(|| panic!("{name} is not there")))
}

/// Something that has gone out.
#[derive(Clone, Debug)]
pub struct Sent {
    pub queue: usize,
    pub about: [u8; 20],
    pub frame: Vec<u8>,
}

impl Sent {
    pub fn speed(&self) -> u16 {
        u16::from_le_bytes([self.about[2], self.about[3]])
    }

    pub fn is_answered(&self) -> bool {
        self.about[4] & 1 != 0
    }

    pub fn is_in_row(&self) -> bool {
        self.about[0] & 1 << 4 != 0
    }
}

/// Where it is: whether in 5 GHz, the channel in the middle, and how wide.
pub type Where = (bool, u8, u8);

pub struct Fake {
    pub card: Card,
    pub inside: [u8; 512],
    pub registers: HashMap<u32, u32>,
    pub memory: HashMap<u32, u8>,
    pub time: u64,
    pub is_powered: bool,
    pub is_working: bool,
    /// Somebody else is touching the program that it has inside.
    pub is_taken: bool,
    /// How many times its program has been started, and that correction put.
    pub times_on: u32,
    pub times_corrected: u32,
    pub is_gone: bool,
    /// It does what it is told, but it does not say it.
    pub is_mute: bool,
    pub channels: Vec<Where>,
    /// The last one, with how its own channel is inside and whether it was only to look.
    pub place: Option<([u8; 4], bool)>,
    first_go: Option<[u8; 8]>,
    pub gains: Option<(u32, u32)>,
    pub configs: u32,
    pub measured: Vec<(u32, u32)>,
    pub corrected: Vec<[u8; 8]>,
    pub sent: Vec<Sent>,
    /// The speeds with which the network hears.
    pub hears: fn(u16) -> bool,
    pub news: VecDeque<(u32, u32)>,
    /// What arrives, with the input through which it does.
    pub arrivals: VecDeque<(usize, Vec<u8>)>,
    pub answers: VecDeque<(u32, Vec<u8>)>,
    /// Which program it expects, in those with a single antenna.
    pub program: Vec<u8>,
    /// Only in them, too.
    pub radio: single::Radio,
}

pub fn next(speed: u16) -> u16 {
    let number = speed & 0x3F;
    match (speed >> 13, number) {
        (_, 0) => speed,
        (2, 8) => speed - 8,
        (4, 16) => speed - 16,
        _ => speed - 1,
    }
}

impl Fake {
    pub fn new(card: Card) -> Self {
        Self {
            card,
            inside: card.inside(),
            registers: HashMap::new(),
            memory: HashMap::new(),
            time: 5000,
            is_powered: false,
            is_working: false,
            is_taken: false,
            times_on: 0,
            times_corrected: 0,
            is_gone: false,
            is_mute: false,
            channels: Vec::new(),
            place: None,
            first_go: None,
            gains: None,
            configs: 0,
            measured: Vec::new(),
            corrected: Vec::new(),
            sent: Vec::new(),
            hears: |_| true,
            news: VecDeque::new(),
            arrivals: VecDeque::new(),
            answers: VecDeque::new(),
            program: program(),
            radio: single::Radio::default(),
        }
    }

    pub fn now(&self) -> u64 {
        self.time
    }

    pub fn wait(&mut self, milliseconds: u64) {
        self.time += milliseconds;
    }

    pub fn register(&self, at: u32) -> u32 {
        self.registers.get(&at).copied().unwrap_or(0)
    }

    fn is_new(&self) -> bool {
        self.card.version() >= 0x22
    }

    fn patch_place(&self) -> (u32, u32) {
        if self.is_new() {
            (0x708, 1)
        } else {
            (0x730, 2)
        }
    }

    pub fn read(&mut self, at: u32) -> u32 {
        match at {
            0 => self.card.who,
            0x1000 if self.is_powered => self.card.who,
            0x1000 => 0,
            0x7BC if !self.card.is_single() => {
                u32::from(!std::mem::replace(&mut self.is_taken, true))
            }
            0x1718 => self.news.pop_front().map_or(0, |(value, _)| value),
            0x1798 => self.news.front().map_or(0, |&(_, more)| more),
            _ if self.card.is_single() => self.read_single(at),
            _ => self.register(at),
        }
    }

    pub fn write(&mut self, at: u32, value: u32) {
        assert_eq!(at % 4, 0, "{at:#x}");
        if self.card.is_single() {
            return self.write_single(at, value);
        }
        const PARTS: u32 = CONFIG | 0x148;
        let mut value = value;
        match at {
            0x7BC => {
                assert!(self.is_taken && value == 1);
                self.is_taken = false;
            }
            // The first bit is not for being written: it says whether it is corrected.
            0x708 => value = value & !1 | self.register(at) & 1,
            0x80 => {
                // Whatever it had is lost.
                (self.is_powered, self.is_working) = (false, false);
                self.registers.remove(&PARTS);
            }
            PARTS if value & 1 != 0 && self.register(at) & 1 == 0 => {
                assert_eq!(self.register(0x80) & 0b10_0111, 0b11);
                value |= 1 << 28 | 0b11 << 12;
            }
            0x530 => {
                let radio = self.register(CONFIG | 0x130);
                if radio & 0x3F00 != 0 {
                    assert_eq!(radio & 0x3_3F3F, 0x2_3B3B);
                    assert_eq!(self.register(PARTS) & 0xF7F_0FFE, 0xF00_0000);
                    assert_eq!(self.register(CONFIG | 0x80) & 1, 1);
                    self.is_powered = true;
                }
            }
            // The first ones are always there, and those of the bridge.
            0..0x300 => {}
            _ => assert!(
                self.is_powered || at & CONFIG != 0 || (0x700..0xB00).contains(&at),
                "{at:#x} is off"
            ),
        }
        self.registers.insert(at, value);
    }

    fn holds(&self, at: u32, what: &[u8]) -> bool {
        (at..)
            .zip(what)
            .all(|(at, byte)| self.memory.get(&at) == Some(byte))
    }

    /// It has been told that what corrects it is already there.
    pub fn correct(&mut self) {
        assert!(self.card.is_7612() || self.is_taken, "it is not its turn");
        assert!(self.holds(0x9_0000, &patch()[30..]));
        self.memory.clear();
        self.times_corrected += 1;
        let (at, bit) = self.patch_place();
        let value = self.register(at) | bit;
        self.registers.insert(at, value);
    }

    pub fn start_program(&mut self) {
        let (at, bit) = self.patch_place();
        assert_eq!(self.register(at) & bit, bit, "it is not corrected");
        let file = program();
        let data = 0x11_0000 + if self.is_new() { 0x800 } else { 0 };
        assert!(self.holds(0x8_0000, &file[32..20_032]));
        assert!(self.holds(data, &file[20_032..]));
        self.memory.clear();
        (self.is_working, self.times_on) = (true, self.times_on + 1);
        let value = self.register(0x730) | 1;
        self.registers.insert(0x730, value);
    }

    pub fn can_hear(&self) -> bool {
        self.is_working && self.register(0x1004) & 1 << 3 != 0
    }

    pub fn order(&mut self, about: u32, data: &[u8]) {
        if self.card.is_single() {
            let said = self.order_single(about, data);
            return self.answer(about, said);
        }
        assert!(self.is_working, "nobody hears it");
        assert_eq!(about & 0xF800_0000, 1 << 30 | 2 << 27);
        assert_eq!(about & 0xFFFF, data.len() as u32);
        let word = |at: usize| u32::from_le_bytes(*data[at * 4..].first_chunk().unwrap());
        let number = about >> 20 & 0x7F;
        match (number, data.len()) {
            (1, 8) => assert_eq!((word(0), word(1)), (1, 1)),
            (2, 8) => {
                assert_eq!((word(0), word(1) >> 31), (2, 1));
                self.configs = word(1);
            }
            (3, 8) => {
                assert_eq!(word(0) >> 31, 1);
                self.gains = Some((word(0) & 0xFF, word(1)));
            }
            (20, 8) => assert!([0x30, 0x31].contains(&word(0)) && word(1) == 0),
            (30, 8) => self.go(*data.first_chunk().unwrap()),
            (31, 8) => {
                assert!((1..=15).contains(&word(0)));
                self.measured.push((word(0), word(1)));
                let value = self.register(0x730) | 1 << 31;
                self.registers.insert(0x730, value);
            }
            (31, 12) => {
                assert_eq!(word(0), 10);
                self.corrected.push(*data[4..].first_chunk().unwrap());
            }
            other => panic!("{other:?}"),
        }
        let turn = about >> 16 & 0xF;
        assert_eq!(turn == 0, [1, 20].contains(&number));
        self.answer(about, vec![0; 4]);
    }

    fn answer(&mut self, about: u32, said: Vec<u8>) {
        let turn = about >> 16 & 0xF;
        if turn != 0 && !self.is_mute {
            // Something that is no longer waited for comes before.
            self.answers
                .push_back((((turn + 1) % 16) << 16, vec![0xEE; 8]));
            self.answers.push_back((turn << 16, said));
        }
    }

    fn go(&mut self, data: [u8; 8]) {
        assert_eq!(self.register(0x1004) & 0b1100, 0, "it is still speaking");
        let [center, is_search, width, zero, low, high, other, last] = data;
        assert_eq!([zero, low, high, last], [0, 2, 2, 0]);
        let Some(before) = self.first_go.take() else {
            assert_eq!(other, 0);
            self.first_go = Some(data);
            return;
        };
        assert_eq!(before[..6], data[..6]);
        let how = other.checked_sub(0xE0).unwrap();
        let is_five = match self.register(0x132C) & 0b110 {
            0b010 => true,
            0b100 => false,
            other => panic!("{other:#b}"),
        };
        assert_eq!(is_five, center > 14);
        assert!(self.card.has_five() || !is_five);
        self.channels.push((is_five, center, width));
        self.place = Some(([center, width, how, 0], is_search != 0));
        // Its program leaves these as they are at first in that channel.
        for at in [0x2320, 0x2324] {
            self.registers.insert(at, 0x1836_50F8);
        }
        for at in [0x2310, 0x2314] {
            self.registers.insert(at, 0x0020_0000);
        }
    }

    /// How much what is heard there is amplified before.
    fn gain(&self) -> i8 {
        let &(is_five, center, _) = self.channels.last().unwrap();
        if self.card.is_single() {
            return Card::gain_single(center) - if is_five { -2 } else { 2 };
        }
        match center {
            _ if self.card.second & HEARERS != 0 => 0,
            _ if !is_five => 4,
            ..=66 => 3,
            _ => 5,
        }
    }

    /// Something that comes through the air.
    pub fn hear(&mut self, signal: i8, frame: &[u8]) {
        self.hear_with(signal, frame, 0);
    }

    pub fn hear_with(&mut self, signal: i8, frame: &[u8], about: u32) {
        let filter = self.register(0x1400);
        let is_request = frame.first() == Some(&0x84);
        if !self.can_hear() || is_request && filter & 1 << 15 != 0 {
            return;
        }
        let mut body = frame.to_vec();
        let mut about = about;
        let is_control = frame.first().is_some_and(|first| first & 0x0C == 4);
        if let Some(size) = wifi_card::air::header(frame).filter(|_| !is_control)
            && size % 4 != 0
            && frame.len() > size
        {
            about |= 1 << 14;
            body.splice(size..size, [0xEE; 2]);
        }
        let mut packet = about.to_le_bytes().to_vec();
        packet.extend((0xFF | (frame.len() as u32) << 16).to_le_bytes());
        packet.extend([0; 4]);
        let heard = signal.saturating_add(self.gain());
        packet.extend(match self.card.is_single() {
            // There is no other antenna, whatever it says of it.
            true => [heard as u8, 0xF7, 0, 0],
            false => [heard.saturating_sub(9) as u8, heard as u8, 0, 0],
        });
        packet.extend([0; 16]);
        packet.extend(body);
        packet.resize(packet.len().next_multiple_of(4), 0);
        let mut whole = (packet.len() as u32).to_le_bytes().to_vec();
        whole.extend(packet);
        whole.extend([0; 4]);
        self.arrivals.push_back((0, whole));
    }

    pub fn send(&mut self, queue: usize, data: &[u8]) {
        assert_eq!(self.register(0x1004) & 1 << 2, 1 << 2, "it does not speak");
        let about: [u8; 20] = *data.first_chunk().unwrap();
        if self.card.is_single() {
            self.check_power();
        }
        let size = usize::from(u16::from_le_bytes([about[6], about[7]]));
        let mut frame = data[20..].to_vec();
        let header = wifi_card::air::header(&frame).unwrap_or(size);
        if header % 4 != 0 && size > header {
            assert_eq!(frame.drain(header..header + 2).collect::<Vec<_>>(), [0, 0]);
        }
        assert!((size..size + 4).contains(&frame.len()));
        frame.truncate(size);
        // Nobody else gives it a number, and it is for whom it says.
        assert_eq!(about[4] & 0b10, 0);
        assert_eq!(about[4] & 1 == 0, frame[4] & 1 != 0);
        let network = [self.register(0x1808), self.register(0x180C)];
        let network: Vec<u8> = network.into_iter().flat_map(u32::to_le_bytes).collect();
        let is_known = frame[4..10] == network[..6];
        assert_eq!(about[5], if is_known { 1 } else { 0xFF });
        assert_eq!((about[16], about[18]), (0, 0));

        let speed = u16::from_le_bytes([about[2], about[3]]);
        let is_old = speed >> 13 < 2;
        let antennas = match self.card.version() {
            _ if self.card.is_single() => 0,
            0x33.. => 0x13,
            0x22.. if is_old => 0x93,
            _ => 0,
        };
        assert_eq!(about[17], antennas);
        if about[19] != 0 {
            let mut last = speed & !(1 << 6 | 1 << 9);
            if speed >> 13 == 0 {
                last &= !8;
            }
            let mut tries = 0;
            while !(self.hears)(last) && tries < 15 {
                last = next(last);
                tries += 1;
            }
            let is_sent = (self.hears)(last);
            let how = 1 | 1 << 7 | u32::from(is_sent) << 5 | u32::from(about[0] >> 4 & 1) << 6;
            let value = how | u32::from(about[5]) << 8 | u32::from(last) << 16;
            self.news
                .push_back((value, tries | u32::from(about[19]) << 8));
        }
        self.sent.push(Sent {
            queue,
            about,
            frame,
        });
    }

    /// Of which network it answers the frames, and how it knows it.
    pub fn network(&self) -> [u32; 4] {
        let last = self.register(0x1094) & 0xFFFF;
        [
            self.register(0x1090),
            last,
            self.register(0x1808),
            self.register(0xA804),
        ]
    }
}

#[derive(Debug, PartialEq)]
pub struct Broken;

/// The way by USB.
pub struct Wire<const SINGLE: bool = false>(pub Rc<RefCell<Fake>>);

impl<const SINGLE: bool> Clock for Wire<SINGLE> {
    fn now(&self) -> u64 {
        self.0.borrow().time
    }

    fn rest(&mut self, waited: u64) {
        assert!(waited < 60_000);
        self.0.borrow_mut().time += 1;
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.0.borrow_mut().time += milliseconds;
    }
}

impl Fake {
    /// What has to be so for something to come in for its memory.
    fn can_load(&self) -> bool {
        let port = self.register(CONFIG | 0x9018);
        let known = [
            (0x800, 1),
            (0x9A0, 0x40_0230),
            (0x9A4, 1),
            (0x9C4, 0x44),
            (0xA6C, 3),
        ];
        known.iter().all(|&(at, value)| self.register(at) == value)
            && port == 0b11 << 22 | 0x20
            && (!self.card.is_single() || self.can_load_single())
    }
}

impl<const SINGLE: bool> Bus for Wire<SINGLE> {
    type Error = Broken;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        let [kind, order, a, b, c, d, low, high] = request;
        let at = u32::from_le_bytes([c, d, a, b]);
        assert_eq!(usize::from(u16::from_le_bytes([low, high])), data.len());
        assert!(data.len() <= 64);
        match (kind, order) {
            (0xC0, 0x07 | 0x47 | 0x09) => {
                assert_eq!(data.len(), 4);
                let value = match order {
                    0x07 => fake.read(at),
                    0x47 => fake.read(CONFIG | at),
                    _ => {
                        assert!(!fake.radio.is_only_there, "it is not there");
                        let four = fake.inside[at as usize..].first_chunk().unwrap();
                        u32::from_le_bytes(*four)
                    }
                };
                data.copy_from_slice(&value.to_le_bytes());
            }
            (0x40, 0x06) => {
                assert!(!data.is_empty() && data.len().is_multiple_of(4));
                for (at, four) in (at..).step_by(4).zip(data.as_chunks().0) {
                    fake.write(at, u32::from_le_bytes(*four));
                }
            }
            (0x40, 0x46) => {
                assert_eq!(data.len(), 4);
                let value = u32::from_le_bytes(*data.first_chunk().unwrap());
                fake.write(CONFIG | at, value);
            }
            (0x40, 0x42) => {
                assert!(data.is_empty());
                // Half of a register.
                let (at, value) = (at & 0xFFFF, at >> 16);
                let whole = at & !2;
                let shift = (at & 2) * 8;
                let before = fake.register(whole) & !(0xFFFF << shift);
                fake.registers.insert(whole, before | value << shift);
            }
            (0x40, 0x01) => match (at, data.len()) {
                (0x01_0000, 0) => fake.memory.clear(),
                (0x12_0000, 0) => fake.start_program(),
                (0x12_0000, 64) => fake.start_single(Some(data)),
                other => panic!("{other:?}"),
            },
            (0x20, 0x01) => {
                assert_eq!(at, 0x12_0000);
                match data {
                    [0x6F, 0xFC, 8, 1, 0x20, 4, 0, 0, 0, 9, 0] => {}
                    [0x6F, 0xFC, 5, 1, 7, 1, 0, 4] => fake.correct(),
                    other => panic!("{other:x?}"),
                }
            }
            other => panic!("{other:x?}"),
        }
        Ok(data.len())
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result<(), Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        let (first, rest) = data.split_first_chunk().unwrap();
        let about = u32::from_le_bytes(*first);
        let (body, end) = rest.split_last_chunk::<4>().unwrap();
        assert_eq!((body.len() % 4, end), (0, &[0; 4]));
        if output != 0 {
            assert_ne!(fake.register(CONFIG | 0x9018) & 1 << 23, 0);
            assert_eq!(about, body.len() as u32 | 1 << 19 | 1 << 24 | 2 << 25);
            fake.send(output - 1, body);
        } else if fake.is_working {
            fake.order(about, body);
        } else {
            assert!(fake.can_load());
            assert_eq!(about & !0xFFFF, 1 << 30 | 2 << 27);
            assert_eq!(fake.register(0x234), (body.len() as u32) << 16);
            let at = fake.register(0x230);
            let size = (about & 0xFFFF) as usize;
            assert!(size <= body.len());
            fake.memory.extend((at..).zip(body[..size].iter().copied()));
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<(usize, Vec<u8>)>, Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        if let Some(packet) = fake.arrivals.pop_front() {
            assert_ne!(fake.register(CONFIG | 0x9018) & 1 << 22, 0);
            return Ok(Some(packet));
        }
        let answer = fake.answers.pop_front();
        Ok(answer.map(|(about, said)| (1, [&about.to_le_bytes()[..], &said, &[0; 4]].concat())))
    }
}

/// Each one of the ways, with the cards that there are of it.
pub trait Reach: Link + Sized {
    const CARDS: &[Card];
    fn new(fake: Rc<RefCell<Fake>>) -> Self;
}

impl Reach for Usb<Wire<true>> {
    const CARDS: &[Card] = &single::SINGLE_BY_USB;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Usb::new(Wire(fake))
    }
}

impl Reach for Usb<Wire> {
    const CARDS: &[Card] = &BY_USB;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Usb::new(Wire(fake))
    }
}

pub fn off<L: Reach>(card: Card) -> (Chip<L>, Rc<RefCell<Fake>>) {
    let fake = Rc::new(RefCell::new(Fake::new(card)));
    (Chip::new(L::new(fake.clone())), fake)
}

pub fn started<L: Reach>(card: Card) -> (Chip<L>, Rc<RefCell<Fake>>)
where
    L::Error: std::fmt::Debug,
{
    let (mut chip, fake) = off::<L>(card);
    chip.start(&patch(), &program()).unwrap();
    (chip, fake)
}
