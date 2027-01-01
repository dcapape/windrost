//! How what they give is corrected when they get warmer: first with the scale of what is sent, and what
//! does not fit, with the power.

use crate::air::speed;
use crate::chip::Chip;
use crate::link::Link;
use crate::radio::{RADIOS, SCALE, SCALE_PART};
use crate::tables::SCALES;
use crate::{Model, Result};

/// What does not fit in the scale, in the units of the power: at 802.11b, and at the rest in each radio.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Rests {
    old: i8,
    each: [i8; 2],
}

impl Rests {
    /// Of one with a single radio.
    pub fn new(old: i8, rest: i8) -> Self {
        Self {
            old,
            each: [rest; 2],
        }
    }

    pub fn of(&self, radio: u8, speed: u8) -> i16 {
        match speed {
            ..=speed::ELEVEN => self.old.into(),
            _ => self.each[usize::from(radio)].into(),
        }
    }
}

/// The largest scale with which a speed is still well understood.
fn most(said: u8) -> i16 {
    let order = match said {
        ..=speed::ELEVEN => return 32,
        speed::SIX..speed::FIFTY_FOUR => return 30,
        speed::FIFTY_FOUR => return 28,
        speed::FASTER..=speed::TWICE_LAST => (said - speed::FASTER) % 8,
        speed::FASTEST..=speed::FASTEST_TWICE_LAST => match (said - speed::FASTEST) % 10 {
            7 => return 26,
            8 => return 24,
            9 => return 22,
            order => order,
        },
        _ => return 24,
    };
    match order {
        0..=2 => 34,
        3 | 4 => 30,
        _ => 28,
    }
}

impl<L: Link> Chip<L> {
    /// `wanted` is how much more it has to give in that radio, in half decibels.
    pub(crate) fn correct_older(&mut self, radio: u8, wanted: i8) -> Result<(), L::Error> {
        let which = usize::from(radio);
        let most = most(self.watch.speed.unwrap_or(speed::ONE));
        let usual_old = match self.model {
            Model::Rtl8812a => 24,
            _ => 0,
        };
        let wanted = i16::from(wanted);
        let scale = self.watch.scale as i16 + wanted;
        let old = usual_old + wanted;
        let (rest, rest_old) = match scale {
            _ if scale > most => (scale - most, old - most),
            ..=0 => (scale, old.min(0)),
            _ => (0, 0),
        };
        let rests = &mut self.older.rests;
        rests.each[which] = rest as i8;
        if radio == 0 {
            rests.old = rest_old as i8;
        }
        let scale = SCALES[scale.clamp(0, most) as usize];
        self.link
            .put(SCALE + u16::from(radio) * RADIOS, SCALE_PART, scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_faster_the_less_it_can_be_scaled() {
        let all = [0x00, 0x04, 0x0A, 0x0B, 0x0C, 0x10, 0x13, 0x14, 0x1B];
        assert_eq!(all.map(most), [32, 30, 30, 28, 34, 30, 28, 34, 28]);
        let all = [0x2C, 0x30, 0x32, 0x33, 0x34, 0x35, 0x36, 0x3F];
        assert_eq!(all.map(most), [34, 30, 28, 26, 24, 22, 34, 22]);
        assert!((0..=255).all(|one| usize::from(most(one) as u16) < SCALES.len()));
    }
}
