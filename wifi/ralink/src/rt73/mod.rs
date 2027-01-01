//! The chips from just before 802.11n: the RT73 by USB, which are the RT2571W and the RT2671, and the
//! RT61 by PCI, which are the RT2561, the RT2561S and the RT2661. Their registers, their frames and
//! their radios have nothing to do with those of the RT2800, but what is asked of them is the same.
//!
//! What ends in `_73` is for both.

pub(crate) mod air;
pub(crate) mod fuse;
mod tables;

use crate::air::speed;
use crate::chip::Chip;
use crate::link::Link;
use crate::mac::Manners;
use crate::rates::Rates;
use crate::start::Step;
use crate::watch::is_time;
use crate::{Failure, Result, firmware};
use fuse::{Antenna, Fuse};
use wifi::{Band, Channel, Mac};
use wifi_card::network::{self, Wait};

mod register {
    pub const WHO: u16 = 0x3000;
    pub const RESETS: u16 = 0x3004;
    pub const OWN: u16 = 0x3008;
    pub const NETWORK: u16 = 0x3010;
    pub const LARGEST: u16 = 0x3018;
    pub const PAUSES: u16 = 0x3020;
    pub const SLOTS: u16 = 0x3024;
    pub const POWER: u16 = 0x3028;
    pub const WAKES_ALONE: u16 = 0x302C;
    pub const STATE: u16 = 0x3030;
    pub const PINS: u16 = 0x3034;
    pub const HEARS: u16 = 0x3040;
    pub const ANSWERS: u16 = 0x3050;
    pub const RATES: u16 = 0x3054;
    pub const BEACONS: u16 = 0x3064;
    pub const AMPLIFIERS: u16 = 0x3080;
    pub const TURN: u16 = 0x3084;
    pub const BASE: u16 = 0x308C;
    pub const RADIO: u16 = 0x3090;
    pub const KEYS: u16 = 0x30A0;
    pub const WRONG: u16 = 0x30C0;
    pub const NOISE: u16 = 0x30C4;
    pub const TRIES: u16 = 0x30D0;
}

/// Stops hearing.
const IS_DEAF: u32 = 1 << 16;
/// How long each part takes at most to do what it is told.
const PATIENCE: u64 = 10;

/// Where the registers are that are not in the same place by USB and by PCI.
struct Places {
    /// How many slots each kind of traffic waits, and the two exponents of what it waits by chance.
    waits: [u16; 3],
    /// How long it can speak.
    most: u16,
    beacons: u16,
    /// The pin with the switch.
    switch: u32,
}

const BY_USB: Places = Places {
    waits: [0x400, 0x404, 0x408],
    most: 0x40C,
    beacons: 0x2400,
    switch: 1 << 7,
};

const BY_PCI: Places = Places {
    waits: [0x3420, 0x3424, 0x3428],
    most: 0x3474,
    beacons: 0x2C00,
    switch: 1 << 5,
};

/// What is known of the chip.
pub(crate) struct Rt73 {
    pub fuse: Fuse,
    /// How much power each frame is sent with in the channel where it is.
    power: u8,
    /// What each kind of traffic waits: how many slots, and the two exponents of what it waits by
    /// chance.
    waits: [[u8; 3]; 4],
    /// How much what is heard is amplified.
    pub level: u8,
    /// What it says of how many times the frames have been tried is of all of them together, so for a
    /// while all of them go with the same speed.
    speed: Option<u16>,
    since: u64,
    sent: u32,
    /// How many have been sent since it was last asked what became of them.
    pub unread: u32,
}

impl Rt73 {
    pub const NEW: Self = Self {
        fuse: Fuse::EMPTY,
        power: 0,
        waits: [[2, 5, 10]; 4],
        level: 0,
        speed: None,
        since: 0,
        sent: 0,
        unread: 0,
    };

    pub fn waits(&self, queue: u8) -> [u8; 3] {
        self.waits[usize::from(queue & 3)]
    }

