//! A made-up laptop: its tables, its controller, register by register, and the touchpad behind it.

use i2c::Error;
use i2c::acpi::{self, Missing, Place, Signal};
use i2c::controller::{Chip, Controller};
use i2c::panel::{Bus, Panel};
use i2c::report::{Mouse, Movement};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// A mouse (report 2), with two buttons, movement and wheel, and the finger mode (report 4), as the
/// touchpads that Windows calls precision ones have them.
const REPORTS: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x02, 0x09, 0x01, 0xA1, 0x00, // mouse, pointer
    0x05, 0x09, 0x19, 0x01, 0x29, 0x02, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x02, 0x81, 0x02,
    0x95, 0x06, 0x81, 0x01, // the rest of the byte
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x03,
    0x81, 0x06, 0xC0, 0xC0, //
    0x05, 0x0D, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x04, 0x09, 0x22, 0xA1, 0x02, 0x05, 0x01, 0x09, 0x30,
    0x75, 0x10, 0x95, 0x01, 0x81, 0x02, 0xC0, 0xC0,
];
const ADDRESS: u8 = 0x2C;
const LONGEST: usize = 40;

#[derive(Default)]
struct Touchpad {
    register: Option<u16>,
    /// How many times it will not be ready for after being reset.
    delay: usize,
    is_on: bool,
    /// What it has to say, each with its length in front.
    waiting: VecDeque<Vec<u8>>,
    orders: Vec<Vec<u8>>,
}

impl Touchpad {
    /// What is written to it in one go.
    fn write(&mut self, data: &[u8]) {
        match *data {
            [low, high] => self.register = Some(u16::from_le_bytes([low, high])),
            [0x22, 0, which, what] => {
                self.orders.push(vec![what, which]);
                match (what, which) {
                    (8, 0) => self.is_on = true,
                    (1, 0) if self.is_on => self.waiting.push_back(vec![0, 0]),
                    _ => panic!("another order: {data:?}"),
                }
            }
            _ => panic!("it writes something else: {data:?}"),
        }
    }

    /// What it gives in a read.
    fn read(&mut self) -> Vec<u8> {
        match self.register.take() {
            Some(0x20) => {
                let length = REPORTS.len() as u16;
                let all = [
                    30,
                    0x100,
                    length,
                    0x21,
                    0x24,
                    LONGEST as u16,
                    0x25,
                    0,
                    0x22,
                    0x23,
                    0x06CB,
                    0x1234,
                    1,
                    0,
                    0,
                ];
                all.iter().flat_map(|number| number.to_le_bytes()).collect()
            }
            Some(0x21) => REPORTS.to_vec(),
            Some(other) => panic!("it asks for {other:#x}, which is that of the other maker"),
            None if self.delay > 0 => {
                self.delay -= 1;
                vec![0xFF; 2]
            }
            None => self.waiting.pop_front().unwrap_or_default(),
        }
    }
}

type Shared = Rc<RefCell<Touchpad>>;

/// The controller. Each time that it is waited for, it carries out an order.
struct Simulated {
    touchpad: Shared,
    kind: u32,
    /// How many orders and bytes fit.
    depth: usize,
    enabled: bool,
    target: u8,
    orders: VecDeque<u32>,
    received: VecDeque<u8>,
    happened: u32,
    written: Vec<u8>,
    answer: Option<VecDeque<u8>>,
    /// It no longer moves.
    is_stuck: bool,
}

impl Simulated {
    fn new(touchpad: &Shared, depth: usize) -> Self {
        Self {
            touchpad: touchpad.clone(),
            kind: 0x4457_0140,
            depth,
            enabled: false,
            target: 0,
            orders: VecDeque::new(),
            received: VecDeque::new(),
            happened: 0,
            written: Vec::new(),
            answer: None,
            is_stuck: false,
        }
    }

    fn step(&mut self) {
        if !self.enabled || self.is_stuck {
            return;
        }
        let Some(order) = self.orders.pop_front() else {
            return;
        };
        if self.target != ADDRESS {
            self.happened |= 1 << 6;
            self.orders.clear();
            return;
        }
        let (is_read, is_last, is_turn) =
            (order & 0x100 != 0, order & 0x200 != 0, order & 0x400 != 0);
        if is_read {
            assert_eq!(
                is_turn,
                !self.written.is_empty(),
                "it turns when it should not"
            );
            if !self.written.is_empty() {
                self.touchpad
                    .borrow_mut()
                    .write(&std::mem::take(&mut self.written));
            }
            let touchpad = &self.touchpad;
            let answer = self
                .answer
                .get_or_insert_with(|| touchpad.borrow_mut().read().into());
            let byte = answer.pop_front().unwrap_or(0);
            assert!(self.received.len() < self.depth, "a byte is lost");
            self.received.push_back(byte);
        } else {
            self.written.push(order as u8);
        }
        if is_last {
            if !self.written.is_empty() {
                self.touchpad
                    .borrow_mut()
                    .write(&std::mem::take(&mut self.written));
            }
            self.answer = None;
            self.happened |= 1 << 9;
        }
    }
}

