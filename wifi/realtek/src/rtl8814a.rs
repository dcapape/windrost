//! What the RTL8814A has of its own: four radios, although it only speaks with two streams, and no
//! Bluetooth. Its radio is that of the older ones, and its processor that of the newer ones.

mod measure;

use crate::Result;
use crate::air::speed;
use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::mac::{BEACONS, WITH_BEACONS};
use crate::radio::{GAIN, SCALE, SCALE_PART, away, inside, middle, piece};
use crate::tables::rtl8814a;
use crate::watch::ANSWERS;
use wifi::Band;
use wifi_card::wide::{Place, Width};

/// The pins of the amplifiers of each radio, and the rest of those of the last one.
const PINS: [u16; 4] = [0xCB0, 0xEB0, 0x18B4, 0x1AB4];
const LAST_PINS: u16 = 0x1ABC;
const LAST_PART: u32 = 0xFF << 20;
/// With what it listens and speaks, the turns between its radios, and the clocks of its converters.
const LISTENS: u16 = 0x808;
const TURNS: u16 = 0xA14;
const RESETS: u16 = 0x90C;
const POWERS: [u16; 4] = [0xC60, 0xE60, 0x1860, 0x1A60];
const PAUSES: u16 = 0x522;
/// How strong something has to be, and how it stands out: both change in channel 140.
const PEAKS: [u16; 2] = [0x82C, 0x830];
/// What it does not listen to, inside its channel.
const NOTCH: u16 = 0x87C;

impl<L: Link> Chip<L> {
    /// Its times and what it lets in, which are written before those that are the same for all.
    pub(crate) fn set_times_8814a(&mut self) -> Result<(), L::Error> {
        const WORKS: u16 = 0x0FF | 1 << 9 | 1 << 10;
        const HALVES: [(u16, u16); 10] = [
            (0x42A, 0x3030),
            (0x6A0, 0xFFFF),
            (0x6A2, 0x0400),
            (0x6A4, 0xFFFF),
            (0x4CA, 0x3636),
            (0x428, 0x100A),
            (0x63A, 0x100A),
            (0x514, 0x100A),
            (0x516, 0x100A),
            (0x510, 0x4413),
        ];
        const WORDS: [(u16, u32); 8] = [
            (0xB0, 0),
            (0xB8, 0),
            (0x508, 0x005E_A42B),
            (0x50C, 0x0000_A44F),
            (0x504, 0x005E_A324),
            (0x500, 0x002F_A226),
            (0x1448, 0x0807_0807),
            (0x144C, 0x0807_0807),
        ];
        const BYTES: [(u16, u8); 4] = [(0x640, 0x80), (0x558, 5), (0x559, 2), (0x55D, 0xFF)];
        const OWN_CLOCK: u16 = 0x1010;
        self.link.write_half(0x100, WORKS)?;
        self.load_mac(rtl8814a::MAC)?;
        if L::WAY == Way::Usb {
            const TOGETHER: u8 = 3;
            self.link.write_byte(0x20B, TOGETHER << 1)?;
        }
        let link = &mut self.link;
        link.put(ANSWERS, 0xF_FFFF, 0xF_FFFF)?;
        for (at, value) in HALVES {
            link.write_half(at, value)?;
        }
        for (at, value) in WORDS {
            link.write(at, value)?;
        }
        for (at, value) in BYTES {
            link.write_byte(at, value)?;
        }
        link.change_byte(0x420, 0, 1 << 7)?;
        link.write_half(BEACONS, OWN_CLOCK)?;
        link.put(0x540, 0xF_FFFF, 0x6404)?;
        match L::WAY {
            Way::Usb if link.is_super() => {
                link.change_byte(0xF008, 0b11 << 3, 0)?;
                for at in [0xF002, 0xF003] {
                    link.write_byte(at, 0)?;
                }
                link.change_byte(0x4BC, 1 << 6, 0)
            }
            Way::Usb => Ok(()),
            // The radio is given its power through some pins.
            Way::Pci => {
                link.change_byte(0x40, 0b11, 0)?;
                link.change_byte(0x47, 1 << 7, 0)?;
                link.change_byte(0x46, 0, 1 << 7)?;
                link.change_byte(0x45, 0, 1 << 7)?;
                link.change_byte(0x64, 0, 1 << 2)?;
                link.change_byte(0x65, 0, 1 << 0)?;
                link.change_byte(0x4F, 0, 1 << 3 | 1 << 0)
            }
        }
    }

