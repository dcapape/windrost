//! What each chip has written inside since it was made: its address, which board it is on, and how its
//! radio was measured.

use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::older::{self, Amplifiers};
use crate::{Failure, Model, Result};
use alloc::vec::Vec;
use wifi::Mac;
use wifi_card::wide::Width;

/// What was measured of the power of one of its radios.
pub(crate) type Measured = [u8; 42];

/// What was found of each radio of an RTL8822C when it was measured, if it was.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Trims {
    pub warmth: [Option<u8>; 2],
    /// Its three parts of 2.4 GHz and its five of 5.
    pub power: Option<[[u8; 8]; 2]>,
    /// In 2.4 GHz and in 5.
    pub amplifiers: [[Option<u8>; 2]; 2],
}

impl Trims {
    pub const EMPTY: Self = Self {
        warmth: [None; 2],
        power: None,
        amplifiers: [[None; 2]; 2],
    };
}

#[derive(Clone, Debug)]
pub(crate) struct Fuse {
    pub board: u8,
    /// Those that the board of an older one has.
    pub amplifiers: Amplifiers,
    pub package: u8,
    pub crystal: u8,
    /// How warm each radio was when it was measured, if it is known.
    pub warmth: [Option<u8>; 2],
    /// Its power is corrected with how warm it is, and its gains can be measured.
    pub follows_warmth: bool,
    pub calibrates_gains: bool,
    pub trims: Trims,
    pub swings: [u8; 2],
    pub country: [u8; 2],
    pub measured: [Measured; 4],
    pub antennas: u8,
    /// How many things it can send at the same time.
    pub streams: u8,
    /// How wide its channel can be, and whether it may speak 802.11ac.
    pub width: Width,
    pub is_fastest: bool,
    /// Its Bluetooth has to be taken into account.
    pub has_bluetooth: bool,
    pub shares_antenna: bool,
    /// Of an RTL8723D: wifi goes through the second way out, and how its clocks are.
    pub is_second: bool,
    pub clocks: u8,
    /// By USB, it wants to go to the speed of USB 3 when it is told to.
    pub can_speed_up: bool,
    pub mac: Mac,
}

impl Fuse {
    pub const EMPTY: Self = Self {
        board: 0,
        amplifiers: Amplifiers::NONE,
        package: 0,
        crystal: 0,
        warmth: [None; 2],
        follows_warmth: true,
        calibrates_gains: true,
        trims: Trims::EMPTY,
        swings: [0; 2],
        country: [0xFF; 2],
        measured: [[0; 42]; 4],
        antennas: 1,
        streams: 1,
        width: Width::Eighty,
        is_fastest: true,
        has_bluetooth: false,
        shares_antenna: false,
        is_second: false,
        clocks: 0,
        can_speed_up: false,
        mac: [0; 6],
    };

    /// Whether 2.4 GHz goes through the part of Bluetooth.
    pub fn is_through_bluetooth(&self) -> bool {
        matches!(self.board, 0x2 | 0x4 | 0x7 | 0xA | 0xC | 0xF)
    }
}

const NOT_WRITTEN: u8 = 0xFF;

/// What its program says of the chip, which is sold with more or less in it.
struct Abilities {
    has_one_antenna: bool,
    /// It only sends one thing at a time.
    has_one_stream: bool,
    width: Width,
    is_fastest: bool,
}

/// How what is written is put together: in blocks of eight bytes, of which only the pairs that say
/// something are there, and the last one of each one is the one that counts.
#[derive(Default)]
struct Pieces {
    block: usize,
    /// The pairs that are missing, and how many bytes of the first one there already are.
    pairs: u8,
    half: bool,
    start: Option<u8>,
}

impl Pieces {
    /// Takes the next byte. False if it was the end.
    fn take(&mut self, byte: u8, whole: &mut [u8]) -> core::result::Result<bool, ()> {
        const IS_LONG: u8 = 0xF;
        if let Some(first) = self.start.take() {
            if byte == NOT_WRITTEN {
                return Ok(false);
            }
            self.begin((byte & 0xF0) >> 1 | first >> 5, byte & 0xF);
        } else if self.pairs == 0 {
            match byte {
                NOT_WRITTEN => return Ok(false),
                byte if byte & 0x1F == IS_LONG => self.start = Some(byte),
                byte => self.begin(byte >> 4, byte & 0xF),
            }
        } else {
            let pair = self.pairs.trailing_zeros() as usize;
            let at = self.block * 8 + pair * 2 + usize::from(self.half);
            *whole.get_mut(at).ok_or(())? = byte;
            if self.half {
                self.pairs &= self.pairs - 1;
            }
            self.half = !self.half;
        }
        Ok(true)
    }

    fn begin(&mut self, block: u8, missing: u8) {
        self.block = block.into();
        self.pairs = !missing & 0xF;
    }
}

