//! The curve with which the amplifiers of the RTL8822C are kept straight when they give a lot: it is
//! measured in each channel, by hearing what the radio itself sends.

use crate::Result;
use crate::chip::Chip;
use crate::link::Link;
use crate::radio::inside;
use crate::tables::rtl8822c as tables;
use crate::watch::Average;

/// How many numbers say how the curve is.
const COUNT: usize = 20;

/// What was measured the last time.
#[derive(Default)]
pub(super) struct Curve {
    /// Where. Without a channel, it has not been measured yet.
    number: u8,
    is_two: bool,
    is_widest: bool,
    radios: [Own; 2],
}

#[derive(Clone, Copy, Default)]
struct Own {
    /// It has come out well.
    is_right: bool,
    power: u8,
    scale: u32,
    curve: [u32; COUNT],
    /// How warm it was, and how much warmer it got while it was measured.
    warmth: u8,
    warmed: u8,
    average: Average,
    /// What it is being corrected with because of that.
    corrected: u8,
}

/// What the chip can be asked to do with one of its radios.
#[derive(Clone, Copy, PartialEq)]
enum Shot {
    Power,
    Loss,
    Measure,
    TurnOn,
    Gain,
}

/// Where the curve of each radio is, as if it were the next one of the same registers.
const APART: [u16; 2] = [0, 0x58];
const SCALES: [u16; 2] = [0x1B04, 0x1B5C];
const SCALE: u32 = 0xFFF_FFFF;
const USUAL_SCALE: u32 = 0x5B;
const PAGE: u16 = 0x1B00;
const HOW: u16 = 0x1BD4;
const ANSWER: u16 = 0x1BFC;
const COMMON: u32 = 0xC;
const FILTER: u32 = 0b11 << 30;

impl<L: Link> Chip<L> {
    /// Leaves in sight the registers of one of the radios, or those of both.
    fn turn_page(&mut self, page: u32) -> Result<(), L::Error> {
        self.link.put(PAGE, 0xF, page)
    }

    pub(super) fn straighten(&mut self) -> Result<(), L::Error> {
        const KEPT: [u16; 18] = [
            0x520, 0x820, 0x824, 0x1C3C, 0x1D58, 0x1864, 0x4164, 0x180C, 0x410C, 0x186C, 0x416C,
            0x1A14, 0x1E70, 0x80C, 0x1D70, 0x1E7C, 0x18A4, 0x41A4,
        ];
        const KEPT_INSIDE: [u8; 7] = [0x00, 0x1A, 0x55, 0x63, 0x87, 0x8F, 0xDE];
        let place = self.read_radio(0, inside::CHANNEL)?;
        if place as u8 == self.care.curve.number {
            return self.use_curve_again();
        }
        self.care.curve = Curve {
            number: place as u8,
            is_two: place & 1 << 16 == 0,
            is_widest: place >> 12 & 0b11 == 1,
            ..Curve::default()
        };
        let mut kept = [0; KEPT.len()];
        for (kept, at) in kept.iter_mut().zip(KEPT) {
            *kept = self.link.read(at)?;
        }
        let mut inside = [[0; 2]; KEPT_INSIDE.len()];
        for (kept, at) in inside.iter_mut().zip(KEPT_INSIDE) {
            *kept = [self.read_radio(0, at)?, self.read_radio(1, at)?];
        }

        self.stop_sending()?;
        self.write_all(tables::CURVE)?;
        self.write_all(tables::BEFORE_CURVE)?;
        self.prepare_curves()?;
        for radio in 0..2 {
            self.measure_curve(radio)?;
        }
        for radio in 0..2 {
            self.shoot(radio, Shot::TurnOn)?;
            self.turn_page(page(radio))?;
            self.link.put(0x1B20, FILTER, 0)?;
            if self.own(radio).is_right {
                self.measure_scale(radio)?;
            }
        }
        self.apply_scales()?;
        self.write_all(tables::AFTER_CURVE)?;
        self.turn_page(COMMON)?;
        for radio in 0..2_u8 {
            let at = APART[usize::from(radio)];
            let own = *self.own(radio);
            self.link.put(0x1B08 + at, 1 << 31, 1)?;
            if own.is_right {
                self.link.put(0x1B08 + at, 0b11 << 14, 0)?;
                self.link.write_byte(0x1B04 + at, own.scale as u8)?;
            }
        }

        for (at, kept) in KEPT_INSIDE.into_iter().zip(inside) {
            for (radio, value) in (0..).zip(kept) {
                self.write_radio(radio, at, !0, value)?;
            }
        }
        for radio in 0..2 {
            self.balance_hearing(radio)?;
        }
        for (at, value) in KEPT.into_iter().zip(kept) {
            self.link.write(at, value)?;
        }
        self.turn_page(COMMON)?;
        self.link.put(HOW, 0xF << 4, 4)
    }

