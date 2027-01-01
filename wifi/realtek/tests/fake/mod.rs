//! A made-up chip that only does what it is told if it is told as the real one needs it. What is known
//! of the real one is what the Linux driver does with it: this checks that ours does the same.

// Each test uses a part of it.
#![allow(dead_code)]

pub mod board;
pub mod four;
pub mod newest;
pub mod older;
pub mod single;

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_realtek::usb::{Bus, Usb};
use wifi_realtek::{Chip, Clock, Link, Model};

pub const OWN: Mac = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];
/// By chance. Its first bit would say that it is for many.
pub const SPARE: Mac = [0x41, 1, 2, 3, 4, 5];

pub const PROGRAM: u16 = 0x80;
const POWER: u16 = 0x05;
const FUSE: u16 = 0x30;
const NEWS: u16 = 0x1A0;
const BOXES: u16 = 0x1D0;
const STORED: u16 = 0x204;
const KEY: u16 = 0x670;
const COPY: u16 = 0x1208;
const SHARED: u16 = 0x1700;
/// Where the chip sees the memory of what is sent, and how much goes before each thing.
const SENT: u32 = 0x1878_0000;
const BEFORE: usize = 48;

/// The control endpoint has not wanted it.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Stall;

/// What has gone out: where, with what before, and what.
pub type Sent = (usize, [u32; 12], Vec<u8>);

pub struct Fake {
    pub model: Model,
    pub registers: HashMap<u16, u8>,
    pub radios: [HashMap<u8, u32>; 4],
    pub now: u64,
    pub outputs: usize,
    pub packet: usize,
    /// The next requests that fail.
    pub stalls: u32,
    pub out: VecDeque<Vec<u8>>,

    pub is_on: bool,
    pub times_on: u32,
    /// What was written in it when it was made.
    pub fuse: Vec<u8>,
    stored: Vec<u8>,
    /// What there is in its own memory, by where it starts.
    pub parts: Vec<(u32, Vec<u8>)>,
    /// The sums do not match, so many times.
    pub is_wrong: u32,
    /// The program neither works nor answers any more.
    pub is_fallen: bool,
    shared: HashMap<u16, u32>,

    pub orders: Vec<Vec<u8>>,
    pub long_orders: Vec<Vec<u8>>,
    next_box: u16,
    pub keys: HashMap<u8, [u32; 8]>,
    pub sent: Vec<Sent>,
    /// Every channel where it has been.
    pub channels: Vec<u8>,
    /// What Bluetooth leaves written for wifi, which does not read what it writes itself.
    pub bluetooth: u16,
    /// What its program says that it can do, if it is not everything that its model can.
    pub abilities: [u8; 2],
    /// What only the RTL8822C has.
    pub newest: newest::Newest,
    pub older: older::Older,
    pub single: single::Single,
    pub four: four::Four,
}

pub fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

/// What is written inside, as it is understood, turned into how it is written.
pub fn write_fuse(whole: &[u8]) -> Vec<u8> {
    let mut written = Vec::new();
    for (block, data) in whole.chunks(8).enumerate() {
        let is_missing = |pair: usize| data[pair * 2..pair * 2 + 2] == [0xFF; 2];
        let missing = (0..4).fold(0, |all, pair| all | u8::from(is_missing(pair)) << pair);
        if missing == 0xF {
            continue;
        }
        let block = block as u8;
        if block < 15 && block & 1 == 0 {
            written.push(block << 4 | missing);
        } else {
            written.push((block & 7) << 5 | 0xF);
            written.push((block >> 3) << 4 | missing);
        }
        for pair in (0..4).filter(|&pair| !is_missing(pair)) {
            written.extend(&data[pair * 2..pair * 2 + 2]);
        }
    }
    written.resize(1024, 0xFF);
    written
}

