//! What the last family, that of the WCN7850, does in another way with the frames: it turns the numbers
//! of the places into what the computer wants, with some tables, and it keeps apart how the frames that
//! go out are handled.

use crate::Result;
use crate::bus::Bus;
use crate::files::word;
use crate::place;
use crate::rings::{GOING_OUT, KEEPER, ORDER, Rings};
use alloc::vec::Vec;
use wifi::frame::flag;
use wifi_card::{Failure, Slot};

/// A place for a frame that goes out, or for one that comes in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    Out(usize),
    In(usize),
}

/// How many places each table has. That of what goes out is the first one.
const TABLE: usize = 512;
const TABLES: usize = 1 + place::FRAMES_IN_COUNT.div_ceil(TABLE);
const _: () = assert!(place::FRAMES_OUT_COUNT <= TABLE);

/// What is written in the tables goes with this, so that it is never zero and can be recognised.
const MARK: u32 = 0x5740_0000;
const COOKIE: u32 = 0xF_FFFF;

/// The number with which the chip knows a place: its table, and where it is in it.
pub const fn cookie(spot: Spot) -> u32 {
    match spot {
        Spot::Out(which) => which as u32,
        Spot::In(which) => (TABLE + which) as u32,
    }
}

pub fn spot(cookie: u32) -> Option<Spot> {
    let at = cookie as usize;
    match at.checked_sub(TABLE) {
        None => (at < place::FRAMES_OUT_COUNT).then_some(Spot::Out(at)),
        Some(which) => (which < place::FRAMES_IN_COUNT).then_some(Spot::In(which)),
    }
}

/// The place that the chip has read in the tables. If it has not read anything, `cookie` is what it was
/// given.
pub fn read(low: u32, high: u32, cookie: u32) -> Option<Spot> {
    match (low, high) {
        (0, 0) => spot(cookie),
        (_, 0) if low & !COOKIE == MARK => spot(low & COOKIE),
        _ => None,
    }
}

/// Writes the tables, and where each one is, in the memory of the chip that starts at `inside`.
pub fn write_tables<S: Slot>(
    bus: &mut Bus<S>,
    rings: &mut Rings,
    inside: Option<[u32; 2]>,
) -> Result<u32> {
    const PAGE: usize = 4096;
    /// What can be seen through the window.
    const SEEN: u32 = 0x200_0000;
    let [start, size] = inside.ok_or(Failure::Nonsense)?;
    let needed = (TABLES * 4) as u32;
    let is_seen = start.checked_add(needed).is_some_and(|end| end <= SEEN);
    if start == 0 || !start.is_multiple_of(PAGE as u32) || size < needed || !is_seen {
        return Err(Failure::Nonsense);
    }
    let at = rings.pages(TABLES)?;
    bus.clear(at, TABLES * PAGE);
    let out = (0..place::FRAMES_OUT_COUNT).map(Spot::Out);
    for spot in out.chain((0..place::FRAMES_IN_COUNT).map(Spot::In)) {
        let cookie = cookie(spot);
        bus.set_long(at + cookie as usize * 8, MARK | cookie);
    }
    for table in 0..TABLES {
        let address = bus.address(at + table * PAGE);
        if !address.is_multiple_of(PAGE as u32) {
            return Err(Failure::Nonsense);
        }
        bus.write(start + table as u32 * 4, address >> 12);
    }
    Ok(start)
}

/// Tells each part of the chip where the tables are, and that it has to use them.
pub fn use_tables<S: Slot>(bus: &mut Bus<S>, start: u32) -> Result<()> {
    /// Up to which bit an address goes, and in which bits the number has the table and the place.
    const HOW: u32 = 0x10 | 19 << 8 | 8 << 13 | 1 << 18;
    const WORKS: u32 = 1 << 19 | 1 << 20;
    /// For what has gone out, for what is wrong, and that it says that it has done it.
    const SAYS: u32 = 1 << 0 | 1 << 1 | 1 << 3;
    /// In all the rings of what is no longer used, but for the second one.
    const RINGS: u32 = 1 << 8 | 1 << 1 | 1 << 3 | 1 << 4 | 1 << 5;
    bus.write(ORDER + 0x50, start);
    bus.write(ORDER + 0x54, HOW | WORKS);
    bus.write(KEEPER + 0x40, start);
    bus.write(KEEPER + 0x44, HOW);
    bus.change(KEEPER + 0x90, 0, SAYS)?;
    bus.change(KEEPER + 0x94, 0, RINGS)
}

