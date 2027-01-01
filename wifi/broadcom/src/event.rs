//! What the chip says that has happened to it. It comes in Ethernet frames of a protocol of Broadcom.

use alloc::vec::Vec;
use wifi::Mac;

/// The protocol of these frames.
pub(crate) const PROTOCOL: [u8; 2] = [0x88, 0x6C];

/// What has happened.
pub(crate) mod what {
    /// It has finished trying to come into a network.
    pub const NAME: u32 = 0;
    pub const PUT_OUT: u32 = 5;
    pub const PUT_OUT_BY_NETWORK: u32 = 6;
    pub const LEFT_BY_NETWORK: u32 = 12;
    pub const LINK: u32 = 16;
    pub const INTERFACE: u32 = 54;
    pub const FOUND: u32 = 69;

    pub const ALL: [u32; 7] = [
        NAME,
        PUT_OUT,
        PUT_OUT_BY_NETWORK,
        LEFT_BY_NETWORK,
        LINK,
        INTERFACE,
        FOUND,
    ];
}

/// How it has gone.
pub(crate) mod status {
    pub const RIGHT: u32 = 0;
    pub const NO_NETWORK: u32 = 3;
    /// There is still more to come.
    pub const PART: u32 = 8;
}

#[derive(Debug, PartialEq)]
pub(crate) struct Event {
    pub what: u32,
    /// Of the link: that there is one.
    pub is_up: bool,
    pub status: u32,
    pub reason: u32,
    pub mac: Mac,
    pub data: Vec<u8>,
}

impl Event {
    pub fn read(frame: &[u8]) -> Option<Self> {
        const HEADER: usize = 72;
        /// The start of what is of Broadcom: its number, and that it is news.
        const MAKER: [u8; 5] = [0x00, 0x10, 0x18, 0x00, 0x01];
        let (header, data) = frame.split_first_chunk::<HEADER>()?;
        if header[12..14] != PROTOCOL || header[19..24] != MAKER {
            return None;
        }
        let word = |at: usize| {
            u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
        };
        // Only the first interface is used.
        if header[70] != 0 {
            return None;
        }
        Some(Self {
            what: word(28),
            is_up: header[27] & 1 != 0,
            status: word(32),
            reason: word(36),
            mac: *header[48..].first_chunk()?,
            data: data.get(..usize::try_from(word(44)).ok()?)?.to_vec(),
        })
    }
}

/// Which ones it has to say: a bit for each one.
pub(crate) fn wanted() -> [u8; 27] {
    let mut mask = [0; 27];
    for what in what::ALL {
        mask[what as usize / 8] |= 1 << (what % 8);
    }
    mask
}
