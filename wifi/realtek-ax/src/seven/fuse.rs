//! What is written in those of wifi 7 since they were made.

use crate::Failure;
use crate::card::{Card, Done};
use crate::fuse::Lock;
use crate::link::{Link, Way};
use crate::names::*;
use alloc::vec::Vec;

const EMPTY: u8 = 0xFF;
/// Of all that it has, which part is that of the radios, and how long it is.
const RADIO_PART: u32 = 1;
const RADIO_SIZE: usize = 0x240;

impl<L: Link> Card<L> {
    /// Which version it is, which it says better here than in its registers, and which signature its
    /// program has to have.
    pub fn read_seal(&mut self) -> Done<L> {
        const VERSION: u32 = 0x17C8;
        const PLACE: usize = 2;
        const UNKNOWN: u8 = 0xF;
        const LOCK: u32 = 0x1580;
        let cut = self.dump_seven(VERSION, 4)?[PLACE] >> 4;
        if cut != UNKNOWN {
            self.hal.cv = cut;
        }
        let bytes = self.dump_seven(LOCK, 4)?;
        let kind = u16::from_le_bytes([bytes[2], bytes[3]]);
        let lock = Lock::read(bytes[0], bytes[1], false).filter(|lock| lock.maker.is_some());
        self.lock = seal(kind).and_then(|seal| {
            Some(Lock {
                place: 0,
                seal,
                ..lock?
            })
        });
        Ok(())
    }

    /// Everything that is written in it. Its program has to be working.
    pub fn read_fuse_seven(&mut self) -> Done<L> {
        const LOADED: u32 = B_BE_AUTOLOAD_SUS;
        let chip = self.chip;
        self.efuse.valid = u32::from(self.read16(R_BE_SYS_WL_EFUSE_CTRL)?) & LOADED != 0;
        let written = self.dump_seven(0, chip.physical_efuse_size)?;
        let start = usize::from(chip.sec_ctrl_efuse_size);
        let map = put_together(&written, start).ok_or(Failure::Nonsense)?;
        self.take_radio(&map);
        self.read_own()?;
        let more = self.dump_seven(chip.phycap_addr, chip.phycap_size)?;
        self.take_trims(&more);
        Ok(())
    }

    /// Its address, which the chip leaves ready in some registers.
    fn read_own(&mut self) -> Done<L> {
        let start = match L::WAY {
            Way::Pci => 0x3104,
            Way::Usb => 0x4078,
        };
        let mut own = [0; 6];
        for (two, at) in own.as_chunks_mut().0.iter_mut().zip((start..).step_by(2)) {
            *two = self.read16(at)?.to_le_bytes();
        }
        self.own = (own != [0; 6] && own[0] & 1 == 0).then_some(own);
        Ok(())
    }

    fn take_radio(&mut self, map: &[u8]) {
        const POWERS: [usize; 2] = [0x10, 0x3A];
        const OLD: usize = 6;
        const TWO: usize = 5;
        const BETWEEN: usize = 7;
        const FIVE: usize = 14;
        const CRYSTAL: usize = 0xB9;
        const BOARD: usize = 0xCA;
        const HEAT: usize = 0xD0;
        // 802.11b, the others of 2.4 GHz, and the three parts of 5 GHz.
        const GAINS: [[usize; 5]; 2] = [
            [0xD5, 0xD4, 0xD6, 0xD7, 0xD8],
            [0xDA, 0xD9, 0xDB, 0xDC, 0xDD],
        ];
        const GAINS_OF_SIX: core::ops::Range<usize> = 0x1A8..0x1B8;
        let number = |byte: u8| byte as i8;
        for (radio, start) in POWERS.into_iter().enumerate() {
            let list = &map[start..];
            for (one, &byte) in self.tssi.tssi_cck[radio].iter_mut().zip(&list[..OLD]) {
                *one = number(byte);
            }
            let usual = list[OLD..OLD + TWO]
                .iter()
                .chain(&list[OLD + TWO + BETWEEN..][..FIVE]);
            for (one, &byte) in self.tssi.tssi_mcs[radio].iter_mut().zip(usual) {
                *one = number(byte);
            }
            self.tssi.thermal[radio] = map[HEAT + radio];
        }
        self.efuse.xtal_cap = map[CRYSTAL];
        self.efuse.rfe_type = map[BOARD];
        self.efuse.country_code = [number(map[0]), number(map[1])];

        // Those of 6 GHz are not used, but they say whether to believe the others.
        let all = || {
            let some = GAINS.iter().flatten().copied();
            some.chain(GAINS_OF_SIX).map(|at| map[at])
        };
        let is_written = all().any(|byte| byte != EMPTY) && all().any(|byte| byte != 0);
        self.efuse_gain.offset_valid = is_written;
        for (radio, places) in GAINS.into_iter().enumerate() {
            for (part, at) in places.into_iter().enumerate() {
                let byte = map[at];
                // The sign goes apart.
                let value = match byte & 0x80 {
                    0 => byte,
                    _ => (byte ^ 0x7F).wrapping_add(1),
                };
                self.efuse_gain.offset[radio][part] = number(value);
            }
        }
    }

