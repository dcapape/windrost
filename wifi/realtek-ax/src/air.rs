//! What goes before each thing that is sent to the chip, and what comes before each one that it
//! delivers.

use crate::link::{self, Queue};
use crate::names::{
    R_AX_CMAC_REG_END, R_AX_CMAC_REG_START, RTL8852A, RTL8852C, RTL8922A, RTW89_CORE_RX_TYPE_FWDL,
    RTW89_CORE_RX_TYPE_H2C,
};
use crate::seven;
use alloc::vec::Vec;

/// What is sent to the program: a piece of itself, or an order.
pub(crate) fn before_order(chip: u32, size: usize, is_code: bool) -> Vec<u8> {
    if chip == RTL8922A {
        return seven::air::before_order(size, is_code);
    }
    let size = size as u32;
    if chip == RTL8852C {
        let kind = match is_code {
            true => RTW89_CORE_RX_TYPE_FWDL,
            false => RTW89_CORE_RX_TYPE_H2C,
        };
        return bytes([size | kind << 24, 0, 0, 0]);
    }
    const IS_CODE: u32 = 1 << 20;
    let queue = (Queue::Orders as u32) << 16;
    bytes([queue | if is_code { IS_CODE } else { 0 }, 0, size, 0, 0, 0])
}

pub(crate) fn bytes<const N: usize>(words: [u32; N]) -> Vec<u8> {
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

/// How a frame has to go.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Way {
    pub queue: Queue,
    /// The priority that the program of the chip has to know, from 0 to 7.
    pub priority: u8,
    /// With this speed, or with the one that the program chooses, which does not go below it.
    pub speed: u16,
    pub is_fixed: bool,
    pub number: u16,
    pub is_for_all: bool,
    pub is_slow: bool,
    /// Several in a row, that are answered at once: how many at most, and the pause that the other one
    /// needs between them.
    pub group: Option<(u8, u8)>,
}

/// What goes before a frame. The two forms say almost the same, in other places.
pub(crate) fn before_frame(
    chip: u32,
    link: link::Way,
    size: usize,
    header: usize,
    way: &Way,
) -> Vec<u8> {
    const HAS_INFO: u32 = 1 << 22;
    const IN_PAGES: u32 = 1 << 7;
    // Those of the management are numbered by the chip, apart from the others.
    const NUMBERED: u32 = 1 << 2 | 1;
    const SECOND: u32 = 1 << 23;
    const IN_GROUP: u32 = 1 << 12;
    const IS_BACKGROUND: u32 = 1 << 13;
    const NO_SLOWER: u32 = 1 << 10;
    const FIXED: u32 = 1 << 30;
    const FIXED_NEWER: u32 = 1 << 31;
    const ASKS_FIRST: u32 = 1 << 31;
    const ANNOUNCES: u32 = 1 << 27;
    let queue = real_queue(chip, link, way.queue);
    if chip == RTL8922A {
        return seven::air::before_frame(queue, size, header, way);
    }
    let is_newer = chip == RTL8852C;
    let is_management = way.queue == Queue::Management;
    let mut first = (queue as u32) << 16 | IN_PAGES | HAS_INFO;
    if !is_management {
        first |= (header as u32 >> 1 & 0x1F) << 11;
    } else if !is_newer {
        first |= NUMBERED;
    }
    let mut third = size as u32 & 0x3FFF | selector(way.queue) << 17;
    if !is_management && matches!(way.priority, 2 | 3 | 5 | 7) {
        third |= SECOND;
    }
    let mut fourth = u32::from(way.number & 0xFFF);
    if way.group.is_some() {
        fourth |= IN_GROUP;
    }
    if way.is_slow {
        fourth |= IS_BACKGROUND;
    }
    let speed = u32::from(way.speed & 0x1FF) << 16;
    let mut info = [0; 6];
    let mut last = 0;
    if way.is_fixed {
        info[0] |= NO_SLOWER;
        if is_newer {
            last = FIXED_NEWER | speed;
        } else {
            info[0] |= FIXED | speed;
        }
    } else {
        info[1] |= speed;
    }
    if let Some((most, pause)) = way.group {
        info[1] |= u32::from(most);
        info[2] |= u32::from(pause & 7) << 18;
    }
    info[4] = ASKS_FIRST | if way.is_for_all { 0 } else { ANNOUNCES };
    let mut all = match is_newer {
        true => bytes([first, 0, third, fourth, 0, 0, 0, last]),
        false => bytes([first, 0, third, fourth, 0, 0]),
    };
    all.extend(bytes(info));
    all
}