    fn own(&mut self, radio: u8) -> &mut Own {
        &mut self.care.curve.radios[usize::from(radio)]
    }

    fn write_all(&mut self, list: &[[u32; 3]]) -> Result<(), L::Error> {
        for &[at, mask, value] in list {
            self.link.put(at as u16, mask, value)?;
        }
        Ok(())
    }

    fn band_of_curve(&mut self) -> Result<(), L::Error> {
        let is_two = self.care.curve.is_two;
        let value = if is_two { 0x1F10_0000 } else { 0x1F0D_0000 };
        self.link.write(0x1B60, value)
    }

    fn prepare_curves(&mut self) -> Result<(), L::Error> {
        for radio in 0..2 {
            self.write_radio(radio, 0x19, !0, 0)?;
            self.link.write(PAGE, page(radio))?;
            self.band_of_curve()?;
            self.link.put(0x1B44, 0b111 << 12, 4)?;
            self.link.put(0x1B20, FILTER, 3)?;
        }
        self.turn_page(COMMON)?;
        self.link.write(0x1BE4, 0x3B23_170B)?;
        self.link.write(0x1BE8, 0x775F_5347)?;
        for radio in 0..2 {
            self.turn_page(page(radio))?;
            self.link.put(0x1B58, 0x7F, 0)?;
            let warmth = self.measure_warmth(radio)?;
            let own = self.own(radio);
            (own.warmth, own.scale) = (warmth, USUAL_SCALE);
        }
        Ok(())
    }

    fn measure_warmth(&mut self, radio: u8) -> Result<u8, L::Error> {
        self.ask_warmth(radio)?;
        self.link.pause(15)?;
        self.read_warmth(radio)
    }

    /// What it hears of nothing is taken away.
    fn balance_hearing(&mut self, radio: u8) -> Result<(), L::Error> {
        const AT: u8 = 0x92;
        self.write_radio(radio, AT, !0, 0x84800)?;
        self.link.pause(5)?;
        self.write_radio(radio, AT, !0, 0x84801)?;
        self.link.pause(600)?;
        self.write_radio(radio, AT, !0, 0x84800)
    }