    pub(crate) fn prepare_radio_8814a(&mut self) -> Result<(), L::Error> {
        const FUNCTIONS: u16 = 0x02;
        const BASE: u16 = 0x1002;
        const RADIOS: [u16; 4] = [0x1F, 0x20, 0x21, 0x76];
        const WORKS: u8 = 0b111;
        const CRYSTAL: u16 = 0x2C;
        const LEAKS: u8 = 0x1C;
        let own = match L::WAY {
            Way::Usb => 1 << 2,
            Way::Pci => 1 << 6,
        };
        self.usual = None;
        self.link.change_byte(FUNCTIONS, 0, own)?;
        self.link.change_byte(BASE, 0, 0b11)?;
        for at in RADIOS {
            self.link.write_byte(at, WORKS)?;
        }
        self.load_base(rtl8814a::BASEBAND)?;
        self.load_base(rtl8814a::GAIN)?;
        let crystal = u32::from(self.fuse.crystal);
        self.link
            .put(CRYSTAL, 0x07FF_8000, crystal | crystal << 6)?;
        self.link.change(0xA2C, 1 << 18 | 1 << 22, 0)?;
        self.link.put(0xA04, 0xF000_0000, 4)?;
        self.link.put(0xA04, 0x0F00_0000, 5)?;
        for (radio, list) in (0..).zip([
            rtl8814a::RADIO_A,
            rtl8814a::RADIO_B,
            rtl8814a::RADIO_C,
            rtl8814a::RADIO_D,
        ]) {
            self.load_radio(radio, list)?;
        }
        // It is only measured in the first one.
        let leaks = self.read_radio(0, LEAKS)?;
        for radio in 1..self.radios {
            self.write_radio(radio, LEAKS, !0, leaks)?;
        }
        self.link.change(LISTENS, 0, 0b11 << 28)?;
        self.link.write_byte(0x423, 0xFF)?;
        self.link.write(0x4CC, 0x0201_FFFF)?;
        self.link.write_byte(0x577, 0b11)?;
        self.link.write_byte(0x652, 0)?;
        self.link.change_byte(0x40, 1 << 5, 0)?;
        // With which antennas 802.11b is heard.
        for (at, mask, value) in [
            (0xA00, 1 << 15, 0),
            (0xA70, 1 << 7, 0),
            (0xA74, 1 << 8, 0),
            (TURNS, 1 << 7, 0),
            (0xA20, 0b11 << 4, 1),
            (0xA84, 1 << 28, 1),
        ] {
            self.link.put(at, mask, value)?;
        }
        self.watch.start(self.link.get(GAIN, 0x7F)? as u8);
        self.link.put(0x1994, 0xF, 0xF)?;
        let pins = if self.fuse.board == 0 { 0xC0 } else { 0xF0 };
        self.link.change_byte(0x42, 0, pins)?;
        self.link.change_byte(0x4C6, 1 << 3, 0)?;
        self.link.write_byte(0x652, 235)?;
        self.link.write_byte(0x421, 0x1F)?;
        if L::WAY == Way::Usb {
            self.link.write_byte(0x70, 0)?;
            self.link.write_byte(0x3E, 0)?;
        }
        // It starts in this band, but without what was measured of it.
        self.change_band_8814a(Band::Two, Width::Twenty)
    }

