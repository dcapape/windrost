//! What the radio of the RTL8822B has of its own. It has two, which can be used at once.

use crate::chip::Chip;
use crate::link::Link;
use crate::radio::{RADIOS, inside, middle, piece};
use crate::{Model, Result};
use wifi::{Band, Channel};
use wifi_card::wide::{Place, Width};

/// The amplifiers of a board: outside the chip, inside it, or inside with another switch.
#[derive(Clone, Copy, PartialEq)]
enum Amplifiers {
    Outside,
    Inside,
    InsideWithSwitch,
}

impl<L: Link> Chip<L> {
    fn has_both(&self) -> bool {
        self.radios == 2
    }

    /// Which radios are used, as bits.
    fn both(&self) -> u32 {
        if self.has_both() { 0b11 } else { 0b01 }
    }

    /// Writes the same for the two radios.
    fn put_twice(&mut self, register: u16, mask: u32, value: u32) -> Result<(), L::Error> {
        self.link.put(register, mask, value)?;
        self.link.put(register + RADIOS, mask, value)
    }

    /// Says with which radios it sends and with which ones it receives.
    pub(crate) fn join_radios(&mut self) -> Result<(), L::Error> {
        const IS_USED: u32 = 0x3231;
        const IS_NOT: u32 = 0x1111;
        let (radios, has_both) = (self.both(), self.has_both());
        self.link.put(0xC08, 0xFFFF, IS_USED)?;
        let second = if has_both { IS_USED } else { IS_NOT };
        self.link.put(0xE08, 0xFFFF, second)?;

        self.link.put(0x93C, 0b11 << 18, 3)?;
        self.link.put(0x80C, 0b11 << 28, 1)?;
        self.link.put(0x80C, 1 << 30, 1)?;
        // What is of 802.11b always goes with the first one.
        self.link.put(0x93C, 0xFFF0_0000, 0x001)?;
        self.link.put(0xA04, 0xF000_0000, 8)?;
        let streams = if has_both { 0x43 } else { 0x01 };
        self.link.put(0x940, 0xFFF0, streams)?;
        self.link.put(0x80C, 0xFF, radios << 4 | radios)?;

        self.link.put(0xA2C, 1 << 22, 0)?;
        self.link.put(0xA2C, 1 << 18, 0)?;
        self.link.put(0xA04, 0x0F00_0000, 0)?;
        self.link.put(0x808, 0xFF, radios << 4 | radios)?;
        for (register, bit) in [(0x1904, 16), (0x800, 28), (0x850, 23)] {
            self.link.put(register, 1 << bit, has_both.into())?;
        }

        // Until the radio wakes up it does not keep what it is told.
        const TRIES: u32 = 100;
        const WRITES: u32 = 0x8_0000;
        for _ in 0..TRIES {
            self.write_radio(0, inside::TABLE, !0, WRITES)?;
            self.write_radio(0, inside::TABLE_AT, !0, 1)?;
            self.link.pause(2)?;
            if self.read_radio(0, inside::TABLE_AT)? == 1 {
                break;
            }
        }
        for (at, value) in [
            (inside::TABLE, WRITES),
            (inside::TABLE_AT, 1),
            (inside::TABLE_HIGH, 0x34),
            (inside::TABLE_LOW, 0x4080C),
            (inside::TABLE, 0),
            (inside::TABLE, 0),
        ] {
            self.write_radio(0, at, !0, value)?;
        }

        let first = Channel {
            band: Band::Two,
            number: 1,
        };
        self.shake_gain()?;
        self.set_thresholds(Place::narrow(first))?;
        self.connect_amplifiers(first)
    }

    /// Moves the gain and puts it back, so that the radios take note of the rest.
    fn shake_gain(&mut self) -> Result<(), L::Error> {
        let gain = self.link.get(0xC50, 0x7F)?;
        self.put_twice(0xC50, 0x7F, gain.wrapping_sub(2))?;
        self.put_twice(0xC50, 0x7F, gain)?;
        let radios = self.both();
        self.link.put(0x808, 0xFF, 0)?;
        self.link.put(0x808, 0xFF, radios << 4 | radios)
    }

