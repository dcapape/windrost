//! How much each step of the amplifiers of the RTL8822C really gives: it is measured, and what they are
//! told is corrected so that every step is of the same size.

use super::BASES;
use crate::Result;
use crate::chip::Chip;
use crate::link::Link;
use crate::radio::inside;

const STEPS: usize = 11;
const BANDS: usize = 5;
/// For each part of the band, for each radio: what each step is told.
pub(super) type Steps = [[[u32; STEPS]; 2]; BANDS];

/// The parts of the band, and among them 802.11b, which has its own steps.
const TWO: usize = 1;
const LOW: usize = 2;
const MIDDLE: usize = 3;
const HIGH: usize = 4;

/// What each radio has inside, for this.
mod own {
    pub const MODE: u8 = 0x00;
    pub const WIDTH: u8 = 0x1A;
    pub const OFFSET: u8 = 0x55;
    pub const CURRENT: u8 = 0x58;
    pub const STEP: u8 = 0x5F;
    pub const LOOP: u8 = 0x63;
    pub const GAIN: u8 = 0x87;
    pub const MIXER: u8 = 0x8A;
    pub const FILTER: u8 = 0x8F;
    pub const BYPASS: u8 = 0x9E;
    pub const TESTS: u8 = 0xDE;
    pub const TANK: u8 = 0xDF;
}

const MODE: u32 = 0xF << 16;
const HEARING: u32 = 0x1F << 5;
const WAY: u32 = 0b111 << 12;
const FILTER: u32 = 0b11 << 30;

/// The part of the band of a channel.
fn part(number: u8) -> Option<usize> {
    match number {
        1..=14 => Some(TWO),
        36..=64 => Some(LOW),
        100..=144 => Some(MIDDLE),
        149..=177 => Some(HIGH),
        _ => None,
    }
}

/// The amplifier is already giving all that it can: this step is not touched.
fn is_full(step: u32) -> bool {
    step >> 8 & 0xF >= 0xC && step >> 4 & 0xF >= 0xE
}

/// What a step has to be told, with a correction in halves.
fn corrected(step: u32, halves: i32) -> u32 {
    const HALF: u32 = 1 << 12;
    if is_full(step) {
        return step;
    }
    let twice = (step << 1).wrapping_add_signed(halves);
    twice >> 1 | if twice & 1 != 0 { HALF } else { 0 }
}

impl<L: Link> Chip<L> {
    pub(super) fn measure_gains(&mut self) -> Result<(), L::Error> {
        const SENDING: u16 = 0x520;
        const SENT: u16 = 0x1E70;
        let steps = match self.care.gains {
            Some(steps) => steps,
            None => self.read_steps()?,
        };
        self.care.gains = Some(steps);
        self.write_steps(&steps)?;
        if !self.fuse.calibrates_gains {
            return Ok(());
        }
        let kept = [self.link.read(SENDING)?, self.link.read(SENT)?];
        self.stop_sending()?;
        let mut offsets = [[0; STEPS]; 2];
        let mut number = 0;
        for (radio, offsets) in (0..).zip(&mut offsets) {
            number = self.read_radio(radio, inside::CHANNEL)? as u8;
            self.begin_loop(radio)?;
            self.measure_steps(radio, number, offsets)?;
            self.finish_loop(radio)?;
        }
        if let Some(part) = part(number) {
            for (radio, offsets) in (0..).zip(&offsets) {
                self.correct_steps(radio, part, &steps[part][usize::from(radio)], offsets)?;
            }
        }
        self.link.write(SENDING, kept[0])?;
        self.link.write(SENT, kept[1])
    }

    /// Nothing goes out of the queues, and what was going out has to have ended.
    pub(super) fn stop_sending(&mut self) -> Result<(), L::Error> {
        const PATIENCE: u64 = 5;
        const SENDS: u32 = 2;
        self.link.write_byte(0x522, 0xFF)?;
        self.link.put(0x1E70, 0xF, 2)?;
        let start = self.link.now();
        loop {
            let waited = self.link.now().saturating_sub(start);
            let modes = [
                self.read_radio(0, own::MODE)?,
                self.read_radio(1, own::MODE)?,
            ];
            if modes.iter().all(|mode| mode >> 16 & 0xF != SENDS) || waited >= PATIENCE {
                return Ok(());
            }
            self.link.rest(waited);
        }
    }

