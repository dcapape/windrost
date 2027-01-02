//! Remote procedure calls, without what depends on the system: the messages that two computers, or
//! two programs, send each other (`pdu`), how an address is written in them (`tower`), and how the
//! arguments of a function are written (`ndr`). `rpcrt4.dll` does the rest.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod mapper;
pub mod ndr;
pub mod pdu;
pub mod tower;

/// The codes of `rpcnterr.h` that are said here.
pub mod error {
    pub const ACCESS_DENIED: i32 = 5;
    pub const OUT_OF_MEMORY: i32 = 14;
    pub const PROTOCOL: i32 = 1728;
    pub const PROCNUM_OUT_OF_RANGE: i32 = 1745;
    pub const INVALID_TAG: i32 = 1733;
    pub const INVALID_BOUND: i32 = 1734;
    pub const CANNOT_SUPPORT: i32 = 1764;
    pub const NULL_REFERENCE: i32 = 1780;
    pub const ENUM_OUT_OF_RANGE: i32 = 1781;
    pub const BAD_STUB_DATA: i32 = 1783;
}

pub type Result<T = ()> = core::result::Result<T, i32>;

/// Which interface, or in which format: an identifier, as it is in memory, and its version.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Syntax {
    pub id: [u8; 16],
    pub major: u16,
    pub minor: u16,
}

impl Syntax {
    /// The format that everybody knows: 8a885d04-1ceb-11c9-9fe8-08002b104860, version 2.
    pub const NDR: Self = Self {
        id: [
            0x04, 0x5D, 0x88, 0x8A, 0xEB, 0x1C, 0xC9, 0x11, 0x9F, 0xE8, 0x08, 0x00, 0x2B, 0x10,
            0x48, 0x60,
        ],
        major: 2,
        minor: 0,
    };

    pub fn bytes(&self) -> [u8; 20] {
        let mut all = [0; 20];
        all[..16].copy_from_slice(&self.id);
        all[16..18].copy_from_slice(&self.major.to_le_bytes());
        all[18..].copy_from_slice(&self.minor.to_le_bytes());
        all
    }

    pub fn read(bytes: &[u8; 20]) -> Self {
        let [id @ .., a, b, c, d] = *bytes;
        Self {
            id,
            major: u16::from_le_bytes([a, b]),
            minor: u16::from_le_bytes([c, d]),
        }
    }

    /// Whether a server that has this one attends whoever asks for the other one.
    pub fn attends(&self, wanted: &Self) -> bool {
        self.id == wanted.id && self.major == wanted.major && self.minor >= wanted.minor
    }
}
