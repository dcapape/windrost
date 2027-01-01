//! The way of USB: how it receives its program, and the orders and frames of afterwards.

use super::program::{How, OWN, Out, Program, word};
use super::{made_up, world};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use wifi::station::Action;
use wifi::wire::Report;
use wifi::{Band, Mac};
use wifi_card::Clock;
use wifi_marvell::usb::{self, Bus, Stick, Way};

pub const PACKET: usize = 512;
const ORDER: u32 = 0xF00D_FACE;
const NEWS: u32 = 0xBEEF_FACE;

/// The product of each one with its program.
pub const ALL: [u16; 4] = [0x2042, 0x2044, 0x204A, 0x204E];

pub fn without_program(product: u16) -> u16 {
    if product == 0x204E {
        0x2052
    } else {
        product - 1
    }
}

pub struct Fake {
    pub now: u64,
    pub is_gone: bool,
    pub goes_after: Option<u32>,
    pub program: Program,
    pub is_running: bool,
    pub file: Vec<u8>,
    /// The next number that it expects, once it has been greeted.
    next: Option<u32>,
    pub received: Vec<u8>,
    /// Those of what it says of its blocks that are wrong, and those that are lost.
    pub damages: u32,
    pub loses: u32,
    /// Its Bluetooth is receiving the program of both.
    pub is_shared: bool,
    /// When it goes to come back as another one.
    goes_at: Option<u64>,
    pub never_goes: bool,
    needs_empty: Option<Way>,
    /// What arrives in any case.
    pub out: VecDeque<(Way, Vec<u8>)>,
}

fn how(product: u16) -> How {
    let is_newest = product == 0x204E;
    let has_five = product != 0x204A;
    How {
        has_rings: false,
        has_long_search: is_newest || product == 0x2042,
        longest: if is_newest { 4096 } else { 2048 },
        accepts: 2048,
        antennas: if is_newest || product == 0x2044 { 2 } else { 1 },
        generation: if is_newest { 16 } else { 14 },
        has_new_keys: is_newest,
        has_five,
        fast: 1 << 17 | 3 << 23,
        faster: if is_newest { 0x339F_79B2 } else { 0 },
        channels: (product != 0x2042).then(|| world::board_channels(has_five)),
        refuses: Vec::new(),
        is_mute: Vec::new(),
        mac: OWN,
        hides_nothing: false,
        hides_marks: false,
    }
}

impl Fake {
    fn new(product: u16, is_running: bool) -> Self {
        Self {
            now: 1000,
            is_gone: false,
            goes_after: None,
            program: Program::new(how(product)),
            is_running,
            file: made_up(product == 0x204E, false),
            next: None,
            received: Vec::new(),
            damages: 0,
            loses: 0,
            is_shared: false,
            goes_at: None,
            never_goes: false,
            needs_empty: None,
            out: VecDeque::new(),
        }
    }

    fn touch(&mut self) -> Result<(), ()> {
        if let Some(count) = &mut self.goes_after {
            if *count == 0 {
                self.is_gone = true;
            } else {
                *count -= 1;
            }
        }
        if self.goes_at.is_some_and(|time| self.now >= time) && !self.never_goes {
            self.is_gone = true;
        }
        if self.is_gone { Err(()) } else { Ok(()) }
    }

    fn send(&mut self, way: Way, data: &[u8]) {
        if !self.is_running {
            assert_eq!(way, Way::Orders);
            return self.load(data);
        }
        if let Some(which) = self.needs_empty.take() {
            assert!(which == way && data.is_empty(), "it does not end");
            return;
        }
        assert!(!data.is_empty());
        self.needs_empty = data.len().is_multiple_of(PACKET).then_some(way);
        match way {
            Way::Orders => {
                assert_eq!(word(data, 0), ORDER);
                self.program.order(&data[4..]);
            }
            Way::Frames => self.program.frame(data),
        }
    }

    fn load(&mut self, data: &[u8]) {
        assert!(!data.len().is_multiple_of(PACKET), "it does not end");
        let number = word(data, 16);
        let say = |fake: &mut Self, status: u32| {
            let answer = [status, number].map(u32::to_le_bytes).concat();
            fake.out.push_back((Way::Orders, answer));
        };
        let Some(next) = self.next else {
            assert_eq!(data, [0; 20]);
            self.next = Some(1);
            if self.is_shared {
                self.goes_at = Some(self.now + 900);
            }
            return say(self, u32::from(self.is_shared) << 31 | 5);
        };
        assert!(!self.is_shared);
        let kind = word(data, 0);
        let size = if kind == 7 { 0 } else { word(data, 8) as usize };
        let fills = usize::from((20 + size).is_multiple_of(PACKET));
        assert_eq!(data.len(), 20 + size + fills);
        if next > 3 && self.damages > 0 {
            self.damages -= 1;
            return say(self, 1);
        }
        // It may have heard it, and it is the answer that does not arrive.
        if number == next {
            self.received.extend(&data[..16]);
            self.received.extend(&data[20..20 + size]);
            self.next = Some(next + 1);
        }
        assert!(number == next || number + 1 == next);
        if next > 5 && self.loses > 0 {
            self.loses -= 1;
            return;
        }
        if kind == 4 {
            assert_eq!(self.received, self.file);
            self.goes_at = Some(self.now + 700);
        }
        say(self, 0);
    }

    fn receive(&mut self) -> Option<(Way, Vec<u8>)> {
        if let Some(one) = self.out.pop_front() {
            return Some(one);
        }
        Some(match self.program.out.pop_front()? {
            Out::Answer(data) => (Way::Orders, [&ORDER.to_le_bytes()[..], &data].concat()),
            Out::News(data) => (Way::Orders, [&NEWS.to_le_bytes()[..], &data].concat()),
            Out::Frame(data) => (Way::Frames, data),
        })
    }
}

#[derive(Clone)]
pub struct InPort(pub Rc<RefCell<Fake>>);

impl Clock for InPort {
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

impl Bus for InPort {
    type Error = ();

    fn packet(&self, _: Way) -> usize {
        PACKET
    }

    fn send(&mut self, way: Way, data: &[u8]) -> Result<(), ()> {
        let mut fake = self.0.borrow_mut();
        fake.touch()?;
        fake.send(way, data);
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<(Way, Vec<u8>)>, ()> {
        let mut fake = self.0.borrow_mut();
        fake.touch()?;
        Ok(fake.receive())
    }
}

pub type Shared = Rc<RefCell<Fake>>;

/// The one of that product, with its program or without it.
pub fn made(product: u16, is_running: bool) -> (Stick<InPort>, Shared) {
    let fake = Rc::new(RefCell::new(Fake::new(product, is_running)));
    let product = if is_running {
        product
    } else {
        without_program(product)
    };
    let model = usb::find(0x1286, product).unwrap();
    assert_eq!(model.is_running, is_running);
    (Stick::new(InPort(fake.clone()), model), fake)
}

pub fn started(product: u16) -> (Stick<InPort>, Shared) {
    let (mut stick, fake) = made(product, true);
    assert_eq!(stick.start(&[]), Ok(()));
    (stick, fake)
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