    /// What the tables leave for each step. The radio goes for a moment to each part of the band.
    fn read_steps(&mut self) -> Result<Steps, L::Error> {
        const PLACES: [(u32, u32); BANDS] = [(1, 0), (1, 0), (36, 1), (100, 3), (149, 5)];
        const WIRES: u32 = 0b11;
        const NUMBER: u32 = 0xFF;
        const BAND: u32 = 0b111 << 16;
        const HEARS_OLD: u32 = 1 << 1;
        const SENDS_OLD: u32 = 1 << 16;
        const EACH: usize = 3;
        let mut steps = [[[0; STEPS]; 2]; BANDS];
        for ((band, all), (number, place)) in steps.iter_mut().enumerate().zip(PLACES) {
            let is_old = u32::from(band == 0);
            for (radio, steps) in (0..).zip(all) {
                let wires = BASES[usize::from(radio)] + 0x0C;
                let before = self.read_radio(radio, inside::CHANNEL)?;
                self.link.put(wires, WIRES, 0)?;
                self.write_radio(radio, inside::CHANNEL, NUMBER, number)?;
                self.write_radio(radio, inside::CHANNEL, BAND, place)?;
                self.write_radio(radio, own::WIDTH, HEARS_OLD, is_old)?;
                self.write_radio(radio, own::WIDTH, SENDS_OLD, is_old)?;
                for (step, which) in steps.iter_mut().zip((1..).step_by(EACH)) {
                    self.write_radio(radio, own::MODE, 0xFF, which)?;
                    *step = self.read_radio(radio, own::STEP)? & 0xFFF;
                }
                self.write_radio(radio, inside::CHANNEL, !0, before)?;
                self.link.put(wires, WIRES, 0b11)?;
            }
        }
        Ok(steps)
    }

    /// Leaves them also where the chip measures.
    fn write_steps(&mut self, steps: &Steps) -> Result<(), L::Error> {
        const TABLE: u16 = 0x1B98;
        const WRITES: u32 = 1 << 15;
        /// That of 802.11b stays in the one that was chosen before.
        const WAYS: [Option<u32>; BANDS] = [None, Some(0), Some(2), Some(3), Some(4)];
        for (all, way) in steps.iter().zip(WAYS) {
            for (radio, steps) in (0..).zip(all) {
                self.choose(radio)?;
                if let Some(way) = way {
                    self.link.put(TABLE, WAY, way)?;
                }
                self.link.put(0x1B9C, 0xFF, 0x88)?;
                // From the first one that is full on, all are as that one.
                let mut full = None;
                for (at, &step) in (0..).zip(steps) {
                    let step = match is_full(step) {
                        true => *full.get_or_insert(step),
                        false => step,
                    };
                    self.link.put(TABLE, 0xFFF, step)?;
                    self.link.put(TABLE, 0xF << 16, at)?;
                    self.link.put(TABLE, WRITES, 1)?;
                    self.link.put(TABLE, WRITES, 0)?;
                }
            }
        }
        Ok(())
    }

    /// What it sends comes back to it without going out through the antenna.
    fn begin_loop(&mut self, radio: u8) -> Result<(), L::Error> {
        let base = BASES[usize::from(radio)];
        for (register, mask, value) in [
            (0x1E24, 1 << 17, 1),
            (0x1CD0, 1 << 28, 1),
            (0x1CD0, 1 << 29, 1),
            (0x1CD0, 1 << 30, 1),
            (0x1CD0, 1 << 31, 0),
            (0x1D58, 0xFF8, 0x1FF),
            (base + 0x64, 1 << 31, 1),
            (base + 0x0C, 1 << 27, 1),
            (base + 0x6C, 1 << 7, 1),
            (base + 0x0C, 0b11, 0),
            (0x1A00, 0b11 << 1, 2),
        ] {
            self.link.put(register, mask, value)?;
        }
        self.link.write(0x1C38, !0)?;
        self.link.write(base + 0x30, 0x700F_0001)?;
        for step in 0..=0xF {
            self.link.write(base + 0x30, 0x700F_0001 | step << 20)?;
        }
        self.link.write(base + 0x30, 0x70FF_0001)
    }

