//! What is different in a made-up chip of the MT76x0 family: how it is turned on, where its program
//! goes, and its radio. Written from what the driver of its maker and that of Linux do. When it has been
//! tuned it looks at everything that had to be written for it.

use super::{BY_HEAT, Card, Fake, INSIDE_ALL, ONLY_TWO, card};
use std::collections::HashMap;
use wifi_mediatek_old::CONFIG;

/// Outside for what is sent, only in one of the bands.
pub const OUTSIDE_TWO: u16 = 0x0211;
pub const OUTSIDE_FIVE: u16 = 0x0111;
const OUTSIDE_BOTH: u16 = 0x0011;

pub const SINGLE_BY_USB: [Card; 3] = [
    card(0x7610_0044, INSIDE_ALL, BY_HEAT),
    card(0x7610_0022, OUTSIDE_FIVE, 0),
    card(0x7610_0011, OUTSIDE_TWO | ONLY_TWO, 0),
];

pub const SINGLE_BY_PCI: [Card; 4] = [
    card(0x7610_0044, OUTSIDE_BOTH, 0),
    card(0x7650_0022, INSIDE_ALL, BY_HEAT),
    // It says that it has both, and it only has one.
    card(0x7630_0011, INSIDE_ALL, 0),
    card(0x7610_0011, OUTSIDE_TWO, 0),
];

#[derive(Default)]
pub struct Radio {
    pub all: HashMap<(u8, u8), u8>,
    /// For which frequency its oscillator was adjusted, and how many times.
    adjusted: Option<f64>,
    pub adjustments: u32,
    width: Option<u8>,
    /// How many things had been measured when it began to be tuned.
    began: usize,
    /// What its sensor says, and how many times it has been asked.
    pub heat: i8,
    pub asked: u32,
    /// How it is asked through its registers.
    door: u32,
    /// How many times it was looked at before it was ready.
    looks: u32,
    /// What was written in it is asked for in its registers, also by USB.
    pub is_inside: bool,
    /// It is in a slot, and not by USB.
    pub is_slot: bool,
    /// And in no other way.
    pub is_only_there: bool,
    /// How many times it has been taken out of waiting.
    pub waked: u32,
    /// What it has written in it is anything.
    pub is_wild: bool,
    /// Where everything was measured.
    known: Option<(u8, u8)>,
    /// What was going out has been thrown away before its program.
    was_emptied: bool,
}

/// A number with its sign of six bits.
fn six(value: u32) -> i32 {
    let value = (value & 0x3F) as i32;
    if value > 31 { value - 64 } else { value }
}

const MEASURED: [u8; 39] = [
    36, 38, 40, 44, 46, 48, 52, 54, 56, 60, 62, 64, 100, 102, 104, 108, 110, 112, 116, 118, 120,
    124, 126, 128, 132, 134, 136, 140, 149, 151, 153, 157, 159, 161, 165, 167, 169, 171, 173,
];

impl Card {
    pub fn is_single(&self) -> bool {
        [0x7610, 0x7630, 0x7650].contains(&(self.who >> 16))
    }

    pub(super) fn is_shared(&self) -> bool {
        self.is_single() && self.who >> 16 != 0x7610
    }

    fn is_outside(&self, is_five: bool) -> bool {
        self.first & if is_five { 0x200 } else { 0x100 } == 0
    }

    pub(super) fn inside_single(&self) -> [u8; 512] {
        let mut inside = [0xFF; 512];
        inside[4..10].copy_from_slice(&super::OWN);
        let mut half = |at: usize, value: u16| {
            inside[at..at + 2].copy_from_slice(&value.to_le_bytes());
        };
        half(0x22, 0);
        half(0x24, 0);
        half(0x34, self.first);
        half(0x36, self.second);
        half(0x3A, 0x0155);
        // How much what is heard is amplified: 4 in 2.4 GHz, and 3, 5 and 7 in 5 GHz.
        half(0x44, 0x0304);
        half(0x48, 0x0500);
        half(0x4C, 0x0700);
        half(0x46, 2);
        half(0x4A, 0xFE);
        // 2 dB more with 40 MHz, and one less with 80.
        half(0x50, 0xC4C4);
        inside[0xD3] = 0x82;
        for (at, byte) in inside[0x52..0x60].iter_mut().enumerate() {
            *byte = 11 + at as u8;
        }
        for (at, byte) in inside[0x78..0x78 + 39].iter_mut().enumerate() {
            *byte = 20 + at as u8 % 20;
        }
        for at in (0xDE..0xF0).chain(0x120..0x12E) {
            inside[at] = (at % 7) as u8;
        }
        // The heat: each five of what the sensor says, one step.
        inside[0xD1] = 0xFE;
        inside[0x10C] = 64;
        inside[0x10D] = 0xFE;
        for step in 0..7_u8 {
            for (below, above) in [(0xF6, 0xF7), (0x104, 0x105), (0x1B6, 0x1B7)] {
                inside[below - usize::from(step)] = (5 + 5 * step).wrapping_neg();
                inside[above + usize::from(step)] = 5 + 5 * step;
            }
        }
        inside
    }