/// How the frames that go out are handled. In the others that goes with each frame.
pub fn set_way_out<S: Slot>(bus: &mut Bus<S>) {
    const WAYS: u32 = GOING_OUT + 0x8C;
    /// As those of 802.11, looked for by the number of the network and by who has to hear them, and
    /// only if the network is of this interface.
    const NATIVE: u32 = 1 << 1;
    const BY_NUMBER: u32 = 1 << 9;
    const BY_ADDRESS: u32 = 1 << 11;
    const ONLY_OWN: u32 = 1 << 14;
    bus.write(WAYS, NATIVE | BY_NUMBER | BY_ADDRESS | ONLY_OWN);
}

/// The start of a frame, and what its encryption said.
pub struct Start {
    pub own: Vec<u8>,
    pub key: u8,
    pub number: u64,
}

/// The chip does not leave the start of the frame as it was in the air: it notes each thing of it. They
/// are `at` that place.
pub fn start(about: &[u8], at: usize) -> Option<Start> {
    const NUMBER: usize = 12;
    const KEY: usize = 48;
    const START: usize = 56;
    /// What it is, for how long, three addresses, and its order.
    const SIZE: usize = 24;
    const PRIORITY: usize = 86;
    const HAS_PRIORITY: u8 = 1 << 7;
    /// It had more, which is no longer there.
    const HAS_MORE: u8 = 1 << 7;
    let about = about.get(at..)?;
    let mut own = Vec::from(about.get(START..START + SIZE)?);
    own[1] &= !HAS_MORE;
    if own[0] & HAS_PRIORITY != 0 {
        own.extend(about.get(PRIORITY..PRIORITY + 2)?);
    }
    let [low, high, key] = [NUMBER, NUMBER + 4, KEY].map(|at| word(about, at));
    Some(Start {
        key: (key? & 0b11) as u8,
        number: if own[1] & flag::PROTECTED != 0 {
            u64::from(low?) | u64::from(high? & 0xFFFF) << 32
        } else {
            0
        },
        own,
    })
}

/// That the program has to give the frames as the computer wants them: which ones, and where it has to
/// leave what it says of each one. One of these is sent for each radio.
pub fn wanted(radio: u32, size: usize, start: usize) -> [u32; 17] {
    const SET_WANTED: u32 = 0xC;
    const HAS_PLACES: u32 = 1 << 26;
    const IS_ON: u32 = 1 << 28;
    /// That somebody asks to go on from another one.
    const ASKS: u32 = 1 << 24;
    /// For everyone, for this computer, and without data.
    const DATA: u32 = 1 << 18 | 1 << 21 | 1 << 24;
    /// The start of what is known of it, the frame, and the end of what is known of it.
    const PARTS: u32 = 1 << 0 | 1 << 2 | 1 << 3;
    /// Where the start of the frame as it was in the air would go.
    const AIR: u32 = 272;
    /// Each part has its name before it.
    const NAME: usize = 8;
    let mut all = [0; 17];
    all[0] = SET_WANTED | radio << 8 | HAS_PLACES | IS_ON;
    all[1] = place::FRAME as u32;
    (all[4], all[5], all[6]) = (ASKS, DATA, PARTS);
    all[7] = size as u32 | AIR << 16;
    all[8] = ((start - NAME) as u32) << 16;
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_of_the_places() {
        for at in 0..TABLE * (TABLES + 1) {
            if let Some(spot) = spot(at as u32) {
                assert_eq!(cookie(spot), at as u32);
                assert_eq!(read(MARK | at as u32, 0, !0), Some(spot));
                assert_eq!(read(0, 0, at as u32), Some(spot));
            }
        }
        assert_eq!(spot(255), Some(Spot::Out(255)));
        assert_eq!((spot(256), spot(511)), (None, None));
        assert_eq!(spot(512 + 1023), Some(Spot::In(1023)));
        assert_eq!((spot(512 + 1024), spot(!0)), (None, None));
        assert_eq!(read(MARK, 1, 0), None);
        assert_eq!(read(3, 0, 0), None);
    }
}
