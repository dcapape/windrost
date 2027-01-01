//! What each radio of the RTL8814A puts out of place is measured with the part of the chip that is made
//! for it: the chip does each measurement on its own, and this computer asks for them one by one.

use super::{LAST_PART, LAST_PINS, LISTENS, PAUSES, PINS, POWERS, RESETS, TURNS};
use crate::chip::Chip;
use crate::link::Link;
use crate::mac::BEACONS;
use crate::radio::{away, inside};
use crate::{Failure, Result};
use wifi_card::wide::Width;

const MEASURES: u16 = 0x1B00;
const USUAL: u32 = 0xF800_0000;
const BEGINS: u32 = 1 << 0;
const FAILS_AT: u16 = 0x1B08;
const HAS_FAILED: u32 = 1 << 26;
/// What corrects what is sent, and what is heard.
const SENT: u16 = 0x1B38;
const HEARD: u16 = 0x1B3C;
/// Whether the corrections are used, in each radio.
const USES: u16 = 0xC94;
const USES_SENT: u32 = 1 << 0;
const USES_HEARD: u32 = 0b11 << 10;
/// Which radio is looked at.
const LOOKS_AT: u16 = 0x9A4;
const RADIO: u32 = 0b11 << 20;

impl<L: Link> Chip<L> {
    pub(crate) fn calibrate_8814a(&mut self) -> Result<(), L::Error> {
        const MAC: [u16; 2] = [0x520, BEACONS];
        const BASE: [u16; 14] = [
            TURNS, LISTENS, 0x838, RESETS, 0x810, PINS[0], PINS[1], PINS[2], PINS[3], LAST_PINS,
            LOOKS_AT, 0x764, 0xCBC, 0x910,
        ];
        const MODE: u8 = 0x00;
        const LISTENS_MORE: u8 = 0x8F;
        let mut before = [0; MAC.len() + BASE.len()];
        let places = MAC.into_iter().chain(BASE);
        for (kept, at) in before.iter_mut().zip(places.clone()) {
            *kept = self.link.read(at)?;
        }
        self.set_converters(true)?;
        let mut modes = [0; 4];
        for (kept, radio) in modes.iter_mut().zip(0..self.radios) {
            *kept = self.read_radio(radio, MODE)?;
        }

        let result = self.measure_8814a();

        // Everything goes back to how it was, also if something has failed.
        self.stop_measuring()?;
        self.set_converters(false)?;
        for (kept, at) in before.into_iter().zip(places) {
            self.link.write(at, kept)?;
        }
        for (at, value) in [(inside::TABLE, 0), (LISTENS_MORE, 0x8_8001)] {
            for radio in 0..self.radios {
                self.write_radio(radio, at, !0, value)?;
            }
        }
        for (kept, radio) in modes.into_iter().zip(0..self.radios) {
            self.write_radio(radio, MODE, !0, kept)?;
        }
        result
    }

    fn set_converters(&mut self, measures: bool) -> Result<(), L::Error> {
        const RESET: u8 = 1 << 2 | 1 << 1;
        let value = if measures { 0x0E80_8003 } else { 0x0780_8003 };
        self.write_each(POWERS, &[value])?;
        self.link.put(RESETS, 1 << 13, 1)?;
        self.link.change_byte(0x765, 0, RESET)?;
        self.link.change_byte(0x765, RESET, 0)?;
        self.link.change(0x804, 0, 1 << 2)?;
        self.link.change(0x804, 1 << 2, 0)
    }

    fn measure_8814a(&mut self) -> Result<(), L::Error> {
        const SENDS: u8 = 0x58;
        const ALL_USED: u32 = USES_HEARD | USES_SENT;
        // Nothing goes out, nothing is listened to, and the amplifiers are left alone.
        self.link.write_byte(PAUSES, 0x3F)?;
        self.link.change(BEACONS, 1 << 11 | 1 << 3, 0)?;
        self.link.write_byte(LISTENS, 0)?;
        self.link.put(0x838, 0xF, 0xE)?;
        self.link.change(TURNS, 0, 0b11 << 8)?;
        self.write_each(PINS, &[0x7777_7777])?;
        self.link.put(LAST_PINS, LAST_PART, 0x77)?;
        self.link.put(0x910, 0b11 << 22, 0)?;
        self.link.put(0xCBC, 0xF, 0)?;

        for radio in 0..self.radios {
            self.write_radio(radio, SENDS, 1 << 19, 1)?;
        }
        for radio in 0..self.radios {
            self.link.put(USES + away(radio), ALL_USED, 0x401)?;
        }
        let band = if self.is_in_two() { 0xEF1 } else { 0xFF1 };
        self.link.write(MEASURES, USUAL | band)?;
        self.link.sleep(1);
        self.link.write(0x810, 0x2010_1063)?;
        self.link.write(RESETS, 0x0B00_C000)?;
        for radio in 0..self.radios {
            self.measure_leak(radio)?;
        }
        let mut sent = [None; 4];
        for (sent, radio) in sent.iter_mut().zip(0..self.radios) {
            *sent = self.adjust_sent(radio)?;
        }
        for (sent, radio) in sent.into_iter().zip(0..self.radios) {
            self.adjust_heard(radio, sent)?;
        }
        Ok(())
    }

