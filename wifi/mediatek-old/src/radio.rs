//! The part that is tuned to each channel, and what has to be looked after while it is used: how much
//! what is heard is amplified, and the power, which changes with the heat.

use crate::Result;
use crate::air::version;
use crate::chip::Chip;
use crate::fuse::{Powers, Sends};
use crate::link::{Link, Way};
use crate::mac::register;
use crate::order::{Correction, Goal, Part};
use wifi::Band;
use wifi_card::wide::{Place, Width};

/// Of the part that amplifies what is heard, for each antenna.
const GAINS: [u32; 2] = [0x2320, 0x2324];
const GAIN: u32 = 0x7F << 8;
const HIGH_GAINS: [u32; 2] = [0x2310, 0x2314];
const HIGH_GAIN: u32 = 0x3F << 16;
/// How the power is corrected with the heat, for each antenna.
const HEATS: [u32; 2] = [0x13B4, 0x13A8];
const HEAT: u32 = 0x3F;

/// What is known of how it hears and sends where it is.
#[derive(Default)]
pub(crate) struct Watch {
    /// How much each antenna amplifies, as it was measured.
    first: [u8; 2],
    now: [u8; 2],
    /// How much less it amplifies because of the noise.
    less: u8,
    /// How strongly the network is heard: 0, 1 or 2.
    level: Option<u8>,
    /// The average of how strongly it is heard, by sixteen.
    average: Option<i32>,
    next: u64,
    /// The power can be corrected with what goes out.
    is_measured: bool,
    /// What goes out has been asked for.
    is_asked: bool,
    has_shape: bool,
}

impl Watch {
    pub fn hear(&mut self, signal: i8) {
        let signal = i32::from(signal);
        self.average = Some(match self.average {
            Some(average) => average + signal - average / 16,
            None => signal * 16,
        });
    }

    pub fn forget_network(&mut self) {
        self.average = None;
    }

    /// How strongly the network is heard.
    pub fn signal(&self) -> Option<i32> {
        self.average.map(|average| average / 16)
    }
}

/// How the power of each speed is told to the chip.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Strength {
    pub senders: [u32; 2],
    pub powers: Powers,
}

/// The most that each antenna sends, in halves of dB: 20 dBm between both.
const MOST: i32 = 2 * 20 - 6;

pub(crate) fn strength(sends: &Sends, mut powers: Powers) -> Strength {
    /// The most that each antenna can be told.
    const LARGEST: i32 = 0x2F;
    for power in &mut powers.all {
        *power = (*power + sends.target + sends.more).min(MOST);
    }
    let known = powers.all.iter().copied().filter(|&power| power != 0);
    let mut base = known.min().unwrap_or(0);
    let mut senders = sends
        .senders
        .map(|one| one.target + one.more + base - sends.target);
    let least = senders[0].min(senders[1]);
    if least < 0 {
        base -= least;
        senders = senders.map(|one| one - least);
    } else if least > LARGEST {
        base -= least - LARGEST;
        senders = [LARGEST; 2];
    }
    for power in &mut powers.all {
        *power -= base;
    }
    Strength {
        // One can be far above the other.
        senders: senders.map(|one| one.clamp(0, 0x3F) as u32),
        powers,
    }
}

impl<L: Link> Chip<L> {
    /// Tunes the radio to a channel. When it is only going to look there, it is not adjusted so well.
    pub(crate) fn tune(&mut self, place: Place, is_search: bool) -> Result<(), L::Error> {
        let band = place.channel.band;
        let piece = place.piece();
        self.hears = self.fuse.hears(place.channel);
        self.set_senders(band)?;
        self.set_delays(band, place.width)?;
        self.set_powers(place)?;
        self.set_place(band, place.width, piece)?;

        let (width, how) = match place.width {
            Width::Twenty => (0, 0),
            Width::Forty => (1, if piece == 0 { 1 } else { 3 }),
            Width::Eighty => (2, piece),
        };
        let center = place.center();
        self.go_to(Goal {
            center,
            width,
            how,
            is_search,
        })?;
        self.set_gains(center, self.hears.all)?;
        if L::WAY == Way::Pci {
            self.use_both_antennas()?;
        }
        const CORRECTS: u32 = 1 << 10;
        const HEARD: u32 = 0x2934;
        if self.version >= version::THIRD {
            self.link.change(HEARD, 0, CORRECTS)?;
        }
        if !self.was_tuned && self.fuse.measures_resistor() {
            self.measure(Part::Resistor, 0)?;
        }
        self.measure(Part::Offset, center.into())?;
        if !self.was_tuned {
            self.measure(Part::Filter, 0)?;
        }
        self.was_tuned = true;

        self.link.write(0x23F4, 0xFF64_A4E2)?;
        self.link.write(0x231C, 0x0808_1010)?;
        self.link.write(0x232C, 0x404)?;
        self.link.write(0x2308, 0x7070)?;
        self.link.write(register::TURNS, 0x0410_1B3F)?;
        if L::WAY == Way::Usb {
            self.link.change(0x2610, 0, 1 << 25)?;
            self.link.change(HEARD, 0, 1 << 8)?;
        }
        if is_search {
            return Ok(());
        }
        self.adjust(band)
    }

