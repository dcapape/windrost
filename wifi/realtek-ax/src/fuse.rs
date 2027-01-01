//! What each card has written inside since it was made: its address, how strongly it has to send so that
//! it comes out as it should, and how its receiver errs.

use crate::Failure;
use crate::card::{Card, Done};
use crate::link::{Link, Way};
use crate::names::*;
use alloc::vec;
use alloc::vec::Vec;

/// Which signature the program has to have, in the cards that only take one with it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Lock {
    /// Its place, in the files with only a few.
    pub place: usize,
    /// Who made it, in the others.
    pub maker: Option<Maker>,
    /// The seal of its chip, in those of wifi 7.
    pub seal: u32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Maker {
    pub kind: Option<usize>,
    pub number: usize,
    pub key: usize,
}

impl Lock {
    pub fn read(first: u8, second: u8, is_8852b: bool) -> Option<Self> {
        const NOBODY: [u8; 2] = [0xFF; 2];
        if [first, second] == NOBODY {
            return None;
        }
        let place = match (first, second & 0x7F) {
            (0xFF, 0x7F) => Some(0),
            (0xFF, 0x6E) => Some(1),
            _ => None,
        };
        let special = is_8852b && [first, second] == [0xFF, 0x6E];
        let kind = match first & 0xF {
            _ if special => Some(Some(1)),
            0xC => Some(Some(0)),
            0xA => Some(Some(1)),
            0x9 => Some(Some(2)),
            0x6 => Some(Some(3)),
            0xF => Some(None),
            _ => None,
        };
        let maker = kind.map(|kind| Maker {
            kind,
            number: match special {
                true => 0,
                false => usize::from(0x1F - (first >> 4 | (second >> 6 & 1) << 4)),
            },
            key: if special {
                0
            } else {
                usize::from(0xF - (second & 0xF))
            },
        });
        if place.is_none() && maker.is_none() {
            return None;
        }
        Some(Self {
            place: place.unwrap_or(0),
            maker,
            seal: 0,
        })
    }
}

/// The nibbles of a byte, which go from -8 to 7.
fn halves(byte: u8) -> [i8; 2] {
    [byte as i8 >> 4, (byte << 4) as i8 >> 4]
}

const RADIOS: [usize; 2] = [0, 1];

impl<L: Link> Card<L> {
    pub fn read_lock(&mut self) -> Done<L> {
        const PLACE: u32 = 0x5EC;
        if self.chip.is_seven() {
            return self.read_seal();
        }
        let bytes = self.dump(PLACE, 2, false)?;
        let is_8852b = self.chip.chip_id == RTL8852B;
        self.lock = Lock::read(bytes[0], bytes[1], is_8852b);
        Ok(())
    }

    /// Everything that is written in it. Its program has to be working.
    pub fn read_fuse(&mut self) -> Done<L> {
        const LOADED: u16 = B_AX_AUTOLOAD_SUS as u16;
        let chip = self.chip;
        if chip.is_seven() {
            return self.read_fuse_seven();
        }
        self.efuse.valid = self.read16(R_AX_SYS_WL_EFUSE_CTRL)? & LOADED != 0;
        let written = self.dump(0, chip.physical_efuse_size, false)?;
        let size = chip.logical_efuse_size as usize;
        let kept = usize::from(chip.sec_ctrl_efuse_size);
        let mut map = put_together(&written, size, kept).ok_or(Failure::Nonsense)?;
        if chip.dav_phy_efuse_size != 0 {
            let written = self.dump(0, chip.dav_phy_efuse_size, true)?;
            let size = chip.dav_log_efuse_size as usize;
            map.extend(put_together(&written, size, kept).ok_or(Failure::Nonsense)?);
        }
        self.take_map(&map)?;
        let more = self.dump(chip.phycap_addr, chip.phycap_size, false)?;
        self.take_more(&more)
    }

