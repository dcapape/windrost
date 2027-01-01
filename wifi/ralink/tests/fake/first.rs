//! The made-up ones that do not have a program: the RT2570 by USB, with registers of 16 bits, and the
//! RT2560 and the RT2460 by PCI.

use super::old::said_speed;
use super::slots::{More, START, Serial};
use super::{Broken, Card, Fake, OWN, Reach, Sent, card, frequency};
use std::cell::RefCell;
use std::rc::Rc;
use wifi_ralink::pci::{Pci, Slot, memory, registers};
use wifi_ralink::usb::{Bus, Usb};
use wifi_ralink::{Clock, Model};

#[path = "../../src/rt25/tables.rs"]
#[allow(dead_code)]
mod tables;

/// Each radio, by its number, and each version.
pub const FIRST_BY_USB: [Card; 6] = [
    card(Model::Rt2570, 2, 0, 1, 1),
    card(Model::Rt2570, 3, 1, 1, 1),
    card(Model::Rt2570, 4, 2, 1, 1),
    card(Model::Rt2570, 4, 3, 1, 1),
    card(Model::Rt2570, 3, 5, 1, 1),
    card(Model::Rt2570, 5, 0x10, 1, 1),
];

pub const FIRST_BY_PCI: [Card; 8] = [
    card(Model::Rt2560, 2, 0, 1, 1),
    card(Model::Rt2560, 3, 1, 1, 1),
    card(Model::Rt2560, 4, 2, 1, 1),
    card(Model::Rt2560, 4, 3, 1, 1),
    card(Model::Rt2560, 4, 4, 1, 1),
    card(Model::Rt2560, 4, 0x10, 1, 1),
    card(Model::Rt2460, 1, 0, 1, 1),
    card(Model::Rt2460, 1, 1, 1, 1),
];

/// What was measured in each channel.
pub fn measured(card: Card, place: usize) -> u8 {
    match card.model {
        Model::Rt2460 => 33 + place as u8,
        _ => 10 + place as u8,
    }
}

/// How much what it says of the strength is above the dBm.
const ABOVE: u8 = 117;

pub fn inside(card: Card) -> [u8; 512] {
    let mut all = [0xFF; 512];
    all[4..10].copy_from_slice(&OWN);
    let [antennas, base, power, heard] = match card.model {
        Model::Rt2570 => [0x0B, 0x0E, 0x1E, 0x36],
        Model::Rt2560 => [0x10, 0x13, 0x23, 0x3E],
        _ => [0x0B, 0x0C, 0x13, 0xF0],
    };
    let radio = match card.model {
        Model::Rt2460 => card.radio << 6,
        _ => card.radio << 11,
    };
    // The first antenna to send and the second one to hear, and a switch.
    let own = radio | 1 << 10 | 2 << 4 | 1 << 2 | 2;
    all[antennas * 2..][..2].copy_from_slice(&u16::to_le_bytes(own));
    if card.model != Model::Rt2460 {
        all[antennas * 2 + 2..][..2].fill(0);
    }
    all[base * 2..][..2].copy_from_slice(&[0x21, 0x3F]);
    for place in 0..14 {
        all[power * 2 + place] = measured(card, place);
    }
    all[heard * 2] = ABOVE;
    if card.model == Model::Rt2570 {
        all[0x62..0x6A].copy_from_slice(&[0x41, 0, 0x42, 0, 0x63, 0, 0x44, 0]);
    }
    all
}

impl Fake {
    fn is_usb(&self) -> bool {
        self.card.model == Model::Rt2570
    }

    fn is_oldest(&self) -> bool {
        self.card.model == Model::Rt2460
    }

