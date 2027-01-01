//! What only the RTL8723D has. It has the small processor of the older ones, and it is told what to send
//! as they are, but it shares its antenna and says what it can do like the newer ones. It only knows
//! 2.4 GHz, with a single antenna.

mod measure;
mod warmth;

use crate::air::speed;
use crate::chip::Chip;
use crate::link::Link;
use crate::mac::{BEACONS, FILTER, WITH_BEACONS, WITHOUT_ITS_CLOCK};
use crate::older;
use crate::radio::inside;
use crate::start::Step;
use crate::tables::rtl8723d;
use crate::{Failure, Result};
use wifi_card::wide::Place;

/// How it says which pages each queue has, and that the program puts them in order.
const FILLS_PAGES: u16 = 0x224;
/// How it hears its own disturbances, and how it is kept from hearing the rest meanwhile.
const LISTENS_AT: u16 = 0x808;
const WIRES: u16 = 0x88C;
const GAIN: u16 = 0xC50;
const CRYSTAL: u16 = 0x2C;
const CRYSTAL_PART: u32 = 0x00FF_F000;

impl<L: Link> Chip<L> {
    /// What has to be known of it before anything else. It is asked in the way of the newer ones.
    pub(crate) fn ask_8723d(&mut self, file: &[u8]) -> Result<(), L::Error> {
        const NEWS: u16 = 0x1A0;
        const ASKS_ABILITIES: u8 = 0xFD;
        let program = older::read_program(self.model, file)?;
        self.step = Step::Open;
        self.link.restart()?;
        self.turn_on_to_ask()?;
        self.link.write_byte(NEWS, ASKS_ABILITIES)?;
        self.step = Step::Code;
        self.load_older(program)?;
        self.step = Step::FindOut;
        self.fuse = self.read_fuse()?;
        self.turn_off()?;
        self.link.adjust(self.model, self.cut, self.fuse.board)
    }

    pub(crate) fn prepare_8723d(&mut self, file: &[u8]) -> Result<(), L::Error> {
        let program = older::read_program(self.model, file)?;
        self.step = Step::Open;
        self.link.restart()?;
        self.turn_on_to_ask()?;
        self.step = Step::Code;
        self.load_older(program)?;
        self.step = Step::Prepare;
        self.prepare_queues()?;
        self.share_pages()?;
        self.fill_pages()?;
        self.set_filters_8723d()?;
        self.link.open()?;
        self.step = Step::Radio;
        self.prepare_radio_8723d()?;
        // It says when each thing has gone out.
        self.link.write_byte(0x421, 0x1F)
    }

    /// It is the chip itself that joins its pages.
    fn fill_pages(&mut self) -> Result<(), L::Error> {
        const FILLS: u32 = 1 << 16;
        const FOR_PROGRAM: u32 = 128;
        const PATIENCE: u64 = 100;
        let received = self.model.traits().received - FOR_PROGRAM - 1;
        self.link.write_half(0x116, received as u16)?;
        self.link.change(FILLS_PAGES, 0, FILLS)?;
        self.link.until(FILLS_PAGES, FILLS, 0, PATIENCE)
    }

    /// Which kinds it lets in, and how it says how it has heard them.
    fn set_filters_8723d(&mut self) -> Result<(), L::Error> {
        const SAYS: u32 = 1 << 28;
        const UNITS: u8 = 4;
        let link = &mut self.link;
        link.write(0x604, 1 << 9 | 1 << 12 | 1 << 13)?;
        link.write_half(0x6A0, 0xFFFF)?;
        link.write_half(0x6A2, 0x0400)?;
        link.write_half(0x6A4, 0xFFFF)?;
        link.write(FILTER, 0x7000_60CE)?;
        link.write(0x304, 0)?;
        link.write(0x1C0, 0)?;
        link.write_byte(0x577, 0b11)?;
        link.write_byte(0x976, 0)?;
        link.write_byte(0x60F, UNITS)?;
        link.change(FILTER, 0, SAYS)?;
        link.change(0x7D4, 1 << 8 | 1 << 9, 0)
    }

