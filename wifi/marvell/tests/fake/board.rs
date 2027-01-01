//! The way of PCI Express: its configuration, its registers, the loader of its program and its rings.

use super::program::{How, OWN, Out, Program, half, word};
use super::{made_up, world};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::station::Action;
use wifi::wire::Report;
use wifi::{Band, Mac};
use wifi_card::Clock;
use wifi_marvell::pci::{self, MEMORY, Model};
use wifi_marvell::{Chip, Slot};

/// Where the card sees the memory of the computer.
const ADDRESS: u32 = 0x3000_0000;
const WORKS: u32 = 0xFEDC_BA00;
const WINDOW: u32 = 0xE000_0004;
const EXPRESS: usize = 0x70;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    /// It wants so many bytes, which are the header of a block or not.
    Loads(usize, bool),
    /// Its program begins at that moment.
    Goes(u64),
    Works,
    /// It says nothing.
    Stuck,
}

pub struct Fake {
    pub model: Model,
    pub now: u64,
    pub is_gone: bool,
    /// It is taken out when it has been touched so many times.
    pub goes_after: Option<u32>,
    pub program: Program,
    pub files: Vec<Vec<u8>>,
    /// What it has received of the file.
    pub received: Vec<u8>,
    /// It says that so many pieces have arrived damaged.
    pub damages: u32,
    pub is_by_serial: bool,
    pub revision: u32,
    /// Its Bluetooth goes on working when it is reset.
    pub keeps_bluetooth: bool,
    pub can_reset: bool,
    pub resets: u32,
    /// Another one is bringing the program.
    pub is_shared: bool,
    pub never_starts: bool,
    memory: Vec<u8>,
    config: Vec<u32>,
    /// Until when the configuration does not answer.
    away: u64,
    stage: Stage,
    wanted: u32,
    /// How many times it is looked at before it says something.
    slow: u32,
    bells: u32,
    events: u32,
    mask: u32,
    other_mask: u32,
    order: [u32; 2],
    size: u32,
    answer: [u32; 2],
    door: u32,
    pub is_there: bool,
    has_been_reset: bool,
    /// Where the rings are: what is sent, what is received and the news.
    rings: [u32; 3],
    /// How far each one has got, counting two turns.
    sent: [u32; 2],
    received_at: [u32; 2],
    news_at: [u32; 2],
    is_open: bool,
    has_been_read: bool,
    /// It does not take what it is given to send.
    pub is_stopped: bool,
    /// The program no longer says that it works.
    pub is_fallen: bool,
}

pub fn how(model: Model) -> How {
    How {
        has_rings: true,
        has_long_search: true,
        longest: 4096,
        accepts: 4096,
        antennas: 2,
        generation: if model == Model::W8897 { 15 } else { 16 },
        has_new_keys: true,
        has_five: true,
        fast: 1 << 17 | 0b1111 << 22 | 1 << 26 | 1 << 29,
        faster: 0x339F_79B2,
        channels: Some(world::board_channels(true)),
        refuses: Vec::new(),
        is_mute: Vec::new(),
        mac: OWN,
        hides_nothing: false,
        hides_marks: false,
    }
}

impl Fake {
    fn new(model: Model) -> Self {
        let files = match model {
            Model::W8897 => vec![made_up(false, false)],
            Model::W8997 => vec![made_up(true, true)],
        };
        let mut fake = Self {
            model,
            now: 1000,
            is_gone: false,
            goes_after: None,
            program: Program::new(how(model)),
            files,
            received: Vec::new(),
            damages: 0,
            is_by_serial: false,
            revision: 0x1200,
            keeps_bluetooth: false,
            can_reset: true,
            resets: 0,
            is_shared: false,
            never_starts: false,
            memory: vec![0xA5; MEMORY],
            config: vec![0; 64],
            away: 0,
            stage: Stage::Loads(16, true),
            wanted: 16,
            slow: 0,
            bells: 0,
            events: 0,
            mask: 0,
            other_mask: 0,
            order: [0; 2],
            size: 0,
            answer: [0; 2],
            door: 0,
            is_there: false,
            has_been_reset: false,
            rings: [0; 3],
            sent: [0; 2],
            received_at: [0; 2],
            news_at: [0; 2],
            is_open: false,
            has_been_read: false,
            is_stopped: false,
            is_fallen: false,
        };
        fake.config[6] = WINDOW;
        fake.config[4] = 0xD000_000C;
        fake.config[15] = 0x0100 | 11;
        fake.set_fixed();
        fake
    }