    fn take_map(&mut self, map: &[u8]) -> Done<L> {
        // The usual speeds of each radio, and among them the ten of 5 GHz.
        const POWERS: [usize; 2] = [0x210, 0x23A];
        const OLD: usize = 6;
        const TWO: usize = 5;
        const BETWEEN: usize = 7;
        const FIVE: usize = 14;
        const CRYSTAL: usize = 0x2B9;
        const BOARD: usize = 0x2CA;
        const COUNTRY: usize = 0x2CB;
        const HEAT: usize = 0x2D0;
        // 802.11b, the others of 2.4 GHz, and the three parts of 5 GHz.
        const GAINS: [usize; 5] = [0x2D6, 0x2D4, 0x2D8, 0x2DA, 0x2DC];
        const OWN: usize = 0x400;
        let chip = self.chip;
        let by_usb = match chip.chip_id {
            RTL8852A => 0x38,
            _ => 0x88,
        };
        let own = OWN
            + match L::WAY {
                Way::Pci => 0,
                Way::Usb => by_usb,
            };
        let own = map.get(own..).and_then(|rest| rest.first_chunk());
        let own = *own.ok_or(Failure::Nonsense)?;
        self.own = (own != [0; 6] && own[0] & 1 == 0).then_some(own);

        let radios = usize::from(chip.rf_path_num).min(2);
        for (radio, start) in POWERS.into_iter().enumerate().take(radios) {
            let list = &map[start..];
            self.tssi.tssi_cck[radio].copy_from_slice(&signed(&list[..OLD]));
            let (two, five) = self.tssi.tssi_mcs[radio].split_at_mut(TWO);
            two.copy_from_slice(&signed(&list[OLD..OLD + TWO]));
            let start = OLD + TWO + BETWEEN;
            five.copy_from_slice(&signed(&list[start..start + FIVE]));
            self.tssi.thermal[radio] = map[HEAT + radio];
        }
        self.efuse.xtal_cap = map[CRYSTAL];
        self.efuse.rfe_type = map[BOARD];
        self.efuse.country_code = [map[COUNTRY] as i8, map[COUNTRY + 1] as i8];
        // There is one that only has one antenna, even though it has two radios.
        const HAS_ONE: u8 = 41;
        self.has_one_antenna = chip.chip_id == RTL8852B && map[BOARD] == HAS_ONE;
        if chip.chip_id != RTL8852A {
            for (part, at) in GAINS.into_iter().enumerate() {
                self.efuse_gain.offset_valid |= map[at] != 0xFF;
                for radio in RADIOS.into_iter().take(radios) {
                    self.efuse_gain.offset[radio][part] = halves(map[at])[radio];
                }
            }
            if chip.chip_id == RTL8852C {
                // Those of 6 GHz are not used, but one of them is enough to believe the others.
                let more = (0x3A8..0x3B8).step_by(2);
                self.efuse_gain.offset_valid |= more.into_iter().any(|at: usize| map[at] != 0xFF);
            }
        }
        Ok(())
    }

    fn take_more(&mut self, more: &[u8]) -> Done<L> {
        const TRIMS: [usize; 2] = [0x5D6, 0x5AB];
        const HEATS: [usize; 2] = [0x5DF, 0x5DC];
        const PUSHES: [usize; 2] = [0x5DE, 0x5DB];
        const MEASURED: usize = 0x5E9;
        const IS_MEASURED: u8 = 0xAA;
        const GAINS: [[usize; 5]; 2] = [
            [0x5BB, 0x5BA, 0, 0x5B9, 0x5B8],
            [0x590, 0x58F, 0, 0x58E, 0x58D],
        ];
        const CONVERTER: usize = 0x5AF;
        const EMPTY: u8 = 0xFF;
        let chip = self.chip;
        let start = chip.phycap_addr as usize;
        let at = |place: usize| {
            let byte = place.checked_sub(start).and_then(|at| more.get(at));
            byte.copied().unwrap_or(EMPTY)
        };
        let has_gains = [RTL8852B, RTL8852BT, RTL8851B].contains(&chip.chip_id);
        if [RTL8852B, RTL8852BT].contains(&chip.chip_id) {
            self.efuse.power_k_valid = at(MEASURED) == IS_MEASURED;
        }
        if chip.chip_id == RTL8851B {
            self.efuse.adc_td = at(CONVERTER) & 0x1F;
        }
        let mut has_trims = false;
        for radio in RADIOS.into_iter().take(chip.rf_path_num.into()) {
            for (place, trim) in self.tssi.tssi_trim[radio].iter_mut().enumerate() {
                let byte = at(TRIMS[radio] - place);
                has_trims |= byte != EMPTY;
                *trim = byte as i8;
            }
            let (heat, push) = (at(HEATS[radio]), at(PUSHES[radio]));
            self.pwr_trim.thermal_trim[radio] = heat;
            self.pwr_trim.pg_thermal_trim |= heat != EMPTY;
            self.pwr_trim.pa_bias_trim[radio] = push;
            self.pwr_trim.pg_pa_bias_trim |= push != EMPTY;
            for (part, place) in GAINS[radio].into_iter().enumerate() {
                if has_gains && place != 0 {
                    self.efuse_gain.comp_valid |= at(place) != EMPTY;
                    self.efuse_gain.comp[radio][part] = halves(at(place))[1];
                }
            }
        }
        if chip.chip_id == RTL8852C {
            const SIX: [usize; 2] = [0x5CE, 0x5A3];
            const COUNT: usize = 4;
            has_trims |= SIX
                .iter()
                .any(|&start| (0..COUNT).any(|one| at(start - one) != EMPTY));
        }
        if !has_trims {
            self.tssi.tssi_trim = Default::default();
        }
        Ok(())
    }

    pub fn fuse_byte(&mut self, at: u32) -> Done<L, u8> {
        Ok(self.dump(at, 1, false)?[0])
    }

    /// What is written, as it is written. The other memory is near the radio.
    fn dump(&mut self, from: u32, size: u32, is_other: bool) -> Done<L, Vec<u8>> {
        const TRIES: u32 = 5;
        for _ in 0..TRIES {
            let read = match is_other {
                true => self.dump_other(from, size)?,
                false => self.dump_own(from, size)?,
            };
            if let Some(read) = read {
                return Ok(read);
            }
        }
        Err(Failure::Silent)
    }