    /// Keeps what the network says, in the order in which it says it.
    pub fn keep_waits(&mut self, waits: [Wait; 4]) {
        // Voice goes first, then video, the usual one and that of the background.
        let waits = [waits[3], waits[2], waits[0], waits[1]];
        self.waits = waits.map(|wait| {
            let exponent = |most: u16| (u32::from(most) + 1).ilog2() as u8 & 0xF;
            [
                wait.slots & 0xF,
                exponent(wait.least),
                exponent(wait.longest),
            ]
        });
    }

    /// If all of them have already gone for long enough with the same speed, which one it was and how
    /// many they were.
    pub fn is_over(&self, now: u64, each: u64) -> Option<(u16, u32)> {
        let is_soon = now.saturating_sub(self.since) < each;
        let speed = self.speed.filter(|_| !is_soon)?;
        Some((speed, self.sent))
    }

    pub fn power(&self) -> u8 {
        self.power
    }

    /// With which speed the next frame goes.
    pub fn choose(&mut self, rates: &mut Rates, now: u64) -> u16 {
        self.sent += 1;
        if let Some(speed) = self.speed {
            return speed;
        }
        let (speed, _) = rates.choose();
        (self.speed, self.since, self.sent) = (Some(speed), now, 1);
        speed
    }

    /// It no longer matters how what was sent went.
    pub fn forget_speed(&mut self) {
        (self.speed, self.sent) = (None, 0);
    }
}

/// The channel, by its place in the tables.
fn place(radio: fuse::Radio, number: u8) -> Option<usize> {
    const IN_TWO: usize = 14;
    let place = tables::CHANNELS.iter().position(|own| own.0 == number)?;
    (place < IN_TWO || radio.has_five()).then_some(place)
}

/// How strongly the network is heard decides between which limits what is heard is amplified, and at
/// first it is enough by itself. `signal` is that of the network, if it is in one.
fn next_level(before: u8, signal: Option<i8>, noise: u32, is_five: bool, amplifies: bool) -> u8 {
    const MUCH: u32 = 512;
    const LITTLE: u32 = 100;
    const STEP: u8 = 4;
    const NOTHING: i32 = -128;
    let own = signal.map_or(NOTHING, i32::from);
    let (mut least, mut most) = match own {
        _ if is_five => (0x28, 0x48),
        -81.. => (0x1C, 0x40),
        -83..=-82 => (0x1C, 0x20),
        _ => (0x1C, 0x1C),
    };
    if amplifies {
        least += if is_five { 0x10 } else { 0x14 };
        most += 0x10;
    }
    if signal.is_some() {
        match own {
            -34.. => return 0x60,
            -58..=-35 => return most as u8,
            -66..=-59 => return least as u8 + 0x10,
            -74..=-67 => return least as u8 + 0x08,
            _ => {}
        }
        most = (most - 2 * (-74 - own)).max(least);
        if i32::from(before) > most {
            return most as u8;
        }
    }
    let (least, most) = (least as u8, most as u8);
    match noise {
        _ if noise > MUCH && before < most => (before + STEP).min(most),
        _ if noise < LITTLE && before > least => before.saturating_sub(STEP).max(least),
        _ => before,
    }
}

/// The same with the RT61, which goes slower and does not go as low.
fn next_level_61(before: u8, signal: Option<i8>, noise: u32, is_five: bool, amplifies: bool) -> u8 {
    const MUCH: u32 = 512;
    const LITTLE: u32 = 100;
    let (mut least, mut most) = if is_five { (0x28, 0x48) } else { (0x20, 0x40) };
    if amplifies {
        (least, most) = (least + 0x10, most + 0x10);
    }
    match signal {
        Some(-35..) => return 0x60,
        Some(-58..=-36) => return most,
        Some(-66..=-59) => return least + 0x10,
        Some(-74..=-67) => return least + 0x08,
        Some(own) => {
            let less = 2 * (-74 - i32::from(own));
            most = (i32::from(most) - less).max(least.into()) as u8;
            if before > most {
                return most;
            }
        }
        None => {}
    }
    match noise {
        _ if noise > MUCH && before < most => before + 1,
        _ if noise < LITTLE && before > least => before - 1,
        _ => before,
    }
}

