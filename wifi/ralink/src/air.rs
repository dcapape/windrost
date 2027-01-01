//! The frames, as the chips of the RT2800 family give them and take them.

use crate::link::Way;
use crate::model::Kind;
use alloc::vec::Vec;

/// A speed, as it is said to the chip: which one, whether it has the short pause and of which kind.
pub(crate) mod speed {
    pub const NUMBER: u16 = 0x7F;
    pub const SHORT_PAUSE: u16 = 1 << 8;
    pub const KIND: u16 = 0b11 << 14;
    /// Those of 802.11b.
    pub const OLDEST: u16 = 0 << 14;
    /// Those of 802.11a and 802.11g.
    pub const OLD: u16 = 1 << 14;
    /// Those of 802.11n.
    pub const FASTER: u16 = 2 << 14;
    /// Added to those of 802.11b, they are announced in the short way.
    pub const SHORT_START: u16 = 1 << 3;

    /// The speed with which it tries again after this one.
    pub fn next(speed: u16) -> u16 {
        const SECOND_ANTENNA: u16 = 8;
        match speed & NUMBER {
            0 => speed,
            SECOND_ANTENNA if speed & KIND == FASTER => speed,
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
}

/// How long a frame takes in the air, in microseconds.
pub(crate) fn lasts(speed: u16, size: usize, has_short_pause: bool) -> u32 {
    const EACH: [u32; 8] = [26, 52, 78, 104, 156, 208, 234, 260];
    const OLD: [u32; 8] = [24, 36, 48, 72, 96, 144, 192, 216];
    const OLDEST: [u32; 4] = [2, 4, 11, 22];
    let bits = size as u32 * 8;
    let number = usize::from(speed & speed::NUMBER);
    match speed & speed::KIND {
        speed::OLDEST => 10 + 144 + 48 + bits * 2 / OLDEST[number & 3],
        speed::OLD => 36 + (bits + 22).div_ceil(OLD[number & 7]) * 4,
        _ => {
            let streams = number as u32 / 8 + 1;
            let symbols = (bits + 22).div_ceil(EACH[number & 7] * streams);
            let time = if has_short_pause {
                (symbols * 18).div_ceil(5)
            } else {
                symbols * 4
            };
            36 + 4 * streams + time
        }
    }
}

/// How much goes before each frame that is sent.
pub(crate) const fn about(kind: Kind) -> usize {
    match kind {
        Kind::Rt5592 => 20,
        _ => 16,
    }
}

/// And before each one that arrives.
const fn before(kind: Kind) -> usize {
    match kind {
        Kind::Rt5592 => 24,
        _ => 16,
    }
}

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

/// What goes before the frame, and the frame with what is missing in the middle of it and at the end.
/// `size` is that of its header.
pub(crate) fn write(
    frame: &[u8],
    size: usize,
    manner: Manner,
    (kind, way): (Kind, Way),
) -> (Vec<u8>, Vec<u8>) {
    const IS_IN_ROW: u32 = 1 << 4;
    const GOES_ALONE: u32 = 0b11 << 8;
    const IS_ANSWERED: u32 = 1 << 0;
    const IS_DATA: u8 = 0x08;
    let is_for_many = frame[4] & 1 != 0;
    let mut first = u32::from(manner.speed) << 16;
    if frame[0] & 0x0C != IS_DATA {
        first |= GOES_ALONE;
    }
    let mut second = u32::from(manner.to) << 8
        | (frame.len() as u32 & 0xFFF) << 16
        | u32::from(manner.tag & 0xF) << 28;
    if !is_for_many {
        second |= IS_ANSWERED;
    }
    if let Some(row) = manner.row {
        const MOST: u16 = 8;
        first |= IS_IN_ROW | u32::from(row.pause & 7) << 5;
        second |= u32::from(row.size.clamp(1, MOST) - 1) << 2;
    }
    let mut before = Vec::new();
    let mut words = [0; 6];
    let words = &mut words[..=about(kind) / 4];
    (words[1], words[2]) = (first, second);

    let (header, body) = frame.split_at(size);
    let mut whole = Vec::with_capacity(frame.len() + 8);
    whole.extend(header);
    if !body.is_empty() {
        whole.resize(size + missing(size), 0);
    }
    whole.extend(body);
    match way {
        Way::Usb => {
            const HAS_NUMBER: u32 = 1 << 24;
            const USUAL: u32 = 2 << 25;
            const END: usize = 4;
            whole.resize(whole.len() + missing(whole.len()), 0);
            words[0] = (about(kind) + whole.len()) as u32 | HAS_NUMBER | USUAL;
            whole.resize(whole.len() + END, 0);
            before.extend(words.iter().flat_map(|word| word.to_le_bytes()));
        }
        Way::Pci => before.extend(words[1..].iter().flat_map(|word| word.to_le_bytes())),
    }
    (before, whole)
}

/// A frame that has arrived.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Arrival {
    pub frame: Vec<u8>,
    /// What each antenna says of how strongly it was heard. The more, the weaker, and nothing if it did
    /// not hear it.
    pub heard: [u8; 3],
}

/// `None` if it is not a frame, or if it arrived broken.
pub(crate) fn read(packet: &[u8], kind: Kind) -> Option<Arrival> {
    const LARGEST: usize = 3840;
    const IS_BROKEN: u32 = 1 << 8;
    const HAS_MISSING: u32 = 1 << 14;
    let word = |all: &[u8], at: usize| {
        let four = all.get(at..)?.first_chunk()?;
        Some(u32::from_le_bytes(*four))
    };
    let size = word(packet, 0)? as usize & 0xFFFF;
    if size == 0 || size > LARGEST {
        return None;
    }
    let rest = packet.get(4..)?;
    let about = word(rest, size)?;
    if about & IS_BROKEN != 0 {
        return None;
    }
    let all = &rest[..size];
    let length = (word(all, 0)? >> 16) as usize & 0xFFF;
    let [a, b, c, _] = word(all, 8)?.to_le_bytes();
    let body = all.get(before(kind)..)?;
    const IS_CONTROL: u8 = 0x04;
    let header = match body.first()? & 0x0C {
        // Those are shorter than the others, and have nothing in the middle.
        IS_CONTROL => length,
        _ => wifi_card::air::header(body)?,
    };
    let skipped = match about & HAS_MISSING {
        0 => 0,
        _ => missing(header),
    };
    let mut frame = Vec::from(body.get(..header.min(length))?);
    if length > header {
        frame.extend(body.get(header + skipped..length + skipped)?);
    }
    Some(Arrival {
        frame,
        heard: [a, b, c],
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
    /// `None` if there is nothing to be said.
    pub fn read(value: u32) -> Option<Self> {
        let is_there = value & 1 != 0 && value != !0;
        let mut speed = (value >> 16) as u16;
        if speed & speed::KIND == speed::OLDEST {
            speed &= !speed::SHORT_START;
        }
        is_there.then_some(Self {
            tag: (value >> 1) as u8 & 0xF,
            is_sent: value & 1 << 5 != 0,
            is_in_row: value & 1 << 6 != 0,
            speed: speed & (speed::KIND | speed::NUMBER),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of data with a priority, so that its header is not a multiple of four.
    fn frame(size: usize) -> Vec<u8> {
        let mut frame = alloc::vec![0; 26];
        frame[0] = 0x88;
        frame.extend((0..size).map(|at| at as u8));
        frame
    }

    #[test]
    fn what_goes_out() {
        let row = Row { size: 64, pause: 5 };
        let manner = Manner {
            speed: speed::FASTER | speed::SHORT_PAUSE | 15,
            row: Some(row),
            to: 33,
            tag: 0b0110,
        };
        for kind in [Kind::Rt3070, Kind::Rt5592] {
            let (before, whole) = write(&frame(5), 26, manner, (kind, Way::Usb));
            let about = about(kind);
            assert_eq!(before.len(), 4 + about);
            // The header, two that are missing, the body, three more, and the end.
            assert_eq!(whole.len(), 26 + 2 + 5 + 3 + 4);
            assert_eq!(whole[26..33], [0, 0, 0, 1, 2, 3, 4]);
            let word = |at: usize| u32::from_le_bytes(*before[at..].first_chunk().unwrap());
            assert_eq!(word(0), 0x0500_0000 | (about + 36) as u32);
            assert_eq!(word(4), 0x810F_00B0);
            assert_eq!(word(8), 0x601F_211D);
            assert!(before[12..].iter().all(|&byte| byte == 0));
            let (before, whole) = write(&frame(5), 26, manner, (kind, Way::Pci));
            assert_eq!((before.len(), whole.len()), (about, 33));
        }
    }

    #[test]
    fn a_header_alone_is_not_filled() {
        let manner = Manner {
            speed: 0,
            row: None,
            to: 0,
            tag: 0,
        };
        let way = (Kind::Rt3070, Way::Usb);
        let (_, whole) = write(&frame(0), 26, manner, way);
        assert_eq!(whole.len(), 28 + 4);
    }

    #[test]
    fn how_long_they_last() {
        let lasts = |speed| lasts(speed, 1500, false);
        assert_eq!(lasts(speed::OLDEST), 202 + 12000);
        assert_eq!(lasts(speed::OLD | 7), 36 + 56 * 4);
        assert_eq!(lasts(speed::FASTER | 7), 40 + 47 * 4);
        assert!(lasts(speed::FASTER | 15) < lasts(speed::FASTER | 7));
    }
}
