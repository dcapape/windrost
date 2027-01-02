//! A made-up laptop: its tables, its controller, register by register, and the touchpad behind it.

use i2c::Error;
use i2c::acpi::{self, Missing, Place, Seat, Signal};
use i2c::controller::{Chip, Controller, Pace};
use i2c::hid::{Kind, Link};
use i2c::panel::{Bus, Panel};
use i2c::report::{Mouse, Movement, NOTCH};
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
    /// If it is not `REPORTS`.
    reports: Option<Vec<u8>>,
    register: Option<u16>,
    /// How many times it will not be ready for after being reset.
    delay: usize,
    is_on: bool,
    /// What it has to say, each with its length in front.
    waiting: VecDeque<Vec<u8>>,
    orders: Vec<Vec<u8>>,
    /// The report that has been asked for.
    asked: Option<Vec<u8>>,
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
            // The report 3 of the features, or 0x20, with what it is told to be.
            [0x22, 0, 0x33, 3, 0x23, 0, length, 0, 3, ref value @ ..] => {
                assert_eq!(usize::from(length), 3 + value.len());
                self.orders.push([&[3], value].concat());
            }
            [
                0x22,
                0,
                0x3F,
                3,
                0x20,
                0x23,
                0,
                length,
                0,
                0x20,
                ref value @ ..,
            ] => {
                assert_eq!(usize::from(length), 3 + value.len());
                self.orders.push([&[0x20], value].concat());
            }
            // It gives the feature 5, and has no other one.
            [0x22, 0, which, 2, 0x23, 0] => {
                self.asked = Some(match which {
                    0x35 => vec![5, 0, 5, 10, 11],
                    _ => vec![0, 0],
                });
            }
            _ => panic!("it writes something else: {data:?}"),
        }
    }

    /// What it gives in a read.
    fn read(&mut self) -> Vec<u8> {
        if let Some(report) = self.asked.take() {
            return report;
        }
        match self.register.take() {
            Some(0x20) => {
                let length = self.reports.as_deref().unwrap_or(REPORTS).len() as u16;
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
            Some(0x21) => self.reports.clone().unwrap_or(REPORTS.to_vec()),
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
        controller: Seat::Memory(0xFEDC_2000),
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
            let mut bus = Controller::new(Simulated::new(&touchpad, depth), Pace::AMD).unwrap();
            let signal = || !touchpad.borrow().waiting.is_empty();
            let signal = has_signal.then_some(signal);
            let mut panel = Panel::start(&mut bus, &place(), signal).unwrap();
            assert_eq!(
                (panel.address, panel.vendor, panel.product),
                (ADDRESS, 0x06CB, 0x1234)
            );
            assert_eq!(panel.has_signal, has_signal);
            assert!(!panel.has_fingers());
            assert_eq!(touchpad.borrow().orders, [[8, 0], [1, 0]]);

            assert_eq!(panel.read(&mut bus, 0), Ok(None));
            let say = |data: &[u8]| {
                let mut all = (data.len() as u16 + 2).to_le_bytes().to_vec();
                all.extend(data);
                touchpad.borrow_mut().waiting.push_back(all);
            };
            say(&[2, 0b01, 5, 0xFD, 0xFF]);
            say(&[2, 0b10, 0x81, 0x7F, 0]);
            say(&[4, 1, 2]);
            let expected = |x, y, buttons, wheel| {
                Ok(Some(vec![Movement {
                    x,
                    y,
                    buttons,
                    wheel: wheel * NOTCH,
                }]))
            };
            assert_eq!(panel.read(&mut bus, 0), expected(5, -3, 1, -1));
            assert_eq!(panel.read(&mut bus, 0), expected(-127, 127, 2, 0));
            assert_eq!(
                panel.read(&mut bus, 0),
                Ok(Some(vec![])),
                "it is not of the mouse"
            );
            // Lengths that cannot be.
            for length in [1_u16, LONGEST as u16 + 1, 0xFFFF] {
                touchpad
                    .borrow_mut()
                    .waiting
                    .push_back(length.to_le_bytes().to_vec());
                assert_eq!(panel.read(&mut bus, 0), Err(Error::Strange));
            }
            assert_eq!(panel.read(&mut bus, 0), Ok(None));
        }
    }
}