    /// How much what is heard in a channel is amplified before.
    pub(super) fn gain_single(center: u8) -> i8 {
        match center {
            0..=14 => 4,
            15..=99 => 3,
            100..=136 => 5,
            _ => 7,
        }
    }
}

impl Fake {
    pub(super) fn read_single(&mut self, at: u32) -> u32 {
        match at {
            0x20 => {
                let is_ready = self.is_powered && self.radio.looks > 3;
                self.radio.looks += 1;
                self.register(at) & !(0b11 << 22) | if is_ready { 0b11 << 22 } else { 0 }
            }
            0x500 => std::mem::take(&mut self.radio.door),
            0x7B0 => u32::from(!std::mem::replace(&mut self.is_taken, true)),
            0x2000 => u32::from(self.is_powered) * 0x1234,
            0x208C => u32::from(self.radio.heat as u8) | 0xAB00,
            _ => self.register(at),
        }
    }

    pub(super) fn write_single(&mut self, at: u32, value: u32) {
        const POWER: u32 = 0x80;
        const PORT: u32 = CONFIG | 0x9018;
        let before = self.register(at);
        match at {
            0x7B0 => {
                assert!(self.is_taken && value == 1);
                self.is_taken = false;
                return;
            }
            POWER => {
                let is_on = value & 0b11 == 0b11;
                if value & 0b1100 != 0 {
                    assert_eq!(value & 0b1101, 0b1101, "nothing to reset");
                    assert_eq!((value >> 24, value & 1 << 5), (0xFF, 0));
                    self.is_working = false;
                    self.registers.retain(|at, _| *at < 0x100);
                    self.radio.all.clear();
                }
                if !is_on {
                    // Those that are shared are never reset, and there its program goes on.
                    self.radio.looks = 0;
                }
                self.is_powered = is_on;
            }
            0x24 if value & 1 << 30 != 0 && self.radio.is_inside => {
                let at = (value >> 16 & 0x3FF) as usize;
                assert_eq!(at % 16, 0);
                for (register, four) in (0x28..).step_by(4).zip(self.inside[at..].as_chunks().0) {
                    if register < 0x38 {
                        self.registers.insert(register, u32::from_le_bytes(*four));
                    }
                }
                self.registers.insert(0x24, value & !(1 << 30) & !0x3F);
                return;
            }
            0x500 => return self.reach_radio(value),
            PORT if value & 1 << 16 != 0 => self.radio.was_emptied = true,
            0x2088 => {
                // The sensor, with what has to be so to ask it.
                if value & 1 << 4 != 0 {
                    assert_eq!(value, 0x0008_0055);
                    let how = [(7, 73), (0, 66), (0, 67)].map(|at| self.radio.all[&at]);
                    assert_eq!(how, [0x02, 0x23, 0x01]);
                    self.radio.asked += 1;
                    self.registers.insert(at, value & !(1 << 4));
                    return;
                }
            }
            0x1004 => {
                self.radio.waked += u32::from(value == 1);
                if self.is_working && before & 0b1100 == 0b1100 && value & 0b1100 == 0 {
                    // It goes to another place.
                    self.radio.began = self.measured.len();
                    self.radio.adjusted = None;
                }
            }
            0..0x300 => {}
            _ => assert!(self.is_powered || at & CONFIG != 0, "{at:#x} is off"),
        }
        self.registers.insert(at, value);
    }

