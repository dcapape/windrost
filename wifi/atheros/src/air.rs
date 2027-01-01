//! How a frame goes in the air: how long it takes, and what the chip wants between its header and the
//! rest.

use alloc::vec::Vec;
use wifi_card::air::header;

/// What the check at the end takes.
pub const CHECK: usize = 4;

/// How the chip counts the speeds of 802.11b and 802.11g, and what they are, in units of 500 kb/s.
const SPEEDS: [(u8, u8); 12] = [
    (2, 0x1B),
    (4, 0x1A),
    (11, 0x19),
    (22, 0x18),
    (12, 0x0B),
    (18, 0x0F),
    (24, 0x0A),
    (36, 0x0E),
    (48, 0x09),
    (72, 0x0D),
    (96, 0x08),
    (108, 0x0C),
];
const FASTER: u8 = 0x80;

/// From how the standard writes a speed. `None` if it is not one of them.
pub fn rate(speed: u8) -> Option<u8> {
    let mut all = SPEEDS.iter();
    all.find_map(|&(own, rate)| (own == speed & 0x7F).then_some(rate))
}

/// One of those of 802.11n.
pub fn faster(which: u8) -> u8 {
    FASTER | which
}

pub fn is_faster(rate: u8) -> bool {
    rate & FASTER != 0
}

/// Those of 802.11b.
pub fn is_old(rate: u8) -> bool {
    matches!(rate, 0x18..=0x1E)
}

/// How many bits go each time, with one antenna.
const EACH: [u32; 8] = [26, 52, 78, 104, 156, 208, 234, 260];

fn streams(rate: u8) -> u32 {
    u32::from(rate & 0x7F) / 8 + 1
}

/// How much goes each time with one of those of 802.11n, and how many times there are in so long.
fn turns(rate: u8, microseconds: u32, has_short_pause: bool) -> (u32, u32) {
    let count = if has_short_pause {
        (microseconds * 5).saturating_sub(4) / 18
    } else {
        microseconds / 4
    };
    (EACH[usize::from(rate % 8)] * streams(rate), count)
}

/// How many bytes can go in so long. Nothing with those of before, which do not go in a row.
pub fn fits(rate: u8, microseconds: u32, has_short_pause: bool) -> usize {
    if !is_faster(rate) {
        return 0;
    }
    let start = 8 + 8 + 4 + 8 + 4 + 4 * streams(rate);
    let (bits, count) = turns(rate, microseconds.saturating_sub(start), has_short_pause);
    ((bits * count).saturating_sub(22) / 8) as usize
}

/// How many bytes pass in so long, in the middle of a frame.
pub fn passes(rate: u8, microseconds: u32, has_short_pause: bool) -> usize {
    let (bits, count) = turns(rate, microseconds, has_short_pause);
    (bits * count.max(1) / 8) as usize
}

/// How long it takes, in microseconds, to send so many bytes, with the pause that there is before.
pub fn lasts(rate: u8, size: usize, has_short_pause: bool) -> u32 {
    let bits = size as u32 * 8;
    if is_faster(rate) {
        let streams = streams(rate);
        let symbols = (bits + 22).div_ceil(EACH[usize::from(rate % 8)] * streams);
        let time = if has_short_pause {
            (symbols * 18).div_ceil(5)
        } else {
            symbols * 4
        };
        return time + 8 + 8 + 4 + 8 + 4 + 4 * streams;
    }
    let speed = SPEEDS.iter().find(|&&(_, own)| own == rate);
    // An unknown one, as if it were the slowest.
    let speed = u32::from(speed.map_or(2, |&(speed, _)| speed));
    if is_old(rate) || speed == 2 {
        const START: u32 = 10 + 144 + 48;
        START + bits * 2 / speed
    } else {
        const START: u32 = 16 + 20;
        START + (bits + 22).div_ceil(speed * 2) * 4
    }
}

/// The rest has to start at a multiple of four.
fn gap(frame: &[u8]) -> Option<(usize, usize)> {
    let size = header(frame)?;
    Some((size, size & 3))
}

pub fn spread(frame: &mut Vec<u8>) {
    if let Some((size, gap)) = gap(frame)
        && frame.len() > size
    {
        frame.splice(size..size, [0; 3].into_iter().take(gap));
    }
}

/// And that is how it arrives too.
pub fn join(frame: &mut Vec<u8>) {
    if let Some((size, gap)) = gap(frame)
        && frame.len() >= size + gap
    {
        frame.drain(size..size + gap);
    }
}
