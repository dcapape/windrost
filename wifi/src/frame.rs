//! The frames: those that networks and cards use to understand each other, and those of the data,
//! which go in and out as if they were from an Ethernet card (9.2 and 9.3).

use crate::Mac;
use alloc::vec::Vec;

/// The first byte, with the version always at zero.
pub mod kind {
    pub const ASK_IN: u8 = 0x00;
    pub const ANSWER_IN: u8 = 0x10;
    pub const PROBE: u8 = 0x40;
    pub const ANSWER_PROBE: u8 = 0x50;
    pub const BEACON: u8 = 0x80;
    pub const LEAVE: u8 = 0xA0;
    pub const PROVE: u8 = 0xB0;
    pub const PUT_OUT: u8 = 0xC0;
    pub const ACTION: u8 = 0xD0;
    pub const DATA: u8 = 0x08;
    pub const EMPTY: u8 = 0x48;
    pub const PRIORITY_DATA: u8 = 0x88;
}

/// The second byte.
pub mod flag {
    /// To the network, and from it. With both, it goes between two access points.
    pub const TO: u8 = 1;
    pub const FROM: u8 = 2;
    pub const MORE_PIECES: u8 = 4;
    pub const AGAIN: u8 = 8;
    pub const PROTECTED: u8 = 0x40;
    /// It has four bytes more.
    pub const ORDER: u8 = 0x80;
}

const HEADER: usize = 24;
/// What goes before the data to say of what protocol they are.
const PROTOCOL: [u8; 6] = [0xAA, 0xAA, 3, 0, 0, 0];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Frame<'a> {
    pub kind: u8,
    pub flags: u8,
    /// Who has to hear it, who sends it and, between both, what each kind says.
    pub to: Mac,
    pub from: Mac,
    pub third: Mac,
    pub sequence: u16,
    pub body: &'a [u8],
}

impl<'a> Frame<'a> {
    pub fn read(frame: &'a [u8]) -> Option<Self> {
        const MANAGEMENT: u8 = 0;
        const DATA: u8 = 2;
        const HAS_PRIORITY: u8 = 0x80;
        let (header, mut body) = frame.split_first_chunk::<HEADER>()?;
        let (kind, flags) = (header[0], header[1]);
        if kind & 3 != 0 {
            return None;
        }
        let is_ordered = flags & flag::ORDER != 0;
        let more = match kind >> 2 & 3 {
            MANAGEMENT if is_ordered => 4,
            MANAGEMENT => 0,
            // Those with four addresses are not for a computer.
            DATA if flags & (flag::TO | flag::FROM) == flag::TO | flag::FROM => return None,
            DATA if kind & HAS_PRIORITY == 0 => 0,
            DATA if is_ordered => 6,
            DATA => 2,
            _ => return None,
        };
        body = body.get(more..)?;
        let address = |at: usize| header[at..at + 6].try_into().expect("it fits");
        Some(Self {
            kind,
            flags,
            to: address(4),
            from: address(10),
            third: address(16),
            sequence: u16::from_le_bytes([header[22], header[23]]),
            body,
        })
    }

    /// The card puts the time and the number.
    fn start(kind: u8, flags: u8, [to, from, third]: [Mac; 3]) -> Vec<u8> {
        let mut frame = Vec::from([kind, flags, 0, 0]);
        frame.extend(to);
        frame.extend(from);
        frame.extend(third);
        frame.extend([0, 0]);
        frame
    }
}

/// One of those that are not data, for that network or from it.
pub fn management(kind: u8, to: Mac, from: Mac, network: Mac, body: &[u8]) -> Vec<u8> {
    let mut frame = Frame::start(kind, 0, [to, from, network]);
    frame.extend(body);
    frame
}

/// Turns an Ethernet frame into one for the network. With `priority`, it says which one it has, that
/// networks need for everything that came after 802.11g. `None` if it is not one.
pub fn from_ethernet(ethernet: &[u8], network: Mac, priority: Option<u8>) -> Option<Vec<u8>> {
    let (header, data) = ethernet.split_first_chunk::<14>()?;
    let to = header[..6].try_into().expect("it fits");
    let from = header[6..12].try_into().expect("it fits");
    let kind = match priority {
        Some(_) => kind::PRIORITY_DATA,
        None => kind::DATA,
    };
    let mut frame = Frame::start(kind, flag::TO, [network, from, to]);
    if let Some(priority) = priority {
        frame.extend([priority & 7, 0]);
    }
    let protocol = u16::from_be_bytes([header[12], header[13]]);
    // Below this it is not a protocol, but a size, and the data already say what they are.
    if protocol >= 0x600 {
        frame.extend(PROTOCOL);
        frame.extend(&header[12..14]);
    }
    frame.extend(data);
    Some(frame)
}

/// The Ethernet frames that one of data brings: usually one, but there may be several together. The
/// card has already decrypted it.
pub fn to_ethernet(data: &[u8], mut take: impl FnMut(&[u8])) {
    const NO_DATA: u8 = 0x40;
    const ARE_SEVERAL: u8 = 0x80;
    let Some(frame) = Frame::read(data) else {
        return;
    };
    let is_data = frame.kind >> 2 & 3 == 2 && frame.kind & NO_DATA == 0;
    // Nobody asks for frames in pieces, and mixing them has been a way of getting in.
    let is_piece = frame.flags & flag::MORE_PIECES != 0 || frame.sequence & 0xF != 0;
    if !is_data || is_piece || frame.flags & flag::FROM == 0 {
        return;
    }
    let has_priority = frame.kind & 0x80 != 0;
    if !has_priority || data[HEADER] & ARE_SEVERAL == 0 {
        one_to_ethernet(frame.to, frame.third, frame.body, &mut take);
        return;
    }
    let mut rest = frame.body;
    while let Some((header, body)) = rest.split_first_chunk::<14>() {
        let size = usize::from(u16::from_be_bytes([header[12], header[13]]));
        let Some(body) = body.get(..size) else {
            return;
        };
        let to: Mac = header[..6].try_into().expect("it fits");
        // One that starts like the data of a frame has been put there by whoever wants its content
        // to be taken as frames.
        if to == PROTOCOL {
            return;
        }
        let from = header[6..12].try_into().expect("it fits");
        one_to_ethernet(to, from, body, &mut take);
        // Each one starts at a multiple of four.
        rest = rest.get((14 + size).next_multiple_of(4)..).unwrap_or(&[]);
    }
}

fn one_to_ethernet(to: Mac, from: Mac, body: &[u8], take: &mut impl FnMut(&[u8])) {
    let mut ethernet = Vec::with_capacity(14 + body.len());
    ethernet.extend(to);
    ethernet.extend(from);
    match body.strip_prefix(&PROTOCOL) {
        Some(rest) if rest.len() >= 2 => ethernet.extend(rest),
        _ => {
            ethernet.extend((body.len() as u16).to_be_bytes());
            ethernet.extend(body);
        }
    }
    take(&ethernet);
}
