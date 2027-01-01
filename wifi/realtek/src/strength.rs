//! With how much power it sends each speed: what was measured of that chip, what its board gives by
//! itself, and what the country allows.

use crate::air::speed;
use crate::chip::Chip;
use crate::fuse::{Fuse, Measured};
use crate::link::Link;
use crate::radio::middle;
use crate::tables::{
    Limits, PowerByRate, region, rtl8723d, rtl8812a, rtl8814a, rtl8821a, rtl8821c, rtl8822b,
    rtl8822c,
};
use crate::{Model, Result};
use wifi::{Band, Channel};
use wifi_card::wide::{Place, Width};

/// The first and the last speed of each kind.
const KINDS: [(u8, u8); 6] = [
    (speed::ONE, speed::ELEVEN),
    (speed::SIX, speed::FIFTY_FOUR),
    (speed::FASTER, speed::FASTER_LAST),
    (speed::TWICE, speed::TWICE_LAST),
    (speed::FASTEST, speed::FASTEST_LAST),
    (speed::FASTEST_TWICE, speed::FASTEST_TWICE_LAST),
];

/// The speed of each kind from which the others are said, which is the one that was measured.
fn reference(kind: usize) -> u8 {
    let (first, last) = KINDS[kind];
    match first {
        // The last two of 802.11ac are more than there were before.
        speed::FASTEST.. => last - 2,
        _ => last,
    }
}

/// What the board gives by itself to a speed.
fn given(by_rate: &PowerByRate, band: usize, radio: usize, speed: u8) -> i16 {
    // Where there are four, all of them are given the same.
    let radio = radio & 1;
    match speed.checked_sub(speed::FASTEST) {
        Some(at) => by_rate.fast[radio][usize::from(at)].into(),
        None => by_rate.speeds[band][radio][usize::from(speed)].into(),
    }
}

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

/// What was measured of the power for a speed, in a channel. What each one adds is in half decibels, and
/// the rest, in as many parts of them as `fine` says.
fn measured(of: &Measured, speed: u8, place: Place, fine: i16) -> i16 {
    const OLD: usize = 0;
    const TWO: usize = 6;
    const TWO_MORE: usize = 11;
    const FIVE: usize = 18;
    const FIVE_MORE: usize = 32;
    const WIDEST_MORE: usize = 38;
    let channel = middle(place);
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
    let at = base + group;
    let base = i16::from(of[at]);
    let is_twice = matches!(speed, speed::TWICE..=speed::TWICE_LAST | speed::FASTEST_TWICE..);
    let more = match (speed, place.width) {
        (..speed::FASTER, _) => low(of[more]),
        (_, Width::Twenty) if is_twice => high(of[more]) + low(of[more + 1]),
        (_, Width::Twenty) => high(of[more]),
        // What was measured is what is sent with 40 MHz.
        (_, Width::Forty) if is_twice => high(of[more + 1]),
        (_, Width::Forty) => 0,
        (_, Width::Eighty) => {
            let own = high(of[WIDEST_MORE]);
            let own = own
                + if is_twice {
                    high(of[WIDEST_MORE + 1])
                } else {
                    0
                };
            return (base + i16::from(of[at + 1])) / 2 + own * fine;
        }
    };
    base + more * fine
}

/// The tables of a board.
fn tables(model: Model, board: u8) -> (&'static PowerByRate, &'static Limits) {
    match (model, board) {
        (Model::Rtl8821c, _) => (&rtl8821c::BY_RATE_0, &rtl8821c::LIMITS_0),
        (Model::Rtl8822b, 2) => (&rtl8822b::BY_RATE_2, &rtl8822b::LIMITS_2),
        (Model::Rtl8822b, 5) => (&rtl8822b::BY_RATE_5, &rtl8822b::LIMITS_5),
        (Model::Rtl8822b, _) => (&rtl8822b::BY_RATE_3, &rtl8822b::LIMITS_0),
        (Model::Rtl8822c, 5) => (&rtl8822c::BY_RATE_0, &rtl8822c::LIMITS_5),
        (Model::Rtl8822c, _) => (&rtl8822c::BY_RATE_0, &rtl8822c::LIMITS_0),
        (Model::Rtl8812a, 3) => (&rtl8812a::BY_RATE_3, &rtl8812a::LIMITS_0),
        (Model::Rtl8812a, _) => (&rtl8812a::BY_RATE_0, &rtl8812a::LIMITS_0),
        (Model::Rtl8723d, _) => (&rtl8723d::BY_RATE_0, &rtl8723d::LIMITS_0),
        (Model::Rtl8814a, 0) => (&rtl8814a::BY_RATE_0, &rtl8814a::LIMITS_0),
        (Model::Rtl8814a, _) => (&rtl8814a::BY_RATE_1, &rtl8814a::LIMITS_1),
        (Model::Rtl8821a, _) => (&rtl8821a::BY_RATE_0, &rtl8821a::LIMITS_0),
    }
}

