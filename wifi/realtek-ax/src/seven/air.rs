//! What goes before each thing that is sent to one of wifi 7, and what comes before each one that it
//! delivers.

use crate::air::{Arrived, Kind, Way, bytes, selector};
use crate::link::Queue;
use crate::names::*;
use alloc::vec::Vec;

/// What goes before a piece of the program, or an order: the same that comes before what it delivers.
pub(crate) fn before_order(size: usize, is_code: bool) -> Vec<u8> {
    let kind = match is_code {
        true => RTW89_CORE_RX_TYPE_FWDL,
        false => RTW89_CORE_RX_TYPE_H2C,
    };
    bytes([size as u32 & 0x3FFF | kind << 24, 0, 0, 0, 0, 0])
}

/// What goes before a frame, which goes through that queue of the chip.
pub(crate) fn before_frame(queue: Queue, size: usize, header: usize, way: &Way) -> Vec<u8> {
    const HAS_INFO: u32 = 1 << 22;
    const IN_PAGES: u32 = 1 << 7;
    const SECOND: u32 = 1 << 23;
    const IN_GROUP: u32 = 1 << 14;
    const IS_BACKGROUND: u32 = 1 << 15;
    const ITS_OWN: u32 = 1 << 13;
    const NO_SLOWER: u32 = 1 << 10;
    const FIXED: u32 = 1 << 31;
    const ASKS_FIRST: u32 = 1 << 31;
    const ANNOUNCES: u32 = 1 << 27;
    let is_management = way.queue == Queue::Management;
    let mut first = (queue as u32) << 16 | IN_PAGES | HAS_INFO;
    let mut third = size as u32 & 0x3FFF | selector(way.queue) << 17;
    let mut fourth = u32::from(way.number & 0xFFF);
    if is_management {
        fourth |= ITS_OWN;
    } else {
        first |= (header as u32 >> 1 & 0x1F) << 11;
        if matches!(way.priority, 2 | 3 | 5 | 7) {
            third |= SECOND;
        }
    }
    if way.group.is_some() {
        third |= IN_GROUP;
    }
    if way.is_slow {
        third |= IS_BACKGROUND;
    }
    let speed = u32::from(way.speed & 0xFFF) << 16;
    let (mut last, mut info) = (0, [0; 8]);
    if way.is_fixed {
        last = FIXED | speed;
        info[0] = NO_SLOWER;
    } else {
        info[1] = speed;
    }
    if let Some((most, pause)) = way.group {
        info[1] |= u32::from(most);
        info[2] = u32::from(pause & 7) << 18;
    }
    info[4] = ASKS_FIRST | if way.is_for_all { 0 } else { ANNOUNCES };
    let mut all = bytes([first, 0, third, fourth, 0, 0, 0, last]);
    all.extend(bytes(info));
    all
}

/// The first thing in what has come, and where the next one starts.
pub(crate) fn read(all: &[u8]) -> Option<(Arrived<'_>, usize)> {
    const SHORT: usize = 24;
    const LONG: usize = 40;
    const BROKEN: u32 = 1 << 6 | 1 << 7;
    const IS_FOR_US: u32 = 1 << 10;
    let word = |at: usize| Some(u32::from_le_bytes(*all.get(at..)?.first_chunk()?));
    let (first, flags, about) = (word(0)?, word(12)?, word(16)?);
    let part = |from: u32, size: usize| (first >> from & 3) as usize * size;
    let is_long = first >> 31 != 0;
    let size = (first & 0x3FFF) as usize;
    let before = part(14, 2) + part(18, 8) + part(20, 16) + part(22, 8);
    let start = if is_long { LONG } else { SHORT } + before;
    let data = all.get(start..start + size)?;
    let arrived = Arrived {
        kind: match first >> 24 & 0x3F {
            0 => Kind::Frame,
            1 => Kind::Signal,
            10 => Kind::Message,
            _ => Kind::Other,
        },
        speed: (about >> 20) as u16,
        turn: (about >> 8 & 7) as usize,
        is_broken: flags & BROKEN != 0,
        is_for_us: flags & IS_FOR_US != 0,
        is_long,
        // It always says to whom it was.
        has_more: true,
        data,
    };
    Some((arrived, start + size))
}
