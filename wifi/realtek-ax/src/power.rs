//! How strongly each speed is sent, and how much is allowed in each channel.
//!
//! Each country has its limits, and it is not known in which one this computer is: only those that are
//! valid everywhere are taken.

use crate::card::{Card, Done};
use crate::firmware::Element;
use crate::link::Link;
use crate::names::*;
use crate::seven::power::ByWidth;

/// Of the lists of limits, those that are valid in all the countries.
const EVERYWHERE: u8 = 0;
const BANDS: usize = 2;
const TWO: usize = 14;
const FIVE: usize = 53;
/// How many sizes the pieces of a channel can have. The last two are only of wifi 7.
const PARTS: usize = 5;

/// In quarters of decibel, except what is said of the shape.
#[derive(Clone, Copy)]
pub(crate) struct Powers {
    by_speed: [Speeds; BANDS],
    /// The same for those of wifi 7.
    pub by_width: [ByWidth; BANDS],
    /// By width, antennas, kind of speed, whether it is aimed, and channel.
    two: [[[[[i8; TWO]; 2]; 3]; 2]; 2],
    five: [[[[[i8; FIVE]; 2]; 3]; 2]; 4],
    /// The same for the pieces of a channel, by size.
    two_parts: [[[i8; TWO]; 2]; PARTS],
    five_parts: [[[i8; FIVE]; 2]; PARTS],
    /// How the signal is smoothed, by band and kind of speed.
    shape: [[u8; 2]; BANDS],
}

#[derive(Clone, Copy)]
struct Speeds {
    old: [i8; 4],
    usual: [i8; 8],
    /// By antennas.
    faster: [[i8; 16]; 4],
    doubled: [[i8; 4]; 2],
    offset: [i8; 8],
}

impl Speeds {
    const NONE: Self = Self {
        old: [0; 4],
        usual: [0; 8],
        faster: [[0; 16]; 4],
        doubled: [[0; 4]; 2],
        offset: [0; 8],
    };

    fn of(&mut self, kind: u32, antennas: usize) -> Option<&mut [i8]> {
        Some(match kind {
            RTW89_RS_CCK => &mut self.old,
            RTW89_RS_OFDM => &mut self.usual,
            RTW89_RS_MCS => self.faster.get_mut(antennas)?,
            RTW89_RS_HEDCM => self.doubled.get_mut(antennas)?,
            RTW89_RS_OFFSET => &mut self.offset,
            _ => return None,
        })
    }
}

impl Powers {
    pub const NONE: Self = Self {
        by_speed: [Speeds::NONE; BANDS],
        by_width: [ByWidth::NONE; BANDS],
        two: [[[[[0; TWO]; 2]; 3]; 2]; 2],
        five: [[[[[0; FIVE]; 2]; 3]; 2]; 4],
        two_parts: [[[0; TWO]; 2]; PARTS],
        five_parts: [[[0; FIVE]; 2]; PARTS],
        shape: [[0; 2]; BANDS],
    };

    /// Those of the board of that kind, or else the usual ones: it has to be empty. False if one that is needed is missing
    /// or is not as it should be.
    pub fn read(&mut self, elements: &[Element], board: u8) -> bool {
        const SPEEDS: u32 = 0x09;
        const TWO_LIMITS: u32 = 0x0A;
        const FIVE_LIMITS: u32 = 0x0B;
        const TWO_PARTS: u32 = 0x0D;
        const FIVE_PARTS: u32 = 0x0E;
        const SHAPE: u32 = 0x10;
        let has_shape = choose(elements, SHAPE, board).is_none_or(|list| self.read_shape(list));
        let mut has = |kind, read: fn(&mut Self, List) -> bool| {
            choose(elements, kind, board).is_some_and(|list| read(self, list))
        };
        has_shape
            && has(SPEEDS, Self::read_speeds)
            && has(TWO_LIMITS, Self::read_two)
            && has(FIVE_LIMITS, Self::read_five)
            && has(TWO_PARTS, Self::read_two_parts)
            && has(FIVE_PARTS, Self::read_five_parts)
    }

