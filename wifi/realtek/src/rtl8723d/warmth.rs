//! How what the RTL8723D gives is corrected when it gets warmer or colder: with the scales of what it
//! sends, which keep what was found when it was measured, and what does not fit, with the power. Its
//! crystal is also corrected.

use super::measure::{scaled, signed};
use crate::Result;
use crate::air::speed;
use crate::chip::Chip;
use crate::link::Link;
use crate::older::Rests;
use crate::tables::rtl8723d::{CRYSTAL, OLD_SCALES, SCALES};

/// The scale that it has when it is neither warm nor cold.
const USUAL: i16 = 28;
const MOST_OLD: i16 = 40;

/// The largest scale with which a speed is still well understood.
fn most(said: u8) -> i16 {
    match said {
        speed::SIX..speed::FIFTY_FOUR => 36,
        speed::FIFTY_FOUR => 34,
        speed::FASTER..=speed::FASTER_LAST => match said - speed::FASTER {
            0..=2 => 38,
            3 | 4 => 36,
            _ => 34,
        },
        _ => 30,
    }
}

/// The scale, up to the last one that can be used, and what is left over.
fn split(wanted: i16, most: i16) -> (usize, i8) {
    let scale = wanted.clamp(0, most);
    (scale as usize, (wanted - scale) as i8)
}

impl<L: Link> Chip<L> {
    /// `wanted` is how much more it has to give, in half decibels. The powers have to be written after.
    pub(crate) fn correct_8723d(&mut self, wanted: i8) -> Result<(), L::Error> {
        let wanted = USUAL + i16::from(wanted);
        let (scale, rest) = split(wanted, most(self.watch.speed.unwrap_or(speed::ONE)));
        let (old_scale, old_rest) = split(wanted, MOST_OLD);
        self.older.rests = Rests::new(old_rest, rest);
        let found = self.older.found;
        self.scale_first(SCALES[scale], found.map(|both| both[0]))?;
        self.scale_second(SCALES[scale], found.map(|both| both[1]))?;
        self.link.put(0xAB4, 0x7FF, OLD_SCALES[old_scale])
    }

    fn scale_first(&mut self, scale: u32, found: Option<[u32; 2]>) -> Result<(), L::Error> {
        const RESTS: u32 = 1 << 31 | 1 << 29 | 1 << 28;
        let (own, high, rests) = match found {
            None => (scale, 0, 0),
            Some([x, y]) => {
                let strength = scale >> 22;
                let (_, of_strength) = scaled(x as i32, strength);
                let (a, of_a) = scaled(signed(x), strength);
                let (c, of_c) = scaled(signed(y), strength);
                (
                    strength << 22 | (c & 0x3F) << 16 | a & 0x3FF,
                    c >> 6 & 0xF,
                    of_a << 31 | of_c << 29 | of_strength << 28,
                )
            }
        };
        self.link.write(0xC80, own)?;
        self.link.put(0xC94, 0xF << 28, high)?;
        self.link.change(0xC4C, RESTS, rests)
    }

    fn scale_second(&mut self, scale: u32, found: Option<[u32; 2]>) -> Result<(), L::Error> {
        const FIRST: u16 = 0xCD0;
        const SECOND: u16 = 0xCD4;
        const NUMBER: u32 = 0x3FF << 1;
        const MORE: u32 = 0x3F << 13;
        const STRENGTH: u32 = 0x3FF << 13;
        const REST: u32 = 1 << 0;
        const REST_OF_STRENGTH: u32 = 1 << 12;
        let strength = scale >> 22;
        let (a, c, rests) = match found {
            None => {
                self.link.put(FIRST, MORE, scale >> 10)?;
                (scale & 0x3FF, scale >> 16 & 0x3F, [0; 3])
            }
            Some([x, y]) => {
                let (_, of_strength) = scaled(x as i32, strength);
                let (a, of_a) = scaled(signed(x), strength);
                let (c, of_c) = scaled(signed(y), strength);
                (a, c, [of_a, of_c, of_strength])
            }
        };
        self.link.put(SECOND, STRENGTH, strength)?;
        self.link.put(SECOND, NUMBER, c)?;
        self.link.put(FIRST, NUMBER, a)?;
        self.link.put(SECOND, REST_OF_STRENGTH, rests[2])?;
        self.link.put(FIRST, REST, rests[0])?;
        self.link.put(SECOND, REST, rests[1])
    }

    /// Its crystal goes faster when it is warm.
    pub(crate) fn follow_crystal(&mut self, usual: u8, now: u8) -> Result<(), L::Error> {
        let row = usize::from(now.saturating_sub(usual)).min(CRYSTAL.len() - 1);
        self.set_crystal(self.fuse.crystal.saturating_sub(CRYSTAL[row]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_does_not_fit_is_left_for_the_power() {
        assert_eq!(split(28, 30), (28, 0));
        assert_eq!(split(39, 34), (34, 5));
        assert_eq!(split(-2, 34), (0, -2));
        let all = [0x00, 0x04, 0x0A, 0x0B, 0x0C, 0x0F, 0x11, 0x13, 0xFF];
        assert_eq!(all.map(most), [30, 36, 36, 34, 38, 36, 34, 34, 30]);
        assert!((0..=255).all(|one| (most(one) as usize) < SCALES.len()));
        assert!((MOST_OLD as usize) < OLD_SCALES.len());
    }
}
