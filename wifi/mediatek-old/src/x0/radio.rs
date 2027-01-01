//! The radio of the MT76x0: its registers, which are apart from the others, and how it is tuned.

use super::fuse::{POWERS, Written};
use super::tables::{BANDS, CHANNELS, FIVE, LISTENS_IN, OUTSIDE, TWO, WIDTHS};
use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::mac::register;
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi::Band;
use wifi_card::wide::{Place, Width};

/// In which bands and widths something is written.
pub(super) mod kind {
    pub const TWO: u16 = 0x100;
    pub const FIVE: u16 = 0x200;
    /// In `LISTENS_IN`. In `WIDTHS`, the width is a number, the same one that its program is told.
    pub const TWENTY: u16 = 1 << 0;
    pub const FORTY: u16 = 1 << 1;
    pub const EIGHTY: u16 = 1 << 3;
}

/// Something of the radio: the bank and the register.
type Spot = (u8, u8);

pub(super) const CALIBRATES: Spot = (0, 4);

/// Of the sender, and of each channel.
pub(super) const POWER: u32 = 0x13B0;
pub(super) const CORRECTS: u32 = 0x13B4;
pub(super) const HEARS: u32 = 0x2300;
pub(super) const GAIN: u32 = 0x2320;
pub(super) const SPEAKS: u32 = 0x2714;

/// What is said to the chip of a width.
pub(super) fn number(width: Width) -> u8 {
    match width {
        Width::Twenty => 0,
        Width::Forty => 1,
        Width::Eighty => 2,
    }
}

impl<L: Link> Chip<L> {
    /// Writes in the radio. By USB its program does it, many at once; by PCI, this computer.
    pub(super) fn set_radio_all(&mut self, all: &[(u8, u8, u8)]) -> Result<(), L::Error> {
        const MOST: usize = 24;
        if L::WAY == Way::Pci {
            return all.iter().try_for_each(|&one| self.set_radio_now(one));
        }
        let count = all.len().div_ceil(MOST);
        for (at, part) in (1..).zip(all.chunks(MOST)) {
            let mut data = [0; MOST * 8];
            for (pair, &(bank, register, value)) in data.as_chunks_mut::<8>().0.iter_mut().zip(part)
            {
                let [place, number] = pair.as_chunks_mut::<4>().0 else {
                    continue;
                };
                *place = spot((bank, register)).to_le_bytes();
                number[0] = value;
            }
            // Only the last one is waited for.
            self.write_radio(&data[..part.len() * 8], at == count)?;
        }
        Ok(())
    }

    pub(super) fn set_spot(&mut self, (bank, register): Spot, value: u8) -> Result<(), L::Error> {
        self.set_radio_all(&[(bank, register, value)])
    }

    pub(super) fn spot(&mut self, at: Spot) -> Result<u8, L::Error> {
        if L::WAY == Way::Usb {
            return self.read_radio(spot(at));
        }
        self.wait_for_radio()?;
        self.link.write(DOOR, IS_BUSY | place(at))?;
        let value = self.wait_for_radio()?;
        if value & WHERE != place(at) {
            return Err(Failure::Nonsense);
        }
        Ok(value as u8)
    }

    /// Changes some of the bits.
    pub(super) fn change_spot(&mut self, at: Spot, cleared: u8, set: u8) -> Result<(), L::Error> {
        let value = self.spot(at)? & !cleared | set;
        self.set_spot(at, value)
    }

    fn set_radio_now(&mut self, (bank, register, value): (u8, u8, u8)) -> Result<(), L::Error> {
        const WRITES: u32 = 1 << 30;
        let kept = self.wait_for_radio()? & !(WHERE | 0xFF);
        let about = place((bank, register)) | u32::from(value);
        self.link.write(DOOR, kept | IS_BUSY | WRITES | about)
    }

    fn wait_for_radio(&mut self) -> Result<u32, L::Error> {
        const TRIES: u32 = 1000;
        for _ in 0..TRIES {
            let value = self.link.read(DOOR)?;
            if value & IS_BUSY == 0 {
                return Ok(value);
            }
            self.link.pause(1)?;
        }
        Err(Failure::Silent)
    }

