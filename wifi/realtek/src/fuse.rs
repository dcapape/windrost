//! What each chip has written inside since it was made: its address, which board it is on, and how its
//! radio was measured.

use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::{Failure, Model, Result};
use alloc::vec::Vec;
use wifi::Mac;

/// What was measured of the power of one of its radios.
pub(crate) type Measured = [u8; 42];

#[derive(Clone, Debug)]
pub(crate) struct Fuse {
    pub board: u8,
    pub package: u8,
    pub crystal: u8,
    /// How warm it was when it was measured, if it is known.
    pub warmth: Option<u8>,
    pub swings: [u8; 2],
    pub country: [u8; 2],
    pub measured: [Measured; 2],
    pub antennas: u8,
    /// How many things it can send at the same time.
    pub streams: u8,
    /// Its Bluetooth has to be taken into account.
    pub has_bluetooth: bool,
    pub shares_antenna: bool,
    pub mac: Mac,
}

impl Fuse {
    pub const EMPTY: Self = Self {
        board: 0,
        package: 0,
        crystal: 0,
        warmth: None,
        swings: [0; 2],
        country: [0xFF; 2],
        measured: [[0; 42]; 2],
        antennas: 1,
        streams: 1,
        has_bluetooth: false,
        shares_antenna: false,
        mac: [0; 6],
    };

    /// Whether 2.4 GHz goes through the part of Bluetooth.
    pub fn is_through_bluetooth(&self) -> bool {
        matches!(self.board, 0x2 | 0x4 | 0x7 | 0xA | 0xC | 0xF)
    }
}

const NOT_WRITTEN: u8 = 0xFF;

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

impl<L: Link> Chip<L> {
    pub(crate) fn read_fuse(&mut self) -> Result<Fuse, L::Error> {
        let whole = self.read_whole()?;
        let has_one_antenna = self.read_abilities()?;
        let fuse = self.understand(&whole, has_one_antenna)?;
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
        const PROTECTED: u32 = 96;
        const PATIENCE: u64 = 1000;
        let (written, size) = match self.model {
            Model::Rtl8821c => (512, 512),
            Model::Rtl8822b => (1024, 768),
        };
        self.link.change(SELECT, 0b11 << 8, 0)?;
        self.link.change_byte(POWER, 1 << 7, 0)?;
        let how = self.link.read(HOW)? & !(IS_READ | PLACE | 0xFF);
        let mut whole = Vec::new();
        whole.resize(size, NOT_WRITTEN);
        let mut pieces = Pieces::default();
        for at in 0..written - PROTECTED {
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

    /// Its program has left written what this chip can do. Returns whether it only uses one antenna,
    /// and whether it only sends one thing at a time.
    fn read_abilities(&mut self) -> Result<[bool; 2], L::Error> {
        const NEWS: u16 = 0x1A0;
        const ABILITIES: u8 = 0x19;
        if self.link.read_byte(NEWS)? != ABILITIES {
            return Err(Failure::Nonsense);
        }
        // The second number of what comes after two bytes.
        let count = self.link.read_byte(NEWS + 2 + 6)?;
        self.link.write_byte(NEWS, 0)?;
        Ok([count >> 5 == 1, count >> 3 & 0b11 == 1])
    }

    fn understand(
        &self,
        whole: &[u8],
        [has_one_antenna, has_one_stream]: [bool; 2],
    ) -> Result<Fuse, L::Error> {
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
        let mut measured = [measured(0), measured(1)];
        let (mut board, mut package) = (option, 0);
        if self.model == Model::Rtl8821c {
            const OF_TWO: usize = 18;
            (board, package) = (option & 0x1F, option >> 5 & 1);
            if matches!(board, 2 | 4) {
                let [first, second] = &mut measured;
                first[..OF_TWO].copy_from_slice(&second[..OF_TWO]);
            }
        }
        let at = match L::WAY {
            Way::Pci => 0xD0,
            Way::Usb => 0x107,
        };
        let mac: Mac = whole[at..at + 6].try_into().expect("they are six");
        if mac == [0; 6] || mac[0] & 1 != 0 {
            return Err(Failure::Nonsense);
        }
        const BLUETOOTH: u8 = 0x20;
        Ok(Fuse {
            board,
            package,
            crystal: or_zero(0xB9) & 0x3F,
            warmth: Some(whole[0xBA]).filter(|&one| one != NOT_WRITTEN),
            swings: [or_zero(0xC6), or_zero(0xC7)],
            country: [whole[0xCB], whole[0xCC]],
            measured,
            antennas: if has_one_antenna { 1 } else { self.radios },
            streams: if has_one_antenna || has_one_stream {
                1
            } else {
                self.radios
            },
            has_bluetooth: or_zero(0xC1) & 0xE0 == BLUETOOTH,
            shares_antenna: whole[0xC3] & 1 != 0,
            mac,
        })
    }

    /// Each board has its numbers, and with those of another one it could be damaged.
    fn check_board(&self, fuse: &Fuse) -> Result<(), L::Error> {
        let is_known = match self.model {
            Model::Rtl8821c => matches!(fuse.board, 0 | 2 | 4 | 6),
            Model::Rtl8822b => matches!(fuse.board, 2 | 3 | 5),
        };
        match is_known {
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