    fn table(&self) -> &'static tables::Channels {
        match (self.card.radio, self.is_usb()) {
            _ if self.is_oldest() => &tables::RF2420,
            (0, _) => &tables::RF2522,
            (1, _) => &tables::RF2523,
            (2, _) => &tables::RF2524,
            (3, _) => &tables::RF2525,
            (5, true) => &tables::RF2525E_USB,
            (4, false) => &tables::RF2525E_PCI,
            (0x10, _) => &tables::RF5222,
            _ => unreachable!(),
        }
    }

    fn place_first(&self) -> Option<usize> {
        // Some only differ in the last one.
        let own = |one: &[u32; 4]| {
            one[1] == self.old_radio[1] && [0, self.old_radio[3]].contains(&one[3])
        };
        self.table().iter().position(own)
    }

    fn hears_first(&self) -> u32 {
        self.register(if self.is_usb() { 0x444 } else { 0x80 })
    }

    fn is_ready_first(&self) {
        let (state, resets) = if self.is_usb() {
            (0x422, 0x402)
        } else {
            (0xD8, 4)
        };
        assert_eq!(self.register(state) & 0x1E0, 0x1E0, "it sleeps");
        assert_eq!(self.register(resets) & 0b111, 0b100);
    }

    fn write_radio_first(&mut self, value: u32) {
        self.is_ready_first();
        assert_eq!(value >> 24, 0x80 | 20);
        assert!(self.hears_first() & 1 != 0, "it hears while it is tuned");
        let value = value & 0xFF_FFFF;
        let at = [0, 2, 1, 3][value as usize & 3];
        self.old_radio[at] = value;
        if at == 1 {
            self.seconds.push(value);
        }
    }

    /// Everything has to agree with the channel when it begins to hear.
    fn check_first(&mut self) {
        const TUNES: [u32; 2] = [1 << 17, 1 << 8];
        const POWER: u32 = 0x3E00;
        let Some(place) = self.place_first() else {
            panic!("it is not in any channel");
        };
        let table = self.table()[place];
        let [first, _, third, fourth, ..] = self.old_radio;
        let radio = self.card.radio;
        let start = match self.card.model {
            Model::Rt2570 => 0x3C,
            Model::Rt2560 => 0x46,
            _ => 0x26,
        };
        let power = match self.inside[start + place] {
            // It cannot be more, and then what is usual is told.
            32.. if !self.is_oldest() => 24,
            power => power,
        };
        let base = |at: usize| self.base[at];
        // What it was told before.
        let half = self.seconds.iter().rev().nth(1).copied();
        // An RF2420, and an RF2523 in part, stay as when they are tuned.
        let stays = [
            self.is_oldest() && radio == 0
                || self.is_usb() && table[0] & TUNES[0] != 0
                || radio == 1 && !self.is_oldest(),
            self.is_oldest() && radio == 0 || self.is_usb(),
        ];
        assert_eq!((first ^ table[0]) & !TUNES[0], 0);
        assert_eq!((third ^ table[2]) & !(TUNES[1] | POWER), 0);
        assert_eq!([first & TUNES[0] != 0, third & TUNES[1] != 0], stays);
        if table[3] != 0 {
            assert_eq!(fourth, table[3]);
        }
        assert_eq!(base(0x3F), 0x21);
        match self.card.model {
            Model::Rt2570 => {
                assert_eq!([24, 25, 61, 17].map(base), [0x41, 0x42, 0x63, 0x44]);
                // The number of channel 11 is not for the second one: the maker has it so.
                if radio == 5 && place != 10 {
                    assert_eq!(half, Some(tables::HALF_USB[place]));
                }
            }
            Model::Rt2560 => {
                assert_eq!(base(17), 0x48);
                assert_eq!(base(70), if place == 13 { 0x4E } else { 0x46 });
                if radio == 3 {
                    assert_eq!(half, Some(tables::HALF_PCI[place]));
                }
            }
            _ => {
                assert_eq!((base(13), base(3)), (0x08, power));
                assert_eq!((base(4) & 6, base(1) & 3), (4, 0));
                if radio == 1 {
                    assert_eq!(half, Some(0x000C_2A32));
                }
            }
        }
        if !self.is_oldest() {
            assert_eq!(third >> 9 & 0x1F, u32::from(power.min(20)));
            self.check_antennas();
        }
        self.channels.push(frequency(place as u8 + 1));
    }

    fn check_antennas(&self) {
        let at = if self.is_usb() { 0x16 } else { 0x20 };
        let number = |from: u8| match (self.inside[at] >> from & 3, self.is_usb()) {
            (1, _) => 0,
            (0 | 3, true) => 1,
            _ => 2,
        };
        let [sends, hears] = [number(2), number(4)];
        let is_e = self.card.radio == if self.is_usb() { 5 } else { 4 };
        let is_turned = is_e || self.card.radio == 0x10;
        let own = sends | if is_turned { 4 } else { self.base[2] & 4 };
        assert_eq!(self.base[2] & 7, own);
        assert_eq!(self.base[14] & 3, hears);
        assert_eq!(self.base[14] & 4 != 0, !is_e);
        let said = u32::from(sends) | if is_turned { 4 } else { 0 };
        if self.is_usb() {
            assert_eq!([0x4CA, 0x4CC].map(|at| self.register(at) & 7), [said; 2]);
        } else {
            assert_eq!(self.register(0x15C) & 0x7_0007, said << 16 | said);
        }
    }

    fn base_first(&mut self, at: usize, value: Option<u8>) -> u8 {
        self.is_ready_first();
        if let Some(value) = value {
            self.base[at] = value;
        }
        if at == 0 { 0x25 } else { self.base[at] }
    }

    fn write_first(&mut self, at: u16, value: u32) {
        self.writes.push(at);
        let before = self.register(at);
        match (at, self.is_usb()) {
            (0x4CE, true) => {
                let reads = value & 1 << 15 != 0;
                let own = self.base_first(
                    (value >> 8 & 0x7F) as usize,
                    (!reads).then_some(value as u8),
                );
                self.registers.insert(at, value & 0x7F00 | u32::from(own));
            }
            (0xF0, false) => {
                assert!(value & 1 << 15 != 0);
                let writes = value & 1 << 16 != 0;
                let own =
                    self.base_first((value >> 8 & 0x7F) as usize, writes.then_some(value as u8));
                self.registers.insert(at, value & 0x7F00 | u32::from(own));
            }
            (0x4D4, true) => {
                let whole = value << 16 | self.register(0x4D2);
                self.write_radio_first(whole);
            }
            (0xF4, false) => self.write_radio_first(value),
            (0x422, true) | (0xD8, false) => {
                let is_awake = value & 0x21F == 0x1F && self.is_wrong == 0;
                if self.is_wrong > 0 && value & 1 != 0 && before & 1 == 0 {
                    self.is_wrong -= 1;
                }
                self.registers
                    .insert(at, value & 0x21F | if is_awake { 0x1E0 } else { 0 });
            }
            (0x402, true) | (4, false) => {
                if value & 1 != 0 && before & 1 == 0 {
                    self.times_on += 1;
                    (self.base, self.old_radio) = ([0x55; 256], [0; 8]);
                    self.registers
                        .remove(&if self.is_usb() { 0x422 } else { 0x1000 });
                }
                self.registers.insert(at, value);
            }
            (0x444, true) | (0x80, false) => {
                self.registers.insert(at, value);
                if before & 1 != 0 && value & 1 == 0 {
                    self.is_ready_first();
                    self.check_first();
                }
            }
            (0xC4, false) if value == 0 => {
                assert!(self.hears_first() & 1 != 0);
                self.registers.insert(at, value);
                self.registers.remove(&0xD8);
            }
            _ => {
                self.registers.insert(at, value);
            }
        }
    }

    fn read_first(&mut self, at: u16) -> u32 {
        match (at, self.is_usb()) {
            (0x426, true) => self.register(at) & !0x80 | u32::from(self.is_allowed) << 7,
            (0x120, false) => {
                let is_read = self.register(at) & 1 << 8 != 0;
                self.register(at) & !1 | u32::from(self.is_allowed && is_read)
            }
            // What it counts begins again.
            (0x4E0..=0x4F4, true) | (0xA0 | 0xB8 | 0xBC, false) => {
                self.registers.remove(&at).unwrap_or(0)
            }
            _ => self.register(at),
        }
    }

    pub(super) fn network_first(&self) -> [u32; 2] {
        if !self.is_usb() {
            return [self.register(0x14), self.register(0x18)];
        }
        let [a, b, c] = [0x40A, 0x40C, 0x40E].map(|at| self.register(at));
        [b << 16 | a, c]
    }

    /// `heard` is the same as with the others: with 40 it is heard with -56 dBm.
    pub(super) fn hear_first(&mut self, heard: u8, frame: &[u8], more: u32) {
        let hears = self.hears_first();
        if hears & 1 != 0 || self.place_first().is_none() || self.old_radio[1] == 0 {
            return;
        }
        assert_eq!(hears & 0x67E, 0x7E);
        if frame.first().is_some_and(|first| first & 0x0C == 4) {
            return;
        }
        let above = if self.is_oldest() { 100 } else { ABOVE };
        let strength = above.saturating_sub(16 + heard);
        let broken = if more != 0 { 1 << 5 } else { 0 };
        let first = (frame.len() as u32) << 16 | broken;
        let mut about = vec![0; if self.is_usb() { 16 } else { 24 }];
        about[..4].copy_from_slice(&first.to_le_bytes());
        about[match self.card.model {
            Model::Rt2570 => 4,
            Model::Rt2560 => 9,
            _ => 12,
        }] = strength;
        self.arrivals.push_back(match self.is_usb() {
            true => [frame, &about].concat(),
            false => [&about, frame].concat(),
        });
    }

    /// Returns how many times it was sent again, or `None` if it never arrived.
    fn send_first(
        &mut self,
        is_new: bool,
        answered: bool,
        waits: u32,
        air: [u8; 4],
        frame: &[u8],
    ) -> Option<u32> {
        self.is_ready_first();
        assert_eq!(answered, frame[4] & 1 == 0);
        assert!(!(is_new && self.is_oldest()));
        let speed = said_speed(air, is_new, frame.len());
        let mut tries = 0;
        let mut is_heard = !answered || (self.hears)(speed & !8);
        while !is_heard && tries < 7 {
            tries += 1;
            is_heard = (self.hears)(speed & !8);
        }
        self.sent.push(Sent {
            frame: frame.into(),
            queue: 0,
            first: u32::from(speed) << 16,
            second: waits,
            at: frequency(self.place_first().unwrap() as u8 + 1),
        });
        is_heard.then_some(tries)
    }
}

