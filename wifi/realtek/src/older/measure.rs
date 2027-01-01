//! How they measure their radio in each channel: they send something through one side and listen to it
//! through the other, several times, and what comes out alike twice is what is corrected.

use super::{SPEAKS_FIVE, SPEAKS_TWO};
use crate::chip::Chip;
use crate::link::Link;
use crate::radio::{RADIOS, inside};
use crate::tables::rtl8812a;
use crate::{Model, Result};
use alloc::vec::Vec;
use wifi::Band;
use wifi_card::wide::Width;

type Point = (i32, i32);

/// Other registers are seen in the place of some of them.
const VIEW: u16 = 0x82C;
const IS_OTHER: u32 = 1 << 31;
/// Where it says what it has measured, and which of its numbers it shows.
const ENDS: [u16; 2] = [0xD00, 0xD40];
const SHOWS: [u16; 2] = [0xCB8, 0xEB8];
const IS_READY: u32 = 1 << 10;
const MEASURES: u16 = 0x978;
const BEGINS: u16 = 0x980;
/// The tones that are sent and listened to, and how strong they are.
const TONES: [[u16; 2]; 2] = [[0xC80, 0xC84], [0xE80, 0xE84]];
const STRENGTHS: [[u16; 2]; 2] = [[0xC88, 0xC8C], [0xE88, 0xE8C]];
const WHOLE: u32 = 0xF_FFFF;
/// Nothing is corrected.
const NEUTRAL: Point = (0x200, 0);

/// Inside each radio.
mod own {
    pub const LOCK: u8 = 0xB4;
    pub const PLACE: u8 = 0x30;
    pub const FIRST: u8 = 0x31;
    pub const SECOND: u8 = 0x32;
    pub const SENDS: u8 = 0x65;
    pub const HEARS: u8 = 0x8F;
    pub const FOUND: u8 = 0x08;
    pub const USES: u8 = 0x58;
}

/// What there was before measuring.
struct Before {
    base: Vec<(u16, u32)>,
    clocks: Vec<(u16, u32)>,
    shows: [u32; 2],
    radios: Vec<(u8, u8, u32)>,
}

/// One of the radios, while it is being measured.
#[derive(Default)]
struct Side {
    failures: usize,
    points: Vec<Point>,
    is_ready: bool,
    found: Option<Point>,
}

/// Two that are alike, joined into one. With several pairs, `first` says for the first and for the second
/// one of the pair whether the first that is found is taken.
fn agree(points: &[Point], margin: u32, first: [bool; 2]) -> Option<Point> {
    let mut found = None;
    for (at, one) in points.iter().enumerate() {
        for other in &points[at + 1..] {
            if one.0.abs_diff(other.0) < margin && one.1.abs_diff(other.1) < margin {
                found = Some(((one.0 + other.0) / 2, (one.1 + other.1) / 2));
                if first[1] {
                    break;
                }
            }
        }
        if found.is_some() && first[0] {
            break;
        }
    }
    found
}

impl<L: Link> Chip<L> {
    pub(crate) fn calibrate_older(&mut self) -> Result<(), L::Error> {
        self.measure_older()?;
        if self.model == Model::Rtl8812a
            && let Some(place) = self.place.filter(|place| place.channel.band != Band::Two)
        {
            let gains = match place.center() {
                ..=64 => rtl8812a::GAIN_LOW,
                _ => rtl8812a::GAIN_HIGH,
            };
            self.load_base(gains)?;
        }
        Ok(())
    }

    pub(crate) fn measure_older(&mut self) -> Result<(), L::Error> {
        let before = self.keep_radio()?;
        self.link.write_byte(0x522, 0x3F)?;
        self.link.change(0x550, 1 << 3 | 1 << 11, 0)?;
        self.link.write_byte(0x808, 0)?;
        self.link.put(0x838, 0xF, 0xC)?;
        self.link.write_byte(0xA07, 0xF)?;
        match self.model {
            Model::Rtl8812a => self.measure_both()?,
            _ => self.measure_one()?,
        }
        self.return_radio(before)
    }

    fn view(&mut self, is_other: bool) -> Result<(), L::Error> {
        self.link.put(VIEW, IS_OTHER, is_other.into())
    }