/// Those that do not go through the curve of the RTL8822C, which are the slowest ones of each kind, have
/// to go three decibels lower.
fn without_curve(model: Model, speed: u8) -> i16 {
    const LESS: i16 = -12;
    const SLOW: [u8; 10] = [
        speed::SIX,
        speed::SIX + 1,
        speed::FASTER,
        speed::FASTER + 1,
        speed::TWICE,
        speed::TWICE + 1,
        speed::FASTEST,
        speed::FASTEST + 1,
        speed::FASTEST_TWICE,
        speed::FASTEST_TWICE + 1,
    ];
    match model == Model::Rtl8822c && SLOW.contains(&speed) {
        true => LESS,
        false => 0,
    }
}

/// With how much power a radio sends a speed.
pub(crate) fn power(model: Model, fuse: &Fuse, radio: u8, speed: u8, place: Place) -> u8 {
    let (by_rate, limits) = tables(model, fuse.board);
    let is_of = |(first, last): &(u8, u8)| (*first..=*last).contains(&speed);
    let kind = KINDS.iter().position(is_of).unwrap_or(1);
    let reference = reference(kind);
    let band = usize::from(place.channel.band != Band::Two);
    let radio = usize::from(radio);
    let traits = model.traits();
    let own = given(by_rate, band, radio, speed) - given(by_rate, band, radio, reference);
    let region = region(fuse.country, place.channel.band);
    let limit = limits.most(region, kind, place).map(i16::from);
    let limit = limit.unwrap_or(traits.most) - given(by_rate, band, 0, reference);
    let from = measured(&fuse.measured[radio], speed, place, traits.fine);
    let power = from + own.min(limit) + without_curve(model, speed);
    power.clamp(0, traits.most) as u8
}

impl<L: Link> Chip<L> {
    pub(crate) fn power(&self, radio: u8, speed: u8, place: Place) -> u8 {
        let power = power(self.model, &self.fuse, radio, speed, place);
        if self.model.has_small_processor() {
            // What does not fit in the scale of the radio, if it has got warmer.
            let whole = i16::from(power) + self.older.rests.of(radio, speed);
            return whole.clamp(0, self.model.traits().most) as u8;
        }
        power
    }