    /// Asks the chip for something of one of its radios. Returns whether it has done it. Meanwhile, the
    /// antenna is not for Bluetooth.
    fn shoot(&mut self, radio: u8, shot: Shot) -> Result<bool, L::Error> {
        const PERMISSIONS: u16 = 0x38;
        const FOR_WIFI: u32 = 0x77 << 8;
        const CONTROL: u16 = 0x70;
        const WAY: u32 = 0x3F;
        let control = self.link.read(CONTROL)?;
        let permissions = self.read_shared(PERMISSIONS)?;
        self.link.put(CONTROL, 1 << 26, 1)?;
        self.write_shared(PERMISSIONS, permissions & !0xFF00 | FOR_WIFI)?;

        let is_widest = self.care.curve.is_widest;
        let more = if is_widest { 2 } else { 0 };
        let order = match shot {
            Shot::Power => None,
            Shot::Loss => Some(0x14),
            Shot::Measure => Some(0x16 + more),
            Shot::TurnOn => Some(0x1A),
            Shot::Gain => Some(0x1C + more),
        };
        let is_done = if let Some(order) = order {
            let order = (order + u32::from(radio)) << 8 | 0x48;
            self.turn_page(page(radio))?;
            self.link.put(0x1BCC, WAY, 9)?;
            self.link.write(PAGE, order)?;
            self.link.write(PAGE, order + 1)?;
            self.link.sleep(10);
            let is_done = self.becomes(0x2D9C, 0xFF, 0x55)?;
            self.turn_page(page(radio))?;
            self.link.put(0x1BCC, WAY, 0)?;
            is_done
        } else {
            self.link.put(0x1BB4, 1 << 12, 1)?;
            self.link.put(0x1BB4, 1 << 12, 0)?;
            self.link.put(HOW, 0x1F << 16, 0)?;
            self.link.sleep(10);
            self.becomes(ANSWER, 1 << 31, 1)?
        };
        self.write_shared(PERMISSIONS, permissions)?;
        self.link.write(CONTROL, control)?;
        self.link.write_byte(0x1B10, 0)?;
        Ok(is_done)
    }

    fn measure_curve(&mut self, radio: u8) -> Result<(), L::Error> {
        const MODE: u8 = 0x00;
        const IS_WRONG: u32 = 1 << 26;
        const LESS: u8 = 6;
        let power = self.find_power(radio)?;
        let is_done = self.shoot(radio, Shot::Measure)?;
        self.turn_page(page(radio))?;
        let is_done = is_done && self.link.read(0x1B08)? & IS_WRONG == 0;
        self.write_radio(radio, MODE, !0, 0x33E14)?;
        let curve = self.read_curve(radio)?;
        let is_right = is_done && !curve.into_iter().any(is_at_the_end);
        self.turn_page(page(radio))?;
        let power = if is_right {
            power.wrapping_sub(LESS)
        } else {
            0
        };
        self.link.write_byte(0x1B67, power)?;
        let own = self.own(radio);
        (own.is_right, own.power, own.curve) = (is_right, power, curve);
        self.write_curve(radio)
    }

    /// With how much power the amplifier begins to bend. The radio is left ready to measure.
    fn find_power(&mut self, radio: u8) -> Result<u8, L::Error> {
        const MODE: u8 = 0x00;
        const WIDTH: u8 = 0x1A;
        const OFFSET: u8 = 0x55;
        const STEP: u8 = 0x56;
        const LOOP: u8 = 0x63;
        const TESTS: u8 = 0xDE;
        self.write_radio(radio, MODE, !0, 0x50017)?;
        let step = self.read_radio(radio, STEP)?;
        self.write_radio(radio, TESTS, 1 << 16, 1)?;
        self.write_radio(radio, TESTS, 1 << 19, 1)?;
        self.write_radio(radio, OFFSET, 0x1F << 14, 0)?;
        self.write_radio(radio, STEP, !0, step)?;
        if self.care.curve.is_two {
            self.write_radio(radio, OFFSET, 0b111 << 2, 1)?;
            self.write_radio(radio, 0x87, 1 << 18, 0)?;
        } else {
            self.write_radio(radio, LOOP, 0b11 << 14, 0)?;
            self.write_radio(radio, LOOP, 0b111 << 2, 6)?;
            self.write_radio(radio, LOOP, 0b11 << 12, 1)?;
            self.write_radio(radio, 0x8A, 0b11 << 3, 0)?;
        }
        self.write_radio(radio, MODE, 0x1F << 5, 0xF)?;
        self.write_radio(radio, TESTS, 1 << 2, 1)?;
        self.write_radio(radio, WIDTH, 0b11 << 10, 0)?;
        let width = if self.care.curve.is_widest { 2 } else { 1 };
        self.write_radio(radio, WIDTH, 0b111 << 12, width)?;
        self.write_radio(radio, 0x8F, 1 << 1, 1)?;
        self.link.pause(100)?;

        let first = (step & 0x1F) as u8;
        let power = (self.read_radio(radio, MODE)? & 0x1F) as u8;
        self.balance_hearing(radio)?;
        self.shoot(radio, Shot::Gain)?;
        if !self.hears_itself()? {
            self.balance_hearing(radio)?;
            self.shoot(radio, Shot::Gain)?;
            self.hears_itself()?;
        }
        let before = self.measure_warmth(radio)?;
        let found = self.find_step(radio)?;
        self.turn_page(page(radio))?;
        self.link.put(0x1B48, 1 << 14, 1)?;
        self.link.write(HOW, 0x0006_0000)?;
        let less = (self.link.read(ANSWER)? >> 4 & 0xF) as u8;
        self.link.put(0x1B48, 1 << 14, 0)?;
        let found = found.saturating_sub(less);
        self.write_radio(radio, STEP, 0x1F, found.into())?;
        self.own(radio).warmed = self.measure_warmth(radio)?.abs_diff(before);
        Ok(power.wrapping_sub(first.wrapping_sub(found)))
    }

