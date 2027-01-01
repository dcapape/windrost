//! Those of USB seen from outside: their small computer, what it wants to be told, and what it answers.

use super::{Fake, Sent, is_7010};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use wifi_atheros::Clock;
use wifi_atheros::Model;
use wifi_atheros::pci::Gone;
use wifi_atheros::usb::Bus;

const FRAMES: usize = 0;
const ORDERS: usize = 1;

#[derive(Default)]
pub struct Inside {
    /// What has been put in its memory, and whether it is running.
    loaded: Vec<u8>,
    pub is_running: bool,
    pub starts: u32,
    /// Who has which number.
    services: HashMap<u8, u16>,
    has_room: bool,
    is_ready: bool,
    mode: Option<u16>,
    has_begun: bool,
    has_limits: bool,
    is_listening: bool,
    pub tells: bool,
    has_self: bool,
    pub nodes: HashMap<u8, [u8; 6]>,
    /// The speeds of its network: those of before, those of 802.11n, and how.
    pub speeds: Option<(Vec<u8>, Vec<u8>, u32)>,
    /// What it is going to say, and through where.
    pub says: VecDeque<(usize, Vec<u8>)>,
    heard: usize,
    /// It does not answer.
    pub is_silent: bool,
    /// The version that it says that it has.
    pub version: [u8; 4],
}

fn message(whom: u8, body: &[u8]) -> Vec<u8> {
    let size = (body.len() as u16).to_be_bytes();
    [&[whom, 0, size[0], size[1], 0, 0, 0, 0], body].concat()
}

impl Inside {
    pub fn new() -> Self {
        Self {
            version: [0, 1, 0, 4],
            ..Self::default()
        }
    }

    pub fn whom(&self, service: u16) -> u8 {
        let mut all = self.services.iter();
        *all.find(|one| *one.1 == service).expect("not connected").0
    }

    fn say(&mut self, whom: u8, body: &[u8]) {
        self.says.push_back((ORDERS, message(whom, body)));
    }
}

/// The adapter.
#[derive(Clone)]
pub struct Cable(pub Rc<RefCell<Fake>>);

impl Clock for Cable {
    fn now(&self) -> u64 {
        self.0.borrow().now()
    }

    fn rest(&mut self, waited: u64) {
        self.0.borrow_mut().time += if waited > 5 { 1000 } else { 100 };
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.0.borrow_mut().wait(milliseconds);
    }
}