    /// How many it has that are measured, whether they are used or not.
    fn sides(&self) -> u8 {
        if self.model == Model::Rtl8812a { 2 } else { 1 }
    }

    fn keep_radio(&mut self) -> Result<Before, L::Error> {
        const BASE: [u16; 9] = [0x520, 0x550, 0x808, 0xA04, 0x90C, 0xC00, 0xE00, 0x838, VIEW];
        const CLOCKS: [u16; 12] = [
            0xC5C, 0xC60, 0xC64, 0xC68, 0xCB0, 0xCB4, 0xE5C, 0xE60, 0xE64, 0xE68, 0xEB0, 0xEB4,
        ];
        const INSIDE: [u8; 3] = [own::SENDS, own::HEARS, 0];
        let is_smaller = self.model == Model::Rtl8821a;
        let mut before = Before {
            base: Vec::new(),
            clocks: Vec::new(),
            shows: [0; 2],
            radios: Vec::new(),
        };
        self.view(false)?;
        for at in BASE {
            if !is_smaller || at != 0xE00 {
                before.base.push((at, self.link.read(at)?));
            }
        }
        if !is_smaller {
            self.view(true)?;
            for (one, at) in before.shows.iter_mut().zip(SHOWS) {
                *one = self.link.read(at)?;
            }
            self.view(false)?;
        }
        for at in CLOCKS {
            if !is_smaller || at < 0xCB0 {
                before.clocks.push((at, self.link.read(at)?));
            }
        }
        for radio in 0..self.sides() {
            for at in INSIDE {
                before.radios.push((radio, at, self.read_radio(radio, at)?));
            }
        }
        Ok(before)
    }

    fn return_radio(&mut self, before: Before) -> Result<(), L::Error> {
        let is_smaller = self.model == Model::Rtl8821a;
        self.view(false)?;
        for (radio, at, value) in before.radios {
            self.write_radio(radio, at, !0, value)?;
            if at == 0 && !is_smaller {
                self.write_radio(radio, inside::TABLE, !0, 0)?;
            }
        }
        for (at, value) in before.clocks {
            self.link.write(at, value)?;
        }
        self.view(true)?;
        for radio in 0..self.sides() {
            const QUIET: u32 = 0x3C00_0000;
            let which = usize::from(radio);
            for at in TONES[which] {
                self.link.write(at, 0)?;
            }
            self.link.write(STRENGTHS[which][0], 0)?;
            self.link.write(STRENGTHS[which][1], QUIET)?;
            self.use_corrections(radio)?;
        }
        if is_smaller {
            self.link.write(0xC94, 0)?;
            self.link.write(SHOWS[0], 0)?;
        } else {
            for (at, value) in SHOWS.into_iter().zip(before.shows) {
                self.link.write(at, value)?;
            }
        }
        self.view(false)?;
        for (at, value) in before.base {
            self.link.write(at, value)?;
        }
        Ok(())
    }

    /// What is sent goes through what has been written of it.
    fn use_corrections(&mut self, radio: u8) -> Result<(), L::Error> {
        const LAST: u32 = 1 << 29;
        const MIDDLE: u32 = 1 << 18;
        const FIRST: u32 = 1 << 7;
        const SECOND_RADIO: [u16; 3] = [0xE90, 0xEC4, 0xEC8];
        const FIRST_RADIO: [u16; 3] = [0xC90, 0xCC4, 0xCC8];
        if self.model == Model::Rtl8821a {
            for (at, value) in FIRST_RADIO.into_iter().zip([FIRST, MIDDLE | LAST, LAST]) {
                self.link.write(at, value)?;
            }
            return Ok(());
        }
        let registers = if radio == 0 {
            FIRST_RADIO
        } else {
            SECOND_RADIO
        };
        for (at, set) in registers.into_iter().zip([FIRST, MIDDLE | LAST, LAST]) {
            self.link.change(at, 0, set)?;
        }
        Ok(())
    }

    fn correct_sent(&mut self, radio: u8, (x, y): Point) -> Result<(), L::Error> {
        const PART: u32 = 0x7FF;
        let more = u16::from(radio) * RADIOS;
        self.view(true)?;
        self.use_corrections(radio)?;
        self.link.put(0xCCC + more, PART, y as u32 & PART)?;
        self.link.put(0xCD4 + more, PART, x as u32 & PART)
    }

