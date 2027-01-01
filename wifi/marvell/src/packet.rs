//! What goes with each frame that is given to the chip or that comes from it, and how the frames of 802.11
//! that the rest of the system wants are turned into the Ethernet ones of the chip and the other way round.

use crate::orders::{address, half};
use alloc::vec::Vec;
use wifi::frame::{flag, kind};
use wifi::{EVERYONE, Mac};
use wifi_card::air;

/// What it is, for the chip.
pub(crate) mod what {
    pub const ETHERNET: u16 = 0;
    /// One of those that networks and cards use to understand each other.
    pub const ORDER: u16 = 0xE5;
    pub const SEVERAL: u16 = 0xE6;
    /// The network does not send again the ones before a number.
    pub const SKIP: u16 = 0xE7;
}

/// The header of what is sent.
const HEADER: usize = 20;
/// What goes before the data to say of what protocol they are.
const PROTOCOL: [u8; 6] = [0xAA, 0xAA, 3, 0, 0, 0];
/// The same, for those that a bridge has brought from Ethernet.
const OF_BRIDGE: [u8; 6] = [0xAA, 0xAA, 3, 0, 0, 0xF8];
/// Below this it is not a protocol, but a size.
const LEAST_PROTOCOL: u16 = 0x600;

fn header(size: u16, start: u16, what: u16, priority: u8, mark: u8) -> Vec<u8> {
    const SAY_WHEN_IT_GOES: u8 = 0x20;
    let mut all = Vec::with_capacity(HEADER + usize::from(size));
    all.extend([0, 0]);
    for one in [size, start, what] {
        all.extend(one.to_le_bytes());
    }
    all.extend([0; 4]);
    let flags = if mark == 0 { 0 } else { SAY_WHEN_IT_GOES };
    all.extend([priority, flags, 0, 0, 0, mark, 0, 0]);
    all
}

/// An Ethernet frame. With a `mark`, the chip says when it has gone out.
pub(crate) fn ethernet(frame: &[u8], priority: u8, mark: u8) -> Option<Vec<u8>> {
    let size = u16::try_from(frame.len()).ok()?;
    let mut all = header(size, HEADER as u16, what::ETHERNET, priority, mark);
    all.extend(frame);
    Some(all)
}

/// One that is not of data, which the chip sends as it is. It wants a fourth address in the middle.
pub(crate) fn order(frame: &[u8]) -> Option<Vec<u8>> {
    const PRIORITY: u8 = 7;
    /// What goes before the size that is counted from.
    const BEFORE: usize = 8;
    let (start, body) = frame.split_first_chunk::<24>()?;
    let inside = u16::try_from(30 + body.len()).ok()?;
    let skips = (HEADER + BEFORE) as u16;
    let mut all = header(inside.checked_add(2)?, skips, what::ORDER, PRIORITY, 0);
    all.extend(u32::from(what::ORDER).to_le_bytes());
    all.extend([0; 4]);
    all.extend(inside.to_le_bytes());
    all.extend(start);
    all.extend(EVERYONE);
    all.extend(body);
    Some(all)
}

/// Something that has arrived.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Arrived {
    pub what: u16,
    /// The number of 802.11, and in one that says what is not going to come, the first that will.
    pub number: u16,
    pub priority: u8,
    pub signal: i8,
    pub data: Vec<u8>,
}

impl Arrived {
    pub fn read(all: &[u8]) -> Option<Self> {
        const HEADER: usize = 19;
        let header: &[u8; HEADER] = all.first_chunk()?;
        let what = half(header, 6)?;
        let (size, start) = (half(header, 2)?.into(), half(header, 4)?.into());
        let data: &[u8] = match what {
            what::SKIP => &[],
            _ => all.get(start..)?.get(..size)?,
        };
        // It says how much stronger than the noise it is, and how much noise there is.
        let signal = i16::from(header[12] as i8) + i16::from(header[13] as i8);
        Some(Self {
            what,
            number: half(header, 8)? & 0xFFF,
            priority: header[10] & 7,
            signal: signal.clamp(-128, 0) as i8,
            data: data.to_vec(),
        })
    }

