//! The converters between numbers and waves of the RTL8822C: with nothing to say or to hear, each one
//! has to be at zero, and what is missing is measured and taken away.

use super::BASES;
use crate::Result;
use crate::chip::Chip;
use crate::link::Link;
use alloc::vec::Vec;

/// What is read of each radio.
const READ: [u16; 2] = [0x2800, 0x4500];
/// Below this it is taken for zero.
const LITTLE: u32 = 5;
const TRIES: u32 = 10;
const TEN_BITS: u32 = 0x3FF;

impl<L: Link> Chip<L> {
    pub(super) fn adjust_converters(&mut self) -> Result<(), L::Error> {
        const KEPT: [u16; 16] = [
            0x180C, 0x1810, 0x410C, 0x4110, 0x1C3C, 0x1C24, 0x1D70, 0x9B4, 0x1A00, 0x1A14, 0x1D58,
            0x1C38, 0x1E24, 0x1E28, 0x1860, 0x4160,
        ];
        const FILTER: u8 = 0x8F;
        let mut kept = [0; KEPT.len()];
        for (kept, at) in kept.iter_mut().zip(KEPT) {
            *kept = self.link.read(at)?;
        }
        let filters = [self.read_radio(0, FILTER)?, self.read_radio(1, FILTER)?];

        for (register, mask, value) in [
            (0x1D58, 0xFF8, 0x1FF),
            (0x1A00, 0b11, 2),
            (0x1A14, 0b11 << 8, 3),
        ] {
            self.link.put(register, mask, value)?;
        }
        self.link.write(0x1D70, 0x7E7E_7E7E)?;
        self.put_in_both(0x0C, 0b11, 0)?;
        for radio in [0x8, 0xA] {
            self.link.write(0x1B00, radio)?;
            self.link.write_byte(0x1BCC, 0x3F)?;
        }
        self.link.put(0x1E24, 1 << 31, 0)?;
        self.link.put(0x1E28, 0xF, 3)?;

        for (radio, base) in BASES.into_iter().enumerate() {
            let hears = self.adjust_hearing(radio)?;
            for _ in 0..TRIES {
                self.measure_speaking(radio, hears[2])?;
                let missing = self.what_is_missing(radio)?;
                if self.adjust_speaking(radio, hears, missing)? {
                    break;
                }
            }
            self.link.write(base + 0x68, 0)?;
            self.link.write(base + 0x10, 0x02D5_08C4)?;
            self.link.put(base + 0xBC, 1, 0)?;
            self.link.put(base + 0x30, 1 << 30, 1)?;
        }

        self.link.write(0x1B00, 0x8)?;
        self.link.put(0x4130, 1 << 30, 1)?;
        self.link.write_byte(0x1BCC, 0)?;
        self.link.write(0x1B00, 0xA)?;
        self.link.write_byte(0x1BCC, 0)?;
        for (at, value) in KEPT.into_iter().zip(kept) {
            self.link.write(at, value)?;
        }
        for (radio, value) in (0..).zip(filters) {
            self.write_radio(radio, FILTER, !0, value)?;
        }
        Ok(())
    }

    /// The two halves of what is heard now, with their sign.
    fn sample(&mut self) -> Result<[i32; 2], L::Error> {
        let both = self.link.read(0x2DBC)?;
        let signed = |ten: u32| ((ten & TEN_BITS) << 22) as i32 >> 22;
        Ok([signed(both >> 12), signed(both)])
    }

    /// What is heard when there is nothing, once it stops moving.
    fn hear_nothing(&mut self) -> Result<[i32; 2], L::Error> {
        const COUNT: usize = 100;
        const MOST: u32 = 10_000;
        const FARTHEST: u32 = 100;
        const CLOSE: i32 = 5;
        const AGAIN: u32 = 100;
        /// The lowest and the highest ones do not count.
        const SIDE: usize = 10;
        let mut halves = [Vec::with_capacity(COUNT), Vec::with_capacity(COUNT)];
        for _ in 0..MOST {
            let sample = self.sample()?;
            if sample.iter().all(|one| one.unsigned_abs() <= FARTHEST) {
                halves[0].push(sample[0]);
                halves[1].push(sample[1]);
            }
            if halves[0].len() == COUNT {
                break;
            }
        }
        for half in &mut halves {
            half.resize(COUNT, 0);
        }
        for _ in 0..=AGAIN {
            for half in &mut halves {
                half.sort_unstable();
            }
            if halves.iter().all(|half| half[COUNT - 1] - half[0] <= CLOSE) {
                break;
            }
            for at in [0, COUNT - 1] {
                let sample = self.sample()?;
                (halves[0][at], halves[1][at]) = (sample[0], sample[1]);
            }
        }
        Ok(halves.map(|half| {
            let middle = &half[SIDE..COUNT - SIDE];
            middle.iter().sum::<i32>() / middle.len() as i32
        }))
    }