/// How its crystal is, if it is not written.
fn usual_crystal(whole: &[u8]) -> Option<u8> {
    const CRYSTAL: usize = 0xB9;
    const USUAL: u8 = 0x20;
    (whole[CRYSTAL] == NOT_WRITTEN).then_some(USUAL)
}

impl<L: Link> Chip<L> {
    pub(crate) fn read_fuse(&mut self) -> Result<Fuse, L::Error> {
        if self.model.is_older() {
            return self.read_older_fuse();
        }
        if self.model == Model::Rtl8723d {
            return self.read_fuse_8723d();
        }
        if self.model.has_four() {
            return self.read_fuse_8814a();
        }
        let whole = self.read_whole()?;
        let abilities = self.read_abilities()?;
        let mut fuse = self.understand(&whole, abilities)?;
        self.check_board(&fuse)?;
        if self.model == Model::Rtl8822c {
            fuse.trims = self.read_trims()?;
        }
        Ok(fuse)
    }

    /// What it does not say has its usual numbers.
    fn read_fuse_8723d(&mut self) -> Result<Fuse, L::Error> {
        const KIND: usize = 0xC1;
        const ANTENNA: usize = 0xC3;
        const IS_SECOND: u8 = 1 << 6;
        const USUAL: [u8; 12] = [
            0x2D, 0x2D, 0x2D, 0x2D, 0x2D, 0x2D, 0x2D, 0x2D, 0x2D, 0x2D, 0x2D, 0x02,
        ];
        self.allow_reading(true)?;
        let whole = self.read_whole()?;
        self.allow_reading(false)?;
        let abilities = self.read_abilities()?;
        let mut fuse = self.understand(&whole, abilities)?;
        // All of them are alike, whatever board they say.
        fuse.board = 0;
        (fuse.antennas, fuse.streams) = (1, 1);
        (fuse.width, fuse.is_fastest) = (Width::Twenty, false);
        fuse.can_speed_up = false;
        fuse.crystal = usual_crystal(&whole).unwrap_or(fuse.crystal);
        let powers = &mut fuse.measured[0][..USUAL.len()];
        if powers.iter().all(|&one| one == NOT_WRITTEN) {
            powers.copy_from_slice(&USUAL);
        }
        fuse.has_bluetooth |= whole[KIND] == NOT_WRITTEN;
        let antenna = whole[ANTENNA];
        fuse.is_second = antenna != NOT_WRITTEN && antenna & IS_SECOND != 0;
        Ok(fuse)
    }

    /// Those with the small processor, and the one with four radios, do not let it be read without asking.
    fn allow_reading(&mut self, is_allowed: bool) -> Result<(), L::Error> {
        const ACCESS: u16 = 0xCF;
        const IS_ALLOWED: u8 = 0x69;
        const FUNCTIONS: u16 = 0x02;
        const READS: u16 = 1 << 12;
        const CLOCKS: u16 = 0x08;
        const FOR_READING: u16 = 1 << 5 | 1 << 1;
        if !is_allowed {
            return self.link.write_byte(ACCESS, 0);
        }
        self.link.write_byte(ACCESS, IS_ALLOWED)?;
        self.link.change_half(FUNCTIONS, 0, READS)?;
        self.link.change_half(CLOCKS, 0, FOR_READING)
    }

    fn read_older_fuse(&mut self) -> Result<Fuse, L::Error> {
        self.allow_reading(true)?;
        let whole = self.read_whole()?;
        let (antennas, width, is_fastest) = self.read_antennas()?;
        self.allow_reading(false)?;
        self.radios = antennas;
        let abilities = Abilities {
            has_one_antenna: antennas == 1,
            has_one_stream: antennas == 1,
            width,
            is_fastest,
        };
        let mut fuse = self.understand(&whole, abilities)?;
        fuse.crystal = usual_crystal(&whole).unwrap_or(fuse.crystal);
        let written = [whole[0xBC], whole[0xBD], whole[0xBF]];
        fuse.amplifiers = Amplifiers::read(self.model, written);
        let is_larger = self.model == Model::Rtl8812a;
        // The other one does not say it: all of them are alike.
        fuse.board = match is_larger {
            true => older::board(fuse.board, written),
            false => 0,
        };
        const WANTS_USB_3: u8 = 1 << 1;
        fuse.can_speed_up = is_larger && whole[0x08] & WANTS_USB_3 != 0;
        self.check_board(&fuse)?;
        Ok(fuse)
    }