impl<L: Link> Chip<L> {
    fn places(&self) -> Places {
        if self.model.is_61() { BY_PCI } else { BY_USB }
    }

    pub(crate) fn identify_73(&mut self) -> Result<(), L::Error> {
        const TRIES: u32 = 100;
        const BY_USB: &[u32] = &[0x2573];
        const BY_PCI: &[u32] = &[0x2561, 0x2661];
        let own = if self.model.is_61() { BY_PCI } else { BY_USB };
        let mut value = 0;
        for _ in 0..TRIES {
            value = self.link.read(register::WHO)?;
            if value != 0 {
                break;
            }
            self.link.sleep(1);
        }
        match value {
            0 | 0xFFFF_FFFF => Err(Failure::Silent),
            _ if own.contains(&(value >> 4 & 0xFFFF)) && value & 0xF != 0 => Ok(()),
            _ => Err(Failure::Model(value)),
        }
    }

    pub(crate) fn start_73(&mut self, file: &[u8]) -> Result<(), L::Error> {
        let program = firmware::program(file, self.model, None).ok_or(Failure::File)?;
        self.step = Step::FindOut;
        let is_61 = self.model.is_61();
        if is_61 {
            // It does not save power.
            self.link.write(0x0010, 0b111)?;
        }
        let inside = self.link.read_inside(None)?;
        self.old = Rt73 {
            fuse: Fuse::read(&inside, self.spare, self.model)?,
            ..Rt73::NEW
        };
        self.fuse.mac = self.old.fuse.mac;
        // The pin of the switch is to be read.
        match is_61 {
            true => self.link.change(register::PINS, 0, 1 << 13)?,
            false => self.link.change(register::PINS, 1 << 15, 0)?,
        }
        if !self.is_allowed_73()? {
            return Err(Failure::SwitchedOff);
        }
        self.step = Step::Code;
        self.link.load(program, true)?;
        if is_61 {
            self.reset_73()?;
        }
        self.step = Step::Prepare;
        if is_61 {
            self.silence_61()?;
            self.link.open()?;
        }
        self.prepare_73()?;
        self.step = Step::Radio;
        self.prepare_baseband_73()?;
        if is_61 {
            // Now what arrives can be left in the memory.
            self.link.change(0x3458, 0, 1 << 0)?;
        }
        self.set_lights_73(None)?;
        self.link.change(register::HEARS, 0, IS_DEAF)?;
        self.introduce_73()?;
        self.go_73(Channel {
            band: Band::Two,
            number: 1,
        })?;
        self.step = Step::Ready;
        Ok(())
    }

    fn is_allowed_73(&mut self) -> Result<bool, L::Error> {
        let has_switch = self.old.fuse.has_switch;
        Ok(!has_switch || self.link.read(register::PINS)? & self.places().switch != 0)
    }

    /// Nobody would attend to it if it interrupted.
    fn silence_61(&mut self) -> Result<(), L::Error> {
        self.link.write(0x346C, 0xFF87)?;
        self.link.write(0x0018, 0x1FF)
    }

    /// Its part that speaks and the baseband begin again.
    fn reset_73(&mut self) -> Result<(), L::Error> {
        const RESETS: u32 = 0b11;
        const IS_READY: u32 = 1 << 2;
        self.link.change(register::RESETS, 0, RESETS)?;
        self.link.change(register::RESETS, RESETS, 0)?;
        self.link.change(register::RESETS, 0, IS_READY)
    }

