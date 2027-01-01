//! What the MT76x0 measures of itself: each time that it goes to a channel, and now and then while it
//! is there, because it changes with the heat.

use super::fuse::{Written, six, to_six};
use super::radio::{CALIBRATES, CORRECTS, GAIN, POWER, number};
use crate::Result;
use crate::chip::Chip;
use crate::link::{Link, Way};
use crate::mac::register;
use crate::order::SinglePart;
use wifi::Band;
use wifi_card::wide::Place;

/// What is known of how it is now.
#[derive(Default)]
pub(crate) struct Single {
    /// Where everything was measured for the last time.
    measured: Option<Place>,
    /// What the sensor said the last time.
    heat: Option<i32>,
    /// And what it said when the oscillator was adjusted.
    oscillator_heat: Option<i32>,
    /// How much has been added to the power because of the heat.
    added: i32,
    rounds: u32,
    next: u64,
}

impl<L: Link> Chip<L> {
    /// The oscillator, each time that it goes to another channel.
    pub(super) fn calibrate_oscillator(&mut self, center: u8) -> Result<(), L::Error> {
        const KIND: u8 = 0x70;
        const ALL_OF_IT: u8 = 0x30;
        const BEGINS: u8 = 1 << 7;
        if self.spot(CALIBRATES)? & KIND != ALL_OF_IT {
            return Ok(());
        }
        self.change_spot((0, 6), 0x0F, 0x09)?;
        if self.spot((0, 5))? != 0 {
            self.set_spot((0, 5), 0)?;
        }
        self.change_spot(CALIBRATES, 0b111, 0)?;
        let times = match center {
            3 | 4 | 10 => 0x53,
            2 | 5 | 6 | 8 | 11 | 12 => 0x43,
            _ => 0x63,
        };
        self.change_spot((0, 3), 0x77, times)?;
        self.change_spot(CALIBRATES, 0, BEGINS)?;
        self.link.pause(2200)
    }

    /// What is heard when there is nothing, which its program goes on measuring or not.
    pub(super) fn calibrate_offset(&mut self, goes_on: bool) -> Result<(), L::Error> {
        self.measure_single(SinglePart::Offset, goes_on.into())
    }

    /// Everything that has to be measured where it is going to stay. When it comes back from looking for
    /// networks, the rest is still right.
    pub(super) fn adjust_single(&mut self, place: Place) -> Result<(), L::Error> {
        if self.single.measured != Some(place) {
            self.measure_all(place)?;
            self.single.measured = Some(place);
        }
        self.calibrate_offset(true)
    }

    /// The order matters.
    fn measure_all(&mut self, place: Place) -> Result<(), L::Error> {
        const TAKES_TURNS: u32 = 0x2124;
        const ALONE: u32 = 0xFFFF_FF7E;
        let center = place.center();
        let band = u32::from(place.channel.band != Band::Two);
        self.single.measured = None;
        self.measure_single(SinglePart::Resistor, 0)?;
        self.calibrate_oscillator(center)?;
        let power = self.link.read(POWER)?;
        self.link.write(POWER, 0)?;
        self.link.pause(500)?;
        let turns = self.link.read(TAKES_TURNS)?;
        self.link.write(TAKES_TURNS, ALONE)?;
        self.calibrate_offset(false)?;
        for part in [
            SinglePart::Tank,
            SinglePart::SentLeak,
            SinglePart::SentBalance,
            SinglePart::SentDelay,
            SinglePart::HeardBalance,
            SinglePart::HeardDelay,
        ] {
            self.measure_single(part, band)?;
        }
        if L::WAY == Way::Pci {
            let about = u32::from(number(place.width)) << 8 | u32::from(center);
            self.measure_single(SinglePart::Distortion, about)?;
        }
        self.link.write(TAKES_TURNS, turns)?;
        self.link.write(POWER, power)?;
        self.link.sleep(100);
        Ok(())
    }