    /// Byte by byte, until there is nothing else written.
    fn read_whole(&mut self) -> Result<Vec<u8>, L::Error> {
        const HOW: u16 = 0x30;
        const SELECT: u16 = 0x34;
        const POWER: u16 = 0x37;
        const IS_READ: u32 = 1 << 31;
        const PLACE: u32 = 0x3FF << 8;
        const PATIENCE: u64 = 1000;
        let traits = self.model.traits();
        self.link.change(SELECT, 0b11 << 8, 0)?;
        if self.model == Model::Rtl8822c {
            self.link.change_byte(0x29, 1 << 0, 0)?;
        } else if !self.model.is_older() && !self.model.has_four() {
            self.link.change_byte(POWER, 1 << 7, 0)?;
        }
        let how = self.link.read(HOW)? & !(IS_READ | PLACE | 0xFF);
        let mut whole = Vec::new();
        whole.resize(traits.whole, NOT_WRITTEN);
        let mut pieces = Pieces::default();
        for at in 0..traits.written - traits.protected {
            self.link.write(HOW, how | at << 8)?;
            self.link.until(HOW, IS_READ, IS_READ, PATIENCE)?;
            let byte = self.link.read_byte(HOW)?;
            let goes_on = pieces.take(byte, &mut whole);
            if !goes_on.map_err(|()| Failure::Nonsense)? {
                break;
            }
        }
        Ok(whole)
    }

    /// One of the bytes as they were written, which are not put together. `None` if it is not there.
    pub(crate) fn read_written(&mut self, at: u16) -> Result<Option<u8>, L::Error> {
        const HOW: u16 = 0x30;
        const IS_READ: u32 = 1 << 31;
        const PLACE: u32 = 0x3FF << 8;
        self.link.put(HOW, PLACE, at.into())?;
        self.link.change(HOW, IS_READ, 0)?;
        match self.link.until(HOW, IS_READ, IS_READ, 100) {
            Err(Failure::Silent) => return Ok(None),
            result => result?,
        }
        let byte = self.link.read_byte(HOW)?;
        Ok(Some(byte).filter(|&byte| byte != NOT_WRITTEN))
    }

    fn read_trims(&mut self) -> Result<Trims, L::Error> {
        const WARMTH: [u16; 2] = [0x1EF, 0x1B0];
        const TWO: [u16; 3] = [0x1D4, 0x1EE, 0x1D2];
        const FIVE: [[u16; 5]; 2] = [
            [0x1EC, 0x1E8, 0x1E4, 0x1E0, 0x1DC],
            [0x1EB, 0x1E7, 0x1E3, 0x1DF, 0x1DB],
        ];
        const AMPLIFIERS: [[u16; 2]; 2] = [[0x1D6, 0x1D5], [0x1D8, 0x1D7]];
        let mut trims = Trims::default();
        for (one, at) in trims.warmth.iter_mut().zip(WARMTH) {
            let value = self.read_written(at)?;
            *one = value.map(|value| value >> 1 & 0b111 | (value & 1) << 3);
        }
        let mut power = [[0; 8]; 2];
        let mut has_any = false;
        for (which, at) in TWO.into_iter().enumerate() {
            if let Some(both) = self.read_written(at)? {
                (power[0][which], power[1][which]) = (both & 0xF, both >> 4);
                has_any = true;
            }
        }
        for (own, places) in power.iter_mut().zip(FIVE) {
            for (one, at) in own[TWO.len()..].iter_mut().zip(places) {
                if let Some(value) = self.read_written(at)? {
                    *one = value & 0x1F;
                    has_any = true;
                }
            }
        }
        trims.power = has_any.then_some(power);
        for (own, places) in trims.amplifiers.iter_mut().zip(AMPLIFIERS) {
            for (one, at) in own.iter_mut().zip(places) {
                *one = self.read_written(at)?.map(|value| value & 0xF);
            }
        }
        Ok(trims)
    }

    /// Its program does not say what it can do: all of them can do the same. Some of them are sold with
    /// three streams, but two are enough here.
    fn read_fuse_8814a(&mut self) -> Result<Fuse, L::Error> {
        const IS_NOT_SAID: u8 = 1 << 7;
        const WANTS_USB_3: u8 = 1 << 4;
        const HAS_FOUR: u8 = 4;
        self.allow_reading(true)?;
        let whole = self.read_whole()?;
        self.allow_reading(false)?;
        let abilities = Abilities {
            has_one_antenna: false,
            has_one_stream: false,
            width: Width::Eighty,
            is_fastest: true,
        };
        let mut fuse = self.understand(&whole, abilities)?;
        (fuse.antennas, fuse.streams) = (HAS_FOUR, 2);
        fuse.has_bluetooth = false;
        fuse.crystal = usual_crystal(&whole).unwrap_or(fuse.crystal);
        fuse.can_speed_up = whole[0x0E] & WANTS_USB_3 != 0;
        if fuse.board & IS_NOT_SAID != 0 {
            fuse.board = match L::WAY {
                Way::Pci => 0,
                Way::Usb => 1,
            };
        }
        self.check_board(&fuse)?;
        Ok(fuse)
    }

