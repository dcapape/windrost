//! The frames, as the chips give them and take them.

use crate::fuse::Hears;
use alloc::vec::Vec;

/// A speed, as it is said to the chip: which one, how wide, whether it has the short pause and of which
/// kind.
pub(crate) mod speed {
    use wifi_card::wide::Width;

    /// With 802.11ac, the number of antennas less one goes in the upper bits.
    pub const NUMBER: u16 = 0x3F;
    /// The good correction of errors.
    pub const CORRECTION: u16 = 1 << 6;
    pub const SHORT_PAUSE: u16 = 1 << 9;
    pub const KIND: u16 = 0b111 << 13;
    /// Those of 802.11b.
    pub const OLDEST: u16 = 0 << 13;
    /// Those of 802.11a and 802.11g.
    pub const OLD: u16 = 1 << 13;
    /// Those of 802.11n.
    pub const FASTER: u16 = 2 << 13;
    /// And those of 802.11ac.
    pub const FASTEST: u16 = 4 << 13;
    /// Added to those of 802.11b, they are announced in the short way.
    pub const SHORT_START: u16 = 1 << 3;
    /// How much is added for the second antenna with 802.11ac.
    pub const SECOND: u16 = 1 << 4;

    /// The speed with which it tries again after this one.
    pub fn next(speed: u16) -> u16 {
        const SECOND_ANTENNA: u16 = 8;
        match (speed & KIND, speed & NUMBER) {
            (_, 0) => speed,
            (FASTER, SECOND_ANTENNA) => speed - SECOND_ANTENNA,
            (FASTEST, number) if number & 0xF == 0 => speed - SECOND,
            _ => speed - 1,
        }
    }

    /// The one that has that place among those that a network says.
    pub fn legacy(place: u8) -> u16 {
        match place {
            0..4 => OLDEST | u16::from(place),
            _ => OLD | u16::from(place - 4),
        }
    }

    pub fn wide(width: Width) -> u16 {
        match width {
            Width::Twenty => 0,
            Width::Forty => 1 << 7,
            Width::Eighty => 2 << 7,
        }
    }
}

/// How long a frame takes in the air, in microseconds.
pub(crate) fn lasts(speed: u16, size: usize) -> u32 {
    /// How many thirds of a bit each part of the channel carries, with 20 MHz.
    const EACH: [u32; 10] = [78, 156, 234, 312, 468, 624, 702, 780, 936, 1040];
    const OLD: [u32; 8] = [24, 36, 48, 72, 96, 144, 192, 216];
    const OLDEST: [u32; 4] = [2, 4, 11, 22];
    let bits = size as u32 * 8;
    let number = usize::from(speed & speed::NUMBER);
    let (which, antennas) = match speed & speed::KIND {
        speed::OLDEST => return 10 + 144 + 48 + bits * 2 / OLDEST[number & 3],
        speed::OLD => return 36 + (bits + 22).div_ceil(OLD[number & 7]) * 4,
        speed::FASTER => (number & 7, number as u32 / 8 + 1),
        _ => ((number & 0xF).min(9), number as u32 / 16 + 1),
    };
    // How many parts there are that carry something, by halves.
    let parts = [26, 54, 117, 117][usize::from(speed >> 7 & 0b11)];
    let symbols = (bits + 22).div_ceil(EACH[which] * parts / 26 * antennas / 3);
    let time = if speed & speed::SHORT_PAUSE != 0 {
        (symbols * 18).div_ceil(5)
    } else {
        symbols * 4
    };
    40 + 4 * antennas + time
}

/// How much goes before each frame that is sent, and before each one that arrives.
const ABOUT: usize = 20;
const BEFORE: usize = 32;

/// How the frames of a row are sent.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Row {
    /// How many at most.
    pub size: u16,
    /// How much time the network needs between two.
    pub pause: u8,
}

