//! The elements, which are the pieces with which networks and cards say what they are like (9.4.2).

use alloc::vec::Vec;

pub mod kind {
    pub const NAME: u8 = 0;
    pub const RATES: u8 = 1;
    pub const CHANNEL: u8 = 3;
    pub const TRAFFIC: u8 = 5;
    pub const COUNTRY: u8 = 7;
    pub const HT: u8 = 45;
    pub const SECURITY: u8 = 48;
    pub const MORE_RATES: u8 = 50;
    pub const HT_OPERATION: u8 = 61;
    pub const EXTENDED: u8 = 127;
    pub const VHT: u8 = 191;
    pub const VHT_OPERATION: u8 = 192;
    pub const VENDOR: u8 = 221;
    pub const MORE_SECURITY: u8 = 244;
    /// The number of these goes inside.
    pub const LONGER: u8 = 255;
}

pub mod longer {
    pub const HE: u8 = 35;
    pub const HE_OPERATION: u8 = 36;
    pub const EHT_OPERATION: u8 = 106;
    pub const EHT: u8 = 108;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Element<'a> {
    pub kind: u8,
    pub body: &'a [u8],
    /// With its kind and its size.
    pub whole: &'a [u8],
}

/// Those that are whole: a cut one ends the list.
pub fn read(mut data: &[u8]) -> impl Iterator<Item = Element<'_>> {
    core::iter::from_fn(move || {
        let &[kind, size, ..] = data else {
            return None;
        };
        let (whole, rest) = data.split_at_checked(2 + usize::from(size))?;
        data = rest;
        let body = &whole[2..];
        Some(Element { kind, body, whole })
    })
}

/// The first one of a kind.
pub fn find(data: &[u8], kind: u8) -> Option<Element<'_>> {
    read(data).find(|element| element.kind == kind)
}

/// One of those that have their number inside. What it returns is what follows it.
pub fn find_longer(data: &[u8], number: u8) -> Option<&[u8]> {
    let longer = read(data).filter(|element| element.kind == kind::LONGER);
    longer
        .filter_map(|element| element.body.split_first())
        .find(|(first, _)| **first == number)
        .map(|(_, rest)| rest)
}

/// The body has 255 bytes at most.
pub fn write(target: &mut Vec<u8>, kind: u8, body: &[u8]) {
    let body = &body[..body.len().min(255)];
    target.extend([kind, body.len() as u8]);
    target.extend(body);
}

/// The speeds, in units of 500 kb/s, in one element or in two.
pub fn write_rates(target: &mut Vec<u8>, rates: &[u8]) {
    let (first, more) = rates.split_at(rates.len().min(8));
    write(target, kind::RATES, first);
    if !more.is_empty() {
        write(target, kind::MORE_RATES, more);
    }
}