    fn finish_loop(&mut self, radio: u8) -> Result<(), L::Error> {
        /// How each step of its power is left.
        const POWERS: [u32; 16] = [
            0x700B_8041,
            0x7014_4041,
            0x7024_4041,
            0x7034_4041,
            0x7044_4041,
            0x705B_8041,
            0x7064_4041,
            0x707B_8041,
            0x708B_8041,
            0x709B_8041,
            0x70AB_8041,
            0x70BB_8041,
            0x70CB_8041,
            0x70DB_8041,
            0x70EB_8041,
            0x70FB_8041,
        ];
        let base = BASES[usize::from(radio)];
        self.write_radio(radio, own::MODE, MODE, 3)?;
        self.write_radio(radio, own::TESTS, 1 << 2, 0)?;
        self.write_radio(radio, own::FILTER, 1 << 1, 0)?;

        self.link.write(0x1C38, 0xFFA1_005E)?;
        for power in POWERS {
            self.link.write(base + 0x30, power)?;
        }

        self.write_radio(radio, own::TESTS, 1 << 16, 0)?;
        self.write_radio(radio, own::BYPASS, 1 << 5, 0)?;
        self.write_radio(radio, own::BYPASS, 1 << 10, 0)?;
        for which in 0..2 {
            self.choose(which)?;
            self.link.put(0x1B20, FILTER, 0)?;
            self.link.put(0x1BB8, 1 << 20, 0)?;
            self.link.put(0x1BCC, 0xFF, 0)?;
        }
        self.choose(0)?;
        for (register, mask, value) in [
            (0x1D58, 0xFF8, 0),
            (base + 0x64, 1 << 31, 0),
            (base + 0x0C, 1 << 27, 0),
            (base + 0x6C, 1 << 7, 0),
            (base + 0x0C, 0b11, 0b11),
            (0x1A00, 0b11 << 1, 0),
            (0x1B20, 0b111 << 24, 5),
        ] {
            self.link.put(register, mask, value)?;
        }
        Ok(())
    }

    /// How far each step is from what it should be, in halves.
    fn measure_steps(
        &mut self,
        radio: u8,
        number: u8,
        offsets: &mut [i32; STEPS],
    ) -> Result<(), L::Error> {
        const KEPT: [u16; 5] = [0x820, 0x1E2C, 0x1E28, 0x1800, 0x4100];
        let mut kept = [0; KEPT.len()];
        for (kept, at) in kept.iter_mut().zip(KEPT) {
            *kept = self.link.read(at)?;
        }
        let is_two = number <= 14;
        self.link.put(0x1BB8, 1 << 20, 0)?;
        self.choose(radio)?;
        self.link.put(0x1BCC, 0x3F, 0x3F)?;
        self.link.put(0x1B20, FILTER, 0)?;
        const TWO_WAYS: &[(u8, u32, u32)] = &[
            (own::TESTS, 1 << 16, 1),
            (own::MODE, !0, 0x5000F),
            (own::OFFSET, 0b111 << 2, 0),
            (own::GAIN, 1 << 18, 1),
            (own::MODE, HEARING, 0x0F),
            (own::TESTS, 1 << 2, 1),
            (own::WIDTH, 0b111 << 12, 1),
            (own::WIDTH, 0b11 << 10, 0),
            (own::FILTER, 1 << 1, 1),
        ];
        const FIVE_WAYS: &[(u8, u32, u32)] = &[
            (own::TESTS, 1 << 16, 1),
            (own::MODE, !0, 0x50011),
            (own::LOOP, 0b11 << 14, 3),
            (own::LOOP, 0b111 << 2, 3),
            (own::LOOP, 0b11 << 12, 1),
            (own::MIXER, 0b11 << 3, 2),
            (own::MODE, HEARING, 0x12),
            (own::TESTS, 1 << 2, 1),
            (own::WIDTH, 0b11 << 10, 0),
            (own::FILTER, 1 << 1, 1),
            (own::MODE, MODE, 5),
        ];
        for &(at, mask, value) in if is_two { TWO_WAYS } else { FIVE_WAYS } {
            self.write_radio(radio, at, mask, value)?;
        }
        self.link.put(0x1B10, 0xFF, 0)?;
        let way = match part(number) {
            Some(TWO) => Some(0),
            Some(LOW) => Some(2),
            Some(MIDDLE) => Some(3),
            Some(HIGH) => Some(4),
            _ => None,
        };
        if let Some(way) = way {
            self.link.put(0x1B98, WAY, way)?;
        }
        self.run_steps(radio, is_two, offsets)?;
        for (at, value) in KEPT.into_iter().zip(kept) {
            self.link.write(at, value)?;
        }
        Ok(())
    }

