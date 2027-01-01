//! A made-up chip of the RT2800 family. It demands what the real ones need, written from what the
//! driver of Linux does, and it keeps what goes out.
#![allow(dead_code)]

pub mod board;
pub mod first;
pub mod old;
pub mod slots;

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_ralink::usb::{Bus, Usb};
use wifi_ralink::{Chip, Clock, Link, Model};

#[path = "../../src/tables.rs"]
mod tables;

pub const OWN: Mac = [2, 0, 0, 0, 0, 1];
pub const RANDOM: Mac = [0x41, 1, 2, 3, 4, 5];

/// A card that there is: its chip, its radio, and with how many antennas it sends and hears.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Card {
    pub model: Model,
    pub who: u32,
    pub radio: u16,
    pub sends: u8,
    pub hears: u8,
}

const fn card(model: Model, who: u32, radio: u16, sends: u8, hears: u8) -> Card {
    Card {
        model,
        who,
        radio,
        sends,
        hears,
    }
}

pub const BY_USB: [Card; 11] = [
    card(Model::Rt2870, 0x2860_0101, 1, 1, 2),
    card(Model::Rt2870, 0x2872_0200, 2, 2, 2),
    card(Model::Rt2870, 0x3070_0200, 5, 1, 1),
    card(Model::Rt2870, 0x3070_0201, 5, 1, 1),
    card(Model::Rt2870, 0x3071_0211, 8, 2, 2),
    card(Model::Rt2870, 0x3572_0221, 9, 2, 2),
    card(Model::Rt2870, 0x5390_0502, 0x5370, 1, 1),
    card(Model::Rt2870, 0x5390_1502, 0x5370, 1, 1),
    card(Model::Rt2870, 0x5392_0222, 0x5372, 2, 2),
    card(Model::Rt2870, 0x5592_0222, 0xF, 2, 2),
    card(Model::Rt2870, 0x3071_0210, 6, 1, 1),
];

impl Card {
    pub fn kind(&self) -> u32 {
        self.who >> 16
    }

    pub fn has_five(&self) -> bool {
        match self.model {
            Model::Rt73 => [1, 3].contains(&self.radio),
            _ if self.is_first() => false,
            _ if self.is_61() => [1, 2].contains(&self.radio),
            _ => [2, 4, 9].contains(&self.radio) || self.kind() == 0x5592,
        }
    }

    pub fn is_61(&self) -> bool {
        matches!(self.model, Model::Rt2561 | Model::Rt2561s | Model::Rt2661)
    }

    fn is_first(&self) -> bool {
        matches!(self.model, Model::Rt2570 | Model::Rt2560 | Model::Rt2460)
    }

    fn is_73(&self) -> bool {
        self.model == Model::Rt73 || self.is_61()
    }

    pub fn is_slow(&self) -> bool {
        self.radio == 6
    }

    fn is_old(&self) -> bool {
        [0x2860, 0x2872].contains(&self.kind())
    }

    fn is_new(&self) -> bool {
        [0x3290, 0x5390, 0x5392].contains(&self.kind())
    }

    /// How much goes before what is sent, and before what arrives.
    fn about(&self) -> (usize, usize) {
        match self.kind() {
            0x5592 => (20, 24),
            _ => (16, 16),
        }
    }
}

/// The power of each speed: all of them different enough.
pub const POWERS: [u16; 9] = [
    0x6677, 0x4456, 0x3344, 0x5566, 0x2334, 0x4455, 0x1223, 0x0000, 0x0000,
];