    /// The Ethernet frames that it brings: one, or several together.
    pub fn frames(&self, mut take: impl FnMut(Mac, Mac, &[u8])) {
        if self.what != what::SEVERAL {
            let Some((to, from, rest)) = addresses(&self.data) else {
                return;
            };
            let Some(size) = half(rest, 0).map(u16::swap_bytes) else {
                return;
            };
            if size >= LEAST_PROTOCOL {
                take(to, from, &[&PROTOCOL, rest].concat());
            } else {
                // What comes after may be there only to fill.
                let body = &rest[2..];
                take(to, from, &usual(&body[..body.len().min(size.into())]));
            }
            return;
        }
        // One whose first address starts like the data of a frame has been made by whoever wants its
        // content to be taken as frames.
        if self.data.starts_with(&PROTOCOL) {
            return;
        }
        let mut rest = &self.data[..];
        while let Some((to, from, body)) = addresses(rest) {
            let Some(size) = half(body, 0).map(|size| usize::from(size.swap_bytes())) else {
                return;
            };
            let Some(body) = body[2..].get(..size) else {
                return;
            };
            take(to, from, &usual(body));
            // Each one starts at a multiple of four.
            rest = rest.get((14 + size).next_multiple_of(4)..).unwrap_or(&[]);
        }
    }

    /// One of those that are not of data, as it was in the air. The chip puts a fourth address in the
    /// middle.
    pub fn order(&self) -> Option<Vec<u8>> {
        const FOURTH: core::ops::Range<usize> = 24..30;
        let size = usize::from(half(&self.data, 0)?);
        let frame = self.data[2..].get(..size)?;
        if frame.len() < FOURTH.end || frame[0] & 0x0F != 0 {
            return None;
        }
        Some([&frame[..FOURTH.start], &frame[FOURTH.end..]].concat())
    }

    /// Whether it is only for one: those are the ones that the network numbers to be put in order.
    pub fn is_for_one(&self) -> bool {
        self.what == what::SEVERAL || self.data.first().is_some_and(|byte| byte & 1 == 0)
    }
}

fn addresses(data: &[u8]) -> Option<(Mac, Mac, &[u8])> {
    Some((address(data, 0)?, address(data, 6)?, &data[12..]))
}

/// The data of a frame, with the usual way of saying the protocol if they have the other one.
fn usual(body: &[u8]) -> Vec<u8> {
    match body.strip_prefix(&OF_BRIDGE) {
        Some(rest) if rest.len() >= 2 => [&PROTOCOL, rest].concat(),
        _ => body.to_vec(),
    }
}

/// A frame of data of 802.11 from that network, with a body that says its protocol.
pub(crate) fn from_network(network: Mac, to: Mac, from: Mac, body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(24 + body.len());
    frame.extend([kind::DATA, flag::FROM, 0, 0]);
    frame.extend(to);
    frame.extend(network);
    frame.extend(from);
    frame.extend([0; 2]);
    frame.extend(body);
    frame
}