/// What a chip of that model has written.
pub fn whole_fuse(model: Model) -> Vec<u8> {
    let has_little = !matches!(model, Model::Rtl8822b | Model::Rtl8822c);
    let has_one = matches!(model, Model::Rtl8821c | Model::Rtl8821a | Model::Rtl8723d);
    let mut whole = vec![0xFF; if has_little { 512 } else { 768 }];
    for radio in 0..4 {
        let own = &mut whole[0x10 + radio * 42..][..42];
        own[..6].fill(0x28);
        own[6..11].fill(0x26);
        own[11..18].fill(0);
        own[18..32].fill(0x2A);
        own[32..].fill(0);
    }
    (whole[0xB9], whole[0xBA]) = (0x20, 0x1A);
    (whole[0xC1], whole[0xC3], whole[0xC6], whole[0xC7]) = (0x20, 0, 0, 0);
    whole[0xCA] = match model {
        _ if has_one => 0,
        Model::Rtl8814a => 1,
        _ => 3,
    };
    whole[0xCB..0xCD].copy_from_slice(b"ES");
    let places = match model {
        Model::Rtl8822c => [0x120, 0x157],
        Model::Rtl8812a => [0xD7; 2],
        Model::Rtl8821a => [0x107; 2],
        Model::Rtl8814a => [0xD0, 0xD8],
        _ => [0xD0, 0x107],
    };
    for at in places {
        whole[at..at + 6].copy_from_slice(&OWN);
    }
    if model == Model::Rtl8822c {
        whole[0xC8] = 0;
        whole[0xD0..0xD2].fill(0x1A);
    }
    if model == Model::Rtl8814a {
        // It does not ask for USB 3.
        whole[0x0E] = 0;
    }
    whole
}

impl Fake {
    pub fn new(model: Model) -> Self {
        let mut fake = Self {
            model,
            registers: HashMap::new(),
            radios: Default::default(),
            now: 0,
            outputs: 3,
            packet: 512,
            stalls: 0,
            out: VecDeque::new(),
            is_on: false,
            times_on: 0,
            fuse: Vec::new(),
            stored: Vec::new(),
            parts: Vec::new(),
            is_wrong: 0,
            is_fallen: false,
            shared: HashMap::new(),
            orders: Vec::new(),
            long_orders: Vec::new(),
            next_box: 0,
            keys: HashMap::new(),
            sent: Vec::new(),
            channels: Vec::new(),
            bluetooth: 0,
            abilities: [0; 2],
            newest: newest::Newest::default(),
            older: older::Older::default(),
            single: single::Single::default(),
            four: four::Four::default(),
        };
        fake.write_inside(&whole_fuse(model));
        fake.abilities[0] = if fake.has_one_radio() { 1 } else { 2 } << 5;
        // The fourth cut, and two radios if it can have them.
        let two = if fake.has_one_radio() { 0 } else { 1 << 27 };
        let cut = if model == Model::Rtl8812a { 1 } else { 3 };
        fake.set(0xF0, cut << 12 | two | 1);
        if model == Model::Rtl8821a {
            // It has Bluetooth.
            fake.set(0x68, 1 << 18);
        }
        fake.go_off();
        fake
    }

    pub fn write_inside(&mut self, whole: &[u8]) {
        self.fuse = write_fuse(whole);
        if self.model == Model::Rtl8822c {
            newest::write_trims(&mut self.fuse);
        }
    }

    /// Everything that needs power is forgotten.
    fn go_off(&mut self) {
        self.is_on = false;
        self.registers
            .retain(|register, _| Self::is_always(*register));
        self.registers.insert(0x100, 0xEA);
        self.registers
            .insert(0xF5, self.registers.get(&0xF5).unwrap_or(&0) | 1);
        self.registers.insert(0x06, 1 << 1);
        self.set(u32::from(PROGRAM) as u16, 0);
        self.radios = Default::default();
        self.keys.clear();
        self.parts.clear();
        self.next_box = 0;
    }

    fn go_on(&mut self) {
        self.is_on = true;
        self.times_on += 1;
        self.registers.insert(0x100, 0);
        if self.has_four() {
            self.wake_four();
        } else {
            self.registers.insert(self.shared_at() + 3, 1 << 5);
        }
        // The gain that it has at the start.
        for register in [0xC50, 0xE50, 0x1D70, 0x1D71] {
            self.registers.insert(register, 0x20);
        }
        if self.model == Model::Rtl8822c {
            self.wake_newest();
        }
        if self.is_older() {
            self.wake_older();
        }
        if self.is_single() {
            self.wake_single();
        }
    }