    /// What does not change in its configuration.
    fn set_fixed(&mut self) {
        let product = if self.model == Model::W8897 {
            0x2B38
        } else {
            0x2B42
        };
        self.config[0] = product << 16 | 0x11AB;
        self.config[1] |= 0x0010_0000;
        self.config[13] = 0x40;
        self.config[0x40 / 4] = 0x5001;
        self.config[0x50 / 4] = 0x7005;
        self.config[EXPRESS / 4] = 0x0002_0010;
        self.config[EXPRESS / 4 + 1] = u32::from(self.can_reset) << 28;
    }

    fn reset(&mut self) {
        self.resets += 1;
        self.config = vec![0; 64];
        self.set_fixed();
        self.away = self.now + 250;
        self.has_been_reset = self.keeps_bluetooth;
        self.restart();
    }

    fn restart(&mut self) {
        (self.stage, self.wanted) = (Stage::Loads(16, true), 16);
        (self.bells, self.events, self.mask, self.other_mask) = (0, 0, 0, 0);
        (self.answer, self.order, self.is_there) = ([0; 2], [0; 2], false);
        (self.sent, self.received_at, self.news_at) = ([0; 2], [0; 2], [0; 2]);
        (self.is_open, self.is_fallen) = (false, false);
        self.received.clear();
        self.program.restart();
    }

    /// It was already working when the computer started.
    pub fn is_awake(&mut self) {
        self.stage = Stage::Works;
    }

    /// Another one brings it its program, and it works from then on.
    pub fn is_awake_at(&mut self, time: u64) {
        self.stage = Stage::Goes(time);
    }

    /// Its loader wants nothing.
    pub fn is_stuck(&mut self) {
        (self.stage, self.wanted, self.can_reset) = (Stage::Stuck, 0, false);
        self.set_fixed();
    }

    pub fn set_can_reset(&mut self, can_reset: bool) {
        self.can_reset = can_reset;
        self.set_fixed();
    }

    /// It wants more than what it can.
    pub fn set_wanted(&mut self, wanted: u32) {
        self.wanted = wanted;
    }

    fn touch(&mut self) -> bool {
        if let Some(count) = &mut self.goes_after {
            if *count == 0 {
                self.is_gone = true;
            } else {
                *count -= 1;
            }
        }
        if let Stage::Goes(time) = self.stage
            && self.now >= time
            && !self.never_starts
        {
            self.stage = Stage::Works;
        }
        let can_be_seen = self.config[1] & 2 != 0 && self.config[6] == WINDOW;
        !self.is_gone && self.now >= self.away && can_be_seen
    }

    /// Only a card that is allowed to can touch the memory of the computer.
    fn at(&self, address: u32, size: usize) -> usize {
        assert!(self.config[1] & 4 != 0, "it is not allowed to");
        let at = address.checked_sub(ADDRESS).unwrap() as usize;
        assert!(at + size <= MEMORY);
        at
    }

    fn see(&self, address: u32, size: usize) -> Vec<u8> {
        let at = self.at(address, size);
        self.memory[at..at + size].to_vec()
    }

    fn leave(&mut self, address: u32, data: &[u8]) {
        let at = self.at(address, data.len());
        self.memory[at..at + data.len()].copy_from_slice(data);
    }

    fn turn(&self) -> u32 {
        if self.model == Model::W8897 { 10 } else { 12 }
    }

    /// As the places are written: the index and the turn.
    fn written(count: u32, size: u32, turn: u32) -> u32 {
        let turns = count / size % 2;
        (turns << turn) | (count % size)
    }

    fn places(&self) -> (u32, u32) {
        match self.model {
            Model::W8897 => (0xC05C, 0xC08C),
            Model::W8997 => (0xC174, 0xC1A4),
        }
    }

