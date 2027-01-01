//! How strongly the frames arrive at one of wifi 7. Each radio says it for the whole frame.

use crate::signal::{Signal, word};

const HEADER: usize = 8;

/// What it says of how it arrived, after what it says of those to whom it was sent.
fn after_users(all: &[u8]) -> Option<&[u8]> {
    const USERS_MOST: usize = 16;
    const EACH: usize = 4;
    const IS_WRONG: u32 = 1 << 27;
    const COUNTS: u32 = 1 << 29;
    const COUNTS_SIZE: usize = 128;
    let first = word(all, 0)?;
    let users = (first & 0x1F) as usize;
    if users > USERS_MOST || first & IS_WRONG != 0 {
        return None;
    }
    let counts = if first & COUNTS != 0 { COUNTS_SIZE } else { 0 };
    let start = (first >> 16 & 0xFF) as usize * 8;
    all.get(HEADER + users.next_multiple_of(2) * EACH + counts + start..)
}

/// How long each of the things that it can say is.
fn size(kind: usize, said: u32) -> usize {
    const VARIES: u8 = 0xFF;
    const SIZES: [u8; 32] = [
        32, 40, 24, 24, 8, 8, 8, 8, VARIES, 8, VARIES, 176, VARIES, VARIES, VARIES, VARIES, VARIES,
        VARIES, 88, 56, VARIES, VARIES, VARIES, 0, 24, 24, 24, 24, 32, 32, 32, 32,
    ];
    match SIZES[kind & 31] {
        VARIES => (said >> 5 & 0x7F) as usize * 8,
        size => size.into(),
    }
}

/// `speed` is that of the frame, and `is_for_us` if it was for this computer: of the others less is
/// said.
pub(crate) fn read(all: &[u8], speed: u16, is_for_us: bool) -> Option<Signal> {
    const IS_VALID: u32 = 1 << 7;
    /// The first ones say nothing of a frame.
    const FIRST_OF_FRAME: u32 = 11;
    const HAS_SECOND: u32 = 1 << 5;
    const OLD: usize = 0;
    const USUAL: usize = 1;
    const FIRST_USUAL: u16 = 4;
    // By width, from 5 MHz on: each doubling of the 20 MHz is 3 dB, in halves.
    const WIDER: [u8; 8] = [0, 0, 0, 6, 12, 18, 0, 0];
    let all = after_users(all)?;
    let (first, second) = (word(all, 0)?, word(all, 4)?);
    if first & IS_VALID == 0 || (first >> 8 & 0xFF) as usize * 8 + HEADER != all.len() {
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
    let (mut at, mut hears) = (HEADER, 0);
    let has_second = first & HAS_SECOND != 0;
    if has_second {
        hears = word(all, at)? >> 16 & 0x1F;
        at += HEADER;
    }
    let is_old = speed < FIRST_USUAL;
    while at < all.len() {
        let said = word(all, at)?;
        let kind = (said & 0x1F) as usize;
        let size = size(kind, said);
        if size == 0 || at + size > all.len() {
            return Some(signal);
        }
        if kind == OLD && is_for_us {
            if !has_second {
                hears = word(all, at + 12)? >> 28;
            }
            let strong = word(all, at + 16)?;
            signal.average = (said >> 8) as u8;
            signal.radios = [(strong >> 1) as u8, (strong >> 10) as u8];
        }
        if kind == USUAL {
            if !has_second {
                hears = said >> 28;
            }
            if !is_old && is_for_us {
                let wider = WIDER[(word(all, at + 20)? >> 29) as usize];
                let strong = word(all, at + 32)?;
                signal.average = (said >> 8) as u8;
                signal.radios = [(strong >> 4) as u8, (strong >> 16) as u8].map(|one| match one {
                    0 => 0,
                    one => one.saturating_add(wider),
                });
                let measured = word(all, at + 4)?;
                // It has a sign, and 12 bits.
                signal.drift = Some(((measured << 12) as i32 >> 20) as i16);
            }
        }
        at += size;
    }
    for (radio, strong) in signal.radios.iter_mut().enumerate() {
        if hears != 0 && hears & 1 << radio == 0 {
            *strong = 0;
        }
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

    /// One user, with its hole; the header, its second part, and what is said of a frame at 40 MHz.
    fn said(hears: u32) -> Vec<u8> {
        let first = 90 << 24 | 6 << 8 | 1 << 7 | 1 << 5 | 12;
        let mut words = Vec::from([1, 0, 0x11, 0, first, 0x5A5A, hears << 16, 0]);
        words.extend([100 << 8 | 1, 0xFFE << 8, 0, 0, 0, 3 << 29, 0, 0]);
        words.extend([0x60 << 16 | 0x70 << 4, 0]);
        bytes(&words)
    }

    #[test]
    fn what_it_says_of_a_frame() {
        let all = said(3);
        let signal = read(&all, 4, true).unwrap();
        assert_eq!((signal.average, signal.radios), (100, [0x76, 0x66]));
        assert_eq!((signal.strength(), signal.drift), (-51, Some(-2)));
        // One of its radios was not hearing.
        assert_eq!(read(&said(1), 4, true).unwrap().radios, [0x76, 0]);
        // Of those that are for others only the start counts.
        let other = read(&all, 4, false).unwrap();
        assert_eq!((other.average, other.drift), (90, None));
        for size in 0..all.len() {
            assert_eq!(read(&all[..size], 4, true), None, "{size}");
        }
    }

    #[test]
    fn nothing_that_comes_breaks_it() {
        for size in 0..199 {
            for byte in 0..=255 {
                read(&alloc::vec![byte; size], byte.into(), byte & 1 == 0);
            }
        }
    }
}
