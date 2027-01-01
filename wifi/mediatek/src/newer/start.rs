//! What has to be done with them once their program works.

use super::air::SPEEDS;
use super::{Family, parts};
use crate::air::EVERYONE;
use crate::chip::Chip;
use crate::link::Link;
use crate::message::Order;
use crate::records::Part;
use crate::start::{
    ANYWHERE, MOST_POWER, STAYS_AWAKE, Step, TABLE, TWO, WITHOUT_LIMIT, all_channels, setting,
};
use crate::{Failure, Result};
use wifi::Band;
use wifi_card::network::Body;

mod register {
    pub const HEADERS: u32 = 0x820C_C800;
    pub const LONGEST: u32 = 0x820C_C804;
    /// Those of the table of speeds: what is done, and with what.
    pub const SPEED: u32 = 0x820D_43B0;
    pub const SPEED_VALUE: u32 = 0x820D_43B8;
    pub const SPEED_KIND: u32 = 0x820D_43BC;
    /// The same ones, in the last one.
    pub const LAST_SPEED: u32 = 0x820D_4440;
    pub const LAST_SPEED_VALUE: u32 = 0x820D_4448;
    pub const LAST_SPEED_KIND: u32 = 0x820D_444C;
}

/// The parts of the orders for the radio.
mod radio {
    pub const PROTECTION: u16 = 8;
    pub const FILTER: u16 = 12;
}

/// The others are written with their maker, which here does not matter: a list of parts that starts
/// with four zeros.
fn order(number: u16, body: Body) -> Body {
    Body::default().zeros(4).bytes(&body.part(number))
}

impl<L: Link> Chip<L> {
    pub fn start_newer(&mut self) -> Result<(), L::Error> {
        const LOG: u16 = 0;
        self.step = Step::FindOut;
        self.find_out_newer()?;
        self.step = Step::Prepare;
        let log = order(LOG, Body::new(&[1, 0, 0, 0]));
        self.ask(Order::NEWER_LOG, &log.0)?;
        self.link.loaded()?;
        self.prepare_newer()?;
        self.step = Step::Ready;
        Ok(())
    }

