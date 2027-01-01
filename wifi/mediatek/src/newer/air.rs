//! What goes before each frame, which has the same things as in the others in other places.

use super::Family;
use crate::air::{Before, NETWORK, Said, finish};
use alloc::vec::Vec;
use wifi::Band;
use wifi_card::air::{Received, header, is_data, is_of_keys, priority};

/// Where the speeds of the frames that do not choose theirs start, in the table that is given to it:
/// first those of 802.11b.
pub const SPEEDS: u8 = 14;
const OLD: u8 = 4;

/// The slowest speed of a band, which is the one that gets furthest.
pub fn slowest(band: Band) -> u8 {
    match band {
        Band::Two => SPEEDS,
        Band::Five | Band::Six => SPEEDS + OLD,
    }
}

/// `None` if the frame is broken, or the chip has not been able to decrypt it.
pub fn read(packet: &[u8], antennas: u8) -> Option<Received> {
    let word = |at: usize| {
        let bytes = packet.get(at * 4..at * 4 + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes))
    };
    let size = (word(0)? & 0xFFFF) as usize;
    let (about, more, place, last) = (word(1)?, word(2)?, word(3)?, word(4)?);
    let has = |bit: u32| about >> bit & 1 != 0;
    /// The check of the encryption, that of the old one, and that of the frame.
    const IS_BROKEN: u32 = 0b11 << 25;
    const IS_CUT: u32 = 1 << 24;
    /// Those that have several inside and do not fit, those that are too long, and those that the
    /// chip has turned into Ethernet, which nobody has asked it for.
    const IS_ODD: u32 = 0b11 << 23 | 1 << 7;
    if about & IS_BROKEN != 0 || place & IS_CUT != 0 || more & IS_ODD != 0 {
        return None;
    }
    // After the first eight words come the groups that it says, always in this order.
    let mut at = 8;
    if has(19) {
        at += 4;
    }
    let mut number = None;
    if has(16) {
        let bytes = packet.get(at * 4..at * 4 + 6)?;
        let bytes = bytes.iter().rev();
        number = Some(bytes.fold(0, |all, &byte| all << 8 | u64::from(byte)));
        at += 4;
    }
    if has(17) {
        at += 4;
    }
    let mut heard = 0;
    if has(18) {
        heard = word(at + 3)?;
        at += 4;
        if has(20) {
            at += 24;
        }
    }
    let said = Said {
        start: at * 4 + 2 * (more >> 13 & 7) as usize,
        size,
        channel: (place >> 8) as u8,
        heard,
        key: (about >> 21 & 3) as u8,
        number,
        encryption: more >> 16 & 0x1F,
        is_undecrypted: about & 0b11 << 23 != 0,
        part: last & 3,
    };
    finish(packet, said, antennas)
}

/// What goes before a frame for the network. `None` if it is not one.
pub fn write(frame: &[u8], band: Band, is_protected: bool, family: Family) -> Option<Before> {
    /// The queue of those that are not data, and that of the usual ones.
    const MANAGEMENT: u32 = 0x10;
    const USUAL: u32 = 1;
    const IS_WIFI: u32 = 2 << 14;
    const TRIES: u32 = 15 << 11;
    const PROTECT: u32 = 1 << 1;
    const IS_FOR_ALL: u32 = 1 << 4;
    /// Nobody waits to know how it has gone.
    const WITHOUT_ANSWER: u32 = 1;
    /// It chooses the antenna, and it goes to a single link.
    const HOW: u32 = 1 << 2 | 1 << 3;
    let is_last = family == Family::Last;
    // It is a single one.
    let count = 1 << if is_last { 10 } else { 4 };
    /// What goes where the priority of those that are not data would: whether it asks to send several
    /// in a row.
    const ASKS: u32 = 2;
    const TO_ASK: [u8; 2] = [3, 0];
    const IS_ACTION: u8 = 0xD0;
    let (header, is_data) = (header(frame)?, is_data(frame));
    let kind = u32::from(frame[0]);
    let queue = if is_data { USUAL } else { MANAGEMENT };
    let is_request = frame[0] == IS_ACTION && frame.get(header..header + 2) == Some(&TO_ASK);
    let priority = match is_data {
        true => u32::from(priority(frame).unwrap_or(0) & 7),
        false if is_request => ASKS,
        false => 0,
    };
    let is_for_all = frame[4] & 1 != 0;
    let mut words = [0; 8];
    words[0] = queue << 25;
    words[1] = IS_WIFI | u32::from(NETWORK) | (header as u32 / 2) << 16 | priority << 21;
    words[1] |= u32::from(family.half(band).unwrap_or(0)) << 12;
    words[2] = (kind >> 2 & 3) << 4 | kind >> 4;
    words[3] = TRIES;
    words[3] |= if is_protected { PROTECT } else { 0 };
    words[3] |= if is_for_all { IS_FOR_ALL } else { 0 };
    words[5] = WITHOUT_ANSWER;
    words[6] = HOW | count;
    if !is_data || is_for_all || is_of_keys(frame) {
        const IS_FIXED: u32 = 1 << 31;
        const ALONE: u32 = 1 << 28;
        words[1] |= IS_FIXED;
        words[3] |= ALONE;
        words[6] |= u32::from(slowest(band)) << 16;
        // This one has to be told that the width is that of its speed.
        words[6] |= if is_last { 8 << 22 } else { 0 };
    }
    Some(Before {
        words,
        // This is already said.
        kind: 0,
        is_data,
    })
}

/// The numbers of the frames that the chip says that it has finished with.
pub fn released(packet: &[u8]) -> Vec<u16> {
    const START: usize = 2;
    /// Before this version, it was something else.
    const LEAST: u32 = 4;
    /// Of whom they are, and how it has gone.
    const IS_ABOUT: u32 = 0b11 << 30;
    const NONE: u16 = 0x7FFF;
    let words = packet.as_chunks().0.iter();
    let words = words.map(|&word| u32::from_le_bytes(word));
    let mut start = words.clone();
    let (Some(first), Some(second)) = (start.next(), start.next()) else {
        return Vec::new();
    };
    if second >> 16 & 0xF < LEAST {
        return Vec::new();
    }
    let all = words.skip(START).filter(|word| word & IS_ABOUT == 0);
    let all = all.flat_map(|word| [word as u16 & NONE, (word >> 15) as u16 & NONE]);
    let all = all.filter(|&number| number != NONE);
    all.take((first >> 16 & 0x3FF) as usize).collect()
}
