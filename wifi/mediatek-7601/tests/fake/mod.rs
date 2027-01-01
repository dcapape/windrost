//! A made-up MT7601U. It demands what the real ones need, written from what the driver of OpenBSD does,
//! and it keeps what goes out.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use wifi::Mac;
use wifi_mediatek_7601::{Bus, Chip, Clock, INPUTS, OUTPUTS, RECEIVED};

pub const OWN: Mac = [0, 0, 0, 0, 0, 1];
/// For one without its own.
pub const SPARE: Mac = [1, 2, 3, 4, 5, 6];

/// What tunes the radio to each channel.
const CHANNELS: [[u8; 4]; 14] = [
    [0x99, 0x99, 0x09, 0x50],
    [0x46, 0x44, 0x0A, 0x50],
    [0xEC, 0xEE, 0x0A, 0x50],
    [0x99, 0x99, 0x0B, 0x50],
    [0x46, 0x44, 0x08, 0x51],
    [0xEC, 0xEE, 0x08, 0x51],
    [0x99, 0x99, 0x09, 0x51],
    [0x46, 0x44, 0x0A, 0x51],
    [0xEC, 0xEE, 0x0A, 0x51],
    [0x99, 0x99, 0x0B, 0x51],
    [0x46, 0x44, 0x08, 0x52],
    [0xEC, 0xEE, 0x08, 0x52],
    [0x99, 0x99, 0x09, 0x52],
    [0x33, 0x33, 0x0B, 0x52],
];

/// What was written in it when it was made.
pub fn inside() -> [u8; 256] {
    let mut inside = [0; 256];
    inside[4..10].copy_from_slice(&OWN);
    // How the crystal is corrected, how much it amplifies, and what is taken from what it hears.
    (inside[0x3A], inside[0x44], inside[0x46]) = (0x2C, 4, 0xFD);
    for (at, power) in inside[0x52..0x60].iter_mut().enumerate() {
        *power = 10 + at as u8;
    }
    // More than it can.
    inside[0x54] = 28;
    for (at, byte) in inside[0xDE..0xF2].iter_mut().enumerate() {
        *byte = at as u8;
    }
    inside[0xE6..0xEA].fill(0xFF);
    // Nobody wrote anything in the row before the last.
    inside[0xC0..0xD0].fill(0xFF);
    inside
}

/// The file, as that of the card but with other things inside.
pub fn program() -> Vec<u8> {
    let code = 20_000_u32;
    let mut file = code.to_le_bytes().to_vec();
    file.resize(32, 0);
    file.extend((0..code).map(|at| (at * 11 % 241) as u8));
    file
}

/// Something that has gone out.
#[derive(Clone, Debug)]
pub struct Sent {
    pub output: usize,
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

    pub fn tag(&self) -> u8 {
        self.about[7] >> 4
    }
}

pub struct Fake {
    pub who: u32,
    pub inside: [u8; 256],
    pub registers: HashMap<u16, u32>,
    configs: HashMap<u16, u32>,
    /// The first half of a register, until the other one comes.
    half: Option<(u16, u16)>,
    pub base: [u8; 256],
    /// What is behind others: the group, and which one.
    pub behind: HashMap<(u8, u8), u8>,
    pub radio: HashMap<(u8, u8), u8>,
    memory: HashMap<u32, u8>,
    pub time: u64,
    pub is_working: bool,
    is_radio_on: bool,
    /// How many times its program has been started, and how many pieces have been put in.
    pub times_on: u32,
    pub pieces: u32,
    pub is_gone: bool,
    /// It does what it is told, but it does not say it.
    pub is_mute: bool,
    /// What it hears when there is nothing is never measured.
    pub is_deaf: bool,
    /// How many requests are going to fail.
    pub fails: u32,
    pub channels: Vec<u8>,
    pub measured: Vec<(u32, u32)>,
    pub light: Option<u32>,
    pub sent: Vec<Sent>,
    /// The speeds with which the network hears.
    pub hears: fn(u16) -> bool,
    pub news: VecDeque<u32>,
    /// What arrives, with the input through which it does.
    pub arrivals: VecDeque<(usize, Vec<u8>)>,
    answers: VecDeque<u32>,
}

const PORT: u16 = 0x238;
const RECEIVES: u32 = 1 << 22;
const SENDS: u32 = 1 << 23;

