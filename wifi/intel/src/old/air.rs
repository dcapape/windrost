//! What an older card says of each frame that it receives, and what is said of those that it sends.

use crate::air::{Decrypted, by_the_card, channel, signal};
use alloc::vec::Vec;
use wifi::Channel;
use wifi::frame::{flag, kind};
use wifi_card::air::{Received, header, is_data, priority};
use wifi_card::network::Body;

/// What all the families but the last one say of the radio before each frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Radio {
    /// With the clock of the card.
    pub at: u32,
    channel: Channel,
    signal: i8,
}

pub fn radio(packet: &[u8]) -> Option<Radio> {
    const AT: usize = 4;
    const CHANNEL: usize = 22;
    /// What the first antennas have heard.
    const HEARD: usize = 28;
    let about: &[u8; HEARD + 4] = packet.first_chunk()?;
    let at = about[AT..AT + 4].try_into().expect("it has four");
    Some(Radio {
        at: u32::from_le_bytes(at),
        channel: channel(about[CHANNEL]),
        signal: signal([about[HEARD], about[HEARD + 1]]),
    })
}

/// A frame, of which the radio has already been said. `None` if it is broken, or nobody has been able
/// to decrypt it.
pub fn read(
    packet: &[u8],
    radio: &Radio,
    by_hand: impl FnOnce(&mut Vec<u8>) -> Option<Decrypted>,
) -> Option<Received> {
    const START: usize = 4;
    const IS_WHOLE: u32 = 0b11;
    const SIGNATURE: usize = 8;
    let size = usize::from(u16::from_le_bytes([*packet.first()?, *packet.get(1)?]));
    let mut frame = Vec::from(packet.get(START..START + size)?);
    let state = packet.get(START + size..START + size + 4)?;
    let state = u32::from_le_bytes(state.try_into().expect("it has four"));
    if state & IS_WHOLE != IS_WHOLE {
        return None;
    }
    let header = header(&frame)?;
    let mut decrypted = None;
    if frame[1] & flag::PROTECTED != 0 {
        decrypted = match by_the_card(&mut frame, header, state) {
            Some(one) => {
                // It leaves the signature at the end, which it has already checked.
                frame.truncate(
                    frame
                        .len()
                        .checked_sub(SIGNATURE)
                        .filter(|&end| end >= header)?,
                );
                Some(one)
            }
            None => Some(by_hand(&mut frame)?),
        };
    }
    Some(Received {
        frame,
        channel: radio.channel,
        signal: radio.signal,
        was_protected: decrypted.is_some(),
        key: decrypted.map_or(0, |one| one.key),
        number: decrypted.map(|one| one.number),
        is_next: false,
    })
}

/// The last family takes apart those that come together, and leaves one of their addresses written
/// from the end to the start.
pub fn turn_around(frame: &mut [u8]) {
    const THIRD: core::ops::Range<usize> = 16..22;
    if let Some(address) = frame.get_mut(THIRD) {
        address.reverse();
    }
}

/// Whether it goes at the best speed, instead of at one that everyone understands.
pub fn chooses_speed(frame: &[u8]) -> bool {
    is_data(frame) && frame[4] & 1 == 0
}

/// With what a frame is encrypted.
#[derive(Clone, Copy)]
pub struct Secret {
    pub key: [u8; 16],
    pub which: u8,
    /// How many have gone with it, counting this one.
    pub number: u64,
}

/// What is said of a frame for the network, and the frame as it has to be handed over. `None` if it is
/// not one.
pub fn write(
    mut frame: Vec<u8>,
    secret: Option<Secret>,
    slowest: u32,
    warns: bool,
) -> Option<(Vec<u8>, Vec<u8>)> {
    const WARNS: u32 = 1 << 0;
    const HAS_ANSWER: u32 = 1 << 3;
    const CHOOSES_SPEED: u32 = 1 << 4;
    const WITHOUT_BLUETOOTH: u32 = 1 << 12;
    const NUMBERS_IT: u32 = 1 << 13;
    const IS_FILLED: u32 = 1 << 20;
    const FILLING: u16 = 1 << 13;
    const WITH_AES: u8 = 2;
    const FOREVER: u32 = !0;
    /// How many times it asks for the air, and how many it sends the frame: those that go at only one
    /// speed, fewer.
    const ASKS: u8 = 3;
    const TRIES: u8 = 15;
    const FEW_TRIES: u8 = 3;
    /// The traffic that is not data has no priority.
    const NONE: u8 = 8;
    let header = header(&frame)?;
    let is_data = is_data(&frame);
    let is_for_all = frame[4] & 1 != 0;
    let chooses = chooses_speed(&frame);
    let mut flags = WITHOUT_BLUETOOTH;
    flags |= if is_for_all { 0 } else { HAS_ANSWER };
    flags |= if priority(&frame).is_none() {
        NUMBERS_IT
    } else {
        0
    };
    flags |= if header % 4 == 0 { 0 } else { IS_FILLED };
    flags |= if warns && chooses { WARNS } else { 0 };
    flags |= if chooses { CHOOSES_SPEED } else { 0 };
    // While it is asking to come in, it must not fall asleep, in units of 1.024 ms.
    let awake: u16 = match frame[0] {
        kind::ASK_IN => 3,
        _ if is_data => 0,
        _ => 2,
    };
    let (mut how, mut key) = (0, [0; 16]);
    if let Some(secret) = secret {
        const IS_LONG: u8 = 1 << 5;
        let [a, b, c, d, e, f, ..] = secret.number.to_le_bytes();
        let start = [a, b, 0, secret.which << 6 | IS_LONG, c, d, e, f];
        frame.splice(header..header, start);
        (how, key) = (WITH_AES, secret.key);
    }
    let body = Body::default().half(frame.len() as u16);
    let body = body.half(if header % 4 == 0 { 0 } else { FILLING });
    let body = body.word(flags).word(0);
    let body = body.word(if chooses { 0 } else { slowest });
    let body = body.bytes(&[crate::orders::ONLY as u8, how, 0, 0]);
    // Where it writes about it is said when it is known where it goes.
    let body = body.bytes(&key).word(0).word(FOREVER).word(0);
    let tries = if chooses { TRIES } else { FEW_TRIES };
    let traffic = if is_data { 0 } else { NONE };
    let body = body.bytes(&[0, ASKS, tries, traffic]).half(awake).half(0);
    Some((body.0, frame))
}

/// What the card says of one that it has sent: whether it has arrived, and how many times it has been
/// repeated.
pub fn sent(answer: &[u8]) -> Option<(bool, u8)> {
    const REPEATED: usize = 3;
    const STATE: usize = 36;
    /// The second one is that it was sent directly.
    const HAS_ARRIVED: [u8; 2] = [1, 2];
    let state = answer.get(STATE)?;
    Some((HAS_ARRIVED.contains(state), answer[REPEATED]))
}
