//! What the radio of the RTL8821C has of its own. It only has one, and in 2.4 GHz it may go through the
//! part of Bluetooth.

use crate::Result;
use crate::chip::Chip;
use crate::link::Link;
use crate::radio::{SCALE, SCALE_PART, inside, middle, piece};
use crate::tables::{Region, region};
use wifi::Band;
use wifi_card::wide::{Place, Width};

/// The filters with which 802.11b is sent.
const FILTERS: [u16; 3] = [0xA24, 0xA28, 0xAAC];

impl<L: Link> Chip<L> {
    /// As the tables leave them, which is how they are for almost all the channels.
    pub(crate) fn keep_filters(&mut self) -> Result<(), L::Error> {
        for (kept, at) in self.filters.iter_mut().zip(FILTERS) {
            *kept = self.link.read(at)?;
        }
        Ok(())
    }

    pub(crate) fn go_with_one(&mut self, place: Place) -> Result<(), L::Error> {
        let is_two = place.channel.band == Band::Two;
        self.tune_base(place)?;

        /// 0, −3, −6 and −9 dB.
        const SCALES: [u32; 4] = [0x200, 0x16A, 0x101, 0x0B6];
        let swing = self.fuse.swings[usize::from(!is_two)];
        let scale = match swing {
            0..=9 => SCALES[usize::from(swing / 3)],
            _ => SCALES[0],
        };
        self.link.put(SCALE, SCALE_PART, scale)?;
        self.forget_warmth()?;
        self.set_mac_channel(place)?;

        let number = self.tuned(place)?;
        self.connect_radio(is_two)?;
        self.write_radio(0, inside::TESTS, 1 << 6, is_two.into())?;
        if is_two {
            self.write_radio(0, 0x64, 0xF, 0xF)?;
        }
        self.write_radio(0, inside::CHANNEL, !0, number)?;
        self.wake_crystal()?;

        // The filters of its width.
        let (received, is_narrow, is_widest) = match place.width {
            Width::Twenty => (2, 1, 0),
            Width::Forty => (2, 0, 0),
            Width::Eighty => (1, 0, 1),
        };
        self.link.put(0x948, 0b11 << 28, 2)?;
        self.link.put(0x94C, 0b11 << 28, received)?;
        self.link.put(0xC20, 1 << 31, is_narrow)?;
        self.link.put(0x8F0, 1 << 31, is_widest)
    }

    fn tune_base(&mut self, place: Place) -> Result<(), L::Error> {
        let channel = middle(place);
        let is_two = channel.band == Band::Two;
        self.link.put(0x808, 1 << 28, is_two.into())?;
        self.link.put(0x454, 1 << 7, (!is_two).into())?;
        self.link.put(0xA80, 1 << 18, (!is_two).into())?;
        self.link.put(0x814, 0xFC00, 15)?;
        self.link.put(SCALE, 0xF00, Self::part(channel))?;
        self.link.put(0x860, 0x1FFE_0000, Self::clock_of(channel))?;
        if is_two {
            self.set_filters(channel.number)?;
        }
        let (kept, set) = match place.width {
            Width::Twenty => (0xFFCF_FC00, 0x1001_0000),
            Width::Forty => (0xFF3F_F300, 0x2002_0000 | 1),
            Width::Eighty => (0xFCFF_CF00, 0x4004_0000 | 2),
        };
        if place.width == Width::Forty {
            self.link.put(0xA00, 1 << 4, (piece(place) == 1).into())?;
        }
        self.link.change(0x8AC, !kept, set | piece(place) << 2)?;
        self.link.put(0x8C4, 1 << 30, 1)
    }

