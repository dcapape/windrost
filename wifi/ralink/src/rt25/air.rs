//! The frames, as the first ones give them and take them. What is said in the air before each one is
//! the same as with the next ones.

use crate::air::speed;
use crate::model::Model;
use crate::rings::ABOUT;
use crate::rt73::air::{Arrival, announce};
use alloc::vec::Vec;

/// What is known of a frame that goes out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Manner {
    pub speed: u16,
    /// How many slots it waits, and between which exponents it chooses how many more.
    pub waits: [u8; 3],
}

/// What goes before a frame, and the frame with what is missing at the end. `packet` is how much fits
/// in each packet of the port. By PCI, what goes before is the note, without what is only known where
/// it is put.
pub(crate) fn write(
    frame: &[u8],
    manner: Manner,
    model: Model,
    packet: usize,
) -> (Vec<u8>, Vec<u8>) {
    const TRIES: u32 = 7 << 4;
    const IS_ANSWERED: u32 = 1 << 9;
    const IS_NEW: u32 = 1 << 11;
    const IS_FIRST: u32 = 1 << 12;
    /// Of the RT2560: nobody has to encrypt it.
    const IS_READY: u32 = 1 << 12;
    const HEADER: u32 = 24;
    let is_for_many = frame[4] & 1 != 0;
    let size = frame.len() as u32;
    let mut first = if is_for_many { 0 } else { IS_ANSWERED };
    if manner.speed & speed::KIND != speed::OLDEST {
        first |= IS_NEW;
    }
    // Only two bits are left for the slots.
    let slots = u32::from(manner.waits[0].min(3));
    let [_, least, longest] = manner.waits.map(|wait| u32::from(wait & 0xF));
    let waits = slots << 6 | least << 8 | longest << 12;
    let said = announce(manner.speed, frame.len());
    let air = u32::from_le_bytes(said);
    let bytes = |words: &[u32]| words.iter().flat_map(|word| word.to_le_bytes()).collect();
    match model {
        Model::Rt2570 => {
            let first = first | TRIES | IS_FIRST | (size & 0xFFF) << 16;
            let before: Vec<u8> = bytes(&[first, waits, air, 0, 0]);
            let mut whole = Vec::from(frame);
            let mut all = (before.len() + whole.len()).next_multiple_of(2);
            // It cannot fill the last packet, because then it would not know that it has ended.
            if all.is_multiple_of(packet.max(1)) {
                all += 2;
            }
            whole.resize(all - before.len(), 0);
            (before, whole)
        }
        Model::Rt2560 => {
            let first = first | IS_READY | (size & 0xFFF) << 16;
            let words = [first, 0, HEADER | waits, air, 0, 0, 0, 0, 0, 0, 0];
            (bytes(&words), frame.into())
        }
        _ => {
            // Each part goes with the register of the baseband where it has to be written.
            let [signal, service, low, high] = said;
            let two = |low: u8, at: u8, high: u8, other: u8| {
                u32::from_le_bytes([low, at | 0x80, high, other | 0x80])
            };
            let sizes = (size & 0xFFFF) | size << 16;
            let words = [
                first & IS_ANSWERED,
                0,
                sizes,
                two(signal, 5, service, 6),
                two(low, 8, high, 7),
                0,
                0,
                0,
            ];
            (bytes(&words), frame.into())
        }
    }
}

/// `None` if it is not a frame, or if it arrived broken. `less` is how much its strength is above the
/// dBm.
pub(crate) fn read(packet: &[u8], model: Model, less: u8) -> Option<Arrival> {
    const IS_BROKEN: u32 = 1 << 5;
    const IS_STRANGE: u32 = 1 << 7;
    /// By USB, what is said of the frame goes after it.
    const AFTER: usize = 16;
    let (about, rest) = match model {
        Model::Rt2570 => {
            let (rest, about) = packet.split_at_checked(packet.len().checked_sub(AFTER)?)?;
            (about, rest)
        }
        _ => packet.split_at_checked(ABOUT)?,
    };
    let first = u32::from_le_bytes(*about.first_chunk()?);
    if first & (IS_BROKEN | IS_STRANGE) != 0 {
        return None;
    }
    let (size, heard) = match model {
        Model::Rt2570 => (first >> 16 & 0xFFF, about[4]),
        Model::Rt2560 => (first >> 16 & 0xFFF, about[9]),
        _ => (first >> 16, about[12]),
    };
    let frame = rest.get(..size as usize).filter(|own| !own.is_empty())?;
    let signal = i32::from(heard) - i32::from(less);
    Some(Arrival {
        frame: frame.into(),
        signal: Some(signal.clamp(-128, 0) as i8),
    })
}
