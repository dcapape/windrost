//! The frames, as the cards give them and take them.

use alloc::vec::Vec;
use wifi::frame::{flag, kind};
use wifi::{Band, Channel};

const HEADER: usize = 24;

/// A frame that has arrived, as it was in the air but without what the encryption added.
#[derive(Clone, PartialEq, Debug)]
pub struct Received {
    pub frame: Vec<u8>,
    pub channel: Channel,
    pub signal: i8,
    /// It came encrypted, and the card has decrypted it.
    pub was_protected: bool,
    /// With which of the keys of the network.
    pub key: u8,
    /// The number that the encryption gives to each one, to tell those that are repeated.
    pub number: Option<u64>,
    /// It came inside the same one as the previous one, and has its number.
    pub is_next: bool,
}

/// How long the header is, with what the priority and the order add.
pub fn header(frame: &[u8]) -> Option<usize> {
    const IS_DATA: u8 = 0x08;
    const HAS_PRIORITY: u8 = 0x80;
    let &[kind, flags, ..] = frame.first_chunk::<HEADER>()?;
    let has_priority = kind & 0x0C == IS_DATA && kind & HAS_PRIORITY != 0;
    let is_ordered = flags & flag::ORDER != 0 && (has_priority || kind & 0x0C == 0);
    Some(HEADER + 2 * usize::from(has_priority) + 4 * usize::from(is_ordered))
}

/// The priority of a frame, if it says it.
pub fn priority(frame: &[u8]) -> Option<u8> {
    let has_priority = header(frame)? != HEADER && frame[0] & 0x0C == 0x08;
    has_priority.then(|| frame.get(HEADER).map(|byte| byte & 0xF))?
}

/// Whether it is about keys: those have to arrive even if the rest does not.
pub fn is_of_keys(frame: &[u8]) -> bool {
    const KEYS: [u8; 8] = [0xAA, 0xAA, 3, 0, 0, 0, 0x88, 0x8E];
    let body = header(frame).and_then(|size| frame.get(size..));
    body.is_some_and(|body| body.starts_with(&KEYS))
}

pub fn is_data(frame: &[u8]) -> bool {
    matches!(
        frame.first(),
        Some(&(kind::DATA | kind::EMPTY | kind::PRIORITY_DATA))
    )
}

/// The channels where a card can be, except the last one of 2.4 GHz, which is only used in Japan.
pub fn channels(has_five: bool) -> impl Iterator<Item = Channel> + Clone {
    const TWO: core::ops::RangeInclusive<u8> = 1..=13;
    const FIVE: [u8; 25] = [
        36, 40, 44, 48, 52, 56, 60, 64, 100, 104, 108, 112, 116, 120, 124, 128, 132, 136, 140, 144,
        149, 153, 157, 161, 165,
    ];
    let of = |band| move |number| Channel { band, number };
    let five = FIVE.into_iter().filter(move |_| has_five);
    TWO.map(of(Band::Two)).chain(five.map(of(Band::Five)))
}