    fn reach_radio(&mut self, value: u32) {
        assert!(self.is_powered && value >> 31 == 1);
        let at = ((value >> 15 & 7) as u8, (value >> 8 & 0x7F) as u8);
        if value & 1 << 30 != 0 {
            self.set_radio(at, value as u8);
            self.radio.door = value & !(1 << 31);
        } else {
            let found = self.radio.all.get(&at).copied().unwrap_or(0);
            self.radio.door = value & !(1 << 31) & !0xFF | u32::from(found);
        }
    }

    fn set_radio(&mut self, at: (u8, u8), value: u8) {
        assert!([0, 5, 6, 7].contains(&at.0) && at.1 < 0x80, "{at:?}");
        let mut value = value;
        if at == (0, 4) && value & 1 << 7 != 0 {
            // It is adjusted for what is there, and it says that it has finished.
            value &= !(1 << 7);
            let own = |register| self.radio.all.get(&(0, register)).copied().unwrap_or(0);
            self.radio.adjustments += 1;
            // The first time there is nowhere to be yet.
            if self.radio.width.is_some() && value & 0x70 == 0x30 {
                assert_eq!((own(6) & 0xF, own(5), value & 7), (9, 0, 0));
                let frequency = self.frequency();
                let times = match self.center().0 {
                    false => [
                        0x63, 0x43, 0x53, 0x53, 0x43, 0x43, 0x63, 0x43, 0x63, 0x53, 0x43, 0x43,
                        0x63, 0x63,
                    ][usize::from(self.center().1) - 1],
                    true => 0x63,
                };
                assert_eq!(own(3) & 0x77, times);
                self.radio.adjusted = Some(frequency);
            }
        }
        self.radio.all.insert(at, value);
    }

    /// Where its oscillator is, in MHz, from what it multiplies and divides by.
    fn frequency(&self) -> f64 {
        let own = |register| u32::from(self.radio.all[&(0, register)]);
        let whole = f64::from(own(29) | (own(30) & 1) << 8);
        // With the fine divider, or with the other one.
        let part = match own(30) >> 7 {
            0 => f64::from(own(31) & 0x1F) / f64::from((own(32) & 0x1F) + 8),
            _ => f64::from(own(26) | own(27) << 8 | (own(28) & 3) << 16) / f64::from(1 << 18),
        };
        let from = [30.0, 15.0, f64::NAN, 60.0][(own(24) & 3) as usize];
        let is_five = self.register(0x132C) & 0b110 == 0b010;
        (whole + part) * from * if is_five { 2.0 } else { 1.0 }
    }

    fn center(&self) -> (bool, u8) {
        let is_five = match self.register(0x132C) & 0b110 {
            0b010 => true,
            0b100 => false,
            other => panic!("{other:#b}"),
        };
        let frequency = self.frequency();
        let all = if is_five { 30..=180 } else { 1..=14 };
        let of = |channel: u8| match (is_five, channel) {
            (true, _) => 5000.0 + 5.0 * f64::from(channel),
            (false, 14) => 2484.0,
            _ => 2407.0 + 5.0 * f64::from(channel),
        };
        let mut found = all.filter(|&one| (of(one) - frequency).abs() < 0.02);
        let center = found.next();
        (is_five, center.unwrap_or_else(|| panic!("{frequency} MHz")))
    }

    fn holds_single(&self, at: u32, what: &[u8]) {
        let is_right = (at..)
            .zip(what)
            .all(|(at, byte)| self.memory.get(&at) == Some(byte));
        assert!(is_right, "{at:#x}");
    }

    /// Its program has been put in. By USB, what it does first comes with the request.
    pub(super) fn start_single(&mut self, first: Option<&[u8]>) {
        let file = self.program.clone();
        let size = u32::from_le_bytes(*file.first_chunk().unwrap()) as usize;
        let (code, data) = file[32..].split_at(size);
        assert!(!self.is_working, "it was already working");
        assert!(self.card.is_shared() == self.is_taken, "it is not its turn");
        match first {
            Some(first) => assert_eq!(first, &code[..64]),
            None if self.card.is_shared() => self.holds_single(0x5_4000 - 0x40, &code[..64]),
            None => self.holds_single(0, &code[..64]),
        }
        self.holds_single(0x40, &code[64..]);
        self.holds_single(0x8_0000, data);
        self.memory.clear();
        self.radio.was_emptied = false;
        (self.radio.width, self.radio.known) = (None, None);
        (self.is_working, self.times_on) = (true, self.times_on + 1);
        let value = self.register(0x730) | 1;
        self.registers.insert(0x730, value);
    }

