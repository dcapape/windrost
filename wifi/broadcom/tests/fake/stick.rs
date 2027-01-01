//! A made-up adapter of USB: how it receives its program, and the orders and frames of afterwards.
#![allow(dead_code)]

use super::program::{How, OWN, Out, Program, half, word};
use super::world;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use wifi::station::Action;
use wifi::wire::Report;
use wifi::{Band, Mac};
use wifi_broadcom::Clock;
use wifi_broadcom::usb::{Bus, Stick};

const INTERFACE: u8 = 1;
pub const PACKET: usize = 512;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Asleep,
    Receives,
    /// It has been let go, and begins at that moment.
    Goes(u64),
    Works,
}

pub struct Fake {
    pub chip: u32,
    pub revision: u32,
    pub now: u64,
    pub is_gone: bool,
    /// It is taken out when it has been touched so many times.
    pub goes_after: Option<u32>,
    pub file: Vec<u8>,
    /// It comes back as another adapter when it has its program.
    pub comes_back: bool,
    /// It says that what it has received is wrong.
    pub finds_wrong: bool,
    pub program: Program,
    stage: Stage,
    received: Vec<u8>,
    /// What it still does not say that it has received.
    slow: u32,
    answers: VecDeque<Vec<u8>>,
    /// What arrives in the way that it does.
    pub out: VecDeque<Vec<u8>>,
    /// A frame of whole packets has to be followed by an empty one.
    needs_empty: bool,
    pub is_settled: bool,
}

/// A file that is not one, with the header that the real ones have.
pub fn made_up(size: usize) -> Vec<u8> {
    let mut data = super::dice(size as u32 | 1, size);
    data[..4].copy_from_slice(b"HDR0");
    let numbers = [
        size as u32,
        0x1234_5678,
        0x0001_0020,
        size as u32 - 100,
        0x81,
        0x31C,
    ];
    for (number, value) in numbers.into_iter().enumerate() {
        data[4 + 4 * number..][..4].copy_from_slice(&value.to_le_bytes());
    }
    data
}

impl Fake {
    pub fn new(chip: u32, revision: u32) -> Self {
        let is_old = chip != 43569 && chip != 43566 && chip != 0x4373;
        let how = How {
            mac: OWN,
            limits: None,
            is_old_dialect: is_old,
            scan_version: None,
            wireless_version: None,
            join_version: None,
            protects_orders: !is_old,
            has_long_events: !is_old,
            has_five: chip != 43143,
            refuses: Vec::new(),
            is_mute: None,
            says: HashMap::new(),
        };
        Self {
            chip,
            revision,
            now: 1000,
            is_gone: false,
            goes_after: None,
            // Of whole packets at the end, which would be one that does not finish.
            file: made_up(1500 * 20 + 64 * 3),
            comes_back: false,
            finds_wrong: false,
            program: Program::new(how),
            stage: Stage::Asleep,
            received: Vec::new(),
            slow: 0,
            answers: VecDeque::new(),
            out: VecDeque::new(),
            needs_empty: false,
            is_settled: false,
        }
    }

    /// The one that comes back, with its program.
    pub fn plug_in(&mut self) {
        (self.is_gone, self.comes_back) = (false, false);
    }

    fn touch(&mut self) -> Result<(), ()> {
        if let Some(count) = &mut self.goes_after {
            if *count == 0 {
                self.is_gone = true;
            } else {
                *count -= 1;
            }
        }
        if let Stage::Goes(time) = self.stage
            && self.now >= time
        {
            self.stage = Stage::Works;
            self.is_gone = self.comes_back;
        }
        if self.is_gone { Err(()) } else { Ok(()) }
    }

    fn state(&mut self) -> Vec<u8> {
        let count = self.received.len();
        let is_whole = count == self.file.len();
        let state = match self.stage {
            _ if self.finds_wrong && is_whole => 3,
            _ if is_whole => 4,
            _ if count > 0 => 1,
            _ => 0,
        };
        // It takes its time to find out.
        self.slow = self.slow.saturating_sub(1);
        let known = if self.slow > 0 { count - 1 } else { count };
        [state, known as u32].map(u32::to_le_bytes).concat()
    }

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, ()> {
        self.touch()?;
        let size = usize::from(half(&request, 6));
        assert_eq!((half(&request, 2), size), (0, data.len()));
        let answer = match request[0] {
            0xC1 => {
                assert_eq!(request[4], 0);
                self.early(request[1], size)
            }
            0x21 => {
                assert_eq!(request[1..6], [0, 0, 0, INTERFACE, 0]);
                self.order(data);
                return Ok(size);
            }
            0xA1 => {
                assert_eq!(request[1..6], [1, 0, 0, INTERFACE, 0]);
                self.answers.pop_front().unwrap_or_default()
            }
            other => panic!("{other:x}"),
        };
        let count = answer.len().min(size);
        data[..count].copy_from_slice(&answer[..count]);
        Ok(count)
    }

