//! The lists of registers that come in the file of the program: what the radio parts need when they
//! start, which depends on the board and on the version of the chip.

use crate::card::{Card, Done, of_half};
use crate::firmware::Element;
use crate::link::Link;
use crate::names::*;
use crate::{Failure, order};
use alloc::vec::Vec;

/// What each list is for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum List {
    Signal = 2,
    Gains = 3,
    FirstRadio = 4,
    SecondRadio = 5,
    Calibrations = 8,
}

const HEATS: u32 = 18;
/// For how many degrees it is said how the power changes.
pub(crate) const HEAT_STEPS: usize = 30;

type Pair = (u32, u32);

/// Those of a kind, in order. The first list is the one that counts.
fn pairs(elements: &[Element], list: List) -> Option<Vec<Pair>> {
    let of_it = |one: &&Element| one.kind == list as u32 && one.only_for == 0;
    let one = elements.iter().find(of_it)?;
    let number = |four: &[u8]| {
        four.first_chunk()
            .map_or(0, |four| u32::from_le_bytes(*four))
    };
    let pairs = one.body.as_chunks::<8>().0.iter();
    Some(pairs.map(|two| (number(two), number(&two[4..]))).collect())
}

/// Leaves only what is for that board and version: the list begins with those it knows, and then has
/// pieces that are only for some.
fn choose(pairs: &[Pair], board: u8, cut: u8) -> Option<Vec<Pair>> {
    const HEADLINE: u32 = 0xF;
    const IF: u32 = 8;
    const OTHERWISE_IF: u32 = 9;
    const OTHERWISE: u32 = 0xA;
    const END: u32 = 0xB;
    const CHECK: u32 = 4;
    const ANY: u8 = 0xFF;
    const TARGET: u32 = 0x0FFF_FFFF;
    let kind = |at: u32| at >> 28;
    let known = pairs.iter().take_while(|(at, _)| kind(*at) == HEADLINE);
    let known: Vec<u32> = known.map(|(at, _)| at & TARGET).collect();
    let exact = |board: u8, cut: u8| {
        let wanted = u32::from(board) << 16 | u32::from(cut);
        known.iter().copied().find(|&one| one == wanted)
    };
    // Of the last ones that are alike, the last.
    let latest = |board: u8| {
        let of_it = known
            .iter()
            .filter(|&&one| one >> 16 & 0xFF == board.into());
        of_it.copied().max_by_key(|one| one & 0xFF)
    };
    let own = if known.is_empty() {
        // Without them, the one that is compared is that of the first line.
        pairs.first()?.0 & TARGET
    } else {
        exact(board, cut)
            .or_else(|| exact(board, ANY))
            .or_else(|| latest(board))
            .or_else(|| latest(ANY))?
    };

    let mut chosen = Vec::with_capacity(pairs.len());
    let mut target = 0;
    let mut counts = true;
    let mut is_found = false;
    for &(at, value) in &pairs[known.len()..] {
        match kind(at) {
            IF | OTHERWISE_IF => target = at & TARGET,
            OTHERWISE if is_found => counts = false,
            // It has nothing for this one.
            OTHERWISE => return None,
            END => (counts, is_found) = (true, false),
            CHECK => {
                counts = !is_found && target == own;
                is_found |= counts;
            }
            _ if counts => chosen.push((at, value)),
            _ => {}
        }
    }
    Some(chosen)
}

/// The pauses that are written among the registers.
fn pause(at: u32) -> Option<u32> {
    Some(match at {
        0xFE => 50_000,
        0xFD => 5000,
        0xFC => 1000,
        0xFB => 50,
        0xFA => 5,
        0xF9 => 1,
        _ => return None,
    })
}

impl<L: Link> Card<L> {
    fn list(&self, elements: &[Element], list: List) -> Done<L, Vec<Pair>> {
        let pairs = pairs(elements, list).ok_or(Failure::File)?;
        // The list is whole, but it has nothing for this board.
        let board = self.efuse.rfe_type;
        choose(&pairs, board, self.hal.cv).ok_or(Failure::Model(board.into()))
    }

    /// Whether it has what this chip needs.
    pub fn check_lists(&self, elements: &[Element]) -> Done<L> {
        self.list(elements, List::Signal)?;
        self.list(elements, List::Calibrations)?;
        self.list(elements, List::FirstRadio)?;
        if self.chip.rf_path_num > 1 {
            self.list(elements, List::SecondRadio)?;
        }
        if self.chip.chip_id != RTL8852A {
            self.list(elements, List::Gains)?;
        }
        Ok(())
    }