    pub(super) fn can_load_single(&self) -> bool {
        // What was going out was thrown away.
        self.register(CONFIG | 0x9018) == 0b11 << 22 | 0x20
            && self.register(0x1004) == 0x2C
            && self.radio.was_emptied
    }

    /// What it has been told, and what it says of it, if it says something.
    pub(super) fn order_single(&mut self, about: u32, data: &[u8]) -> Vec<u8> {
        assert!(self.is_working, "nobody hears it");
        assert_eq!(about & 0xF800_0000, 1 << 30 | 2 << 27);
        assert_eq!(about & 0xFFFF, data.len() as u32);
        assert!(data.len() <= 192);
        let words: Vec<u32> = data
            .as_chunks()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        let waits = about >> 16 & 0xF != 0;
        let spot = |word: u32| {
            assert_eq!(word & 0x7FF8_FF80, 0);
            assert_eq!(word >> 31, 1);
            ((word >> 16) as u8, word as u8)
        };
        let mut said = Vec::new();
        match (about >> 20 & 0x7F, &words[..]) {
            (1, [1, 1]) => assert!(!waits),
            (1, [2, width @ 0..=2]) => {
                assert!(waits);
                self.radio.width = Some(*width as u8);
            }
            (10, [at, 0]) => {
                let value = self.radio.all.get(&spot(*at)).copied().unwrap_or(0);
                said = [at.to_le_bytes(), u32::from(value).to_le_bytes()].concat();
            }
            (12, all) => {
                for [at, value] in all.as_chunks().0 {
                    assert!(*value <= 0xFF);
                    self.set_radio(spot(*at), *value as u8);
                }
            }
            (31, [part, how]) => {
                assert!(waits);
                assert_eq!(self.register(0x1004) & 0b1100, 0b1100, "it is stopped");
                self.measure_single(*part, *how);
            }
            other => panic!("{other:?}"),
        }
        said
    }

    fn measure_single(&mut self, part: u32, how: u32) {
        let (is_five, center) = self.center();
        let band = u32::from(is_five);
        // Nothing goes out while the rest is measured.
        let is_quiet = self.register(0x13B0) == 0 && self.register(0x2124) == 0xFFFF_FF7E;
        assert_eq!(is_quiet, !matches!((part, how), (1, 0) | (2, 1)), "{part}");
        self.measured.push((part, how));
        if (part, how) != (2, 1) {
            return;
        }
        let mut all = vec![
            (1, 0),
            (2, 0),
            (3, band),
            (4, band),
            (5, band),
            (11, band),
            (8, band),
            (10, band),
        ];
        let width = self.radio.width.unwrap();
        if self.radio.is_slot {
            all.push((7, u32::from(width) << 8 | u32::from(center)));
        }
        all.push((2, 1));
        let own = self.measured[self.radio.began..].to_vec();
        // Coming back to a place that is already known, it only does the last one.
        assert!(own == all || own == [(2, 1)], "{own:?}");
        self.arrive(is_five, center, width);
    }

