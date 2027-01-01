//! The radio, in what the chips have in common: how its numbers are read and written, and how it goes to
//! a channel. What each one has of its own is in the file with its name.

use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::tables::{Own, rtl8821c, rtl8822b, rtl8822c};
use crate::{Model, Result};
use wifi::{Band, Channel};
use wifi_card::wide::{Place, Width};

/// The registers of each radio that are among those of the chip.
pub(crate) const RADIOS: u16 = 0x200;
/// How far those of a radio are from those of the first one. The third and the fourth ones are apart.
pub(crate) fn away(radio: u8) -> u16 {
    const LAST_TWO: u16 = 0xC00;
    let radio = u16::from(radio);
    (radio & 1) * RADIOS + (radio >> 1) * LAST_TWO
}

/// Where the numbers of each radio of an RTL8822C are, which can be read and written as they are.
const DIRECT: [u16; 2] = [0x3C00, 0x4C00];
/// How much a signal has to stand out to be listened to.
pub(crate) const GAIN: u16 = 0xC50;
/// How much what is sent is scaled, in its upper part.
pub(crate) const SCALE: u16 = 0xC1C;
pub(crate) const SCALE_PART: u32 = 0x7FF << 21;

/// What each radio has inside.
pub(crate) mod inside {
    pub const CHANNEL: u8 = 0x18;
    pub const TABLE_AT: u8 = 0x33;
    pub const TABLE_HIGH: u8 = 0x3E;
    pub const TABLE_LOW: u8 = 0x3F;
    pub const WARMTH: u8 = 0x42;
    pub const CRYSTAL: u8 = 0xB8;
    pub const MIXER: u8 = 0xBE;
    pub const TESTS: u8 = 0xDF;
    pub const TABLE_MORE: u8 = 0xEE;
    pub const TABLE: u8 = 0xEF;
}

/// How the chips call the piece of 20 MHz where the network speaks to everyone: from the middle of the
/// whole channel outwards, the odd ones above it and the even ones below.
pub(crate) fn piece(place: Place) -> u32 {
    match place.width {
        Width::Twenty => 0,
        Width::Forty => [2, 1][usize::from(place.piece() & 1)],
        Width::Eighty => [4, 2, 1, 3][usize::from(place.piece() & 3)],
    }
}

/// The channel in the middle of the whole one, which is the one that the radio is told.
pub(crate) fn middle(place: Place) -> Channel {
    Channel {
        number: place.center(),
        ..place.channel
    }
}

impl<L: Link> Chip<L> {
    /// Where it speaks to everyone.
    pub(crate) fn channel(&self) -> Option<Channel> {
        self.place.map(|place| place.channel)
    }

    pub(crate) fn read_radio(&mut self, radio: u8, at: u8) -> Result<u32, L::Error> {
        if self.model.is_older() {
            return self.read_older_radio(radio, at);
        }
        if self.model == Model::Rtl8723d {
            return self.read_radio_8723d(radio, at);
        }
        let start = match self.model {
            Model::Rtl8822c => DIRECT[usize::from(radio)],
            _ => 0x2800 + u16::from(radio & 1) * 0x400 + u16::from(radio >> 1) * 0x1000,
        };
        Ok(self.link.read(start + u16::from(at) * 4)? & 0xF_FFFF)
    }

    /// Changes the part of one of its numbers that the mask says.
    pub(crate) fn write_radio(
        &mut self,
        radio: u8,
        at: u8,
        mask: u32,
        value: u32,
    ) -> Result<(), L::Error> {
        const WHOLE: u32 = 0xF_FFFF;
        let mask = mask & WHOLE;
        let is_direct = self.model == Model::Rtl8822c;
        if is_direct && at != 0 {
            let register = DIRECT[usize::from(radio)] + u16::from(at) * 4;
            self.link.put(register, mask, value)?;
            return self.link.pause(1);
        }
        let mut whole = value << mask.trailing_zeros() & mask;
        if mask != WHOLE {
            whole |= self.read_radio(radio, at)? & !mask;
        }
        let register = match (self.model, radio) {
            (Model::Rtl8822c, 0) => 0x1808,
            (Model::Rtl8822c, _) => 0x4108,
            (Model::Rtl8723d, _) => 0x840 + u16::from(radio) * 4,
            _ => 0xC90 + away(radio),
        };
        self.link.write(register, u32::from(at) << 20 | whole)?;
        self.link.pause(13)
    }

    /// What the conditions of the lists ask about.
    fn conditions(&self) -> Own {
        const HAS_BLUETOOTH: u8 = 1 << 4;
        let amplifiers = self.fuse.amplifiers;
        let bluetooth = if self.fuse.has_bluetooth {
            HAS_BLUETOOTH
        } else {
            0
        };
        Own {
            board: self.fuse.board,
            way: match L::WAY {
                Way::Pci => 1,
                Way::Usb => 2,
            },
            package: self.fuse.package,
            cut: self.cut,
            amplifiers: self
                .model
                .is_older()
                .then_some((amplifiers.asked | bluetooth, amplifiers.kinds)),
        }
    }