    fn correct_heard(&mut self, radio: u8, (x, y): Point) -> Result<(), L::Error> {
        const PART: u32 = 0x3FF;
        let more = u16::from(radio) * RADIOS;
        let (x, y) = ((x >> 1) as u32, (y >> 1) as u32);
        let is_strange = x >= 0x112 || (0x12..=0x3EE).contains(&y);
        let (x, y) = match self.model {
            Model::Rtl8812a if is_strange => (0x100, 0),
            _ => (x & PART, y & PART),
        };
        self.view(false)?;
        self.link.put(0xC10 + more, PART, x)?;
        self.link.put(0xC10 + more, PART << 16, y)
    }

    /// The table of the radio is another one while it measures. The last three are what goes in it.
    fn set_table(&mut self, radio: u8, all: [(u8, u32); 6]) -> Result<(), L::Error> {
        for (at, value) in all {
            self.write_radio(radio, at, !0, value)?;
        }
        Ok(())
    }

    /// One of the two numbers of what it has measured, of eleven bits and with its sign.
    fn show(&mut self, side: usize, which: u32) -> Result<i32, L::Error> {
        const RESULT: u32 = 0x7FF << 16;
        self.link.write(SHOWS[side], which << 24)?;
        let value = self.link.get(ENDS[side], RESULT)?;
        Ok((value << 21) as i32 >> 21)
    }

    fn show_both(&mut self, side: usize, first: u32) -> Result<Point, L::Error> {
        Ok((self.show(side, first)?, self.show(side, first + 2)?))
    }

    fn begin(&mut self) -> Result<(), L::Error> {
        self.link.write(BEGINS, 0xFA00_0000)?;
        self.link.write(BEGINS, 0xF800_0000)?;
        self.link.sleep(10);
        Ok(())
    }

    /// Waits until both are ready, of those that are still missing.
    fn wait_for_sides(
        &mut self,
        sides: &mut [Side; 2],
        is_missing: [bool; 2],
    ) -> Result<bool, L::Error> {
        const TIMES: u32 = 20;
        for _ in 0..TIMES {
            for (which, side) in sides.iter_mut().enumerate() {
                if is_missing[which] {
                    side.is_ready = self.link.read(ENDS[which])? & IS_READY != 0;
                }
            }
            if sides.iter().all(|side| side.is_ready) {
                return Ok(true);
            }
            self.link.sleep(1);
        }
        Ok(false)
    }