    /// Tunes the radio to a channel. When it is only going to look there, it is not adjusted so well.
    pub(crate) fn tune_single(&mut self, place: Place, is_search: bool) -> Result<(), L::Error> {
        let (band, center) = (place.channel.band, place.center());
        let is_two = band == Band::Two;
        let known = CHANNELS.iter().find(|one| one.0 == center);
        let Some(known) = known.filter(|one| (one.1 & kind::TWO != 0) == is_two) else {
            return Err(Failure::Nonsense);
        };
        if !self.has(band) {
            return Err(Failure::Nonsense);
        }
        self.hears = Written(&self.fuse).hears(band, center);
        self.set_width(number(place.width))?;
        self.set_piece(place)?;
        self.set_band(band)?;
        self.set_channel(known)?;
        self.set_way(place, known.1)?;
        self.set_sender(band, known.1)?;
        self.set_listening(place)?;
        self.calibrate_oscillator(center)?;
        // What it measures has to have the rest of the chip working.
        self.go_on()?;
        if is_search {
            self.calibrate_offset(true)?;
        }
        self.link.pause(1000)?;
        self.set_power(place)?;
        let times = if is_two { 0x33A4_100A } else { 0x33A4_1010 };
        self.link.write(register::TIMES, times)?;
        if is_search {
            return Ok(());
        }
        self.adjust_single(place)
    }

    /// Where its own channel is inside the whole.
    fn set_piece(&mut self, place: Place) -> Result<(), L::Error> {
        const BANDS: u32 = 0x132C;
        const SENDS: u32 = 0x2700;
        const ORDER: u32 = 0x141C;
        let piece = u32::from(place.piece() & 0b11);
        self.link.put(BANDS, 1 << 0, piece & 1)?;
        self.link.put(HEARS, 0b11 << 8, piece)?;
        self.link.put(SENDS, 0b11, piece)?;
        // In which order it listens to the pieces before it speaks.
        let order = [0x1E4, 0x2E1, 0x41E, 0x81B][piece as usize];
        self.link.put(ORDER, 0xFFF, order)
    }

    fn set_band(&mut self, band: Band) -> Result<(), L::Error> {
        const BANDS: u32 = 0x132C;
        const IS_FIVE: u32 = 1 << 1;
        const IS_TWO: u32 = 1 << 2;
        const FIRST: [Spot; 2] = [(5, 0), (6, 0)];
        let (all, first, is_band, not_band, gain, correction) = match band {
            Band::Two => (
                &TWO[..],
                [0x45, 0x44],
                IS_TWO,
                IS_FIVE,
                0x0005_0007,
                0x003E_0002,
            ),
            _ => (
                &FIVE[..],
                [0x44, 0x45],
                IS_FIVE,
                IS_TWO,
                0x0000_0005,
                0x0101_0102,
            ),
        };
        self.set_radio_all(all)?;
        for (at, value) in FIRST.into_iter().zip(first) {
            self.set_spot(at, value)?;
        }
        self.link.change(BANDS, not_band, is_band)?;
        self.link.write(0x13C8, gain)?;
        self.link.write(0x13A0, correction)
    }

    /// The oscillator: from what it divides and by how much.
    fn set_channel(&mut self, known: &(u8, u16, bool, [u8; 13])) -> Result<(), L::Error> {
        const RESETS: u8 = 1 << 7;
        const HIGHEST: u8 = 1 << 0;
        const LOWEST: u8 = 0b11;
        let &(_, _, is_fine, values) = known;
        let [
            r37,
            r36,
            r35,
            r34,
            r33,
            r32,
            r31,
            r30,
            r29,
            r28,
            r27,
            r26,
            r24,
        ] = values;
        self.set_radio_all(&[
            (0, 37, r37),
            (0, 36, r36),
            (0, 35, r35),
            (0, 34, r34),
            (0, 33, r33),
            (0, 32, r32),
            (0, 31, r31),
        ])?;
        let before = self.spot((0, 30))?;
        let r30 = if is_fine {
            self.set_radio_all(&[(0, 30, before & !RESETS), (0, 30, before | RESETS)])?;
            r30 | RESETS
        } else {
            self.set_spot((0, 30), before & !RESETS | r30 & RESETS)?;
            r30
        };
        let fine = self.spot((0, 28))? & LOWEST;
        self.set_radio_all(&[
            (0, 30, r30 & !HIGHEST | before & HIGHEST),
            (0, 29, r29),
            (0, 30, r30),
            (0, 28, r28 & !LOWEST | fine),
            (0, 26, r26),
            (0, 27, r27),
            (0, 28, r28),
        ])?;
        self.change_spot((0, 24), LOWEST, r24)
    }

    /// What changes with the width, and with the part of the band.
    fn set_way(&mut self, place: Place, part: u16) -> Result<(), L::Error> {
        let all = in_width(place.width, part).chain(in_part(&BANDS, part));
        self.set_picked(all)
    }

