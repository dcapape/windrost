//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::air::EVERYONE;
use crate::chip::Chip;
use crate::link::{Link, register::PROGRAM};
use crate::message::Order;
use crate::newer::Family;
use crate::records;
use crate::{Failure, MODELS, Model, Result};
use alloc::vec::Vec;
use wifi::station::Network;
use wifi::{Band, Channel};
use wifi_card::air::channels;
use wifi_card::network::Body;
use wifi_card::wide::Place;

mod register {
    pub const HEADERS: u32 = 0x820C_D000;
    pub const LONGEST: u32 = 0x820C_D004;
    pub const TABLE: u32 = 0x820D_4230;
    pub const NEWER_TABLE: u32 = 0x820D_4380;
    pub const LAST_TABLE: u32 = 0x820D_4410;
    pub const MEMORY: u32 = 0x820C_8000;

    pub const TIMES: u32 = 0x820E_4000;
    pub const STOP: u32 = 0x820E_3080;
    pub const LAST_SPEED: u32 = 0x820E_2084;
}

/// How many entries the table of those that it speaks to has.
pub const TABLE: u32 = 20;
/// What goes where the letters of the country would.
pub const ANYWHERE: &[u8; 4] = b"00\0\0";

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// By PCI Express, it has to be taken from its firmware before.
    Identify,
    /// Leaving it as when it is turned on, and opening the way to it.
    Open,
    Patch,
    Code,
    /// Its program begins to work.
    Boot,
    FindOut,
    Prepare,
    Ready,
}

/// Its program takes some orders as text.
pub const STAYS_AWAKE: &[u8] = b"KeepFullPwr 1";

/// One of them, and how long it is said to be, which only some look at.
pub fn setting(text: &[u8], size: u16) -> Body {
    const LONGEST: usize = 320;
    let body = Body::default().zeros(2 + 1 + 1).half(size).zeros(2);
    body.bytes(text).zeros(LONGEST - text.len())
}

/// Where it can be: how many channels there are in each band, and what is said of each one. In those
/// where it may not speak first, it only listens until someone speaks.
pub fn all_channels(has_five: bool) -> ([u8; 2], Vec<u8>) {
    const ONLY_LISTENS: u32 = 1 << 1;
    const HAS_RADARS: u32 = 1 << 3;
    let all = channels(has_five);
    let two = all.clone().filter(|one| one.band == Band::Two).count();
    let five = all.clone().count() - two;
    let mut body = Body::default();
    for channel in all {
        let has_radars = channel.band == Band::Five && (52..=144).contains(&channel.number);
        let mut flags = if channel.is_free() { 0 } else { ONLY_LISTENS };
        flags |= if has_radars { HAS_RADARS } else { 0 };
        body = body.half(channel.number.into()).zeros(2).word(flags);
    }
    ([two as u8, five as u8], body.0)
}

/// 20 dBm, in halves: the most that is allowed almost everywhere, because nobody has said in which
/// country it is.
pub const MOST_POWER: u8 = 40;
pub const WITHOUT_LIMIT: u8 = 127;

/// The channels whose power is limited.
pub const TWO: [u8; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];