    pub(crate) fn load_mac(&mut self, list: &'static [u32]) -> Result<(), L::Error> {
        for (at, value) in self.conditions().rows(list) {
            self.link.write_byte(at as u16, value as u8)?;
        }
        Ok(())
    }

    pub(crate) fn load_base(&mut self, list: &'static [u32]) -> Result<(), L::Error> {
        for (at, value) in self.conditions().rows(list) {
            match at {
                0xFE => self.link.sleep(50),
                0xFD => self.link.sleep(5),
                0xFC => self.link.sleep(1),
                0xFB => self.link.pause(50)?,
                0xFA => self.link.pause(5)?,
                0xF9 => self.link.pause(1)?,
                _ => self.link.write(at as u16, value)?,
            }
        }
        Ok(())
    }

    pub(crate) fn load_radio(&mut self, radio: u8, list: &'static [u32]) -> Result<(), L::Error> {
        for (at, value) in self.conditions().rows(list) {
            match at {
                0xFFE => self.link.sleep(50),
                0xFE => self.link.pause(100)?,
                _ => self.write_radio(radio, at as u8, !0, value)?,
            }
        }
        Ok(())
    }

    /// The numbers of its board.
    fn load_tables(&mut self) -> Result<(), L::Error> {
        let none: &[u32] = &[];
        let (mac, base, gain, shared, radios) = match self.model {
            Model::Rtl8821c => (
                rtl8821c::MAC,
                rtl8821c::BASEBAND,
                rtl8821c::GAIN,
                rtl8821c::SHARED_GAIN,
                [rtl8821c::RADIO_A, none],
            ),
            Model::Rtl8822b => (
                rtl8822b::MAC,
                rtl8822b::BASEBAND,
                rtl8822b::GAIN,
                none,
                [rtl8822b::RADIO_A, rtl8822b::RADIO_B],
            ),
            _ => (
                rtl8822c::MAC,
                rtl8822c::BASEBAND,
                rtl8822c::GAIN,
                none,
                [rtl8822c::RADIO_A, rtl8822c::RADIO_B],
            ),
        };
        self.load_mac(mac)?;
        let shared = if self.fuse.is_through_bluetooth() {
            shared
        } else {
            none
        };
        let measures = if self.model == Model::Rtl8822c {
            rtl8822c::CALIBRATION
        } else {
            none
        };
        for (which, list) in [base, gain, shared, measures].into_iter().enumerate() {
            const MEASURES: usize = 3;
            if which == MEASURES && !list.is_empty() {
                self.link.change(0x1E24, 0, 1 << 17)?;
                self.link.change(0x1CD0, 1 << 31, 0b111 << 28)?;
            }
            self.load_base(list)?;
        }
        // The second radio of this one goes first.
        let is_reversed = self.model == Model::Rtl8822c;
        for turn in 0..self.radios {
            let radio = turn ^ u8::from(is_reversed);
            self.load_radio(radio, radios[usize::from(radio)])?;
        }
        Ok(())
    }

    pub(crate) fn prepare_radio(&mut self) -> Result<(), L::Error> {
        if self.model.has_four() {
            return self.prepare_radio_8814a();
        }
        const FUNCTIONS: u16 = 0x02;
        const WORKS: u8 = 0b11;
        const RADIO: u16 = 0x1F;
        const RADIOS: u16 = 0xEC;
        const LISTENS: u32 = 0b11 << 28;
        match self.model {
            Model::Rtl8821c => {
                self.link.change_byte(FUNCTIONS, 0, 1 << 6)?;
                self.link.change_byte(FUNCTIONS, 0, WORKS)?;
                self.link.change_byte(FUNCTIONS, WORKS, 0)?;
                self.link.change_byte(FUNCTIONS, 0, WORKS)?;
                self.link.write_byte(RADIO, 0b111)?;
                self.link.pause(10)?;
                self.link.write_byte(RADIOS + 3, 0b111)?;
                self.link.pause(10)?;
            }
            _ => {
                self.link.change_byte(FUNCTIONS, 0, WORKS)?;
                self.link.change_byte(RADIO, 0, 0b111)?;
                self.link.change(RADIOS, 0, 0b111 << 24)?;
            }
        }
        if self.model == Model::Rtl8822c {
            self.link.put(0xA70, 0x3FF, 0x3FF)?;
            self.connect_wires(false)?;
            self.load_tables()?;
            return self.finish_radio_8822c();
        }
        self.link.change(0x808, LISTENS, 0)?;
        self.load_tables()?;
        let crystal = self.fuse.crystal.into();
        self.link.put(0x24, 0x7E00_0000, crystal)?;
        self.link.put(0x28, 0x7E, crystal)?;
        match self.model {
            Model::Rtl8821c => {
                self.link.change(0xA2C, 1 << 18 | 1 << 22, 0)?;
                self.link.change(0x808, 0, LISTENS)?;
                self.keep_filters()?;
            }
            _ => {
                self.link.change(0x808, 0, LISTENS)?;
                self.join_radios()?;
            }
        }
        self.watch.start(self.link.get(GAIN, 0x7F)? as u8);
        if self.model == Model::Rtl8822b {
            self.prepare_silence()?;
            self.prepare_amplifiers()?;
        }
        self.watch.base = (self.link.read_byte(0xAAA)? & 0x1F).into();
        self.forget_warmth()?;
        // How the answers go when several antennas aim, which is not done.
        self.link.write(0x1C94, 0xAFFF_AFFF)
    }

