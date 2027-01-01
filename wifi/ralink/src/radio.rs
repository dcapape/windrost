//! How the part that is tuned to each channel is left when it is turned on, in the chips that have it
//! inside.

use crate::Result;
use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::mac::{order, register};
use crate::model::{Kind, version};
use crate::tables;

impl<L: Link> Chip<L> {
    pub(crate) fn write_radios(&mut self, table: &[(u8, u8)]) -> Result<(), L::Error> {
        table
            .iter()
            .try_for_each(|&(at, value)| self.write_radio(at, value))
    }

    /// It measures itself while the bit is set.
    fn measure_radio(&mut self, at: u8) -> Result<(), L::Error> {
        const MEASURES: u8 = 0x80;
        let value = self.read_radio(at)?;
        self.write_radio(at, value | MEASURES)?;
        self.link.sleep(1);
        self.write_radio(at, value & !MEASURES)
    }

    /// The voltage of the core, if it changes, and with which reference.
    fn set_voltage(&mut self, core: Option<u32>) -> Result<(), L::Error> {
        const REFERENCE: u32 = 0b11 << 24;
        const CORE: u32 = 0b111 << 26;
        let (mask, value) = core.map_or((0, 0), |core| (CORE, core << 26));
        self.link
            .change(register::VOLTAGE, REFERENCE | mask, 1 << 24 | value)
    }

    pub(crate) fn prepare_radio(&mut self) -> Result<(), L::Error> {
        let which = self.which;
        match which.kind {
            Kind::Rt2860 | Kind::Rt2872 => return Ok(()),
            Kind::Rt3070 => self.prepare_3070()?,
            Kind::Rt3071 | Kind::Rt3090 => {
                self.measure_radio(30)?;
                self.write_radios(&tables::RADIO_3070)?;
                self.write_radio(31, 0x14)?;
                self.change_radio(6, 0, 0x40)?;
                let high = if self.fuse.is_tested { 3 } else { 0 };
                self.set_voltage(which.is_early().then_some(high))?;
                self.link.change(register::SWITCHES, 1 << 5, 0)?;
                self.measure_filter()?;
                self.finish_early()?;
            }
            Kind::Rt3390 => {
                self.measure_radio(30)?;
                self.write_radios(&tables::RADIO_3390)?;
                self.link.change(register::SWITCHES, 1 << 5, 0)?;
                self.measure_filter()?;
                self.finish_early()?;
            }
            Kind::Rt3572 => {
                self.measure_radio(30)?;
                self.write_radios(&tables::RADIO_3572)?;
                self.change_radio(6, 0, 0x40)?;
                self.set_voltage(Some(3))?;
                self.link.sleep(1);
                self.set_voltage(Some(0))?;
                self.measure_filter()?;
            }
            Kind::Rt3290 => {
                self.measure_radio(2)?;
                self.write_radios(&tables::RADIO_3290)?;
                self.change_radio(29, 0, 0xC0)?;
            }
            Kind::Rt5390 => {
                self.measure_radio(2)?;
                self.write_radios(&tables::RADIO_5390)?;
                self.write_radios(&self.current_5390())?;
                self.set_mode_5390()?;
            }
            Kind::Rt5392 => {
                self.measure_radio(2)?;
                self.write_radios(&tables::RADIO_5392)?;
                self.set_mode_5390()?;
            }
            Kind::Rt5592 => {
                self.measure_radio(30)?;
                self.write_radios(&tables::RADIO_5592)?;
                self.link.sleep(1);
                self.set_crystal()?;
                let is_late = which.version >= version::RT5592_C;
                if is_late {
                    self.write_base(103, 0xC0)?;
                }
                self.set_mode_5390()?;
                if !is_late {
                    self.write_radio(27, 0x03)?;
                }
            }
        }
        // The lights need it to be turned off.
        const PULLS: u16 = 0x114;
        self.link.change(PULLS, 0, 1)?;
        match which.kind {
            Kind::Rt5390 | Kind::Rt5392 | Kind::Rt5592 => Ok(()),
            _ => self.set_mode_3070(),
        }
    }

    fn prepare_3070(&mut self) -> Result<(), L::Error> {
        self.measure_radio(30)?;
        self.write_radios(&tables::RADIO_3070)?;
        let is_early = self.which.version < version::RT3070_F;
        if is_early {
            self.set_voltage(Some(3))?;
        }
        self.measure_filter()?;
        if is_early {
            self.write_radio(27, 0x03)?;
        }
        Ok(())
    }

    fn finish_early(&mut self) -> Result<(), L::Error> {
        match self.which.is_early() {
            true => self.write_radio(27, 0x03),
            false => Ok(()),
        }
    }