    /// The pins with which the amplifiers are moved.
    pub(crate) fn prepare_amplifiers(&mut self) -> Result<(), L::Error> {
        self.link.put(0x64, 0b11 << 28, 3)?;
        self.link.put(0x4C, 0b11 << 25, 0)?;
        self.link.put(0x40, 1 << 2, 1)?;
        self.link.put(0x1990, 0x3F, 0x30)?;
        self.link.put(0x1990, 0b11 << 10, 3)?;
        self.link.put(0x974, 0x3F, 0x3F)?;
        self.link.put(0x974, 0b11 << 10, 3)
    }

    /// How it knows that nobody else is speaking.
    pub(crate) fn prepare_silence(&mut self) -> Result<(), L::Error> {
        const NEVER: u8 = 0x7F;
        self.set_silence([NEVER; 2])?;
        self.link.change(0x520, 1 << 15, 0)?;
        self.link.change(0x524, 0, 1 << 11)?;
        self.link.put(0x944, 0b11 << 28, 1)?;
        self.link.put(0x8A0, 0b11, 0)?;
        self.link.change(0x8DC, 0, 1 << 5)
    }

    /// From how much up it is that somebody speaks, and from how much down, that they no longer do.
    pub(crate) fn set_silence(&mut self, [up, down]: [u8; 2]) -> Result<(), L::Error> {
        if self.model == Model::Rtl8822c {
            const ZERO: u32 = 0x80;
            self.link.put(0x84C, 0xFF << 16, ZERO + u32::from(up))?;
            return self.link.put(0x84C, 0xFF << 24, ZERO + u32::from(down));
        }
        self.link.put(0x8A4, 0xFF, up.into())?;
        self.link.put(0x8A4, 0xFF00, down.into())
    }

    pub(crate) fn go_with_two(&mut self, place: Place) -> Result<(), L::Error> {
        let channel = middle(place);
        self.tune_both_bases(place)?;
        self.set_mac_channel(place)?;

        let number = self.tuned(place)?;
        let mixer = mixer(channel);
        self.write_radio(0, inside::MIXER, 0b111 << 15, mixer)?;
        // This one is in two parts of the band.
        self.write_radio(0, inside::TESTS, 1 << 18, (channel.number == 144).into())?;
        for radio in 0..self.radios {
            self.write_radio(radio, inside::CHANNEL, !0, number)?;
        }
        self.wake_crystal()?;

        // The filters of its width.
        let (first, second, is_narrow) = match place.width {
            Width::Twenty => (2, 2, 1),
            Width::Forty => (1, 0, 0),
            Width::Eighty => (2, 1, 0),
        };
        self.link.put(0x948, 0b11 << 28, first)?;
        self.link.put(0x94C, 0b11 << 28, second)?;
        self.put_twice(0xC20, 1 << 31, is_narrow)?;
        self.shake_gain()?;
        self.set_thresholds(place)?;
        self.connect_amplifiers(channel)
    }

    fn tune_both_bases(&mut self, place: Place) -> Result<(), L::Error> {
        let channel = middle(place);
        let is_two = channel.band == Band::Two;
        self.link.put(0x808, 1 << 28, is_two.into())?;
        self.link.put(0x454, 1 << 7, (!is_two).into())?;
        self.link.put(0xA80, 1 << 18, (!is_two).into())?;
        let noise = if is_two { 15 } else { 34 };
        self.link.put(0x814, 0xFC00, noise)?;
        self.link.put(0x958, 0x1F, Self::part(channel))?;
        self.link.put(0x860, 0x1FFE_0000, Self::clock_of(channel))?;
        if is_two {
            self.link.write(0xA24, 0x384F_6577)?;
            self.link.put(0xA28, 0xFFFF, 0x1525)?;
        }
        self.link.put(0xCBC, 0x300, if is_two { 2 } else { 1 })?;
        let (kept, set) = match place.width {
            Width::Twenty => (0xFFCF_FC00, 0),
            Width::Forty => (0xFF3F_F300, 1),
            Width::Eighty => (0xFCEF_CF00, 2),
        };
        if place.width == Width::Forty {
            self.link.put(0xA00, 1 << 4, (piece(place) == 1).into())?;
        }
        self.link.change(0x8AC, !kept, set | piece(place) << 2)?;
        self.link.put(0x8C4, 1 << 30, 1)?;
        if place.width == Width::Eighty && matches!(self.fuse.board, 2 | 3) {
            self.link.put(0x840, 0xF000, 6)?;
            self.link.put(0x8C8, 1 << 10, 1)?;
        }
        Ok(())
    }