    /// Looks at what has been written for this place.
    fn arrive(&mut self, is_five: bool, center: u8, width: u8) {
        if self.radio.is_wild {
            self.channels.push((is_five, center, width));
            return;
        }
        assert!(self.card.has_five() || !is_five);
        assert_eq!(self.radio.adjusted, Some(self.frequency()), "not adjusted");
        let is = |at: u32, mask: u32, value: u32| {
            assert_eq!(self.register(at) & mask, value, "{at:#x} in {center}");
        };
        let radio = |bank: u8, register: u8| self.radio.all[&(bank, register)];
        let first = if is_five { (0x44, 0x45) } else { (0x45, 0x44) };
        assert_eq!((radio(5, 0), radio(6, 0)), first);
        let pick = |two: u32, five: u32| if is_five { five } else { two };
        is(0x13C8, !0, pick(0x0005_0007, 5));
        is(0x13A0, !0, pick(0x003E_0002, 0x0101_0102));
        is(0x13A8, !0, pick(0x6370_7400, 0x686A_7800));
        is(0x13B4, !pick(0x8964_00FF, 0x8904_00FF), 0);
        let is_outside = self.card.is_outside(is_five);
        is(0x518, 0b1100, if is_outside { pick(8, 4) } else { 0 });
        if is_outside && is_five {
            // By the part of the band.
            let first = match center {
                0..=64 => 0x63,
                65..=136 => 0x43,
                _ => 0x33,
            };
            assert_eq!(radio(6, 45), first);
        }
        is(0x2004, 1 << 5, u32::from(!is_five && center == 14) << 5);
        // How it amplifies, without what is outside.
        let outside = 2 * Card::gain_single(center) as u32;
        let amplified = if is_five { 0x54 } else { 0x4E } - outside;
        is(0x2320, 0xFF00, amplified << 8);
        // Where its own channel is.
        let piece = self.register(0x2300) >> 8 & 3;
        is(0x2700, 3, piece);
        is(0x132C, 1, piece & 1);
        is(
            0x141C,
            0xFFFF,
            0xF000 | [0x1E4, 0x2E1, 0x41E, 0x81B][piece as usize],
        );
        assert!(piece < [1, 2, 4][usize::from(width)]);
        let own = &self.measured[self.radio.began..];
        if own != [(2, 1)] {
            self.radio.known = Some((center, width));
        }
        // Where everything is already known, it is not seen from here whether it is going to stay.
        let is_search = self.radio.known != Some((center, width));
        self.channels.push((is_five, center, width));
        // As the others say it.
        let how = match (width, piece) {
            (1, 0) => 1,
            (1, _) => 3,
            _ => piece as u8,
        };
        self.place = Some(([center, width, how, 0], is_search));
    }

    /// When it can already speak: as loud as was measured, and not more.
    pub(super) fn check_power(&self) {
        if self.radio.is_wild {
            return;
        }
        let Some(&(is_five, center, width)) = self.channels.last() else {
            return;
        };
        let near = match width {
            2 => center - 2,
            _ => center,
        };
        let own = match is_five {
            false => 10 + u32::from(center),
            true => {
                let at = MEASURED.iter().position(|&one| one == near);
                at.map_or(0, |at| 20 + at as u32 % 20)
            }
        };
        assert_eq!(self.register(0x13B0), 0x2F2F_0000 | own, "{center}");
        assert_eq!(
            self.register(0x1100),
            if is_five { 0x33A4_1010 } else { 0x33A4_100A }
        );
        let more = if width == 0 { 0 } else { 4 };
        let value = |at: u32| self.register(at);
        let byte = |at: u32, which: u32| six(value(at) >> (8 * which));
        // Each one is what was written for it: its place, modulo seven.
        let written: &[(u32, u32, u32)] = match is_five {
            false => &[
                (0x1314, 0, 0xDE),
                (0x1314, 3, 0xE1),
                (0x1318, 1, 0xE3),
                (0x131C, 2, 0xE8),
                (0x1320, 0, 0xEA),
                (0x1320, 2, 0xEC),
                (0x1324, 1, 0xEF),
            ],
            true => &[
                (0x1314, 2, 0x120),
                (0x1318, 1, 0x123),
                (0x1318, 2, 0x124),
                (0x131C, 0, 0x126),
                (0x1320, 3, 0xED),
                (0x1324, 0, 0xEE),
            ],
        };
        for &(at, which, place) in written {
            assert_eq!(
                byte(at, which),
                (place % 7) as i32 + more,
                "{at:#x} {which}"
            );
        }
        assert_eq!(byte(0x13D4, 0), byte(0x1318, 1));
        assert_eq!(byte(0x13D4, 2), byte(0x131C, 1));
        assert_eq!(byte(0x13D8, 0), byte(0x1320, 1));
        // The fastest: one dB less.
        let fastest = 0x12C % 7 - 2;
        assert_eq!((byte(0x13D8, 2), byte(0x13D8, 3)), (fastest, fastest));
        assert_eq!(byte(0x13DC, 0), byte(0x1324, 1));
    }
}