    /// It has nobody to share it with.
    pub(crate) fn prepare_antenna_8814a(&mut self) -> Result<(), L::Error> {
        const MOVED_BY_BLUETOOTH: u8 = 1 << 2;
        self.link.change_byte(0x02, 0, 0b11)?;
        self.link.change_byte(0x73, MOVED_BY_BLUETOOTH, 0)?;
        self.link.write_byte(0xFF1A, 0)?;
        self.link.change_byte(BEACONS, 0, WITH_BEACONS)?;
        self.set_priorities()
    }

    pub(crate) fn go_8814a(&mut self, place: Place) -> Result<(), L::Error> {
        const FILTERS: [u16; 3] = [0xA20, 0xA24, 0xA28];
        const CHANNEL: u32 = 0x7_03FF;
        const WIDTH: u32 = 0b11 << 10;
        let channel = middle(place);
        let is_two = channel.band == Band::Two;
        let was_two = self.link.read_byte(CHECKS)? & IS_FIVE == 0;
        if let Some(usual) = self.usual.take() {
            for (at, value) in PEAKS.into_iter().zip(usual) {
                self.link.write(at, value)?;
            }
        }
        if is_two != was_two {
            self.change_band_8814a(channel.band, place.width)?;
        }

        self.link.put(0x860, 0x1FFE_0000, Self::clock_of(channel))?;
        let part = match (channel.band, channel.number) {
            (Band::Two, _) => 0,
            (_, ..=64) => 0x101,
            (_, ..=140) => 0x301,
            _ => 0x501,
        };
        let number = part << 8 | u32::from(channel.number);
        for radio in 0..self.radios {
            self.write_radio(radio, inside::CHANNEL, CHANNEL, number)?;
        }
        if is_two {
            let filters = match channel.number {
                ..=11 => [0x1A1B_0030, 0x090E_1317, 0x0204],
                12..=13 => [0x1A1B_0030, 0x090E_1217, 0x0305],
                _ => [0x1A1B_0030, 0x0000_0E17, 0],
            };
            for (at, value) in FILTERS.into_iter().zip(filters) {
                self.link.write(at, value)?;
            }
        } else {
            self.link.put(0x958, 0x1F, Self::part(channel))?;
        }

        self.set_mac_channel(place)?;
        self.set_width_8814a(channel.band, place.width)?;
        let piece = piece(place);
        if place.width > Width::Twenty {
            self.link.put(0x8AC, 0xF << 2, piece)?;
        }
        if place.width == Width::Forty {
            self.link.put(0xA00, 1 << 4, (piece == 1).into())?;
        }
        let width = match place.width {
            Width::Twenty => 3,
            Width::Forty => 1,
            Width::Eighty => 0,
        };
        for radio in 0..self.radios {
            self.write_radio(radio, inside::CHANNEL, WIDTH, width)?;
        }
        if self.cut == 0 {
            self.start_clocks_again()?;
        }
        self.avoid_own_clocks(place)
    }

    fn change_band_8814a(&mut self, band: Band, width: Width) -> Result<(), L::Error> {
        const BASE: u16 = 0x1002;
        const WORKS: u8 = 1 << 0;
        const SENDS_OLD: u32 = 1 << 18;
        /// 0, −3, −6 and −9 dB.
        const SCALES: [u32; 4] = [0x200, 0x16A, 0x101, 0x0B6];
        let is_two = band == Band::Two;
        self.link.change_byte(BASE, WORKS, 0)?;
        if is_two {
            self.link.put(0x958, 0x1F, 0)?;
        } else {
            self.link.write_byte(CHECKS, IS_FIVE)?;
            // It is so even where there is none.
            self.link.put(0xA80, SENDS_OLD, 1)?;
        }
        self.set_pins_8814a(is_two)?;
        self.link.put(0x80C, 0xF0, if is_two { 2 } else { 0 })?;
        self.link
            .put(0xA04, 0x0F00_0000, if is_two { 5 } else { 0xF })?;
        self.link
            .put(LISTENS, 0b11 << 28, if is_two { 3 } else { 2 })?;
        if is_two {
            self.link.write_byte(CHECKS, 0)?;
            self.link.put(0xA80, SENDS_OLD, 0)?;
        }
        // What was measured says how much each radio has to be scaled.
        let own = self.fuse.swings[usize::from(!is_two)];
        for radio in 0..self.radios {
            let scale = SCALES[usize::from(own >> (radio * 2) & 0b11)];
            self.link.put(SCALE + away(radio), SCALE_PART, scale)?;
        }
        self.forget_warmth()?;
        self.set_width_8814a(band, width)?;
        self.link.change_byte(BASE, 0, WORKS)
    }