/// The mouse of `REPORTS` and next to it a precision touchpad of 100 by 60 millimetres, with room for two
/// fingers in each report, and the two features that it is told.
fn precision() -> Vec<u8> {
    let finger: &[u8] = &[
        0x05, 0x0D, 0x09, 0x22, 0xA1, 0x02, // finger
        0x15, 0, 0x25, 1, 0x09, 0x47, 0x09, 0x42, 0x95, 2, 0x75, 1, 0x81,
        0x02, // finger, touching
        0x95, 1, 0x75, 4, 0x25, 0x0F, 0x09, 0x51, 0x81, 0x02, // its number
        0x75, 2, 0x81, 0x03, // the rest of the byte
        0x05, 0x01, 0x75, 16, 0x55, 0x0E, 0x65, 0x11, // hundredths of a centimetre
        0x26, 0xB0, 0x04, 0x46, 0xE8, 0x03, 0x09, 0x30, 0x81, 0x02, // 1200, 10 cm
        0x26, 0xD0, 0x02, 0x46, 0x58, 0x02, 0x09, 0x31, 0x81, 0x02, // 720, 6 cm
        0xC0,
    ];
    let whole = [
        &[0x05, 0x0D, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x04][..],
        finger,
        finger,
        &[
            0x05, 0x0D, 0x09, 0x54, 0x25, 5, 0x75, 7, 0x95, 1, 0x81, 0x02, // how many
            0x05, 0x09, 0x09, 0x01, 0x25, 1, 0x75, 1, 0x81, 0x02, 0xC0, // the button
            0x05, 0x0D, 0x09, 0x0E, 0xA1, 0x01, 0x85, 0x03, 0x09, 0x22, 0xA1,
            0x02, // settings
            0x09, 0x52, 0x25, 10, 0x75, 16, 0x95, 1, 0xB1, 0x02, 0xC0, // which mode
            0x85, 0x20, 0x09, 0x22, 0xA1, 0x00, 0x09, 0x57, 0x09, 0x58, 0x75, 1, 0x95, 2, 0xB1,
            0x02, 0x95, 6, 0xB1, 0x03, 0xC0,
            0xC0, // whether it tells about the fingers and the button
        ],
    ];
    // All but the finger mode that says nothing.
    [&REPORTS[..52], &whole.concat()].concat()
}

/// A report with up to two fingers: its number, where it is, in twelfths of a millimetre, and whether it
/// touches. Then how many there are in all.
fn fingers(places: &[(u8, u16, u16, bool)], count: u8, button: bool) -> Vec<u8> {
    let mut data = vec![4];
    for which in 0..2 {
        let (number, x, y, is_touching) = places.get(which).copied().unwrap_or_default();
        data.push(1 | u8::from(is_touching) << 1 | number << 2);
        data.extend(x.to_le_bytes());
        data.extend(y.to_le_bytes());
    }
    data.push(count | u8::from(button) << 7);
    data
}

/// What a hand does on it, from a thing to the next one: the time, the fingers and the button.
struct Hand<'a> {
    touchpad: &'a Shared,
    bus: Controller<Simulated>,
    panel: Panel,
    time: u64,
}