/// What is written inside a card.
pub fn inside(card: Card) -> [u8; 512] {
    if card.is_73() {
        return old::inside(card);
    }
    if card.is_first() {
        return first::inside(card);
    }
    let mut words = [0xFFFF_u16; 256];
    words[0] = if card.is_new() { card.radio } else { 0x3070 };
    for (word, two) in words[2..5].iter_mut().zip(OWN.as_chunks().0) {
        *word = u16::from_le_bytes(*two);
    }
    let radio = if card.is_new() { 0 } else { card.radio };
    words[0x1A] = radio << 8 | u16::from(card.sends) << 4 | u16::from(card.hears);
    // It has a switch.
    words[0x1B] = 1;
    words[0x1D] = 0x0120;
    (words[0x1E], words[0x1F], words[0x20]) = (0x5555, 0x2221, 0xA9F8);
    words[0x22] = 0x0203;
    (words[0x23], words[0x24]) = (0x0201, 0x0403);
    (words[0x25], words[0x26]) = (0x0402, 0x0501);
    words[0x27] = 0xFFFF;
    for word in &mut words[0x29..0x37] {
        *word = 0x0A0B;
    }
    for word in &mut words[0x3C..0x6A] {
        *word = 0x0706;
    }
    words[0x6F..0x78].copy_from_slice(&POWERS);
    // One of its own for the baseband.
    words[0x78] = 0x4A21;
    let mut all = [0; 512];
    for (two, word) in all.chunks_mut(2).zip(words) {
        two.copy_from_slice(&word.to_le_bytes());
    }
    all
}

pub fn sum(part: &[u8]) -> [u8; 2] {
    let mut sum = 0xFFFF_u16;
    for &byte in part {
        sum ^= u16::from(byte);
        for _ in 0..8 {
            sum = if sum & 1 != 0 {
                sum >> 1 ^ 0x8408
            } else {
                sum >> 1
            };
        }
    }
    sum.to_le_bytes()
}

/// A file with its programs, each one with its sum.
pub fn file(model: Model) -> Vec<u8> {
    if model == Model::Rt73 {
        return old::file();
    }
    if !model.needs_firmware() {
        return Vec::new();
    }
    if matches!(model, Model::Rt2561 | Model::Rt2561s | Model::Rt2661) {
        return old::file_of(8192);
    }
    let (each, count) = match model {
        Model::Rt2860 => (8192, 1),
        Model::Rt3290 => (4096, 1),
        _ => (4096, 2),
    };
    let program = |which: usize| {
        let mut part: Vec<u8> = (0..each - 2).map(|at| (at * 7 + which) as u8).collect();
        let sum = sum(&part);
        part.extend(sum);
        part
    };
    (0..count).flat_map(program).collect()
}

/// What has gone out, with what was said of it.
#[derive(Clone, Debug)]
pub struct Sent {
    pub frame: Vec<u8>,
    pub queue: usize,
    pub first: u32,
    pub second: u32,
    /// Which channel, by its frequency.
    pub at: u32,
}

impl Sent {
    pub fn speed(&self) -> u16 {
        (self.first >> 16) as u16
    }
}

pub struct Fake {
    pub card: Card,
    time: u64,
    pub inside: [u8; 512],
    pub registers: HashMap<u16, u32>,
    pub base: [u8; 256],
    pub second: [u8; 256],
    pub radio: [u8; 64],
    pub old_radio: [u32; 8],
    /// How many times each value was tuned in an old radio: with its bit and without it.
    old_steps: Vec<bool>,
    /// And each second number that the first ones were told.
    seconds: Vec<u32>,
    needs_tuning: bool,
    pub memory: HashMap<u16, u8>,
    pub is_working: bool,
    pub times_on: u32,
    pub told: Vec<(u8, [u8; 3])>,
    /// Where it has been, by the frequency.
    pub channels: Vec<u32>,
    pub sent: Vec<Sent>,
    pub news: VecDeque<u32>,
    pub arrivals: VecDeque<Vec<u8>>,
    /// The network hears the speeds for which it says so.
    pub hears: fn(u16) -> bool,
    pub is_gone: bool,
    /// It does not answer the first so many requests.
    pub is_deaf: u32,
    /// Its program does not start so many times.
    pub is_wrong: u32,
    pub outputs: usize,
    pub packet: usize,
    pub is_allowed: bool,
    /// The file that it has been given.
    pub file: Vec<u8>,
    /// Which registers have been written, in order.
    pub writes: Vec<u16>,
    /// Which note what is going out is in.
    pub tag: u32,
}