    /// Returns what is taken away from each half, and the two together.
    fn adjust_hearing(&mut self, radio: usize) -> Result<[u32; 3], L::Error> {
        const WAYS: [u32; 2] = [0xA_0000, 0x8_0000];
        let (base, way) = (BASES[radio], WAYS[radio]);
        let mut taken = [0; 2];
        let mut together = 0;
        self.link.put(base + 0x30, 1 << 30, 0)?;
        if radio == 1 {
            self.link.write(base + 0x30, 0x30DB_8041)?;
        }
        self.link.write(base + 0x60, 0xF004_0FF0)?;
        self.link.write(base + 0x0C, 0xDFF0_0220)?;
        self.link.write(base + 0x10, 0x02DD_08C4)?;
        self.link.write(base + 0x0C, 0x1000_0260)?;
        for radio in 0..2 {
            self.write_radio(radio, 0, !0, 0x10000)?;
        }
        for _ in 0..TRIES {
            self.link.write(0x1C3C, way + 0x8003)?;
            self.link.write(0x1C24, 0x0001_0002)?;
            let heard = self.hear_nothing()?;
            let less = heard.map(|half| -half as u32 & TEN_BITS);
            for (taken, less) in taken.iter_mut().zip(less) {
                if less != 0 {
                    *taken = less;
                }
            }
            together = less[1] << 10 | less[0];
            self.link.write(base + 0x68, together)?;
            self.link.write(0x1C3C, way + 0x8103)?;
            let heard = self.hear_nothing()?;
            if heard.iter().all(|half| half.unsigned_abs() < LITTLE) {
                break;
            }
        }
        self.link.write(0x1C3C, 0x3)?;
        self.link.write(base + 0x0C, 0x1000_0260)?;
        self.link.write(base + 0x10, 0x02D5_08C4)?;
        self.write_radio(radio as u8, 0x8F, 1 << 13, 1)?;
        Ok([taken[0], taken[1], together])
    }

    /// Turns on the part that measures the converters of what is sent, and waits for it.
    fn run_measure(&mut self, base: u16) -> Result<(), L::Error> {
        self.link.write(base + 0xB0, 0x0A11_FB89)?;
        self.link.write(base + 0xCC, 0x0A11_FB89)?;
        self.link.sleep(1);
        self.link.write(base + 0xB8, 0x6200_0000)?;
        self.link.write(base + 0xD4, 0x6200_0000)?;
        self.link.sleep(20);
        Ok(())
    }

    fn measure_speaking(&mut self, radio: usize, hears: u32) -> Result<(), L::Error> {
        const ALL: u32 = 0x7F_FF80;
        let (base, read) = (BASES[radio], READ[radio]);
        self.link.write(base + 0x68, hears)?;
        self.link.write(base + 0x0C, 0xDFF0_0220)?;
        if radio == 0 {
            self.link.write(base + 0x60, 0xF004_0FF0)?;
            self.link.write(0x1C38, !0)?;
        }
        for (at, value) in [
            (base + 0x10, 0x02D5_08C5),
            (0x9B4, 0xDB66_DB00),
            (base + 0xB0, 0x0A11_FB88),
            (base + 0xBC, 0x0008_FF81),
            (base + 0xC0, 0x0003_D208),
            (base + 0xCC, 0x0A11_FB88),
            (base + 0xD8, 0x0008_FF81),
            (base + 0xDC, 0x0003_D208),
            (base + 0xB8, 0x6000_0000),
        ] {
            self.link.write(at, value)?;
        }
        self.link.sleep(2);
        self.link.write(base + 0xBC, 0x000A_FF8D)?;
        self.link.sleep(2);
        self.run_measure(base)?;
        // If it does not get there it goes on with what there is.
        let _ =
            self.becomes(read + 0x08, ALL, 0xFFFF)? && self.becomes(read + 0x34, ALL, 0xFFFF)?;
        self.link.write(base + 0xB8, 0x0200_0000)?;
        self.link.sleep(1);
        self.link.write(base + 0xBC, 0x0008_FF87)?;
        self.link.write(0x9B4, 0xDB6D_B600)?;
        self.link.write(base + 0x10, 0x02D5_08C5)?;
        self.link.write(base + 0xBC, 0x0008_FF87)?;
        self.link.write(base + 0x60, 0xF000_0000)
    }

