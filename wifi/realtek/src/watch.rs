//! What has to be looked after every two seconds, because nobody else does it: how much the radio
//! listens, how warm it is, and which speeds are worth trying.

use crate::air::{Manner, Row, family, speed};
use crate::chip::Chip;
use crate::link::Link;
use crate::order::OWN;
use crate::radio::{SCALE, SCALE_PART, away, inside, middle};
use crate::tables::{
    Region, SCALES, region, rtl8723d, rtl8812a, rtl8814a, rtl8821a, rtl8821c, rtl8822b,
};
use crate::{Model, Result};
use wifi::Band;
use wifi_card::wide::{Used, Width};

/// Between two times, in milliseconds.
pub(crate) const EACH: u64 = 2000;
/// With this gain the farthest things are heard.
pub(crate) const FARTHEST: u8 = 0x1C;
pub(crate) const ANSWERS: u16 = 0x440;
/// How many things of 802.11b it has heard, the good ones and the bad ones.
const ALL_OLD: u16 = 0xF04;
const ALL_OLD_8723D: [u16; 2] = [0xF84, 0xF88];

/// An average that changes little by little. It keeps ten bits more than it says.
#[derive(Clone, Copy, Default)]
pub(crate) struct Average(Option<u32>);

impl Average {
    const MORE: u32 = 10;

    pub fn add(&mut self, value: u8, weight: u32) {
        let value = u32::from(value) << Self::MORE;
        self.0 = Some(match self.0 {
            None => value,
            Some(before) => (before * (weight - 1) + value) / weight,
        });
    }

    pub fn read(self) -> Option<u8> {
        self.0.map(|value| (value >> Self::MORE) as u8)
    }
}

#[derive(Default)]
pub(crate) struct Watch {
    pub next: u64,
    turn: u32,
    /// The last gains, starting with the one that there is now, and how many mistakes there were.
    gains: [u8; 4],
    mistakes: [u32; 4],
    /// Which of the last times it went up, the last one in the lowest bit.
    rises: u8,
    /// It goes up and down without end, and it is left as it is: how the network was heard then, and
    /// for how long.
    is_still: Option<(u8, u8)>,
    /// How the network is heard, from 0 to 100, and how it was the time before.
    pub signal: Average,
    before: Option<u8>,
    level: u8,
    /// The level of 802.11b, that of the tables, and the average of its mistakes.
    old: Option<u8>,
    pub base: u32,
    old_mistakes: Option<u32>,
    /// It has been told to measure how warm it is.
    is_measured: bool,
    warmth: Average,
    /// How warm it was when it was last calibrated.
    calibrated: Option<u8>,
    /// Which of the scales is the usual one, and what is being corrected in each radio.
    pub scale: usize,
    corrected: [i8; 4],
    /// The speed with which it last sent, when its program says so.
    pub speed: Option<u8>,
}

impl Watch {
    pub fn start(&mut self, gain: u8) {
        *self = Self {
            next: self.next,
            gains: [gain, 0, 0, 0],
            ..Self::default()
        };
    }

    pub fn gain(&self) -> u8 {
        self.gains[0]
    }

    /// Nothing is known of the network yet.
    pub fn forget_network(&mut self) {
        (self.signal, self.before) = Default::default();
        (self.level, self.speed) = (0, None);
    }

    fn is_swinging(&mut self, signal: u8) -> bool {
        const FEW: u32 = 250;
        const MANY: u32 = 500;
        const DIFFERENT: u8 = 3;
        const LONG: u8 = 20;
        if let Some((before, times)) = &mut self.is_still {
            let is_same = signal.abs_diff(*before) <= DIFFERENT && *times <= LONG;
            *times += 1;
            if !is_same {
                self.is_still = None;
            }
            return is_same;
        }
        let [g0, g1, g2, g3] = self.gains;
        let [m0, m1, m2, m3] = self.mistakes;
        let is_swinging = match self.rises & 0xF {
            0b0101 => {
                g0 >= g1.saturating_add(2)
                    && g2 >= g3.saturating_add(2)
                    && (m0 > MANY && m1 < FEW && m2 > MANY && m3 < FEW)
            }
            0b1001 => {
                g0 >= g1.saturating_add(4)
                    && g3 >= g2.saturating_add(2)
                    && (m0 > MANY && m1 < FEW && m2 < FEW && m3 > MANY)
            }
            _ => false,
        };
        if is_swinging {
            self.is_still = Some((signal, 0));
        }
        is_swinging
    }

