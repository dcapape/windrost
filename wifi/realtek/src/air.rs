//! What goes before each thing that is sent, and before each thing that arrives.

use crate::Model;
use crate::link::{BEFORE, Queue, Way};
use crate::order::OWN;
use alloc::vec::Vec;
use wifi::Band;
use wifi::frame::{flag, kind};
use wifi_card::air::{header, is_of_keys, priority};
use wifi_card::wide::Width;

/// The speeds, as the chip counts them: 802.11b, 802.11g, and the 16 of 802.11n with one and with two
/// streams.
pub(crate) mod speed {
    pub const ONE: u8 = 0x00;
    pub const ELEVEN: u8 = 0x03;
    pub const SIX: u8 = 0x04;
    pub const TWENTY_FOUR: u8 = 0x08;
    pub const FIFTY_FOUR: u8 = 0x0B;
    pub const FASTER: u8 = 0x0C;
    pub const FASTER_LAST: u8 = 0x13;
    pub const TWICE: u8 = 0x14;
    pub const TWICE_LAST: u8 = 0x1B;
    /// The ten of 802.11ac, with one stream and with two.
    pub const FASTEST: u8 = 0x2C;
    pub const FASTEST_LAST: u8 = 0x35;
    pub const FASTEST_TWICE: u8 = 0x36;
    pub const FASTEST_TWICE_LAST: u8 = 0x3F;
}

/// Among which speeds its program chooses.
pub(crate) mod family {
    pub const TWO_STREAMS: u8 = 2;
    pub const ONE_STREAM: u8 = 3;
    pub const TWO_STREAMS_WITHOUT_OLD: u8 = 4;
    pub const ONE_STREAM_WITHOUT_OLD: u8 = 5;
    pub const BOTH: u8 = 6;
    pub const ONLY_G: u8 = 7;
    pub const ONLY_B: u8 = 8;
    pub const TWO_STREAMS_FASTEST: u8 = 9;
    pub const ONE_STREAM_FASTEST: u8 = 10;
}

/// What is sent to the network once the computer is in it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Manner {
    pub family: u8,
    pub fastest: u8,
    pub has_correction: bool,
    pub width: Width,
    /// The usual traffic goes several in a row.
    pub row: Option<Row>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Row {
    /// How many go together at most, in pairs.
    pub pairs: u8,
    /// How long the network needs between two, as an exponent.
    pub pause: u8,
}

impl Manner {
    /// It goes with 802.11ac.
    pub fn is_fastest(&self) -> bool {
        self.fastest >= speed::FASTEST
    }
}

/// What is said of a thing before it, while it is written.
struct Before([u32; BEFORE / 4]);

impl Before {
    fn new(size: usize, queue: Queue) -> Self {
        let mut words = [0; BEFORE / 4];
        words[0] = size as u32;
        words[1] = (queue as u32) << 8;
        Self(words)
    }

    /// It has a sum, without which nothing of USB is believed.
    fn bytes(self, way: Way, model: Option<Model>) -> [u8; BEFORE] {
        let Self(mut words) = self;
        const SUMMED: usize = 8;
        const SUM: usize = 7;
        if way == Way::Usb {
            let sum = words[..SUMMED]
                .iter()
                .fold(0, |all, word| all ^ word & 0xFFFF ^ word >> 16);
            // One of them wants it the other way round.
            words[SUM] |= match model {
                Some(Model::Rtl8723d) => !sum & 0xFFFF,
                _ => sum,
            };
        }
        let mut bytes = [0; BEFORE];
        bytes.copy_from_slice(words.map(u32::to_le_bytes).as_flattened());
        bytes
    }
}

const IS_FOR_MANY: u32 = 1 << 24;
const IS_LAST: u32 = 1 << 26;
const HAS_NUMBER: u32 = 1 << 31;
/// Of what is said of the speed.
const IS_FIXED: u32 = 1 << 8;
const DOES_NOT_SLOW_DOWN: u32 = 1 << 10;
/// The chip gives it its number.
const NUMBERS: u32 = 1 << 15;

/// Where the thing itself begins.
fn from(model: Model) -> u32 {
    (model.before() as u32) << 16
}

/// For something that stays in its memory.
pub(crate) fn stored(data: &[u8], (way, model): (Way, Model)) -> [u8; BEFORE] {
    let mut before = Before::new(data.len(), Queue::Memory);
    before.0[0] |= from(model) | IS_LAST;
    if way == Way::Pci {
        let is_for_many = data.get(4).is_some_and(|byte| byte & 1 != 0);
        before.0[0] |= HAS_NUMBER | if is_for_many { IS_FOR_MANY } else { 0 };
        before.0[1] |= u32::from(family::ONLY_B) << 16;
        before.0[3] |= IS_FIXED | DOES_NOT_SLOW_DOWN;
        before.0[8] |= NUMBERS;
    }
    before.bytes(way, None)
}

pub(crate) fn order(data: &[u8], way: Way) -> [u8; BEFORE] {
    Before::new(data.len(), Queue::Orders).bytes(way, None)
}