    /// Those that do not depend on its power.
    fn is_always(register: u16) -> bool {
        matches!(register, 0..=0xFF | 0x1000..=0x10FF | 0x300..=0x3FF | 0x1320..=0x1333)
            || register == 0x4E0
            || register >= 0xFE00
    }

    pub fn byte(&self, register: u16) -> u8 {
        self.registers.get(&register).copied().unwrap_or(0)
    }

    pub fn half(&self, register: u16) -> u16 {
        u16::from_le_bytes([self.byte(register), self.byte(register + 1)])
    }

    pub fn register(&self, register: u16) -> u32 {
        u32::from_le_bytes([0, 1, 2, 3].map(|at| self.byte(register + at)))
    }

    pub fn set(&mut self, register: u16, value: u32) {
        for (at, byte) in (register..).zip(value.to_le_bytes()) {
            self.registers.insert(at, byte);
        }
    }

    /// Where the registers that it shares with Bluetooth are asked for.
    fn shared_at(&self) -> u16 {
        if self.is_single() { 0x7C0 } else { SHARED }
    }

    pub fn is_working(&self) -> bool {
        match self.is_small() {
            true => self.byte(PROGRAM) == 0xC6,
            false => self.half(PROGRAM) == 0xC078,
        }
    }

    pub fn read(&mut self, register: u16, target: &mut [u8]) {
        assert_eq!(register % target.len() as u16, 0, "{register:#x}");
        let is_known = self.is_on || Self::is_always(register) || register == 0x100;
        assert!(is_known, "{register:#x} has no power");
        for (at, byte) in (register..).zip(target.iter_mut()) {
            *byte = self.byte(at);
        }
        assert!(
            !self.is_older() || register != 0xAA,
            "it leaves nothing written"
        );
        if self.has_four() {
            self.read_four(register, target);
        }
        if self.is_small() {
            self.read_older(register, target);
        }
        if self.is_single() {
            self.read_single(register, target);
        }
        if register == 0xAA {
            target.copy_from_slice(&self.bluetooth.to_le_bytes());
        }
        if self.model == Model::Rtl8822c {
            self.read_newest(register, target);
        } else if self.has_four()
            && let 0x3800..=0x3FFF | 0x2800..=0x2FFF = register
        {
            assert_eq!(target.len(), 4);
            let radio = four::READ.iter().position(|at| at >> 10 == register >> 10);
            let value = self.radios[radio.unwrap()].get(&((register >> 2) as u8));
            target.copy_from_slice(&value.copied().unwrap_or(0).to_le_bytes());
        } else if let 0x2800..=0x2FFF = register {
            assert_eq!(target.len(), 4);
            let (radio, at) = (usize::from(register >> 10 & 1), (register >> 2) as u8);
            assert_eq!(register >> 2 & 0x100, 0);
            assert!(radio == 0 || self.model == Model::Rtl8822b);
            let value = self.radios[radio].get(&at).copied().unwrap_or(0);
            target.copy_from_slice(&value.to_le_bytes());
        }
    }