    /// What depends on the version and on what the card is plugged into.
    fn current_5390(&self) -> [(u8, u8); 6] {
        let is_usb = L::WAY == Way::Usb;
        match (self.which.version >= version::RT5390_F, is_usb) {
            (true, _) => [
                (6, 0xE0),
                (25, if is_usb { 0x80 } else { 0xC0 }),
                (46, 0x73),
                (53, 0x00),
                (56, 0x42),
                (61, if is_usb { 0xD1 } else { 0xD5 }),
            ],
            (false, _) => [
                (6, 0xA0),
                (25, 0xC0),
                (46, 0x7B),
                (53, 0x84),
                (56, 0x22),
                (61, if is_usb { 0xDD } else { 0xB5 }),
            ],
        }
    }

    /// The filter of what is heard is widened until what is outside the channel begins to come in.
    fn measure_filter(&mut self) -> Result<(), L::Error> {
        const ECHO: u8 = 1 << 0;
        const WIDTH: u8 = 0b11 << 3;
        let targets = match self.which.kind {
            Kind::Rt3070 => [0x16, 0x19],
            _ => [0x13, 0x15],
        };
        self.filter = self.widen_filter(false, targets[0])?;
        // Nobody uses the second one here, but it leaves something in the registers that are saved.
        self.widen_filter(true, targets[1])?;
        self.saved = [self.read_base(25)?, self.read_base(26)?];
        self.write_base(24, 0)?;
        self.change_radio(22, ECHO, 0)?;
        self.change_base(4, WIDTH, 0)
    }

    fn widen_filter(&mut self, is_wide: bool, target: u8) -> Result<u8, L::Error> {
        const TRIES: u32 = 100;
        const TONE: u8 = 0x90;
        let wide = u8::from(is_wide);
        let mut filter = 0x07 | wide << 5;
        self.write_radio(24, filter)?;
        self.change_base(4, 0b11 << 3, wide << 4)?;
        self.change_radio(31, 1 << 5, wide << 5)?;
        self.change_radio(22, 0, 1)?;

        self.write_base(24, 0)?;
        let mut inside = 0;
        for _ in 0..TRIES {
            self.write_base(25, TONE)?;
            self.link.sleep(1);
            inside = self.read_base(55)?;
            if inside != 0 {
                break;
            }
        }

        self.write_base(24, 0x06)?;
        let mut is_over = false;
        for _ in 0..TRIES {
            self.write_base(25, TONE)?;
            self.link.sleep(1);
            let outside = self.read_base(55)?;
            let lost = i16::from(inside) - i16::from(outside);
            if lost > i16::from(target) {
                break;
            }
            filter = filter.wrapping_add(1);
            is_over |= lost == i16::from(target);
            self.write_radio(24, filter)?;
        }
        filter = filter.wrapping_sub(is_over.into());
        self.write_radio(24, filter)?;
        Ok(filter)
    }

    fn set_mode_3070(&mut self) -> Result<(), L::Error> {
        let which = self.which;
        let mut value = self.read_radio(17)? & !0x08;
        let is_first = which.kind == Kind::Rt3070 || which.is_early();
        if is_first && !self.fuse.amplifies[0] {
            value |= 0x20;
        }
        let least = if which.kind == Kind::Rt3070 { 1 } else { 2 };
        let mixer = self.fuse.mixers[0];
        if mixer >= least {
            value = value & !0x07 | mixer;
        }
        self.write_radio(17, value)?;
        if which.kind == Kind::Rt3090 {
            self.turn_off_spare()?;
        }
        match which.kind {
            Kind::Rt3070 => {
                let current = if which.version < version::RT3070_F {
                    3
                } else {
                    0
                };
                self.change_radio(27, 0x77, current)
            }
            Kind::Rt3071 | Kind::Rt3090 | Kind::Rt3390 => {
                self.change_radio(1, 0x0C, 0x31)?;
                self.change_radio(15, 0x08, 0)?;
                self.change_radio(20, 0x08, 0)?;
                self.change_radio(21, 0x08, 0)
            }
            _ => Ok(()),
        }
    }

    fn set_mode_5390(&mut self) -> Result<(), L::Error> {
        self.turn_off_spare()?;
        self.change_radio(38, 0x20, 0)?;
        self.change_radio(39, 0x80, 0)?;
        self.change_base(4, 0, 1 << 6)?;
        self.change_radio(30, 0x18, 0x10)
    }

    /// Corrects how far the crystal is from where it should be. The RT3290 and the ones after it do
    /// not like it to change at once.
    pub(crate) fn set_crystal(&mut self) -> Result<(), L::Error> {
        const OWN: u8 = 0x7F;
        const MOST: u8 = 0x5F;
        let wanted = (self.fuse.crystal() & OWN).min(MOST);
        let before = self.read_radio(17)?;
        let mut now = before & OWN;
        if now == wanted {
            return Ok(());
        }
        if L::WAY == Way::Usb {
            return self.tell(order::CRYSTAL, 0xFF, [wanted, before]);
        }
        while now != wanted {
            now = if now < wanted { now + 1 } else { now - 1 };
            self.write_radio(17, before & !OWN | now)?;
            self.link.sleep(1);
        }
        Ok(())
    }
}