impl<L: Link> Chip<L> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Which one it is, and with that the files that it needs.
    pub fn identify(&mut self) -> Result<&'static Model, L::Error> {
        self.step = Step::Identify;
        let number = self.link.model()?;
        let found = MODELS.iter().find(|one| one.number == number);
        let found = found.ok_or(Failure::Model(number))?;
        self.is_newer = found.is_newer;
        self.family = Family::of(number);
        Ok(found)
    }

    /// Leaves it as when the computer is turned on, and with its program working.
    pub fn start(&mut self, patch: &[u8], code: &[u8]) -> Result<(), L::Error> {
        self.start_with(patch, code, &[])
    }

    /// The same, for those that need more files: those of [`Model::more`].
    pub fn start_with(
        &mut self,
        patch: &[u8],
        code: &[u8],
        more: &[&[u8]],
    ) -> Result<(), L::Error> {
        const TRIES: u32 = 3;
        if self.identify()?.more.len() != more.len() {
            return Err(Failure::File);
        }
        let mut tries = 1;
        loop {
            self.forget();
            match self.start_once(patch, code, more, tries > 1) {
                Err(Failure::File) => return Err(Failure::File),
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(
        &mut self,
        patch: &[u8],
        code: &[u8],
        more: &[&[u8]],
        is_again: bool,
    ) -> Result<(), L::Error> {
        const IS_READY: u32 = 0b11;
        self.step = Step::Open;
        self.link.open(is_again)?;
        self.step = Step::Patch;
        if let [shared, _] = more {
            self.load_shared(shared)?;
        }
        self.load_patch(patch)?;
        self.step = Step::Code;
        if let [_, radio] = more {
            self.load_radio(radio)?;
        }
        self.load_code(code)?;
        self.step = Step::Boot;
        self.link.until(PROGRAM, IS_READY, IS_READY, 1500)?;
        if self.is_newer {
            return self.start_newer();
        }
        self.step = Step::FindOut;
        self.find_out()?;
        self.step = Step::Prepare;
        self.tell(Order::LOG, &[1, 0, 0, 0])?;
        self.link.loaded()?;
        self.prepare()?;
        self.step = Step::Ready;
        Ok(())
    }

    /// Asks it what it can do, and its address.
    fn find_out(&mut self) -> Result<(), L::Error> {
        const ADDRESS: u32 = 7;
        const RADIO: u32 = 8;
        let answer = self.ask(Order::ABILITIES, &[])?;
        let mut rest = answer.get(4..).ok_or(Failure::Nonsense)?;
        let mut is_known = [false; 2];
        while let Some((head, more)) = rest.split_first_chunk::<8>() {
            let [a, b, c, d, size @ ..] = *head;
            let size = u32::from_le_bytes(size) as usize;
            let Some((body, more)) = more.split_at_checked(size) else {
                break;
            };
            rest = more;
            match (u32::from_le_bytes([a, b, c, d]), body) {
                (ADDRESS, body) if body.len() >= 6 => {
                    self.mac.copy_from_slice(&body[..6]);
                    // It has one, and it is not one of those of a group.
                    is_known[0] = self.mac != [0; 6] && self.mac[0] & 1 == 0;
                }
                (RADIO, &[_, _, _, _, streams, _, _, corrects, _, _, bands, ..]) => {
                    const HAS_FIVE: u8 = 1 << 1;
                    self.antennas = streams.clamp(1, 2);
                    self.has_correction = corrects != 0;
                    self.has_five = bands & HAS_FIVE != 0;
                    is_known[1] = true;
                }
                _ => {}
            }
        }
        match is_known {
            [true, true] => Ok(()),
            _ => Err(Failure::Nonsense),
        }
    }

    /// What its program does not do on its own.
    fn prepare(&mut self) -> Result<(), L::Error> {
        /// Its adjustments are the ones that it has written inside.
        const ITS_OWN: [u8; 4] = [0, 1, 0, 0];
        const LONGEST: u32 = 1536 << 3;
        const LENGTH: u32 = 0x1FFF << 3;
        const TAKES_APART: u32 = 1 << 15;
        const CAN_TRANSLATE: u32 = 1 << 19;
        self.ask(Order::CALIBRATION, &ITS_OWN)?;
        self.link.change(register::LONGEST, LENGTH, LONGEST)?;
        self.link.change(register::HEADERS, 0, TAKES_APART)?;
        self.link.change(register::HEADERS, 0, CAN_TRANSLATE)?;
        for entry in 0..TABLE {
            self.clear_counts(entry)?;
        }
        for radio in 0..2 {
            self.prepare_radio(radio)?;
        }
        // From what size it asks for permission before it sends something.
        let protection = Body::new(&[1, 0, 0, 0]).word(0x92B).word(2);
        self.ask(Order::PROTECTION, &protection.0)?;
        self.stay_awake()?;

        self.ask(Order::ENABLE, &[1, 0, 0, 0])?;
        self.tell_channels()?;
        let first = Channel {
            band: Band::Two,
            number: 1,
        };
        let antennas = (1 << self.antennas) - 1;
        self.ask(
            Order::RECEPTION,
            &self.place(Place::narrow(first), antennas, 0),
        )?;
        self.limit_power()?;
        self.clear_counts(EVERYONE.into())?;
        self.ask(Order::CARD, &records::card(self.mac))?;
        self.ask(Order::NETWORK, &records::no_network())?;
        // Only what is for this computer, for everyone, or about networks.
        let filter = Body::default().zeros(4).bytes(&[1, 0, 0, 0]);
        let filter = filter.word(1 << 31).zeros(4 + 1 + 51);
        self.tell(Order::FILTER, &filter.0)?;
        Ok(())
    }

    pub fn prepare_radio(&mut self, radio: u32) -> Result<(), L::Error> {
        const EACH: u32 = 0x1_0000;
        const COUNTS: u32 = 1 << 30;
        let mut change = |register, cleared, set| {
            let register: u32 = register;
            self.link.change(register + radio * EACH, cleared, set)
        };
        change(0x820E_40F4, 0x3F, 0x3F)?;
        change(0x820E_40F4, 0, 0b11 << 17)?;
        change(0x820E_53C4, 0, COUNTS)?;
        change(0x820E_5380, 0, COUNTS)?;
        change(0x820E_D004, 0, 0b11 << 8)?;
        change(0x820E_7000, 0x1FFF << 3, 1536 << 3)?;
        change(0x820E_7000, 1 << 23, 0)?;
        change(0x820E_9008, 0b11 << 30 | 0b11 << 24, 0b11 << 24)
    }

    pub fn clear_counts(&mut self, entry: u32) -> Result<(), L::Error> {
        const IS_BUSY: u32 = 1 << 31;
        let (table, all, clears) = match self.is_newer {
            true if self.family == Family::Last => (register::LAST_TABLE, 0xFFF, 1 << 14),
            true => (register::NEWER_TABLE, 0xFFF, 1 << 14),
            false => (register::TABLE, 0x3FF, 1 << 12),
        };
        self.link.change(table, all, entry | clears)?;
        self.link.until(table, IS_BUSY, 0, 5)
    }

    fn stay_awake(&mut self) -> Result<(), L::Error> {
        self.tell(Order::SETTING, &setting(STAYS_AWAKE, 0).0)?;
        Ok(())
    }

    fn tell_channels(&mut self) -> Result<(), L::Error> {
        let ([two, five], all) = all_channels(self.has_five);
        let body = Body::new(ANYWHERE).bytes(&[0, 3, 3, 0]);
        let body = body.bytes(&[two, five, 0, 0]).bytes(&all);
        self.tell(Order::CHANNELS, &body.0)?;
        Ok(())
    }

    fn limit_power(&mut self) -> Result<(), L::Error> {
        const SPEEDS: usize = 161;
        /// Those of 802.11b, which come first.
        const OLD: usize = 4;
        const TOGETHER: usize = 8;
        // Also those that are between two, for those that use more width.
        const FIVE: [u8; 48] = [
            36, 38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 62, 64, 100, 102, 104, 106, 108,
            110, 112, 114, 116, 118, 120, 122, 124, 126, 128, 132, 134, 136, 138, 140, 142, 144,
            149, 151, 153, 155, 157, 159, 161, 165, 169, 173, 177,
        ];
        let bands: [(u8, &[u8]); 2] = [(1, &TWO), (2, &FIVE)];
        let bands = &bands[..1 + usize::from(self.has_five)];
        for (at, &(band, all)) in bands.iter().enumerate() {
            let mut left = all.chunks(TOGETHER).peekable();
            while let Some(some) = left.next() {
                let is_last = left.peek().is_none() && at + 1 == bands.len();
                let mut body = Body::default().zeros(4);
                body = body.bytes(&[some.len() as u8, band, is_last.into(), 0]);
                body = body.bytes(ANYWHERE).zeros(32);
                for &channel in some {
                    let old = if band == 1 { MOST_POWER } else { WITHOUT_LIMIT };
                    body = body.bytes(&[channel]).bytes(&[old; OLD]);
                    body = body.bytes(&[MOST_POWER; SPEEDS - OLD]);
                }
                self.tell(Order::POWER, &body.0)?;
                // It has little memory for so much: this waits until it has read it.
                let question = Body::default().word(register::MEMORY).word(0);
                self.ask(Order::VALUE, &question.0)?;
            }
        }
        Ok(())
    }

    /// What it is told to go to a place.
    fn place(&self, place: Place, receives: u8, why: u8) -> Vec<u8> {
        let Channel { band, number } = place.channel;
        let (center, width) = (place.center(), place.width as u8);
        let start = Body::new(&[number, center, width, self.antennas]);
        let start = start.bytes(&[receives, why, 0, 0]);
        let start = start.half(0).bytes(&[band as u8, 0]).word(0);
        start.zeros(3 + 57).0
    }

    pub fn go_to(&mut self, network: &Network, place: Place) -> Result<(), L::Error> {
        const USUAL: u8 = 0;
        const MAY_NOT_START: u8 = 5;
        const SHORT_SLOT: u16 = 1 << 10;
        let channel = network.channel;
        let why = if channel.is_free() {
            USUAL
        } else {
            MAY_NOT_START
        };
        let place = self.place(place, self.antennas, why);
        self.ask(Order::SWITCH_CHANNEL, &place)?;
        let is_two = channel.band == Band::Two;
        self.set_times(is_two, !is_two || network.abilities & SHORT_SLOT != 0)
    }

    /// How long things last in the air.
    fn set_times(&mut self, is_two: bool, is_short: bool) -> Result<(), L::Error> {
        const IS_STILL: u32 = 0b11 << 8;
        const OLD: u32 = 231 | 48 << 16;
        const NEW: u32 = 60 | 28 << 16;
        /// 24 Mb/s, and 11 Mb/s.
        const LAST: [u32; 2] = [0x49, 0x03];
        let (between, slot) = (if is_two { 10 } else { 16 }, if is_short { 9 } else { 20 });
        self.link.change(register::STOP, 0, IS_STILL)?;
        self.link.write(register::TIMES + 0x90, OLD)?;
        self.link.write(register::TIMES + 0x94, NEW)?;
        let times = 360 | 2 << 10 | between << 16 | slot << 24;
        self.link.write(register::TIMES + 0xA4, times)?;
        self.link.change(
            register::LAST_SPEED,
            0x3FFF,
            LAST[usize::from(is_two && !is_short)],
        )?;
        self.link.change(register::STOP, IS_STILL, 0)
    }
}