/// For a frame, with the queue where it has to wait. `None` if it is not one. What everyone has to
/// understand goes at the slowest speed.
pub(crate) fn frame(
    frame: &[u8],
    (band, slowest): (Band, u8),
    manner: Option<Manner>,
    is_encrypted: bool,
    (way, model): (Way, Model),
) -> Option<(Queue, [u8; BEFORE])> {
    const AES: u32 = 3 << 22;
    const CORRECTS: u32 = 1 << 7;
    const IS_IN_A_ROW: u32 = 1 << 12;
    header(frame)?;
    let is_for_many = frame[4] & 1 != 0;
    let is_data = matches!(frame[0], kind::DATA | kind::PRIORITY_DATA);
    let queue = match priority(frame) {
        _ if !is_data => Queue::Management,
        Some(1 | 2) => Queue::Background,
        Some(4 | 5) => Queue::Video,
        Some(6 | 7) => Queue::Voice,
        _ => Queue::Usual,
    };
    let mut before = Before::new(frame.len(), queue);
    let words = &mut before.0;
    words[0] |= from(model) | IS_LAST | if is_for_many { IS_FOR_MANY } else { 0 };
    if model.has_small_processor() {
        /// Down to which speed it goes when it is not answered: to the slowest one.
        const DOWN_TO_ANY: u32 = 0x1F << 8;
        words[4] |= DOWN_TO_ANY;
    }
    words[1] |= u32::from(OWN);
    if is_data {
        let number = u16::from_le_bytes([frame[22], frame[23]]) >> 4;
        words[9] |= u32::from(number) << 12;
    } else {
        words[0] |= HAS_NUMBER;
        words[8] |= NUMBERS;
    }
    // The keys go slowly: without them there is nothing else.
    if let Some(manner) = manner.filter(|_| is_data && !is_for_many && !is_of_keys(frame)) {
        words[1] |= u32::from(manner.family) << 16;
        words[4] |= u32::from(manner.fastest) | u32::from(speed::TWENTY_FOUR) << 24;
        words[5] |= if manner.has_correction { CORRECTS } else { 0 };
        words[5] |= (manner.width as u32) << 5;
        if let Some(row) = manner.row.filter(|_| priority(frame) == Some(0)) {
            words[2] |= IS_IN_A_ROW | u32::from(row.pause) << 20;
            words[3] |= u32::from(row.pairs) << 17;
        }
    } else {
        let family = match band {
            Band::Two => family::ONLY_B,
            _ => family::ONLY_G,
        };
        words[1] |= u32::from(family) << 16;
        words[3] |= IS_FIXED | DOES_NOT_SLOW_DOWN;
        words[4] |= u32::from(slowest);
    }
    if is_encrypted {
        words[1] |= AES;
    }
    Some((queue, before.bytes(way, Some(model))))
}

/// Something that has arrived.
#[derive(Debug, PartialEq)]
pub(crate) enum Arrived<'a> {
    /// What its program says, with its number.
    News(u8, &'a [u8]),
    Frame(Arrival<'a>),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Arrival<'a> {
    /// With everything that the encryption adds, but without the final check.
    pub frame: &'a [u8],
    pub speed: u8,
    /// How it has been heard, in the way of each chip.
    pub heard: Option<&'a [u8; 32]>,
    /// The chip has decrypted it, and it is right.
    pub is_open: bool,
}

/// What there is in a transfer, where there may be several things.
pub(crate) fn read(mut packet: &[u8]) -> Vec<Arrived<'_>> {
    const START: usize = 24;
    const CHECK: usize = 4;
    const LONGEST: usize = 11454;
    let mut all = Vec::new();
    while let Some((start, rest)) = packet.split_first_chunk::<START>() {
        let word = |at: usize| u32::from_le_bytes(*start[at * 4..].first_chunk().expect("inside"));
        let first = word(0);
        let size = (first & 0x3FFF) as usize;
        let about = (first >> 16 & 0xF) as usize * 8;
        let moved = (first >> 24 & 0b11) as usize;
        let from = moved + about;
        let Some(own) = rest.get(from..from + size) else {
            break;
        };
        if size == 0 {
            break;
        }
        const IS_NEWS: u32 = 1 << 28;
        const IS_BROKEN: u32 = 1 << 14;
        const IS_WRONG: u32 = 1 << 15;
        const SAYS_HOW: u32 = 1 << 26;
        const IS_CLOSED: u32 = 1 << 27;
        const ENCRYPTION: u32 = 0b111 << 20;
        if word(2) & IS_NEWS != 0 {
            if let [number, _, news @ ..] = own {
                all.push(Arrived::News(*number, news));
            }
        } else if first & IS_BROKEN == 0 && size > CHECK && size <= LONGEST {
            let heard = rest[moved..from].first_chunk();
            all.push(Arrived::Frame(Arrival {
                frame: &own[..size - CHECK],
                speed: (word(3) & 0x7F) as u8,
                heard: heard.filter(|_| first & SAYS_HOW != 0),
                is_open: first & (IS_CLOSED | IS_WRONG) == 0 && first & ENCRYPTION != 0,
            }));
        }
        // Each one starts at a multiple of eight.
        let whole = (START + from + size).next_multiple_of(8);
        packet = packet.get(whole..).unwrap_or(&[]);
    }
    all
}

/// Whether it says that it goes encrypted.
pub(crate) fn is_protected(frame: &[u8]) -> bool {
    frame
        .get(1)
        .is_some_and(|flags| flags & flag::PROTECTED != 0)
}