/// The Ethernet frame that one of data of 802.11 for the network has inside.
pub(crate) fn to_ethernet(frame: &[u8]) -> Option<Vec<u8>> {
    let body = frame.get(air::header(frame)?..)?;
    let mut ethernet = Vec::with_capacity(14 + body.len());
    ethernet.extend(&frame[16..22]);
    ethernet.extend(&frame[10..16]);
    match body.strip_prefix(&PROTOCOL) {
        Some(rest) if rest.len() >= 2 => ethernet.extend(rest),
        _ => {
            ethernet.extend(u16::try_from(body.len()).ok()?.to_be_bytes());
            ethernet.extend(body);
        }
    }
    Some(ethernet)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrived(what: u16, data: &[u8]) -> Arrived {
        let mut all = Vec::from([0; 24]);
        all[2..4].copy_from_slice(&(data.len() as u16).to_le_bytes());
        (all[4], all[6]) = (24, what as u8);
        (all[8], all[9], all[10]) = (0x34, 0x12, 5);
        (all[12], all[13]) = (40, -95i8 as u8);
        all.extend(data);
        Arrived::read(&all).unwrap()
    }

    fn frames(one: &Arrived) -> Vec<(u8, u8, Vec<u8>)> {
        let mut all = Vec::new();
        one.frames(|to, from, body| all.push((to[0], from[0], body.to_vec())));
        all
    }

    #[test]
    fn what_is_sent() {
        let one = ethernet(&[7; 60], 5, 0).unwrap();
        let header = [0, 0, 60, 0, 20, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!((&one[..20], one.len()), (&header[..], 80));
        let one = ethernet(&[7; 60], 0, 9).unwrap();
        assert_eq!((one[13], one[17]), (0x20, 9));
        let frame: Vec<u8> = (0..34).collect();
        let one = order(&frame).unwrap();
        assert_eq!(one[..13], [0, 0, 42, 0, 28, 0, 0xE5, 0, 0, 0, 0, 0, 7]);
        assert_eq!(one[20..30], [0xE5, 0, 0, 0, 0, 0, 0, 0, 40, 0]);
        assert_eq!(one[30..54], frame[..24]);
        assert_eq!(one[54..60], [0xFF; 6]);
        assert_eq!(one[60..], frame[24..]);
        assert_eq!(order(&frame[..23]), None);
        assert_eq!(ethernet(&[0; 0x1_0000], 0, 0), None);
    }

    #[test]
    fn what_arrives() {
        let start = [[2; 6], [4; 6]].concat();
        let with = |rest: &[&[u8]]| [&start[..], &rest.concat()].concat();
        let ip = [&PROTOCOL[..], &[8, 0, 1, 2]].concat();
        let expected = [(2, 4, ip.clone())];
        let one = arrived(0, &with(&[&[8, 0, 1, 2]]));
        assert_eq!((one.number, one.priority, one.signal), (0x234, 5, -55));
        assert_eq!(frames(&one), expected);
        // The two ways of saying the protocol, with something to fill at the end.
        for front in [PROTOCOL, OF_BRIDGE] {
            let one = arrived(0, &with(&[&[0, 10], &front, &[8, 0, 1, 2, 0, 0]]));
            assert_eq!(frames(&one), expected);
        }
        // One without any.
        let one = arrived(0, &with(&[&[0, 3], &[0x42, 0x42, 3]]));
        assert_eq!(frames(&one), [(2, 4, [0x42, 0x42, 3].into())]);
        for size in 0..14 {
            assert_eq!(frames(&arrived(0, &with(&[&[8, 0]])[..size])), []);
        }
    }

    #[test]
    fn several_together() {
        let ip = [&PROTOCOL[..], &[8, 0, 1]].concat();
        let one = |to: u8| [&[to; 6][..], &[4; 6], &[0, 9], &ip].concat();
        let both = [&one(2)[..], &[0], &one(6)].concat();
        let all = arrived(0xE6, &both);
        assert_eq!(frames(&all), [(2, 4, ip.clone()), (6, 4, ip.clone())]);
        // The second one is cut.
        let cut = arrived(0xE6, &both[..both.len() - 1]);
        assert_eq!(frames(&cut).len(), 1);
        // Made from something that was one alone.
        let mut bad = both.clone();
        bad[..6].copy_from_slice(&PROTOCOL);
        assert_eq!(frames(&arrived(0xE6, &bad)), []);
    }

    #[test]
    fn orders_that_arrive() {
        let frame: Vec<u8> = [0xB0].into_iter().chain(1..40).collect();
        let with = |size: u16| arrived(0xE5, &[&size.to_le_bytes()[..], &frame].concat());
        let read = with(40).order().unwrap();
        assert_eq!(read, [&frame[..24], &frame[30..]].concat());
        assert_eq!(with(41).order(), None);
        assert_eq!(with(29).order(), None);
        assert_eq!(arrived(0xE5, &[1]).order(), None);
    }
}