pub const PROGRAM: u16 = 0x3000;

impl Fake {
    pub fn new(card: Card) -> Self {
        let mut registers = HashMap::new();
        let who = if card.kind() == 0x3290 { 0 } else { 0x1000 };
        registers.insert(who, card.who);
        registers.insert(0x1000, card.who);
        registers.insert(0x3000, card.who);
        if card.is_first() {
            let who = if card.model == Model::Rt2570 {
                0x400
            } else {
                0
            };
            registers = HashMap::from([(who, card.who)]);
        }
        Self {
            card,
            time: 1000,
            inside: inside(card),
            registers,
            base: [0x55; 256],
            second: [0; 256],
            radio: [0; 64],
            old_radio: [0; 8],
            old_steps: Vec::new(),
            seconds: Vec::new(),
            needs_tuning: false,
            memory: HashMap::new(),
            is_working: false,
            times_on: 0,
            told: Vec::new(),
            channels: Vec::new(),
            sent: Vec::new(),
            news: VecDeque::new(),
            arrivals: VecDeque::new(),
            hears: |_| true,
            is_gone: false,
            is_deaf: 0,
            is_wrong: 0,
            outputs: 6,
            packet: 512,
            is_allowed: true,
            file: file(card.model),
            writes: Vec::new(),
            tag: 0,
        }
    }

    pub fn now(&self) -> u64 {
        self.time
    }

    pub fn wait(&mut self, milliseconds: u64) {
        self.time += milliseconds;
    }

    pub fn register(&self, at: u16) -> u32 {
        self.registers.get(&at).copied().unwrap_or(0)
    }

    pub fn read(&mut self, at: u16) -> u32 {
        assert_eq!(at % 4, 0, "{at:#x}");
        match at {
            0x228 => self.register(at) & !4 | u32::from(self.is_allowed) << 2,
            // The noise of the converters, and nothing that is busy.
            0x1200 => 0,
            0x1718 => self.news.pop_front().unwrap_or(0),
            _ => self.register(at),
        }
    }

    /// The network that it has been told that is its own.
    pub fn network(&self) -> [u32; 2] {
        if self.card.is_first() {
            return self.network_first();
        }
        let first = match self.card.model {
            _ if self.card.is_73() => 0x3010,
            _ => 0x1010,
        };
        [self.register(first), self.register(first + 4) & 0xFFFF]
    }

    pub fn write(&mut self, at: u16, value: u32) {
        assert_eq!(at % 4, 0, "{at:#x}");
        self.writes.push(at);
        const BUSY: u32 = 1 << 17;
        match at {
            0x101C => {
                assert!(self.is_working, "the baseband needs the program");
                assert!(value & BUSY != 0 && value & 1 << 19 != 0);
                let which = (value >> 8) as u8;
                if value & 1 << 16 != 0 {
                    let read = self.read_base(which);
                    self.registers
                        .insert(at, value & !BUSY & !0xFF | u32::from(read));
                } else {
                    self.write_base(which, value as u8);
                }
            }
            0x500 => {
                assert!(self.is_working && !self.card.is_old() && value & BUSY != 0);
                let which = (value >> 8 & 0xFF) as usize;
                assert!(which < 64);
                if value & 1 << 16 != 0 {
                    self.write_radio(which, value as u8);
                } else {
                    let read = u32::from(self.radio[which]);
                    self.registers.insert(at, value & !BUSY & !0xFF | read);
                }
            }
            0x1020 => {
                assert!(self.is_working && self.card.is_old() && value & 1 << 31 != 0);
                self.write_old_radio(value & 0x7FFF_FFFF);
            }
            0x404 => {
                let mail = self.register(0x7010).to_le_bytes();
                // It is put there before it is told, and then it is taken from there.
                assert_eq!(mail[3], 1);
                assert!(self.is_working);
                self.told.push((value as u8, [mail[2], mail[0], mail[1]]));
                self.registers.insert(0x7010, 0);
                if ![0, 0xFF].contains(&mail[2]) {
                    self.registers.insert(0x7014, !0xFF | u32::from(mail[2]));
                }
                if value == 0x74 {
                    self.radio[17] = mail[0];
                }
            }
            0x1004 => self.set_works(value),
            0x1314..=0x1324 => {
                self.check_powers(at, value);
                self.registers.insert(at, value);
            }
            _ => {
                self.registers.insert(at, value);
            }
        }
    }