    fn prepare_73(&mut self) -> Result<(), L::Error> {
        let is_61 = self.model.is_61();
        const NUMBERS: u32 = 1 << 15;
        const DOES_NOT_WAIT: u32 = 1 << 26;
        self.link
            .change(register::HEARS, IS_DEAF | DOES_NOT_WAIT, NUMBERS)?;
        // Which registers of the baseband say what is written before each frame.
        let which = |all: [u8; 4]| u32::from_le_bytes(all.map(|one| one | 0x80));
        self.link.write(0x3044, which([47, 30, 42, 30]))?;
        self.link.write(0x3048, which([13, 12, 11, 10]))?;
        self.link
            .change(0x304C, 0xFF_FFFF, which([7, 6, 5, 0]) & 0xFF_FFFF)?;
        // How long the answers to each speed last.
        self.link
            .write(0x305C, u32::from_le_bytes([59, 53, 49, 46]))?;
        self.link
            .write(0x3060, u32::from_le_bytes([44, 42, 42, 42]))?;
        self.link.change(register::BEACONS, 0xFF1F_FFFF, 0)?;
        self.link.write(0x307C, 0xF)?;
        self.link.change(register::LARGEST, 0, 0xFFF)?;
        self.link
            .write(register::POWER, if is_61 { 0x71C } else { 0x718 })?;
        self.wake_73()?;
        self.link
            .write(register::PINS, if is_61 { 0xE000 } else { 0x7F00 })?;
        // The keys, and with which ones it would encrypt. The chip does not have to know any.
        for at in 0..6 {
            self.link.write(register::KEYS + 4 * at, 0)?;
        }
        let is_new = self.old.fuse.radio.is_new() && !is_61;
        let turn = 0x23B0 | u32::from(is_new) << 16;
        self.link.write(register::TURN, turn)?;
        let (first, last) = if is_61 {
            (0x060A_100C, 0x0A08)
        } else {
            (0x0004_0A06, 0x0408)
        };
        self.link.write(0x3094, first)?;
        self.link.write(0x3098, 0x0008_0606)?;
        self.link.write(0x309C, last)?;
        if is_61 {
            // The bus, its tests, and the answers of its program.
            self.link.write(0x3460, 0x28CA_4404)?;
            self.link.write(0x3484, 0x200)?;
            self.link.write(0x2104, !0)?;
        }
        self.link.change(register::SLOTS, 1 << 16, 0)?;
        // It does not have beacons of its own.
        for which in 0..4 {
            self.link.write(self.places().beacons + 0x100 * which, 0)?;
        }
        // What it has counted is lost when it is read.
        for at in 0..3 {
            self.link.read(register::WRONG + 4 * at)?;
        }
        self.reset_73()
    }

    fn wake_73(&mut self) -> Result<(), L::Error> {
        const TRIES: u32 = 100;
        const SLEEPS: u32 = 1 << 1;
        const WAKES: u32 = 1 << 2;
        const IS_AWAKE: u32 = 1 << 3;
        let order = self.link.read(register::STATE)? & !SLEEPS | WAKES;
        self.link.write(register::STATE, order)?;
        for _ in 0..TRIES {
            if self.link.read(register::STATE)? & IS_AWAKE != 0 {
                return Ok(());
            }
            self.link.write(register::STATE, order)?;
            self.link.sleep(10);
        }
        Err(Failure::Silent)
    }

    fn base_73(&mut self, order: u32) -> Result<(), L::Error> {
        const IS_BUSY: u32 = 1 << 16;
        self.link.until(register::BASE, IS_BUSY, 0, PATIENCE)?;
        self.link.write(register::BASE, order | IS_BUSY)
    }

    fn write_base_73(&mut self, at: u8, value: u8) -> Result<(), L::Error> {
        self.base_73(u32::from(at) << 8 | u32::from(value))
    }

    fn read_base_73(&mut self, at: u8) -> Result<u8, L::Error> {
        const READS: u32 = 1 << 15;
        self.base_73(u32::from(at) << 8 | READS)?;
        Ok(self.link.until(register::BASE, 1 << 16, 0, PATIENCE)? as u8)
    }