    /// Whether what it hears of itself is centred and looks like what it sends.
    fn hears_itself(&mut self) -> Result<bool, L::Error> {
        const FARTHEST: u32 = 200;
        const ALIKE: core::ops::RangeInclusive<u32> = 40..=65;
        self.link.write(HOW, 0x0009_00F0)?;
        let both = self.link.read(ANSWER)?;
        let far = |half: u32| {
            let half = half & 0xFFF;
            if half >> 11 != 0 { 0x1000 - half } else { half }
        };
        self.link.write(HOW, 0xF0)?;
        let alike = self.link.read(ANSWER)? & 0xFF;
        Ok(far(both >> 16) <= FARTHEST && far(both) <= FARTHEST && ALIKE.contains(&alike))
    }

    /// Goes up and down until what is lost is what is wanted.
    fn find_step(&mut self, radio: u8) -> Result<u8, L::Error> {
        const STEP: u8 = 0x56;
        const MOST: u8 = 0x1F;
        const TRIES: u32 = 6;
        let mut tries = 1;
        loop {
            let step = (self.read_radio(radio, STEP)? & u32::from(MOST)) as u8;
            if tries >= TRIES {
                return Ok(step);
            }
            tries += 1;
            self.shoot(radio, Shot::Loss)?;
            let next = match self.measure_loss(radio)? {
                Loss::Little if step < MOST => (step + 3).min(MOST),
                Loss::Much if step > 0 => step.saturating_sub(2),
                _ => return Ok(step),
            };
            self.write_radio(radio, STEP, MOST.into(), next.into())?;
        }
    }

    fn measure_loss(&mut self, radio: u8) -> Result<Loss, L::Error> {
        self.link.write(PAGE, page(radio))?;
        self.link.put(0x1B48, 1 << 14, 0)?;
        self.link.write(HOW, 0x0006_0001)?;
        self.link.write(0x1B4C, 0)?;
        self.link.write(0x1B4C, 0x0008_0000)?;
        let both = self.link.read(ANSWER)?;
        self.link.write(0x1B4C, 0)?;
        let square = |half: u32| u32::from((half as i16).unsigned_abs()).pow(2);
        Ok(loss(square(both >> 16) + square(both)))
    }

    fn read_curve(&mut self, radio: u8) -> Result<[u32; COUNT], L::Error> {
        /// In which order they are asked for.
        const ORDER: [u32; COUNT] = [
            0x00, 0x04, 0x08, 0x01, 0x05, 0x09, 0x02, 0x06, 0x0A, 0x03, 0x07, 0x0B, 0x0C, 0x10,
            0x0D, 0x11, 0x0E, 0x12, 0x0F, 0x13,
        ];
        self.link.write(PAGE, COMMON)?;
        self.link.put(0x1BB4, 1 << 24, radio.into())?;
        self.link.write(SCALES[usize::from(radio)], 0x3000_0080)?;
        let mut curve = [0; COUNT];
        for (one, which) in curve.iter_mut().zip(ORDER) {
            self.link.write(HOW, which << 24 | 0x0004_00F0)?;
            let both = self.link.read(ANSWER)?;
            // The second half, the other way round.
            let second = ((0x2000 - (both & 0x1FFF)) & 0x1FFF).wrapping_sub(1) & 0xFFFF;
            *one = both & 0x1FFF_0000 | second;
        }
        Ok(curve)
    }

