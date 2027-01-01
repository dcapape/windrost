//! The frames, as the RT73 and the RT61 give them and take them.

use crate::air::speed;
use alloc::vec::Vec;

/// How much goes before each frame, both when it is sent and when it arrives.
pub(crate) const ABOUT: usize = 24;

/// What is known of a frame that goes out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Manner {
    pub speed: u16,
    pub queue: u8,
    /// How many slots it waits, and between which exponents it chooses how many more.
    pub waits: [u8; 3],
    pub power: u8,
    /// The chip gives it its number.
    pub is_numbered: bool,
}

/// How a speed is said in the air before the frame, how long the frame lasts then, and something more
/// when that is not exact.
pub(crate) fn announce(speed: u16, size: usize) -> [u8; 4] {
    const SERVICE: u8 = 0x04;
    const WITH_SUM: usize = 4;
    let number = usize::from(speed & 7);
    let size = (size + WITH_SUM) as u32;
    if speed & speed::KIND != speed::OLDEST {
        const OLD: [u8; 8] = [0xB, 0xF, 0xA, 0xE, 0x9, 0xD, 0x8, 0xC];
        return [
            OLD[number],
            SERVICE,
            size as u8 & 0x3F,
            (size >> 6) as u8 & 0x3F,
        ];
    }
    /// In units of 100 kb/s.
    const EACH: [u32; 4] = [10, 20, 55, 110];
    const FASTEST: u32 = 110;
    const IS_SHORTER: u8 = 0x80;
    let each = EACH[number & 3];
    let bits = size * 8 * 10;
    let rest = bits % each;
    let is_shorter = each == FASTEST && (1..=30).contains(&rest);
    let [low, high, ..] = bits.div_ceil(each).to_le_bytes();
    let service = SERVICE | if is_shorter { IS_SHORTER } else { 0 };
    // The bit of the short start goes in the same place.
    [(speed & 0xF) as u8, service, low, high]
}

/// What goes before a frame, and the frame with what is missing at the end. `packet` is how much fits
/// in each packet of the port: it cannot fill the last one, because then it would not know that it has
/// ended. By PCI there are none, and nothing is missing.
pub(crate) fn write(frame: &[u8], manner: Manner, packet: Option<usize>) -> (Vec<u8>, Vec<u8>) {
    const IS_THERE: u32 = 1 << 1;
    const IS_ANSWERED: u32 = 1 << 3;
    const IS_NEW: u32 = 1 << 5;
    const IS_NUMBERED: u32 = 1 << 28;
    const IS_WHOLE: u32 = 1 << 24;
    let is_for_many = frame[4] & 1 != 0;
    let mut first = IS_THERE | (frame.len() as u32 & 0xFFF) << 16;
    if !is_for_many {
        first |= IS_ANSWERED;
    }
    if manner.speed & speed::KIND != speed::OLDEST {
        first |= IS_NEW;
    }
    let [slots, least, longest] = manner.waits.map(|wait| u32::from(wait & 0xF));
    let mut second = u32::from(manner.queue) | slots << 4 | least << 8 | longest << 12;
    if manner.is_numbered {
        second |= IS_NUMBERED;
    }
    let third = u32::from_le_bytes(announce(manner.speed, frame.len()));
    let last = u32::from(manner.power) << 16 | IS_WHOLE;
    let words = [first, second, third, 0, 0, last];
    let before = words.iter().flat_map(|word| word.to_le_bytes()).collect();

    let Some(packet) = packet else {
        return (before, frame.into());
    };
    let mut size = frame.len().next_multiple_of(4);
    if (ABOUT + size).is_multiple_of(packet.max(1)) {
        size += 4;
    }
    let mut whole = Vec::from(frame);
    whole.resize(size, 0);
    (before, whole)
}

/// A frame that has arrived.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Arrival {
    pub frame: Vec<u8>,
    pub signal: Option<i8>,
}

/// How what is heard is measured in the band where it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Ear {
    pub gain: i32,
    pub is_five: bool,
    pub amplifies: bool,
    pub is_61: bool,
}

impl Ear {
    fn signal(self, about: u32) -> Option<i8> {
        let amplifier = about >> 13 & 0b11;
        let level = (about >> 8 & 0x1F) as i32;
        let less = match amplifier {
            3 => 90,
            2 => 74,
            1 => 64,
            _ => return None,
        };
        let more = match (self.is_five, self.amplifies, amplifier) {
            (true, _, 2 | 3) if self.is_61 => 10,
            (true, true, 2 | 3) => 10,
            (true, false, 3) => 6,
            (true, false, 2) => 8,
            _ => 0,
        };
        Some((level * 2 - less - more - self.gain).clamp(-128, 0) as i8)
    }
}

/// `None` if it is not a frame, or if it arrived broken.
pub(crate) fn read(packet: &[u8], ear: Ear) -> Option<Arrival> {
    const IS_BROKEN: u32 = 1 << 6;
    /// It does not have any key, so it cannot have decrypted anything.
    const IS_OPENED: u32 = 0b111 << 29;
    let (about, rest) = packet.split_at_checked(ABOUT)?;
    let first = u32::from_le_bytes(*about.first_chunk()?);
    let second = u32::from_le_bytes(*about[4..].first_chunk()?);
    if first & (IS_BROKEN | IS_OPENED) != 0 {
        return None;
    }
    let size = (first >> 16) as usize & 0xFFF;
    let frame = rest.get(..size).filter(|frame| !frame.is_empty())?;
    Some(Arrival {
        frame: frame.into(),
        signal: ear.signal(second),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_it_is_announced() {
        // 100 bytes with the sum.
        assert_eq!(announce(speed::OLD | 7, 96), [0xC, 4, 36, 1]);
        assert_eq!(announce(speed::OLD, 96), [0xB, 4, 36, 1]);
        assert_eq!(announce(speed::OLDEST, 96), [0, 4, 0x20, 3]);
        assert_eq!(announce(speed::OLDEST | 2, 96), [2, 4, 146, 0]);
        // 72 µs, 72.7 and 74.2: in the last one, nearly a whole one is left over.
        assert_eq!(announce(speed::OLDEST | 8 | 3, 95), [0xB, 4, 72, 0]);
        assert_eq!(announce(speed::OLDEST | 3, 96), [3, 4, 73, 0]);
        assert_eq!(announce(speed::OLDEST | 3, 98), [3, 0x84, 75, 0]);
    }

    #[test]
    fn it_never_fills_the_last_packet() {
        let manner = Manner {
            speed: speed::OLD,
            queue: 2,
            waits: [2, 4, 10],
            power: 20,
            is_numbered: false,
        };
        for size in 24..1200 {
            let mut frame = alloc::vec![0; size];
            frame[4] = 2;
            for packet in [64, 512] {
                let (before, whole) = write(&frame, manner, Some(packet));
                let all = before.len() + whole.len();
                assert!(all % 4 == 0 && all % packet != 0);
                assert!((size..size + 8).contains(&whole.len()));
            }
        }
    }
}
