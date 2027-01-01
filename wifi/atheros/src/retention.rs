//! The AR9462 has a small table where it keeps what it finds out of its radio, so that it can be given
//! back when it comes again to the same channel instead of finding it out once more.

use crate::link::Link;
use crate::phy::PATIENCE;
use crate::radio::{Channel, Radio};
use crate::registers::*;
use crate::{Result, calibration::peak};

const ENTRIES: usize = 6;

#[derive(Default)]
pub struct Kept {
    /// Of each antenna.
    table: Option<[[u32; ENTRIES]; 3]>,
    /// What was found out here and not in the chip.
    pub peaks: Option<[u32; 2]>,
}

const BUSY: u32 = AR_PHY_RTT_SW_RTT_TABLE_ACCESS;
const WRITES: u32 = AR_PHY_RTT_SW_RTT_TABLE_WRITE;
/// It takes some microseconds.
const SOON: u64 = 1;

impl<L: Link> Radio<L> {
    pub fn open_kept(&mut self) -> Result<(), L::Error> {
        self.link.write(AR_PHY_RTT_CTRL, 1)
    }

    pub fn close_kept(&mut self) -> Result<(), L::Error> {
        self.link.write(AR_PHY_RTT_CTRL, 0)
    }

    pub fn choose_kept(&mut self, which: u32) -> Result<(), L::Error> {
        self.link
            .put(AR_PHY_RTT_CTRL, AR_PHY_RTT_CTRL_RESTORE_MASK, which)
    }

    fn at(entry: usize) -> u32 {
        (entry as u32) << AR_PHY_RTT_SW_RTT_TABLE_ADDR.trailing_zeros()
    }

    fn write_kept(&mut self, chain: u32, entry: usize, value: u32) -> Result<(), L::Error> {
        let link = &mut self.link;
        let data = value << AR_PHY_RTT_SW_RTT_TABLE_DATA.trailing_zeros();
        link.write(
            AR_PHY_RTT_TABLE_SW_INTF_1_B(chain),
            data & AR_PHY_RTT_SW_RTT_TABLE_DATA,
        )?;
        let register = AR_PHY_RTT_TABLE_SW_INTF_B(chain);
        let how = Self::at(entry) | WRITES;
        link.write(register, how)?;
        link.pause(1)?;
        link.write(register, how | BUSY)?;
        link.pause(1)?;
        if !link.settles(register, BUSY, 0, SOON)? {
            return Ok(());
        }
        link.write(register, how & !WRITES | BUSY)?;
        link.pause(1)?;
        link.settles(register, BUSY, 0, SOON)?;
        Ok(())
    }

    fn read_kept(&mut self, chain: u32, entry: usize) -> Result<Option<u32>, L::Error> {
        let link = &mut self.link;
        let register = AR_PHY_RTT_TABLE_SW_INTF_B(chain);
        link.write(register, Self::at(entry))?;
        link.pause(1)?;
        link.write(register, Self::at(entry) | BUSY)?;
        link.pause(1)?;
        if !link.settles(register, BUSY, 0, SOON)? {
            return Ok(None);
        }
        let value = link.get(
            AR_PHY_RTT_TABLE_SW_INTF_1_B(chain),
            AR_PHY_RTT_SW_RTT_TABLE_DATA,
        )?;
        Ok(Some(value))
    }

    pub fn empty_kept(&mut self) -> Result<(), L::Error> {
        for chain in Self::chains(self.hears) {
            for entry in 0..ENTRIES {
                self.write_kept(chain, entry, 0)?;
            }
        }
        self.known.kept.table = None;
        Ok(())
    }

    pub fn load_kept(&mut self) -> Result<(), L::Error> {
        let Some(table) = self.known.kept.table else {
            return Ok(());
        };
        for chain in Self::chains(self.hears) {
            for (entry, &value) in table[chain as usize].iter().enumerate() {
                self.write_kept(chain, entry, value)?;
            }
        }
        Ok(())
    }

    /// Reads what it has found out, to give it back another time.
    pub fn save_kept(&mut self) -> Result<(), L::Error> {
        const PEAK: usize = 5;
        let mut table = [[0; ENTRIES]; 3];
        for chain in Self::chains(self.hears) {
            for (entry, one) in table[chain as usize].iter_mut().enumerate() {
                let Some(mut value) = self.read_kept(chain, entry)? else {
                    return Ok(());
                };
                // This one was found out here, and the table does not know.
                if entry == PEAK
                    && let Some(peaks) = self.known.kept.peaks
                    && let Some(&own) = peaks.get(chain as usize)
                    && self.link.get(
                        AR_PHY_65NM_RXRF_AGC(chain),
                        AR_PHY_65NM_RXRF_AGC_AGC_OVERRIDE,
                    )? != 0
                {
                    let moved = own & 0x20 | (own & 0x1F) << 7;
                    value = value & 0xFFFF_05FF | moved << 4;
                }
                *one = value;
            }
        }
        self.known.kept.table = Some(table);
        Ok(())
    }

    /// Whether what was known of the channel has been given back to it.
    pub fn restore_kept(&mut self, channel: Channel) -> Result<bool, L::Error> {
        const ALL: u32 = 0x30;
        const WITHOUT_PEAKS: u32 = 0x10;
        if let Some(peaks) = self.known.kept.peaks {
            for (chain, value) in (0..).zip(peaks) {
                let register = AR_PHY_65NM_RXRF_AGC(chain);
                self.link.put(register, peak(channel), value)?;
            }
            for chain in [1, 0] {
                let register = AR_PHY_65NM_RXRF_AGC(chain);
                self.link
                    .put(register, AR_PHY_65NM_RXRF_AGC_AGC_OVERRIDE, 1)?;
            }
        }
        if self.known.kept.table.is_none() {
            return Ok(false);
        }
        self.open_kept()?;
        self.choose_kept(if self.known.kept.peaks.is_some() {
            ALL
        } else {
            WITHOUT_PEAKS
        })?;
        let mut is_done = self.take_radio()?;
        if is_done {
            self.load_kept()?;
            is_done = self.force_kept()?;
        }
        self.give_radio_back()?;
        self.close_kept()?;
        Ok(is_done)
    }

    fn force_kept(&mut self) -> Result<bool, L::Error> {
        const FORCE: u32 = AR_PHY_RTT_CTRL_FORCE_RADIO_RESTORE;
        let link = &mut self.link;
        if !link.settles(AR_PHY_RTT_CTRL, FORCE, 0, PATIENCE)? {
            return Ok(false);
        }
        link.set(AR_PHY_RTT_CTRL, FORCE)?;
        link.settles(AR_PHY_RTT_CTRL, FORCE, 0, PATIENCE)
    }
}