    /// Which pins move the amplifiers of its board.
    fn set_pins_8814a(&mut self, is_two: bool) -> Result<(), L::Error> {
        const ALL: u32 = 0x7777_7777;
        let (pins, last) = match (self.fuse.board, is_two) {
            (0, true) => ([Some(ALL), Some(ALL), Some(ALL), None], 0x77),
            (_, true) => ([Some(ALL); 4], 0x77),
            (0, false) => ([Some(0x5477_5477); 4], 0x54),
            (_, false) => {
                const OWN: Option<u32> = Some(0x3317_3317);
                ([OWN, OWN, OWN, Some(0x7717_7717)], 0x33)
            }
        };
        for (at, pins) in PINS.into_iter().zip(pins) {
            if let Some(pins) = pins {
                self.link.write(at, pins)?;
            }
        }
        self.link.put(LAST_PINS, LAST_PART, last)
    }

    fn set_width_8814a(&mut self, band: Band, width: Width) -> Result<(), L::Error> {
        let peak = match width {
            Width::Twenty => 6,
            Width::Forty if band == Band::Two => 7,
            Width::Forty => 8,
            Width::Eighty => 3,
        };
        self.link.put(0x8AC, 0b11, width as u32)?;
        self.link.put(PEAKS[0], 0xF000, peak)
    }

    /// What the chip itself makes is heard in some channels, and it has to be taken away.
    fn avoid_own_clocks(&mut self, place: Place) -> Result<(), L::Error> {
        const MASKS: [u16; 4] = [0x880, 0x884, 0x898, 0x89C];
        const FIRST: u32 = 1 << 0;
        const SECOND: u32 = 1 << 16;
        const PART: u32 = 0x7F << 13;
        const AVOIDS: u32 = 1 << 13;
        const NOTHING: (u32, [u32; 4]) = (0x7E, [0; 4]);
        const IN_140: [u32; 2] = [0x7543_8170, 0x79A1_8A0A];
        let is_first = self.fuse.board == 0;
        let (notch, masks) = match (place.width, place.center()) {
            (Width::Twenty, 153) => (0x1E >> 1, [0, 0, 0, SECOND]),
            (Width::Forty, 54 | 118) if is_first => (0x3E >> 1, [0, FIRST, 0, 0]),
            (Width::Forty, 151) => (0x1E >> 1, [SECOND, 0, 0, 0]),
            (Width::Eighty, 58 | 122) if is_first => (0x3A >> 1, [0, 0, 0, FIRST]),
            (Width::Eighty, 155) => (0x5A >> 1, [0, 0, SECOND, 0]),
            _ => NOTHING,
        };
        self.link.put(NOTCH, PART, notch)?;
        let has_any = u32::from(notch != NOTHING.0);
        self.link.put(0x874, 1 << 0, has_any)?;
        for (at, mask) in MASKS.into_iter().zip(masks) {
            self.link.write(at, mask)?;
        }
        if is_first && place.width == Width::Twenty && place.channel.number == 140 {
            self.usual = Some([self.link.read(PEAKS[0])?, self.link.read(PEAKS[1])?]);
            for (at, value) in PEAKS.into_iter().zip(IN_140) {
                self.link.write(at, value)?;
            }
        }

        // The notch itself is only used in 2.4 GHz.
        if let Some(tone) = tone(place.channel.number) {
            self.link.put(NOTCH, 0x3F << 14, tone)?;
            return self.link.change(NOTCH, 0, AVOIDS);
        }
        self.link.change(NOTCH, AVOIDS, 0)
    }