    pub fn write(&mut self, register: u16, value: &[u8]) {
        assert_eq!(register % value.len() as u16, 0, "{register:#x}");
        assert!(
            self.is_on || Self::is_always(register),
            "{register:#x} has no power"
        );
        if self.is_older() && self.write_older(register, value) {
            return;
        }
        if self.is_single() && self.write_single(register, value) {
            return;
        }
        for (at, byte) in (register..).zip(value) {
            self.registers.insert(at, *byte);
        }
        if self.has_four() {
            self.write_four(register, value);
        }
        if self.is_small() {
            self.change_older(register);
        }
        if self.is_single() {
            self.change_single(register);
        }
        let last = register + value.len() as u16;
        let touches = |one: u16| (register..last).contains(&one);
        if touches(POWER) {
            self.change_power();
        }
        if touches(FUSE + 3) && self.byte(FUSE + 3) & 1 << 7 == 0 {
            assert!(self.is_on);
            let at = self.register(FUSE) >> 8 & 0x3FF;
            self.registers.insert(FUSE, self.fuse[at as usize]);
            self.registers
                .insert(FUSE + 3, self.byte(FUSE + 3) | 1 << 7);
        }
        if !self.is_small() && (touches(PROGRAM + 1) || touches(0x03)) {
            self.start_program();
        }
        if touches(STORED + 1) && self.byte(STORED + 1) & 1 << 7 != 0 {
            // It is taken away by writing it.
            self.registers
                .insert(STORED + 1, self.byte(STORED + 1) & 0x7F);
        }
        if !self.is_small() && touches(COPY + 3) && self.byte(COPY + 3) & 1 << 7 != 0 {
            self.copy();
        }
        if (BOXES..BOXES + 16).contains(&register) {
            assert_eq!(value.len(), 4);
            self.obey((register - BOXES) / 4);
        }
        if touches(KEY + 3) && self.byte(KEY + 3) & 1 << 7 != 0 {
            let order = self.register(KEY);
            if self.is_older() && order == 0b11 << 30 {
                self.keys.clear();
                return;
            }
            assert_eq!(order & !0xFF, 1 << 31 | 1 << 16);
            let value = self.register(KEY + 4);
            let entry = self.keys.entry((order >> 3) as u8 & 0x1F).or_default();
            entry[(order & 7) as usize] = value;
        }
        if !self.has_four() && touches(self.shared_at() + 3) {
            self.share(self.register(self.shared_at()));
        }
        if touches(0x208) {
            self.registers.insert(0x208, self.byte(0x208) & !1);
        }
        let radios: &[u16] = match self.model {
            Model::Rtl8822c => &[0x1808, 0x4108],
            Model::Rtl8723d => &[0x840, 0x844],
            Model::Rtl8814a => &four::WRITTEN,
            _ => &[0xC90, 0xE90],
        };
        if self.model == Model::Rtl8822c {
            self.write_newest(register, value);
        }
        for (radio, &own) in radios.iter().enumerate() {
            if register == own {
                assert_eq!(value.len(), 4);
                let value = word(value, 0);
                assert_eq!(value >> 28, 0);
                // The newest one is only given the first one this way.
                assert!(self.model != Model::Rtl8822c || value >> 20 == 0);
                self.change_radio(radio, (value >> 20) as u8, value & 0xF_FFFF);
            }
        }
    }

    fn change_radio(&mut self, radio: usize, at: u8, value: u32) {
        const CHANNEL: u8 = 0x18;
        // It has already adjusted its crystal.
        let is_done = self.is_small() && at == CHANNEL;
        let value = if is_done { value & !(1 << 15) } else { value };
        self.radios[radio].insert(at, value);
        if radio == 0 && at == CHANNEL && self.channels.last() != Some(&(value as u8)) {
            self.channels.push(value as u8);
        }
    }

    fn change_power(&mut self) {
        let power = self.byte(POWER);
        if power & 1 << 0 != 0 {
            self.registers.insert(POWER, power & !1);
            if !self.is_on {
                self.go_on();
            }
        }
        if power & 1 << 1 != 0 {
            self.go_off();
            self.registers.insert(POWER, power & !2);
        }
    }

    fn share(&mut self, order: u32) {
        let at = self.shared_at();
        let register = order as u16;
        match order >> 16 {
            0x800F => {
                let value = self.shared.get(&register).copied().unwrap_or(0);
                self.set(at + 8, value);
            }
            // Only some of its bytes.
            how @ 0xC000..=0xC00F => {
                let own = self.shared.entry(register).or_default();
                let mut all = own.to_le_bytes();
                for (which, one) in all.iter_mut().enumerate() {
                    if how & 1 << which != 0 {
                        let from = at + 4 + which as u16;
                        *one = self.registers.get(&from).copied().unwrap_or(0);
                    }
                }
                *own = u32::from_le_bytes(all);
            }
            other => panic!("{other:#x}"),
        }
        self.registers.insert(at + 3, 1 << 5);
    }

    /// A piece of its program, from the memory of what is sent to its place.
    fn copy(&mut self) {
        const FOLLOWS: u32 = 1 << 24;
        let order = self.register(COPY);
        let (from, to) = (self.register(COPY - 8), self.register(COPY - 4));
        assert_eq!(from, SENT + self.before() as u32);
        assert_eq!(self.byte(0x03) & 1 << 2, 0, "it is still thinking");
        assert_eq!(self.byte(PROGRAM) & 1, 1);
        let size = (order & 0x3_FFFF) as usize;
        let piece = &self.stored[..size];
        if order & FOLLOWS == 0 {
            self.parts.push((to, piece.to_vec()));
        } else {
            let (start, part) = self.parts.last_mut().unwrap();
            assert_eq!(*start + part.len() as u32, to);
            part.extend(piece);
        }
        let mut order = order & !(1 << 31);
        if self.is_wrong > 0 {
            self.is_wrong -= 1;
            order |= 1 << 27;
        }
        self.set(COPY, order);
    }