    /// Nothing goes out with more power than what was measured.
    fn check_powers(&self, at: u16, value: u32) {
        let first = usize::from(at - 0x1314) / 2;
        let word = |at: usize| {
            let at = (0x6F + at) * 2;
            u16::from_le_bytes([self.inside[at], self.inside[at + 1]])
        };
        for nibble in 0..8 {
            let own = value >> (nibble * 4) & 0xF;
            let two = first + nibble / 4;
            let most = if two < 9 {
                word(two) >> (nibble % 4 * 4) & 0xF
            } else {
                0
            };
            assert!(own <= u32::from(most), "{at:#x}: {value:#x}");
        }
    }

    fn set_works(&mut self, value: u32) {
        const HEARS: u32 = 1 << 3;
        let before = self.register(0x1004);
        if value & 0b11 == 0b11 {
            // Everything of this part is lost.
            self.registers
                .retain(|at, _| !(0x1010..0x1700).contains(at));
        }
        self.registers.insert(0x1004, value);
        if value & HEARS != 0
            && before & HEARS == 0
            && let Some(frequency) = self.frequency()
        {
            assert!(
                !self.needs_tuning,
                "it has not been tuned: {:x?}",
                self.card
            );
            self.check_band(frequency > 4000);
            self.channels.push(frequency);
        }
    }

    /// Everything has to agree with the band.
    fn check_band(&self, is_five: bool) {
        let band = self.register(0x132C) & 0b111;
        assert_eq!(band, if is_five { 0b010 } else { 0b100 });
        let pins = self.register(0x1328);
        let first = if is_five { 1 } else { 2 };
        let senders = if self.card.sends == 2 {
            first * 5
        } else {
            first
        };
        assert_eq!(pins & 0xF, senders, "{pins:#x}");
        let hears = if self.card.hears == 2 { 0xF00 } else { 0x300 };
        assert_eq!(pins & 0xF_FF00, 0x5_0000 | hears);
        assert_eq!(self.base[4] & 0x18, 0, "it is wide");
        let antennas = |count: u8, one: u8| if count == 2 { one } else { 0 };
        assert_eq!(self.base[1] & 0x18, antennas(self.card.sends, 0x10));
        assert_eq!(self.base[3] & 0x18, antennas(self.card.hears, 0x08));
    }

    fn read_base(&mut self, at: u8) -> u8 {
        match at {
            0 => 0x28,
            // The filter that is being measured: what comes in from outside grows with its width.
            55 => match self.base[24] {
                0 => 0x60,
                _ => 0x38 + (self.radio[24] & 0x1F),
            },
            196 => self.second[usize::from(self.base[195])],
            _ => self.base[usize::from(at)],
        }
    }

    fn write_base(&mut self, at: u8, value: u8) {
        self.base[usize::from(at)] = value;
        if at == 196 {
            assert_eq!(self.card.kind(), 0x5592);
            self.second[usize::from(self.base[195])] = value;
        }
    }

    fn write_radio(&mut self, at: usize, value: u8) {
        self.radio[at] = value;
        let kind = self.card.kind();
        let (place, tunes, bit) = match kind {
            0x3290 | 0x5390 | 0x5392 | 0x5592 => (8, 3, 0x80),
            _ => (2, 7, 0x01),
        };
        if at == place {
            self.needs_tuning = true;
        } else if at == tunes && value & bit != 0 {
            self.needs_tuning = false;
        }
    }