/// What is known of a frame that goes out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Manner {
    pub speed: u16,
    pub row: Option<Row>,
    /// Which one of those that the chip knows is going to answer.
    pub to: u8,
    /// To recognise what the chip says of it afterwards, or 0 if it does not have to say anything.
    pub tag: u8,
}

/// How much is missing for a multiple of four.
fn missing(size: usize) -> usize {
    size.wrapping_neg() & 0b11
}

/// What goes before the frame, and the frame with what is missing in the middle of it. `size` is that of
/// its header, and `version`, that of the chip.
pub(crate) fn write(
    frame: &[u8],
    size: usize,
    manner: Manner,
    version: u16,
) -> ([u8; ABOUT], Vec<u8>) {
    const IS_IN_ROW: u8 = 1 << 4;
    const IS_ANSWERED: u8 = 1 << 0;
    /// With which antennas and how they are joined, when both send the same.
    const BOTH: u8 = 0x13;
    const BOTH_OLD: u8 = 0x93;
    let mut about = [0; ABOUT];
    if let Some(row) = manner.row {
        /// 4 µs. The chip does not manage with less.
        const SHORTEST: u8 = 5;
        const MOST: u16 = 64;
        about[0] = IS_IN_ROW | row.pause.clamp(SHORTEST, 7) << 5;
        about[4] = (row.size.clamp(1, MOST) - 1) as u8;
        about[4] <<= 2;
    }
    about[2..4].copy_from_slice(&manner.speed.to_le_bytes());
    let is_for_many = frame.get(4).is_some_and(|byte| byte & 1 != 0);
    if !is_for_many {
        about[4] |= IS_ANSWERED;
    }
    about[5] = manner.to;
    about[6..8].copy_from_slice(&(frame.len() as u16).to_le_bytes());
    let is_old = matches!(manner.speed & speed::KIND, speed::OLDEST | speed::OLD);
    about[17] = match version {
        version::FOURTH.. => BOTH,
        version::THIRD.. if is_old => BOTH_OLD,
        _ => 0,
    };
    about[19] = manner.tag;

    let (header, body) = frame.split_at(size.min(frame.len()));
    let mut whole = Vec::with_capacity(frame.len() + 2);
    whole.extend(header);
    if !body.is_empty() {
        whole.resize(header.len() + missing(header.len()), 0);
    }
    whole.extend(body);
    (about, whole)
}

/// The versions of the chip from which something changes.
pub(crate) mod version {
    pub const THIRD: u16 = 0x22;
    pub const FOURTH: u16 = 0x33;
}

/// A frame that has arrived.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Arrival {
    pub frame: Vec<u8>,
    /// How strongly the best antenna heard it, if any says it.
    pub signal: Option<i8>,
}

/// `None` if it is not a frame, or if it arrived broken.
pub(crate) fn read(packet: &[u8], hears: &Hears) -> Option<Arrival> {
    const IS_BROKEN: u32 = 1 << 8;
    const HAS_MISSING: u32 = 1 << 14;
    /// Somebody would have to have told the chip a key.
    const WAS_OPENED: u32 = 1 << 16;
    let word = |at: usize| Some(u32::from_le_bytes(*packet.get(at..)?.first_chunk()?));
    let (about, how) = (word(0)?, word(4)?);
    if about & (IS_BROKEN | WAS_OPENED) != 0 {
        return None;
    }
    let length = (how >> 16) as usize & 0x3FFF;
    let body = packet.get(BEFORE..)?;
    const IS_CONTROL: u8 = 0x04;
    let header = match body.first()? & 0x0C {
        // Those are shorter than the others, and have nothing in the middle.
        IS_CONTROL => length,
        _ => wifi_card::air::header(body)?,
    };
    let skipped = match about & HAS_MISSING {
        0 => 0,
        _ => 2,
    };
    let mut frame = Vec::from(body.get(..header.min(length))?);
    if length > header {
        frame.extend(body.get(header + skipped..length + skipped)?);
    }
    let heard = word(12)?.to_le_bytes();
    let antennas = if hears.is_single { 1 } else { 2 };
    let all = heard.into_iter().zip(hears.offsets).take(antennas);
    let all = all.filter(|&(heard, _)| heard != 0);
    let all = all.map(|(heard, more)| i32::from(heard as i8) + more - hears.gain);
    Some(Arrival {
        frame,
        signal: all.max().map(|signal| signal.clamp(-128, 0) as i8),
    })
}