    /// How far what is sent is from zero, in the units of what corrects it.
    fn what_is_missing(&mut self, radio: usize) -> Result<[u32; 2], L::Error> {
        let base = BASES[radio];
        for (at, mask, value) in [
            (0xBC, 0xF000_0000, 0),
            (0xC0, 0xF, 8),
            (0xD8, 0xF000_0000, 0),
            (0xDC, 0xF, 8),
        ] {
            self.link.put(base + at, mask, value)?;
        }
        self.link.write(0x1B00, 0x8)?;
        self.link.write_byte(0x1BCC, 0x3F)?;
        self.link.write(base + 0x0C, 0xDFF0_0220)?;
        self.link.write(base + 0x10, 0x02D5_08C5)?;
        self.link.write(0x1C3C, 0x0008_8103)?;
        let heard = self.hear_nothing()?;
        Ok(heard.map(correction))
    }

    /// Whether, with that, it is already at zero.
    fn adjust_speaking(
        &mut self,
        radio: usize,
        hears: [u32; 3],
        missing: [u32; 2],
    ) -> Result<bool, L::Error> {
        const ALL: u32 = 0x07F8_0000;
        /// It is measured a little away from zero, so that it does not cross it.
        const AWAY: u32 = 0x10;
        let (base, read) = (BASES[radio], READ[radio]);
        self.link.write(base + 0x0C, 0xDFF0_0220)?;
        self.link.write(base + 0x10, 0x02D5_08C5)?;
        self.link.write(0x9B4, 0xDB66_DB00)?;
        let halves = [(0xB0, 0xC008_FF81), (0xCC, 0xE008_FF81)];
        for ((at, value), missing) in halves.into_iter().zip(missing) {
            self.link.write(base + at, 0x0A11_FB88)?;
            self.link.write(base + at + 0x0C, value)?;
            self.link.write(base + at + 0x10, 0x0003_D208)?;
            self.link
                .put(base + at + 0x0C, 0xF000_0000, missing & 0xF)?;
            self.link.put(base + at + 0x10, 0xF, missing >> 4 & 0xF)?;
        }
        self.link.write(base + 0xB8, 0x6000_0000)?;
        self.link.sleep(2);
        self.link.put(base + 0xBC, 0xE, 6)?;
        self.link.sleep(2);
        self.run_measure(base)?;
        let [first, second] = missing;
        let _ = self.becomes(read + 0x24, ALL, first)? && self.becomes(read + 0x50, ALL, second)?;
        self.link.write(base + 0xB8, 0x0200_0000)?;
        self.link.sleep(1);
        self.link.put(base + 0xBC, 0xE, 3)?;
        self.link.write(0x9B4, 0xDB6D_B600)?;
        let away = |hears: u32| (hears + AWAY) & TEN_BITS;
        let together = away(hears[1]) << 10 | away(hears[0]);
        self.link.write(base + 0x68, together)?;
        self.link.write(base + 0x10, 0x02D5_08C5)?;
        self.link.write(base + 0x60, 0xF000_0000)?;
        let heard = self.hear_nothing()?;
        let is_little = |half: &i32| half.abs_diff(AWAY as i32) < LITTLE;
        Ok(heard.iter().all(is_little))
    }
}

/// What has to be written so that something that is heard at so much is at zero: 0x80 is nothing.
fn correction(heard: i32) -> u32 {
    let steps = heard.unsigned_abs() * 2 * 6 / 5;
    let value = match heard {
        ..=0 => 0x80 + steps,
        _ => 0x7F_u32.saturating_sub(steps),
    };
    value.min(0xFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_heard_is_taken_away() {
        assert_eq!([-10, 0, 10].map(correction), [0x98, 0x80, 0x67]);
        // And it always fits.
        assert_eq!([-500, 500].map(correction), [0xFF, 0]);
    }
}