    /// Which gain it should have now, from how many times it has been wrong. With a network it does not go
    /// below `least`.
    fn next_gain(&mut self, mistakes: u32, signal: Option<u8>, least: u8) -> Option<u8> {
        const SPAN: u8 = 15;
        let before = self.before;
        self.before = signal;
        if self.is_swinging(signal.unwrap_or(u8::MAX)) {
            return None;
        }
        let is_falling = signal.is_some_and(|signal| before.is_some_and(|one| one > signal));
        let (limits, steps, middle, most) = match signal {
            Some(_) if is_falling => ([750, 500, 250], [6, 4, 2], 0x40, 0x5A),
            Some(_) => ([750, 500, 250], [4, 3, 2], 0x40, 0x5A),
            None => ([5000, 4000, 2000], [4, 3, 2], 0x26, 0x2A),
        };
        let mut rows = limits.into_iter().zip(steps);
        let step = rows.find(|&(limit, _)| mistakes > limit);
        let gain = self.gain() + step.map_or(0, |(_, step)| step);
        let least = if signal.is_some() { least } else { FARTHEST };
        let own = signal.unwrap_or(0).max(least);
        let most = (own + SPAN).min(most);
        let lower = own.clamp(least, middle);
        let upper = (lower + SPAN).clamp(least, most);
        let gain = gain.saturating_sub(2).min(upper).max(lower);

        self.rises = self.rises << 1 | u8::from(gain > self.gain());
        self.gains.rotate_right(1);
        self.mistakes.rotate_right(1);
        (self.gains[0], self.mistakes[0]) = (gain, mistakes);
        Some(gain)
    }

    /// The level of 802.11b, if it has to change.
    fn next_old(&mut self, mistakes: u32, signal: Option<u8>) -> Option<u8> {
        const FEW: u32 = 500;
        const MANY: u32 = 1000;
        let average = match self.old_mistakes {
            None => mistakes,
            Some(before) => (before * 3 + mistakes) >> 2,
        };
        self.old_mistakes = Some(average);
        let level = match (signal, self.gain()) {
            (Some(33..), 0x39..) => 4,
            (Some(33..), 0x2B..) => 3,
            (Some(_), 0x25..) | (Some(25..), _) => 2,
            _ if average > MANY => 1,
            _ if average < FEW => 0,
            _ => return None,
        };
        (self.old != Some(level)).then_some(level)
    }

    /// The same for the older ones, where how the network is heard counts more.
    fn next_older_old(&mut self, mistakes: u32, signal: Option<u8>) -> Option<u8> {
        const FEW: u32 = 250;
        const MANY: u32 = 500;
        let usual = self.next_old(mistakes, signal);
        let average = self.old_mistakes.unwrap_or(mistakes);
        let level = match signal {
            None => return usual,
            Some(61..) => 3,
            Some(36..) => 2,
            Some(21..) if average > MANY => 2,
            Some(21..) if average >= FEW => return None,
            Some(_) => 1,
        };
        (self.old != Some(level)).then_some(level)
    }

    /// From worst to best, with some margin so that it does not change all the time.
    fn next_level(&mut self, signal: u8) {
        const STEPS: [u8; 7] = [20, 34, 38, 42, 46, 50, 100];
        const MARGIN: u8 = 3;
        let before = self.level;
        let mut steps = STEPS.into_iter().zip(0..);
        let own = steps.find(|&(step, at)| {
            let margin = if at >= before { MARGIN } else { 0 };
            signal < step + margin
        });
        self.level = own.map_or(0, |(_, at)| at);
    }
}

/// Which speeds are worth trying, from those that there are and from how the network is heard.
fn worth_trying(all: u32, level: u8, is_two: bool, is_fastest: bool) -> (u32, bool) {
    const OLD: u32 = 0xF;
    const LEGACY: u32 = 0xFFF;
    let has_faster = all & !LEGACY != 0;
    let mut mask = match (has_faster, is_two) {
        (true, false) if is_fastest => all & (!LEGACY | 0x10),
        (true, true) => all & (!LEGACY | 0x15),
        (true, false) => all & (!LEGACY | 0x30),
        (false, true) if all & !OLD != 0 => all & 0xFF5,
        _ => all,
    };
    let is_only_old = is_two && all & !OLD == 0;
    if !is_only_old {
        mask &= match level {
            0 => !0,
            1 => 0xFFFF_FFF0,
            2 => 0xFFFF_EFE0,
            3 => 0xFFFF_CFC0,
            4 => 0xFFFF_8F80,
            _ => 0xFFFF_0F00,
        };
    }
    if mask & !LEGACY == 0 {
        mask |= all & !LEGACY;
    }
    if mask == 0 {
        mask |= all & LEGACY;
    }
    (mask, is_only_old)
}