    /// Goes to a channel, with the powers that are allowed in it.
    pub(crate) fn go(&mut self, place: Place) -> Result<(), L::Error> {
        let before = self.place.replace(place);
        if before == Some(place) {
            return Ok(());
        }
        match self.model {
            Model::Rtl8821c => self.go_with_one(place)?,
            Model::Rtl8822b => self.go_with_two(place)?,
            Model::Rtl8822c => self.go_8822c(place)?,
            Model::Rtl8723d => self.go_8723d(place)?,
            Model::Rtl8812a | Model::Rtl8821a => self.go_older(place)?,
            Model::Rtl8814a => self.go_8814a(place)?,
        }
        if before.is_none_or(|before| before.channel.band != place.channel.band) {
            self.take_turns()?;
        }
        self.set_powers(place)
    }

    /// What is the same in the two, once the rest knows the channel: the number that the radio needs.
    pub(crate) fn tuned(&mut self, place: Place) -> Result<u32, L::Error> {
        const BAND: u32 = 1 << 16 | 1 << 9 | 1 << 8;
        const FIVE: u32 = 1 << 16 | 1 << 8;
        const NUMBER: u32 = 0xFF;
        const PART: u32 = 1 << 18 | 1 << 17;
        const WIDTH: u32 = 1 << 11 | 1 << 10;
        let channel = middle(place);
        let width = match place.width {
            Width::Twenty => WIDTH,
            Width::Forty => 1 << 11,
            Width::Eighty => 1 << 10,
        };
        let before = self.read_radio(0, inside::CHANNEL)?;
        let number = channel.number;
        let band = if channel.band == Band::Two { 0 } else { FIVE };
        let part = match (self.model, number) {
            (Model::Rtl8821c, 100..=140) => 1 << 17,
            (Model::Rtl8821c, 141..) => 1 << 18,
            (_, 80..=144) => 1 << 17,
            (_, 145..) => 1 << 18,
            _ => 0,
        };
        Ok(before & !(BAND | NUMBER | PART | WIDTH) | band | u32::from(number) | part | width)
    }

    /// Turns it off and on, so that it takes note of the channel.
    pub(crate) fn wake_crystal(&mut self) -> Result<(), L::Error> {
        self.write_radio(0, inside::CRYSTAL, 1 << 19, 0)?;
        self.write_radio(0, inside::CRYSTAL, 1 << 19, 1)
    }

    /// What each part of 5 GHz is called: from 1 to 3. In 2.4 GHz, 0.
    pub(crate) fn part(channel: Channel) -> u32 {
        match (channel.band, channel.number) {
            (Band::Two, _) => 0,
            (_, ..=64) => 1,
            (_, ..=144) => 2,
            _ => 3,
        }
    }

    pub(crate) fn clock_of(channel: Channel) -> u32 {
        match (channel.band, channel.number) {
            (Band::Two, _) => 0x96A,
            (_, ..=48) => 0x494,
            (_, ..=64) => 0x453,
            (_, ..=116) => 0x452,
            _ => 0x412,
        }
    }

    pub(crate) fn set_gain(&mut self, gain: u8) -> Result<(), L::Error> {
        if self.model == Model::Rtl8822c {
            self.link.put(0x1D70, 0x7F, gain.into())?;
            return self.link.put(0x1D70, 0x7F00, gain.into());
        }
        if self.model == Model::Rtl8723d {
            self.link.put(0xA0C, 0x3F << 8, (gain >> 1).into())?;
        }
        for radio in 0..self.radios {
            self.link.put(GAIN + away(radio), 0x7F, gain.into())?;
        }
        Ok(())
    }

    /// How many times it has thought that it heard something, since the last time: at 802.11b, and in
    /// all.
    pub(crate) fn count_mistakes(&mut self) -> Result<(u32, u32), L::Error> {
        const HAS_OLD: u32 = 1 << 28;
        if self.model == Model::Rtl8822c {
            return self.count_mistakes_8822c();
        }
        if self.model == Model::Rtl8723d {
            return self.count_mistakes_8723d();
        }
        let has_old = self.link.read(0x808)? & HAS_OLD != 0;
        let old = u32::from(self.link.read_half(0xA5C)?);
        let rest = u32::from(self.link.read_half(0xF48)?);
        self.link.change(0x9A4, 0, 1 << 17)?;
        self.link.change(0x9A4, 1 << 17, 0)?;
        self.link.change(0xA2C, 1 << 15, 0)?;
        self.link.change(0xA2C, 0, 1 << 15)?;
        self.link.change(0xB58, 0, 1 << 0)?;
        self.link.change(0xB58, 1 << 0, 0)?;
        Ok((old, rest + if has_old { old } else { 0 }))
    }
}
