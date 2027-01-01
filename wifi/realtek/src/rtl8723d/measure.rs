//! How the RTL8723D measures itself: it sends something and listens to it, through each of the two ways
//! that its only antenna has inside, and what comes out crooked is corrected. It is done up to three
//! times, until two of them agree.

use crate::chip::Chip;
use crate::link::Link;
use crate::{Failure, Result};

/// Through which of the two ways, and to which antenna.
const TO: u16 = 0x948;
/// Whether it is measuring.
const MEASURES: u16 = 0xE28;
const MEASURES_PART: u32 = 0xFFFF_FF00;
const DOES: u32 = 0x80_8000;
const TONE: u16 = 0xE30;
const HEARD_TONE: u16 = 0xE34;
const ABOUT_SENT: u16 = 0xE40;
const ABOUT_HEARD: u16 = 0xE44;
const BEGINS: u16 = 0xE48;
const SENT: [u16; 2] = [0xE94, 0xE9C];
const HEARD: [u16; 2] = [0xEA4, 0xEAC];
/// Also says how it has gone.
const RESULT: u16 = 0xEAC;
const NUMBER: u32 = 0x3FF << 16;

/// What it shares with Bluetooth, which has to be quiet.
const SHARED: u16 = 0x7C0;
const SHARED_WAY: u16 = 0x70;
const WHOSE: u16 = 0x67;

/// The converters.
const CONVERTERS: [u16; 16] = [
    0x85C, 0xE6C, 0xE70, 0xE74, 0xE78, 0xE7C, 0xE80, 0xE84, 0xE88, 0xE8C, 0xED0, 0xED4, 0xED8,
    0xEDC, 0xEE0, 0xEEC,
];
const TIMES: [u16; 3] = [0x522, 0x550, 0x551];
const BASE: [u16; 10] = [
    0x40, 0xC04, 0xC08, 0x874, 0xB68, 0xB6C, 0x870, 0x860, 0x864, 0xA04,
];
const GAINS: [u16; 2] = [0xC50, 0xC58];

/// Inside the radio.
const MODE: u8 = 0x00;
const FIRST: u8 = 0x01;
const SECOND: u8 = 0x02;
const PLACE: u8 = 0x33;
const HIGH: u8 = 0x3E;
const LOW: u8 = 0x3F;
const HEARS: u8 = 0x8D;

/// One of its two ways out.
struct Side {
    to: u32,
    /// The numbers of the radio that open its table, and those of its amplifiers.
    table: u8,
    before: u8,
    gain: u8,
    last: u8,
    sent: u32,
    first: u32,
    second: u32,
    begins: u32,
}

const SIDES: [Side; 2] = [
    Side {
        to: 0x9900_0000,
        table: 0xEF,
        before: 0xDF,
        gain: 0x56,
        last: 0x54,
        sent: 0x8214_019F,
        first: 0xE0D,
        second: 0x60D,
        begins: 0xFA00_0000,
    },
    Side {
        to: 0x9900_0280,
        table: 0xEE,
        before: 0xDE,
        gain: 0x66,
        last: 0x64,
        sent: 0x8214_018A,
        first: 0xE6D,
        second: 0x66D,
        begins: 0xF900_0000,
    },
];

/// Of each side, the two numbers of what it sends and the two of what it hears.
type Found = [u32; 8];
const OF_HEARD: [usize; 2] = [2, 6];
/// When it could not be measured: as if there was nothing to correct.
const NEUTRAL: [u32; 2] = [0x100, 0];

/// What has to be as it was afterwards.
struct Kept {
    whose: u8,
    way: u32,
    permissions: u32,
    to: u32,
    converters: [u32; 16],
    times: [u8; 3],
    base: [u32; 10],
    gains: [u32; 2],
}

/// Its numbers have ten bits, and the first one is the sign.
pub(super) fn signed(number: u32) -> i32 {
    (number << 22) as i32 >> 22
}

/// A number by a scale: what comes out, and the bit that is left out, which goes somewhere else.
pub(super) fn scaled(number: i32, scale: u32) -> (u32, u32) {
    let whole = number * scale as i32;
    ((whole >> 8) as u32, (whole >> 7) as u32 & 1)
}