/// With which speeds what the network sends is confirmed, given the one that it is being spoken to
/// with.
fn answers(is_two: bool, speed: u8) -> u32 {
    let all = if is_two { 0x15F } else { 0x150 };
    let order = match speed {
        speed::FASTEST_TWICE.. => speed - speed::FASTEST_TWICE + 1,
        speed::FASTEST.. => speed - speed::FASTEST + 1,
        speed::TWICE.. => (speed - speed::TWICE) % 8 + 1,
        speed::FASTER.. => speed - speed::FASTER + 1,
        speed::SIX.. => (speed - speed::SIX).max(1),
        _ => speed.max(1),
    };
    all & ((1 << (order + 4)) - 1)
}

impl<L: Link> Chip<L> {
    pub(crate) fn forget_warmth(&mut self) -> Result<(), L::Error> {
        const USUAL: usize = 24;
        let own = self.link.get(SCALE, SCALE_PART)?;
        let scale = SCALES.iter().position(|&one| one == own);
        let watch = &mut self.watch;
        watch.scale = scale.unwrap_or(USUAL);
        (watch.warmth, watch.corrected) = Default::default();
        watch.is_measured = false;
        (self.older.rests, self.older.found) = Default::default();
        watch.calibrated = self.fuse.warmth[0];
        Ok(())
    }

    /// Everything that is looked after, if it is already time.
    pub(crate) fn look_after(&mut self) -> Result<(), L::Error> {
        let now = self.link.now();
        if now < self.watch.next || self.place.is_none() {
            return Ok(());
        }
        self.watch.next = now + EACH;
        let is_two = self.is_in_two();
        let signal = match self.is_in() {
            true => Some(self.watch.signal.read().unwrap_or(0)),
            false => None,
        };
        if let Some(signal) = signal {
            self.watch.next_level(signal);
            self.say_signal(signal)?;
        }

        let all_old = match self.model {
            Model::Rtl8723d => {
                let [wrong, right] = ALL_OLD_8723D;
                let right = self.link.read(right)?;
                self.link.read(wrong)?.saturating_add(right)
            }
            _ => {
                let both = self.link.read(ALL_OLD)?;
                (both & 0xFFFF) + (both >> 16)
            }
        };
        let (old, all) = self.count_mistakes()?;
        self.look_at_both(signal, all_old)?;
        let before = self.watch.gain();
        let least = self.model.traits().least_gain;
        if let Some(gain) = self
            .watch
            .next_gain(all, signal, least)
            .filter(|&one| one != before)
        {
            self.set_gain(gain)?;
        }
        if self.model != Model::Rtl8822b
            && is_two
            && let Some(level) = match self.model.is_older() || self.model.has_four() {
                true => self.watch.next_older_old(old, signal),
                false => self.watch.next_old(old, signal),
            }
        {
            match self.model {
                Model::Rtl8812a | Model::Rtl8821a | Model::Rtl8814a => {
                    self.set_older_old_level(level)?
                }
                Model::Rtl8822c => self.set_old_level_8822c(level)?,
                _ => self.set_old_level(level)?,
            }
            (self.watch.old, self.watch.old_mistakes) = (Some(level), None);
        }
        if signal.is_some() {
            if self.watch.turn.is_multiple_of(4) {
                self.say_speeds(false)?;
            }
            self.set_answers()?;
        }
        self.follow_warmth()?;
        if matches!(self.model, Model::Rtl8822b | Model::Rtl8822c) {
            self.follow_silence(is_two)?;
        }
        self.watch.turn = self.watch.turn.wrapping_add(1);
        Ok(())
    }

    pub(crate) fn set_answers(&mut self) -> Result<(), L::Error> {
        let answers = answers(self.is_in_two(), self.watch.speed.unwrap_or(speed::ONE));
        self.link.write(ANSWERS, answers)
    }