    /// Its program has left written what this chip can do.
    fn read_abilities(&mut self) -> Result<Abilities, L::Error> {
        const NEWS: u16 = 0x1A0;
        const ABILITIES: u8 = 0x19;
        if self.link.read_byte(NEWS)? != ABILITIES {
            return Err(Failure::Nonsense);
        }
        // The second number of what comes after two bytes.
        let count = self.link.read_byte(NEWS + 2 + 6)?;
        let kind = self.link.read_byte(NEWS + 2 + 7)? >> 2 & 0b11;
        self.link.write_byte(NEWS, 0)?;
        Ok(Abilities {
            has_one_antenna: count >> 5 == 1,
            has_one_stream: count >> 3 & 0b11 == 1,
            width: match count & 0b111 {
                0 | 7 => Width::Eighty,
                6 => Width::Forty,
                _ => Width::Twenty,
            },
            is_fastest: matches!(kind, 0 | 3),
        })
    }

    fn understand(&self, whole: &[u8], abilities: Abilities) -> Result<Fuse, L::Error> {
        const POWERS: usize = 0x10;
        let or_zero = |at: usize| match whole[at] {
            NOT_WRITTEN => 0,
            value => value,
        };
        let measured = |radio: usize| {
            let own = &whole[POWERS + radio * 42..];
            *own.first_chunk().expect("there is room for four")
        };
        let option = whole[0xCA];
        let mut measured = [0, 1, 2, 3].map(measured);
        let (mut board, mut package) = (option, 0);
        if self.model == Model::Rtl8821c {
            const OF_TWO: usize = 18;
            (board, package) = (option & 0x1F, option >> 5 & 1);
            if matches!(board, 2 | 4) {
                let [first, second, ..] = &mut measured;
                first[..OF_TWO].copy_from_slice(&second[..OF_TWO]);
            }
        }
        let traits = self.model.traits();
        let [by_pci, by_usb] = traits.mac_at;
        let at = match L::WAY {
            Way::Pci => by_pci,
            Way::Usb => by_usb,
        };
        let mut mac: Mac = whole[at..at + 6].try_into().expect("they are six");
        if mac == [0; 6] || mac[0] & 1 != 0 {
            // Some cheap ones come without it.
            mac = self.spare;
        }
        const BLUETOOTH: u8 = 0x20;
        Ok(Fuse {
            board,
            amplifiers: Amplifiers::NONE,
            package,
            crystal: or_zero(0xB9) & traits.crystal,
            warmth: match self.model {
                Model::Rtl8822c => [0xD0, 0xD1],
                _ => [0xBA; 2],
            }
            .map(|at| Some(whole[at]).filter(|&one| one != NOT_WRITTEN)),
            follows_warmth: self.model != Model::Rtl8822c || or_zero(0xC8) >> 4 == 0,
            calibrates_gains: !(4..8).contains(&(or_zero(0xC8) >> 4)),
            trims: Trims::default(),
            swings: [or_zero(0xC6), or_zero(0xC7)],
            country: [whole[0xCB], whole[0xCC]],
            measured,
            antennas: if abilities.has_one_antenna {
                1
            } else {
                self.radios
            },
            streams: if abilities.has_one_antenna || abilities.has_one_stream {
                1
            } else {
                self.radios
            },
            width: abilities.width,
            is_fastest: abilities.is_fastest,
            has_bluetooth: or_zero(0xC1) & 0xE0 == BLUETOOTH,
            shares_antenna: whole[0xC3] & 1 != 0,
            is_second: false,
            clocks: whole[0x04],
            can_speed_up: whole[0x06] & 1 << 7 != 0,
            mac,
        })
    }

    /// Each board has its numbers, and with those of another one it could be damaged.
    fn check_board(&self, fuse: &Fuse) -> Result<(), L::Error> {
        match self.model.traits().boards.contains(&fuse.board) {
            true => Ok(()),
            false => Err(Failure::Model(fuse.board.into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_put_together() {
        let mut whole = [NOT_WRITTEN; 256];
        let mut pieces = Pieces::default();
        // Block 1, only its second pair; block 17, the first and the last one; and block 1 again.
        let written = [
            0x1D, 1, 2, // short
            0x2F, 0x26, 3, 4, 5, 6, // long: 17 = 1 + 2 * 8
            0x1D, 7, 8, 0xFF,
        ];
        let read = written.map(|byte| pieces.take(byte, &mut whole));
        assert_eq!(read.iter().position(|one| *one == Ok(false)), Some(12));
        assert_eq!(whole[8..16], [0xFF, 0xFF, 7, 8, 0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(whole[136..144], [3, 4, 0xFF, 0xFF, 0xFF, 0xFF, 5, 6]);
    }
}