    /// Those of the part of the signal, or those of the program that calibrates the radios.
    pub fn write_list(&mut self, elements: &[Element], list: List) -> Done<L> {
        self.write_list_of(elements, list, 0)
    }

    /// The same, for either half of one of wifi 7.
    pub fn write_list_of(&mut self, elements: &[Element], list: List, half: u8) -> Done<L> {
        const NOTHING: u32 = 0xBABE_CAFE;
        for (at, value) in self.list(elements, list)? {
            match pause(at) {
                Some(time) => self.wait(time)?,
                None if value == NOTHING => {}
                None => self.bb_write(of_half(at, half), value)?,
            }
        }
        Ok(())
    }

    /// Those of a radio. The program also wants to know them, to put them again on its own.
    pub fn write_radio(&mut self, elements: &[Element], radio: u8) -> Done<L> {
        const LONG_PAUSE: u32 = 0xFE;
        const FULL: u32 = 0xF_FFFF;
        let list = match radio {
            0 => List::FirstRadio,
            _ => List::SecondRadio,
        };
        let has_side = self.chip.has_side_radio();
        let mut kept = Vec::new();
        for (at, value) in self.list(elements, list)? {
            match pause(at) {
                Some(time) if !has_side || at == LONG_PAUSE => self.wait(time)?,
                _ => {
                    self.rf_set(radio, at, FULL, value)?;
                    if !has_side || at >= 0x100 {
                        kept.push(at << 20 | value);
                    }
                }
            }
        }
        for (page, words) in kept.chunks(order::RADIO_PAGE).enumerate().take(3) {
            self.order_radio(radio, page as u8, words)?;
        }
        Ok(())
    }

    /// How much each step of the receiver errs.
    pub fn read_errors(&mut self, elements: &[Element]) -> Done<L> {
        if self.chip.chip_id == RTL8852A {
            return Ok(());
        }
        if self.chip.is_seven() {
            let list = self.list(elements, List::Gains)?;
            return self.take_errors_seven(&list);
        }
        let radios = usize::from(self.chip.rf_path_num);
        for (at, value) in self.list(elements, List::Gains)? {
            let [kind, radio, band, of] = at.to_le_bytes().map(usize::from);
            let gains = &mut self.bb_gain.ax;
            if band >= gains.lna_gain.len() || radio >= radios {
                continue;
            }
            let (start, width) = (kind & 0xF, kind >> 4);
            let place: &mut [i8] = match (of, kind) {
                (0, 0) => &mut gains.lna_gain[band][radio][..4],
                (0, 1) => &mut gains.lna_gain[band][radio][4..],
                (0, 2) => &mut gains.tia_gain[band][radio],
                (1, _) => match (width, start) {
                    (0, _) => core::slice::from_mut(&mut gains.rpl_ofst_20[band][radio]),
                    (1, 0) => &mut gains.rpl_ofst_40[band][radio][..1],
                    (1, 1) => &mut gains.rpl_ofst_40[band][radio][1..3],
                    (2, 0) => &mut gains.rpl_ofst_80[band][radio][..1],
                    (2, 1) => &mut gains.rpl_ofst_80[band][radio][1..5],
                    (2, 9) => &mut gains.rpl_ofst_80[band][radio][9..11],
                    _ => continue,
                },
                (2, 0) => &mut gains.lna_gain_bypass[band][radio][..4],
                (2, 1) => &mut gains.lna_gain_bypass[band][radio][4..],
                (3, 0) => &mut gains.lna_op1db[band][radio][..4],
                (3, 1) => &mut gains.lna_op1db[band][radio][4..],
                (3, 2) => &mut gains.tia_lna_op1db[band][radio][..4],
                (3, 3) => &mut gains.tia_lna_op1db[band][radio][4..],
                _ => continue,
            };
            for (one, byte) in place.iter_mut().zip(value.to_le_bytes()) {
                *one = byte as i8;
            }
        }
        Ok(())
    }