    /// Among which speeds its program has to choose.
    pub(crate) fn say_speeds(&mut self, is_first: bool) -> Result<(), L::Error> {
        const IS_FASTEST: u8 = 1 << 4;
        const WITHOUT_SAVING: u8 = 1 << 6;
        /// It goes on from the speed that it had already chosen.
        const GOES_ON: u8 = 1 << 3;
        let Some(spoken) = &self.spoken else {
            return Ok(());
        };
        let is_two = self.is_in_two();
        let (mask, _) = worth_trying(
            spoken.speeds,
            self.watch.level,
            is_two,
            spoken.manner.is_fastest(),
        );
        let first = u8::from(is_first) << 5;
        let pause = u8::from(spoken.has_short_pause) << 7;
        let correction = u8::from(spoken.manner.has_correction) << 2;
        let [a, b, c, d] = mask.to_le_bytes();
        let family = spoken.manner.family;
        let fastest = if spoken.manner.is_fastest() {
            IS_FASTEST
        } else {
            0
        };
        let goes_on = if is_first { 0 } else { GOES_ON };
        let how = spoken.manner.width as u8 | correction | fastest | WITHOUT_SAVING | goes_on;
        self.order(0x40, &[OWN, family | first | pause, how, a, b, c, d])?;
        if self.model.has_four() {
            // Those of three streams, which are not used.
            self.order(0x46, &[OWN, family | first | pause, how, 0, 0, 0, 0])?;
        }
        Ok(())
    }

    /// The warmer it is, the less it gives.
    fn follow_warmth(&mut self) -> Result<(), L::Error> {
        const MEASURED: u32 = 0x3F << 10;
        const WEIGHT: u32 = 4;
        const TOO_DIFFERENT: u8 = 8;
        if self.model == Model::Rtl8822c {
            let is_asked = self.watch.is_measured;
            self.watch.is_measured = !is_asked;
            return self.follow_warmth_8822c(is_asked);
        }
        let Some(usual) = self.fuse.warmth[0] else {
            return Ok(());
        };
        if !self.watch.is_measured {
            self.watch.is_measured = true;
            return self.write_radio(0, inside::WARMTH, 0b11 << 16, 3);
        }
        self.watch.is_measured = false;
        let now = self.read_radio(0, inside::WARMTH)? & MEASURED;
        let now = (now >> MEASURED.trailing_zeros()) as u8;
        let is_first = self.watch.warmth.read().is_none();
        self.watch.warmth.add(now, WEIGHT);
        let average = self.watch.warmth.read().unwrap_or(now);
        let calibrated = self.watch.calibrated.unwrap_or(usual);
        let is_different = average.abs_diff(calibrated) >= TOO_DIFFERENT;
        let is_older = self.model.is_older();
        if is_older && is_different {
            self.adjust_older_crystal()?;
        }
        if self.model == Model::Rtl8723d && is_different {
            self.find_frequency()?;
        }
        let rests = self.older.rests;
        if is_first || average != now {
            for radio in 0..self.radios {
                self.correct(radio, usual, average)?;
            }
            if self.model == Model::Rtl8723d {
                self.follow_crystal(usual, average)?;
            }
        }
        if let Some(place) = self.place.filter(|_| rests != self.older.rests) {
            self.set_powers(place)?;
        }
        if is_different {
            self.watch.calibrated = Some(average);
            match is_older {
                true => self.measure_older()?,
                false => self.calibrate()?,
            }
        }
        Ok(())
    }