    /// The last amplifier of what is sent, inside or outside.
    fn set_sender(&mut self, band: Band, part: u16) -> Result<(), L::Error> {
        const AMPLIFIERS: u32 = 0x518;
        const FIVE: u32 = 1 << 2;
        const TWO: u32 = 1 << 3;
        let (own, about, kept) = match band {
            Band::Two => (TWO, 0x6370_7400, 0x8964_00FF),
            _ => (FIVE, 0x686A_7800, 0x8904_00FF_u32),
        };
        self.link.change(AMPLIFIERS, FIVE | TWO, 0)?;
        if self.fuse.has_sender_outside(band) {
            self.link.change(AMPLIFIERS, 0, own)?;
            self.set_picked(in_part(&OUTSIDE, part))?;
        }
        self.link.write(0x13A8, about)?;
        self.link.change(CORRECTS, !kept, 0)
    }

    pub(super) fn set_picked(
        &mut self,
        all: impl Iterator<Item = (u8, u8, u8)>,
    ) -> Result<(), L::Error> {
        let all: Vec<_> = all.collect();
        self.set_radio_all(&all)
    }

    /// How what is heard is turned into bits.
    fn set_listening(&mut self, place: Place) -> Result<(), L::Error> {
        const CORE: u32 = 0x2004;
        /// In Japan, where only 802.11b is allowed there.
        const IS_LAST: u32 = 1 << 5;
        let (band, center) = (place.channel.band, place.center());
        let is_last = band == Band::Two && center == 14;
        let (cleared, set) = if is_last { (0, IS_LAST) } else { (IS_LAST, 0) };
        self.link.change(CORE, cleared, set)?;
        // What is outside already amplifies, in halves of dB here.
        let outside = u32::from(Written(&self.fuse).gain(band, center)) * 2;
        for (at, value) in listening(band, place.width) {
            let value = match at {
                GAIN => {
                    let gain = (value >> 8 & 0xFF).saturating_sub(outside);
                    value & !0xFF00 | gain << 8
                }
                _ => value,
            };
            self.link.write(at, value)?;
        }
        Ok(())
    }

    /// The power of the channel, and what each speed adds to it.
    fn set_power(&mut self, place: Place) -> Result<(), L::Error> {
        const MOST: u32 = 0x2F2F << 16;
        let band = place.channel.band;
        let own = Written(&self.fuse);
        let power = own.power(band, place.center());
        let powers = own.powers(band, place.width);
        self.link.change(POWER, 0x3F3F, MOST | u32::from(power))?;
        for ((at, _), value) in POWERS.into_iter().zip(powers) {
            self.link.write(at, value)?;
        }
        // What the heat asks for is another thing in each band.
        self.follow_heat_of_power(place)
    }
}

/// Through where the registers of the radio are reached.
const DOOR: u32 = 0x500;
const IS_BUSY: u32 = 1 << 31;
const WHERE: u32 = 0x3_FF00;

fn place((bank, register): Spot) -> u32 {
    u32::from(bank & 0b111) << 15 | u32::from(register & 0x7F) << 8
}

/// How its program is told a place of the radio, and not one of the chip.
fn spot((bank, register): Spot) -> u32 {
    1 << 31 | u32::from(bank) << 16 | u32::from(register)
}

pub(super) fn listening(band: Band, width: Width) -> impl Iterator<Item = (u32, u32)> {
    let band = if band == Band::Two {
        kind::TWO
    } else {
        kind::FIVE
    };
    let width = match width {
        Width::Twenty => kind::TWENTY,
        Width::Forty => kind::FORTY,
        Width::Eighty => kind::EIGHTY,
    };
    let own = band | width;
    let all = LISTENS_IN.iter().filter(move |one| one.0 & own == own);
    all.map(|&(_, at, value)| (at.into(), value))
}

/// Those of `WIDTHS`: some are the same in both bands.
pub(super) fn in_width(width: Width, part: u16) -> impl Iterator<Item = (u8, u8, u8)> {
    let width = u16::from(number(width));
    let is_own =
        move |kind: u16| kind & 0xFF == width && (kind == width || kind & !0xFF & part != 0);
    let all = WIDTHS.iter().filter(move |one| is_own(one.0));
    all.map(|&(_, bank, register, value)| (bank, register, value))
}

pub(super) fn in_part(
    all: &'static [(u16, u8, u8, u8)],
    part: u16,
) -> impl Iterator<Item = (u8, u8, u8)> {
    let all = all.iter().filter(move |one| one.0 & part != 0);
    all.map(|&(_, bank, register, value)| (bank, register, value))
}