    fn amplifiers(&self, is_two: bool) -> Amplifiers {
        match (self.fuse.board, is_two) {
            (2, false) => Amplifiers::Outside,
            (2, true) => Amplifiers::Inside,
            _ => Amplifiers::InsideWithSwitch,
        }
    }

    /// From what level up it takes something for a frame.
    fn set_thresholds(&mut self, place: Place) -> Result<(), L::Error> {
        const B: u8 = 1;
        const REGISTERS: [u16; 3] = [0x82C, 0x830, 0x838];
        // With one radio in 2.4 GHz, with two, and the same in 5.
        const INSIDE: [[u32; 4]; 3] = [
            [0x75C9_7010; 4],
            [0x79A0_EAAA, 0x79A0_EAAC, 0x79A0_EAAA, 0x79A0_EAAA],
            [0x8776_5541, 0x8774_6341, 0x8776_5541, 0x8774_6341],
        ];
        const OUTSIDE: [[u32; 4]; 3] = [
            [0x75B8_6010, 0x75B7_6010, 0x75B8_6010, 0x75B7_6010],
            [0x79A0_EAA8, 0x79A0_EAAC, 0x79A0_EAA8, 0x79A0_EAAA],
            [0x8776_6451, 0x8776_6431, 0x8776_6451, 0x8776_6431],
        ];
        const WITH_SWITCH: [[u32; 4]; 3] = [
            [0x75DA_8010; 4],
            [0x79A0_EAAA, 0x97A0_EAAC, 0x79A0_EAAA, 0x79A0_EAAA],
            [0x8776_5541, 0x8666_6341, 0x8776_5561, 0x8666_6361],
        ];
        let channel = middle(place);
        let is_two = channel.band == Band::Two;
        let has_both = self.has_both();
        let amplifiers = self.amplifiers(is_two);
        let own = match amplifiers {
            Amplifiers::Inside => INSIDE,
            Amplifiers::Outside => OUTSIDE,
            Amplifiers::InsideWithSwitch => WITH_SWITCH,
        };
        let which = 2 * usize::from(!is_two) + usize::from(has_both);
        let mut values = own.map(|row| row[which]);
        // Without an amplifier outside, some need to listen in another way.
        let is_forty = place.width == Width::Forty;
        let needs_it = match amplifiers {
            Amplifiers::Outside => false,
            Amplifiers::Inside => is_forty,
            Amplifiers::InsideWithSwitch => is_forty && self.cut == B || self.fuse.board == 5,
        };
        if needs_it && !is_two && has_both {
            values[1] = 0x79A0_EA28;
        }
        for (register, value) in REGISTERS.into_iter().zip(values) {
            self.link.write(register, value)?;
        }
        if amplifiers == Amplifiers::Outside && self.cut != B {
            self.link.write(0x83C, 0x9194_B2B9)?;
        }
        let is_narrow = place.width == Width::Twenty;
        if is_narrow && !is_two && (52..=144).contains(&channel.number) {
            self.link.put(0x838, 0xF0, 4)?;
        }
        Ok(())
    }