    /// In the first ones that were made, the converters do not follow a change of width.
    fn start_clocks_again(&mut self) -> Result<(), L::Error> {
        const WHAT: u16 = 0x8FC;
        const IS_BUSY: u32 = 0x803E_0008;
        const TRIES: u32 = 1000;
        const CORRECTIONS: [u16; 4] = [0xC10, 0xE10, 0x1810, 0x1A10];
        const SECOND: u16 = 4;
        const COUNTS: [u16; 4] = [0xC5C, 0xE5C, 0x185C, 0x1A5C];
        const RESET: u8 = 1 << 2;
        const BOTH: u8 = 1 << 1 | RESET;
        const WEIGHTS: u32 = 0b11 << 8;
        let pauses = self.link.read_byte(PAUSES)?;
        let what = self.link.read(WHAT)?;
        let listens = self.link.read(LISTENS)?;
        self.link.write_byte(PAUSES, 0x3F)?;
        let mut corrections = [0; 4];
        for (kept, at) in corrections.iter_mut().zip(CORRECTIONS) {
            *kept = self.link.read(at)?;
            self.link.write(at, 0)?;
            self.link.write(at + SECOND, 0)?;
        }
        self.link.put(TURNS, WEIGHTS, 3)?;
        self.link.write(WHAT, 0)?;
        for _ in 0..=TRIES {
            if self.link.read(0xFA0)? & IS_BUSY == 0 {
                break;
            }
        }
        self.link.write_byte(LISTENS, 0x11)?;
        self.link.put(RESETS, 1 << 13, 1)?;
        self.reset_converters(BOTH, BOTH)?;
        self.write_each(POWERS, &[0x1580_0002, 0x0180_8003])?;
        self.reset_converters(RESET, 0)?;
        for value in [0x0D08_0058, 0x0D00_0058] {
            self.write_each(COUNTS, &[value])?;
        }
        self.write_each(POWERS, &[0x0580_8032])?;
        self.reset_converters(RESET, RESET)?;
        self.write_each(POWERS, &[0x0580_8032])?;
        self.write_each(POWERS, &[0x0580_0002, 0x0780_8003])?;
        self.reset_converters(BOTH, 0)?;
        self.link.put(RESETS, 1 << 13, 0)?;

        self.link.write_byte(PAUSES, pauses)?;
        self.link.write(WHAT, what)?;
        self.link.write(LISTENS, listens)?;
        for (kept, at) in corrections.into_iter().zip(CORRECTIONS) {
            self.link.write(at, kept)?;
            self.link.write(at + SECOND, 0x0100_0000)?;
        }
        self.link.put(TURNS, WEIGHTS, 0)
    }

    fn reset_converters(&mut self, cleared: u8, set: u8) -> Result<(), L::Error> {
        const RESET: u8 = 1 << 2;
        self.link.change_byte(0x765, cleared, set)?;
        self.link
            .put(0x804, RESET.into(), (set & RESET != 0).into())
    }

    /// The same in the four radios, one after another.
    fn write_each(&mut self, places: [u16; 4], values: &[u32]) -> Result<(), L::Error> {
        for at in places {
            for &value in values {
                self.link.write(at, value)?;
            }
        }
        Ok(())
    }

