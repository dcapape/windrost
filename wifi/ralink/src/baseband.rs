//! The part that turns what is sent into waves and back: how it is left when it is turned on.

use crate::Result;
use crate::chip::Chip;
use crate::link::Link;
use crate::mac::register;
use crate::model::{Kind, version};
use crate::tables;

impl<L: Link> Chip<L> {
    fn write_bases(&mut self, table: &[(u8, u8)]) -> Result<(), L::Error> {
        table
            .iter()
            .try_for_each(|&(at, value)| self.write_base(at, value))
    }

    /// The RT5592 has a second group of registers behind two of the first one.
    pub(crate) fn write_second(&mut self, at: u8, value: u8) -> Result<(), L::Error> {
        self.write_base(195, at)?;
        self.write_base(196, value)
    }

    /// It is written once for each antenna that hears.
    pub(crate) fn write_each(&mut self, at: u8, value: u8) -> Result<(), L::Error> {
        for antenna in 0..self.fuse.hears {
            self.change_base(27, 0x60, antenna << 5)?;
            self.write_base(at, value)?;
        }
        Ok(())
    }

    fn join_mac(&mut self) -> Result<(), L::Error> {
        self.change_base(4, 0, 1 << 6)
    }

    /// The converters of the second antenna, when there is none.
    pub(crate) fn turn_off_spare(&mut self) -> Result<(), L::Error> {
        let sends = if self.fuse.sends == 1 { 0x20 } else { 0 };
        let hears = if self.fuse.hears == 1 { 0x02 } else { 0 };
        self.change_base(138, hears, sends)
    }

    pub(crate) fn prepare_baseband(&mut self) -> Result<(), L::Error> {
        let which = self.which;
        // From which version on what comes wrong from the converter is corrected.
        let corrects = |is_so: bool| if is_so { 0xC0 } else { 0 };
        match which.kind {
            Kind::Rt2860 | Kind::Rt2872 => {
                self.write_bases(&tables::BASE_2860)?;
                let is_c = which.kind == Kind::Rt2860 && which.version == version::RT2860_C;
                let is_d = which.kind == Kind::Rt2860 && which.version == version::RT2860_D;
                let (first, second) = if is_c { (0x16, 0x12) } else { (0x12, 0x10) };
                self.write_base(69, first)?;
                self.write_base(73, second)?;
                self.write_base(84, if is_d { 0x19 } else { 0x99 })?;
            }
            Kind::Rt3070 => {
                self.write_bases(&tables::BASE_3070)?;
                self.write_base(103, corrects(which.version >= version::RT3070_F))?;
            }
            Kind::Rt3071 | Kind::Rt3090 | Kind::Rt3390 => {
                self.write_bases(&tables::BASE_3070)?;
                self.write_base(103, corrects(!which.is_early()))?;
                self.turn_off_spare()?;
            }
            Kind::Rt3290 => {
                self.join_mac()?;
                self.write_bases(&tables::BASE_3290)?;
                self.change_base(47, 0, 0x80)?;
                self.change_base(3, 0, 0xC0)?;
            }
            Kind::Rt3572 => {
                self.write_bases(&tables::BASE_3572)?;
                self.turn_off_spare()?;
            }
            Kind::Rt5390 | Kind::Rt5392 => self.prepare_5390()?,
            // What its card says of this is not for this one.
            Kind::Rt5592 => return self.prepare_5592(),
        }
        for (at, value) in self.fuse.base() {
            self.write_base(at, value)?;
        }
        Ok(())
    }

    fn prepare_5390(&mut self) -> Result<(), L::Error> {
        let is_5392 = self.which.kind == Kind::Rt5392;
        self.join_mac()?;
        self.write_bases(&tables::BASE_5390)?;
        if is_5392 {
            self.write_bases(&[(88, 0x90), (95, 0x9A), (98, 0x12), (134, 0xD0), (135, 0xF6)])?;
        }
        self.write_base(106, if is_5392 { 0x12 } else { 0x03 })?;
        self.turn_off_spare()?;
        let is_second = self.fuse.hears_with_second;
        if self.fuse.is_shared {
            const FIRST: u32 = 1 << 3;
            const SECOND: u32 = 1 << 6;
            let which = if is_second { SECOND } else { FIRST };
            let all = FIRST | SECOND;
            self.link.change(register::PINS, all << 8 | all, which)?;
        }
        // It chooses the antenna by itself.
        if self.which.is_from(Kind::Rt5390, version::RT5370_G) {
            self.write_bases(&[(150, 0), (151, 0), (154, 0)])?;
        }
        self.hear_with(is_second)?;
        self.measure_crystal()
    }

    fn hear_with(&mut self, is_second: bool) -> Result<(), L::Error> {
        self.change_base(152, 0x80, if is_second { 0 } else { 0x80 })
    }

    fn measure_crystal(&mut self) -> Result<(), L::Error> {
        self.write_bases(&[(142, 1), (143, 57)])
    }

    fn prepare_5592(&mut self) -> Result<(), L::Error> {
        let is_late = self.which.version >= version::RT5592_C;
        self.write_bases(&tables::BASE_5592_FIRST)?;
        let hears_two = u8::from(self.fuse.hears == 2);
        self.change_base(105, 0x04, hears_two << 2)?;
        self.join_mac()?;
        self.write_bases(&tables::BASE_5592)?;
        for (at, value) in (128..).zip(tables::BASE_5592_SECOND) {
            self.write_second(at, value)?;
        }
        self.join_mac()?;
        self.hear_with(self.fuse.hears_with_second)?;
        if is_late {
            self.change_base(254, 0, 0x80)?;
        }
        self.measure_crystal()?;
        self.write_base(84, 0x19)?;
        if is_late {
            self.write_base(103, 0xC0)?;
        }
        Ok(())
    }
}