    /// Which pins move the amplifiers and the switch of the antenna.
    fn connect_amplifiers(&mut self, channel: Channel) -> Result<(), L::Error> {
        let is_two = channel.band == Band::Two;
        let is_outside = self.fuse.board == 2;
        let (first, second) = match (is_outside, is_two) {
            (true, true) => (0x70_5770, 0x57),
            (true, false) => (0x17_7517, 0x75),
            (false, true) => (0x74_5774, 0x57),
            (false, false) => (0x47_7547, 0x75),
        };
        self.put_twice(0xCB0, 0xFF_FFFF, first)?;
        self.put_twice(0xCB4, 0xFF00, second)?;
        if is_outside {
            self.put_twice(0xCB8, if is_two { 1 << 4 } else { 1 << 5 }, 0)?;
        }
        self.put_twice(0xCBC, 0x3F, 0)?;
        self.put_twice(0xCBC, 0b11 << 10, 0)?;
        let switch = match (is_outside, is_two, self.has_both()) {
            (false, false, _) => 0xA5A5,
            (_, _, true) => 0xA501,
            (_, _, false) => 0xA500,
        };
        self.put_twice(0xCA0, 0xFFFF, switch)
    }
}

/// How its mixer is adjusted for each channel, which the manufacturer has measured.
fn mixer(channel: Channel) -> u32 {
    const LOW: [u8; 15] = [7, 6, 6, 5, 0, 0, 7, 0xFF, 6, 5, 0, 0, 7, 6, 6];
    const MIDDLE: [u8; 23] = [
        6, 5, 0, 0, 7, 6, 6, 0xFF, 0, 0, 7, 6, 6, 5, 0, 0xFF, 7, 6, 6, 5, 0, 0, 7,
    ];
    const HIGH: [u8; 15] = [5, 5, 0, 7, 7, 6, 5, 0xFF, 0, 7, 7, 6, 5, 5, 0];
    let of = |list: &[u8], first| {
        let at = usize::from(channel.number - first) / 2;
        list.get(at).copied().unwrap_or(0).into()
    };
    match (channel.band, channel.number) {
        (Band::Two, _) => 0,
        (_, 36..=64) => of(&LOW, 36),
        (_, 100..=144) => of(&MIDDLE, 100),
        (_, 149..) => of(&HIGH, 149),
        _ => 0,
    }
}

/// How strongly it has heard something, in dBm.
pub(crate) fn signal(heard: &[u8; 32]) -> Option<i8> {
    let strongest = match heard[0] & 0xF {
        0 => heard[1],
        1 => heard[1].max(heard[2]),
        _ => return None,
    };
    Some((i16::from(strongest) - 110).clamp(-120, 0) as i8)
}

/// How much worse it is heard between the two radios than by the best one, which is what the chip has to
/// know.
pub(crate) fn lost(heard: &[u8; 32]) -> i8 {
    match heard[0] & 0xF {
        0 => 0,
        _ => lost_between(heard[1], heard[2]),
    }
}

pub(crate) fn lost_between(one: u8, other: u8) -> i8 {
    /// How much is lost when one hears so many decibels less than the other.
    const LOST: [i8; 10] = [0, 0, 1, 1, 1, 2, 2, 2, 2, 2];
    const MOST: i8 = 3;
    let differs = usize::from(one.abs_diff(other));
    LOST.get(differs).copied().unwrap_or(MOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_channel_has_its_mixer() {
        let of = |number| {
            mixer(Channel {
                band: Band::Five,
                number,
            })
        };
        // The ones of 20 MHz always have one.
        for channel in wifi_card::air::channels(true) {
            assert!(mixer(channel) <= 7, "{channel:?}");
        }
        assert_eq!([of(36), of(64), of(100), of(144)], [7, 6, 6, 7]);
        assert_eq!([of(149), of(165)], [5, 0]);
    }

    #[test]
    fn the_signal_is_that_of_the_best_radio() {
        let mut heard = [0; 32];
        heard[..3].copy_from_slice(&[1, 40, 70]);
        assert_eq!((signal(&heard), lost(&heard)), (Some(-40), 3));
        heard[0] = 0;
        assert_eq!((signal(&heard), lost(&heard)), (Some(-70), 0));
    }
}