    fn correct(&mut self, radio: u8, usual: u8, now: u8) -> Result<(), L::Error> {
        let Some(place) = self.place else {
            return Ok(());
        };
        let channel = middle(place);
        let tables = match self.model {
            Model::Rtl8821c => &rtl8821c::WARMTH[..],
            Model::Rtl8812a if self.fuse.board == 3 => &rtl8812a::WARMTH_3,
            Model::Rtl8812a => &rtl8812a::WARMTH,
            Model::Rtl8821a => &rtl8821a::WARMTH,
            Model::Rtl8814a if self.fuse.board == 0 => &rtl8814a::WARMTH_0,
            Model::Rtl8814a => &rtl8814a::WARMTH_1,
            Model::Rtl8723d => core::slice::from_ref(&rtl8723d::WARMTH),
            _ => &rtl8822b::WARMTH,
        };
        let which = usize::from(radio);
        let speed = self.watch.speed.unwrap_or(speed::ONE);
        let part = match Self::part(channel) {
            0 if speed <= speed::ELEVEN => 0,
            part => part as usize + 1,
        };
        let row = usize::from(now.abs_diff(usual)).min(29);
        let wanted = match now > usual {
            true => tables[which].more[part][row] as i8,
            false => -(tables[which].less[part][row] as i8),
        };
        if self.watch.corrected[which] == wanted {
            return Ok(());
        }
        self.watch.corrected[which] = wanted;
        if self.model.is_older() {
            return self.correct_older(radio, wanted);
        }
        if self.model == Model::Rtl8723d {
            return self.correct_8723d(wanted);
        }

        // First with the power, and what does not fit, with the scale.
        const FARTHEST: i16 = 15;
        const ABOVE: i16 = 10;
        let power = i16::from(self.power(radio, speed, place));
        let most = (self.model.traits().most - power).min(FARTHEST);
        let least = match self.model {
            Model::Rtl8821c => (-power).max(-FARTHEST),
            _ => 0,
        };
        let wanted = i16::from(wanted);
        let by_power = wanted.clamp(least, most);
        let usual = self.watch.scale as i16;
        let scale = (usual + wanted - by_power).clamp(0, usual + ABOVE);
        let scale = SCALES[(scale as usize).min(SCALES.len() - 1)];
        let more = away(radio);
        let part = match self.model {
            Model::Rtl8821c => 0x3F << 1,
            _ => 0x1F << 25,
        };
        self.link.put(0xC94 + more, part, by_power as u32 & 0x3F)?;
        self.link.put(SCALE + more, SCALE_PART, scale)
    }

    /// From when on it is taken that somebody else is speaking. Some countries have their rules.
    fn follow_silence(&mut self, is_two: bool) -> Result<(), L::Error> {
        const EUROPE_IN_TWO: u8 = 50;
        const JAPAN: u8 = 60;
        let gain = self.watch.gain();
        let europe = self.model.traits().silence;
        let is_newest = self.model == Model::Rtl8822c;
        // As far as each country lets it, going with the gain.
        let up_to = |most: u8| {
            let up = match is_newest {
                true => (gain + 12).min(most),
                false => gain.min(most),
            };
            [up, up - 7]
        };
        let usual = (gain + 8).max(48);
        let band = if is_two { Band::Two } else { Band::Five };
        // Those that have their own powers follow the rules of one of the others in this.
        use Region::{Acma, Chile, Etsi, Kcc, Mkk, Qatar, Uk, Ukraine};
        let silence = match region(self.fuse.country, band) {
            Etsi | Uk | Acma | Ukraine | Qatar if is_two && !is_newest => {
                let up = usual.min(EUROPE_IN_TWO);
                [up, up - 7]
            }
            Etsi | Uk | Acma | Ukraine | Qatar => up_to(europe),
            Mkk | Kcc | Chile => up_to(JAPAN),
            _ => [usual, usual - 8],
        };
        self.set_silence(silence)
    }
}

/// What is known of how to speak to the network where it is.
pub(crate) struct Spoken {
    pub manner: crate::air::Manner,
    /// As bits: 802.11b, 802.11g, and the two streams of 802.11n or those of 802.11ac.
    pub speeds: u32,
    pub has_short_pause: bool,
    /// How many of them the network takes in a row, and how long it needs between two.
    limits: u8,
}