    /// How the last amplifiers are turned on, inside or outside.
    fn set_senders(&mut self, band: Band) -> Result<(), L::Error> {
        let is_two = band == Band::Two;
        let is_outside = self.fuse.has_sender_outside(band);
        let (heats, both) = match (is_two, is_outside) {
            (true, true) => ([0x3516_0A00, 0x3516_0A06], [0xEC00, 0xEC00]),
            (true, false) => ([0x3516_0A00, 0x3516_0A06], [0xF400_0200, 0xFA00_0200]),
            (false, true) => ([0x2F0F_0400, 0x2F0F_0476], [0x0400_0000; 2]),
            (false, false) => ([0x1B0F_0400, 0x1B0F_0476], [0; 2]),
        };
        let modes = if is_two {
            [0x0100_55FF, 0x0055_0055]
        } else {
            [0xFFFF, 0x00FF_00FF]
        };
        let (gains, last) = match (is_two, is_outside) {
            (true, true) => ([0x3C3C_023C; 2], 0x1818),
            (false, true) => ([0x363C_023C; 2], 0x1818),
            (true, false) => ([0x0F3C_3C3C; 2], 0x0606),
            (false, false) => ([0x383C_023C, 0x2428_2E28], 0),
        };
        for (at, value) in [
            (0x13A8, heats[0]),
            (0x13AC, heats[1]),
            (0x1228, both[0]),
            (0x122C, both[1]),
            (0x1214, modes[0]),
            (0x1218, modes[1]),
            (0x121C, modes[0]),
            (0x1220, modes[1]),
            (0x13A0, gains[0]),
            (0x13A4, gains[1]),
            (0x13C0, last),
        ] {
            self.link.write(at, value)?;
        }
        Ok(())
    }

    fn set_delays(&mut self, band: Band, width: Width) -> Result<(), L::Error> {
        let is_wide = width != Width::Twenty;
        let (first, second) = match (self.fuse.has_sender_outside(band), is_wide) {
            (true, true) => (0x000B_0C01, 0x0001_1414),
            (true, false) => (0x0010_1101, 0x0001_1414),
            (false, true) => (0x000B_0B01, 0x0002_1414),
            (false, false) => (0x0010_1001, 0x0002_1414),
        };
        self.link.write(0x1330, first)?;
        self.link.write(0x1334, second)?;
        self.link.put(register::TIMES, 0xFF << 8, 15)
    }

    fn set_powers(&mut self, place: Place) -> Result<(), L::Error> {
        const SENDERS: u32 = 0x13B0;
        const EACH: u32 = 0x3F3F;
        let sends = self.fuse.sends(place.channel, place.width);
        let powers = self.fuse.powers(place.channel.band);
        let Strength { senders, powers } = strength(&sends, powers);
        let both = senders[0] | senders[1] << 8;
        self.link.change(SENDERS, EACH, both)?;

        let four = |all: [i32; 4]| u32::from_le_bytes(all.map(|power| power as u8 & 0x3F));
        let (oldest, old) = (powers.oldest(), powers.old());
        let (faster, fastest) = (powers.faster(), powers.fastest());
        for (at, value) in [
            (0x1314, four([oldest[0], oldest[2], old[0], old[2]])),
            (0x1318, four([old[4], old[6], faster[0], faster[2]])),
            (0x131C, four([faster[4], faster[6], faster[8], faster[10]])),
            (0x1320, four([faster[12], faster[14], faster[0], faster[2]])),
            (0x1324, four([faster[4], faster[6], 0, 0])),
            (0x13D4, four([old[7], fastest[0], faster[7], fastest[1]])),
            (0x13D8, four([faster[14], 0, fastest[0], fastest[1]])),
            (0x13DC, four([faster[7], 0, fastest[0], fastest[1]])),
        ] {
            self.link.write(at, value)?;
        }
        Ok(())
    }