    fn write_radio_73(&mut self, value: u32) -> Result<(), L::Error> {
        const IS_BUSY: u32 = 1 << 31;
        self.link.until(register::RADIO, IS_BUSY, 0, PATIENCE)?;
        let is_long = self.old.fuse.radio.is_new() || self.model.is_61();
        let bits = 20 + u32::from(is_long);
        self.link
            .write(register::RADIO, value & 0xFF_FFFF | bits << 24 | IS_BUSY)
    }

    fn prepare_baseband_73(&mut self) -> Result<(), L::Error> {
        const TRIES: u32 = 100;
        let mut tries = 0;
        while [0, 0xFF].contains(&self.read_base_73(0)?) {
            tries += 1;
            if tries >= TRIES {
                return Err(Failure::Silent);
            }
            self.link.sleep(1);
        }
        let table = if self.model.is_61() {
            &tables::BASE_61[..]
        } else {
            &tables::BASE
        };
        for &(at, value) in table {
            self.write_base_73(at, value)?;
        }
        let own: alloc::vec::Vec<_> = self.old.fuse.base().collect();
        for (at, value) in own {
            self.write_base_73(at, value)?;
        }
        Ok(())
    }

    /// Who it is and what it hears, and how it speaks until it is in a network.
    fn introduce_73(&mut self) -> Result<(), L::Error> {
        const FOLLOWS: u32 = 1 << 17;
        const STAYS: u32 = 0xF_FFFF;
        const ALL_OF_IT: u8 = 0xFF;
        self.link.change(register::WAKES_ALONE, STAYS, 0)?;
        self.link.stay_awake()?;
        self.link.change(register::BEACONS, 0b11 << 17, FOLLOWS)?;
        let [a, b, c, d, e, f] = self.old.fuse.mac;
        self.link
            .write(register::OWN, u32::from_le_bytes([a, b, c, d]))?;
        self.link
            .write(register::OWN + 4, u32::from_le_bytes([e, f, ALL_OF_IT, 0]))?;
        self.set_network_73(None)?;

        // Out go the broken ones, those of control, those for others, those for the network, those of
        // another version and the answers.
        const OUT: u32 = 0b1_1111 << 17 | 1 << 22 | 1 << 25;
        const FOR_MANY: u32 = 0b11 << 23;
        const WAIT: u32 = 0x32;
        const TIME_PLACE: u32 = 24 << 9;
        self.link
            .change(register::HEARS, FOR_MANY | 0x7FFF, OUT | WAIT | TIME_PLACE)?;

        // When it tries again, it does it with the speed before, and it never goes down to those of
        // 802.11b.
        const LONG: u32 = 4 << 24;
        const SHORT: u32 = 7 << 28;
        const GOES_DOWN: u32 = 1 << 19;
        self.link.change(
            register::ANSWERS,
            0xFF << 24 | 0b111 << 20,
            SHORT | LONG | GOES_DOWN,
        )?;
        let manners = Manners {
            has_short_start: false,
            is_mixed: false,
            needed: 0,
            slot: 20,
            protection: 0,
        };
        self.set_manners_73(&manners, 0, Band::Two)?;
        self.set_waits_73(network::waits(&[], false))
    }

    pub(crate) fn set_network_73(&mut self, mac: Option<Mac>) -> Result<(), L::Error> {
        const IS_ONE: u8 = 3;
        let [a, b, c, d, e, f] = mac.unwrap_or_default();
        self.link
            .write(register::NETWORK, u32::from_le_bytes([a, b, c, d]))?;
        self.link
            .write(register::NETWORK + 4, u32::from_le_bytes([e, f, IS_ONE, 0]))?;
        let is_five = self.channel.is_some_and(|one| one.band != Band::Two);
        self.link.write(register::RATES, known_by_all(is_five))?;
        self.old.forget_speed();
        self.set_lights_73(None)
    }