impl Bus for Cable {
    type Error = Gone;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Gone> {
        let mut fake = self.0.borrow_mut();
        fake.check()?;
        let model = fake.model;
        let (start, credits) = if is_7010(model) {
            (0x90_6000, 45)
        } else {
            (0x90_3000, 33)
        };
        let own = &mut fake.inside_usb;
        assert!(!own.is_running, "it already has a program");
        let size = u16::from_le_bytes([request[6], request[7]]);
        assert_eq!((request[0], size as usize), (0x40, data.len()));
        assert_eq!(request[4..6], [0, 0]);
        let place = usize::from(u16::from_le_bytes([request[2], request[3]])) << 8;
        match request[1] {
            0x30 => {
                assert!((1..=4096).contains(&data.len()));
                assert_eq!(place, 0x50_1000 + own.loaded.len());
                own.loaded.extend_from_slice(data);
            }
            0x31 => {
                assert_eq!((place, data.len()), (start, 0));
                assert_eq!(own.loaded, super::program(model));
                own.is_running = true;
                own.starts += 1;
                own.say(0, &[0, 1, 0, credits, 6, 64, 22, 0]);
            }
            other => panic!("{other:x}"),
        }
        Ok(data.len())
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result<(), Gone> {
        let mut fake = self.0.borrow_mut();
        fake.check()?;
        fake.time += 130;
        if output == ORDERS && data == [0xFF; 4] {
            fake.inside_usb = Inside {
                starts: fake.inside_usb.starts,
                version: fake.inside_usb.version,
                ..Inside::default()
            };
            return Ok(());
        }
        if fake.inside_usb.is_silent {
            return Ok(());
        }
        assert!(fake.inside_usb.is_running, "it has no program");
        let data = match output {
            FRAMES => {
                let size = usize::from(u16::from_le_bytes([data[0], data[1]]));
                assert_eq!((size, &data[2..4]), (data.len() - 4, &[0x7E, 0x69][..]));
                &data[4..]
            }
            _ => {
                assert_ne!(data.len() % 64, 0, "it waits for more");
                assert!(data.len() <= 512);
                data
            }
        };
        let size = usize::from(u16::from_be_bytes([data[2], data[3]]));
        assert_eq!((size, data[1]), (data.len() - 8, 0));
        let (whom, body) = (data[0], &data[8..]);
        match (whom, output) {
            (0, ORDERS) => fake.connect(body),
            (_, ORDERS) => fake.obey(whom, body),
            _ => fake.take(whom, body),
        }
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<(usize, Vec<u8>)>, Gone> {
        let mut fake = self.0.borrow_mut();
        fake.check()?;
        Ok(fake.inside_usb.says.pop_front())
    }
}

impl Fake {
    fn is_in_five(&self) -> bool {
        self.register(0x9874) >> 29 & 1 == 0
    }

    fn check(&self) -> Result<(), Gone> {
        if self.is_gone { Err(Gone) } else { Ok(()) }
    }

    fn connect(&mut self, body: &[u8]) {
        let credits = if is_7010(self.model) { 45 } else { 33 };
        let own = &mut self.inside_usb;
        assert!(!own.is_ready);
        match (body[1], body) {
            (2, &[0, _, high, low, 0, 0, down, up, 0, 0]) => {
                let which = u16::from_be_bytes([high, low]);
                assert!((0x100..=0x108).contains(&which));
                assert_eq!([down, up], if which == 0x100 { [3, 4] } else { [2, 1] });
                let whom = own.services.len() as u8 + 1;
                own.services.insert(whom, which);
                own.say(0, &[0, 3, high, low, 0, whom, 6, 0, 0, 0]);
            }
            (5, &[0, _, 1, count]) => {
                assert_eq!(count, credits);
                assert_eq!(own.services.len(), 9);
                own.has_room = true;
            }
            (4, &[0, _]) => {
                assert!(own.has_room);
                own.is_ready = true;
            }
            _ => panic!("{body:?}"),
        }
    }

    fn obey(&mut self, whom: u8, body: &[u8]) {
        let is_five = self.is_in_five();
        let model = self.model;
        let own = &mut self.inside_usb;
        assert!(own.is_ready);
        assert_eq!(own.services[&whom], 0x100);
        let half = |at: usize| u16::from_be_bytes([body[at], body[at + 1]]);
        let (what, number, body) = (half(0), half(2), &body[4..]);
        assert_ne!(number, 0);
        let word = |at: usize| u32::from_be_bytes(body[at..at + 4].try_into().unwrap());
        let mut answer = vec![0];
        match (what, body.len()) {
            (3, 0) => answer = own.version.to_vec(),
            (4, 0) => own.tells = false,
            (5, 0) => {
                assert!(own.nodes.contains_key(&0) && own.is_listening);
                own.tells = true;
            }
            (6, 0) => {
                assert!(own.mode.is_some());
                own.has_begun = true;
            }
            (11, 0) => {}
            (12, 0) => {
                assert!(own.has_begun);
                own.is_listening = true;
            }
            (13, 0) => {
                assert!(!own.tells);
                own.is_listening = false;
            }
            (14, 0) => own.is_listening = false,
            (15, 2) => {
                // It is told each time that it changes, and it is right.
                assert_eq!(body, [0, u8::from(!is_five)]);
                own.mode = Some(body[1].into());
            }
            (16, 22) => {
                assert!(own.has_self);
                let (mac, network): ([u8; 6], [u8; 6]) = (
                    body[..6].try_into().unwrap(),
                    body[6..12].try_into().unwrap(),
                );
                let (node, is_own) = (body[12], body[14] == 1);
                assert_eq!((node == 0, body[13]), (is_own, 0));
                assert_eq!(network, if is_own { [0; 6] } else { mac });
                assert!(own.nodes.insert(node, mac).is_none(), "it already had it");
            }
            (17, 1) => {
                assert!(own.nodes.remove(&body[0]).is_some(), "it did not have it");
                own.speeds = None;
            }
            (18, 12) => {
                assert!(own.has_self && own.nodes.is_empty());
                own.has_self = false;
            }
            (19, 12) => {
                assert!(!own.has_self && own.has_limits);
                assert_eq!(
                    (body[..2].to_vec(), &body[9..11]),
                    (vec![0, 1], &[9, 0][..])
                );
                assert_eq!(body[2..8], super::OWN);
                own.has_self = true;
            }
            (20, 4..=32) => {
                let all = (0..body.len()).step_by(4).map(word);
                let all: Vec<u32> = all.collect();
                let all = all.into_iter().map(|register| self.read(register));
                answer = all.flat_map(u32::to_be_bytes).collect();
            }
            (21, 8..=496) => {
                assert_eq!(body.len() % 8, 0);
                for at in (0..body.len()).step_by(8) {
                    let (register, value) = (word(at), word(at + 4));
                    if register == 0x7000 && value & 3 != 0 {
                        let own = &self.inside_usb;
                        assert!(!own.is_listening && !own.tells, "it is using it");
                    }
                    self.write(register, value);
                }
            }
            (23, 72) => {
                assert_eq!(body[..2], [1, 1]);
                assert!(own.nodes.contains_key(&1));
                let list = |at: usize| body[at + 1..][..usize::from(body[at])].to_vec();
                let (old, new) = (list(8), list(39));
                assert!(!old.is_empty());
                assert!(old.iter().all(|speed| *speed & 0x80 == 0));
                assert_eq!(word(4) & 8 != 0, !new.is_empty());
                let count = if is_7010(model) { 16 } else { 8 };
                assert!(new.iter().all(|which| *which < count));
                let has_two = new.iter().any(|which| *which >= 8);
                assert_eq!(word(4) & 1 != 0, has_two);
                own.speeds = Some((old, new, word(4)));
            }
            (24, 8) => {
                let speaks = if is_7010(model) { 3 } else { 1 };
                assert_eq!(body, [0, 0, 0xFF, 0xFF, 0xFF, 0, speaks, 0]);
                own.has_limits = true;
            }
            other => panic!("{other:?}"),
        }
        let head = [what.to_be_bytes(), number.to_be_bytes()].concat();
        self.inside_usb.say(whom, &[&head[..], &answer].concat());
    }

    /// A frame that goes out.
    fn take(&mut self, whom: u8, body: &[u8]) {
        assert_eq!(self.register(0x981C), 1, "it rests");
        // How the memory that it shares is written.
        let turned = if self.model == Model::Ar9271 { 0xA } else { 5 };
        assert_eq!(self.register(0x14), turned);
        let mode = u16::from(!self.is_in_five());
        assert_eq!(self.inside_usb.mode, Some(mode));
        let own = &self.inside_usb;
        assert!(own.tells);
        let service = own.services[&whom];
        let queue = match service {
            0x104 | 0x105 => 3,
            0x106 => 2,
            0x107 => 1,
            0x108 => 0,
            other => panic!("{other:x}"),
        };
        let (node, cookie, key, frame) = if service == 0x104 {
            (body[0], body[6], body[5], &body[8..])
        } else {
            assert_eq!(body[0], 2);
            (body[1], body[10], body[9], &body[12..])
        };
        assert_eq!(key, 0xFF);
        let is_data = frame[0] & 0x0C == 8;
        assert_eq!(is_data, service != 0x104);
        let is_its = own.nodes.get(&1).is_some_and(|mac| frame[4..10] == mac[..]);
        assert_eq!(node, is_its.into());
        let mut frame = frame.to_vec();
        let start = super::header(&frame).unwrap();
        frame.drain(start..start + start % 4);
        if self.is_stuck {
            return;
        }
        // It is the one that chooses: as if it had been once, at the slowest one.
        let mut words = [0; 32];
        (words[13], words[14]) = (1 << 16, 0x1B);
        self.sent.push(Sent {
            queue,
            words,
            frame,
            row: (1, 0),
            has_arrived: true,
            channel: 0,
        });
        let tells = self.inside_usb.whom(0x100);
        self.inside_usb
            .say(tells, &[0x10, 7, 0, 0, 1, cookie, whom << 4, 1]);
    }

    /// Leaves it as it is, and says how it came.
    pub fn leave_usb(&mut self, whole: &[u8], strength: i8, end: u32, more: u32) {
        if !self.inside_usb.is_listening || self.register(0x08) & 4 == 0 {
            return;
        }
        let mut about = [0; 40];
        about[8..10].copy_from_slice(&(whole.len() as u16).to_be_bytes());
        about[10] = (end >> 2 & 1 | end >> 3 & 2) as u8;
        about[12] = strength as u8;
        about[22] = (more >> 12 & 1) as u8;
        let whom = self.inside_usb.whom(0x107);
        let whole = message(whom, &[&about[..], whole].concat());
        let size = (whole.len() as u16).to_le_bytes();
        let mut all = [&size[..], &[0, 0x4E], &whole].concat();
        let own = &mut self.inside_usb;
        own.heard += 1;
        // Some come in two pieces, and others after something that has nothing to do with them.
        if own.heard.is_multiple_of(3) {
            all.resize(all.len().next_multiple_of(4), 0);
            let rest = all.split_off(all.len() / 2);
            own.says.push_back((FRAMES, all));
            own.says.push_back((ORDERS, vec![1, 2, 3]));
            own.says.push_back((FRAMES, rest));
        } else {
            own.says.push_back((FRAMES, all));
        }
    }
}