/// Whether two of the times agree. If they only agree in part, that part is left in `joined`.
fn agree(first: &Found, second: &Found, joined: &mut Found) -> bool {
    const MOST: u32 = 5;
    let mut candidates = [None; 2];
    let mut wrong = 0_u8;
    for at in 0..first.len() {
        if signed(first[at]).abs_diff(signed(second[at])) <= MOST {
            continue;
        }
        let is_empty = |one: &Found| one[at] + one[at + 1] == 0;
        if OF_HEARD.contains(&at) && wrong == 0 && (is_empty(first) || is_empty(second)) {
            candidates[at / 4] = Some(if is_empty(first) { second } else { first });
        } else {
            wrong |= 1 << at;
        }
    }
    if wrong != 0 {
        for pair in (0..first.len()).step_by(2) {
            if wrong >> pair & 0b11 == 0 {
                joined[pair..pair + 2].copy_from_slice(&first[pair..pair + 2]);
            }
        }
        return false;
    }
    let mut is_whole = true;
    for (side, own) in candidates.into_iter().enumerate() {
        if let Some(own) = own {
            joined[side * 4..side * 4 + 2].copy_from_slice(&own[side * 4..side * 4 + 2]);
            is_whole = false;
        }
    }
    is_whole
}

impl<L: Link> Chip<L> {
    pub(crate) fn calibrate_8723d(&mut self) -> Result<(), L::Error> {
        const TIMES: usize = 3;
        let kept = self.keep()?;
        let mut all = [[0; 8]; TIMES];
        let mut joined = [0; 8];
        let mut chosen = None;
        for turn in 0..TIMES {
            self.link.change(WHOSE - 3, 0, 1 << 31)?;
            self.silence_bluetooth()?;
            let result = self.measure_all(&kept);
            if turn > 0 || result.is_err() {
                self.put_back(&kept)?;
            }
            self.free_bluetooth(&kept)?;
            self.link.write_byte(WHOSE, kept.whose)?;
            all[turn] = result?;
            let (before, own) = all.split_at(turn);
            chosen = before
                .iter()
                .find(|one| agree(one, &own[0], &mut joined))
                .copied();
            if chosen.is_some() {
                break;
            }
        }
        let has_some = joined.iter().any(|&one| one != 0);
        // If it has not been measured, it hears worse, but it hears.
        if let Some(found) = chosen.or(has_some.then_some(joined)) {
            self.correct_first(&found)?;
            self.correct_second(&found)?;
            self.older.found = Some([[found[0], found[1]], [found[4], found[5]]]);
        }
        self.link.write(TO, kept.to)
    }

    fn keep(&mut self) -> Result<Kept, L::Error> {
        const READS: u32 = 0x800F_0038;
        let link = &mut self.link;
        let whose = link.read_byte(WHOSE)?;
        let way = link.read(SHARED_WAY)?;
        link.write(SHARED, READS)?;
        link.sleep(1);
        let mut kept = Kept {
            whose,
            way,
            permissions: link.read(SHARED + 8)?,
            to: 0,
            converters: [0; 16],
            times: [0; 3],
            base: [0; 10],
            gains: [0; 2],
        };
        for (one, at) in kept.converters.iter_mut().zip(CONVERTERS) {
            *one = link.read(at)?;
        }
        for (one, at) in kept.times.iter_mut().zip(TIMES) {
            *one = link.read_byte(at)?;
        }
        for (one, at) in kept.base.iter_mut().zip(BASE) {
            *one = link.read(at)?;
        }
        for (one, at) in kept.gains.iter_mut().zip(GAINS) {
            *one = link.get(at, 0xFF)?;
        }
        kept.to = link.read(TO)?;
        Ok(kept)
    }

    fn put_back(&mut self, kept: &Kept) -> Result<(), L::Error> {
        const USUAL: u32 = 0x0100_8C00;
        const OTHER_GAIN: u32 = 0x50;
        let link = &mut self.link;
        for (at, one) in CONVERTERS.into_iter().zip(kept.converters) {
            link.write(at, one)?;
        }
        for (at, one) in TIMES.into_iter().zip(kept.times) {
            link.write_byte(at, one)?;
        }
        for (at, one) in BASE.into_iter().zip(kept.base) {
            link.write(at, one)?;
        }
        // They only take note of it when it changes.
        for (at, one) in GAINS.into_iter().zip(kept.gains) {
            link.put(at, 0xFF, OTHER_GAIN)?;
            link.put(at, 0xFF, one)?;
        }
        link.write(TONE, USUAL)?;
        link.write(HEARD_TONE, USUAL)
    }