impl Hand<'_> {
    fn new(touchpad: &Shared) -> Hand<'_> {
        touchpad.borrow_mut().reports = Some(precision());
        let mut bus = Controller::new(Simulated::new(touchpad, 16), Pace::AMD).unwrap();
        let panel = Panel::start(&mut bus, &place(), None::<fn() -> bool>).unwrap();
        assert!(panel.has_fingers());
        Hand {
            touchpad,
            bus,
            panel,
            time: 1000,
        }
    }

    fn hear(&mut self, report: &[u8]) -> Vec<Movement> {
        let mut all = (report.len() as u16 + 2).to_le_bytes().to_vec();
        all.extend(report);
        self.touchpad.borrow_mut().waiting.push_back(all);
        self.panel.read(&mut self.bus, self.time).unwrap().unwrap()
    }

    fn put(&mut self, places: &[(u8, u16, u16)], button: bool) -> Vec<Movement> {
        self.time += 8;
        let places: Vec<_> = places.iter().map(|&(n, x, y)| (n, x, y, true)).collect();
        self.hear(&fingers(&places, places.len() as u8, button))
    }

    /// The last one goes away.
    fn lift(&mut self) -> Vec<Movement> {
        self.time += 8;
        self.hear(&fingers(&[(0, 0, 0, false)], 1, false))
    }

    /// Those fingers go from a place to another one, and lift.
    fn slide(&mut self, from: &[(u8, u16, u16)], by: (i16, i16), button: bool) -> Vec<Movement> {
        const STEPS: i16 = 20;
        let mut said = Vec::new();
        for step in 0..=STEPS {
            let at = |start: u16, by: i16| start.wrapping_add_signed(by * step / STEPS);
            let places: Vec<_> = from
                .iter()
                .map(|&(n, x, y)| (n, at(x, by.0), at(y, by.1)))
                .collect();
            said.extend(self.put(&places, button));
        }
        said.extend(self.lift());
        said
    }

    fn pass(&mut self, ms: u64) -> Vec<Movement> {
        self.time += ms;
        self.panel.wait(self.time).into_iter().collect()
    }
}

/// What all of them add up to: to the right, down and the wheel.
fn sum(said: &[Movement]) -> (i32, i32, i32) {
    said.iter().fold((0, 0, 0), |all, one| {
        (all.0 + one.x, all.1 + one.y, all.2 + one.wheel)
    })
}

/// The buttons, each time that they change.
fn buttons(said: &[Movement]) -> Vec<u8> {
    let mut all: Vec<u8> = said.iter().map(|one| one.buttons).collect();
    all.dedup();
    all
}

#[test]
fn finger_mode() {
    let touchpad = Shared::default();
    let mut hand = Hand::new(&touchpad);
    // The mode of the fingers, and that it tells about them and about the button.
    let expected = [vec![3, 3, 0], vec![0x20, 0b11]];
    assert_eq!(touchpad.borrow().orders[2..], expected);
    // If it goes on as a mouse, it is still heard.
    let say = Movement {
        x: 5,
        y: -3,
        buttons: 1,
        wheel: 0,
    };
    assert_eq!(hand.hear(&[2, 1, 5, 0xFD, 0]), [say]);
}

#[test]
fn two_fingers_scroll() {
    let touchpad = Shared::default();
    let mut hand = Hand::new(&touchpad);
    let two = [(1, 300, 300), (2, 600, 310)];
    // 30 millimetres down, of which the first one only starts it: 29 are about 4 notches.
    let (x, y, wheel) = sum(&hand.slide(&two, (0, 360), false));
    assert_eq!((x, y), (0, 0), "the pointer stays");
    assert!((420..=470).contains(&wheel), "{wheel}");
    let said = hand.slide(&two, (0, -240), false);
    assert!((-310..=-270).contains(&sum(&said).2));
    assert_eq!(buttons(&said), [0], "it is not a click");
    // Sideways, nothing.
    assert_eq!(sum(&hand.slide(&two, (240, 0), false)), (0, 0, 0));

    // One is lifted before the other one, which then does not take the pointer with it.
    hand.put(&two, false);
    let mut said = Vec::new();
    for y in 0..30 {
        said.extend(hand.put(&[(1, 300, 300 + y * 6), (2, 600, 310 + y * 6)], false));
    }
    said.extend(hand.put(&[(2, 600, 480)], false));
    said.extend(hand.lift());
    said.extend(hand.pass(1000));
    assert_eq!((sum(&said).0, sum(&said).1), (0, 0));
    assert!(sum(&said).2 > 0);
    assert_eq!(buttons(&said), [0]);
}

