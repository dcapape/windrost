//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::air::EVERYONE;
use crate::chip::Chip;
use crate::message::Order;
use crate::records::{self, Body};
use crate::registers::SOON;
use crate::{Bus, Failure, Result};
use wifi::station::Network;
use wifi::{Band, Channel};

mod register {
    pub const MODEL: u32 = 0x7001_0200;
    /// What its program says of itself.
    pub const PROGRAM: u32 = 0x7C06_00F0;
    pub const PROGRAM_MODE: u32 = 0x0041_F23C;
    pub const RESET: u32 = 0x7000_2600;
    pub const ENDPOINTS: u32 = 0x7401_1890;

    pub const DOWNLOAD: u32 = 0x7400_0008;
    pub const USB_LIMITS: u32 = 0x7400_000C;
    pub const USB: u32 = 0x7400_0018;
    pub const RESET_STATE: u32 = 0x7400_0A20;
    pub const RESET_CHOICE: u32 = 0x7400_0A24;

    pub const QUEUES: u32 = 0x7C02_4208;
    pub const QUEUE: u32 = 0x7C02_4600;
    pub const ORDER: u32 = 0x7C02_600C;
    pub const REFILL: u32 = 0x7C02_6010;
    pub const LARGEST: u32 = 0x7C02_601C;
    pub const SHARE: u32 = 0x7C02_6020;
    pub const GROUPS: u32 = 0x7C02_6060;
    pub const TURNS: u32 = 0x7C02_6070;
    pub const HOST: u32 = 0x7C02_7030;
    pub const IS_NEW: u32 = 0x5400_0120;

    pub const HEADERS: u32 = 0x820C_D000;
    pub const LONGEST: u32 = 0x820C_D004;
    pub const TABLE: u32 = 0x820D_4230;
    pub const MEMORY: u32 = 0x820C_8000;

    pub const TIMES: u32 = 0x820E_4000;
    pub const STOP: u32 = 0x820E_3080;
    pub const LAST_SPEED: u32 = 0x820E_2084;
}

/// How many entries the table of those that it speaks to has.
const TABLE: u32 = 20;
/// The channels where it can be, except the last one of 2.4 GHz, which is only used in Japan.
const TWO: core::ops::RangeInclusive<u8> = 1..=13;
const FIVE: [u8; 25] = [
    36, 40, 44, 48, 52, 56, 60, 64, 100, 104, 108, 112, 116, 120, 124, 128, 132, 136, 140, 144,
    149, 153, 157, 161, 165,
];

/// What goes where the letters of the country would.
const ANYWHERE: &[u8; 4] = b"00\0\0";

/// Those that it has.
pub fn channels(has_five: bool) -> impl Iterator<Item = Channel> + Clone {
    let of = |band| move |number| Channel { band, number };
    let five = FIVE.into_iter().filter(move |_| has_five);
    TWO.map(of(Band::Two)).chain(five.map(of(Band::Five)))
}

