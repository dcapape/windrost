//! The first ones with 802.11n: the AR5416, the AR5418 and the AR9160. Their radio is in a chip of its own,
//! and what is said to it goes bit after bit through some registers of the other one.

use super::board::{Old, SURE};
use super::ini::{converter, first_gain, sixth_bank};
use super::registers::*;
use crate::link::Link;
use crate::radio::{Channel, Radio};
use crate::{Kind, Model, Result};
use alloc::vec::Vec;

/// What the radio is told, which is always the same: the first two banks, the third one, and the last.
const FIRST_BANKS: [[u32; 2]; 6] = [
    [0x98B0, 0x1E57_95E5],
    [0x98E0, 0x0200_8020],
    [0x98B0, 0x0210_8421],
    [0x98EC, 0x0000_0008],
    [0x98B0, 0x0E73_FF17],
    [0x98E0, 0x0000_0420],
];
const THIRD_BANK: [u32; 3] = [0x98F0, 0x0140_0018, 0x01C0_0018];
const LAST_BANK: [[u32; 2]; 3] = [
    [0x989C, 0x0000_0500],
    [0x989C, 0x0000_0800],
    [0x98CC, 0x0000_000E],
];

/// The lowest bits of a number, the other way round.
fn turned(value: u32, count: u32) -> u32 {
    value.reverse_bits() >> (32 - count)
}

/// Puts a number of three bits in one of the four columns of a bank, the highest bit first. Each row has
/// eight bits of a column, and the first bit of all is the number 1.
fn place(rows: &mut [[u32; 2]], value: u32, first: usize, column: usize) {
    const SIZE: u32 = 3;
    let value = turned(value, SIZE);
    for bit in 0..SIZE as usize {
        let at = first - 1 + bit;
        let mask = 1 << (at % 8 + column * 8);
        if let Some([_, row]) = rows.get_mut(at / 8) {
            *row = *row & !mask | if value >> bit & 1 != 0 { mask } else { 0 };
        }
    }
}

/// The sixth bank, with how much current the board wants in the amplifier.
fn sixth(kind: Kind, old: Option<&Old>, channel: Channel) -> Vec<[u32; 2]> {
    let is_five = channel.is_five();
    let rows = sixth_bank(kind).iter();
    let mut rows: Vec<[u32; 2]> = rows
        .map(|&[register, five, two]| [register, if is_five { five } else { two }])
        .collect();
    if let Some(old) = old.filter(|own| own.minor() >= 2) {
        let (ob, db) = old.current(is_five);
        let (ob_place, db_place) = if is_five { (203, 200) } else { (197, 194) };
        place(&mut rows, ob, ob_place, 0);
        place(&mut rows, db, db_place, 0);
    }
    rows
}

/// What makes the radio go to a channel. `None` if it cannot.
fn frequency_word(kind: Kind, channel: Channel) -> Option<u32> {
    const ALWAYS: u32 = 1 << 5 | 1;
    let frequency = channel.frequency();
    let (select, reference, mode) = if !channel.is_five() {
        let (first, mode) = if (frequency - 2192).is_multiple_of(5) {
            (672, 0)
        } else if (frequency - 2224).is_multiple_of(5) {
            (704, 1)
        } else {
            return None;
        };
        let above = ((frequency - first) * 2 - 3040) / 10;
        ((above << 2) & 0xFF, 0, mode)
    } else {
        let above = frequency.checked_sub(4800)?;
        if frequency.is_multiple_of(20) && frequency >= 5120 {
            ((above / 20) << 2, 1, 0)
        } else if frequency.is_multiple_of(10) {
            let reference = if kind.is_5416() { 1 } else { 2 };
            ((above / 10) << 1, reference, 0)
        } else if frequency.is_multiple_of(5) {
            (above / 5, 1, 0)
        } else {
            return None;
        }
    };
    Some(turned(select, 8) << 8 | turned(reference, 2) << 2 | mode << 1 | ALWAYS)
}

impl<L: Link> Radio<L> {
    /// The AR5416 with only 2.4 GHz says in one of its pins which antennas hear.
    pub fn count_hearing(&mut self) -> Result<u8, L::Error> {
        const PIN: u32 = 1 << 14;
        let has_two = self.link.read(AR_GPIO_IN_OUT)? & PIN != 0;
        Ok(if has_two { 0b101 } else { 0b111 })
    }

    /// What converts the signal, which is reached in the same way as the radio.
    pub fn write_converter(&mut self, channel: Channel) -> Result<(), L::Error> {
        /// The rows where the AR9160 has how much current its amplifier has, and where the first ones of
        /// all have a clock too strong.
        const FOR_FIVE: usize = 6;
        const FOR_TWO: usize = 7;
        const CLOCK: usize = 31;
        const IS_RIGHT: u8 = 2;
        let is_five = channel.is_five();
        let old = self.board.old.as_ref();
        let level = old.filter(|own| self.kind.model == Model::Ar9160 && own.minor() >= 7);
        let level = level.map(|own| own.amplifier_level(channel));
        let has_strong_clock = self.kind.is_5416() && self.kind.revision < IS_RIGHT;
        for (at, &[register, value]) in converter(self.kind).iter().enumerate() {
            let value = match (at, level) {
                (CLOCK, _) if has_strong_clock => 0,
                (FOR_TWO, Some(level)) if !is_five => value & !0x18 | level << 3,
                (FOR_FIVE, Some(level)) if is_five => value & !0xC0 | level << 6,
                _ => value,
            };
            self.link.write(register, value)?;
        }
        Ok(())
    }