    fn read(&mut self, register: u32) -> u32 {
        if !self.touch() {
            return !0;
        }
        let (_, places) = self.places();
        let is_new = self.stage != Stage::Works;
        match register {
            0 => {
                self.has_been_read = true;
                0x55
            }
            8 => 0x7711,
            0xC58 => {
                assert_eq!((self.model, self.door), (Model::W8897, 0x80C0_0000));
                0x0055_0000 | self.revision | 0x42
            }
            0xC1C => {
                self.slow = self.slow.saturating_sub(1);
                if self.slow > 0 {
                    self.bells | 2
                } else {
                    self.bells
                }
            }
            0xC30 => {
                // Said once more, or not said.
                self.flush();
                self.events
            }
            0xC40 if is_new => {
                self.slow = self.slow.saturating_sub(1);
                if self.slow > 0 { 0 } else { self.wanted }
            }
            0xC44 => match self.stage {
                _ if self.is_fallen => 0xDEAD,
                Stage::Works => WORKS,
                _ if self.is_shared => 1,
                _ => 0,
            },
            0xCD0 if is_new && self.answer == [0; 2] => {
                assert_eq!(self.model, Model::W8997);
                0x70 | if self.is_by_serial { 3 } else { 5 }
            }
            0xCD4 if is_new && self.answer == [0; 2] => 0x9924,
            0xCEC => Self::written(self.news_at[1], 8, 7),
            0xCF4 if self.has_been_reset => 0xFEDC_BABA,
            0xCF4 => 0,
            _ if register == places => {
                let sent = Self::written(self.sent[1], 32, self.turn());
                let received = Self::written(self.received_at[1], 32, self.turn());
                sent << 16 | received
            }
            other => panic!("{other:x} is read"),
        }
    }

    fn write(&mut self, register: u32, value: u32) {
        if !self.touch() {
            return;
        }
        let (places, _) = self.places();
        match register {
            0xC10 => self.order[0] = value,
            0xC14 => self.order[1] = value,
            0xC18 => self.ring(value),
            // With zeros, and only what has been seen.
            0xC30 => self.events &= value,
            0xC34 => self.mask = value,
            0xC3C => {
                assert_eq!(value, 0xF);
                self.other_mask = value;
            }
            0xC40 => self.size = value,
            0xC44 => {
                assert_eq!((value, self.stage), (WORKS, Stage::Works));
                self.events |= 8;
            }
            0xC58 => self.door = value,
            0xCD0 => self.answer[0] = value,
            0xCD4 => self.answer[1] = value,
            0xCE8 => {
                self.news_at[0] += 1;
                let expected = Self::written(self.news_at[0] + 8, 8, 7);
                assert_eq!(value, expected);
                assert!(self.news_at[0] <= self.news_at[1]);
            }
            0xCF0 => self.is_there = value == WORKS,
            _ if register == places => self.set_places(value),
            other => panic!("{other:x} is written"),
        }
    }

    fn set_places(&mut self, value: u32) {
        assert_eq!(self.stage, Stage::Works);
        let turn = self.turn();
        // It goes forward until it is there, and not more than what there is.
        while Self::written(self.sent[0], 32, turn) != value >> 16 {
            self.sent[0] += 1;
            assert!(self.sent[0] - self.sent[1] <= 32);
            self.has_been_read = false;
        }
        while Self::written(self.received_at[0] + 32, 32, turn) != value & 0xFFFF {
            self.received_at[0] += 1;
            assert!(self.received_at[0] <= self.received_at[1]);
        }
        self.is_open = true;
    }

    fn ring(&mut self, bells: u32) {
        match (self.stage, bells) {
            (Stage::Loads(size, is_header), 2) => {
                assert!(self.is_there && self.mask == 0 && self.other_mask == 0xF);
                self.load(size, is_header);
            }
            (Stage::Works, 1) => {
                assert!(self.has_been_read, "nothing has been read before");
                self.send();
            }
            (Stage::Works, 2) => {
                assert!(self.is_there && self.mask == 0xF);
                let front = self.see(self.order[0], 4);
                let size = usize::from(half(&front, 0));
                assert_eq!((self.order[1], half(&front, 2)), (0, 1));
                assert_eq!(size, self.size as usize);
                assert!(self.answer[0] != 0 && self.answer[1] == 0);
                let order = self.see(self.order[0] + 4, size - 4);
                if half(&order, 0) == 0xFA {
                    self.open_rings(&order[8..]);
                }
                self.program.order(&order);
            }
            (Stage::Works, 32) => assert_eq!(self.news_at[0], self.news_at[1]),
            other => panic!("{other:?}"),
        }
    }