    fn set_filters(&mut self, number: u8) -> Result<(), L::Error> {
        // China wants less outside the band.
        let is_china = region(self.fuse.country, Band::Two) == Region::China;
        let is_last = is_china && number == 13;
        let [first, second, third] = match is_last {
            true => [0x64B8_0C1C, 0x8810, 0x0123_5667],
            false => self.filters,
        };
        if is_china {
            let edge = if is_last { 0xF8FE } else { 0xE82C };
            self.link.put(0xA20, 0xFFFF_0000, edge)?;
        }
        self.link.write(FILTERS[0], first)?;
        self.link.put(FILTERS[1], 0xFFFF, second & 0xFFFF)?;
        self.link.write(FILTERS[2], third)?;
        if is_china {
            const ROWS: [(u32, u32); 4] = [(0x1E, 0x27), (0x1C, 0x27), (0x0E, 0x29), (0x0C, 0x26)];
            self.write_radio(0, inside::TABLE_MORE, !0, 2)?;
            for (at, value) in ROWS {
                let value = if is_last { value } else { 0 };
                self.write_radio(0, inside::TABLE_AT, !0, at)?;
                self.write_radio(0, inside::TABLE_LOW, !0, value)?;
            }
            self.write_radio(0, inside::TABLE_MORE, !0, 0)?;
        }
        Ok(())
    }

    /// Through which of its parts what is sent and what is received goes.
    fn connect_radio(&mut self, is_two: bool) -> Result<(), L::Error> {
        const BY_BLUETOOTH: u32 = 1 << 16;
        const BY_CONTROL: u32 = 1 << 18;
        const BY_WIFI: u32 = 1 << 20 | 1 << 22;
        const TWO: u32 = 1 << 21;
        const FIVE: u32 = 1 << 23;
        const ALL: u32 = BY_BLUETOOTH | BY_CONTROL | BY_WIFI | TWO | FIVE;
        self.link.change(0x1080, 0, 1 << 16)?;
        self.link.change(0x00, 0, 1 << 26)?;
        let (way, levels) = match (is_two, self.fuse.is_through_bluetooth()) {
            (true, true) => (BY_BLUETOOTH, Some((0x0E, 0xFC84))),
            (true, false) => (BY_WIFI | TWO, Some((0x12, 0x7532))),
            (false, _) => (BY_WIFI | FIVE, None),
        };
        if let Some((noise, amplifier)) = levels {
            self.link.put(0xA84, 0xFF_0000, noise)?;
            self.link.put(0xA80, 0xFFFF, amplifier)?;
        }
        self.link.change(0xCB8, ALL, way)
    }

    /// How much what is of 802.11b has to stand out, from 0 to 4.
    pub(crate) fn set_old_level(&mut self, level: u8) -> Result<(), L::Error> {
        const FIRST: [u32; 5] = [3, 7, 13, 13, 13];
        let second = self.watch.base + 2 * u32::from(level);
        self.link.put(0xA08, 0x3F_0000, FIRST[usize::from(level)])?;
        self.link.put(0xAA8, 0x1F_0000, second)
    }
}

/// How strongly it has heard something, in dBm.
pub(crate) fn signal(heard: &[u8; 32], board: u8) -> Option<i8> {
    const FIRST: [i8; 8] = [22, 8, -6, -22, -31, -40, -46, -52];
    const REST: [i8; 16] = [
        10, 6, 2, -2, -6, -10, -14, -17, -20, -24, -28, -31, -34, -37, -40, -44,
    ];
    const NONE: i8 = -120;
    match heard[0] & 0xF {
        0 => {
            // What each amplifier was doing.
            let (fine, coarse) = (heard[13] & 0x1F, heard[13] >> 5 | (heard[14] >> 4 & 0b1000));
            let table = if board == 0 { &FIRST[..] } else { &REST };
            let strong = table.get(usize::from(coarse));
            Some(strong.map_or(NONE, |one| one - 2 * fine as i8))
        }
        1 => Some((i16::from(heard[1]) - 110).clamp(NONE.into(), 0) as i8),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signal_is_worked_out() {
        let mut heard = [0; 32];
        // The amplifiers, 9 and 3.
        (heard[13], heard[14]) = (1 << 5 | 3, 1 << 7);
        assert_eq!(signal(&heard, 2), Some(-24 - 6));
        assert_eq!(signal(&heard, 0), Some(-120));
        (heard[0], heard[1]) = (1, 60);
        assert_eq!(signal(&heard, 0), Some(-50));
        heard[0] = 2;
        assert_eq!(signal(&heard, 0), None);
    }
}