pub struct FirstWire(pub Rc<RefCell<Fake>>);

impl Clock for FirstWire {
    fn now(&self) -> u64 {
        self.0.borrow().now()
    }

    fn rest(&mut self, waited: u64) {
        assert!(waited < 60_000);
        self.0.borrow_mut().wait(1);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.0.borrow_mut().wait(milliseconds);
    }
}

impl Bus for FirstWire {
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
        if order == 7 && at == 0x3000 {
            // Someone believes that it is an RT73.
            data.fill(0);
            return Ok(data.len());
        }
        match (kind, order, value) {
            (0x40, 1, 4) => {
                assert_eq!((at, data.len()), (1, 0));
                fake.told.push((1, [a, 0, 0]));
            }
            (0x40, 2, 0xF0) => {
                assert_eq!((at, data.len()), (0x308, 0));
                fake.told.push((2, [a, 0, 0]));
            }
            (0x40, 12, 0) => fake.arrivals.clear(),
            (0x40, 6, 0) => {
                assert!((0x400..0x500).contains(&at) && data.len() % 2 == 0);
                for (at, two) in (at..).step_by(2).zip(data.as_chunks().0) {
                    fake.write_first(at, u16::from_le_bytes(*two).into());
                }
            }
            (0xC0, 7, 0) => {
                assert!((0x400..0x500).contains(&at) && data.len() == 2 && at % 2 == 0);
                data.copy_from_slice(&fake.read_first(at).to_le_bytes()[..2]);
            }
            (0xC0, 9, 0) => {
                let at = usize::from(at);
                assert!(at + data.len() <= 0x6E, "there is no more");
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
        assert_eq!(output, 0);
        let word = |at: usize| u32::from_le_bytes(*data[at * 4..].first_chunk().unwrap());
        let first = word(0);
        let size = (first >> 16 & 0xFFF) as usize;
        assert!(data.len() % 2 == 0 && !data.len().is_multiple_of(fake.packet));
        assert!((0..4).contains(&(data.len() - 20 - size)));
        assert_eq!(first & !0x0FFF_0A00, 7 << 4 | 1 << 12);
        assert_eq!((word(1) & 0x3F, word(3), word(4)), (0, 0, 0));
        let [is_new, answered] = [11, 9].map(|bit| first >> bit & 1 != 0);
        let frame = &data[20..20 + size];
        let result = fake.send_first(is_new, answered, word(1) >> 6, word(2).to_le_bytes(), frame);
        let at = match result {
            _ if fake.is_wrong == u32::MAX => return Ok(()),
            Some(0) => 0x4EE,
            Some(_) => 0x4F0,
            None => 0x4F2,
        };
        *fake.registers.entry(at).or_insert(0) += 1;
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

impl Reach for Usb<FirstWire> {
    const CARDS: &[Card] = &FIRST_BY_USB;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Usb::new(FirstWire(fake))
    }
}

pub struct FirstSlots {
    fake: Rc<RefCell<Fake>>,
    pub more: Rc<RefCell<More>>,
    memory: Vec<u8>,
    serial: Serial,
    sent: usize,
    received: usize,
}

impl FirstSlots {
    pub fn new(fake: Rc<RefCell<Fake>>) -> Self {
        let size = memory(fake.borrow().card.model);
        Self {
            fake,
            more: Rc::default(),
            memory: vec![0xEE; size],
            serial: Serial::default(),
            sent: 0,
            received: 0,
        }
    }

    /// How long its notes are.
    fn note(&self) -> usize {
        if self.fake.borrow().is_oldest() {
            32
        } else {
            44
        }
    }

    fn at(&self, address: u32) -> usize {
        let at = address.checked_sub(START).expect("that is not shared") as usize;
        assert!(at < self.memory.len(), "that is not shared");
        at
    }

    fn number(&self, at: usize) -> u32 {
        u32::from_le_bytes(*self.memory[at..].first_chunk().unwrap())
    }

    fn register(&self, at: u16) -> u32 {
        self.fake.borrow().register(at)
    }

    fn follow(&mut self) {
        if self.more.borrow().holds {
            return;
        }
        let shape = self.register(0x68).to_le_bytes();
        assert_eq!(shape, [self.note() as u8, 32, 8, 32]);
        // The others have to be somewhere, and never have anything.
        for (at, count) in [(0x6C, 32), (0x70, 8), (0x78, 1)] {
            let start = self.at(self.register(at));
            for which in 0..count {
                assert_eq!(self.number(start + which * self.note()) & 3, 0);
            }
        }
        let start = self.at(self.register(0x74));
        loop {
            let note = start + self.sent * self.note();
            let word = |at: usize| self.number(note + 4 * at);
            let first = word(0);
            if first & 1 == 0 {
                return;
            }
            assert_eq!(first & 0xFE, 2);
            let is_oldest = self.fake.borrow().is_oldest();
            let (size, waits, air) = if is_oldest {
                assert_eq!(first & !0x203, 0);
                assert_eq!(word(2) & 0xFFFF, word(2) >> 16);
                let [three, four] = [word(3), word(4)];
                assert_eq!(three & 0xFF00_FF00, 0x8600_8500);
                assert_eq!(four & 0xFF00_FF00, 0x8700_8800);
                let ([a, _, b, _], [c, _, d, _]) = (three.to_le_bytes(), four.to_le_bytes());
                assert!((5..8).all(|at| word(at) == 0));
                (word(2) >> 16, 0, [a, b, c, d])
            } else {
                assert_eq!(first & !0x0FFF_0A03, 1 << 12);
                assert_eq!(word(2) & 0x3F, 24);
                assert!((4..11).all(|at| word(at) == 0));
                (first >> 16 & 0xFFF, word(2) >> 6, word(3).to_le_bytes())
            };
            let from = self.at(word(1));
            let frame = self.memory[from..from + size as usize].to_vec();
            let [is_new, answered] = [11, 9].map(|bit| first >> bit & 1 != 0);
            let mut fake = self.fake.borrow_mut();
            let (result, tries) = match fake.send_first(is_new, answered, waits, air, &frame) {
                Some(0) => (0, 0),
                Some(tries) => (1, tries),
                None => (2, 7),
            };
            drop(fake);
            let whole = first & !1 | result << 2 | tries << 5;
            self.memory[note..note + 4].copy_from_slice(&whole.to_le_bytes());
            self.sent = (self.sent + 1) % 32;
        }
    }

    /// Puts what it has to say where there is room for it.
    fn give(&mut self) {
        if self.register(4) & 4 == 0 || self.register(0x80) & 1 != 0 {
            return;
        }
        let start = self.at(self.register(0x88));
        assert_eq!(self.register(0x84) as usize, self.note() | 64 << 8);
        loop {
            let note = start + self.received * self.note();
            if self.number(note) & 1 == 0 {
                return;
            }
            let Some(packet) = self.fake.borrow_mut().arrivals.pop_front() else {
                return;
            };
            if self.fake.borrow().is_oldest() {
                assert_eq!(self.number(note + 8), 2432);
            }
            let address = self.number(note + 4);
            let place = self.at(address);
            let data = &packet[24..];
            self.memory[place..place + data.len()].copy_from_slice(data);
            let mut about = packet[..24].to_vec();
            about[4..8].copy_from_slice(&address.to_le_bytes());
            // Now it belongs to the computer.
            about[0] &= !1;
            self.memory[note..note + 24].copy_from_slice(&about);
            self.received = (self.received + 1) % 64;
            self.more.borrow_mut().given += 1;
        }
    }
}

impl Slot for FirstSlots {
    fn read(&mut self, register: u32) -> u32 {
        let mut fake = self.fake.borrow_mut();
        match register {
            _ if fake.is_gone => !0,
            0x54 => {
                let small = if fake.is_oldest() { 1 << 5 } else { 0 };
                self.serial.value | small | u32::from(self.serial.line) << 4
            }
            _ => fake.read_first(register as u16),
        }
    }

    fn write(&mut self, register: u32, value: u32) {
        let mut fake = self.fake.borrow_mut();
        assert!(u64::from(register) < registers(fake.card.model) && register % 4 == 0);
        if fake.is_gone {
            return;
        }
        match register {
            0x54 => {
                let width = if fake.is_oldest() { 6 } else { 8 };
                let inside = fake.inside;
                self.serial.talk(value, &inside, width);
            }
            0x60 => {
                drop(fake);
                assert_eq!(value & !0b1100, 0);
                match value {
                    0b0100 => self.follow(),
                    // It gives up, and begins again where it is told.
                    0b1000 => self.sent = 0,
                    _ => panic!("{value:#x}"),
                }
            }
            0x88 => {
                assert!(fake.hears_first() & 1 != 0, "it is still leaving things");
                self.received = 0;
                fake.write_first(register as u16, value);
            }
            _ => fake.write_first(register as u16, value),
        }
    }

    fn address(&self) -> u32 {
        START
    }

    fn word(&mut self, at: usize) -> u32 {
        if !self.fake.borrow().is_gone {
            self.give();
        }
        self.number(at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        self.store(at, &value.to_le_bytes());
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.memory[at..at + target.len()]);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.memory[at..at + data.len()].copy_from_slice(data);
    }
}

impl Clock for FirstSlots {
    fn now(&self) -> u64 {
        self.fake.borrow().now()
    }

    fn rest(&mut self, waited: u64) {
        assert!(waited < 60_000);
        self.sleep(1);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.fake.borrow_mut().wait(milliseconds);
    }
}

impl Reach for Pci<FirstSlots> {
    const CARDS: &[Card] = &FIRST_BY_PCI;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Pci::new(FirstSlots::new(fake), false)
    }
}