    fn prepare_radio_8723d(&mut self) -> Result<(), L::Error> {
        const FUNCTIONS: u16 = 0x02;
        const RADIO: u16 = 0x1F;
        const LISTENS: u32 = 0b11 << 24;
        const TAKES_DATA: u32 = 1 << 11;
        /// Its clocks need more on some boards.
        const NEEDS_MORE: u8 = 14;
        self.link.change_half(FUNCTIONS, 0, 1 << 2 | 0b11)?;
        self.link.change_byte(RADIO, 0, 0b111)?;
        self.link.write_byte(0x25, 0x80)?;
        self.load_mac(rtl8723d::MAC)?;
        self.load_base(rtl8723d::BASEBAND)?;
        self.load_base(rtl8723d::GAIN)?;
        self.load_radio(0, rtl8723d::RADIO_A)?;
        self.link.change(FILTER, TAKES_DATA, 0)?;
        self.link.change_byte(0x5A7, 0, 1 << 0)?;
        self.link.change_half(0x78, 0, 1 << 4 | 1 << 15)?;
        self.set_crystal(self.fuse.crystal)?;
        self.link.change(0x800, 0, LISTENS)?;
        if self.fuse.clocks >> 4 == NEEDS_MORE {
            self.link.change(CRYSTAL, 0, 1 << 28)?;
            self.link.change(0x24, 0xF << 4, 0)?;
            self.link.change(0x7C, 0, 1 << 29)?;
            self.link.change(0x7C, 1 << 28, 0)?;
        }
        self.set_times_8723d()?;
        self.watch.start(self.link.get(GAIN, 0x7F)? as u8);
        self.watch.base = (self.link.read_byte(0xAAA)? & 0x1F).into();
        const DROPS_THE_WRONG: u16 = 1 << 9;
        self.link.change_half(0x20C, 0, DROPS_THE_WRONG)?;
        self.find_frequency()?;
        // It only takes note of it when it changes.
        self.link.put(GAIN, 0xFF, 0x50)?;
        self.link.put(GAIN, 0xFF, 0x20)?;
        self.forget_warmth()
    }

    fn set_times_8723d(&mut self) -> Result<(), L::Error> {
        const SLOT: u8 = 9;
        const WAIT: u16 = 0x100A;
        const SAYS_BEACONS: u8 = 1 << 2;
        let link = &mut self.link;
        link.write_byte(0x51B, SLOT)?;
        link.write_byte(0x421, 0x1F)?;
        link.write_half(0x42A, 0x3030)?;
        link.write(0x4CC, 0x0201_FFFF)?;
        link.write_byte(0x55A, 2)?;
        link.write_byte(BEACONS, WITHOUT_ITS_CLOCK | WITH_BEACONS | SAYS_BEACONS)?;
        link.write_byte(0x540, 4)?;
        link.write_byte(0x512, 0)?;
        link.write_byte(0x51A, 0x16)?;
        link.write_half(0x546, 0x40)?;
        for at in [0x63A, 0x514, 0x516] {
            link.write_half(at, WAIT)?;
        }
        link.write_byte(0x4C7, 1 << 7)?;
        link.write_byte(0x60C, 0x17)?;
        link.write_byte(0x4CA, 0x0A)?;
        link.write_byte(0x456, 0x1C)?;
        link.write_byte(0x4E, 0x82)?;
        for (at, value) in [
            (0x798, 0x9003_9003),
            (0x79C, 0x883C_883C),
            (0x7A4, 0xCB00_4010),
            (0x7A8, 0x0123_3425),
        ] {
            link.write(at, value)?;
        }
        Ok(())
    }

    fn set_crystal(&mut self, crystal: u8) -> Result<(), L::Error> {
        let own = u32::from(crystal);
        self.link.put(CRYSTAL, CRYSTAL_PART, own | own << 6)
    }

    pub(crate) fn read_radio_8723d(&mut self, radio: u8, at: u8) -> Result<u32, L::Error> {
        /// Where the first one is asked: that is also where any of them is told to answer.
        const FIRST: u16 = 0x824;
        const PLACE: u32 = 0xFF << 23;
        const ASKS: u32 = 1 << 31;
        const IS_PARALLEL: u32 = 1 << 8;
        let more = u16::from(radio) * 8;
        self.link.put(FIRST + more, PLACE, at.into())?;
        let how = self.link.read(FIRST)?;
        self.link.write(FIRST, how & !ASKS)?;
        self.link.write(FIRST, how | ASKS)?;
        self.link.pause(120)?;
        let from = match self.link.read(0x820 + more)? & IS_PARALLEL {
            0 => 0x8A0,
            _ => 0x8B8,
        };
        Ok(self.link.read(from + u16::from(radio) * 4)? & 0xF_FFFF)
    }

