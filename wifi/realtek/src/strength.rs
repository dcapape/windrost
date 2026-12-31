//! With how much power it sends each speed: what was measured of that chip, what its board gives by
//! itself, and what the country allows.

use crate::air::speed;
use crate::chip::Chip;
use crate::fuse::{Fuse, Measured};
use crate::link::Link;
use crate::tables::{Limits, PowerByRate, region, rtl8821c, rtl8822b};
use crate::{Model, Result};
use wifi::{Band, Channel};

/// The largest that there is, in half decibels.
pub(crate) const MOST: i16 = 0x3F;
/// The first and the last speed of each kind.
const KINDS: [(u8, u8); 4] = [
    (speed::ONE, speed::ELEVEN),
    (speed::SIX, speed::FIFTY_FOUR),
    (speed::FASTER, speed::FASTER_LAST),
    (speed::TWICE, speed::TWICE_LAST),
];

/// Which of the measurements is that of a channel.
fn group(channel: Channel) -> usize {
    match (channel.band, channel.number) {
        (Band::Two, 1..=2) => 0,
        (Band::Two, 3..=5) => 1,
        (Band::Two, 6..=8) => 2,
        (Band::Two, 9..=11) => 3,
        (Band::Two, _) => 4,
        (_, ..=42) => 0,
        (_, ..=50) => 1,
        (_, ..=58) => 2,
        (_, ..=64) => 3,
        (_, ..=106) => 4,
        (_, ..=114) => 5,
        (_, ..=122) => 6,
        (_, ..=130) => 7,
        (_, ..=138) => 8,
        (_, ..=144) => 9,
        (_, ..=155) => 10,
        (_, ..=161) => 11,
        _ => 12,
    }
}

/// What was measured of the power for a speed, in a channel.
fn measured(of: &Measured, speed: u8, channel: Channel) -> i16 {
    const OLD: usize = 0;
    const TWO: usize = 6;
    const TWO_MORE: usize = 11;
    const FIVE: usize = 18;
    const FIVE_MORE: usize = 32;
    let low = |byte: u8| i16::from((byte << 4) as i8 >> 4);
    let high = |byte: u8| i16::from(byte as i8 >> 4);
    let group = group(channel);
    let is_two = channel.band == Band::Two;
    let (base, more) = if is_two {
        (TWO, TWO_MORE)
    } else {
        (FIVE, FIVE_MORE)
    };
    if is_two && speed <= speed::ELEVEN {
        return of[OLD + group].into();
    }
    let base = i16::from(of[base + group]);
    match speed {
        ..speed::FASTER => base + low(of[more]),
        speed::FASTER..=speed::FASTER_LAST => base + high(of[more]),
        _ => base + high(of[more]) + low(of[more + 1]),
    }
}

/// The tables of a board.
fn tables(model: Model, board: u8) -> (&'static PowerByRate, &'static Limits) {
    match (model, board) {
        (Model::Rtl8821c, _) => (&rtl8821c::BY_RATE_0, &rtl8821c::LIMITS_0),
        (Model::Rtl8822b, 2) => (&rtl8822b::BY_RATE_2, &rtl8822b::LIMITS_2),
        (Model::Rtl8822b, 5) => (&rtl8822b::BY_RATE_5, &rtl8822b::LIMITS_5),
        (Model::Rtl8822b, _) => (&rtl8822b::BY_RATE_3, &rtl8822b::LIMITS_0),
    }
}