    fn write_old_radio(&mut self, value: u32) {
        // Each one says which one it is in its value.
        let place = tables::CHANNELS_OLD.iter().any(|(_, own)| own[0] == value);
        if place {
            self.old_radio = [value, 0, 0, 0, 0, 0, 0, 0];
            return;
        }
        let at = self.old_radio.iter().position(|&one| one == 0).unwrap();
        self.old_radio[at] = value;
        if at == 3 {
            self.old_steps.push(self.old_radio[2] & 4 != 0);
            let last = self.old_steps.last_chunk() == Some(&[false, true, false]);
            self.needs_tuning = !last;
        }
    }

    /// Where the radio is, from what it has been told.
    fn frequency(&self) -> Option<u32> {
        // While it does not have a band it is as it was turned on.
        if self.register(0x132C) & 0b110 == 0 {
            return None;
        }
        let radio = |at: usize| u32::from(self.radio[at]);
        let from = |n: u32, r: u32, k: u32| {
            if r == 2 { n * 10 + k } else { n * 60 + k * 5 }
        };
        match self.card.kind() {
            0x2860 | 0x2872 => {
                // Without what is about antennas and power.
                let [_, second, third, fourth, ..] = self.old_radio;
                let find = |(_, own): &&(u8, [u32; 4])| {
                    const ANTENNAS: u32 = 1 << 6 | 1 << 14 | 1 << 17;
                    (own[1] ^ second) & !ANTENNAS == 0
                        && (own[2] ^ third) & !0x3E04 == 0
                        && (own[3] ^ fourth) & !0x1F_87C0 == 0
                };
                let found = tables::CHANNELS_OLD.iter().find(find)?;
                assert_eq!(fourth >> 15 & 0x3F, 0x20, "its crystal");
                Some(frequency(found.0))
            }
            0x3290 | 0x5390 | 0x5392 => {
                (radio(8) != 0).then(|| from(radio(8), radio(11) & 3, radio(9)))
            }
            0x5592 => {
                let is_five = self.register(0x132C) & 2 != 0;
                let whole = radio(8) | (radio(9) >> 4 & 1) << 8;
                let part = radio(9) & 0xF;
                let base = if is_five {
                    (whole * 12 + part) * 5 / 2
                } else {
                    (whole * 10 + part) / 2
                };
                let is_fast = self.register(0x5E8) >> 31 != 0;
                (whole != 0).then(|| if is_fast { base * 2 } else { base })
            }
            _ => {
                let (n, r) = (radio(2), radio(6) & 3);
                (n > 0x50 && self.register(0x132C) != 0).then(|| from(n, r, radio(3) & 0xF))
            }
        }
    }

    /// Whether what is sent and what arrives can move.
    pub fn moves(&self) -> bool {
        self.is_working
            && self.register(0x208) & 0b101 == 0b101
            && self.register(0x1004) & 0b1100 == 0b1100
    }

    /// The network sends something. `heard` is what the first antenna says of it.
    pub fn hear(&mut self, heard: u8, frame: &[u8]) {
        self.hear_with(heard, frame, 0);
    }

    pub fn hear_with(&mut self, heard: u8, frame: &[u8], more: u32) {
        if self.card.is_73() {
            return self.hear_old(heard, frame, more);
        }
        if self.card.is_first() {
            return self.hear_first(heard, frame, more);
        }
        if self.register(0x1004) & 0b1000 == 0 {
            return;
        }
        const LEAVES_OUT: u32 = 0x1_3F97;
        assert_eq!(self.register(0x1400) & 0x1_FFFF, LEAVES_OUT);
        let header = wifi_card::air::header(frame).unwrap_or(frame.len());
        let (header, body) = frame.split_at(header.min(frame.len()));
        let mut all = vec![0; self.card.about().1];
        all[2..4].copy_from_slice(&(frame.len() as u16).to_le_bytes());
        all[8..11].copy_from_slice(&[heard, heard + 5, 0]);
        all.extend(header);
        let mut about = more;
        if header.len() % 4 != 0 && !body.is_empty() {
            all.extend([0xEE; 2]);
            about |= 1 << 14;
        }
        all.extend(body);
        all.resize(all.len().next_multiple_of(4), 0xEE);
        let size = (all.len() as u32).to_le_bytes();
        let packet = [&size[..], &all, &about.to_le_bytes()].concat();
        self.arrivals.push_back(packet);
    }