    pub(crate) fn set_manners_73(
        &mut self,
        how: &Manners,
        interval: u16,
        band: Band,
    ) -> Result<(), L::Error> {
        const ANSWERS: u32 = 1 << 17;
        const SHORT_START: u32 = 1 << 18;
        let start = if how.has_short_start { SHORT_START } else { 0 };
        self.link
            .change(register::ANSWERS, SHORT_START, ANSWERS | start)?;
        let needed = match how.needed {
            0 => known_by_all(band != Band::Two),
            needed => needed,
        };
        self.link.write(register::RATES, needed)?;
        self.link
            .put(register::BEACONS, 0xFFFF, u32::from(interval) * 16)?;
        self.link.put(register::SLOTS, 0xFF, how.slot)?;
        // Before an answer, the same after a fast one, and after something that was not understood.
        let wait = 10 + (10 + 2 * how.slot) + 304;
        self.link.write(register::PAUSES, wait << 16 | 3 << 8 | 10)
    }

    /// In the order in which the network says them.
    pub(crate) fn set_waits_73(&mut self, waits: [Wait; 4]) -> Result<(), L::Error> {
        let places = self.places();
        self.old.keep_waits(waits);
        let most = [waits[3], waits[2], waits[0], waits[1]].map(|wait| wait.most);
        for (queue, (own, most)) in self.old.waits.into_iter().zip(most).enumerate() {
            let half = 0xFFFF << (queue % 2 * 16);
            let at = places.most + 4 * (queue as u16 / 2);
            self.link.put(at, half, most.into())?;
            for (at, value) in places.waits.into_iter().zip(own) {
                self.link.put(at, 0xF << (queue * 4), value.into())?;
            }
        }
        Ok(())
    }

    /// The lights say that it is on, and in which band its network is.
    pub(crate) fn set_lights_73(&mut self, network: Option<Band>) -> Result<(), L::Error> {
        const IS_ON: u16 = 1 << 5;
        let network = match network {
            None => 0,
            Some(Band::Two) => 1 << 6,
            Some(_) => 1 << 7,
        };
        let lights = self.old.fuse.lights() | IS_ON | network;
        self.link.light(lights)
    }

    /// Goes to a channel. Meanwhile it does not hear.
    pub(crate) fn go_73(&mut self, channel: Channel) -> Result<(), L::Error> {
        self.link.change(register::HEARS, 0, IS_DEAF)?;
        self.tune_73(channel)?;
        self.set_antenna_73(channel.band != Band::Two)?;
        self.channel = Some(channel);
        const USUAL: u8 = 0x20;
        self.write_base_73(17, USUAL)?;
        self.old.level = USUAL;
        self.link.change(register::HEARS, IS_DEAF, 0)
    }

    pub(crate) fn can_tune_73(&self, number: u8) -> bool {
        place(self.old.fuse.radio, number).is_some()
    }

    fn tune_73(&mut self, channel: Channel) -> Result<(), L::Error> {
        /// In dBm, which is what the numbers of this chip are more or less.
        const ALLOWED: u8 = 20;
        const TUNES: u32 = 1 << 2;
        const POWER: u32 = 0x3E00;
        const CRYSTAL: u32 = 0x3_F000;
        let fuse = &self.old.fuse;
        let radio = fuse.radio;
        let place = place(radio, channel.number).ok_or(Failure::Nonsense)?;
        let power = fuse.power(place).min(ALLOWED);
        let crystal = u32::from(fuse.crystal) << 12 & CRYSTAL;
        let is_61 = self.model.is_61();
        let table = match (is_61, radio.is_new()) {
            (true, _) if fuse.is_other => &tables::CHANNELS_61_OTHER,
            (true, _) | (_, true) => &tables::CHANNELS,
            (false, false) => &tables::CHANNELS_OLD,
        };
        let [first, second, third, fourth] = table[place].1;
        let third = third & !(POWER | TUNES) | u32::from(power) << 9;
        let fourth = fourth & !CRYSTAL | crystal;
        self.old.power = power;

        let third_base = self.read_base_73(3)?;
        self.write_base_73(3, third_base & !1 | u8::from(!radio.is_new()))?;
        self.write_base_73(94, 6)?;
        for third in [third, third | TUNES, third] {
            for value in [first, second, third, fourth] {
                self.write_radio_73(value)?;
            }
            if is_61 {
                self.link.pause(200)?;
            }
        }
        match is_61 {
            true => self.link.sleep(1),
            false => self.link.pause(10)?,
        }
        Ok(())
    }