    /// The channel. `set_powers` comes after.
    pub(crate) fn go_8723d(&mut self, place: Place) -> Result<(), L::Error> {
        const NUMBER: u32 = 0xFF;
        const WIDTH: u32 = 0b11 << 10;
        const LAST: u8 = 14;
        const FILTERS: [u16; 3] = [0xA24, 0xA28, 0xAAC];
        let number = place.channel.number;
        let first = self.read_radio(0, inside::CHANNEL)?;
        let second = self.read_radio(1, inside::CHANNEL)?;
        let own = u32::from(number);
        self.write_radio(
            0,
            inside::CHANNEL,
            !0,
            first & !(NUMBER | WIDTH) | own | WIDTH,
        )?;
        self.write_radio(1, inside::CHANNEL, !0, second & !NUMBER | own)?;
        let is_disturbed = self.is_disturbed(number)?;
        self.avoid_disturbance(is_disturbed.then_some(number))?;
        self.set_mac_channel(place)?;
        let filters = match number {
            LAST => [0x0000_B81C, 0, 0x0000_3667],
            _ => [0x64B8_0C1C, 0x8810, 0x0123_5667],
        };
        for (at, value) in FILTERS.into_iter().zip(filters) {
            self.link.write(at, value)?;
        }
        self.link.put(0x800, 1 << 0, 0)?;
        self.link.put(0x900, 1 << 0, 0)?;
        self.link.put(0x954, 1 << 19, 1)?;
        self.link.put(0x954, 0xF << 24, 0xA)
    }

    /// Whether the clocks of the chip itself are heard in a channel: only in the last two.
    fn is_disturbed(&mut self, number: u8) -> Result<bool, L::Error> {
        const ALONE: u32 = 0xCCF0_00C0;
        const TOGETHER: u32 = 0xCCC0_00C0;
        const BEGINS: u32 = 0x40_0000;
        const HEARD: u16 = 0x8B4;
        const TOO_MUCH: u32 = 0x16;
        let place = match number {
            13 => 0xFCCD,
            14 => 0xFF9A,
            _ => return Ok(false),
        };
        self.link.write(WIRES, ALONE)?;
        self.link.write(LISTENS_AT, place)?;
        self.link.write(LISTENS_AT, BEGINS | place)?;
        self.link.sleep(30);
        let heard = self.link.read(HEARD)?;
        self.link.write(LISTENS_AT, place)?;
        self.link.write(WIRES, TOGETHER)?;
        Ok(heard >= TOO_MUCH)
    }

    /// What is heard where the disturbance is does not count.
    fn avoid_disturbance(&mut self, number: Option<u8>) -> Result<(), L::Error> {
        const FILTER: u16 = 0xC40;
        const PLACES: [u16; 4] = [0xD40, 0xD44, 0xD48, 0xD4C];
        let (which, places) = match number {
            Some(13) => (0x0B, [0x0400_0000, 0, 0, 0]),
            Some(_) => (0x05, [0, 0, 0, 0x0008_0000]),
            None => (0x1F, [0; 4]),
        };
        let does = u32::from(number.is_some());
        self.link.put(FILTER, 0x1F << 24, which)?;
        self.link.put(FILTER, 1 << 9, does)?;
        for (at, value) in PLACES.into_iter().zip(places) {
            self.link.write(at, value)?;
        }
        self.link.put(0xD2C, 1 << 28, does)
    }

    pub(crate) fn set_powers_8723d(&mut self, place: Place) -> Result<(), L::Error> {
        const OLD: [(u16, u32); 4] = [
            (0xE08, 0xFF << 8),
            (0x86C, 0xFF << 8),
            (0x86C, 0xFF << 16),
            (0x86C, 0xFF << 24),
        ];
        const FOURS: [(u8, u16); 4] = [
            (speed::SIX, 0xE00),
            (speed::TWENTY_FOUR, 0xE04),
            (speed::FASTER, 0xE10),
            (speed::FASTER + 4, 0xE14),
        ];
        for (own, (at, mask)) in (speed::ONE..).zip(OLD) {
            let power = self.power(0, own, place);
            self.link.put(at, mask, power.into())?;
        }
        for (first, at) in FOURS {
            let four: [u8; 4] = core::array::from_fn(|one| self.power(0, first + one as u8, place));
            self.link.write(at, u32::from_le_bytes(four))?;
        }
        Ok(())
    }