/// With how much power a radio sends a speed.
pub(crate) fn power(model: Model, fuse: &Fuse, radio: u8, speed: u8, channel: Channel) -> u8 {
    let (by_rate, limits) = tables(model, fuse.board);
    let is_of = |(first, last): &(u8, u8)| (*first..=*last).contains(&speed);
    let kind = KINDS.iter().position(is_of).unwrap_or(1);
    let last = usize::from(KINDS[kind].1);
    let band = usize::from(channel.band != Band::Two);
    let radio = usize::from(radio);
    // Everything is said from the last speed of each kind, which is the one that was measured.
    let by_rate = &by_rate[band];
    let own = i16::from(by_rate[radio][usize::from(speed)]) - i16::from(by_rate[radio][last]);
    let region = region(fuse.country, channel.band);
    let limit = limits.most(region, kind, channel).map(i16::from);
    let limit = limit.unwrap_or(MOST) - i16::from(by_rate[0][last]);
    let power = measured(&fuse.measured[radio], speed, channel) + own.min(limit);
    power.clamp(0, MOST) as u8
}

impl<L: Link> Chip<L> {
    pub(crate) fn power(&self, radio: u8, speed: u8, channel: Channel) -> u8 {
        power(self.model, &self.fuse, radio, speed, channel)
    }

    pub(crate) fn set_powers(&mut self, channel: Channel) -> Result<(), L::Error> {
        const POWERS: [u16; 2] = [0x1D00, 0x1D80];
        let last = match self.model {
            Model::Rtl8821c => speed::FASTER_LAST,
            Model::Rtl8822b => speed::TWICE_LAST,
        };
        for (radio, start) in (0..self.radios).zip(POWERS) {
            for first in (0..=last).step_by(4) {
                let four: [u8; 4] =
                    core::array::from_fn(|at| self.power(radio, first + at as u8, channel));
                self.link
                    .write(start + u16::from(first), u32::from_le_bytes(four))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Channel = Channel {
        band: Band::Two,
        number: 1,
    };
    const LAST: Channel = Channel {
        band: Band::Five,
        number: 165,
    };

    fn fuse(country: [u8; 2]) -> Fuse {
        let mut one = [0; 42];
        one[..6].fill(0x28);
        one[6..11].fill(0x26);
        // 802.11g, two less, and 802.11n, one more; and the second stream, one less.
        (one[11], one[12]) = (0x1E, 0x0F);
        one[18..32].fill(0x2A);
        Fuse {
            board: 3,
            country,
            measured: [one; 2],
            ..Fuse::EMPTY
        }
    }

    #[test]
    fn what_was_measured_is_read() {
        let one = fuse(*b"US").measured[0];
        assert_eq!(measured(&one, speed::ONE, ONE), 0x28);
        assert_eq!(measured(&one, speed::SIX, ONE), 0x24);
        assert_eq!(measured(&one, speed::FASTER, ONE), 0x27);
        assert_eq!(measured(&one, speed::TWICE, ONE), 0x26);
        assert_eq!(measured(&one, speed::SIX, LAST), 0x2A);
    }

    #[test]
    fn no_country_is_exceeded() {
        for model in [Model::Rtl8821c, Model::Rtl8822b] {
            for country in [*b"US", *b"ES", *b"JP", *b"??"] {
                let mut fuse = fuse(country);
                fuse.board = if model == Model::Rtl8821c { 0 } else { 3 };
                let (by_rate, limits) = tables(model, fuse.board);
                for channel in wifi_card::air::channels(true) {
                    let band = usize::from(channel.band != Band::Two);
                    for (kind, (first, last)) in KINDS.into_iter().enumerate() {
                        if (channel.band != Band::Two && kind == 0)
                            || (model == Model::Rtl8821c && kind == 3)
                        {
                            continue;
                        }
                        let own = region(country, channel.band);
                        let limit = limits.most(own, kind, channel).unwrap();
                        let base = i16::from(by_rate[band][0][usize::from(last)]);
                        for speed in first..=last {
                            let from = measured(&fuse.measured[0], speed, channel);
                            let power = i16::from(power(model, &fuse, 0, speed, channel));
                            let most = (from + i16::from(limit) - base).clamp(0, MOST);
                            assert!(power <= most, "{country:?} {channel:?} {speed}");
                        }
                    }
                }
            }
        }
    }
}