    fn write_curve(&mut self, radio: u8) -> Result<(), L::Error> {
        const PLACES: [u16; 2] = [0x1B0C, 0x1B64];
        /// The fourth number of the one that does nothing, and the rest.
        const STRAIGHT: (usize, u32, u32) = (3, 0x0400_1FFF, 0x0000_1FFF);
        let own = *self.own(radio);
        self.link.write(PAGE, COMMON)?;
        self.link.write(HOW, 0xF0)?;
        let start = PLACES[usize::from(radio)];
        for (which, register) in (0..COUNT).zip((start..).step_by(4)) {
            let value = match (own.is_right, which == STRAIGHT.0) {
                (true, _) => own.curve[which],
                (false, true) => STRAIGHT.1,
                (false, false) => STRAIGHT.2,
            };
            self.link.write(register, value)?;
        }
        Ok(())
    }

    /// How much what goes through the curve is scaled, so that it goes out as it came in.
    fn measure_scale(&mut self, radio: u8) -> Result<(), L::Error> {
        const WAY: u32 = 0x3F;
        const COMES_BACK: u32 = 1 << 21;
        const TO_MEASURE: u32 = 0x106_6680;
        let scale_at = SCALES[usize::from(radio)];
        let is_widest = self.care.curve.is_widest;
        self.turn_page(page(radio))?;
        self.link.put(0x1B20, 1 << 25, 0)?;
        self.link.put(0x1B20, FILTER, 0)?;
        self.link.put(0x1BCC, WAY, 9)?;
        self.link.put(0x1BCC, COMES_BACK, 1)?;
        self.turn_page(COMMON)?;
        self.link.put(HOW, 0xF << 4, 0xF)?;
        self.link.put(scale_at, SCALE, TO_MEASURE)?;
        self.link.put(scale_at + 4, 1 << 31, 1)?;
        let (values, last) = match is_widest {
            true => ([0x8000_1310, 0x1310, 0x8100_00DB, 0x0100_00DB], 0x0502_0000),
            false => (
                [0x8200_190C, 0x0200_190C, 0x8301_EE14, 0x0301_EE14],
                0x0502_0008,
            ),
        };
        for value in values {
            self.link.write(0x1BF8, value)?;
        }
        self.link.write(0x1BF8, 0xB428)?;
        self.link.write(0x1BF4, last | 1 << (28 + radio))?;
        self.link.put(0x1BB4, 0xFF << 24, 8 | u32::from(radio))?;
        self.shoot(radio, Shot::Power)?;
        self.link.put(0x1BF4, 0xFF << 24, 0)?;
        self.turn_page(page(radio))?;
        self.link.put(0x1BCC, WAY, 0)?;
        self.link.put(0x1BCC, COMES_BACK, 0)?;
        self.turn_page(COMMON)?;
        self.link.put(scale_at, SCALE, USUAL_SCALE)?;
        self.link.put(HOW, 0x1F << 16, 0)?;
        let gain = self.link.get(ANSWER, 0xFFF << 16)?;
        let scale = (((gain * 910) >> 10) + 5) / 10;
        self.link.put(scale_at, SCALE, scale)?;
        self.own(radio).scale = scale;
        Ok(())
    }

