//! What goes before each frame that the chip sends and receives.

use alloc::vec::Vec;
use wifi::frame::flag;
use wifi::{Band, Channel};
use wifi_card::air::{Received, header, is_data, is_of_keys, priority};

/// The numbers with which the chip knows whom it speaks to: the access point, and everyone.
pub const NETWORK: u8 = 1;
pub const EVERYONE: u8 = 19;

/// What is said of a frame that is sent. Each way adds the size of the whole and puts the kind in its
/// place.
pub struct Before {
    pub words: [u32; 8],
    /// The type and, in the lowest bits, which one of that type.
    pub kind: u32,
    pub is_data: bool,
}

/// The first word says what each thing that arrives is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Frame,
    /// From the program of the chip.
    Told,
    /// How what was sent has gone, which is not asked for.
    Other,
}

pub fn kind_of(packet: &[u8]) -> Kind {
    let Some(&[_, _, flags, kind]) = packet.first_chunk::<4>() else {
        return Kind::Other;
    };
    match (kind >> 3, flags & 0xF) {
        (2 | 8, _) | (7, 1) => Kind::Frame,
        (7, _) => Kind::Told,
        _ => Kind::Other,
    }
}

/// Whether it says that some frames have already been sent, which only happens by PCI Express.
pub fn is_release(packet: &[u8]) -> bool {
    packet.get(3).is_some_and(|kind| kind >> 3 == 6)
}

fn channel(number: u8) -> Channel {
    let (band, number) = match number {
        0..=14 => (Band::Two, number),
        15..=180 => (Band::Five, number),
        _ => (Band::Six, ((u16::from(number) - 181) * 4 + 1) as u8),
    };
    Channel { band, number }
}

/// The best of what the antennas have heard, in dBm.
fn signal(heard: u32, antennas: u8) -> i8 {
    const LEAST: i8 = -100;
    let own = heard.to_le_bytes().into_iter().take(antennas.into());
    let best = own.max().unwrap_or(0);
    match best {
        0 => LEAST,
        _ => ((i16::from(best) - 220) / 2) as i8,
    }
}

/// What the words that come before a frame say of it.
pub struct Said {
    /// Where the frame starts, and where everything ends.
    pub start: usize,
    pub size: usize,
    /// The number of the channel, as the chip counts them.
    pub channel: u8,
    /// How each antenna has heard it.
    pub heard: u32,
    pub key: u8,
    pub number: Option<u64>,
    pub encryption: u32,
    pub is_undecrypted: bool,
    /// Which one it is of those that came together, if they did.
    pub part: u32,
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
    /// The check of the encryption, that of the old one and that of the frame.
    const IS_BROKEN: u32 = 0b111 << 25;
    /// Those that have several inside and do not fit, those that are too long, and those that the
    /// chip has turned into Ethernet, which nobody has asked it for.
    const IS_ODD: u32 = 0b11 << 23 | 1 << 13;
    if about & IS_BROKEN != 0 || more & IS_ODD != 0 {
        return None;
    }
    // After the first six words come the groups that it says, always in this order.
    let mut at = 6;
    if has(14) {
        at += 4;
    }
    let mut number = None;
    if has(11) {
        let bytes = packet.get(at * 4..at * 4 + 6)?;
        let bytes = bytes.iter().rev();
        number = Some(bytes.fold(0, |all, &byte| all << 8 | u64::from(byte)));
        at += 4;
    }
    if has(12) {
        at += 2;
    }
    let mut heard = 0;
    if has(13) {
        heard = word(at + 1)?;
        at += 2;
        if has(15) {
            at += 6;
            heard = word(at)?;
            at += 12;
        }
    }
    let said = Said {
        start: at * 4 + 2 * (more >> 14 & 3) as usize,
        size,
        channel: (place >> 8) as u8,
        heard,
        key: (about >> 21 & 3) as u8,
        number,
        encryption: about >> 16 & 0x1F,
        is_undecrypted: about & 0b11 << 23 != 0,
        part: last & 3,
    };
    finish(packet, said, antennas)
}