impl Fake {
    pub fn new() -> Self {
        Self {
            who: 0x7601_0500,
            inside: inside(),
            registers: HashMap::new(),
            configs: HashMap::new(),
            half: None,
            base: [0; 256],
            behind: HashMap::new(),
            radio: HashMap::new(),
            memory: HashMap::new(),
            time: 5000,
            is_working: false,
            is_radio_on: false,
            times_on: 0,
            pieces: 0,
            is_gone: false,
            is_mute: false,
            is_deaf: false,
            fails: 0,
            channels: Vec::new(),
            measured: Vec::new(),
            light: None,
            sent: Vec::new(),
            hears: |_| true,
            news: VecDeque::new(),
            arrivals: VecDeque::new(),
            answers: VecDeque::new(),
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

    fn is_powered(&self) -> bool {
        self.register(0x80) & 0b11 == 0b11 && self.register(0x38) >> 30 == 0b11
    }

    fn read(&mut self, at: u16) -> u32 {
        assert_eq!(at % 4, 0, "{at:#x}");
        match at {
            0 => self.who,
            0x1000 if self.is_working => self.who,
            0x1000 => 0,
            0x1718 => self.news.pop_front().unwrap_or(0),
            _ => self.register(at),
        }
    }

    fn write(&mut self, at: u16, value: u32) {
        assert_eq!(at % 4, 0, "{at:#x}");
        // Only what turns it on can be reached before.
        assert!(
            [0x80, 0x38].contains(&at) || self.is_powered(),
            "{at:#x} is off"
        );
        if at >= 0x1000 {
            assert!(self.is_working, "{at:#x} is off");
        }
        let value = match at {
            0x24 if value & 1 << 30 != 0 => self.look_inside(value),
            0x101C if value & 1 << 17 != 0 => self.use_base(value),
            0x500 if value & 1 << 31 != 0 => self.use_radio(value),
            _ => value,
        };
        self.registers.insert(at, value);
    }

    fn look_inside(&mut self, value: u32) -> u32 {
        assert_eq!(value & 0xC0, 0);
        let at = (value >> 16 & 0x3FF) as usize;
        assert_eq!(at % 16, 0);
        let row = self.inside[at..at + 16].to_vec();
        let is_empty = row.iter().all(|&byte| byte == 0xFF);
        for (register, four) in (0x28..).step_by(4).zip(row.as_chunks().0) {
            // Then what it says there is not of it.
            let value = if is_empty {
                0x1234_5678
            } else {
                u32::from_le_bytes(*four)
            };
            self.registers.insert(register, value);
        }
        value & !(1 << 30 | 0x3F) | if is_empty { 0x3F } else { 0 }
    }

    fn use_base(&mut self, value: u32) -> u32 {
        assert!(self.is_radio_on);
        assert_eq!(value & !0x3_FFFF, 0);
        let (at, own) = ((value >> 8) as u8, value as u8);
        if value & 1 << 16 != 0 {
            let said = match at {
                0 => 0x30,
                159 if self.base[158] == 0x8C && !self.is_deaf => {
                    // It only ends when it is hearing and nothing goes out.
                    assert_eq!(self.register(0x1004), 1 << 3);
                    0x0C
                }
                _ => self.base[usize::from(at)],
            };
            return value & 0xFF00 | u32::from(said);
        }
        self.base[usize::from(at)] = own;
        match at {
            159 | 196 => {
                let which = self.base[usize::from(at - 1)];
                self.behind.insert((at - 1, which), own);
            }
            // The last thing that is done to go to a channel.
            178 if self.register(0x1004) & 1 << 3 == 0 => {
                let place = [17, 18, 19, 20].map(|at| self.radio.get(&(0, at)).copied());
                let known = |one: &[u8; 4]| one.map(Some) == place;
                if let Some(channel) = CHANNELS.iter().position(known) {
                    self.go(channel);
                }
            }
            _ => {}
        }
        value & 0xFFFF
    }

    fn go(&mut self, channel: usize) {
        assert_eq!(self.register(0x132C) & 0b111, 0b100);
        assert_eq!(self.base[4] & 0x58, 0x40);
        assert_eq!(self.radio[&(0, 4)], 0x8A);
        assert_eq!(self.radio[&(0, 5)], 0x20);
        assert_eq!(self.measured.last(), Some(&(6, 0x1_0001)));
        assert_eq!((self.base[66], self.behind[&(195, 0x87)]), (0x14, 0x18));
        let power = match self.inside[0x52 + channel] {
            power @ 0..=27 => power,
            _ => 5,
        };
        assert_eq!(self.register(0x13B0) & 0x3F3F, u32::from(power));
        let gain = match self.inside[0x44] {
            0xFF => 0,
            gain => gain,
        };
        assert_eq!([62, 63, 64].map(|at| self.base[at]), [0x37 - gain; 3]);
        self.channels.push(channel as u8 + 1);
    }

    fn use_radio(&mut self, value: u32) -> u32 {
        assert!(self.is_radio_on);
        let (group, at, own) = ((value >> 14) as u8 & 0xF, (value >> 8) as u8 & 0x3F, value);
        assert!([0, 4, 5].contains(&group));
        if value & 1 << 30 != 0 {
            self.radio.insert((group, at), own as u8);
            return value & 0x7FFF_FFFF;
        }
        let said = self.radio.get(&(group, at)).copied().unwrap_or(0);
        value & 0x7FFF_FF00 | u32::from(said)
    }

    fn start_program(&mut self, first: &[u8]) {
        let file = program();
        assert_eq!(first, &file[32..96]);
        assert_eq!(self.memory.len(), file.len() - 96);
        for (at, byte) in (64..).zip(&file[96..]) {
            assert_eq!(self.memory.get(&at), Some(byte));
        }
        self.memory.clear();
        (self.is_working, self.times_on) = (true, self.times_on + 1);
        self.configs.insert(0x230, 1);
    }

    pub fn can_hear(&self) -> bool {
        self.is_radio_on
            && self.register(0x1004) & 1 << 3 != 0
            && self.register(0x208) & 0b101 == 0b101
    }

    fn order(&mut self, about: u32, data: &[u8]) {
        assert_eq!(about & 0xF800_0000, 1 << 30 | 2 << 27);
        assert_eq!(about & 0xFFFF, data.len() as u32);
        let words: Vec<u32> = data
            .as_chunks()
            .0
            .iter()
            .map(|four| u32::from_le_bytes(*four))
            .collect();
        let number = about >> 20 & 0x7F;
        match (number, &words[..]) {
            (1, [1, 1]) => {}
            (16, &[1, how]) => self.light = Some(how),
            (20, [0x31, 0, 0, 0]) => self.is_radio_on = true,
            (20, [0x30, 1, 0, 0]) => self.is_radio_on = false,
            (31, &[part, about]) => {
                assert!(self.is_radio_on);
                assert!([1, 4, 5, 6, 8, 9].contains(&part));
                self.measured.push((part, about));
            }
            other => panic!("{other:?}"),
        }
        let turn = about >> 16 & 0xF;
        assert_eq!(turn == 0, number != 31);
        if turn != 0 && !self.is_mute {
            // Something that is no longer waited for comes before.
            self.answers.push_back(((turn + 1) % 16) << 16);
            self.answers.push_back(turn << 16);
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
        let whole = packet(signal, frame, about);
        self.arrivals.push_back((0, whole));
    }

    fn send(&mut self, output: usize, data: &[u8]) {
        assert_eq!(self.register(0x1004) & 1 << 2, 1 << 2, "it does not speak");
        let about: [u8; 20] = *data.first_chunk().unwrap();
        let size = usize::from(u16::from_le_bytes([about[6], about[7]]) & 0xFFF);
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
        let is_known = frame[4..10] == network[..6] && frame[4] & 1 == 0;
        assert_eq!(about[5], if is_known { 1 } else { 0xFF });
        assert_eq!(about[8..], [0; 12]);
        // Those with which the networks are managed go with the orders.
        assert_eq!(output == 0, frame[0] & 0x0C == 0);

        let sent = Sent {
            output,
            about,
            frame,
        };
        let speed = sent.speed();
        // Only what there is: of one antenna, and with 20 MHz.
        let number = speed & 0x3F;
        match speed >> 14 {
            0 => assert!(number & !8 < 4 && speed & 0x3FC0 == 0),
            1 => assert!(number < 8 && speed & 0x3FC0 == 0),
            2 => assert!(number < 8 && speed & 0x3EC0 == 0),
            _ => panic!("{speed:#x}"),
        }
        let mut last = speed & !(1 << 8);
        if speed >> 14 == 0 {
            last &= !8;
        }
        for _ in 0..15 {
            if !(self.hears)(last) && last & 0x3F != 0 {
                last -= 1;
            }
        }
        let is_sent = (self.hears)(last);
        let how = 1 | u32::from(sent.tag()) << 1 | u32::from(is_sent) << 5;
        let row = u32::from(sent.is_in_row()) << 6;
        // It does not keep more than these.
        if self.news.len() < 16 {
            let who = u32::from(about[5]) << 8;
            self.news.push_back(how | row | who | u32::from(last) << 16);
        }
        self.sent.push(sent);
    }

    /// Of which network it answers the frames, and how it knows it.
    pub fn network(&self) -> [u32; 4] {
        [0x1010, 0x1014, 0x1808, 0x180C].map(|at| self.register(at))
    }
}

/// How something that is heard comes from the chip.
pub fn packet(signal: i8, frame: &[u8], about: u32) -> Vec<u8> {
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
    packet.extend([0xFF, 0]);
    packet.extend((frame.len() as u16).to_le_bytes());
    packet.extend([0; 4]);
    // What it amplifies, and what has to be taken from it, are already in it.
    let heard = -12 + 3 + 4 - i32::from(signal);
    packet.extend([heard.clamp(0, 255) as u8, 0, 0, 0]);
    packet.extend([0; 12]);
    packet.extend(body);
    packet.resize(packet.len().next_multiple_of(4), 0);
    let mut whole = (packet.len() as u32).to_le_bytes().to_vec();
    whole.extend(packet);
    whole.extend([0; 4]);
    whole
}

#[derive(Debug, PartialEq)]
pub struct Broken;

pub struct Wire(pub Rc<RefCell<Fake>>);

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
        if fake.fails > 0 {
            fake.fails -= 1;
            return Err(Broken);
        }
        let [kind, order, a, b, c, d, low, high] = request;
        let (value, at) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
        assert_eq!(usize::from(u16::from_le_bytes([low, high])), data.len());
        match (kind, order) {
            (0xC0, 0x07 | 0x47) => {
                assert_eq!((value, data.len()), (0, 4));
                let said = match order {
                    0x07 => fake.read(at),
                    _ => fake.configs.get(&at).copied().unwrap_or(0),
                };
                data.copy_from_slice(&said.to_le_bytes());
            }
            // Half of a register. What it has to do, it does with the second one.
            (0x40, 0x02) => {
                assert!(data.is_empty());
                match fake.half.take() {
                    None => {
                        assert_eq!(at % 4, 0);
                        fake.half = Some((at, value));
                    }
                    Some((first, low)) => {
                        assert_eq!(at, first + 2);
                        fake.write(first, u32::from(value) << 16 | u32::from(low));
                    }
                }
            }
            (0x40, 0x06) => {
                assert_eq!(value, 0);
                assert!((4..=16).contains(&data.len()) && data.len().is_multiple_of(4));
                for (at, four) in (at..).step_by(4).zip(data.as_chunks().0) {
                    fake.write(at, u32::from_le_bytes(*four));
                }
            }
            (0x40, 0x46) => {
                assert!(value == 0 && [0x230, 0x234].contains(&at));
                let value = u32::from_le_bytes(data.try_into().unwrap());
                fake.configs.insert(at, value);
            }
            (0x40, 0x01) => match (value, at, data.len()) {
                (0x01, 0, 0) => {
                    // Whatever it had is lost.
                    let mut other = Fake::new();
                    (other.who, other.inside, other.time) = (fake.who, fake.inside, fake.time);
                    (other.is_mute, other.is_deaf) = (fake.is_mute, fake.is_deaf);
                    (other.times_on, other.pieces) = (fake.times_on, fake.pieces);
                    *fake = other;
                }
                (0x12, 0, 64) => fake.start_program(data),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:x?}"),
        }
        Ok(data.len())
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result<(), Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        assert!(output < OUTPUTS);
        assert_ne!(fake.register(PORT) & SENDS, 0);
        let (first, rest) = data.split_first_chunk().unwrap();
        let about = u32::from_le_bytes(*first);
        let (body, end) = rest.split_last_chunk::<4>().unwrap();
        assert_eq!((body.len() % 4, end), (0, &[0; 4]));
        if !fake.is_working {
            for (at, value) in [
                (0x800, 1),
                (0x9A0, 0x40_0230),
                (0x9A4, 1),
                (0x9C4, 0x44),
                (0xA6C, 3),
                (PORT, SENDS | RECEIVES),
            ] {
                assert_eq!(fake.register(at), value, "{at:#x}");
            }
            assert_eq!(output, 0);
            assert_eq!(about, 2 << 27 | body.len() as u32);
            assert!(body.len() <= 0x2000);
            assert_eq!(fake.configs[&0x234], (body.len() as u32) << 16);
            let at = fake.configs[&0x230];
            // Each one is counted.
            assert_eq!(fake.register(0x9A8), 1 + (at - 64) / 0x2000);
            fake.pieces += 1;
            fake.memory.extend((at..).zip(body.iter().copied()));
        } else if about & 1 << 30 != 0 {
            assert_eq!(output, 0);
            fake.order(about, body);
        } else {
            assert_eq!(about, body.len() as u32 | 1 << 19 | 1 << 24 | 2 << 25);
            fake.send(output, body);
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<(usize, Vec<u8>)>, Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        if let Some(packet) = fake.arrivals.pop_front() {
            assert!(packet.1.len() <= RECEIVED);
            return Ok(Some(packet));
        }
        let answer = fake.answers.pop_front();
        Ok(answer.map(|answer| (INPUTS - 1, [answer.to_le_bytes(), [0; 4]].concat())))
    }
}

pub fn off() -> (Chip<Wire>, Rc<RefCell<Fake>>) {
    let fake = Rc::new(RefCell::new(Fake::new()));
    (Chip::new(Wire(fake.clone()), SPARE), fake)
}

pub fn started() -> (Chip<Wire>, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = off();
    chip.start(&program()).unwrap();
    (chip, fake)
}