    fn run_steps(
        &mut self,
        radio: u8,
        is_two: bool,
        offsets: &mut [i32; STEPS],
    ) -> Result<(), L::Error> {
        const DIRECT: u32 = 0b11 << 30;
        const DIRECT_AT: [u16; 2] = [0x1C, 0xEC];
        const ORDERS: [u32; 2] = [0xD18, 0xD2A];
        const PATIENCE: u64 = 100;
        const IS_DONE: u32 = 0x55;
        const ANSWER: u16 = 0x1BFC;
        let which = usize::from(radio);
        let (base, direct) = (BASES[which], DIRECT_AT[which]);
        self.link.put(0x820, 0b11, u32::from(radio) + 1)?;
        self.link.write(0x1E2C, 0xE4E4_0000)?;
        self.link.put(0x1E28, 0xF, 3)?;
        self.link.put(base, 0xF_FFFF, 0x33312)?;
        self.link.put(base, 1 << 31, 1)?;
        self.link.put(direct, DIRECT, 0)?;
        self.write_radio(radio, own::TANK, 1 << 4, 1)?;
        self.write_radio(radio, own::CURRENT, 0xFFF << 8, 0x820)?;
        self.choose(radio)?;
        self.link.put(0x1B10, 0xFF, 0)?;
        self.link.put(0x1B2C, 0xFF, 0x18)?;
        self.link.sleep(1);
        let swing = if is_two { 0x2D } else { 0x36 };
        self.link.put(0x1BCC, 0xFF, swing)?;
        self.link.sleep(1);
        self.link.write(0x1B00, ORDERS[which])?;
        self.link.write(0x1B00, ORDERS[which] + 1)?;
        match self.link.until(0x2D9C, 0xFF, IS_DONE, PATIENCE) {
            // What it says then is not worth anything, but it says little.
            Err(crate::Failure::Silent) => {}
            result => result?,
        }
        self.link.put(direct, DIRECT, 2)?;
        self.choose(radio)?;
        self.link.put(0x1BD4, 1 << 21, 1)?;
        self.link.put(0x1BD4, 0x1F << 16, 0x12)?;
        self.link.put(0x1B9C, 0xF << 8, 3)?;
        let first = self.link.read(ANSWER)?;
        self.link.put(0x1B9C, 0xF << 8, 4)?;
        let second = self.link.read(ANSWER)?;
        // Four bits each one, with its sign. The last step is the one that they are measured from.
        let all = u64::from(second & 0xFF) << 32 | u64::from(first);
        for (at, offset) in offsets.iter_mut().take(STEPS - 1).enumerate() {
            let four = (all >> (4 * at)) as u8 & 0xF;
            *offset = i32::from((four << 4) as i8 >> 4);
        }
        Ok(())
    }

    fn correct_steps(
        &mut self,
        radio: u8,
        part: usize,
        steps: &[u32; STEPS],
        offsets: &[i32; STEPS],
    ) -> Result<(), L::Error> {
        const PLACES: [u32; BANDS] = [0x20, 0x20, 0x200, 0x280, 0x300];
        const WRITES: u32 = 0x10000;
        self.write_radio(radio, inside::TABLE_MORE, !0, WRITES)?;
        for (at, &step) in steps.iter().enumerate() {
            // What a step lacks is also lacking in those below.
            let after = steps[at..].iter().zip(&offsets[at..]);
            let halves = after
                .filter(|(step, _)| !is_full(**step))
                .map(|(_, one)| one);
            let place = PLACES[part] + at as u32;
            let told = corrected(step, halves.sum());
            self.write_radio(radio, inside::TABLE_AT, !0, place)?;
            self.write_radio(radio, inside::TABLE_LOW, 0x1FFF, told)?;
        }
        self.write_radio(radio, inside::TABLE_MORE, !0, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_corrected_by_halves() {
        assert_eq!(corrected(0x100, 0), 0x100);
        assert_eq!(corrected(0x100, 1), 0x1100);
        assert_eq!(corrected(0x100, -1), 0x10FF);
        assert_eq!(corrected(0x100, -4), 0xFE);
        // The one that already gives everything is left.
        assert_eq!(corrected(0xCE0, 3), 0xCE0);
    }
}