    /// How the power has to change with the heat, by band, radio and direction.
    pub fn read_heats(&mut self, elements: &[Element]) -> Done<L> {
        // Those of the third band go first, and each kind has as many as its band has parts.
        const ROWS: [usize; 16] = [4, 4, 4, 4, 3, 3, 3, 3, 1, 1, 1, 1, 1, 1, 1, 1];
        const NEEDED: u32 = 0xFFF0;
        const SECOND: u32 = 0x3330;
        let of_it = |one: &&Element| one.kind == HEATS && one.only_for == 0;
        let one = elements.iter().find(of_it).ok_or(Failure::File)?;
        let which = one.about.first_chunk().ok_or(Failure::File)?;
        let which = u32::from_le_bytes(*which);
        let needed = match self.chip.rf_path_num {
            1 => NEEDED & !SECOND,
            _ => NEEDED,
        };
        if which & needed != needed {
            return Err(Failure::File);
        }
        let mut rows = one.body.as_chunks::<HEAT_STEPS>().0.iter();
        for (kind, count) in ROWS.into_iter().enumerate() {
            if which & 1 << kind == 0 {
                continue;
            }
            for number in 0..count {
                let row = rows.next().ok_or(Failure::File)?;
                if let Some(place) = self.swing.delta[kind].get_mut(number) {
                    *place = row.map(|byte| byte as i8);
                }
            }
        }
        Ok(())
    }

    /// Which gains the first steps of the receiver have, with which it is known how much it can take.
    /// Only one of the chips has them where they can be read.
    pub fn read_gains(&mut self, kind: u32) -> Done<L> {
        const FIRST: [(u32, u32); 7] = [
            (R_PATH0_LNA_ERR1, B_PATH0_LNA_ERR_G0_G_MSK),
            (R_PATH0_LNA_ERR2, B_PATH0_LNA_ERR_G1_G_MSK),
            (R_PATH0_LNA_ERR2, B_PATH0_LNA_ERR_G2_G_MSK),
            (R_PATH0_LNA_ERR3, B_PATH0_LNA_ERR_G3_G_MSK),
            (R_PATH0_LNA_ERR3, B_PATH0_LNA_ERR_G4_G_MSK),
            (R_PATH0_LNA_ERR4, B_PATH0_LNA_ERR_G5_G_MSK),
            (R_PATH0_LNA_ERR5, B_PATH0_LNA_ERR_G6_G_MSK),
        ];
        const SECOND: [(u32, u32); 2] = [
            (R_PATH0_TIA_ERR_G0, B_PATH0_TIA_ERR_G0_G_MSK),
            (R_PATH0_TIA_ERR_G1, B_PATH0_TIA_ERR_G1_G_MSK),
        ];
        const FIRST_5: [(u32, u32); 7] = [
            (R_PATH0_LNA_ERR1, B_PATH0_LNA_ERR_G0_A_MSK),
            (R_PATH0_LNA_ERR1, B_PATH0_LNA_ERR_G1_A_MSK),
            (R_PATH0_LNA_ERR2, B_PATH0_LNA_ERR_G2_A_MSK),
            (R_PATH0_LNA_ERR3, B_PATH0_LNA_ERR_G3_A_MSK),
            (R_PATH0_LNA_ERR3, B_PATH0_LNA_ERR_G4_A_MSK),
            (R_PATH0_LNA_ERR4, B_PATH0_LNA_ERR_G5_A_MSK),
            (R_PATH0_LNA_ERR4, B_PATH0_LNA_ERR_G6_A_MSK),
        ];
        const SECOND_5: [(u32, u32); 2] = [
            (R_PATH0_TIA_ERR_G0, B_PATH0_TIA_ERR_G0_A_MSK),
            (R_PATH0_TIA_ERR_G1, B_PATH0_TIA_ERR_G1_A_MSK),
        ];
        const EACH: i8 = 8;
        if self.chip.chip_id != RTL8852A {
            return Ok(());
        }
        let (list, start): (&[_], i8) = match kind {
            0 => (&FIRST, -24),
            1 => (&SECOND, 16),
            2 => (&FIRST_5, -24),
            _ => (&SECOND_5, 12),
        };
        for (number, &(at, mask)) in list.iter().enumerate() {
            let error = (self.bb_get(at, mask)? >> 2) as i8;
            let gain = (error << 4 >> 4) + start + EACH * number as i8;
            let dig = &mut self.bb.dig;
            match kind {
                0 => dig.lna_gain_g[number] = gain,
                1 => dig.tia_gain_g[number] = gain,
                2 => dig.lna_gain_a[number] = gain,
                _ => dig.tia_gain_a[number] = gain,
            }
        }
        Ok(())
    }
}