    fn take_trims(&mut self, more: &[u8]) {
        const START: usize = 0x1700;
        const HEATS: [usize; 2] = [0x1706, 0x1733];
        const PUSHES: [usize; 2] = [0x1707, 0x1734];
        const OTHER_PUSHES: [usize; 2] = [0x1708, 0x1735];
        const IS_ABOVE: u8 = 1 << 6;
        const SIZE: u8 = 0x3F;
        let at = |place: usize| more.get(place - START).copied().unwrap_or(EMPTY);
        let trim = &mut self.pwr_trim;
        trim.pg_thermal_trim = true;
        for radio in [0, 1] {
            let heat = at(HEATS[radio]);
            if heat == EMPTY {
                trim.thermal_trim[radio] = 0;
                trim.pg_thermal_trim = false;
                break;
            }
            let size = heat & SIZE;
            trim.thermal_trim[radio] = if heat & IS_ABOVE != 0 {
                size
            } else {
                size.wrapping_neg()
            };
        }
        let is_measured = at(START) != EMPTY;
        trim.pg_pa_bias_trim = is_measured;
        trim.pad_bias_trim = [at(OTHER_PUSHES[0]), at(OTHER_PUSHES[1]), 0, 0];
        for radio in [0, 1] {
            trim.pa_bias_trim[radio] = at(PUSHES[radio]);
        }
    }

    /// What is written, as it is written: always by fours.
    fn dump_seven(&mut self, from: u32, size: u32) -> Done<L, Vec<u8>> {
        const TRIES: u32 = 5;
        const SOON: u32 = 5000;
        for _ in 0..TRIES {
            // Bluetooth, which is in the same chip, has to be awake.
            self.off(R_BE_WL_BT_PWR_CTRL, B_BE_BT_DISN_EN)?;
            self.poll(50, SOON, |card| {
                let state = card.get(R_BE_IC_PWR_STATE, B_BE_WHOLE_SYS_PWR_STE_MASK)?;
                Ok(state == MAC_AX_SYS_ACT)
            })?;
            let read = self.dump_open(from, size)?;
            self.on(R_BE_WL_BT_PWR_CTRL, B_BE_BT_DISN_EN)?;
            if let Some(read) = read {
                return Ok(read);
            }
        }
        Err(Failure::Silent)
    }

    fn dump_open(&mut self, from: u32, size: u32) -> Done<L, Option<Vec<u8>>> {
        const PATIENCE: u32 = 1_000_000;
        let is_first = u32::from(self.hal.cv) == CHIP_CAV;
        self.on8(R_BE_PMC_DBG_CTRL2, B_BE_SYSON_DIS_PMCR_BE_WRMSK as u8)?;
        if !is_first {
            self.on16(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_S as u16)?;
            self.wait(1000)?;
            self.on16(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_B as u16)?;
            self.off16(R_BE_SYS_ISO_CTRL, B_BE_ISO_EB2CORE as u16)?;
        }
        self.on(R_BE_EFUSE_CTRL_2_V1, B_BE_EF_BURST)?;

        let mut bytes = Vec::with_capacity(size as usize);
        for place in (from..from + size).step_by(4) {
            self.write(
                R_BE_EFUSE_CTRL,
                place << B_BE_EF_ADDR_MASK.trailing_zeros() & B_BE_EF_ADDR_MASK,
            )?;
            let is_ready = |card: &mut Self| Ok(card.read(R_BE_EFUSE_CTRL)? & B_BE_EF_RDY != 0);
            if self.poll(1, PATIENCE, is_ready)? != 0 {
                return Ok(None);
            }
            bytes.extend_from_slice(&self.read(R_BE_EFUSE_CTRL_1_V1)?.to_le_bytes());
        }

        if !is_first {
            self.on16(R_BE_SYS_ISO_CTRL, B_BE_ISO_EB2CORE as u16)?;
            self.off16(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_B as u16)?;
            self.wait(1000)?;
            self.off16(R_BE_SYS_ISO_CTRL, B_BE_PWC_EV2EF_S as u16)?;
        }
        self.off8(R_BE_PMC_DBG_CTRL2, B_BE_SYSON_DIS_PMCR_BE_WRMSK as u8)?;
        self.off(R_BE_EFUSE_CTRL_2_V1, B_BE_EF_BURST)?;
        Ok(Some(bytes))
    }
}