impl Chip for Simulated {
    fn read(&mut self, register: u32) -> u32 {
        match register {
            0x10 => self
                .received
                .pop_front()
                .expect("there is nothing to read")
                .into(),
            0x34 => self.happened,
            0x40 => std::mem::take(&mut self.happened),
            0x70 => u32::from(!self.orders.is_empty()),
            0x74 => self.orders.len() as u32,
            0x78 => self.received.len() as u32,
            0x7C => 0,
            0x9C => self.enabled.into(),
            0xF4 => (self.depth as u32 - 1) << 16 | (self.depth as u32 - 1) << 8,
            0xFC => self.kind,
            _ => panic!("it reads {register:#x}"),
        }
    }

    fn write(&mut self, register: u32, value: u32) {
        assert_eq!(self.kind, 0x4457_0140, "it writes on something else");
        match register {
            0x6C => {
                self.enabled = value & 1 != 0;
                if !self.enabled {
                    self.orders.clear();
                    self.received.clear();
                    self.written.clear();
                    self.answer = None;
                }
            }
            0x10 => {
                assert!(
                    self.enabled && self.orders.len() < self.depth,
                    "an order is lost"
                );
                self.orders.push_back(value);
            }
            0x04 => {
                assert!(!self.enabled);
                self.target = value as u8;
            }
            0x00 | 0x1C | 0x20 | 0x7C => assert!(!self.enabled),
            0x30 | 0x38 | 0x3C => assert_eq!(value, 0),
            _ => panic!("it writes {register:#x}"),
        }
    }

    fn wait(&mut self, ms: u64, mut is_done: impl FnMut(&mut Self) -> bool) -> bool {
        (0..ms * 10).any(|_| {
            let result = is_done(self);
            self.step();
            result
        })
    }
}

fn place() -> Place {
    Place {
        controller: 0xFEDC_2000,
        addresses: vec![0x15, ADDRESS],
        descriptions: vec![1, 0x20],
        signal: None,
    }
}

#[test]
fn moves() {
    // Those that hold little make it ask bit by bit.
    for depth in [2, 8, 64, 256] {
        for has_signal in [false, true] {
            let touchpad = Shared::default();
            let mut bus = Controller::new(Simulated::new(&touchpad, depth)).unwrap();
            let signal = || !touchpad.borrow().waiting.is_empty();
            let signal = has_signal.then_some(signal);
            let mut panel = Panel::start(&mut bus, &place(), signal).unwrap();
            assert_eq!(
                (panel.address, panel.vendor, panel.product),
                (ADDRESS, 0x06CB, 0x1234)
            );
            assert_eq!(panel.has_signal, has_signal);
            assert_eq!(touchpad.borrow().orders, [[8, 0], [1, 0]]);

            assert_eq!(panel.read(&mut bus), Ok(None));
            let say = |data: &[u8]| {
                let mut all = (data.len() as u16 + 2).to_le_bytes().to_vec();
                all.extend(data);
                touchpad.borrow_mut().waiting.push_back(all);
            };
            say(&[2, 0b01, 5, 0xFD, 0xFF]);
            say(&[2, 0b10, 0x81, 0x7F, 0]);
            say(&[4, 1, 2]);
            let expected = |x, y, buttons, wheel| {
                Ok(Some(Movement {
                    x,
                    y,
                    buttons,
                    wheel,
                }))
            };
            assert_eq!(panel.read(&mut bus), expected(5, -3, 1, -1));
            assert_eq!(panel.read(&mut bus), expected(-127, 127, 2, 0));
            assert_eq!(panel.read(&mut bus), Ok(None), "it is not of the mouse");
            // Lengths that cannot be.
            for length in [1_u16, LONGEST as u16 + 1, 0xFFFF] {
                touchpad
                    .borrow_mut()
                    .waiting
                    .push_back(length.to_le_bytes().to_vec());
                assert_eq!(panel.read(&mut bus), Err(Error::Strange));
            }
            assert_eq!(panel.read(&mut bus), Ok(None));
        }
    }
}