/// Which of its queues it goes through. By USB, some of the chips have fewer.
pub(crate) fn real_queue(chip: u32, link: link::Way, queue: Queue) -> Queue {
    if link != link::Way::Usb || !matches!(chip, RTL8852A | RTL8852C | RTL8922A) {
        return queue;
    }
    match queue {
        Queue::Background => Queue::Video,
        Queue::Voice => Queue::Usual,
        queue => queue,
    }
}

/// Says that the frame goes just after what is before it.
pub(crate) fn set_together(whole: &mut [u8]) {
    const TOGETHER: u8 = 1 << 2;
    if let Some(byte) = whole.get_mut(1) {
        *byte |= TOGETHER;
    }
}

/// Changes how long an order says that it is.
pub(crate) fn set_order_size(chip: u32, whole: &mut [u8], size: usize) {
    let at = if matches!(chip, RTL8852C | RTL8922A) {
        0
    } else {
        8
    };
    if let Some(place) = whole.get_mut(at..at + 2) {
        // Nothing else is in those two.
        place.copy_from_slice(&(size as u16 & 0x3FFF).to_le_bytes());
    }
}

/// Whether it is a register of the part that speaks.
pub(crate) fn is_speaker(register: u32) -> bool {
    (R_AX_CMAC_REG_START..=R_AX_CMAC_REG_END).contains(&register)
}

pub(crate) fn selector(queue: Queue) -> u32 {
    const MANAGEMENT: u32 = 0x12;
    match queue {
        Queue::Management => MANAGEMENT,
        queue => queue as u32,
    }
}

/// What the chip delivers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Kind {
    Frame,
    /// How a frame, which says its number, arrived.
    Signal,
    /// Something that the program says.
    Message,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Arrived<'a> {
    pub kind: Kind,
    pub speed: u16,
    pub turn: usize,
    pub is_broken: bool,
    pub is_for_us: bool,
    /// Whether how it arrived is going to be said apart, just after it.
    pub is_long: bool,
    /// Whether what says how it arrived has something more before it.
    pub has_more: bool,
    pub data: &'a [u8],
}

/// The first thing in what has come. In USB there may be several in a row; it is also said where the
/// next one starts.
pub(crate) fn read(chip: u32, all: &[u8]) -> Option<(Arrived<'_>, usize)> {
    if chip == RTL8922A {
        return seven::air::read(all);
    }
    const SHORT: usize = 16;
    const LONG: usize = 32;
    let word = |at: usize| Some(u32::from_le_bytes(*all.get(at..)?.first_chunk()?));
    let first = word(0)?;
    let about = word(4)?;
    let flags = word(12)?;
    let size = (first & 0x3FFF) as usize;
    let start = match first >> 31 {
        0 => SHORT,
        _ => LONG,
    } + (first >> 28 & 7) as usize * 8;
    let kind = match first >> 24 & 0xF {
        0 => Kind::Frame,
        1 => Kind::Signal,
        10 => Kind::Message,
        _ => Kind::Other,
    };
    let data = all.get(start..start + size)?;
    let arrived = Arrived {
        kind,
        speed: (about >> 16 & 0x1FF) as u16,
        turn: (about >> 4 & 7) as usize,
        is_broken: flags & (1 << 9 | 1 << 10) != 0,
        is_for_us: flags & 1 != 0,
        is_long: first >> 31 != 0,
        has_more: first & 1 << 23 != 0,
        data,
    };
    Some((arrived, start + size))
}