    fn stop_measuring(&mut self) -> Result<(), L::Error> {
        for value in [0b110, 0b010] {
            self.link.write(MEASURES, USUAL)?;
            self.link.write(0x1B80, value)?;
        }
        Ok(())
    }

    /// Asks for one of the measurements of a radio. False if it does not end.
    fn ask_measurement(
        &mut self,
        radio: u8,
        which: u32,
        usually: u64,
        most: u64,
    ) -> Result<bool, L::Error> {
        let order = USUAL | which << 8 | 1 << (4 + radio) | BEGINS;
        self.link.write(MEASURES, order)?;
        self.link.sleep(usually);
        match self.link.until(MEASURES, BEGINS, 0, most) {
            Ok(()) => Ok(true),
            Err(Failure::Silent) => {
                self.stop_measuring()?;
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    /// Whether it has ended, and it has come out right.
    fn measure_well(&mut self, radio: u8, which: u32) -> Result<bool, L::Error> {
        let has_ended = self.ask_measurement(radio, which, 10, 20)?;
        Ok(has_ended && self.link.read(FAILS_AT)? & HAS_FAILED == 0)
    }

    /// How much of its own frequency gets out.
    fn measure_leak(&mut self, radio: u8) -> Result<(), L::Error> {
        const LEAK: u8 = 0x08;
        const SHOWS: u16 = 0x1BD4;
        const SHOWN: u16 = 0x1BFC;
        self.link.put(LOOKS_AT, RADIO, radio.into())?;
        if !self.ask_measurement(radio, 0, 1, 10)? {
            return self.write_radio(radio, LEAK, !0, 0x0_8400);
        }
        self.link.write(MEASURES, USUAL | u32::from(radio) << 1)?;
        self.link.write(SHOWS, 0x003F_0001)?;
        let shown = self.link.read(SHOWN)?;
        self.write_radio(radio, LEAK, 0x1F << 10, turned(shown >> 1))?;
        self.write_radio(radio, LEAK, 0x1F << 15, turned(shown >> 17))
    }

    fn adjust_sent(&mut self, radio: u8) -> Result<Option<u32>, L::Error> {
        const TIMES: u32 = 4;
        let width = self.place.map_or(Width::Twenty, |place| place.width);
        let mut is_right = false;
        for _ in 0..TIMES {
            self.link.put(LOOKS_AT, RADIO, radio.into())?;
            is_right = self.measure_well(radio, width as u32 + 3)?;
            if is_right {
                break;
            }
        }
        self.link.write(MEASURES, USUAL | u32::from(radio) << 1)?;
        match is_right {
            true => Ok(Some(self.link.read(SENT)?)),
            false => Ok(None),
        }
    }

    fn adjust_heard(&mut self, radio: u8, sent: Option<u32>) -> Result<(), L::Error> {
        const TIMES: u32 = 4;
        const TESTS: u32 = 1 << 11;
        const GAIN: u8 = 0x56;
        let width = self.place.map_or(Width::Twenty, |place| place.width);
        let is_two = self.is_in_two();
        let mut is_right = false;
        for _ in 0..TIMES {
            self.link.put(LOOKS_AT, RADIO, radio.into())?;
            if is_two {
                self.write_radio(radio, inside::TESTS, TESTS, 1)?;
                self.write_radio(radio, GAIN, !0, 0x5_1CE1)?;
                match radio {
                    0 | 1 => self.link.write(PINS[1], 0x5477_5477)?,
                    2 => self.link.write(PINS[2], 0x5477_5477)?,
                    _ => {
                        self.link.write(LAST_PINS, 0x7540_0000)?;
                        self.link.write(PINS[3], 0x7777_7777)?;
                    }
                }
            }
            is_right = self.measure_well(radio, 9 - width as u32)?;
            if is_right {
                break;
            }
        }
        self.link.write(MEASURES, USUAL | u32::from(radio) << 1)?;
        if is_right {
            // Asking for it is what puts it in its place.
            self.link.write(HEARD, 0x2000_0000)?;
            self.link.read(HEARD)?;
        }
        let uses = USES + away(radio);
        match sent {
            Some(sent) => self.link.write(SENT, sent)?,
            None => self.link.put(uses, USES_SENT, 0)?,
        }
        if !is_right {
            self.link.put(uses, USES_HEARD, 0)?;
        }
        if is_two {
            self.write_radio(radio, inside::TESTS, TESTS, 0)?;
        }
        Ok(())
    }
}

/// The five bits of what is shown go from the middle, and in the other order.
fn turned(shown: u32) -> u32 {
    let five = ((shown & 0x1F) + 0x10) & 0x1F;
    five.reverse_bits() >> 27
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_shown_is_turned_round() {
        assert_eq!(turned(0x10), 0);
        assert_eq!(turned(0), 1);
        assert_eq!(turned(0x11), 0x10);
        assert_eq!(turned(0xFFFF_FFE8), 0b0_0011);
    }
}