    fn dump_own(&mut self, from: u32, size: u32) -> Done<L, Option<Vec<u8>>> {
        const PATIENCE: u32 = 1_000_000;
        let chip = self.chip.chip_id;
        if chip == RTL8852A {
            // It is shared with Bluetooth, each one with its half.
            const MASK: u32 = B_AX_EF_CELL_SEL_MASK;
            if self.get(R_AX_EFUSE_CTRL_1, MASK)? != 0 {
                self.set(R_AX_EFUSE_CTRL_1, MASK, 0)?;
                self.get(R_AX_EFUSE_CTRL_1, MASK)?;
            }
        }
        let is_first = chip == RTL8852B && u32::from(self.hal.cv) == CHIP_CAV;
        if chip != RTL8852A {
            self.on8(R_AX_PMC_DBG_CTRL2, B_AX_SYSON_DIS_PMCR_AX_WRMSK as u8)?;
            self.on16(R_AX_SYS_ISO_CTRL, B_AX_PWC_EV2EF_B14 as u16)?;
            self.wait(1000)?;
            self.on16(R_AX_SYS_ISO_CTRL, B_AX_PWC_EV2EF_B15 as u16)?;
            self.off16(R_AX_SYS_ISO_CTRL, B_AX_ISO_EB2CORE as u16)?;
            if is_first {
                self.on(R_AX_EFUSE_CTRL_1_V1, B_AX_EF_BURST)?;
            }
        }
        let mut bytes = Vec::with_capacity(size as usize);
        for place in from..from + size {
            const PLACE: u32 = B_AX_EF_ADDR_MASK.trailing_zeros();
            self.write(R_AX_EFUSE_CTRL, place << PLACE)?;
            let mut said = 0;
            let late = self.poll(1, PATIENCE, |card| {
                said = card.read(R_AX_EFUSE_CTRL)?;
                Ok(said & B_AX_EF_RDY != 0)
            })?;
            if late != 0 {
                return Ok(None);
            }
            bytes.push(said as u8);
        }
        if chip != RTL8852A {
            if is_first {
                self.off(R_AX_EFUSE_CTRL_1_V1, B_AX_EF_BURST)?;
            }
            self.on16(R_AX_SYS_ISO_CTRL, B_AX_ISO_EB2CORE as u16)?;
            self.off16(R_AX_SYS_ISO_CTRL, B_AX_PWC_EV2EF_B15 as u16)?;
            self.wait(1000)?;
            self.off16(R_AX_SYS_ISO_CTRL, B_AX_PWC_EV2EF_B14 as u16)?;
            self.off8(R_AX_PMC_DBG_CTRL2, B_AX_SYSON_DIS_PMCR_AX_WRMSK as u8)?;
        }
        Ok(Some(bytes))
    }

    fn dump_other(&mut self, from: u32, size: u32) -> Done<L, Option<Vec<u8>>> {
        const ORDER: u8 = XTAL_SI_CTRL as u8;
        const PATIENCE: u32 = 10_000;
        let mut bytes = Vec::with_capacity(size as usize);
        for place in from..from + size {
            let [low, high, ..] = place.to_le_bytes();
            let orders = [
                (ORDER, 0x40, 0xFF),
                (XTAL_SI_LOW_ADDR as u8, low, XTAL_SI_LOW_ADDR_MASK as u8),
                (ORDER, high, XTAL_SI_HIGH_ADDR_MASK as u8),
                (ORDER, 0, XTAL_SI_MODE_SEL_MASK as u8),
            ];
            for (at, value, mask) in orders {
                if self.side_set(at, value, mask)? != 0 {
                    return Ok(None);
                }
            }
            let late = self.poll(1, PATIENCE, |card| {
                let mut said = 0;
                let late = card.side_get(ORDER, &mut said)?;
                Ok(late == 0 && said & XTAL_SI_RDY as u8 != 0)
            })?;
            let mut byte = 0;
            if late != 0 || self.side_get(XTAL_SI_READ_VAL as u8, &mut byte)? != 0 {
                return Ok(None);
            }
            bytes.push(byte);
        }
        Ok(Some(bytes))
    }
}

/// It is written in pieces, and the last one of each place is the one that counts. The first bytes are
/// not of this.
fn put_together(written: &[u8], size: usize, kept: usize) -> Option<Vec<u8>> {
    const EMPTY: u8 = 0xFF;
    let mut map = vec![EMPTY; size];
    let written = written.get(..written.len().checked_sub(kept)?)?;
    let mut at = kept;
    while let Some(&[first, second]) = written.get(at..).and_then(|rest| rest.first_chunk()) {
        if first == EMPTY || second == EMPTY {
            break;
        }
        at += 2;
        let place = usize::from(second >> 4 | (first & 0xF) << 4) * 8;
        for part in 0..4 {
            if second & 1 << part != 0 {
                continue;
            }
            let two = written.get(at..at + 2)?;
            let start = place + part * 2;
            map.get_mut(start..start + 2)?.copy_from_slice(two);
            at += 2;
        }
    }
    Some(map)
}

fn signed(bytes: &[u8]) -> Vec<i8> {
    bytes.iter().map(|&byte| byte as i8).collect()
}