/// A pin that never changes is not that of the touchpad: it cannot be relied on.
#[test]
fn another_pin() {
    for value in [false, true] {
        let touchpad = Shared::default();
        let mut bus = Controller::new(Simulated::new(&touchpad, 16)).unwrap();
        let panel = Panel::start(&mut bus, &place(), Some(|| value)).unwrap();
        assert!(!panel.has_signal);
    }
}

/// It is asked again if it has not finished being reset.
#[test]
fn slow_reset() {
    for (delay, works) in [(4, true), (5, false)] {
        let touchpad = Shared::default();
        touchpad.borrow_mut().delay = delay;
        let mut bus = Controller::new(Simulated::new(&touchpad, 16)).unwrap();
        let signal = Some(|| !touchpad.borrow().waiting.is_empty());
        let panel = Panel::start(&mut bus, &place(), signal);
        let expected = if works { Ok(true) } else { Err(Error::Strange) };
        assert_eq!(panel.map(|panel| panel.has_signal), expected);
    }
}

#[test]
fn failures() {
    let touchpad = Shared::default();
    let mut off = Simulated::new(&touchpad, 16);
    off.kind = u32::MAX;
    let result = Controller::new(off).map(|_| ());
    assert_eq!(result, Err(Error::NotTheController(u32::MAX)));

    let mut bus = Controller::new(Simulated::new(&touchpad, 16)).unwrap();
    let nobody = Place {
        addresses: vec![0x15],
        ..place()
    };
    let none = None::<fn() -> bool>;
    assert_eq!(
        Panel::start(&mut bus, &nobody, none).map(|_| ()),
        Err(Error::NoAnswer)
    );
    // After that it still works.
    assert_eq!(bus.exchange(ADDRESS, &[0x20, 0], &mut [0; 30]), Ok(()));

    let mut stuck = Simulated::new(&touchpad, 16);
    stuck.is_stuck = true;
    let mut bus = Controller::new(stuck).unwrap();
    assert_eq!(
        bus.exchange(ADDRESS, &[0x20, 0], &mut [0; 30]),
        Err(Error::TimedOut)
    );
}

/// Descriptions that are cut short or have a byte changed neither fail nor take forever.
#[test]
fn damaged_descriptions() {
    let whole = Mouse::find(REPORTS).unwrap();
    assert_eq!(whole.size(), 5);
    for length in 0..REPORTS.len() {
        _ = Mouse::find(&REPORTS[..length]);
        for byte in 0..=255 {
            let mut changed = REPORTS.to_vec();
            changed[length] = byte;
            if let Some(mouse) = Mouse::find(&changed) {
                _ = mouse.read(&[2, 1, 2, 3, 4, 5, 6, 7]);
            }
        }
    }
    // Many numbers of no bits.
    let many = [
        0x05, 1, 0x09, 2, 0xA1, 1, 0x75, 0, 0x97, 255, 255, 255, 255, 0x81, 6, 0xC0,
    ];
    assert_eq!(Mouse::find(&many), None);
    // The fingers alone are not a mouse, and neither is one that says where it is.
    assert_eq!(Mouse::find(&REPORTS[52..]), None);
}

fn package(operator: &[u8], name: &[u8], body: &[u8]) -> Vec<u8> {
    let inside = name.len() + body.len();
    let length = match inside {
        0..0x3F => vec![inside as u8 + 1],
        _ => {
            let whole = inside + 2;
            vec![0x40 | (whole & 0xF) as u8, (whole >> 4) as u8]
        }
    };
    [operator, &length, name, body].concat()
}

fn device(name: &[u8], body: &[&[u8]]) -> Vec<u8> {
    package(&[0x5B, 0x82], name, &body.concat())
}

fn memory(address: u32, size: u32) -> Vec<u8> {
    [
        &[0x86, 9, 0, 1][..],
        &address.to_le_bytes(),
        &size.to_le_bytes(),
    ]
    .concat()
}

fn connection(address: u8, source: &[u8]) -> Vec<u8> {
    let mut all = vec![
        0x8E, 0, 0, 1, 0, 1, 2, 0, 0, 1, 6, 0, 0x80, 0x1A, 6, 0, address, 0,
    ];
    all.extend(source);
    all.push(0);
    all[1] = all.len() as u8 - 3;
    all
}