    fn set_place(&mut self, band: Band, width: Width, piece: u8) -> Result<(), L::Error> {
        const BANDS: u32 = 0x132C;
        const IS_TWO: u32 = 1 << 2;
        const IS_FIVE: u32 = 1 << 1;
        const IS_ABOVE: u32 = 1 << 0;
        let (is_band, not_band) = match band {
            Band::Two => (IS_TWO, IS_FIVE),
            _ => (IS_FIVE, IS_TWO),
        };
        let is_above = u32::from(piece & 1);
        self.link
            .change(BANDS, not_band | IS_ABOVE, is_band | is_above)?;
        let (core, hears) = match width {
            Width::Twenty => (0, 1),
            Width::Forty => (2, 3),
            Width::Eighty => (3, 7),
        };
        let piece = piece & 0b11;
        self.link.put(0x2004, 0b11 << 3, core)?;
        self.link.put(0x2300, 0b111 << 12, hears)?;
        self.link.put(0x2300, 0b11 << 8, piece.into())?;
        self.link.put(0x2700, 0b11, piece.into())?;
        // In which order it listens to the pieces before it speaks, and which one is its own.
        let order: [u32; 4] = match piece {
            0 => [0, 1, 2, 3],
            1 => [1, 0, 2, 3],
            2 => [2, 3, 1, 0],
            _ => [3, 2, 1, 0],
        };
        let order = order[0] | order[1] << 2 | order[2] << 4 | order[3] << 6;
        self.link.put(0x141C, 0xFFF, order | 1 << piece << 8)
    }

    fn use_both_antennas(&mut self) -> Result<(), L::Error> {
        self.link.change(0x2124, 0, 1 << 11)?;
        self.link.change(0x2714, 0, 0b11)?;
        self.link.change(0x1328, 0, 0xF)?;
        self.link.change(0x2080, 0b11 << 20, 0)?;
        self.link.change(0x2084, 0xF << 9, 0)?;
        self.link.change(0x2300, 1 << 4 | 0b11, 1 << 3)
    }

    /// It hears and sends with both. The rest is in `use_both_antennas`, which by USB is not done.
    pub(crate) fn open_antennas(&mut self) -> Result<(), L::Error> {
        self.link.change(0x2300, 1 << 4, 1 << 3)?;
        self.link.change(0x2714, 0, 0b11)
    }

    /// Measures everything that changes with the channel, to be used and not only looked at.
    fn adjust(&mut self, band: Band) -> Result<(), L::Error> {
        let is_five = u32::from(band != Band::Two);
        let follows = self.fuse.follows_power();
        if L::WAY == Way::Pci && follows && !self.watch.is_measured {
            self.measure_power(band)?;
            self.watch.is_measured = true;
        }
        if is_five != 0 {
            self.measure(Part::Oscillator, 0)?;
        }
        for (part, about) in [
            (Part::SentLeak, is_five),
            (Part::SentBalance, is_five),
            (Part::HeardBalance, is_five),
            (Part::Heat, 0),
            (Part::SentShape, 0),
        ] {
            self.measure(part, about)?;
        }

        for ((high, gain), more) in HIGH_GAINS.into_iter().zip(GAINS).zip(self.hears.high) {
            let before = self.link.read(high)? & HIGH_GAIN;
            let less = (before >> 16) as i32 - more / 2;
            self.link.put(high, HIGH_GAIN, less as u32 & 0x3F)?;
            let before = self.link.read(gain)? & GAIN;
            let more = (before >> 8) as i32 + more;
            self.link.put(gain, GAIN, more as u32 & 0x7F)?;
        }
        self.let_speak()?;

        for (first, at) in self.watch.first.iter_mut().zip(GAINS) {
            *first = (self.link.read(at)? >> 8 & 0x7F) as u8;
        }
        (self.watch.now, self.watch.level) = (self.watch.first, None);
        self.watch.next = 0;
        if follows {
            const USUAL: u32 = 0x38;
            for at in HEATS {
                self.link.put(at, HEAT, USUAL)?;
            }
            if L::WAY == Way::Usb {
                self.measure_power(band)?;
                self.watch.is_measured = true;
            }
        }
        Ok(())
    }