    /// Wifi has the antenna while it measures.
    fn silence_bluetooth(&mut self) -> Result<(), L::Error> {
        self.link.write(SHARED + 4, 0xFF00)?;
        self.link.write(SHARED, 0xC002_0038)?;
        self.link.change(SHARED_WAY, 0, 1 << 26)
    }

    fn free_bluetooth(&mut self, kept: &Kept) -> Result<(), L::Error> {
        self.link.write(SHARED + 4, kept.permissions)?;
        self.link.write(SHARED, 0xC00F_0038)?;
        self.link.write(SHARED_WAY, kept.way)
    }

    fn set_measuring(&mut self, does: bool) -> Result<(), L::Error> {
        let how = if does { DOES } else { 0 };
        self.link.put(MEASURES, MEASURES_PART, how)?;
        if !does {
            self.link.sleep(1);
        }
        Ok(())
    }

    fn wake_converters(&mut self) -> Result<(), L::Error> {
        for at in CONVERTERS {
            self.link.write(at, 0x03C0_0016)?;
        }
        Ok(())
    }

    fn measure_all(&mut self, kept: &Kept) -> Result<Found, L::Error> {
        const TRIES: usize = 2;
        const RESTS: u32 = 0x1_0000;
        self.wake_converters()?;
        self.link.write_byte(TIMES[0], 0xFF)?;
        self.link.put(0xA04, 0xF << 24, 0xF)?;
        self.link.write(0xC04, 0x03A0_5611)?;
        self.link.write(0xC08, 0x0008_00E4)?;
        self.link.write(0x874, 0x2520_4200)?;
        let mut found = [0; 8];
        for (which, side) in SIDES.iter().enumerate() {
            // The one that is not measured rests.
            let radio = 1 - which as u8;
            if which == 0 {
                self.set_measuring(true)?;
                self.set_about()?;
            }
            self.set_measuring(false)?;
            self.write_radio(radio, MODE, !0, RESTS)?;
            self.set_measuring(true)?;
            self.wake_converters()?;
            if which == 1 {
                self.set_about()?;
            }
            for (part, hears) in [(0, false), (1, true)] {
                let own = &mut found[which * 4 + part * 2..][..2];
                own.copy_from_slice(&NEUTRAL);
                for _ in 0..TRIES {
                    let result = match hears {
                        false => self.find_sent(side)?,
                        true => self.find_heard(side)?,
                    };
                    self.leave_side(side, kept)?;
                    if let Some(result) = result {
                        own.copy_from_slice(&result);
                        break;
                    }
                }
            }
        }
        self.set_measuring(false)?;
        Ok(found)
    }

    fn set_about(&mut self) -> Result<(), L::Error> {
        self.link.write(ABOUT_SENT, 0x0100_7C00)?;
        self.link.write(ABOUT_HEARD, 0x0100_4800)
    }

    /// The row of its table with which it measures.
    fn set_row(&mut self, side: &Side, row: [u32; 3]) -> Result<(), L::Error> {
        for (at, value) in [PLACE, HIGH, LOW].into_iter().zip(row) {
            self.write_radio(0, at, !0, value)?;
        }
        self.write_radio(0, side.table, !0, 0)
    }

    fn find_sent(&mut self, side: &Side) -> Result<Option<[u32; 2]>, L::Error> {
        self.link.write(TO, side.to)?;
        self.set_measuring(false)?;
        self.write_radio(0, side.table, !0, 0x8_0000)?;
        self.set_row(side, [0x4, 0x5D, 0xB_FFE0])?;
        self.link.write(TONE, 0x0800_8C0C)?;
        self.link.write(HEARD_TONE, 0x3800_8C1C)?;
        self.link.write(0xE38, side.sent)?;
        self.link.write(0xE3C, 0x2816_0200)?;
        self.set_about()?;
        self.link.write(0xE4C, 0x0046_2911)?;
        self.write_radio(0, side.before, 1 << 11, 1)?;
        self.write_radio(0, side.gain, 0b11 << 9, 0)?;
        self.write_radio(0, side.gain, 0xF << 5, 3)?;
        self.write_radio(0, HEARS, 0x1F, 0xF)?;
        self.write_radio(0, side.table, 1 << 4, 1)?;
        self.write_radio(0, side.last, 1 << 0, 1)?;
        self.write_radio(0, FIRST, !0, side.first)?;
        self.write_radio(0, SECOND, !0, side.second)?;
        self.listen_to_itself(side.begins)?;
        self.read_sent()
    }