    fn apply_scales(&mut self) -> Result<(), L::Error> {
        const ORDER: u32 = 0x1148;
        const ONE: u32 = 0x1_6C00;
        self.turn_page(COMMON)?;
        self.link.write(HOW, 0xF0)?;
        self.link.write(PAGE, ORDER)?;
        self.link.write(PAGE, ORDER + 1)?;
        self.becomes(0x2D9C, 0xFF, 0x55)?;
        self.link.write_byte(0x1B10, 0)?;
        self.turn_page(COMMON)?;
        for (radio, at) in (0..).zip(APART) {
            // If nothing was measured it is not divided by it.
            let scale = self.own(radio).scale.max(1);
            self.link.put(0x1B18 + at, 0xFFFF << 16, ONE / scale)?;
            for value in [9, 1, 0] {
                self.link.put(0x1B04 + at, 0xF << 28, value)?;
            }
            self.link.put(0x1B08 + at, 1 << 14, 0)?;
        }
        Ok(())
    }

    /// It is in the same channel as the last time.
    fn use_curve_again(&mut self) -> Result<(), L::Error> {
        for radio in 0..2 {
            let own = *self.own(radio);
            self.turn_page(page(radio))?;
            self.band_of_curve()?;
            self.link.write_byte(0x1B67, own.power)?;
            self.write_curve(radio)?;
            self.shoot(radio, Shot::TurnOn)?;
            self.turn_page(COMMON)?;
            self.link
                .put(SCALES[usize::from(radio)], SCALE, own.scale)?;
        }
        self.apply_scales()
    }

    /// The curve moves with how warm it is.
    pub(super) fn follow_curve(&mut self) -> Result<(), L::Error> {
        const WEIGHT: u32 = 4;
        if self.care.curve.radios.iter().all(|own| own.warmth == 0) {
            return Ok(());
        }
        for radio in 0..2 {
            let now = self.measure_warmth(radio)?;
            let own = self.own(radio);
            own.average.add(now, WEIGHT);
            let average = own.average.read().unwrap_or(now);
            let correction = own.warmth.wrapping_sub(average).wrapping_sub(own.warmed) & 0x7F;
            if core::mem::replace(&mut own.corrected, correction) != correction {
                self.turn_page(page(radio))?;
                self.link.put(0x1B58, 0x7F, correction.into())?;
            }
        }
        Ok(())
    }
}

fn page(radio: u8) -> u32 {
    8 | u32::from(radio) << 1
}

/// A number that has not fitted.
fn is_at_the_end(one: u32) -> bool {
    [one >> 16, one]
        .map(|half| half & 0x1FFF)
        .iter()
        .any(|half| [0x1000, 0xFFF].contains(half))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Loss {
    Little,
    Right,
    Much,
}

/// How much is lost, from how strong what comes back is.
fn loss(strength: u32) -> Loss {
    /// In hundredths of what doubles it.
    const TO_THE_NEXT: [u32; 21] = [
        0, 432, 332, 274, 232, 200, 174, 151, 132, 115, 100, 86, 74, 62, 51, 42, 32, 23, 15, 7, 0,
    ];
    const LEAST: u32 = 0x400_0000;
    const ZERO: u32 = 3870;
    if strength < LEAST {
        return Loss::Little;
    }
    let value = strength >> 13;
    let bits = value.ilog2() + 1;
    let row = ((value * 100) >> bits) / 5;
    let next = TO_THE_NEXT.get(row as usize).copied().unwrap_or(0);
    match (3 * (bits * 100 - next)).saturating_sub(ZERO) {
        ..250 => Loss::Little,
        250..=1000 => Loss::Right,
        _ => Loss::Much,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_lost_is_measured() {
        assert_eq!(loss(0), Loss::Little);
        assert_eq!(loss(0x400_0000), Loss::Little);
        // Twice as much is 300 more.
        assert_eq!(loss(0x800_0000), Loss::Right);
        assert_eq!(loss(0x2000_0000), Loss::Right);
        assert_eq!(loss(0x4000_0000), Loss::Much);
        assert_eq!(loss(u32::MAX), Loss::Much);
    }

    #[test]
    fn a_number_that_does_not_fit_is_seen() {
        assert!(is_at_the_end(0x1000_0000) && is_at_the_end(0x0FFF));
        assert!(!is_at_the_end(0x0400_1FFF));
    }
}