    fn read_speeds(&mut self, list: List) -> bool {
        // The last two are not in all the files, and then they are 0.
        list.each(
            |&[
                band,
                antennas,
                kind,
                first,
                count,
                a,
                b,
                c,
                d,
                width,
                shared,
            ]| {
                let Some(of_band) = self.by_speed.get_mut(usize::from(band)) else {
                    return band == RTW89_BAND_6G as u8;
                };
                let range = usize::from(first)..usize::from(first) + usize::from(count);
                let by_width = &mut self.by_width[usize::from(band)];
                let own = by_width.of(kind.into(), width, antennas, shared, range.clone());
                for (speed, power) in own.into_iter().flatten().zip([a, b, c, d]) {
                    *speed = power as i8;
                }
                if width != 0 || shared != 0 {
                    return true;
                }
                let Some(speeds) = of_band.of(kind.into(), antennas.into()) else {
                    return false;
                };
                let Some(speeds) = speeds.get_mut(range) else {
                    return false;
                };
                for (speed, power) in speeds.iter_mut().zip([a, b, c, d]) {
                    *speed = power as i8;
                }
                true
            },
        )
    }

    fn read_two(&mut self, list: List) -> bool {
        list.each(|&[width, antennas, kind, aimed, country, channel, power]| {
            let place = [width, antennas, kind, aimed, channel].map(usize::from);
            country != EVERYWHERE || put(&mut self.two, place, power)
        })
    }

    fn read_five(&mut self, list: List) -> bool {
        list.each(|&[width, antennas, kind, aimed, country, channel, power]| {
            let place = [width, antennas, kind, aimed, channel].map(usize::from);
            country != EVERYWHERE || put(&mut self.five, place, power)
        })
    }

    fn read_two_parts(&mut self, list: List) -> bool {
        list.each(|one| put_part(&mut self.two_parts, one))
    }

    fn read_five_parts(&mut self, list: List) -> bool {
        list.each(|one| put_part(&mut self.five_parts, one))
    }

    fn read_shape(&mut self, list: List) -> bool {
        // The last one is of the third band.
        list.each(|&[band, kind, country, shape, _]| {
            let band = self.shape.get_mut(usize::from(band));
            let place = band.and_then(|band| band.get_mut(usize::from(kind)));
            if let Some(place) = place.filter(|_| country == EVERYWHERE) {
                *place = shape;
            }
            true
        })
    }

    /// The limit of a channel, by the number of its middle.
    fn limit(&self, band: u32, place: [usize; 4], channel: u8) -> i8 {
        let [width, antennas, kind, aimed] = place;
        let Some(at) = place_of(channel) else {
            return 0;
        };
        let limit = if band == RTW89_BAND_2G {
            of(&self.two, [width, antennas, kind, aimed, at])
        } else {
            of(&self.five, [width, antennas, kind, aimed, at])
        };
        limit.unwrap_or(0)
    }

    fn part_limit(&self, band: u32, size: usize, antennas: usize, channel: u8) -> i8 {
        let Some(at) = place_of(channel) else {
            return 0;
        };
        let limit = if band == RTW89_BAND_2G {
            self.two_parts[size][antennas].get(at)
        } else {
            self.five_parts[size][antennas].get(at)
        };
        limit.copied().unwrap_or(0)
    }
}

type By<const CHANNELS: usize, const WIDTHS: usize> = [[[[[i8; CHANNELS]; 2]; 3]; 2]; WIDTHS];

fn put<const C: usize, const W: usize>(all: &mut By<C, W>, place: [usize; 5], power: u8) -> bool {
    let [width, antennas, kind, aimed, channel] = place;
    let one = all.get_mut(width).and_then(|one| one.get_mut(antennas));
    let one = one.and_then(|one| one.get_mut(kind)?.get_mut(aimed)?.get_mut(channel));
    one.is_some_and(|one| {
        *one = power as i8;
        true
    })
}

fn of<const C: usize, const W: usize>(all: &By<C, W>, place: [usize; 5]) -> Option<i8> {
    let [width, antennas, kind, aimed, channel] = place;
    let one = all.get(width)?.get(antennas)?.get(kind)?.get(aimed)?;
    one.get(channel).copied()
}

fn put_part<const C: usize>(all: &mut [[[i8; C]; 2]; PARTS], one: &[u8; 5]) -> bool {
    let &[size, antennas, country, channel, power] = one;
    if country != EVERYWHERE {
        return true;
    }
    // The bigger pieces are of later chips.
    let Some(size) = all.get_mut(usize::from(size)) else {
        return true;
    };
    let one = size.get_mut(usize::from(antennas));
    one.and_then(|one| one.get_mut(usize::from(channel)))
        .is_some_and(|one| {
            *one = power as i8;
            true
        })
}