    fn load(&mut self, size: usize, is_header: bool) {
        let whole = self.size as usize;
        assert!(whole.is_multiple_of(256) && whole >= size && self.order[1] == 0);
        let data = self.see(self.order[0], size);
        self.slow = 4;
        if self.damages > 0 && self.received.len() > 1000 {
            self.damages -= 1;
            self.wanted = size as u32 | 1;
            return;
        }
        self.received.extend(&data);
        self.stage = match is_header {
            true => match word(&data, 0) {
                4 => Stage::Goes(self.now + 350),
                6 | 7 => Stage::Loads(16, true),
                _ => Stage::Loads(word(&data, 8) as usize, false),
            },
            false => Stage::Loads(16, true),
        };
        self.wanted = match self.stage {
            Stage::Loads(size, _) => size as u32,
            _ => 0,
        };
    }

    fn open_rings(&mut self, body: &[u8]) {
        let numbers: Vec<u32> = (0..11).map(|at| word(body, at * 4)).collect();
        for (at, count) in [(0, 32), (3, 32), (6, 8)] {
            assert_eq!(numbers[at + 1..at + 3], [0, count]);
            self.rings[at / 3] = numbers[at];
        }
        assert_eq!(numbers[9..], [0, 0]);
        (self.sent, self.received_at, self.news_at) = ([0; 2], [0; 2], [0; 2]);
        self.is_open = false;
    }

    /// Where a buffer of one of the rings of frames is.
    fn entry(&self, ring: usize, index: u32) -> (u32, usize) {
        let entry = self.see(self.rings[ring] + index * 20, 20);
        assert_eq!((half(&entry, 0), half(&entry, 2)), (3, 0));
        assert_eq!(half(&entry, 4), half(&entry, 6));
        assert_eq!((word(&entry, 12), word(&entry, 16)), (0, 0));
        let address = word(&entry, 8);
        assert_eq!(address % 64, 0);
        (address, half(&entry, 4).into())
    }

    fn send(&mut self) {
        while !self.is_stopped && self.sent[1] < self.sent[0] {
            let (address, size) = self.entry(0, self.sent[1] % 32);
            let data = self.see(address, size);
            assert_eq!((usize::from(half(&data, 0)), half(&data, 2)), (size, 0));
            self.program.frame(&data[4..]);
            self.sent[1] += 1;
            self.events |= 1;
        }
    }

    /// Goes on with what it had not sent.
    pub fn resume(&mut self) {
        self.is_stopped = false;
        self.send();
    }

    /// Gives the computer what the program says, while there is room.
    fn flush(&mut self) {
        let mut kept = std::collections::VecDeque::new();
        while let Some(one) = self.program.out.pop_front() {
            let front =
                |size: usize, kind: u16| [(size + 4) as u16, kind].map(u16::to_le_bytes).concat();
            match one {
                Out::Answer(data) if self.answer[0] != 0 && self.events & 4 == 0 => {
                    let whole = [front(data.len(), 1), data].concat();
                    self.leave(self.answer[0], &whole);
                    self.events |= 4;
                }
                Out::News(data) if self.news_at[1] - self.news_at[0] < 8 => {
                    let index = self.news_at[1] % 8;
                    let entry = self.see(self.rings[2] + index * 12, 12);
                    assert_eq!((half(&entry, 8), half(&entry, 10)), (2048, 0));
                    assert_eq!(word(&entry, 4), 0);
                    let whole = [front(data.len(), 3), data].concat();
                    self.leave(word(&entry, 0), &whole);
                    self.news_at[1] += 1;
                    self.events |= 8;
                }
                Out::Frame(data)
                    if self.is_open && self.received_at[1] - self.received_at[0] < 32 =>
                {
                    let (address, size) = self.entry(1, self.received_at[1] % 32);
                    assert_eq!(size, 4096);
                    let whole = [front(data.len(), 0), data].concat();
                    self.leave(address, &whole);
                    self.received_at[1] += 1;
                    self.events |= 2;
                }
                other => kept.push_back(other),
            }
        }
        self.program.out = kept;
    }