    pub(crate) fn set_powers(&mut self, place: Place) -> Result<(), L::Error> {
        const POWERS: [u16; 2] = [0x1D00, 0x1D80];
        let last = match self.model {
            Model::Rtl8821c => [speed::FASTER_LAST, speed::FASTEST_LAST],
            Model::Rtl8822b => [speed::TWICE_LAST, speed::FASTEST_TWICE_LAST],
            Model::Rtl8822c => return self.set_powers_8822c(place),
            Model::Rtl8723d => return self.set_powers_8723d(place),
            Model::Rtl8812a | Model::Rtl8821a => return self.set_older_powers(place),
            Model::Rtl8814a => return self.set_powers_8814a(place),
        };
        for (radio, start) in (0..self.radios).zip(POWERS) {
            let [last, fastest_last] = last;
            let fastest = (speed::FASTEST..=fastest_last).step_by(4);
            for first in (0..=last).step_by(4).chain(fastest) {
                let four: [u8; 4] =
                    core::array::from_fn(|at| self.power(radio, first + at as u8, place));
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

    const ONE: Place = Place {
        channel: Channel {
            band: Band::Two,
            number: 1,
        },
        width: Width::Twenty,
    };
    const LAST: Place = Place {
        channel: Channel {
            band: Band::Five,
            number: 165,
        },
        width: Width::Twenty,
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
            measured: [one; 4],
            ..Fuse::EMPTY
        }
    }

    #[test]
    fn what_was_measured_is_read() {
        let one = fuse(*b"US").measured[0];
        assert_eq!(measured(&one, speed::ONE, ONE, 1), 0x28);
        assert_eq!(measured(&one, speed::SIX, ONE, 1), 0x24);
        assert_eq!(measured(&one, speed::SIX, ONE, 2), 0x22);
        assert_eq!(measured(&one, speed::FASTER, ONE, 1), 0x27);
        assert_eq!(measured(&one, speed::TWICE, ONE, 1), 0x26);
        assert_eq!(measured(&one, speed::SIX, LAST, 1), 0x2A);
    }

    #[test]
    fn a_wider_one_has_its_own_measurements() {
        let mut one = [0; 42];
        // Those of the groups of channels 36 to 42, and to 48.
        (one[18], one[19]) = (0x20, 0x26);
        // One stream, 20 MHz: one more. Two, 20 MHz: two less; and 40, three more.
        (one[32], one[33]) = (0x10, 0x3E);
        // 80 MHz: two less, and the second stream one more.
        (one[38], one[39]) = (0xE0, 0x10);
        let of = |speed, width| {
            let channel = Channel {
                band: Band::Five,
                number: 36,
            };
            measured(&one, speed, Place { channel, width }, 2)
        };
        let all = |width| {
            let speeds = [speed::SIX, speed::FASTER, speed::TWICE, speed::FASTEST];
            speeds.map(|speed| of(speed, width))
        };
        assert_eq!(all(Width::Twenty), [0x20, 0x22, 0x1E, 0x22]);
        assert_eq!(all(Width::Forty), [0x20, 0x20, 0x26, 0x20]);
        assert_eq!(all(Width::Eighty), [0x20, 0x1F, 0x21, 0x1F]);
        assert_eq!(of(speed::FASTEST_TWICE_LAST, Width::Eighty), 0x21);
    }

    #[test]
    fn no_country_is_exceeded() {
        for model in [
            Model::Rtl8821c,
            Model::Rtl8822b,
            Model::Rtl8822c,
            Model::Rtl8812a,
            Model::Rtl8821a,
            Model::Rtl8723d,
            Model::Rtl8814a,
        ] {
            let has_one = matches!(model, Model::Rtl8821c | Model::Rtl8821a | Model::Rtl8723d);
            let traits = model.traits();
            for country in [*b"US", *b"ES", *b"JP", *b"??"] {
                let mut fuse = fuse(country);
                fuse.board = match model {
                    _ if has_one => 0,
                    Model::Rtl8814a => 1,
                    _ => 3,
                };
                let (by_rate, limits) = tables(model, fuse.board);
                for place in places() {
                    let is_two = place.channel.band == Band::Two;
                    if !is_two && !model.has_five() {
                        continue;
                    }
                    for (kind, (first, last)) in KINDS.into_iter().enumerate() {
                        let has_kind = if is_two { kind < 4 } else { kind > 0 };
                        if !has_kind || has_one && matches!(kind, 3 | 5) {
                            continue;
                        }
                        let own = region(country, place.channel.band);
                        let limit = limits.most(own, kind, place).unwrap();
                        let base = given(by_rate, usize::from(!is_two), 0, reference(kind));
                        for speed in first..=last {
                            let from = measured(&fuse.measured[0], speed, place, traits.fine);
                            let power = i16::from(power(model, &fuse, 0, speed, place));
                            let most = (from + i16::from(limit) - base).clamp(0, traits.most);
                            assert!(power <= most, "{country:?} {place:?} {speed}");
                        }
                    }
                }
            }
        }
    }

    /// All the channels, with each width that they can have.
    fn places() -> impl Iterator<Item = Place> {
        let all = wifi_card::air::channels(true).flat_map(|channel| {
            let widths = [Width::Twenty, Width::Forty, Width::Eighty];
            widths.map(|width| Place { channel, width })
        });
        all.into_iter().filter(|place| {
            let is_wide = place.width > Width::Twenty;
            !is_wide || (36..=161).contains(&place.channel.number)
        })
    }
}