#[test]
fn one_finger_points() {
    let touchpad = Shared::default();
    let mut hand = Hand::new(&touchpad);
    // 20 millimetres to the right and 10 up, a point for each twelfth.
    let said = hand.slide(&[(1, 300, 300)], (240, -120), false);
    let (x, y, wheel) = sum(&said);
    assert!(
        (220..=240).contains(&x) && (-120..=-108).contains(&y),
        "{x} {y}"
    );
    assert_eq!((wheel, buttons(&said)), (0, vec![0]));
    // Put somewhere else, it does not jump.
    assert_eq!(hand.put(&[(2, 900, 600)], false), []);
    hand.time += 1000;
    assert_eq!(hand.lift(), [], "too long for a tap");
    // Neither do more than two do anything, even if they do not fit in a report.
    for y in 0..20 {
        hand.time += 8;
        let first = [(1, 100, 300 + y * 9, true), (2, 400, 300 + y * 9, true)];
        assert_eq!(hand.hear(&fingers(&first, 3, false)), []);
        assert_eq!(
            hand.hear(&fingers(&[(3, 700, 300 + y * 9, true)], 0, false)),
            []
        );
    }
    assert_eq!(hand.lift(), []);
}

#[test]
fn taps() {
    let touchpad = Shared::default();
    let mut hand = Hand::new(&touchpad);
    let one = [(1, 300, 300)];
    hand.put(&one, false);
    assert_eq!(buttons(&hand.lift()), [1]);
    assert_eq!(hand.pass(50), []);
    assert_eq!(buttons(&hand.pass(200)), [0]);

    // Twice is a double click.
    let mut said = hand.put(&one, false);
    said.extend(hand.lift());
    hand.time += 60;
    said.extend(hand.put(&one, false));
    said.extend(hand.lift());
    said.extend(hand.pass(200));
    assert_eq!(buttons(&said), [1, 0, 1, 0]);

    // And staying the second time, it drags.
    let mut said = hand.put(&one, false);
    said.extend(hand.lift());
    hand.time += 60;
    said.extend(hand.slide(&one, (240, 0), false));
    said.extend(hand.pass(1000));
    assert_eq!(buttons(&said), [1, 0]);
    assert!(
        said.iter()
            .filter(|one| one.x != 0)
            .all(|one| one.buttons == 1)
    );
    assert!(sum(&said).0 > 200);

    // With two, not both at exactly the same time, it is the right one.
    let mut said = hand.put(&one, false);
    said.extend(hand.put(&[(1, 300, 300), (2, 600, 300)], false));
    said.extend(hand.put(&[(2, 600, 300)], false));
    said.extend(hand.lift());
    assert_eq!(buttons(&said), [2, 0]);
    assert_eq!(hand.pass(1000), []);
}

#[test]
fn whole_button() {
    let touchpad = Shared::default();
    let mut hand = Hand::new(&touchpad);
    for (places, expected) in [
        (vec![(1, 300, 300)], 1),
        (vec![(1, 1000, 700)], 2),
        (vec![(1, 200, 700)], 1),
        (vec![(1, 300, 300), (2, 600, 300)], 2),
    ] {
        let mut said = hand.put(&places, false);
        said.extend(hand.put(&places, true));
        said.extend(hand.put(&places, true));
        said.extend(hand.put(&places, false));
        said.extend(hand.lift());
        said.extend(hand.pass(1000));
        assert_eq!(buttons(&said), [expected, 0], "{places:?}");
    }
    // A finger presses and another one drags.
    let mut said = hand.put(&[(1, 200, 700)], true);
    for x in 0..20 {
        said.extend(hand.put(&[(1, 200, 700), (2, 400 + x * 12, 300)], true));
    }
    said.extend(hand.lift());
    assert_eq!(buttons(&said), [1, 0]);
    assert!(sum(&said).0 > 200);
    assert_eq!(sum(&said).2, 0);
}