/// Which of the seals it has, if it has any. Each half of the number is checked against the other.
fn seal(kind: u16) -> Option<u32> {
    const SEALS: [u32; 2] = [0x800_0100, 0xC00_0180];
    let [form, place] = kind.to_le_bytes();
    let is_mirrored = form.reverse_bits() == form;
    let zeros = !form & 0xF;
    let (low, high) = (place & 0xF, place >> 4);
    if kind == !0 || !is_mirrored || zeros.count_ones() > 1 || low ^ high != 0xF {
        return None;
    }
    let group = match zeros {
        0 => 0,
        _ => zeros.trailing_zeros() as usize,
    };
    SEALS.get(group * 16 + usize::from(low)).copied()
}

/// The part of the radios. All of it is written in pieces, and the last one of each place is the one
/// that counts.
fn put_together(written: &[u8], start: usize) -> Option<Vec<u8>> {
    const PLACES: usize = 1 << 13;
    let mut map = Vec::new();
    map.resize(RADIO_SIZE, EMPTY);
    let mut at = start;
    while let Some(header) = written.get(at..).and_then(|rest| rest.first_chunk::<3>()) {
        if header.contains(&EMPTY) {
            break;
        }
        at += 3;
        let [high, middle, low] = header.map(u32::from);
        let header = high << 16 | middle << 8 | low;
        let (part, place) = (header >> 17 & 7, (header >> 4 & 0x1FFF) as usize);
        debug_assert!(place < PLACES);
        for two in 0..4 {
            if header & 1 << two != 0 {
                continue;
            }
            let bytes = written.get(at..at + 2)?;
            at += 2;
            let kept = map.get_mut(place * 8 + two * 2..place * 8 + two * 2 + 2);
            if let Some(kept) = kept.filter(|_| part == RADIO_PART) {
                kept.copy_from_slice(bytes);
            }
        }
    }
    Some(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn which_seal_it_has() {
        assert_eq!(seal(0xFFFF), None);
        assert_eq!(seal(0xF0FF), Some(0x800_0100));
        assert_eq!(seal(0xE1FF), Some(0xC00_0180));
        assert_eq!(seal(0xE1FE), None);
        assert_eq!(seal(0xE0FF), None);
        // The guide only knows the first two.
        assert_eq!(seal(0xD2FF), None);
    }

    #[test]
    fn what_is_written_is_put_in_its_place() {
        // The second pair of the radios' block 0x10 / 8, and one of another part.
        let mut written = vec![0; 4];
        let header = 1u32 << 17 | 2 << 4 | 0b1101;
        written.extend_from_slice(&header.to_be_bytes()[1..]);
        written.extend_from_slice(&[0x12, 0x34]);
        let header = 3u32 << 17 | 2 << 4 | 0b1110;
        written.extend_from_slice(&header.to_be_bytes()[1..]);
        written.extend_from_slice(&[0x56, 0x78]);
        written.extend_from_slice(&[EMPTY; 8]);
        let map = put_together(&written, 4).unwrap();
        assert_eq!(map[0x10..0x14], [EMPTY, EMPTY, 0x12, 0x34]);
        // Cut in the middle of a piece.
        assert!(put_together(&written[..8], 4).is_none());
    }
}