    /// The gain of the radio, and what the first ones need changed.
    pub fn correct_start_outside(&mut self, channel: Channel) -> Result<(), L::Error> {
        const CLOCKS: u32 = AR_PHY(651);
        const ALWAYS_ON: u32 = 0x11;
        let link = &mut self.link;
        for &[register, five, two] in first_gain() {
            link.write(register, if channel.is_five() { five } else { two })?;
        }
        link.set(AR_DIAG_SW, AR_DIAG_RX_DIS | AR_DIAG_RX_ABORT)?;
        link.write(CLOCKS, ALWAYS_ON)?;
        if self.kind.model == Model::Ar9160 {
            // It can hang if it looks for frames that come almost together.
            link.clear(AR_PHY_HEAVY_CLIP_FACTOR_RIFS, AR_PHY_RIFS_INIT_DELAY)?;
        }
        Ok(())
    }

    /// Everything that the radio is told before the channel.
    pub fn write_banks(&mut self, channel: Channel) -> Result<(), L::Error> {
        let sixth = sixth(self.kind, self.board.old.as_ref(), channel);
        let [register, five, two] = THIRD_BANK;
        let third = [register, if channel.is_five() { five } else { two }];
        let link = &mut self.link;
        link.write_all(&FIRST_BANKS)?;
        link.write_all(&[third])?;
        link.write_all(&sixth)?;
        link.write_all(&LAST_BANK)
    }

    pub fn set_frequency_outside(&mut self, channel: Channel) -> Result<(), L::Error> {
        const LAST: u8 = 14;
        const PLACE: u32 = AR_PHY(0x37);
        let word = frequency_word(self.kind, channel);
        let word = word.ok_or(crate::Failure::Model(channel.0.into()))?;
        if !channel.is_five() {
            let japan = if channel.0 == LAST {
                AR_PHY_CCK_TX_CTRL_JAPAN
            } else {
                0
            };
            self.link
                .change(AR_PHY_CCK_TX_CTRL, AR_PHY_CCK_TX_CTRL_JAPAN, japan)?;
            if self.kind.is_5416() {
                // Without this, how well it goes depends on how the card is turned.
                const BIAS: usize = 181;
                const COLUMN: usize = 3;
                let bias = match channel.frequency() {
                    ..2412 => 0,
                    2412..2422 => 1,
                    _ => 2,
                };
                let mut rows = sixth(self.kind, self.board.old.as_ref(), channel);
                place(&mut rows, turned(bias, 3), BIAS, COLUMN);
                self.link.write_all(&rows)?;
            }
        }
        self.link.write(PLACE, word)?;
        self.channel = channel;
        Ok(())
    }

    /// What the board loses with each antenna, which the others have somewhere else.
    pub fn set_loss_outside(
        &mut self,
        old: &Old,
        is_five: bool,
        chain: usize,
    ) -> Result<(), L::Error> {
        let layout = old.layout;
        let far = self.far(chain as u32);
        let of = |own: usize| old.of(is_five, own + chain);
        let link = &mut self.link;
        let is_known = old.minor() >= SURE;
        let attenuation = match (is_known, is_five) {
            (true, _) => of(layout.attenuation),
            (false, false) => 23,
            (false, true) => 44,
        };
        let place = AR_PHY_GAIN_2GHZ + far;
        if is_known {
            link.put(place, AR_PHY_GAIN_2GHZ_BSW_MARGIN, of(layout.loss_margin))?;
            link.put(place, AR_PHY_GAIN_2GHZ_BSW_ATTEN, of(layout.loss))?;
        }
        link.put(AR_PHY_RXGAIN + far, AR_PHY_RXGAIN_TXRX_ATTEN, attenuation)?;
        link.put(place, AR_PHY_GAIN_2GHZ_RXTX_MARGIN, of(layout.margin))
    }

    /// The link with the computer, of those that go by PCI Express, and how it is turned off in those that
    /// do not have it.
    pub fn open_bus_outside(&mut self) -> Result<(), L::Error> {
        const USED: [u32; 9] = [
            0x9248_FC00,
            0x2492_4924,
            0x2800_0039,
            0x5316_0824,
            0xE598_0579,
            0x001D_EFFF,
            0x1AAA_BE40,
            0xBE10_5554,
            0x000E_3007,
        ];
        const UNUSED: [u32; 9] = [
            0x9248_FC00,
            0x2492_4924,
            0x2800_0029,
            0x5716_0824,
            0x2598_0579,
            0x0000_0000,
            0x1AAA_BE40,
            0xBE10_5554,
            0x000E_1007,
        ];
        let is_express = self.kind.is_express;
        if !is_express && !self.kind.is_5416() {
            return Ok(());
        }
        let link = &mut self.link;
        for value in if is_express { USED } else { UNUSED } {
            link.write(AR_PCIE_SERDES, value)?;
        }
        link.write(AR_PCIE_SERDES2, 0)?;
        if !is_express {
            return Ok(());
        }
        link.pause(1000)?;
        link.write(AR_WA, AR_WA_DEFAULT)?;
        link.set(AR_PCIE_PM_CTRL, AR_PCIE_PM_CTRL_ENA)
    }

    /// The frequency from which all of the others come. Without a channel, that of 2.4 GHz.
    pub fn clock_word_outside(&self, channel: Option<Channel>) -> u32 {
        const OF_5416: u32 = AR_RTC_PLL_REFDIV_5 | AR_RTC_PLL_DIV2;
        const OF_9160: u32 = 5 << 10;
        let is_five = channel.is_some_and(Channel::is_five);
        match (self.kind.is_5416(), is_five) {
            (true, false) => OF_5416 | 0xB,
            (true, true) => OF_5416 | 0xA,
            (false, false) => OF_9160 | 0x58,
            (false, true) => OF_9160 | 0x50,
        }
    }
}