/// Where the channel with that number in the middle is in the lists.
fn place_of(channel: u8) -> Option<usize> {
    let at = match channel {
        1..=14 => channel - 1,
        36..=64 => (channel - 36) / 2,
        100..=144 => (channel - 100) / 2 + 15,
        149..=177 => (channel - 149) / 2 + 38,
        _ => return None,
    };
    Some(at.into())
}

#[derive(Clone, Copy)]
struct List<'a> {
    each: usize,
    body: &'a [u8],
}

impl List<'_> {
    /// Each one of its notes, which may be shorter or longer than what is known of them: what is missing
    /// is 0, and those with something more are not for this.
    fn each<const N: usize>(self, mut take: impl FnMut(&[u8; N]) -> bool) -> bool {
        self.body.chunks_exact(self.each).all(|one| {
            let mut note = [0; N];
            let size = N.min(one.len());
            note[..size].copy_from_slice(&one[..size]);
            let has_more = one[size..].iter().any(|&byte| byte != 0);
            has_more || take(&note)
        })
    }
}

/// The last one of the board, or else the last one of those for all of them.
fn choose<'a>(elements: &[Element<'a>], kind: u32, board: u8) -> Option<List<'a>> {
    const USUAL: u8 = 0;
    let of = |board: u8| {
        let is_it = |one: &&Element| one.kind == kind && one.only_for == 0 && one.about[2] == board;
        elements.iter().rfind(is_it)
    };
    let one = of(board).or_else(|| of(USUAL))?;
    let each = usize::from(one.about[3]);
    let count = u32::from_le_bytes(*one.about.last_chunk()?);
    let size = each.checked_mul(count as usize)?;
    let body = one.body.get(..size).filter(|_| each != 0)?;
    Some(List { each, body })
}

impl<L: Link> Card<L> {
    /// What the chip counts are halves of decibel, and the lists, quarters.
    pub fn scale(&self, power: i8) -> u8 {
        (power >> (self.chip.txpwr_factor_rf - self.chip.txpwr_factor_mac)) as u8
    }

    /// How strongly it can be sent in a channel, in halves of decibel.
    pub fn allowed(
        &self,
        band: u8,
        width: u8,
        antennas: u8,
        kind: u8,
        aimed: u8,
        channel: u8,
    ) -> i8 {
        let place = [width, antennas, kind, aimed].map(usize::from);
        self.scale(self.powers.limit(band.into(), place, channel)) as i8
    }

    pub fn power_write(&mut self, _band: u8, at: u32, value: u32) -> Done<L, i32> {
        self.write(at, value)?;
        Ok(0)
    }

    pub fn power_set(&mut self, _band: u8, at: u32, mask: u32, value: u32) -> Done<L, i32> {
        self.set(at, mask, value)?;
        Ok(0)
    }

    /// Writes several, four in each register.
    pub fn power_list(&mut self, start: u32, list: &[i8]) -> Done<L> {
        for (at, four) in (start..).step_by(4).zip(list.as_chunks::<4>().0) {
            let four = four.map(|one| self.scale(one));
            self.write(at, u32::from_le_bytes(four))?;
        }
        Ok(())
    }

    pub fn power_band(&self) -> usize {
        (self.channel.band_type as usize).min(BANDS - 1)
    }

    /// How much is added to each kind of speed.
    pub fn power_offset_list(&self) -> [i8; 8] {
        self.powers.by_speed[self.power_band()].offset
    }

    pub fn power_by_rate(&mut self) -> Done<L> {
        const FASTER: usize = 12;
        let band = self.power_band();
        let old = self.powers.by_speed[0].old;
        let speeds = self.powers.by_speed[band];
        let mut at = R_AX_PWR_BY_RATE;
        for antennas in 0..usize::from(self.chip.rf_path_num) {
            let mut list = [0; 28];
            let mut count = 0;
            let mut add = |some: &[i8]| {
                list[count..count + some.len()].copy_from_slice(some);
                count += some.len();
            };
            if antennas == 0 {
                add(&old);
                add(&speeds.usual);
            }
            add(&speeds.faster[antennas][..FASTER]);
            add(&speeds.doubled[antennas]);
            self.power_list(at, &list[..count])?;
            at += count as u32;
        }
        Ok(())
    }

    pub fn power_offsets(&mut self) -> Done<L> {
        const COUNT: usize = 5;
        let offsets = self.power_offset_list();
        let mut value = 0;
        for (at, offset) in offsets[..COUNT].iter().enumerate() {
            value |= u32::from(self.scale(*offset) & 0xF) << (4 * at);
        }
        self.set(R_AX_PWR_RATE_OFST_CTRL, 0xF_FFFF, value)
    }