    /// How many times it has thought that it heard something: at 802.11b, and in all.
    pub(crate) fn count_mistakes_8723d(&mut self) -> Result<(u32, u32), L::Error> {
        const KEEPS: u32 = 1 << 31;
        const OLD: u16 = 0xA2C;
        const OLD_PARTS: [u32; 2] = [0b11 << 12, 0b11 << 14];
        const COUNTS: u32 = 2;
        let link = &mut self.link;
        // They stay still while they are read.
        link.change(0xC00, 0, KEEPS)?;
        link.change(0xD00, 0, KEEPS)?;
        link.change(OLD, 0, 1 << 12)?;
        link.change(OLD, 0, 1 << 14)?;
        let old = (link.read(0xA5C)? & 0xFF) + (link.read(0xA58)? >> 24 << 8);
        let both = |word: u32| (word & 0xFFFF) + (word >> 16);
        let rest = both(link.read(0xCF0)?)
            + (link.read(0xDA0)? >> 16)
            + both(link.read(0xDA4)?)
            + (link.read(0xDA8)? & 0xFFFF);
        // And they start again.
        for (at, bit) in [(0xC0C, 1 << 31), (0xD00, 1 << 27)] {
            link.change(at, 0, bit)?;
            link.change(at, bit, 0)?;
        }
        link.change(0xC00, KEEPS, 0)?;
        link.change(0xD00, KEEPS, 0)?;
        for part in OLD_PARTS {
            link.put(OLD, part, 0)?;
            link.put(OLD, part, COUNTS)?;
        }
        link.change(0xF14, 0, 1 << 16)?;
        link.change(0xF14, 1 << 16, 0)?;
        Ok((old, old + rest))
    }

    /// The radio finds its frequency again. Nothing goes out meanwhile.
    pub(crate) fn find_frequency(&mut self) -> Result<(), L::Error> {
        const SENDS_ALWAYS: u16 = 0xD03;
        const HOW: u8 = 0b111 << 4;
        const PAUSES: u16 = 0x522;
        const FINDS: u32 = 1 << 15;
        const PATIENCE: u64 = 1000;
        const EACH: u64 = 10;
        let how = self.link.read_byte(SENDS_ALWAYS)?;
        let is_sending = how & HOW != 0;
        match is_sending {
            true => self.link.write_byte(SENDS_ALWAYS, how & !HOW)?,
            false => self.link.write_byte(PAUSES, 0xFF)?,
        }
        let own = self.read_radio(0, inside::CHANNEL)?;
        self.write_radio(0, inside::CHANNEL, !0, own | FINDS)?;
        let start = self.link.now();
        while self.read_radio(0, inside::CHANNEL)? & FINDS != 0 {
            if self.link.now().saturating_sub(start) > PATIENCE {
                // It is not worse than it was.
                break;
            }
            self.link.sleep(EACH);
        }
        self.write_radio(0, inside::CHANNEL, !0, own)?;
        match is_sending {
            true => self.link.write_byte(SENDS_ALWAYS, how),
            false => self.link.write_byte(PAUSES, 0),
        }
    }

    /// It has nothing of 5 GHz.
    pub(crate) fn check_band<E>(&self, band: wifi::Band) -> Result<(), E> {
        match band == wifi::Band::Two || self.model.has_five() {
            true => Ok(()),
            false => Err(Failure::Nonsense),
        }
    }
}

/// How strongly it has heard something, in dBm.
pub(crate) fn signal(heard: &[u8; 32]) -> Option<i8> {
    const LEAST: i16 = -120;
    let own = i16::from(heard[1]);
    let power = match heard[0] & 0xF {
        0 => own - 97,
        1 => own - 110,
        _ => return None,
    };
    Some(power.clamp(LEAST, 0) as i8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_signal_is_worked_out() {
        let mut heard = [0; 32];
        let of = |heard: &mut [u8; 32], how, own| {
            (heard[0], heard[1]) = (how, own);
            signal(heard)
        };
        assert_eq!(of(&mut heard, 0x10, 40), Some(-57));
        assert_eq!(of(&mut heard, 1, 40), Some(-70));
        assert_eq!(of(&mut heard, 1, 255), Some(0));
        assert_eq!(of(&mut heard, 2, 40), None);
    }
}
