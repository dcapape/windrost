//! How the chip is told to come into a network, and with what keys.

use crate::orders::half;
use crate::search::name;
use alloc::vec::Vec;
use wifi::Mac;

/// What the elements of security that are asked for mean for the chip.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Wanted {
    pub methods: u32,
    pub ciphers: u32,
    /// Of the orders of the network: 1 if it can be, 2 if it has to be.
    pub protection: u32,
}

impl Wanted {
    /// `None` if there is something that the chip is not going to be able to do here.
    pub fn read(element: &[u8]) -> Option<Self> {
        const HEADER: usize = 4;
        let mut rest = element.get(HEADER..)?;
        let (everyone, after) = rest.split_first_chunk::<4>()?;
        rest = after;
        let mut ciphers = cipher(everyone)?;
        let mut list = || {
            let count = usize::from(half(rest, 0)?);
            let all = rest.get(2..2 + 4 * count)?;
            rest = &rest[2 + 4 * count..];
            all.first_chunk::<4>().copied()
        };
        let (own, method) = (list()?, list()?);
        ciphers |= cipher(&own)?;
        let methods = match method {
            [0x00, 0x0F, 0xAC, 2] => 0x80,
            [0x00, 0x0F, 0xAC, 6] => 0x8000,
            _ => return None,
        };
        let abilities = half(rest, 0).unwrap_or_default();
        let protection = match abilities >> 6 & 3 {
            0 => 0,
            2 => 1,
            _ => 2,
        };
        Some(Self {
            methods,
            ciphers,
            protection,
        })
    }
}

fn cipher(suite: &[u8; 4]) -> Option<u32> {
    match suite {
        [0x00, 0x0F, 0xAC, 2] => Some(2),
        [0x00, 0x0F, 0xAC, 4] => Some(4),
        _ => None,
    }
}

/// The network to come into.
pub(crate) struct Entry<'a> {
    pub name: &'a [u8],
    pub mac: Mac,
    /// The channel, as the chip writes it.
    pub place: u16,
}

impl Entry<'_> {
    /// With how it has to look for it. There are two ways of telling it.
    pub fn long(&self, is_new: bool) -> Vec<u8> {
        /// How long it asks, how long it listens if it cannot ask, and every how long it asks again.
        const ASK: u32 = 320;
        const LISTEN: u32 = 400;
        const EVERY: u32 = 20;
        let mut order = Vec::new();
        if is_new {
            order.extend([1, 0, 0, 0]);
        }
        order.extend(name(self.name));
        order.extend([0xFF, 0, 0, 0]);
        for time in [ASK / EVERY, ASK, LISTEN, !0] {
            order.extend(time.to_le_bytes());
        }
        if is_new {
            order.extend([1, 0, 0, 0]);
        }
        self.place(&mut order);
        order
    }

    /// The old way, that all of them know.
    pub fn short(&self) -> Vec<u8> {
        let mut order = Vec::from(name(self.name));
        self.place(&mut order);
        order.extend([0; 2]);
        order
    }

    fn place(&self, order: &mut Vec<u8>) {
        order.extend(self.mac);
        order.extend([0; 2]);
        order.extend(1u32.to_le_bytes());
        order.extend(self.place.to_le_bytes());
    }
}

/// A key, for the chip. Without data, the one that there was is forgotten.
pub(crate) struct Told<'a> {
    pub number: u8,
    pub data: &'a [u8],
    pub cipher: u32,
    pub is_for_all: bool,
    pub sequence: Option<[u8; 6]>,
    /// Of whom it is, if it is not of everyone.
    pub mac: Mac,
}

impl Told<'_> {
    pub fn write(&self) -> [u8; 164] {
        const IS_FOR_ALL: u32 = 2;
        let mut order = [0; 164];
        let mut put = |at: usize, data: &[u8]| order[at..at + data.len()].copy_from_slice(data);
        put(0, &[self.number]);
        put(4, &[self.data.len() as u8]);
        put(8, &self.data[..self.data.len().min(32)]);
        put(112, &self.cipher.to_le_bytes());
        if self.is_for_all {
            put(116, &IS_FOR_ALL.to_le_bytes());
        }
        if let Some(sequence) = self.sequence {
            put(132, &[1]);
            put(140, &sequence[2..]);
            put(144, &sequence[..2]);
        }
        put(156, &self.mac);
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_for() {
        let start = [
            48, 20, 1, 0, 0x00, 0x0F, 0xAC, 2, 1, 0, 0x00, 0x0F, 0xAC, 4, 1, 0, 0x00, 0x0F, 0xAC,
        ];
        let with = |method, abilities| [&start[..], &[method, abilities, 0]].concat();
        let read = |method, abilities| Wanted::read(&with(method, abilities));
        let usual = Wanted {
            methods: 0x80,
            ciphers: 6,
            protection: 0,
        };
        assert_eq!(read(2, 0), Some(usual));
        assert_eq!(read(6, 0x80).unwrap().protection, 1);
        assert_eq!(
            read(6, 0xC0).unwrap(),
            Wanted {
                methods: 0x8000,
                protection: 2,
                ..usual
            }
        );
        // WPA3.
        assert_eq!(read(8, 0xC0), None);
        let whole = with(2, 0);
        for size in 0..whole.len() - 2 {
            assert_eq!(Wanted::read(&whole[..size]), None);
        }
    }

    #[test]
    fn sizes() {
        let entry = Entry {
            name: b"casa",
            mac: [2; 6],
            place: 0xD024,
        };
        assert_eq!(entry.long(false).len(), 70);
        assert_eq!(entry.long(true).len(), 78);
        assert_eq!(entry.short().len(), 52);
    }
}