/// Takes the frame out of what has arrived. `None` if the chip has not been able to decrypt it.
pub fn finish(packet: &[u8], said: Said, antennas: u8) -> Option<Received> {
    let mut frame = Vec::from(packet.get(said.start..said.size.min(packet.len()))?);
    let header = header(&frame)?;
    let part = said.part;
    if part != 0 {
        // Each part has the header of the whole one, with two bytes so that what follows starts at a
        // multiple of four.
        if frame.len() < header + 2 {
            return None;
        }
        frame.drain(header..header + 2);
    }
    /// That of the orders for everyone, which the chip leaves for whoever receives it to check.
    const OF_ORDERS: u32 = 6;
    /// That of before AES, and the same without looking at how it is signed.
    const TKIP: u32 = 2;
    const TKIP_UNSIGNED: u32 = 3;
    let is_undecrypted = said.is_undecrypted;
    let is_for_all = frame[4] & 1 != 0;
    let is_good = match said.encryption {
        0 | OF_ORDERS | TKIP_UNSIGNED => false,
        // It is only for what goes to everyone.
        TKIP => is_for_all,
        _ => true,
    };
    let was_protected = is_good && !is_undecrypted;
    if frame[1] & flag::PROTECTED != 0 && !was_protected {
        return None;
    }
    Some(Received {
        frame,
        channel: channel(said.channel),
        signal: signal(said.heard, antennas),
        was_protected,
        key: said.key,
        number: said.number.filter(|_| was_protected),
        is_next: part == 1 || part == 2,
    })
}

/// What goes before a frame for the network. `None` if it is not one.
pub fn write(frame: &[u8], band: Band, antennas: u8, is_protected: bool) -> Option<Before> {
    /// The queue of those that are not data, and that of the usual ones.
    const MANAGEMENT: u32 = 0x10;
    const USUAL: u32 = 1;
    const IS_LONG: u32 = 1 << 31;
    const IS_WIFI: u32 = 2 << 16;
    const TRIES: u32 = 15 << 11;
    const PROTECT: u32 = 1 << 1;
    /// Nobody waits to know how it has gone.
    const WITHOUT_ANSWER: u32 = 1;
    let (header, is_data) = (header(frame)?, is_data(frame));
    let kind = u32::from(frame[0]);
    let kind = (kind >> 2 & 3) << 4 | kind >> 4;
    let queue = if is_data { USUAL } else { MANAGEMENT };
    let priority = u32::from(priority(frame).unwrap_or(0) & 7);
    let mut words = [0; 8];
    words[0] = queue << 25;
    words[1] = IS_LONG | IS_WIFI | u32::from(NETWORK) | (header as u32 / 2) << 11 | priority << 20;
    words[2] = kind;
    words[3] = TRIES | if is_protected { PROTECT } else { 0 };
    words[5] = WITHOUT_ANSWER;
    if !is_data || is_of_keys(frame) {
        // At the slowest speed of the band, which is the one that gets furthest.
        const IS_FIXED: u32 = 1 << 31 | 1 << 13;
        const ALONE: u32 = 1 << 28;
        const WITHOUT_MORE_WIDTH: u32 = 1 << 2;
        const ALL_ANTENNAS: u32 = 24 << 11;
        const ONE_MEGABIT: u32 = 0;
        const SIX_MEGABITS: u32 = 1 << 6 | 11;
        let speed = match band {
            Band::Two => ONE_MEGABIT,
            Band::Five | Band::Six => SIX_MEGABITS,
        };
        words[2] |= IS_FIXED;
        words[3] |= ALONE;
        words[6] = WITHOUT_MORE_WIDTH | speed << 16;
        words[7] = if antennas > 1 { ALL_ANTENNAS } else { 0 };
    }
    Some(Before {
        words,
        kind,
        is_data,
    })
}