    fn early(&mut self, order: u8, size: usize) -> Vec<u8> {
        match order {
            0 => self.state(),
            2 => {
                assert_eq!(self.received, self.file);
                assert_eq!(self.stage, Stage::Receives);
                self.stage = Stage::Goes(self.now + 250);
                self.program.restart();
                self.state()
            }
            3 => {
                assert_eq!(self.stage, Stage::Asleep);
                self.stage = Stage::Receives;
                self.received.clear();
                self.state()
            }
            5 => {
                assert_eq!(size, 24);
                let chip = if self.stage == Stage::Works {
                    0xA123
                } else {
                    self.chip
                };
                [chip, self.revision, 0x7_0000, 0, 0, 0]
                    .map(u32::to_le_bytes)
                    .concat()
            }
            8 => {
                assert_eq!(self.stage, Stage::Works);
                self.is_settled = true;
                vec![0; size]
            }
            other => panic!("{other}"),
        }
    }

    fn order(&mut self, message: &[u8]) {
        assert!(self.is_settled && message.len() <= 1518);
        let (number, size, about) = (word(message, 0), word(message, 4), word(message, 8));
        assert_eq!(word(message, 12), 0);
        assert_eq!(message.len(), (size as usize + 16).min(1518));
        assert_eq!(about & 0xFFFD, 0);
        let changes = about & 2 != 0;
        assert_eq!(changes, !matches!(number, 1 | 127 | 262), "{number}");
        let data = &message[16..];
        // The program needs to know where what it is told ends.
        let Some(answer) = self.program.order(number, data, size as usize) else {
            return;
        };
        let (failed, status, data) = match answer {
            Ok(data) => (0, 0, data),
            Err(status) => (1, status, Vec::new()),
        };
        let header = [number, size, about | failed, status as u32].map(u32::to_le_bytes);
        self.answers
            .push_back([&header.concat()[..], &data].concat());
        world::Side::flush(self);
    }

    fn send(&mut self, data: &[u8]) -> Result<(), ()> {
        self.touch()?;
        if self.stage == Stage::Receives {
            assert!(!data.is_empty() && !data.len().is_multiple_of(64) && data.len() <= 1500);
            self.received.extend(data);
            assert!(self.file.starts_with(&self.received));
            self.slow = 3;
            return Ok(());
        }
        assert_eq!(self.stage, Stage::Works);
        assert_eq!(std::mem::take(&mut self.needs_empty), data.is_empty());
        if data.is_empty() {
            return Ok(());
        }
        self.needs_empty = data.len().is_multiple_of(PACKET);
        assert_eq!(
            (data[0], data[1] & 0xF8, &data[2..4]),
            (0x20, 0, &[0, 0][..])
        );
        self.program.send(&data[4..]);
        Ok(())
    }
}

impl world::Side for Fake {
    fn program(&mut self) -> &mut Program {
        &mut self.program
    }

    fn now(&self) -> u64 {
        self.now
    }

    fn flush(&mut self) {
        while let Some(out) = self.program.out.pop_front() {
            let (Out::News(data) | Out::Frame(data)) = out;
            // Some say things before the frame.
            self.out
                .push_back([&[0x24, 0, 0, 2][..], &[7; 8], &data].concat());
        }
    }
}

pub type Shared = Rc<RefCell<Fake>>;

/// The adapter, in its port.
pub struct InPort(pub Shared);

impl Clock for InPort {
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

impl Bus for InPort {
    type Error = ();

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, ()> {
        self.0.borrow_mut().control(request, data)
    }

    fn interface(&self) -> u8 {
        INTERFACE
    }

    fn packet(&self) -> usize {
        PACKET
    }

    fn send(&mut self, data: &[u8]) -> Result<(), ()> {
        self.0.borrow_mut().send(data)
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, ()> {
        let mut fake = self.0.borrow_mut();
        fake.touch()?;
        Ok(fake.out.pop_front())
    }
}

impl world::Device for Stick<InPort> {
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

pub fn made((chip, revision): (u32, u32)) -> (Stick<InPort>, Shared) {
    let fake = Rc::new(RefCell::new(Fake::new(chip, revision)));
    (Stick::new(InPort(fake.clone()), [2, 9, 9, 9, 9, 9]), fake)
}

pub fn started(kind: (u32, u32)) -> (Stick<InPort>, Shared) {
    let (mut stick, fake) = made(kind);
    let file = fake.borrow().file.clone();
    stick.start(&[file]).unwrap();
    (stick, fake)
}