    /// It speaks when nobody else is heard, without anything more.
    fn let_speak(&mut self) -> Result<(), L::Error> {
        const ANTENNAS: u32 = 0xF | 0xF << 8 | 1 << 16 | 1 << 18;
        self.link.change(0x1350, 0, 1 << 12)?;
        self.link.change(register::TURNS, 1 << 20, 0)?;
        self.link.write(0x2308, 0x7070)?;
        self.link.change(register::HOLDS, 0, 1 << 1)?;
        self.link.change(register::WORKS, 0, 1 << 2)?;
        self.link.change(register::ANSWERS, 0, 1)?;
        self.link.change(0x1328, 0, ANTENNAS)?;
        self.link.read(0x1140)?;
        Ok(())
    }

    /// Once a second, while it is not looking for anything.
    pub(crate) fn look_after(&mut self) -> Result<(), L::Error> {
        const EACH: u64 = 1000;
        if self.is_single() {
            return self.look_after_single();
        }
        let now = self.link.now();
        let Some(place) = self.place else {
            return Ok(());
        };
        if self.is_searching() || !self.is_adjusted || now < self.watch.next {
            return Ok(());
        }
        self.watch.next = now + EACH;
        self.follow_power(place)?;
        if L::WAY == Way::Pci {
            self.follow_heat(place.channel.band)?;
        }
        self.follow_level(place)
    }

    /// One time it asks its program to measure what goes out, and the next one it has it corrected.
    fn follow_power(&mut self, place: Place) -> Result<(), L::Error> {
        const STATE: u32 = 0x2088;
        const IS_MEASURING: u32 = 1 << 4;
        if !self.watch.is_measured {
            return Ok(());
        }
        if !self.watch.is_asked {
            self.watch.is_asked = true;
            return self.correct_power(Correction {
                asks: true,
                ..Correction::default()
            });
        }
        if self.link.read(STATE)? & IS_MEASURING != 0 {
            return Ok(());
        }
        self.watch.is_asked = false;
        let senders = self.fuse.sends(place.channel, place.width).senders;
        let has_sender_outside = self.fuse.has_sender_outside(place.channel.band);
        self.correct_power(Correction {
            has_sender_outside,
            asks: false,
            slopes: senders.map(|one| one.slope),
            offsets: senders.map(|one| one.offset),
        })?;
        if has_sender_outside || self.watch.has_shape {
            return Ok(());
        }
        self.link.sleep(10);
        self.measure(Part::Distortion, place.channel.number.into())?;
        self.watch.has_shape = true;
        Ok(())
    }

    fn follow_heat(&mut self, band: Band) -> Result<(), L::Error> {
        const SENSOR: u32 = 0x1_D000;
        const USUAL: i32 = 25;
        let Some(heat) = self.fuse.heat(band) else {
            return Ok(());
        };
        let said = (self.link.read(SENSOR)? & 0x7F) as i32;
        let degrees = (said - heat.usual) * 1789 / 1000 + USUAL;
        let steps = match degrees > USUAL {
            true => (degrees - USUAL) / heat.above,
            false => (USUAL - degrees) / heat.below,
        };
        let steps = steps.min(heat.most).max(heat.least);
        for at in HEATS {
            self.link.put(at, HEAT, (steps * 2) as u32 & HEAT)?;
        }
        Ok(())
    }

    /// What comes strongly has to be amplified less, and so does the noise.
    fn follow_level(&mut self, place: Place) -> Result<(), L::Error> {
        const COUNT: u32 = 0x1704;
        const UNKNOWN: i32 = -75;
        let heard = self.watch.average.map_or(UNKNOWN, |all| all / 16);
        let limits = match place.width {
            Width::Twenty => [-68, -82],
            Width::Forty => [-65, -79],
            Width::Eighty => [-62, -76],
        };
        let level = limits.into_iter().filter(|&limit| heard > limit).count() as u8;
        let before = self.watch.level.replace(level);
        if before.is_some_and(|before| (before == 2) == (level == 2)) {
            let wrong = self.link.read(COUNT)? & 0xFFFF;
            let limit = if level > 0 { 16 } else { 4 };
            let less = self.watch.less;
            if wrong > 800 && less < limit {
                self.watch.less += 2;
            } else if wrong < 10 && less > 0 || less >= limit && wrong < 500 {
                self.watch.less = less.saturating_sub(2);
            } else {
                return Ok(());
            }
            return self.set_level(place);
        }

        const SEES_WEAK: u32 = 0x2938;
        const SEES_EDGE: u32 = 0x2368;
        let (is_strong, is_two) = (level == 2, place.channel.band == Band::Two);
        let is_widest = place.width == Width::Eighty;
        if is_widest {
            self.link.write(SEES_WEAK, 0x0056_0211)?;
            let edge = if is_strong { 3 } else { 5 };
            self.link.put(SEES_EDGE, 0xF, edge)?;
        } else {
            self.link.write(SEES_WEAK, 0x0056_0423)?;
        }
        let has_hearer = self.fuse.has_hearer_outside(place.channel.band);
        let step = if has_hearer { 10 } else { 14 };
        const STRONG: u32 = 0x0808_0808;
        const USUAL: u32 = 0x2121_262C;
        let (first, second) = match (is_two, is_strong) {
            (true, _) => (0x1111_1516, USUAL),
            (_, true) => (STRONG, STRONG),
            _ if is_widest => (0x1010_1014, USUAL),
            _ => (0x1111_1116, USUAL),
        };
        let kind = if is_strong { 0xF000_A990 } else { 0xF000_A991 };
        self.link.write(0x2948, kind)?;
        self.link.write(0x238C, first)?;
        self.link.write(0x2394, second)?;
        let taken = if is_strong { step } else { 0 };
        self.watch.less = step - taken;
        self.watch.now = self.watch.first.map(|gain| gain.wrapping_sub(taken));
        self.set_level(place)?;
        self.link.read(COUNT)?;
        Ok(())
    }

