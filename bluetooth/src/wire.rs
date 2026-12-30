//! Reading and writing what travels, which almost always goes from the lowest byte.

use crate::Address;
use alloc::vec::Vec;

/// What is left to read. Each function takes from the front, if there is enough.
#[derive(Clone, Copy)]
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    pub fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.array().map(|[byte]| byte)
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn u128(&mut self) -> Option<u128> {
        self.array().map(u128::from_le_bytes)
    }

    /// From the highest byte, as in SDP.
    pub fn high_u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_be_bytes)
    }

    pub fn address(&mut self) -> Option<Address> {
        let [a, b, c, d, e, f] = self.array()?;
        Some(u64::from_le_bytes([a, b, c, d, e, f, 0, 0]))
    }
}

/// An address as it travels.
pub fn address(address: Address) -> [u8; 6] {
    let [a, b, c, d, e, f, ..] = address.to_le_bytes();
    [a, b, c, d, e, f]
}

/// Adds what is needed to a message, one thing after another.
pub trait Write {
    fn put(self, bytes: impl AsRef<[u8]>) -> Self;
}

impl Write for Vec<u8> {
    fn put(mut self, bytes: impl AsRef<[u8]>) -> Self {
        self.extend_from_slice(bytes.as_ref());
        self
    }
}

/// The text of a name, which ends in a zero if it does not fill its place.
pub fn name(bytes: &[u8]) -> alloc::string::String {
    let end = bytes.iter().position(|&byte| byte == 0);
    alloc::string::String::from_utf8_lossy(&bytes[..end.unwrap_or(bytes.len())]).into_owned()
}