/// One finger rests, where it has taken the pointer, and another one clicks.
#[test]
fn clicks_with_another_resting() {
    let touchpad = Shared::default();
    let resting = (1, 700, 300);
    for (other, button) in [
        ((2, 200, 650), 1),  // far
        ((2, 500, 320), 1),  // next to it
        ((2, 1000, 700), 2), // in the corner
    ] {
        let mut hand = Hand::new(&touchpad);
        hand.put(&[resting], false);
        hand.time += 1000;
        // Pressing, quickly enough to be a tap too: it is a single click.
        let mut said = hand.put(&[resting, other], false);
        said.extend(hand.put(&[resting, other], true));
        said.extend(hand.put(&[resting, other], false));
        said.extend(hand.put(&[resting], false));
        assert_eq!(buttons(&said), [button, 0], "{other:?}");
        // With the button still pressed, the one that was resting drags.
        let mut said = hand.put(&[resting, other], true);
        for x in 0..20 {
            said.extend(hand.put(&[(1, 700 + x * 12, 300), other], true));
        }
        assert_eq!(buttons(&said), [button]);
        assert!(sum(&said).0 > 200);
        assert_eq!(buttons(&hand.put(&[(1, 928, 300)], false)), [0]);
        hand.time += 1000;
        assert_eq!(hand.lift(), []);
    }

    // Tapping, once and again.
    let mut hand = Hand::new(&touchpad);
    hand.put(&[resting], false);
    hand.time += 1000;
    for _ in 0..2 {
        assert_eq!(hand.put(&[resting, (2, 200, 650)], false), []);
        hand.time += 60;
        assert_eq!(buttons(&hand.put(&[resting], false)), [1, 0]);
    }
    // Too long, or scrolling, it is not a tap.
    hand.put(&[resting, (2, 200, 650)], false);
    hand.time += 1000;
    assert_eq!(hand.put(&[resting], false), []);
    let mut said = Vec::new();
    for y in 0..20 {
        said.extend(hand.put(&[(1, 700, 300 + y * 12), (2, 500, 300 + y * 12)], false));
    }
    said.extend(hand.put(&[(1, 700, 528)], false));
    assert!(sum(&said).2 > 0);
    assert_eq!(buttons(&said), [0]);
    assert_eq!(hand.lift(), []);

    // Put at once but one with each hand, the one below presses.
    let both = [resting, (2, 100, 650)];
    hand.put(&both, false);
    assert_eq!(buttons(&hand.put(&both, true)), [1]);
}

/// Descriptions of precision ones that are cut short or changed neither fail nor take forever.
#[test]
fn damaged_precision() {
    let whole = precision();
    for length in 0..whole.len() {
        for byte in [0, 1, 0x7F, 0xFF, 0x85, 0xA1, 0xC0] {
            let mut changed = whole.clone();
            changed[length] = byte;
            for reports in [&changed[..], &whole[..length]] {
                let touchpad = Shared::default();
                touchpad.borrow_mut().reports = Some(reports.to_vec());
                let mut bus = Loose(touchpad);
                let start = Panel::start(&mut bus, &place(), None::<fn() -> bool>);
                let Ok(mut panel) = start else { continue };
                for report in [
                    &fingers(&[(1, 9, 9, true)], 1, true)[..],
                    &[0xFF; 38],
                    &[3; 9],
                ] {
                    let mut all = (report.len() as u16 + 2).to_le_bytes().to_vec();
                    all.extend(report);
                    bus.0.borrow_mut().waiting.push_back(all);
                    _ = panel.read(&mut bus, 0);
                }
            }
        }
    }
}

/// Straight to the touchpad, whatever the order is.
struct Loose(Shared);

impl Bus for Loose {
    fn exchange(&mut self, address: u8, sent: &[u8], received: &mut [u8]) -> Result<(), Error> {
        if address != ADDRESS {
            return Err(Error::NoAnswer);
        }
        let mut touchpad = self.0.borrow_mut();
        if !sent.is_empty() && !matches!(sent, [0x22, 0, _, 3, ..]) {
            touchpad.write(sent);
        }
        if !received.is_empty() {
            let answer = touchpad.read();
            received.fill(0);
            let count = answer.len().min(received.len());
            received[..count].copy_from_slice(&answer[..count]);
        }
        Ok(())
    }

    fn pause(&mut self, _ms: u64) {}
}