impl<B: Bus> Chip<B> {
    /// Leaves it as when it is plugged in, and with its program working.
    pub fn start(&mut self, patch: &[u8], code: &[u8]) -> Result<(), B::Error> {
        const KNOWN: u32 = 0x7961;
        const TRIES: u32 = 3;
        let model = self.read(register::MODEL)? & 0xFFFF;
        if model != KNOWN {
            return Err(Failure::Model(model));
        }
        let mut tries = 1;
        loop {
            self.forget();
            match self.start_once(patch, code) {
                Err(Failure::File) => return Err(Failure::File),
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
            self.reset()?;
        }
    }

    fn start_once(&mut self, patch: &[u8], code: &[u8]) -> Result<(), B::Error> {
        const HAS_POWER: u32 = 1 << 0;
        const IS_READY: u32 = 0b11;
        const LOADS: u32 = 1 << 3;
        const USUAL: u32 = 0;
        if self.read(register::PROGRAM)? & IS_READY != 0 {
            // Someone has already used it.
            self.reset()?;
        }
        self.give_power()?;
        self.until(register::PROGRAM, HAS_POWER, HAS_POWER, 500)?;
        self.open_ways()?;
        self.write(register::PROGRAM_MODE, USUAL)?;
        self.change(register::DOWNLOAD, 0, LOADS)?;
        self.load_patch(patch)?;
        self.load_code(code)?;
        self.until(register::PROGRAM, IS_READY, IS_READY, 1500)?;
        self.find_out()?;
        self.tell(Order::LOG, &[1, 0, 0, 0])?;
        self.change(register::DOWNLOAD, LOADS, 0)?;
        self.prepare()
    }

    /// Resets the half of the wifi, which leaves that of Bluetooth as it is.
    pub fn reset(&mut self) -> Result<(), B::Error> {
        const THROWS_AWAY: u32 = 1 << 19;
        const IS_BUSY: u32 = 0b11 << 30;
        const WHOLE: u32 = 1 << 0;
        const IS_DONE: u32 = 1 << 22;
        const PATIENCE: u64 = 1000;
        self.change(register::USB, 0, THROWS_AWAY)?;
        match self.until(register::USB, IS_BUSY, 0, SOON) {
            // It is reset all the same.
            Ok(()) | Err(Failure::Silent) => {}
            Err(error) => return Err(error),
        }
        self.keep_endpoints()?;
        let value = self.peek(register::RESET)?;
        self.poke(register::RESET, value | WHOLE)?;
        self.bus.sleep(1);
        let value = self.peek(register::RESET)?;
        self.poke(register::RESET, value & !WHOLE)?;
        self.poke(register::RESET_CHOICE, 0)?;
        let start = self.bus.now();
        loop {
            let waited = self.bus.now().saturating_sub(start);
            if self.peek(register::RESET_STATE)? & IS_DONE != 0 {
                break;
            }
            if waited >= PATIENCE {
                return Err(Failure::Silent);
            }
            self.bus.sleep(20);
        }
        // What it had to say belongs to before.
        while self.bus.receive()?.is_some() {}
        Ok(())
    }

    /// The endpoints are not reset with the rest.
    fn keep_endpoints(&mut self) -> Result<(), B::Error> {
        const ALL: u32 = 0b11_1111 << 4 | 0b111 << 20;
        let value = self.peek(register::ENDPOINTS)?;
        self.poke(register::ENDPOINTS, value & !ALL)
    }

    /// How what goes and comes through USB is shared out inside.
    fn open_ways(&mut self) -> Result<(), B::Error> {
        /// The queues that are used, and where the notes of each one start.
        const QUEUES: [(u32, u32); 7] = [
            (0, 0x080),
            (1, 0x0C0),
            (2, 0x100),
            (3, 0x140),
            (4, 0x180),
            (16, 0x280),
            (17, 0x2C0),
        ];
        const EACH: u32 = 4;
        for (queue, start) in QUEUES {
            let (register, all) = (register::QUEUE + queue * 4, 0xFFFF_00FF);
            self.change(register, all, start << 16 | EACH)?;
        }
        const SENDS: u32 = 1 << 0;
        const RECEIVES: u32 = 1 << 2;
        const IS_RECEIVING: u32 = 1 << 3;
        const LOADS_DIRECTLY: u32 = 1 << 9;
        const WITHOUT_NOTES: u32 = 1 << 21 | 1 << 28;
        const WITHOUT_RECEIVED_NOTES: u32 = 1 << 27;
        let set = WITHOUT_NOTES | LOADS_DIRECTLY | SENDS | RECEIVES;
        self.change(register::QUEUES, WITHOUT_RECEIVED_NOTES, 0)?;
        self.change(register::QUEUES, 0, set)?;
        self.change(register::REFILL, 0xFFFF_0000, 0xFFE0_0000)?;
        self.change(register::ORDER, 1 << 16, 0)?;
        self.change(register::LARGEST, 0x0FFF_0FFF, 1)?;
        for group in 0..16 {
            let share = if group < 5 { 0x0FFF_0003 } else { 0 };
            self.write(register::SHARE + group * 4, share)?;
        }
        const GROUPS: [u32; 4] = [0x3201_3201, 0x3201_3201, 0x5555_5444, 0x5555_5444];
        for (at, groups) in (0..).zip(GROUPS) {
            self.write(register::GROUPS + at * 4, groups)?;
        }
        self.write(register::TURNS, 0x7654_0132)?;
        self.write(register::TURNS + 4, 0xFEDC_BA98)?;
        self.change(register::IS_NEW, 0, 1 << 1)?;

        const THROWS_AWAY: u32 = 1 << 19;
        const WORKS: u32 = 1 << 22 | 1 << 23;
        const WITHOUT_FILLING: u32 = 1 << 18;
        const HAS_CLOCK: u32 = 1 << 20;
        const GIVES_UP: u32 = 1 << 16;
        const WHEN: u32 = 50_000 << 8;
        /// What it would wait for to send several things at once.
        const TOGETHER: u32 = 0xFFFF;
        self.change(register::USB, THROWS_AWAY, 0)?;
        self.change(register::USB, 0, WORKS | WITHOUT_FILLING | HAS_CLOCK)?;
        self.change(register::USB_LIMITS, 0x0FFF_FF00, WHEN)?;
        self.change(register::USB, 0, GIVES_UP)?;
        self.change(register::USB, TOGETHER, 0)?;
        self.change(register::USB_LIMITS, 0xFF, 0)?;

        // What its program tells comes through its own endpoint.
        const HAS_OWN: u32 = 1 << 6;
        self.until(register::QUEUES, IS_RECEIVING, 0, SOON)?;
        self.change(register::QUEUES, RECEIVES, 0)?;
        self.change(register::HOST, 0, HAS_OWN)?;
        self.change(register::QUEUES, 0, RECEIVES)?;
        self.keep_endpoints()
    }

    /// Asks it what it can do, and its address.
    fn find_out(&mut self) -> Result<(), B::Error> {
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
    fn prepare(&mut self) -> Result<(), B::Error> {
        /// Its adjustments are the ones that it has written inside.
        const ITS_OWN: [u8; 4] = [0, 1, 0, 0];
        const LONGEST: u32 = 1536 << 3;
        const LENGTH: u32 = 0x1FFF << 3;
        const TAKES_APART: u32 = 1 << 15;
        const CAN_TRANSLATE: u32 = 1 << 19;
        self.ask(Order::CALIBRATION, &ITS_OWN)?;
        self.change(register::LONGEST, LENGTH, LONGEST)?;
        self.change(register::HEADERS, 0, TAKES_APART)?;
        self.change(register::HEADERS, 0, CAN_TRANSLATE)?;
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
        self.ask(Order::RECEPTION, &self.place(first, antennas, 0))?;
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

    fn prepare_radio(&mut self, radio: u32) -> Result<(), B::Error> {
        const EACH: u32 = 0x1_0000;
        const COUNTS: u32 = 1 << 30;
        let mut change = |register, cleared, set| {
            let register: u32 = register;
            self.change(register + radio * EACH, cleared, set)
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

    pub fn clear_counts(&mut self, entry: u32) -> Result<(), B::Error> {
        const CLEARS: u32 = 1 << 12;
        const IS_BUSY: u32 = 1 << 31;
        self.change(register::TABLE, 0x3FF, entry | CLEARS)?;
        self.until(register::TABLE, IS_BUSY, 0, 5)
    }

    fn stay_awake(&mut self) -> Result<(), B::Error> {
        const ORDER: &[u8] = b"KeepFullPwr 1";
        let body = Body::default().zeros(2 + 1 + 1 + 2 + 2);
        let body = body.bytes(ORDER).zeros(320 - ORDER.len());
        self.tell(Order::SETTING, &body.0)?;
        Ok(())
    }

    /// Where it can be. In the channels where it may not speak first, it only listens until someone
    /// speaks.
    fn tell_channels(&mut self) -> Result<(), B::Error> {
        const ONLY_LISTENS: u32 = 1 << 1;
        const HAS_RADARS: u32 = 1 << 3;
        let all = channels(self.has_five);
        let two = all.clone().filter(|one| one.band == Band::Two).count();
        let five = all.clone().count() - two;
        let mut body = Body::new(ANYWHERE).bytes(&[0, 3, 3, 0]);
        body = body.bytes(&[two as u8, five as u8, 0, 0]);
        for channel in all {
            let has_radars = channel.band == Band::Five && (52..=144).contains(&channel.number);
            let mut flags = if channel.is_free() { 0 } else { ONLY_LISTENS };
            flags |= if has_radars { HAS_RADARS } else { 0 };
            body = body.half(channel.number.into()).zeros(2).word(flags);
        }
        self.tell(Order::CHANNELS, &body.0)?;
        Ok(())
    }

    /// The most that is allowed almost everywhere: nobody has said in which country it is.
    fn limit_power(&mut self) -> Result<(), B::Error> {
        /// 20 dBm, in halves.
        const MOST: u8 = 40;
        const WITHOUT_LIMIT: u8 = 127;
        const SPEEDS: usize = 161;
        /// Those of 802.11b, which come first.
        const OLD: usize = 4;
        const TOGETHER: usize = 8;
        const TWO: [u8; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];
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
                    let old = if band == 1 { MOST } else { WITHOUT_LIMIT };
                    body = body.bytes(&[channel]).bytes(&[old; OLD]);
                    body = body.bytes(&[MOST; SPEEDS - OLD]);
                }
                self.tell(Order::POWER, &body.0)?;
                // It has little memory for so much: this waits until it has read it.
                let question = Body::default().word(register::MEMORY).word(0);
                self.ask(Order::VALUE, &question.0)?;
            }
        }
        Ok(())
    }

    /// What it is told to go to a channel, always with 20 MHz.
    fn place(&self, channel: Channel, receives: u8, why: u8) -> alloc::vec::Vec<u8> {
        let Channel { band, number } = channel;
        let start = Body::new(&[number, number, 0, self.antennas, receives, why, 0, 0]);
        let start = start.half(0).bytes(&[band as u8, 0]).word(0);
        start.zeros(3 + 57).0
    }

    pub fn go_to(&mut self, network: &Network) -> Result<(), B::Error> {
        const USUAL: u8 = 0;
        const MAY_NOT_START: u8 = 5;
        const SHORT_SLOT: u16 = 1 << 10;
        let channel = network.channel;
        let why = if channel.is_free() {
            USUAL
        } else {
            MAY_NOT_START
        };
        let place = self.place(channel, self.antennas, why);
        self.ask(Order::SWITCH_CHANNEL, &place)?;
        let is_two = channel.band == Band::Two;
        self.set_times(is_two, !is_two || network.abilities & SHORT_SLOT != 0)
    }

    /// How long things last in the air.
    fn set_times(&mut self, is_two: bool, is_short: bool) -> Result<(), B::Error> {
        const IS_STILL: u32 = 0b11 << 8;
        const OLD: u32 = 231 | 48 << 16;
        const NEW: u32 = 60 | 28 << 16;
        /// 24 Mb/s, and 11 Mb/s.
        const LAST: [u32; 2] = [0x49, 0x03];
        let (between, slot) = (if is_two { 10 } else { 16 }, if is_short { 9 } else { 20 });
        self.change(register::STOP, 0, IS_STILL)?;
        self.write(register::TIMES + 0x90, OLD)?;
        self.write(register::TIMES + 0x94, NEW)?;
        let times = 360 | 2 << 10 | between << 16 | slot << 24;
        self.write(register::TIMES + 0xA4, times)?;
        self.change(
            register::LAST_SPEED,
            0x3FFF,
            LAST[usize::from(is_two && !is_short)],
        )?;
        self.change(register::STOP, IS_STILL, 0)
    }
}