    fn start_program(&mut self) {
        const THINKS: u8 = 1 << 2;
        let state = self.half(PROGRAM);
        if self.byte(0x03) & THINKS == 0 || state & 1 << 14 == 0 || self.is_working() {
            return;
        }
        assert_eq!(state & 0x79, 0x78, "it has not arrived well");
        assert!(self.is_on && self.parts.len() >= 2);
        self.registers.insert(PROGRAM + 1, 0xC0);
        self.say_abilities();
    }

    fn say_abilities(&mut self) {
        // What it can do, if it has been asked: which antennas it has goes in the sixth.
        if self.byte(NEWS) == 0xFD && !self.has_four() {
            self.registers.insert(NEWS, 0x19);
            self.registers.insert(NEWS + 8, self.abilities[0]);
            self.registers.insert(NEWS + 9, self.abilities[1]);
        }
    }

    fn obey(&mut self, which: u16) {
        assert!(self.is_working(), "nobody listens");
        assert_eq!(which, self.next_box);
        self.next_box = (which + 1) % 4;
        let first = self.register(BOXES + which * 4).to_le_bytes();
        let rest = self.register(0x1F0 + which * 4).to_le_bytes();
        self.orders.push([first, rest].concat());
        if first[0] == 0x6D {
            // The one of measuring is noted.
            self.registers.insert(0x49C, self.byte(0x49C) | 1);
        }
        if self.is_fallen {
            self.registers.insert(0x1CC, 0xF);
        }
    }

    /// How wide its channel is, as the descriptors say it, if everything in it agrees; and the piece of
    /// it where its network is.
    pub fn width(&self) -> (u32, u8) {
        let place = self.radios[0].get(&0x18).copied().unwrap_or(0);
        let place = if self.model == Model::Rtl8822c {
            place >> 12
        } else {
            place >> 10
        };
        if self.has_four() {
            // Of the channel, all of them have been told the same.
            let own = |one: &HashMap<u8, u32>| one.get(&0x18).map(|place| place & 0x7_0FFF);
            let first = own(&self.radios[0]);
            assert!(self.radios.iter().all(|one| own(one) == first));
        }
        let width = match (self.is_older() || self.has_four(), place & 0b11) {
            (true, 1) => 1,
            (true, 0) => 2,
            (_, how) => 3 - how,
        };
        assert!(width < 3, "it is not in any channel");
        assert_eq!(self.register(0x668) >> 7 & 0b11, width);
        let whole = self.byte(0x483);
        let half = match (width, whole & 0xF) {
            (2, 1 | 3) => 9,
            (2, 2 | 4) => 10,
            (1, 1 | 2) | (0, 0) => 0,
            other => panic!("there is no such piece: {other:?}"),
        };
        assert_eq!(whole >> 4, half);
        let piece = u32::from(whole & 0xF);
        if self.model == Model::Rtl8822c {
            let filter = self.register(0x9B0);
            assert_eq!(filter & 0xF, [0, 5, 0xA][width as usize]);
            assert_eq!(filter >> 8 & 0xFF, piece << 4 | piece);
        } else if self.is_single() {
            assert_eq!(
                (width, self.byte(0x800) & 1, self.byte(0x900) & 1),
                (0, 0, 0)
            );
        } else {
            let base = self.register(0x8AC);
            assert_eq!(base & 0b11, width);
            if width > 0 {
                assert_eq!(base >> 2 & 0xF, piece);
            }
        }
        (width, whole & 0xF)
    }

    /// How much goes before each thing that is sent.
    pub fn before(&self) -> usize {
        if self.is_small() || self.has_four() {
            40
        } else {
            BEFORE
        }
    }