    /// Asks it what it can do, and its address.
    fn find_out_newer(&mut self) -> Result<(), L::Error> {
        const ABILITIES: u16 = 3;
        const ADDRESS: u16 = 7;
        const RADIO: u16 = 8;
        let question = order(ABILITIES, Body::default());
        let answer = self.ask(Order::NEWER_SETTING, &question.0)?;
        let mut is_known = [false; 2];
        for one in parts(answer.get(4..).ok_or(Failure::Nonsense)?) {
            match one {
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

    fn prepare_newer(&mut self) -> Result<(), L::Error> {
        /// Its adjustments are the ones that it has written inside.
        const ADJUSTMENTS: u16 = 2;
        const ITS_OWN: [u8; 4] = [0, 1, 0, 0];
        const LONGEST: u32 = 1536 << 3;
        const LENGTH: u32 = 0x1FFF << 3;
        const TAKES_APART: u32 = 1 << 15;
        let adjustments = order(ADJUSTMENTS, Body::new(&ITS_OWN));
        self.ask(Order::NEWER_CALIBRATION, &adjustments.0)?;
        self.link.change(register::LONGEST, LENGTH, LONGEST)?;
        self.link.change(register::HEADERS, 0, TAKES_APART)?;
        for entry in 0..TABLE {
            self.clear_counts(entry)?;
        }
        for radio in 0..2 {
            self.prepare_radio(radio)?;
        }
        self.write_speeds()?;
        if self.family == Family::Double {
            self.use_both_halves()?;
        }

        self.tell_channels_newer()?;
        // From what size it asks for permission before it sends something.
        let protection = Body::default().word(0x92B).word(2);
        let protection = order(radio::PROTECTION, protection);
        self.ask(Order::NEWER_RADIO, &protection.0)?;
        self.limit_power_newer()?;

        // From how many degrees on it slows down, and at how many it stops, in each half of its radio.
        const COOLS_DOWN: [&[u8]; 2] = [
            b"ThermalProtGband 0 100 90 80 30 1 1 115 105 5",
            b"ThermalProtAband 1 100 90 80 30 1 1 115 105 5",
        ];
        for text in [COOLS_DOWN[0], COOLS_DOWN[1], STAYS_AWAKE] {
            const TEXT: u16 = 2;
            // With the zero that it ends with.
            let text = order(TEXT, setting(text, text.len() as u16 + 1));
            self.tell(Order::NEWER_SETTING, &text.0)?;
        }

        self.clear_counts(EVERYONE.into())?;
        // Nobody has said yet in which band it is going to be.
        self.use_half(Band::Two)?;
        // Only what is for this computer, for everyone, or about networks.
        let filter = Body::default().zeros(4).word(1 << 31).zeros(4 + 1 + 51);
        self.ask(Order::NEWER_RADIO, &order(radio::FILTER, filter).0)?;
        Ok(())
    }

    /// Each half of its radio works on its own. If it does not answer, it goes on as it is.
    fn use_both_halves(&mut self) -> Result<(), L::Error> {
        const HALVES: u16 = 0;
        let both = order(HALVES, Body::new(&[1, 0, 0, 0]));
        match self.ask(Order::NEWER_HALVES, &both.0) {
            Ok(_) | Err(Failure::Silent) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Writes a register through its program, because it does not let it be done from here.
    fn write_through(&mut self, register: u32, value: u32) -> Result<(), L::Error> {
        const REGISTER: u16 = 0;
        let own = order(REGISTER, Body::default().word(register).word(value));
        self.ask(Order::NEWER_REGISTER, &own.0)?;
        Ok(())
    }

    /// Those of the frames that do not choose theirs, one after another.
    fn write_speeds(&mut self) -> Result<(), L::Error> {
        const NEWER: u32 = 1 << 6;
        /// 1, 2, 5.5 and 11 Mb/s, and from 6 to 54 Mb/s, as the radio numbers them.
        const ALL: [u32; 12] = [
            0,
            1,
            2,
            3,
            NEWER | 11,
            NEWER | 15,
            NEWER | 10,
            NEWER | 14,
            NEWER | 9,
            NEWER | 13,
            NEWER | 8,
            NEWER | 12,
        ];
        const IS_OF_ALL: u32 = 1 << 6;
        const WRITES: u32 = 1 << 31 | 1 << 16;
        for (entry, speed) in (u32::from(SPEEDS)..).zip(ALL) {
            if self.family == Family::Last {
                self.write_through(register::LAST_SPEED_VALUE, speed)?;
                self.write_through(register::LAST_SPEED_KIND, IS_OF_ALL)?;
                self.write_through(register::LAST_SPEED, WRITES | entry)?;
                continue;
            }
            self.link.write(register::SPEED_VALUE, speed)?;
            self.link.write(register::SPEED_KIND, IS_OF_ALL)?;
            self.link.write(register::SPEED, WRITES | entry)?;
        }
        Ok(())
    }

    fn tell_channels_newer(&mut self) -> Result<(), L::Error> {
        const CHANNELS: u16 = 2;
        let ([two, five], all) = all_channels(self.has_five);
        let own = Body::new(&[two, five, 0, 0]).bytes(&all).part(CHANNELS);
        let body = Body::new(ANYWHERE).bytes(&[0, 3, 3, 0]).bytes(&own);
        self.ask(Order::NEWER_CHANNELS, &body.0)?;
        Ok(())
    }

    fn limit_power_newer(&mut self) -> Result<(), L::Error> {
        const LIMITS: u16 = 1;
        const TOGETHER: usize = 3;
        // Also those that are between two, for those that use more width.
        const FIVE: [u8; 51] = [
            36, 38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 62, 64, 100, 102, 104, 106, 108,
            110, 112, 114, 116, 118, 120, 122, 124, 126, 128, 132, 134, 136, 138, 140, 142, 144,
            149, 151, 153, 155, 157, 159, 161, 163, 165, 167, 169, 173, 175, 177,
        ];
        let bands: [(u8, &[u8]); 2] = [(1, &TWO), (2, &FIVE)];
        for (band, all) in &bands[..1 + usize::from(self.has_five)] {
            let mut left = all.chunks(TOGETHER).peekable();
            while let Some(some) = left.next() {
                let is_last = left.peek().is_none();
                let start = Body::default().zeros(4);
                let start = start.bytes(&[some.len() as u8, *band, is_last.into(), 0]);
                let mut body = start.bytes(ANYWHERE).zeros(32);
                for &channel in some {
                    body = body.bytes(&[channel]).bytes(&powers(*band == 1).0);
                }
                self.ask(Order::NEWER_POWER, &order(LIMITS, body).0)?;
            }
        }
        Ok(())
    }
}

/// The most power of each speed of a channel. Each kind has its place, which is not always full.
fn powers(has_old: bool) -> Body {
    let some = |body: Body, used: usize, all: usize| {
        let body = body.bytes(&[MOST_POWER].repeat(used));
        body.bytes(&[WITHOUT_LIMIT].repeat(all - used))
    };
    // Those of 802.11b, a and g, and n.
    let mut body = some(Body::default(), if has_old { 4 } else { 0 }, 4);
    body = some(body, 8, 40);
    body = some(body, 17, 17);
    // Those of 802.11ac for each width.
    for _ in 0..4 {
        body = some(body, 10, 12);
    }
    // And those of 802.11ax and be.
    some(body, 7 * 12 + 16 * 16, 7 * 12 + 16 * 16)
}