    fn find_heard(&mut self, side: &Side) -> Result<Option<[u32; 2]>, L::Error> {
        const BEGINS: u32 = 0xF900_0000;
        const TONES: [u16; 3] = [HEARD_TONE, 0xE50, 0xE54];
        self.link.write(TO, side.to)?;
        self.link.put(MEASURES, MEASURES_PART, 0)?;
        self.set_about()?;
        self.link.write(TONE, 0x1800_8C1C)?;
        for at in TONES {
            self.link.write(at, 0x3800_8C1C)?;
        }
        self.link.write(0xE38, 0x8216_0000)?;
        self.link.write(0xE3C, 0x2816_0000)?;
        self.link.write(0xE4C, 0x0046_A911)?;
        self.write_radio(0, side.table, !0, 0x8_0000)?;
        self.set_row(side, [0x6, 0x5F, 0xA_7FFB])?;
        self.write_radio(0, side.before, 1 << 11, 1)?;
        self.write_radio(0, side.gain, 0b11 << 9, 0)?;
        self.write_radio(0, FIRST, !0, side.first)?;
        self.write_radio(0, SECOND, !0, side.second)?;
        self.listen_to_itself(BEGINS)?;
        // First how it is sent, and with that corrected, how it is heard.
        let Some([x, y]) = self.read_sent()? else {
            return Ok(None);
        };
        self.link.write(ABOUT_SENT, 0x8000_7C00 | x << 16 | y)?;
        self.link.write(ABOUT_HEARD, 0x0100_4800)?;
        self.link.write(TONE, 0x3800_8C1C)?;
        for (at, value) in TONES
            .into_iter()
            .zip([0x1800_8C1C, 0x3800_8C1C, 0x3800_8C1C])
        {
            self.link.write(at, value)?;
        }
        self.link.write(0xE38, 0x8217_0000)?;
        self.link.write(0xE3C, 0x2817_1400)?;
        self.link.write(0xE4C, 0x0046_A8D1)?;
        self.set_measuring(false)?;
        self.write_radio(0, side.table, 1 << 19, 1)?;
        self.set_row(side, [0x7, 0x5F, 0xB_3FDB])?;
        self.listen_to_itself(BEGINS)?;
        self.read_heard()
    }

    /// Everything is ready: it sends, and it listens to itself.
    fn listen_to_itself(&mut self, begins: u32) -> Result<(), L::Error> {
        const IS_DONE: u32 = 1 << 26;
        const PATIENCE: u64 = 20;
        self.link.put(MEASURES, MEASURES_PART, DOES)?;
        self.silence_bluetooth()?;
        self.link.write(SHARED, 0x800F_0054)?;
        self.link.sleep(1);
        self.link.write(BEGINS, begins)?;
        self.link.write(BEGINS, 0xF800_0000)?;
        match self.link.until(RESULT, IS_DONE, IS_DONE, PATIENCE) {
            // What it says tells whether it is worth anything.
            Err(Failure::Silent) => Ok(()),
            result => result,
        }
    }

    fn read_sent(&mut self) -> Result<Option<[u32; 2]>, L::Error> {
        const HAS_FAILED: u32 = 1 << 28;
        const WRONG: [u32; 2] = [0x142, 0x42];
        let has_failed = self.link.read(RESULT)? & HAS_FAILED != 0;
        let [x, y] = [
            self.link.get(SENT[0], NUMBER)?,
            self.link.get(SENT[1], NUMBER)?,
        ];
        let is_right = !has_failed && x != WRONG[0] && y != WRONG[1];
        Ok(is_right.then_some([x, y]))
    }