    /// Something that arrives to be sent, or to stay in it.
    pub fn take(&mut self, output: usize, whole: &[u8]) {
        assert!(self.is_on);
        let size = self.before();
        let (before, data) = whole.split_at(size);
        let words: [u32; 12] = core::array::from_fn(|at| {
            before.get(at * 4..).map_or(0, |one| match one {
                [] => 0,
                one => word(one, 0),
            })
        });
        let queue = words[1] >> 8 & 0x1F;
        match queue {
            16 | 19 if self.is_small() => panic!("it does not know them"),
            16 => {
                assert_eq!(self.byte(0x101) & 1, 1);
                assert!(!self.is_working());
                assert_eq!(words[0] >> 16 & 0xFF, size as u32);
                self.stored = data.to_vec();
                self.registers
                    .insert(STORED + 1, self.byte(STORED + 1) | 1 << 7);
            }
            19 => {
                assert!(self.is_working());
                assert_eq!((words[0], data.len()), (32, 32));
                assert_eq!(data[..2], [1, 0xFF]);
                self.long_orders.push(data.to_vec());
                const CALIBRATES: u8 = 0x0E;
                if data[2] == CALIBRATES {
                    self.registers.insert(0x2D9C, 0xAA);
                    self.radios[0].insert(0x08, 0xABCDE);
                }
            }
            0 | 1 | 4 | 6 | 18 => {
                assert!(self.is_working());
                assert_eq!(words[0] & 0xFFFF, data.len() as u32);
                assert_eq!(words[0] >> 16 & 0xFF, size as u32);
                let (width, _) = self.width();
                assert!(words[5] >> 5 & 0b11 <= width, "wider than its channel");
                self.sent.push((output, words, data.to_vec()));
            }
            other => panic!("nobody uses {other}"),
        }
    }

    /// Something from the air: what goes in its first word, how it has been heard, and the frame.
    pub fn hear(&mut self, about: u32, heard: &[u8], frame: &[u8]) {
        let mut packet = arrived(about, heard, frame);
        if self.is_older() || self.has_four() {
            // At 6, that says it as the others do.
            packet[12] = 4;
        }
        self.out.push_back(packet);
    }

    pub fn tell(&mut self, number: u8, news: &[u8]) {
        let own = [&[number, 0], news].concat();
        let mut packet = vec![0; 24];
        packet[..4].copy_from_slice(&(own.len() as u32).to_le_bytes());
        packet[8..12].copy_from_slice(&(1_u32 << 28).to_le_bytes());
        packet.extend(own);
        self.out.push_back(packet);
    }

    /// How something that is heard at so many decibels is said.
    pub fn heard(&self, signal: i8) -> Vec<u8> {
        let mut heard = vec![0; 32];
        let strength = (i16::from(signal) + 110) as u8;
        if self.has_four() {
            // One of them hears it better, and another one worse.
            heard[..2].fill(strength);
            heard[23..25].copy_from_slice(&[strength - 9, strength + 5]);
            return heard;
        }
        // The second radio hears it worse.
        let place = usize::from(!self.is_older());
        heard[0] = 1;
        heard[place..place + 2].copy_from_slice(&[strength, strength - 9]);
        heard
    }
}

pub fn arrived(about: u32, heard: &[u8], frame: &[u8]) -> Vec<u8> {
    let mut packet = vec![0; 24];
    // The check of the end, which the chip has already looked at.
    let size = frame.len() as u32 + 4;
    let how = if heard.is_empty() { 0 } else { 1 << 26 };
    let first = about | size | (heard.len() as u32 / 8) << 16 | how;
    packet[..4].copy_from_slice(&first.to_le_bytes());
    packet.resize(packet.len() + (about >> 24 & 0b11) as usize, 0xEE);
    packet.extend(heard);
    packet.extend(frame);
    packet.extend([0xEE; 4]);
    packet
}

#[derive(Clone)]
pub struct Wire(pub Rc<RefCell<Fake>>);