    /// What is sent, in the two radios of the RTL8812A at once.
    fn measure_sent(&mut self) -> Result<[Option<Point>; 2], L::Error> {
        const MOST: usize = 10;
        const HAS_FAILED: u32 = 1 << 12;
        const MARGIN: u32 = 4;
        let mut sides: [Side; 2] = Default::default();
        'whole: loop {
            for at in SHOWS {
                self.link.write(at, 1 << 20)?;
            }
            self.begin()?;
            for at in SHOWS {
                self.link.write(at, 0)?;
            }
            let is_missing = [0, 1].map(|which: usize| sides[which].found.is_none());
            if self.wait_for_sides(&mut sides, is_missing)? {
                let mut fails = [false; 2];
                for (one, at) in fails.iter_mut().zip(ENDS) {
                    *one = self.link.read(at)? & HAS_FAILED != 0;
                }
                for which in 0..2 {
                    if is_missing[which] && !fails[which] {
                        let point = self.show_both(which, 2)?;
                        sides[which].points.push(point);
                    } else {
                        sides[which].failures += 1;
                        if sides[which].failures == MOST {
                            break 'whole;
                        }
                    }
                }
            } else {
                sides.iter_mut().for_each(|side| side.failures += 1);
                if sides[0].failures >= MOST {
                    break;
                }
            }
            for side in &mut sides {
                side.found = agree(&side.points, MARGIN, [false; 2]);
            }
            let is_done = |side: &Side| side.failures + side.points.len() >= MOST;
            if sides.iter().all(|side| side.found.is_some()) || sides.iter().any(is_done) {
                break;
            }
        }
        Ok(sides.map(|side| side.found))
    }

    /// What is heard of what each one sends, once what it sends is right.
    fn measure_heard(&mut self, sent: [Option<Point>; 2]) -> Result<[Option<Point>; 2], L::Error> {
        const MOST: usize = 10;
        const HAS_FAILED: u32 = 1 << 11;
        const MARGIN: u32 = 4;
        const ENOUGH: usize = 3;
        const QUIET: u32 = 0x3C00_0000;
        let strengths = match self.fuse.board {
            1 => [0x2816_1500; 2],
            _ => [0x2816_0CC0, 0x2816_0CA0],
        };
        let mut sides: [Side; 2] = Default::default();
        for side in &mut sides {
            side.is_ready = true;
        }
        'whole: loop {
            for (which, sent) in sent.into_iter().enumerate() {
                let Some(sent) = sent else {
                    continue;
                };
                self.view(false)?;
                self.say_sent(sent)?;
                self.view(true)?;
                self.link.write(STRENGTHS[which][1], strengths[which])?;
                self.link.write(SHOWS[which], 0b11 << 20)?;
                self.link.write(SHOWS[which], 1 << 20)?;
                self.link.sleep(5);
                self.link.write(STRENGTHS[which][1], QUIET)?;
                self.link.write(SHOWS[which], 0)?;
            }
            let is_missing =
                [0, 1].map(|which: usize| sent[which].is_some() && sides[which].found.is_none());
            if self.wait_for_sides(&mut sides, is_missing)? {
                let mut fails = [false; 2];
                for (one, at) in fails.iter_mut().zip(ENDS) {
                    *one = self.link.read(at)? & HAS_FAILED != 0;
                }
                for which in 0..2 {
                    if is_missing[which] && !fails[which] {
                        let point = self.show_both(which, 6)?;
                        sides[which].points.push(point);
                    } else {
                        sides[which].failures += 1;
                        if sides[which].failures == MOST {
                            break 'whole;
                        }
                    }
                }
            } else {
                sides.iter_mut().for_each(|side| side.failures += 1);
                if sides[0].failures >= MOST {
                    break;
                }
            }
            for side in &mut sides {
                side.found = agree(&side.points, MARGIN, [false, true]);
            }
            let is_done = |which: usize| sent[which].is_none() || sides[which].found.is_some();
            let is_enough = |side: &Side| {
                side.failures + side.points.len() >= MOST || side.points.len() == ENOUGH
            };
            if is_done(0) && is_done(1) || sides.iter().any(is_enough) {
                break;
            }
        }
        Ok(sides.map(|side| side.found))
    }

    /// Says to the part that measures what has been found of what is sent.
    fn say_sent(&mut self, (x, y): Point) -> Result<(), L::Error> {
        const PART: u32 = 0x7FF;
        self.link.put(MEASURES, PART << 15, x as u32 & PART)?;
        self.link.put(MEASURES, PART, y as u32 & PART)
    }

    /// The RTL8812A.
    fn measure_both(&mut self) -> Result<(), L::Error> {
        const IS_READ: u32 = 1 << 31;
        let board = self.fuse.board;
        let is_two = self.is_in_two();
        self.view(false)?;
        for at in [0xC60, 0xC64, 0xE60, 0xE64] {
            self.link.write(at, 0x7777_7777)?;
        }
        for more in [0, RADIOS] {
            self.link.write(0xC68 + more, 0x1979_1979)?;
            self.link.put(0xC00 + more, 0xF, 4)?;
            self.link.put(0xC5C + more, 0b111 << 24, 0b111)?;
        }
        for radio in 0..2 {
            self.set_table(
                radio,
                [
                    (inside::TABLE, 0x80002),
                    (own::PLACE, 0x20000),
                    (own::FIRST, 0x3FFFD),
                    (own::SECOND, 0xFE83F),
                    (own::SENDS, 0x931D5),
                    (own::HEARS, 0x8A001),
                ],
            )?;
        }
        self.link.write(0x90C, 0x8000)?;
        self.link.put(0xC94, 1, 1)?;
        self.link.put(0xE94, 1, 1)?;
        self.link.write(MEASURES, 0x2900_2000)?;
        self.link.write(0x97C, 0xA900_2000)?;
        self.link.write(0x984, 0x0046_2910)?;
        self.view(true)?;
        let amplifiers = self.fuse.amplifiers;
        let usual = match (amplifiers.has(SPEAKS_FIVE), board) {
            (true, 1) => 0x8214_03E3,
            (true, _) => 0x8214_03F7,
            (false, _) => 0x8214_03F1,
        };
        let first = match (is_two && board == 3, amplifiers.has(SPEAKS_TWO)) {
            (true, true) => 0x8214_03E3,
            (true, false) => 0x8214_03F7,
            _ => usual,
        };
        let second = if is_two { 0x2816_3E96 } else { 0x6816_3E96 };
        for (own, first) in STRENGTHS.into_iter().zip([first, usual]) {
            self.link.write(own[0], first)?;
            self.link.write(own[1], second)?;
        }
        for (own, more) in TONES.into_iter().zip([0, RADIOS]) {
            self.link.write(own[0], 0x1800_8C10)?;
            self.link.write(own[1], 0x3800_8C10)?;
            self.link.write(0xCE8 + more, 0)?;
        }
        let sent = self.measure_sent()?;

        self.view(false)?;
        for radio in 0..2 {
            self.use_leak(radio)?;
        }
        self.view(true)?;
        self.view(false)?;
        for radio in [0, 1] {
            if sent[usize::from(radio)].is_some() {
                self.set_table(
                    radio,
                    [
                        (inside::TABLE, 0x80000),
                        (own::PLACE, 0x30000),
                        (own::FIRST, 0x3F7FF),
                        (own::SECOND, 0xFE7BF),
                        (own::HEARS, 0x88001),
                        (own::SENDS, 0x931D1),
                    ],
                )?;
                self.write_radio(radio, inside::TABLE, WHOLE, 0)?;
            }
        }
        self.link.put(MEASURES, IS_READ, 1)?;
        self.link.put(MEASURES, IS_READ, 0)?;
        self.link.write(0x90C, 0x8000)?;
        self.link.write(0x984, 0x0046_A890)?;
        let turned = if board == 1 { 0x77 } else { 0x0200_0077 };
        for more in [0, RADIOS] {
            self.link.write(0xCB0 + more, 0x7777_7717)?;
            self.link.write(0xCB4 + more, turned)?;
        }
        self.view(true)?;
        for which in 0..2 {
            if sent[which].is_some() {
                self.link.write(TONES[which][0], 0x3800_8C10)?;
                self.link.write(TONES[which][1], 0x1800_8C10)?;
                self.link.write(STRENGTHS[which][0], 0x8214_0119)?;
            }
        }
        let heard = self.measure_heard(sent)?;
        for radio in [0, 1] {
            let which = usize::from(radio);
            self.correct_sent(radio, sent[which].unwrap_or(NEUTRAL))?;
            self.correct_heard(radio, heard[which].unwrap_or(NEUTRAL))?;
        }
        Ok(())
    }

    /// What the radio has found by itself of what leaks into it is what it uses.
    fn use_leak(&mut self, radio: u8) -> Result<(), L::Error> {
        const FOUND: u32 = 0x3FF << 10;
        const USED: u32 = 0x3FF << 9;
        let found = (self.read_radio(radio, own::FOUND)? & FOUND) >> FOUND.trailing_zeros();
        self.write_radio(radio, own::USES, USED, found)
    }

    /// The RTL8821A.
    fn measure_one(&mut self) -> Result<(), L::Error> {
        const TIMES: u32 = 3;
        let is_widest = self.place.is_some_and(|place| place.width == Width::Eighty);
        let (mut sent, mut heard) = (Vec::new(), Vec::new());
        for _ in 0..TIMES {
            self.prepare_one()?;
            let point = match is_widest {
                true => self.measure_sent_widest()?,
                false => {
                    self.link.write(TONES[0][0], 0x1800_8C10)?;
                    self.link.write(TONES[0][1], 0x3800_8C10)?;
                    self.measure_once()?
                }
            };
            sent.push(point);
            if let Some(point) = self.measure_heard_one(point)? {
                heard.push(point);
            }
        }
        let found = agree(&sent, 3, [true; 2]);
        self.correct_sent(0, found.unwrap_or(NEUTRAL))?;
        if heard.is_empty() {
            return Ok(());
        }
        let found = agree(&heard, 4, [true; 2]);
        self.correct_heard(0, found.unwrap_or(NEUTRAL))
    }

    fn prepare_one(&mut self) -> Result<(), L::Error> {
        const WIDTH: u32 = 0b11 << 10;
        const TABLE: [(u8, u32); 5] = [
            (own::PLACE, 0x20000),
            (own::FIRST, 0x0003F),
            (own::SECOND, 0xF3FC3),
            (own::SENDS, 0x931D5),
            (own::HEARS, 0x8A001),
        ];
        let is_two = self.is_in_two();
        let is_amplified = self.fuse.amplifiers.has(SPEAKS_FIVE);
        self.view(false)?;
        self.link.write(0xC60, 0x7777_7777)?;
        self.link.write(0xC64, 0x7777_7777)?;
        self.link.write(0xC68, 0x1979_1979)?;
        self.link.put(0xC00, 0xF, 4)?;
        self.link.put(0xC5C, 0b111 << 24, 0b111)?;
        self.write_radio(0, inside::TABLE, WHOLE, 0x80002)?;
        self.write_radio(0, inside::CHANNEL, WIDTH, 3)?;
        for (at, value) in TABLE {
            self.write_radio(0, at, WHOLE, value)?;
        }
        self.prepare_tone(0x0046_2910)?;
        let first = if is_amplified {
            0x8214_03F7
        } else {
            0x8214_03F4
        };
        self.link.write(STRENGTHS[0][0], first)?;
        let second = if is_two { 0x2816_3E96 } else { 0x6816_3E96 };
        self.link.write(STRENGTHS[0][1], second)?;
        self.link.write(TONES[0][0], 0x1800_8C10)?;
        self.link.write(TONES[0][1], 0x3800_8C10)?;
        self.link.write(SHOWS[0], 1 << 20)?;
        self.begin()?;
        self.link.write(SHOWS[0], 0)?;

        self.view(false)?;
        self.use_leak(0)?;
        let width = match self.place.map(|place| place.width) {
            Some(Width::Forty) => Some(1),
            Some(Width::Eighty) => Some(0),
            _ => None,
        };
        if let Some(width) = width {
            self.write_radio(0, inside::CHANNEL, WIDTH, width)?;
        }
        self.view(true)?;
        self.view(false)?;
        self.write_radio(0, inside::TABLE, WHOLE, 0x80000)?;
        for (at, value) in TABLE {
            self.write_radio(0, at, WHOLE, value)?;
        }
        self.write_radio(0, inside::TABLE, WHOLE, 0)?;
        self.prepare_tone(0x0046_A910)?;
        let first = if is_amplified {
            0x8214_03F7
        } else {
            0x8214_03E3
        };
        self.link.write(STRENGTHS[0][0], first)?;
        let second = if is_two { 0x0016_3E96 } else { 0x4016_3E96 };
        self.link.write(STRENGTHS[0][1], second)
    }

    fn prepare_tone(&mut self, how: u32) -> Result<(), L::Error> {
        self.link.write(0x90C, 0x8000)?;
        self.link.put(0xC94, 1, 1)?;
        self.link.write(MEASURES, 0x2900_2000)?;
        self.link.write(0x97C, 0xA900_2000)?;
        self.link.write(0x984, how)?;
        self.view(true)
    }

    /// This one does not say whether it is ready, nor whether it has failed: it is believed.
    fn measure_once(&mut self) -> Result<Point, L::Error> {
        self.link.write(SHOWS[0], 1 << 20)?;
        self.begin()?;
        self.link.write(SHOWS[0], 0)?;
        self.show_both(0, 2)
    }

    /// With 80 MHz it is measured with two tones first, and how much one turns from the other says how
    /// late it goes.
    fn measure_sent_widest(&mut self) -> Result<Point, L::Error> {
        const LATE: u16 = 0xCE8;
        const IS_LATE: u32 = 1 << 31;
        const HOW_MUCH: u32 = 0x3FFF << 16;
        const OTHER: u32 = 1 << 28;
        self.link.write(TONES[0][0], 0x1800_8C38)?;
        self.link.write(TONES[0][1], 0x3800_8C38)?;
        self.link.put(LATE, IS_LATE, 0)?;
        let one = self.measure_once()?;
        for at in TONES[0] {
            self.link.change(at, OTHER, 0)?;
        }
        self.link.put(LATE, IS_LATE, 0)?;
        let other = self.measure_once()?;
        // Twice each one, as the numbers of twelve bits that they are.
        let late = 2 * (other.1 - one.1);
        let late = 16 * late * 10000 / 15708;
        let late = (late >> 1) + (late & 1);
        self.link.write(TONES[0][0], 0x1800_8C20)?;
        self.link.write(TONES[0][1], 0x3800_8C20)?;
        self.link.put(LATE, IS_LATE, 1)?;
        self.link.put(LATE, HOW_MUCH, late as u32 & 0x3FFF)?;
        self.measure_once()
    }

    fn measure_heard_one(&mut self, sent: Point) -> Result<Option<Point>, L::Error> {
        const TIMES: u32 = 10;
        const IS_READ: u32 = 1 << 31;
        const HAS_FAILED: u32 = 1 << 11;
        self.view(false)?;
        self.set_table(
            0,
            [
                (inside::TABLE, 0x80000),
                (own::PLACE, 0x30000),
                (own::FIRST, 0x0002F),
                (own::SECOND, 0xFFFBB),
                (own::HEARS, 0x88001),
                (own::SENDS, 0x931D8),
            ],
        )?;
        self.write_radio(0, inside::TABLE, WHOLE, 0)?;
        self.say_sent(sent)?;
        self.link.put(MEASURES, IS_READ, 1)?;
        self.link.put(MEASURES, IS_READ, 0)?;
        self.link.write(0x90C, 0x8000)?;
        self.link.write(0x984, 0x0046_A911)?;
        self.view(true)?;
        self.link.write(TONES[0][0], 0x3800_8C10)?;
        self.link.write(TONES[0][1], 0x1800_8C10)?;
        self.link.write(STRENGTHS[0][0], 0x0214_0119)?;
        self.link.write(STRENGTHS[0][1], 0x2816_0D00)?;
        self.link.write(SHOWS[0], 1 << 20)?;
        for _ in 0..TIMES {
            self.begin()?;
            self.link.write(SHOWS[0], 0)?;
            if self.link.read(ENDS[0])? & HAS_FAILED == 0 {
                return Ok(Some(self.show_both(0, 6)?));
            }
            self.link.put(0xC10, 0x3FF, 0x100)?;
            self.link.put(0xC10, 0x3FF << 16, 0)?;
        }
        Ok(None)
    }

    /// The crystal of the RTL8812A is adjusted again when it is much warmer, or colder.
    pub(crate) fn adjust_older_crystal(&mut self) -> Result<(), L::Error> {
        const SENDS_ALWAYS: u32 = 0b111 << 16;
        const STOPS: u16 = 0x522;
        const ADJUSTS: u32 = 1 << 15;
        const TIMES: u32 = 5;
        if self.model != Model::Rtl8812a {
            return Ok(());
        }
        let is_testing = self.link.read(0x914)? & SENDS_ALWAYS != 0;
        let before = self.read_radio(0, inside::CHANNEL)?;
        if !is_testing {
            self.link.write_byte(STOPS, 0xFF)?;
        }
        self.write_radio(0, own::LOCK, 1 << 14, 1)?;
        self.write_radio(0, inside::CHANNEL, ADJUSTS, 1)?;
        self.link.sleep(150);
        for _ in 0..TIMES {
            if self.read_radio(0, inside::CHANNEL)? & ADJUSTS == 0 {
                break;
            }
            self.link.sleep(10);
        }
        self.write_radio(0, inside::CHANNEL, WHOLE, before)?;
        self.write_radio(0, own::LOCK, 1 << 14, 0)?;
        if !is_testing {
            self.link.write_byte(STOPS, 0)?;
        }
        self.write_radio(0, inside::CHANNEL, WHOLE, before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_have_to_be_alike() {
        let points = [(0, 0), (20, 5), (100, -9), (22, 7), (101, -10)];
        assert_eq!(agree(&points, 4, [true; 2]), Some((21, 6)));
        assert_eq!(agree(&points, 4, [false; 2]), Some((100, -9)));
        assert_eq!(agree(&points[..3], 4, [false; 2]), None);
        assert_eq!(agree(&[], 4, [false; 2]), None);
        let three = [(0, 0), (2, 2), (3, 3)];
        // The second one is alike to both.
        assert_eq!(agree(&three, 4, [true, true]), Some((1, 1)));
        assert_eq!(agree(&three, 4, [true, false]), Some((1, 1)));
    }
}