    /// Puts anything where the frames or the news go, without looking at whether it is right.
    pub fn scribble(&mut self, is_news: bool, data: &[u8]) {
        if is_news {
            let index = self.news_at[1] % 8;
            let entry = self.see(self.rings[2] + index * 12, 12);
            self.leave(word(&entry, 0), &data[..data.len().min(2048)]);
            self.news_at[1] += 1;
        } else {
            let (address, _) = self.entry(1, self.received_at[1] % 32);
            self.leave(address, &data[..data.len().min(4096)]);
            self.received_at[1] += 1;
        }
    }

    /// Says that it has got where it cannot have.
    pub fn is_mad(&mut self, which: u32) {
        match which {
            0 => self.sent[1] += 5,
            1 => self.received_at[1] += 40,
            _ => self.news_at[1] += 11,
        }
    }
}

#[derive(Clone)]
pub struct InSlot(pub Rc<RefCell<Fake>>);

impl Clock for InSlot {
    fn now(&self) -> u64 {
        self.0.borrow().now
    }

    fn rest(&mut self, _: u64) {
        self.sleep(1);
    }

    fn sleep(&mut self, milliseconds: u64) {
        let mut fake = self.0.borrow_mut();
        fake.now += milliseconds;
        fake.program.now = fake.now;
    }
}

impl wifi_card::Slot for InSlot {
    fn read(&mut self, register: u32) -> u32 {
        assert!(register.is_multiple_of(4) && u64::from(register) < pci::REGISTERS);
        self.0.borrow_mut().read(register)
    }

    fn write(&mut self, register: u32, value: u32) {
        self.0.borrow_mut().write(register, value);
    }

    fn address(&self) -> u32 {
        ADDRESS
    }

    fn word(&mut self, at: usize) -> u32 {
        word(&self.0.borrow().memory, at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        self.store(at, &value.to_le_bytes());
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.0.borrow().memory[at..at + target.len()]);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.0.borrow_mut().memory[at..at + data.len()].copy_from_slice(data);
    }
}

impl Slot for InSlot {
    fn configuration(&mut self, at: u32) -> u32 {
        let fake = self.0.borrow();
        assert!(at.is_multiple_of(4) && at < 256);
        match fake.is_gone || fake.now < fake.away {
            true => !0,
            false => fake.config[at as usize / 4],
        }
    }

    fn set_configuration(&mut self, at: u32, value: u32) {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone || fake.now < fake.away {
            return;
        }
        if at as usize == EXPRESS + 8 && value & 1 << 15 != 0 {
            assert_eq!(fake.config[1] & 4, 0, "it still uses the memory");
            return fake.reset();
        }
        // The state is not written, but cleared.
        let kept = if at == 4 {
            fake.config[1] & 0xFFFF_0000
        } else {
            0
        };
        assert!(at != 4 || value >> 16 == 0);
        fake.config[at as usize / 4] = value | kept;
    }
}

pub type Shared = Rc<RefCell<Fake>>;

pub fn made(model: Model) -> (Chip<InSlot>, Shared) {
    let fake = Rc::new(RefCell::new(Fake::new(model)));
    (Chip::new(InSlot(fake.clone()), model), fake)
}

pub fn started(model: Model) -> (Chip<InSlot>, Shared) {
    started_with(model, |_| {})
}

pub fn started_with(model: Model, change: impl FnOnce(&mut Fake)) -> (Chip<InSlot>, Shared) {
    let (mut chip, fake) = made(model);
    change(&mut fake.borrow_mut());
    chip.identify().unwrap();
    let files = fake.borrow().files.clone();
    assert_eq!(chip.start(&files), Ok(()));
    (chip, fake)
}

impl world::Device for Chip<InSlot> {
    fn mac(&self) -> Mac {
        self.mac()
    }

    fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        self.abilities()
    }

    fn skills(&self) -> wifi::security::Skills {
        self.skills()
    }

    fn hear(&mut self) -> Vec<Report> {
        self.receive().unwrap()
    }

    fn obey(&mut self, action: &Action) {
        self.perform(action).unwrap();
    }
}

impl world::Side for Fake {
    fn program(&mut self) -> &mut Program {
        &mut self.program
    }

    fn now(&self) -> u64 {
        self.now
    }

    fn wait(&mut self, milliseconds: u64) {
        self.now += milliseconds;
        self.program.now = self.now;
    }
}