    pub(crate) fn set_powers_8814a(&mut self, place: Place) -> Result<(), L::Error> {
        const POWERS: u16 = 0x1998;
        const WRITES: u32 = 0x0080_1000;
        /// It is counted from two less.
        const MORE: u8 = 2;
        let is_two = place.channel.band == Band::Two;
        let first = if is_two { speed::ONE } else { speed::SIX };
        let most = self.model.traits().most as u8;
        let fastest = (speed::FASTEST..=speed::FASTEST_TWICE_LAST).filter(|_| !is_two);
        for radio in 0..self.radios {
            for own in (first..=speed::TWICE_LAST).chain(fastest.clone()) {
                let power = (self.power(radio, own, place) + MORE).min(most);
                let order = u32::from(power) << 24 | u32::from(radio) << 8 | u32::from(own);
                // The first one does not always arrive.
                let times = if own == speed::ONE { 2 } else { 1 };
                for _ in 0..times {
                    self.link.write(POWERS, WRITES | order)?;
                }
            }
        }
        Ok(())
    }

    /// How long a row can be at most, which the network says.
    pub(crate) fn limit_rows_8814a(&mut self, limits: u8) -> Result<(), L::Error> {
        self.link.write(0x458, (8192 << (limits & 0b11)) - 1)
    }
}

/// In 5 GHz nothing of 802.11b is looked for.
const CHECKS: u16 = 0x454;
const IS_FIVE: u8 = 1 << 7;

/// The place inside a channel of 2.4 GHz where one of its clocks is heard.
fn tone(channel: u8) -> Option<u32> {
    const LIMITS: [u32; 27] = [
        25, 55, 85, 115, 135, 155, 185, 205, 225, 245, 265, 285, 305, 335, 355, 375, 395, 415, 435,
        455, 485, 505, 525, 555, 585, 615, 635,
    ];
    let clock = match channel {
        14 => 2480,
        4..=8 => 2440,
        _ => return None,
    };
    let middle = 2412 + u32::from(channel - 1) * 5;
    let away = middle.abs_diff(clock) * 32;
    let found = LIMITS.iter().position(|&limit| away < limit);
    Some(found.map_or(0, |at| at as u32 + 1))
}

/// How strongly it has heard something, in dBm.
pub(crate) fn signal(heard: &[u8; 32], speed: u8) -> i8 {
    if speed <= speed::ELEVEN {
        let less = 2 * (heard[5] & 0x1F) as i8;
        return match heard[5] >> 5 {
            7 => -38 - less,
            5 => -28 - less,
            3 => -8 - less,
            2 => -1 - less,
            _ => 0,
        };
    }
    let [a, b, c, d] = [heard[0], heard[1], heard[23], heard[24]].map(|one| (one & 0x7F) as i8);
    // Neither the best one nor the worst one.
    let one = a.min(b).max(c.min(d));
    let other = a.max(b).min(c.max(d));
    one.min(other) - 110
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signal_is_worked_out() {
        let mut heard = [0; 32];
        heard[5] = 5 << 5 | 10;
        assert_eq!(signal(&heard, speed::ONE), -48);
        heard[5] = 0xFF;
        assert_eq!(signal(&heard, speed::ELEVEN), -100);
        (heard[0], heard[1], heard[23], heard[24]) = (0x80 | 60, 50, 40, 70);
        assert_eq!(signal(&heard, speed::SIX), -60);
        (heard[0], heard[1], heard[23], heard[24]) = (20, 30, 40, 70);
        assert_eq!(signal(&heard, speed::TWICE), -80);
        assert_eq!(signal(&[0xFF; 32], speed::TWICE), 17);
        assert_eq!(signal(&[0; 32], speed::TWICE), -110);
    }

    #[test]
    fn the_tone_of_its_clock_is_found() {
        // In channel 7, two megahertz away from the middle.
        assert_eq!(tone(7), Some(3));
        assert_eq!(tone(4), Some(19));
        assert_eq!(tone(14), Some(4));
        assert_eq!([tone(1), tone(9), tone(153)], [None; 3]);
    }
}