    /// Something goes out: what goes before it, and the frame with what it has in the middle.
    pub fn send(&mut self, queue: usize, about: &[u8], whole: &[u8]) {
        assert!(self.moves());
        let word = |at: usize| u32::from_le_bytes(*about[at..].first_chunk().unwrap());
        let (first, second) = (word(0), word(4));
        assert!(about[8..].iter().all(|&byte| byte == 0));
        let size = (second >> 16 & 0xFFF) as usize;
        let header = wifi_card::air::header(whole).unwrap();
        let mut frame = whole.to_vec();
        if size > header && header % 4 != 0 {
            assert_eq!(frame.drain(header..header + 2).as_slice(), [0, 0]);
        }
        assert!(frame.len() >= size && frame.len() - size < 4);
        assert!(frame[size..].iter().all(|&byte| byte == 0));
        frame.truncate(size);
        let is_answered = second & 1 != 0;
        assert_eq!(is_answered, frame[4] & 1 == 0);
        assert_eq!(second & 2, 0, "it numbers it");
        let to = (second >> 8) as u8;
        let known: Vec<u8> = [0, 4]
            .iter()
            .flat_map(|more| {
                self.register(0x1800 + u16::from(to) * 8 + more)
                    .to_le_bytes()
            })
            .collect();
        if to != 0 {
            assert_eq!((to, &known[..6]), (33, &frame[4..10]));
            assert_eq!(self.register(0x6800 + 33 * 4), 0, "it would encrypt it");
        }
        let at = self.frequency().unwrap();
        let speed = (first >> 16) as u16;
        assert!(at < 4000 || speed >> 14 != 0, "802.11b in 5 GHz");
        assert_eq!(first & 0x0F, 0);
        let sent = Sent {
            frame,
            queue,
            first,
            second,
            at,
        };
        self.answer(&sent);
        self.sent.push(sent);
    }

    /// Says what became of it, if it was asked to. It tries again with the speeds before.
    fn answer(&mut self, sent: &Sent) {
        /// It does not keep more.
        const MOST: usize = 16;
        let tag = sent.second >> 28;
        if tag == 0 || self.news.len() >= MOST {
            return;
        }
        let mut speed = sent.speed();
        let mut is_heard = false;
        for _ in 0..8 {
            is_heard = (self.hears)(speed);
            if is_heard || matches!(speed & 0x7F, 0 | 8) {
                break;
            }
            speed -= 1;
        }
        let is_in_row = sent.first >> 4 & 1;
        let news = 1 | tag << 1 | u32::from(is_heard) << 5 | is_in_row << 6 | 1 << 7;
        self.news.push_back(news | 33 << 8 | u32::from(speed) << 16);
    }

    /// Its program starts, if it is the one that it has to be.
    pub fn start_program(&mut self, place: u16) {
        let whole = self.file.clone();
        let each = if self.card.model == Model::Rt2860 {
            8192
        } else {
            4096
        };
        let needs_first = [0x2860, 0x2872, 0x3070].contains(&self.card.kind());
        let from = if needs_first || whole.len() == each {
            0
        } else {
            each
        };
        let is_so = (0..each)
            .all(|at| self.memory.get(&(place + at as u16)).copied() == Some(whole[from + at]));
        assert!(is_so, "it is not its program");
        self.times_on += 1;
        // Whatever the radio and the baseband had is not counted on.
        (self.radio, self.old_radio, self.base) = ([0; 64], [0; 8], [0x55; 256]);
        self.is_working = self.is_wrong == 0;
        self.is_wrong = self.is_wrong.saturating_sub(1);
        let ready = u32::from(self.is_working) << 7;
        let before = self.register(0x400) & !0x80;
        self.registers.insert(0x400, before | ready);
    }
}