fn pin(number: u8, source: &[u8]) -> Vec<u8> {
    let mut all = vec![
        0x8C, 0, 0, 1, 0, 1, 0, 0x12, 0, 1, 0, 0, 0, 0, 23, 0, 0, 25, 0, 0, 0, 0, 0,
    ];
    all.extend([number, 0]);
    all.extend(source);
    all.push(0);
    all[1] = all.len() as u8 - 3;
    all
}

const FUNCTION: [u8; 16] = [
    0xF7, 0xF6, 0xDF, 0x3C, 0x67, 0x42, 0x55, 0x45, 0xAD, 0x05, 0xB3, 0x0A, 0x3D, 0x89, 0x38, 0xDE,
];

#[test]
fn tables() {
    let bus = |name: &[u8], address| {
        let memory = memory(address, 0x1000);
        device(name, &[b"\x08_HID\x0DAMDI0010\0", &memory])
    };
    let pins = device(
        b"GPIO",
        &[b"\x08_HID\x0DAMDI0030\0", &memory(0xFED8_1500, 0x400)],
    );
    let method = package(
        &[0x14],
        b"_DSM",
        &[&[0x0C, 0x11][..], &FUNCTION, &[0xA4, 0x0A, 0x20, 0xA4, 1]].concat(),
    );
    let screen = device(b"TPNL", &[b"PNP0C50\0", &connection(0x0A, b"\\_SB.I2CB")]);
    let touchpad = |source: &[u8]| {
        let resources = [
            connection(0x15, source),
            connection(0x2C, source),
            pin(9, b"\\_SB.GPIO"),
        ];
        device(
            b"TPDD",
            &[b"\x08_CID\x0DPNP0C50\0", &method, &resources.concat()],
        )
    };
    let first = [bus(b"I2CA", 0xFEDC_2000), bus(b"I2CB", 0xFEDC_3000), screen].concat();
    let second = [touchpad(b"\\_SB.I2CA"), pins].concat();

    assert_eq!(acpi::find(&[&first]), Err(Missing::Touchpad));
    assert_eq!(acpi::find(&[&second]), Err(Missing::Controller));
    let expected = Place {
        controller: 0xFEDC_2000,
        addresses: vec![0x15, 0x2C],
        descriptions: vec![0x20, 1],
        signal: Some(Signal {
            register: 0xFED8_1524,
            is_active_low: true,
        }),
    };
    assert_eq!(acpi::find(&[&first, &second]), Ok(expected));
    let other = touchpad(b"\\_SB.I2CZ");
    assert_eq!(acpi::find(&[&first, &other]), Err(Missing::Controller));

    // Cut short or damaged, it does not fail either.
    for at in 0..second.len() {
        _ = acpi::find(&[&first, &second[..at]]);
        for byte in [0, 1, 0x3F, 0x7F, 0xC0, 0xFF] {
            let mut changed = second.clone();
            changed[at] = byte;
            _ = acpi::find(&[&first, &changed]);
        }
    }
}

#[test]
fn amplifiers() {
    let kind: &[u8] = b"\x08_HID\x0DAMDI0010\0";
    let second = device(b"I2CD", &[kind, &memory(0xFEDC_5000, 0x1000)]);
    let first = device(b"I2CA", &[kind, &memory(0xFEDC_2000, 0x1000)]);
    let resources = [
        connection(0x4C, b"\\_SB.I2CD"),
        connection(0x4D, b"\\_SB.I2CD"),
        pin(32, b"\\_SB.GPIO"),
    ];
    let pair = device(b"TAS_", &[b"\x08_HID\x0DINT8866\0", &resources.concat()]);
    let whole = [first, second.clone(), pair.clone()].concat();
    let expected = Some((0xFEDC_5000, vec![0x4C, 0x4D]));
    assert_eq!(acpi::amplifiers(&[&whole]), expected);
    assert_eq!(acpi::amplifiers(&[&pair, &second]), expected);
    assert_eq!(acpi::amplifiers(&[&second]), None);
    assert_eq!(acpi::amplifiers(&[&pair]), None);
}

/// With the tables of a real computer, which are not ours to share: `TABLES` is a folder with them.
#[test]
#[ignore = "it needs the tables"]
fn real_tables() {
    let folder = std::env::var("TABLES").unwrap();
    let files = std::fs::read_dir(folder).unwrap();
    let all: Vec<_> = files
        .map(|file| std::fs::read(file.unwrap().path()).unwrap())
        .collect();
    let all: Vec<&[u8]> = all.iter().map(Vec::as_slice).collect();
    println!("{:x?}", acpi::find(&all));
    println!("{:x?}", acpi::amplifiers(&all));
}