impl Bus for Wire {
    type Error = Stall;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Stall> {
        let mut fake = self.0.borrow_mut();
        if fake.stalls > 0 {
            fake.stalls -= 1;
            return Err(Stall);
        }
        let [kind, order, low, high, c, d, size, e] = request;
        assert_eq!((order, c, d, e), (5, 0, 0, 0));
        assert_eq!(usize::from(size), data.len());
        let register = u16::from_le_bytes([low, high]);
        if kind == 0x40 && fake.is_small() && (older::PAGE..older::PAGE * 2).contains(&register) {
            fake.write_page(register, data);
            return Ok(data.len());
        }
        assert!([1, 2, 4].contains(&size));
        if register >= 0xFF00 {
            // Those of USB can only be used byte by byte.
            assert_eq!(size, 1);
        }
        match kind {
            0xC0 => fake.read(register, data),
            0x40 => fake.write(register, data),
            _ => panic!("{request:x?}"),
        }
        Ok(data.len())
    }

    fn outputs(&self) -> usize {
        self.0.borrow().outputs
    }

    fn packet(&self) -> usize {
        self.0.borrow().packet
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result<(), Stall> {
        let mut fake = self.0.borrow_mut();
        assert!(output < fake.outputs);
        // The kernel sends no more at once.
        assert!(data.len() <= 4096);
        if data.is_empty() {
            return Ok(());
        }
        // Without its sum it is not believed.
        let halves = data[..32].chunks(2);
        let sum = halves.fold(0, |all, two| all ^ u16::from_le_bytes([two[0], two[1]]));
        let right = if fake.is_single() { 0xFFFF } else { 0 };
        assert_eq!(sum, right, "its sum is wrong");
        fake.take(output, data);
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Stall> {
        let mut fake = self.0.borrow_mut();
        let first = fake.out.pop_front();
        // Several of them may come together.
        Ok(first.map(|mut whole| {
            if let Some(next) = fake.out.pop_front() {
                whole.resize(whole.len().next_multiple_of(8), 0);
                whole.extend(next);
            }
            whole
        }))
    }
}

impl Clock for Wire {
    fn now(&self) -> u64 {
        self.0.borrow().now
    }

    fn rest(&mut self, _: u64) {
        self.0.borrow_mut().now += 1;
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.0.borrow_mut().now += milliseconds;
    }
}

/// A file with the three parts that there can be, and what there is in each one.
pub fn file() -> (Vec<u8>, Vec<(u32, Vec<u8>)>) {
    let part = |size: usize, number: u8| -> Vec<u8> {
        (0..size + 8).map(|at| at as u8 ^ number).collect()
    };
    let all = [
        (0x8020_0000_u32, part(5000, 1)),
        (0x0001_0000, part(9000, 2)),
        (0x0003_0000, part(456, 3)),
    ];
    let mut file = vec![0; 64];
    file[0x18] = 1 << 4;
    for (at, value) in [
        (0x20, all[0].0),
        (0x24, 5000),
        (0x3C, all[1].0),
        (0x30, 9000),
        (0x38, all[2].0),
        (0x34, 456),
    ] {
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    all.iter().for_each(|(_, part)| file.extend(part));
    let all = all.map(|(place, part)| (place & !(1 << 31), part));
    (file, all.into())
}

pub fn file_of(model: Model) -> (Vec<u8>, Vec<(u32, Vec<u8>)>) {
    match model {
        Model::Rtl8812a | Model::Rtl8821a | Model::Rtl8723d => older::file(model),
        _ => file(),
    }
}

/// The same chip through each of the two ways.
pub trait Reach: Link<Error: std::fmt::Debug + PartialEq> + Sized {
    /// Those that there are of that way.
    const MODELS: &[Model];

    fn new(fake: Rc<RefCell<Fake>>) -> Self;
}

impl Reach for Usb<Wire> {
    const MODELS: &[Model] = &[
        Model::Rtl8821c,
        Model::Rtl8822b,
        Model::Rtl8822c,
        Model::Rtl8812a,
        Model::Rtl8821a,
        Model::Rtl8723d,
        Model::Rtl8814a,
    ];

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Usb::new(Wire(fake))
    }
}

pub fn off<L: Reach>(model: Model) -> (Chip<L>, Rc<RefCell<Fake>>) {
    let fake = Rc::new(RefCell::new(Fake::new(model)));
    (Chip::new(L::new(fake.clone()), model, SPARE), fake)
}

pub fn started<L: Reach>(model: Model) -> (Chip<L>, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = off(model);
    chip.start(&file_of(model).0).unwrap();
    (chip, fake)
}