    fn set_level(&mut self, place: Place) -> Result<(), L::Error> {
        let band = place.channel.band;
        let is_narrow = place.width == Width::Twenty;
        let how = match self.fuse.has_hearer_outside(band) {
            false if !is_narrow => 0x1E42,
            true if is_narrow && band == Band::Two => 0x0F36,
            _ => 0x1836,
        };
        for (at, now) in GAINS.into_iter().zip(self.watch.now) {
            let gain = u32::from(now.wrapping_sub(self.watch.less) & 0x7F);
            self.link.write(at, how << 16 | 0xF8 | gain << 8)?;
        }
        // Where there are radars.
        match (band, place.channel.number) {
            (Band::Five, 52..=144) => self.see_radars(),
            _ => Ok(()),
        }
    }

    /// The part that looks for radars has to know how much what it hears is amplified.
    fn see_radars(&mut self) -> Result<(), L::Error> {
        const HIGHEST: u32 = 0x1F << 24;
        let gain = self.link.read(GAINS[0])?;
        let half = (gain & 0x7E00) >> 9;
        let high = self.link.read(HIGH_GAINS[0])? & !HIGHEST | (half + 1) >> 1 << 24;
        self.link.write(HIGH_GAINS[0], high)?;
        let all = (high >> 16 & 0x3F) + half;
        let all = all.wrapping_sub((gain & 0x38) >> 3);
        self.link.write(0x2A7C, all << 16 | 0x307)?;
        self.link.write(0x2A80, 0x0004_0071)
    }

    /// The counts of how full the air is begin again, and by PCI radars are not looked for.
    pub(crate) fn finish_tuning(&mut self) -> Result<(), L::Error> {
        self.link.write(0x110C, 0x1F | 1 << 6 | 1 << 8)?;
        self.link.read(0x1134)?;
        self.link.read(0x1130)?;
        if L::WAY == Way::Pci {
            self.link.write(0x2A00, 0)?;
            self.link.write(0x2A04, 0xF)?;
            self.link.write(0x212C, 0)?;
            self.link.put(0x112C, 1 << 1, 0)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fuse::Sender;

    fn sends(target: i32, senders: [i32; 2]) -> Sends {
        Sends {
            target,
            more: 0,
            senders: senders.map(|target| Sender {
                slope: 0,
                offset: 0,
                target,
                more: 0,
            }),
        }
    }

    #[test]
    fn no_antenna_goes_above_the_limit() {
        for target in 0..0x80 {
            for more in [-30, 0, 7, 63] {
                let mut powers = Powers { all: [more; 30] };
                powers.all[0] = 0;
                let strength = strength(&sends(target, [target, target]), powers);
                for (sender, power) in strength.senders.into_iter().zip(strength.powers.all) {
                    let all = sender as i32 + power;
                    assert!(all <= MOST, "{target} {more}: {all}");
                }
            }
        }
    }

    #[test]
    fn the_slowest_says_how_much() {
        let mut powers = Powers { all: [4; 30] };
        powers.all[1] = 0;
        let strength = strength(&sends(20, [20, 22]), powers);
        assert_eq!(strength.senders, [20, 22]);
        assert_eq!((strength.powers.all[0], strength.powers.all[1]), (4, 0));
    }
}
