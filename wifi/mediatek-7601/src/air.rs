//! The frames, as the chip gives them and takes them.

use alloc::vec::Vec;

/// A speed, as it is said to the chip: which one, whether it has the short pause and of which kind.
pub(crate) mod speed {
    pub const NUMBER: u16 = 0x3F;
    pub const SHORT_PAUSE: u16 = 1 << 8;
    pub const KIND: u16 = 0b11 << 14;
    /// Those of 802.11b.
    pub const OLDEST: u16 = 0 << 14;
    /// Those of 802.11g.
    pub const OLD: u16 = 1 << 14;
    /// Those of 802.11n.
    pub const FASTER: u16 = 2 << 14;
    /// Added to those of 802.11b, they are announced in the short way.
    pub const SHORT_START: u16 = 1 << 3;

    /// The speed with which it tries again after this one.
    pub fn next(speed: u16) -> u16 {
        match speed & NUMBER {
            0 => speed,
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
pub(crate) fn lasts(speed: u16, size: usize) -> u32 {
    /// How many bits each part of it carries.
    const FASTER: [u32; 8] = [26, 52, 78, 104, 156, 208, 234, 260];
    const OLD: [u32; 8] = [24, 36, 48, 72, 96, 144, 192, 216];
    const OLDEST: [u32; 4] = [2, 4, 11, 22];
    let bits = size as u32 * 8;
    let number = usize::from(speed & speed::NUMBER);
    match speed & speed::KIND {
        speed::OLDEST => 10 + 144 + 48 + bits * 2 / OLDEST[number & 3],
        speed::OLD => 36 + (bits + 22).div_ceil(OLD[number & 7]) * 4,
        _ => {
            let symbols = (bits + 22).div_ceil(FASTER[number & 7]);
            let time = match speed & speed::SHORT_PAUSE {
                0 => symbols * 4,
                _ => (symbols * 18).div_ceil(5),
            };
            40 + time
        }
    }
}

/// How long the air is taken after a frame, until it has been answered. The answer goes with a speed of
/// the same kind that everyone has to know.
fn answer_lasts(speed: u16) -> u16 {
    const LONG: [u16; 4] = [314, 258, 223, 213];
    const SHORT: [u16; 4] = [314, 162, 127, 117];
    let number = speed & speed::NUMBER;
    match (speed & speed::KIND, number) {
        (speed::OLDEST, _) => {
            let all = match speed & speed::SHORT_START {
                0 => LONG,
                _ => SHORT,
            };
            all[usize::from(number & 3)]
        }
        // At 6, 12 and 24 Mb/s.
        (speed::OLD, 0 | 1) | (speed::FASTER, 0) => 60,
        (speed::OLD, 2 | 3) | (speed::FASTER, 1 | 2) => 48,
        _ => 44,
    }
}

/// How much goes before each frame that is sent, and before each one that arrives.
const ABOUT: usize = 20;
const BEFORE: usize = 28;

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
/// its header.
pub(crate) fn write(frame: &[u8], size: usize, manner: Manner) -> ([u8; ABOUT], Vec<u8>) {
    const IS_IN_ROW: u8 = 1 << 4;
    const GOES_ALONE: u8 = 3;
    const IS_ANSWERED: u8 = 1 << 0;
    /// Of the kinds of frames: those have something else where the time goes.
    const KIND: u8 = 0x0C;
    const IS_CONTROL: u8 = 0x04;
    let mut about = [0; ABOUT];
    if let Some(row) = manner.row {
        /// 4 µs.
        const SHORTEST: u8 = 5;
        const MOST: u16 = 64;
        about[0] = IS_IN_ROW | row.pause.clamp(SHORTEST, 7) << 5;
        about[4] = ((row.size.clamp(1, MOST) - 1) as u8) << 2;
    } else {
        about[1] = GOES_ALONE;
    }
    about[2..4].copy_from_slice(&manner.speed.to_le_bytes());
    let is_for_many = frame.get(4).is_some_and(|byte| byte & 1 != 0);
    if !is_for_many {
        about[4] |= IS_ANSWERED;
    }
    about[5] = manner.to;
    let length = frame.len() as u16 & 0xFFF | u16::from(manner.tag & 0xF) << 12;
    about[6..8].copy_from_slice(&length.to_le_bytes());

    let (header, body) = frame.split_at(size.min(frame.len()));
    let mut whole = Vec::with_capacity(frame.len() + 2);
    whole.extend(header);
    if !body.is_empty() {
        whole.resize(header.len() + missing(header.len()), 0);
    }
    whole.extend(body);
    if !is_for_many
        && let [kind, _, low, high, ..] = &mut whole[..]
        && *kind & KIND != IS_CONTROL
    {
        [*low, *high] = answer_lasts(manner.speed).to_le_bytes();
    }
    (about, whole)
}

/// A frame that has arrived.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Arrival {
    pub frame: Vec<u8>,
    /// What the chip says of how strongly it was heard: the more, the weaker.
    pub heard: u8,
}

/// `None` if it is not a frame, or if it arrived broken.
pub(crate) fn read(packet: &[u8]) -> Option<Arrival> {
    const IS_BROKEN: u32 = 1 << 8;
    const HAS_MISSING: u32 = 1 << 14;
    /// Somebody would have to have told the chip a key.
    const WAS_OPENED: u32 = 1 << 16;
    let about = u32::from_le_bytes(*packet.first_chunk()?);
    if about & (IS_BROKEN | WAS_OPENED) != 0 {
        return None;
    }
    let &[low, high] = packet.get(6..)?.first_chunk()?;
    let length = usize::from(u16::from_le_bytes([low, high]) & 0xFFF);
    let heard = *packet.get(12)?;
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
    Some(Arrival { frame, heard })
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
        let mut manner = Manner {
            speed: speed::FASTER | speed::SHORT_PAUSE | 7,
            row: Some(Row { size: 64, pause: 6 }),
            to: 1,
            tag: 0b0110,
        };
        let (about, whole) = write(&frame(5), 26, manner);
        let expected = [
            [0xD0, 0, 7, 0x81],
            [0xFD, 1, 31, 0x60],
            [0; 4],
            [0; 4],
            [0; 4],
        ];
        assert_eq!(about, *expected.as_flattened());
        assert_eq!(whole[..4], [0x88, 0, 44, 0]);
        assert_eq!(whole[26..], [0, 0, 0, 1, 2, 3, 4]);

        // On its own, and without a body.
        (manner.row, manner.tag, manner.speed) = (None, 0, speed::OLDEST);
        let (about, whole) = write(&frame(0), 26, manner);
        assert_eq!(about[..8], [0, 3, 0, 0, 1, 1, 26, 0]);
        assert_eq!(
            (whole.len(), &whole[2..4]),
            (26, &314_u16.to_le_bytes()[..])
        );

        // Nobody answers what is for everyone.
        let mut all = frame(0);
        all[4] = 0xFF;
        let (about, whole) = write(&all, 26, manner);
        assert_eq!((about[4], whole), (0, all));
        // What says something else there keeps it.
        let ends = [0xA4, 0, 5, 0xC0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(write(&ends, 16, manner).1, ends);
        for size in 0..6 {
            write(&ends[..size], 26, manner);
        }
    }

    #[test]
    fn how_long_they_last() {
        assert_eq!(lasts(speed::OLDEST, 1500), 202 + 12000);
        assert_eq!(lasts(speed::OLD | 7, 1500), 36 + 56 * 4);
        assert_eq!(lasts(speed::FASTER | 7, 1500), 40 + 47 * 4);
        for speed in 0..=u16::MAX {
            assert!(lasts(speed, 1500) > 0 && answer_lasts(speed) >= 44);
        }
        // At 5.5, 9, 18 and 48 Mb/s, and at 6.5, 13, 19.5 and 26.
        let old = [2, 2 | speed::SHORT_START, speed::OLD | 1, speed::OLD | 3];
        assert_eq!(old.map(answer_lasts), [223, 127, 60, 48]);
        let faster = [0, 1, 2, 3].map(|number| answer_lasts(speed::FASTER | number));
        assert_eq!(faster, [60, 48, 48, 44]);
    }
}