impl Spoken {
    /// `legacy` are the speeds of before 802.11n, as bits, always with those of 802.11b.
    pub fn new(legacy: u32, used: &Used, antennas: u8) -> Self {
        use wifi_card::network::ability;
        use wifi_card::wide::ability as wide;
        /// The first one with one stream, and the first ones with two.
        const FASTER: u32 = 12;
        const TWICE: u32 = 20;
        const FASTEST_TWICE: u32 = 22;
        const SHORT_WITH_FORTY: u16 = 1 << 6;
        let is_two = used.place.channel.band == Band::Two;
        let has_two = antennas == 2;
        let width = used.place.width;
        let more = match (&used.fastest, &used.faster) {
            (Some(fastest), _) => {
                let of = |antennas| u32::from(fastest.speeds(antennas, width));
                of(1) << FASTER | if has_two { of(2) << FASTEST_TWICE } else { 0 }
            }
            (None, Some(faster)) => {
                u32::from(faster.speeds[0]) << FASTER | u32::from(faster.speeds[1]) << TWICE
            }
            (None, None) => 0,
        };
        let speeds = legacy | more;
        let family = match (more != 0, is_two) {
            (true, _) if used.fastest.is_some() && has_two => family::TWO_STREAMS_FASTEST,
            (true, _) if used.fastest.is_some() => family::ONE_STREAM_FASTEST,
            (true, true) if has_two => family::TWO_STREAMS,
            (true, true) => family::ONE_STREAM,
            (true, false) if has_two => family::TWO_STREAMS_WITHOUT_OLD,
            (true, false) => family::ONE_STREAM_WITHOUT_OLD,
            (false, true) if speeds & !0xF == 0 => family::ONLY_B,
            (false, true) => family::BOTH,
            (false, false) => family::ONLY_G,
        };
        // The bits are in the same order as the speeds, but those of 802.11ac are in the place of those
        // of 802.11n.
        let last = speeds.checked_ilog2().unwrap_or(0) as u8;
        let fastest = match used.fastest {
            Some(_) if more != 0 => last - speed::FASTER + speed::FASTEST,
            _ => last,
        };
        let abilities = used.faster.as_ref().map_or(0, |faster| faster.abilities);
        let wide_abilities = used.fastest.map(|fastest| fastest.abilities);
        let (has_correction, has_short_pause) = (
            match wide_abilities {
                Some(own) => own & wide::CORRECTION != 0,
                None => abilities & ability::CORRECTION != 0,
            },
            match (width, wide_abilities) {
                (Width::Twenty, _) => abilities & ability::SHORT_PAUSE != 0,
                (Width::Forty, _) => abilities & SHORT_WITH_FORTY != 0,
                (Width::Eighty, own) => own.unwrap_or(0) & wide::SHORT_PAUSE != 0,
            },
        );
        Self {
            manner: Manner {
                family,
                fastest,
                has_correction,
                width,
                row: None,
            },
            speeds,
            has_short_pause,
            limits: used.faster.as_ref().map_or(0, |faster| faster.limits),
        }
    }

    /// The network takes so many frames in a row, or none.
    pub fn send_in_a_row(&mut self, size: Option<u16>) {
        self.manner.row = size.map(|size| {
            // The chip counts them in pairs.
            let most = (4 << (self.limits & 0b11)) - 1;
            Row {
                pairs: (size / 2).clamp(1, most) as u8,
                pause: self.limits >> 2 & 0b111,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_listens_less_when_it_is_wrong_too_often() {
        let mut watch = Watch::default();
        watch.start(0x20);
        assert_eq!(watch.next_gain(6000, None, FARTHEST), Some(0x22));
        assert_eq!(watch.next_gain(0, None, FARTHEST), Some(0x20));
        // Never below what is known to be the best, nor far above the network.
        for _ in 0..9 {
            watch.next_gain(0, None, FARTHEST);
        }
        assert_eq!(watch.gain(), FARTHEST);
        for _ in 0..99 {
            watch.next_gain(800, Some(50), FARTHEST);
        }
        assert!((50..=65).contains(&watch.gain()), "{}", watch.gain());
    }

    #[test]
    fn the_speeds_depend_on_how_it_is_heard() {
        const ALL: u32 = 0xFFF_FFFF;
        assert_eq!(worth_trying(ALL, 0, true, false), (0xFFF_F015, false));
        assert_eq!(worth_trying(ALL, 5, true, false), (0xFFF_0000, false));
        assert_eq!(worth_trying(0xF_FFF0, 0, false, false), (0xF_F030, false));
        // With a single stream not everything can be taken away.
        assert_eq!(worth_trying(0xFFF, 5, true, false), (0xF00, false));
        assert_eq!(worth_trying(0xF, 5, true, false), (0xF, true));
        // With 802.11ac, only the slowest one of before.
        assert_eq!(
            worth_trying(0xFFFF_FFF0, 0, false, true),
            (0xFFFF_F010, false)
        );
    }

    #[test]
    fn it_answers_with_speeds_that_the_network_hears() {
        assert_eq!(answers(true, speed::FIFTY_FOUR), 0x15F);
        assert_eq!(answers(true, speed::ONE), 0x1F);
        assert_eq!(answers(false, speed::TWICE), 0x10);
        assert_eq!(answers(false, speed::TWICE_LAST), 0x150);
        assert_eq!(answers(false, speed::FASTEST), 0x10);
        assert_eq!(answers(false, speed::FASTEST_TWICE_LAST), 0x150);
    }
}
