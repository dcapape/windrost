//! How strongly the frames arrive. The chip says it apart, just after them.

const HEADER: usize = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Signal {
    /// On average, and in each radio: 110 dB more than it is, and twice as much.
    pub average: u8,
    pub radios: [u8; 2],
    /// How much the frequency of the other one differs, if it has been able to measure it.
    pub drift: Option<i16>,
}

impl Signal {
    /// In dBm, with the radio that hears best.
    pub fn strength(&self) -> i8 {
        const LEAST: i16 = 110;
        let best = self.radios[0].max(self.radios[1]);
        (i16::from(best >> 1) - LEAST).clamp(-128, 0) as i8
    }
}

pub(crate) fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

/// What it says of how it arrived, after what it says of those to whom it was sent.
fn after_users(all: &[u8]) -> Option<&[u8]> {
    const USERS_MOST: usize = 4;
    const EACH: usize = 4;
    const COUNTS: u32 = 1 << 29;
    const COUNTS_SIZE: usize = 96;
    let (first, second) = (word(all, 0)?, word(all, 4)?);
    let users = (first & 0xF) as usize;
    if users > USERS_MOST {
        return None;
    }
    let counts = if first & COUNTS != 0 { COUNTS_SIZE } else { 0 };
    let start = (second >> 16 & 0xFF) as usize * 8;
    all.get(HEADER + users.next_multiple_of(2) * EACH + counts + start..)
}

/// How long each of the things that it can say is. The others say it themselves, and one of them is
/// nothing.
fn size(kind: usize, said: u32) -> usize {
    const VARIES: u8 = 0xFF;
    const SIZES: [u8; 32] = [
        16, 32, 24, 24, 8, 8, 8, 8, VARIES, 8, VARIES, 176, VARIES, VARIES, VARIES, VARIES, VARIES,
        VARIES, 16, 24, VARIES, VARIES, VARIES, 0, 24, 24, 24, 24, 32, 32, 32, 32,
    ];
    match SIZES[kind & 31] {
        VARIES => (said >> 5 & 0x7F) as usize * 8,
        size => size.into(),
    }
}

/// `has_users` is whether it also says to whom it was sent; `is_measured_first`, where the chip
/// measures the frequency.
pub(crate) fn read(all: &[u8], has_users: bool, is_measured_first: bool) -> Option<Signal> {
    const IS_VALID: u32 = 1 << 7;
    /// The first ones say nothing of a frame.
    const FIRST_OF_FRAME: u32 = 11;
    const HAS_SECOND: u32 = 1 << 5;
    const OF_OFDM: usize = 1;
    let all = if has_users { after_users(all)? } else { all };
    let (first, second) = (word(all, 0)?, word(all, 4)?);
    if first & IS_VALID == 0 || (first >> 8 & 0xFF) as usize * 8 != all.len() {
        return None;
    }
    let mut signal = Signal {
        average: (first >> 24) as u8,
        radios: [second as u8, (second >> 8) as u8],
        drift: None,
    };
    if first & 0x1F < FIRST_OF_FRAME {
        return Some(signal);
    }
    let mut at = match first & HAS_SECOND {
        0 => HEADER,
        _ => HEADER * 2,
    };
    while let Some(said) = word(all, at) {
        let kind = (said & 0x1F) as usize;
        let size = size(kind, said);
        if size == 0 || at + size > all.len() {
            break;
        }
        if kind == OF_OFDM {
            let measured = word(all, at + 4)?;
            // It has a sign, and 12 bits.
            let place = if is_measured_first { 12 } else { 0 };
            signal.drift = Some(((measured << place) as i32 >> 20) as i16);
        }
        at += size;
    }
    Some(signal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    #[test]
    fn what_it_says_of_a_frame() {
        // One user, with its hole; then the header, one of 32 bytes and one of 8.
        let first = 100 << 24 | 6 << 8 | 1 << 7 | 12;
        let mut words = Vec::from([1, 0, 0x11, 0, first, 0x6478]);
        words.extend([1, 0xFFE0_0500, 0, 0, 0, 0, 0, 0, 4, 0]);
        let all = bytes(&words);
        let signal = read(&all, true, false).unwrap();
        assert_eq!((signal.average, signal.radios), (100, [0x78, 0x64]));
        assert_eq!((signal.strength(), signal.drift), (-50, Some(-2)));
        assert_eq!(read(&all, true, true).unwrap().drift, Some(5));
        assert_eq!(read(&all[16..], false, false), Some(signal));
        for size in 0..all.len() {
            assert_eq!(read(&all[..size], true, false), None, "{size}");
        }
    }

    #[test]
    fn nothing_that_comes_breaks_it() {
        for size in 0..99 {
            for byte in 0..=255 {
                read(&alloc::vec![byte; size], byte & 1 == 0, false);
            }
        }
    }
}