    fn set_antenna_73(&mut self, is_five: bool) -> Result<(), L::Error> {
        const ENDS: u8 = 1 << 5;
        const IN_TWO: u32 = 1 << 16;
        const IN_FIVE: u32 = 1 << 17;
        let fuse = &self.old.fuse;
        let (antenna, radio) = (fuse.antenna, fuse.radio);
        let (knows_kind, which) = (fuse.knows_kind, fuse.amplifies[usize::from(is_five)]);
        let table = if is_five {
            tables::BASE_FIVE
        } else {
            tables::BASE_TWO
        };
        for (at, values) in table {
            self.write_base_73(at, values[usize::from(which)])?;
        }
        let amplifier = if is_five { IN_FIVE } else { IN_TWO };
        self.link
            .change(register::AMPLIFIERS, IN_TWO | IN_FIVE, amplifier)?;

        if self.old.fuse.is_single {
            return self.set_single_61(antenna);
        }
        // Those that choose by themselves with which one each frame is heard.
        let is_smart = matches!(radio, fuse::Radio::Rf5325 | fuse::Radio::Rf2529);
        let third = self.read_base_73(3)? & !1 | u8::from(is_smart);
        let mut fourth = self.read_base_73(4)? & !(0b11 | ENDS);
        let mut last = self.read_base_73(77)?;
        let is_any = antenna == Antenna::Any;
        fourth |= if is_any { 2 } else { 1 };
        let ends = match radio.has_five() {
            true => is_any && (!knows_kind || self.model.is_61()) && !is_five,
            false => !knows_kind,
        };
        if ends {
            fourth |= ENDS;
        }
        // In 5 GHz they are the other way round.
        match antenna {
            Antenna::Any => {}
            _ if (antenna == Antenna::First) != is_five => last |= 0b11,
            _ => last &= !0b11,
        }
        self.write_base_73(77, last)?;
        self.write_base_73(3, third)?;
        self.write_base_73(4, fourth)
    }

    /// The one that only has one antenna: two pins say which one.
    fn set_single_61(&mut self, antenna: Antenna) -> Result<(), L::Error> {
        const OUTPUTS: u32 = 0b11 << 11;
        const FIRST: u32 = 1 << 3;
        const SECOND: u32 = 1 << 4;
        let fourth = self.read_base_73(4)? & !0b11 | 1;
        let last = self.read_base_73(77)? & !0b11;
        let (last, pin) = match antenna {
            Antenna::First => (last, FIRST),
            _ => (last | 0b11, SECOND),
        };
        self.link
            .change(register::PINS, OUTPUTS | FIRST | SECOND, pin)?;
        self.write_base_73(77, last)?;
        self.write_base_73(4, fourth)
    }

    /// How what arrives is measured where it is.
    pub(crate) fn ear_73(&self) -> air::Ear {
        let is_five = self.channel.is_some_and(|one| one.band != Band::Two);
        air::Ear {
            gain: self.old.fuse.gain(is_five),
            is_five,
            amplifies: self.old.fuse.amplifies[usize::from(is_five)],
            is_61: self.model.is_61(),
        }
    }

    pub(crate) fn look_after_73(&mut self) -> Result<(), L::Error> {
        let now = self.link.now();
        if is_time(&mut self.watch.switched, now, 1000) && !self.is_allowed_73()? {
            return Err(Failure::SwitchedOff);
        }
        if self.is_searching() || !is_time(&mut self.watch.tuned, now, 1000) {
            return Ok(());
        }
        let noise = self.link.read(register::NOISE)? >> 16;
        let signal = self.is_in().then(|| self.watch.signal().unwrap_or(-128));
        let ear = self.ear_73();
        let next = if ear.is_61 { next_level_61 } else { next_level };
        let level = next(self.old.level, signal, noise, ear.is_five, ear.amplifies);
        if level != self.old.level {
            self.write_base_73(17, level)?;
            self.old.level = level;
        }
        Ok(())
    }

