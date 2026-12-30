//! What the card says of each frame that it receives, and what is said of those that it sends.

use alloc::vec::Vec;
use wifi::frame::{flag, kind};
use wifi::station::Network;
use wifi::{Band, Channel};
use wifi_card::air::{Received, header, is_data, is_of_keys};
use wifi_card::network::{Body, speeds};

/// When the network sends its beacons, with the clock of the card and with that of the network.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Beat {
    pub at: u32,
    pub time: u64,
    /// How many are left until the one after which comes what is for everyone.
    pub left: u8,
}

fn channel(number: u8) -> Channel {
    let band = if number <= 14 { Band::Two } else { Band::Five };
    Channel { band, number }
}

/// The best of what the two antennas have heard, in dBm.
fn signal(heard: [u8; 2]) -> i8 {
    const LEAST: i8 = -100;
    let known = heard.into_iter().filter(|&one| one != 0);
    known
        .min()
        .map_or(LEAST, |best| -(best.min(128) as i16) as i8)
}

/// `None` if the frame is broken, or the card has not been able to decrypt it.
pub fn read(packet: &[u8]) -> Option<Received> {
    const ABOUT: usize = 48;
    const IS_FILLED: u8 = 1 << 5;
    const HAS_SEVERAL: u8 = 1 << 6;
    const WHICH: u8 = 0x7F;
    const IS_WHOLE: u32 = 0b11;
    const HOW: u32 = 7 << 8;
    const WITH_AES: u32 = 2 << 8;
    const IS_RIGHT: u32 = 1 << 6 | 1 << 11;
    /// What the encryption adds at the start.
    const START: usize = 8;
    /// Several come inside, which here has already been undone.
    const SEVERAL: u8 = 0x80;
    let about = packet.first_chunk::<ABOUT>()?;
    let word = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|byte| about[at + byte]));
    let size = usize::from(u16::from_le_bytes([about[0], about[1]]));
    let state = word(12);
    if state & IS_WHOLE != IS_WHOLE {
        return None;
    }
    let mut frame = Vec::from(packet.get(ABOUT..ABOUT + size)?);
    // Sometimes it leaves the checks at the end, and says how long they are.
    let checks = usize::from(about[2] >> 4) * 2;
    frame.truncate(size.checked_sub(checks)?);
    let header = header(&frame)?;
    let is_aes = state & HOW == WITH_AES;
    if about[3] & IS_FILLED != 0 {
        // Two bytes, so that what follows starts at a multiple of four.
        let at = header + if is_aes { START } else { 0 };
        if frame.len() < at + 2 {
            return None;
        }
        frame.drain(at..at + 2);
    }
    let mut was_protected = false;
    let (mut key, mut number) = (0, None);
    if frame[1] & flag::PROTECTED != 0 {
        if !is_aes || state & IS_RIGHT != IS_RIGHT || frame.len() < header + START {
            return None;
        }
        let start: Vec<u8> = frame.drain(header..header + START).collect();
        let bytes = [start[0], start[1], start[4], start[5], start[6], start[7]];
        let bytes = bytes.into_iter().rev();
        number = Some(bytes.fold(0, |all, byte| all << 8 | u64::from(byte)));
        key = start[3] >> 6;
        was_protected = true;
    }
    let mut is_next = false;
    if about[3] & HAS_SEVERAL != 0 {
        is_next = about[4] & WHICH != 0;
        if frame[0] == kind::PRIORITY_DATA && frame.len() >= header {
            frame[24] &= !SEVERAL;
        }
    }
    Some(Received {
        frame,
        channel: channel(about[34]),
        signal: signal([about[32], about[33]]),
        was_protected,
        key,
        number,
        is_next,
    })
}

/// When that beacon was sent, if it is one.
pub fn beat(packet: &[u8], frame: &[u8]) -> Option<Beat> {
    const AT: usize = 36;
    const TIME: usize = 24;
    const ELEMENTS: usize = 36;
    if frame.first() != Some(&kind::BEACON) {
        return None;
    }
    let time = frame.get(TIME..TIME + 8)?.try_into().ok()?;
    let at = packet.get(AT..AT + 4)?.try_into().ok()?;
    let traffic = wifi::element::find(frame.get(ELEMENTS..)?, wifi::element::kind::TRAFFIC)?;
    Some(Beat {
        at: u32::from_le_bytes(at),
        time: u64::from_le_bytes(time),
        left: *traffic.body.first()?,
    })
}

/// What is said of a frame for the network. `None` if it is not one.
pub fn write(frame: &[u8], network: &Network, is_protected: bool) -> Option<[u8; 20]> {
    const WITH_SPEED: u32 = 1 << 0;
    const WITHOUT_ENCRYPTION: u32 = 1 << 1;
    const IS_URGENT: u32 = 1 << 2;
    const IS_FILLED: u16 = 1 << 13;
    let header = header(frame)?;
    let filling = if header % 4 == 0 { 0 } else { IS_FILLED };
    let help = (header as u16 / 2) << 8 | filling;
    let mut flags = if is_protected { 0 } else { WITHOUT_ENCRYPTION };
    let is_of_keys = is_of_keys(frame);
    if is_of_keys {
        flags |= IS_URGENT;
    }
    let mut speed = 0;
    if !is_data(frame) || is_of_keys || frame[4] & 1 != 0 {
        flags |= WITH_SPEED;
        speed = slowest(network);
    }
    let about = Body::default().half(frame.len() as u16).half(help);
    let about = about.word(flags).zeros(8).word(speed);
    about.0.try_into().ok()
}

/// The slowest speed of those that the network wants everyone to have, which is the one that gets
/// furthest.
fn slowest(network: &Network) -> u32 {
    const FIRST_ANTENNA: u32 = 1 << 14;
    const NEW: u32 = 1 << 8;
    /// Those of 802.11b, which come first.
    const OLD: u32 = 4;
    let needed = speeds(network).needed;
    let at = if needed == 0 {
        0
    } else {
        needed.trailing_zeros()
    };
    FIRST_ANTENNA
        | match network.channel.band {
            Band::Two if at < OLD => at,
            Band::Two => NEW | (at - OLD),
            Band::Five | Band::Six => NEW | at,
        }
}