/// A pin that never changes is not that of the touchpad: it cannot be relied on.
#[test]
fn another_pin() {
    for value in [false, true] {
        let touchpad = Shared::default();
        let mut bus = Controller::new(Simulated::new(&touchpad, 16), Pace::AMD).unwrap();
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
        let mut bus = Controller::new(Simulated::new(&touchpad, 16), Pace::AMD).unwrap();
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
    let result = Controller::new(off, Pace::AMD).map(|_| ());
    assert_eq!(result, Err(Error::NotTheController(u32::MAX)));

    let mut bus = Controller::new(Simulated::new(&touchpad, 16), Pace::AMD).unwrap();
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
    let mut bus = Controller::new(stuck, Pace::AMD).unwrap();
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
        controller: Seat::Memory(0xFEDC_2000),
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
fn carries_reports() {
    let touchpad = Shared::default();
    let mut bus = Controller::new(Simulated::new(&touchpad, 16), Pace::INTEL).unwrap();
    let none = None::<fn() -> bool>;
    let (mut link, reports) = Link::start(&mut bus, &place(), none).unwrap();
    assert_eq!(reports, REPORTS);
    assert_eq!((link.vendor, link.product), (0x06CB, 0x1234));
    assert!(link.fits(LONGEST - 2) && !link.fits(LONGEST - 1));
    assert_eq!(link.read(&mut bus), Ok(None));
    touchpad.borrow_mut().waiting.push_back(vec![5, 0, 7, 8, 9]);
    assert_eq!(link.read(&mut bus), Ok(Some(&[7, 8, 9][..])));

    link.set(&mut bus, Kind::Feature, Some(3), &[6, 0]).unwrap();
    assert_eq!(touchpad.borrow().orders[2..], [[3, 6, 0]]);
    let mut get = |id, size| link.get(&mut bus, Kind::Feature, Some(id), size);
    assert_eq!(get(5, 3), Ok(vec![5, 10, 11]));
    // More than there is, less, and one that it does not have.
    assert_eq!(get(5, 60), Ok(vec![5, 10, 11]));
    assert_eq!(get(5, 2), Err(Error::Strange));
    assert_eq!(get(6, 3), Err(Error::Strange));
}

#[test]
fn finds_screens() {
    let amd = device(
        b"I2CB",
        &[b"\x08_HID\x0DAMDI0010\0", &memory(0xFEDC_3000, 0x1000)],
    );
    let mine = device(b"TPNL", &[b"PNP0C50\0", &connection(0x0A, b"\\_SB.I2CB")]);
    // In those of Intel, the screen is inside its controller, which only says where it is in the bus.
    let inner = device(
        b"TPL1",
        &[b"ACPI0C50\0", &connection(0x10, b"\\_SB.PC00.I2C1")],
    );
    let intel = device(b"I2C1", &[b"\x08_ADR\x0C\x01\x00\x15\x00", &inner]);
    let whole = device(b"PC00", &[b"\x08_ADR\x00", &intel]);
    let pad = device(b"TPD0", &[b"PNP0C50\0", &connection(0x2C, b"\\_SB.I2C1")]);
    let lost = device(b"TPL2", &[b"PNP0C50\0", &connection(0x11, b"\\_SB.I2C7")]);
    let place = |controller, address| Place {
        controller,
        addresses: vec![address],
        descriptions: vec![0x20, 1],
        signal: None,
    };
    let (found, unknown) = acpi::others(&[&amd, &mine, &whole, &pad, &lost]);
    let expected = [
        place(Seat::Memory(0xFEDC_3000), 0x0A),
        place(Seat::Pci(0x15, 1), 0x10),
    ];
    assert_eq!((&found[..], unknown), (&expected[..], 1));
    // The touchpad also works there.
    let pad = acpi::find(&[&whole, &pad]);
    assert_eq!(pad, Ok(place(Seat::Pci(0x15, 1), 0x2C)));
    assert_eq!(acpi::others(&[]), (vec![], 0));
    // Damaged, it does not fail.
    for at in 0..whole.len() {
        for byte in [0, 1, 0x3F, 0x7F, 0xC0, 0xFF] {
            let mut changed = whole.clone();
            changed[at] = byte;
            _ = acpi::others(&[&changed, &whole[..at]]);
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
    let expected = Some((Seat::Memory(0xFEDC_5000), vec![0x4C, 0x4D]));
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