/// What became of a frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Outcome {
    pub tag: u8,
    pub is_sent: bool,
    /// It went in a row with others, and what is said is of one of them.
    pub is_in_row: bool,
    /// The speed of the last time that it was tried.
    pub speed: u16,
}

impl Outcome {
    /// `None` if there is nothing to be said. `more` has to be read first.
    pub fn read(value: u32, more: u32) -> Option<Self> {
        let is_there = value & 1 != 0 && value != !0;
        let mut speed = (value >> 16) as u16;
        if speed & speed::KIND == speed::OLDEST {
            speed &= !speed::SHORT_START;
        }
        is_there.then_some(Self {
            tag: (more >> 8) as u8,
            is_sent: value & 1 << 5 != 0,
            is_in_row: value & 1 << 6 != 0,
            speed: speed & (speed::KIND | speed::NUMBER),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wifi_card::wide::Width;

    /// A frame of data with a priority, so that its header is not a multiple of four.
    fn frame(size: usize) -> Vec<u8> {
        let mut frame = alloc::vec![0; 26];
        frame[0] = 0x88;
        frame.extend((0..size).map(|at| at as u8));
        frame
    }

    #[test]
    fn what_goes_out() {
        let manner = Manner {
            speed: speed::FASTEST | speed::SHORT_PAUSE | 2 << 7 | 0x19,
            row: Some(Row { size: 64, pause: 0 }),
            to: 1,
            tag: 0x85,
        };
        let (about, whole) = write(&frame(5), 26, manner, version::FOURTH);
        let expected = [
            [0xB0, 0, 0x19, 0x83],
            [0xFD, 1, 31, 0],
            [0; 4],
            [0; 4],
            [0, 0x13, 0, 0x85],
        ];
        assert_eq!(about, *expected.as_flattened());
        assert_eq!(whole.len(), 33);
        assert_eq!(whole[26..], [0, 0, 0, 1, 2, 3, 4]);

        let manner = Manner {
            speed: speed::OLD,
            row: None,
            to: 0xFF,
            tag: 0,
        };
        let (about, _) = write(&frame(0), 26, manner, version::THIRD);
        assert_eq!((about[0], about[4], about[17]), (0, 1, 0x93));
        let (about, _) = write(&frame(0), 26, manner, 0x11);
        assert_eq!(about[17], 0);
    }

    #[test]
    fn how_long_they_last() {
        // 1500 bytes at 6, 54, 65 and 433 Mb/s.
        let old = |number| lasts(speed::OLD | number, 1500) - 36;
        assert_eq!((old(0), old(7)), (2004, 224));
        assert_eq!(lasts(speed::FASTER | 7, 1500) - 44, 188);
        let wide = speed::FASTEST | speed::wide(Width::Eighty) | speed::SHORT_PAUSE | 9;
        assert_eq!(lasts(wide, 1500) - 44, 29);
        for speed in 0..=u16::MAX {
            assert!(lasts(speed, 1500) > 0);
        }
    }

    #[test]
    fn every_speed_ends_somewhere() {
        for speed in 0..=u16::MAX {
            let mut now = speed;
            let steps = (0..64).take_while(|_| {
                let next = speed::next(now);
                core::mem::replace(&mut now, next) != next
            });
            assert!(steps.count() < 64, "{speed:#x}");
        }
        assert_eq!(speed::next(speed::FASTEST | 0x10), speed::FASTEST);
        assert_eq!(speed::next(speed::FASTER | 8), speed::FASTER);
    }
}