    /// Once a second, while it is not looking for anything.
    pub(crate) fn look_after_single(&mut self) -> Result<(), L::Error> {
        const EACH: u64 = 1000;
        let now = self.link.now();
        let Some(place) = self.place else {
            return Ok(());
        };
        if self.is_searching() || !self.is_adjusted || now < self.single.next {
            return Ok(());
        }
        self.single.next = now + EACH;
        self.single.rounds = self.single.rounds.wrapping_add(1);
        if self.single.rounds.is_multiple_of(5) && L::WAY == Way::Usb {
            self.follow_signal(place.channel.band)?;
        }
        // The first time at once, because nothing is known yet.
        if self.single.rounds % 10 == 1 {
            self.measure_heat()?;
            self.follow_heat_of_oscillator(place)?;
        }
        self.follow_heat_of_power(place)?;
        self.wake_up()
    }

    /// The stronger the network is, the less it has to be amplified.
    fn follow_signal(&mut self, band: Band) -> Result<(), L::Error> {
        let first = if band == Band::Two { 0x4E } else { 0x54 };
        let less = match self.watch.signal() {
            Some(-59..) => 0x20,
            Some(-69..) => 0x10,
            _ => 0,
        };
        self.link.put(GAIN, 0x7F << 8, first - less)
    }

    /// Asks the sensor. If it does not finish, what was known stays.
    fn measure_heat(&mut self) -> Result<(), L::Error> {
        const HOW: [((u8, u8), u8); 3] = [((7, 73), 0x02), ((0, 66), 0x23), ((0, 67), 0x01)];
        const STATE: u32 = 0x2088;
        const SAID: u32 = 0x208C;
        const IS_MEASURING: u32 = 1 << 4;
        const LOOKS: u32 = 2000;
        let mut before = [0; HOW.len()];
        for (before, (at, _)) in before.iter_mut().zip(HOW) {
            *before = self.spot(at)?;
        }
        for (at, value) in HOW {
            self.set_spot(at, value)?;
        }
        self.link.write(STATE, 0x0008_0055)?;
        let start = self.link.now();
        let mut is_done = false;
        for _ in 0..LOOKS {
            is_done = self.link.read(STATE)? & IS_MEASURING == 0;
            // By USB each look lasts much longer.
            if is_done || self.link.now().saturating_sub(start) > 100 {
                break;
            }
            self.link.pause(3)?;
        }
        if is_done {
            let said = self.link.read(SAID)? as i8;
            self.single.heat = Some(said.into());
        } else {
            self.link.change(STATE, IS_MEASURING, 0)?;
        }
        for (before, (at, _)) in before.into_iter().zip(HOW) {
            self.set_spot(at, before)?;
        }
        Ok(())
    }

    /// The oscillator is adjusted again when it is much hotter or colder than before.
    fn follow_heat_of_oscillator(&mut self, place: Place) -> Result<(), L::Error> {
        const MUCH: i32 = 20;
        let Some(said) = self.single.heat else {
            return Ok(());
        };
        let usual = Written(&self.fuse).usual_heat();
        let degrees = 35 * (said - usual) / 10 + 25;
        let before = *self.single.oscillator_heat.get_or_insert(degrees);
        if (degrees - before).abs() <= MUCH {
            return Ok(());
        }
        self.single.oscillator_heat = Some(degrees);
        self.calibrate_oscillator(place.center())
    }

    /// The same power comes out hotter or colder.
    pub(super) fn follow_heat_of_power(&mut self, place: Place) -> Result<(), L::Error> {
        let Some(said) = self.single.heat else {
            return Ok(());
        };
        let channel = place.channel;
        let Some((heat, before)) = Written(&self.fuse).heat(channel.band, channel.number) else {
            return Ok(());
        };
        let added = heat.level(said) - before;
        let value = self.link.read(CORRECTS)?;
        let power = six(value as u8 & 0x3F) - self.single.added + added;
        self.single.added = added;
        self.link
            .write(CORRECTS, value & !0x3F | u32::from(to_six(power)))
    }

    /// Sometimes the part that hears stays waiting for the end of a frame.
    fn wake_up(&mut self) -> Result<(), L::Error> {
        const STATE: u32 = 0x10F4;
        const IS_FULL: u32 = 1 << 29;
        const IS_WAITING: u32 = 1 << 7 | 1 << 5;
        let state = self.link.read(STATE)?;
        if state & IS_FULL == 0 || state & IS_WAITING == 0 {
            return Ok(());
        }
        self.link.write(register::WORKS, 1)?;
        self.link.pause(1)?;
        self.go_on()
    }
}