    fn read_heard(&mut self) -> Result<Option<[u32; 2]>, L::Error> {
        const HAS_FAILED: u32 = 1 << 27;
        const MOST: u32 = 0x1A;
        let has_failed = self.link.read(RESULT)? & HAS_FAILED != 0;
        let [x, y] = [
            self.link.get(HEARD[0], NUMBER)?,
            self.link.get(HEARD[1], NUMBER)?,
        ];
        let is_near = x > 0xE6 && x < 0x11A && signed(y).unsigned_abs() < MOST;
        Ok((!has_failed && is_near).then_some([x, y]))
    }

    fn leave_side(&mut self, side: &Side, kept: &Kept) -> Result<(), L::Error> {
        self.free_bluetooth(kept)?;
        self.link.write(TO, kept.to)?;
        self.set_measuring(false)?;
        self.write_radio(0, side.before, 1 << 11, 0)?;
        self.write_radio(0, FIRST, 1 << 0, 0)?;
        self.write_radio(0, SECOND, 1 << 0, 0)
    }

    fn correct_first(&mut self, found: &Found) -> Result<(), L::Error> {
        const OWN: u16 = 0xC80;
        const REST: u16 = 0xC4C;
        let [x, y, heard_x, heard_y, ..] = *found;
        if x == 0 {
            return Ok(());
        }
        let link = &mut self.link;
        let scale = link.get(OWN, 0x3FF << 22)?;
        let (a, rest) = scaled(signed(x), scale);
        link.put(OWN, 0x3FF, a)?;
        link.put(REST, 1 << 31, rest)?;
        let (c, rest) = scaled(signed(y), scale);
        link.put(0xC94, 0xF << 28, c >> 6)?;
        link.put(OWN, 0x3F << 16, c)?;
        link.put(REST, 1 << 29, rest)?;
        if heard_x == 0 {
            return Ok(());
        }
        link.put(0xC14, 0x3FF, heard_x)?;
        link.put(0xC14, 0x3F << 10, heard_y)?;
        link.put(0xCA0, 0xF << 28, heard_y >> 6)
    }

    fn correct_second(&mut self, found: &Found) -> Result<(), L::Error> {
        const FIRST: u16 = 0xCD0;
        const SECOND: u16 = 0xCD4;
        const PART: u32 = 0x3FF << 1;
        let [.., x, y, heard_x, heard_y] = *found;
        if x == 0 {
            return Ok(());
        }
        let link = &mut self.link;
        let scale = link.get(SECOND, 0x3FF << 13)?;
        let (a, rest) = scaled(signed(x), scale);
        link.put(FIRST, PART, a)?;
        link.put(FIRST, 1 << 0, rest)?;
        let (c, rest) = scaled(signed(y), scale);
        link.put(SECOND, PART, c)?;
        link.put(SECOND, 1 << 0, rest)?;
        if heard_x == 0 {
            return Ok(());
        }
        link.put(0xCD8, 0x3FF, heard_x)?;
        link.put(0xCD8, 0x3FF << 12, heard_y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_times_have_to_agree() {
        let first = [0x100, 0x3FE, 0x105, 3, 0xFF, 1, 0x101, 0];
        let mut joined = [0; 8];
        // A little more or less, also around zero.
        assert!(agree(
            &first,
            &first.map(|one| (one + 5) & 0x3FF),
            &mut joined
        ));
        assert_eq!(joined, [0; 8]);
        // What does not agree is left out, with its pair.
        let mut second = first;
        second[1] = 0x20;
        assert!(!agree(&first, &second, &mut joined));
        assert_eq!(joined, [0, 0, 0x105, 3, 0xFF, 1, 0x101, 0]);
        // One where nothing was heard: at least what it sends counts.
        let mut joined = [0; 8];
        let mut second = first;
        (second[2], second[3]) = (0, 0);
        assert!(!agree(&second, &first, &mut joined));
        assert_eq!(joined, [0x100, 0x3FE, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn numbers_with_sign_are_scaled() {
        assert_eq!([0x1FF, 0x200, 0x3FF].map(signed), [511, -512, -1]);
        assert_eq!(scaled(256, 0x100), (0x100, 0));
        assert_eq!(scaled(1, 0x180), (1, 1));
        assert_eq!(scaled(-1, 0x100), (!0, 0));
    }
}