    /// Learns from what it says of each frame. `goes_down` is whether it tries again with the speed
    /// before.
    pub(crate) fn learn_each(
        &mut self,
        rates: &mut Rates,
        goes_down: bool,
    ) -> Result<(), L::Error> {
        /// So that it always ends.
        const MOST: usize = 64;
        self.old.unread = 0;
        for _ in 0..MOST {
            let Some(one) = self.link.became()? else {
                break;
            };
            rates.learn_one(one.mark, one.retries, one.is_sent, goes_down);
        }
        rates.look(self.link.now());
        Ok(())
    }

    /// Learns from what it has counted of the frames that have been sent with the same speed, and lets
    /// another one be chosen.
    pub(crate) fn learn_73(&mut self, rates: &mut Rates) -> Result<(), L::Error> {
        const EACH: u64 = 50;
        let now = self.link.now();
        if self.model.is_61() {
            return self.learn_each(rates, true);
        }
        let Some((first, most)) = self.old.is_over(now, EACH) else {
            return Ok(());
        };
        let two = |value: u32| [value & 0xFFFF, value >> 16];
        let [at_once, again] = two(self.link.read(register::TRIES)?);
        let [later, never] = two(self.link.read(register::TRIES + 4)?);
        // Those of 802.11b are always tried again with the same one.
        let next = |speed: u16| match speed & speed::KIND {
            speed::OLDEST => speed,
            _ => speed::next(speed),
        };
        let slowest = match first & speed::KIND {
            speed::OLDEST => first,
            _ => speed::OLD,
        };
        let ways = [
            (at_once, first, true),
            (again, next(first), true),
            (later, next(next(first)), true),
            (never, slowest, false),
        ];
        for (tries, (count, last, is_sent)) in ways.into_iter().enumerate() {
            let count = count.min(most);
            if tries > 0 && is_sent && last == first {
                // The first time it did not arrive, and it was with the same one.
                rates.learn(first, first, false, count);
            }
            rates.learn(first, last, is_sent, count);
        }
        rates.look(now);
        self.old.forget_speed();
        Ok(())
    }

    pub(crate) fn turn_off_73(&mut self) -> Result<(), L::Error> {
        self.link.change(register::HEARS, 0, IS_DEAF)?;
        self.link.light(self.old.fuse.lights())?;
        self.link.write(register::POWER, 0x1818)?;
        self.link.write(register::BEACONS, 0)?;
        self.link.stop_hearing()
    }
}

/// Those that everybody understands: all of those of 802.11b, or three of those of 802.11a.
fn known_by_all(is_five: bool) -> u32 {
    if is_five { 0x150 } else { 0xF }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_much_is_amplified() {
        let two = |before, signal, noise| next_level(before, signal, noise, false, false);
        // It is so near that it does not matter how much there is.
        assert_eq!(
            [-20, -40, -60, -70].map(|own| two(0x20, Some(own), 0)),
            [0x60, 0x40, 0x2C, 0x24]
        );
        // Farther, it depends on the noise.
        assert_eq!(two(0x20, Some(-78), 600), 0x24);
        assert_eq!(two(0x20, Some(-78), 300), 0x20);
        assert_eq!(two(0x20, Some(-78), 50), 0x1C);
        assert_eq!(two(0x40, Some(-78), 600), 0x38);
        for own in -128..-83 {
            assert_eq!(two(0x20, Some(own), 9999), 0x1C);
        }
        // Out of a network it only depends on the noise.
        assert_eq!(two(0x20, None, 9999), 0x20);
        assert_eq!(next_level(0x20, None, 9999, true, false), 0x24);
        assert_eq!(next_level(0x20, Some(-50), 0, true, true), 0x58);
    }
}