    pub fn power_limits(&mut self) -> Done<L> {
        for antennas in 0..usize::from(self.chip.rf_path_num) {
            let list = self.limits(antennas);
            self.power_list(R_AX_PWR_LMT + (antennas * LIMITS) as u32, &list)?;
        }
        Ok(())
    }

    pub fn limits(&self, antennas: usize) -> [i8; LIMITS] {
        const OLD: usize = RTW89_RS_CCK as usize;
        const USUAL: usize = RTW89_RS_OFDM as usize;
        const FASTER: usize = RTW89_RS_MCS as usize;
        // Where each one goes.
        const OLD_20: usize = 0;
        const OLD_40: usize = 1;
        const USUAL_20: usize = 2;
        const FASTER_20: usize = 3;
        const FASTER_40: usize = 11;
        const FASTER_80: usize = 15;
        const BETWEEN: usize = 18;
        let channel = self.channel;
        let (own, middle, band) = (channel.primary_channel, channel.channel, channel.band_type);
        let mut list = [0; LIMITS];
        for aimed in 0..2 {
            let limit = |width: usize, kind: usize, channel: u8| {
                self.powers
                    .limit(band, [width, antennas, kind, aimed], channel)
            };
            let mut put = |place: usize, limit: i8| list[place * 2 + aimed] = limit;
            match channel.band_width {
                RTW89_CHANNEL_WIDTH_80 => {
                    put(USUAL_20, limit(0, USUAL, own));
                    for (at, channel) in [middle - 6, middle - 2, middle + 2, middle + 6]
                        .into_iter()
                        .enumerate()
                    {
                        put(FASTER_20 + at, limit(0, FASTER, channel));
                    }
                    let halves = [middle - 4, middle + 4].map(|one| limit(1, FASTER, one));
                    put(FASTER_40, halves[0]);
                    put(FASTER_40 + 1, halves[1]);
                    put(FASTER_80, limit(2, FASTER, middle));
                    put(BETWEEN, halves[0].min(halves[1]));
                }
                RTW89_CHANNEL_WIDTH_40 => {
                    put(OLD_20, limit(0, OLD, middle - 2));
                    put(OLD_40, limit(1, OLD, middle));
                    put(USUAL_20, limit(0, USUAL, own));
                    put(FASTER_20, limit(0, FASTER, middle - 2));
                    put(FASTER_20 + 1, limit(0, FASTER, middle + 2));
                    put(FASTER_40, limit(1, FASTER, middle));
                }
                _ => {
                    put(OLD_20, limit(0, OLD, middle));
                    put(OLD_40, limit(1, OLD, middle));
                    put(USUAL_20, limit(0, USUAL, middle));
                    put(FASTER_20, limit(0, FASTER, middle));
                }
            }
        }
        list
    }

    pub fn power_limits_by_part(&mut self) -> Done<L> {
        const EACH: usize = 8;
        const LIST: usize = 3 * EACH;
        for antennas in 0..usize::from(self.chip.rf_path_num) {
            let list: [i8; LIST] = self.limits_by_part(antennas, EACH);
            self.power_list(R_AX_PWR_RU_LMT + (antennas * LIST) as u32, &list)?;
        }
        Ok(())
    }

    /// The limits of the pieces of each size, with so many places for each one.
    pub fn limits_by_part<const N: usize>(&self, antennas: usize, each: usize) -> [i8; N] {
        let channel = self.channel;
        let middle = channel.channel;
        let places: &[u8] = match channel.band_width {
            RTW89_CHANNEL_WIDTH_80 => &[middle - 6, middle - 2, middle + 2, middle + 6],
            RTW89_CHANNEL_WIDTH_40 => &[middle - 2, middle + 2],
            _ => &[middle],
        };
        let limit = |at: usize| {
            let place = places.get(at % each)?;
            let powers = &self.powers;
            Some(powers.part_limit(channel.band_type, at / each, antennas, *place))
        };
        core::array::from_fn(|at| limit(at).unwrap_or(0))
    }

    /// How the signal is smoothed so that it does not disturb the channels next to it.
    pub fn tx_shape(&self, band: u8, kind: u8) -> u8 {
        let kind = usize::from(kind).min(1);
        let shape = self.powers.shape.get(usize::from(band));
        shape.map_or(0, |shape| shape[kind])
    }
}

const LIMITS: usize = 40;