/// The adapter, as it is seen by USB.
pub struct Wire(pub Rc<RefCell<Fake>>);

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Broken;

impl Clock for Wire {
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

impl Bus for Wire {
    type Error = Broken;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        if fake.is_deaf > 0 {
            fake.is_deaf -= 1;
            return Err(Broken);
        }
        let [kind, order, a, b, c, d, low, high] = request;
        let (value, at) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
        assert_eq!(usize::from(u16::from_le_bytes([low, high])), data.len());
        assert!(data.len() <= 64);
        match (kind, order) {
            (0x40, 1) => match value {
                1 => {
                    assert_eq!(fake.register(0x1004) & 0b11, 0b11);
                }
                8 => {
                    assert_eq!((fake.register(0x7014), fake.register(0x701C)), (!0, !0));
                    fake.start_program(PROGRAM);
                }
                _ => panic!("{value}"),
            },
            (0xC0, 1) => {
                assert_eq!((value, data.len()), (0x11, 4));
                data.fill(0);
            }
            (0x40, 6) => {
                assert_eq!((value, data.len() % 4), (0, 0));
                for (at, four) in (at..).step_by(4).zip(data.as_chunks().0) {
                    if (PROGRAM..PROGRAM + 0x1000).contains(&at) {
                        assert!(!fake.is_working || fake.register(0x208) & 0b101 == 0);
                        fake.memory.extend((at..).zip(*four));
                    } else {
                        fake.write(at, u32::from_le_bytes(*four));
                    }
                }
            }
            (0xC0, 7) => {
                assert_eq!((value, data.len()), (0, 4));
                data.copy_from_slice(&fake.read(at).to_le_bytes());
            }
            (0xC0, 9) => {
                let at = usize::from(at);
                data.copy_from_slice(&fake.inside[at..at + data.len()]);
            }
            _ => panic!("{request:?}"),
        }
        Ok(data.len())
    }

    fn outputs(&self) -> usize {
        self.0.borrow().outputs
    }

    fn packet(&self) -> usize {
        self.0.borrow().packet
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result<(), Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        assert!(output < fake.outputs);
        // It lets things go out and come in.
        assert_eq!(fake.register(0x2A0) >> 22 & 0b11, 0b11);
        let first = u32::from_le_bytes(*data.first_chunk().unwrap());
        // It has its number, and it goes with the usual ones.
        assert_eq!(first & !0xFFFF, 0x0500_0000);
        let size = (first & 0xFFFF) as usize;
        assert_eq!((size % 4, data.len()), (0, 4 + size + 4));
        let about = fake.card.about().0;
        fake.send(output, &data[4..4 + about], &data[4 + about..4 + size]);
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        Ok(fake.arrivals.pop_front())
    }
}

/// The ways through which there are cards.
pub trait Reach: Link + Sized {
    const CARDS: &[Card];
    fn new(fake: Rc<RefCell<Fake>>) -> Self;
}

impl Reach for Usb<Wire> {
    const CARDS: &[Card] = &BY_USB;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Usb::new(Wire(fake))
    }
}

pub fn off<L: Reach>(card: Card) -> (Chip<L>, Rc<RefCell<Fake>>) {
    let fake = Rc::new(RefCell::new(Fake::new(card)));
    (Chip::new(L::new(fake.clone()), card.model, RANDOM), fake)
}

pub fn started<L: Reach>(card: Card) -> (Chip<L>, Rc<RefCell<Fake>>)
where
    L::Error: std::fmt::Debug,
{
    let (mut chip, fake) = off::<L>(card);
    chip.start(&file(card.model)).unwrap();
    (chip, fake)
}

pub fn frequency(number: u8) -> u32 {
    match u32::from(number) {
        14 => 2484,
        number @ 1..=13 => 2407 + number * 5,
        number => 5000 + number * 5,
    }
}
