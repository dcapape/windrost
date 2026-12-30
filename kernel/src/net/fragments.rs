//! The packets that do not fit in a frame: they are split on sending (RFC 791 and RFC 8200), and
//! those that arrive in pieces are joined.

use super::counters;
use super::packet::{HOP_BY_HOP, LONG_HEADER, checksum, u16_at, u32_at};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::vec::Vec;
use comun::nt::counter;

/// How long to wait for the missing pieces.
const PATIENCE: u64 = 60 * TICKS_PER_SECOND;
/// Incomplete packets that are kept. With more, the oldest one is forgotten.
const MOST: usize = 16;
/// None is larger.
const LONGEST: usize = 65535;
const IP_HEADER: usize = 20;
/// What follows the header of a piece in IPv6.
const FRAGMENT: u8 = 44;
const FRAGMENT_HEADER: usize = 8;

/// A received piece.
struct Piece<'a> {
    /// What all those of a packet have in common: addresses, protocol and number.
    key: Vec<u8>,
    /// What comes first in each piece, as it will be in the whole one.
    head: Vec<u8>,
    at: usize,
    has_more: bool,
    data: &'a [u8],
}

/// A packet with missing pieces.
struct Partial {
    key: Vec<u8>,
    /// The header of the first piece.
    head: Option<Vec<u8>>,
    pieces: Vec<(usize, Vec<u8>)>,
    /// It is known when the last one arrives.
    total: Option<usize>,
    until: u64,
}

pub enum Added {
    /// It is not a piece.
    Other,
    /// More are missing.
    Waiting,
    Whole(Vec<u8>),
}

pub struct Fragments(Vec<Partial>);

impl<'a> Piece<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        match data.first()? >> 4 {
            4 => Self::parse_short(data),
            6 => Self::parse_long(data),
            _ => None,
        }
    }

    fn parse_short(data: &'a [u8]) -> Option<Self> {
        const MORE: u16 = 0x2000;
        if data.len() < IP_HEADER {
            return None;
        }
        let header = (data[0] & 0xF) as usize * 4;
        let (total, place) = (u16_at(data, 2) as usize, u16_at(data, 6));
        let is_whole = place & 0x3FFF == 0;
        let fits = header >= IP_HEADER && (header..=data.len()).contains(&total);
        if is_whole || !fits || checksum(&[&data[..header]]) != 0 {
            return None;
        }
        let mut head = data[..header].to_vec();
        head[6..8].fill(0);
        Some(Self {
            key: [&data[4..6], &data[9..10], &data[12..20]].concat(),
            head,
            at: (place & 0x1FFF) as usize * 8,
            has_more: place & MORE != 0,
            data: &data[header..total],
        })
    }

    fn parse_long(data: &'a [u8]) -> Option<Self> {
        const ROUTING: u8 = 43;
        const FOR_TARGET: u8 = 60;
        if data.len() < LONG_HEADER {
            return None;
        }
        let data = data.get(..LONG_HEADER + u16_at(data, 4) as usize)?;
        // Other options may come before it, and they go in all the pieces.
        let (mut next, mut at) = (6, LONG_HEADER);
        while matches!(data[next], HOP_BY_HOP | ROUTING | FOR_TARGET) {
            let length = *data.get(at + 1)? as usize;
            (next, at) = (at, at + 8 + length * 8);
        }
        if data[next] != FRAGMENT || data.len() < at + FRAGMENT_HEADER {
            return None;
        }
        let mut head = data[..at].to_vec();
        head[next] = data[at];
        let place = u16_at(data, at + 2);
        Some(Self {
            key: [&data[at + 4..at + 8], &data[8..40]].concat(),
            head,
            at: (place & !7) as usize,
            has_more: place & 1 != 0,
            data: &data[at + FRAGMENT_HEADER..],
        })
    }
}

impl Partial {
    /// Stores a piece. If it does not match the others, the whole packet is invalid.
    fn add(&mut self, piece: &Piece) -> bool {
        let end = piece.at + piece.data.len();
        let is_even = piece.data.len().is_multiple_of(8);
        let is_past = self.total.is_some_and(|total| end > total);
        if end > LONGEST || piece.has_more && !is_even || is_past {
            return false;
        }
        for (at, known) in &self.pieces {
            let is_same = *at == piece.at && known.len() == piece.data.len();
            if is_same {
                return true; // ha llegado dos veces
            }
            if *at < end && piece.at < at + known.len() {
                return false;
            }
        }
        if !piece.has_more {
            let is_short = |one: &(usize, Vec<u8>)| one.0 + one.1.len() > end;
            if self.total.is_some() || self.pieces.iter().any(is_short) {
                return false;
            }
            self.total = Some(end);
        }
        if piece.at == 0 {
            self.head = Some(piece.head.clone());
        }
        self.pieces.push((piece.at, piece.data.to_vec()));
        true
    }

    /// The packet, if it is all there.
    fn whole(&mut self) -> Option<Vec<u8>> {
        let found: usize = self.pieces.iter().map(|one| one.1.len()).sum();
        // Since they do not overlap, if they add up to its size none is missing.
        if self.total != Some(found) {
            return None;
        }
        let mut packet = self.head.clone()?;
        let header = packet.len();
        self.pieces.sort_by_key(|one| one.0);
        for (_, data) in &self.pieces {
            packet.extend_from_slice(data);
        }
        if packet[0] >> 4 == 4 {
            let total = u16::try_from(packet.len()).ok()?;
            packet[2..4].copy_from_slice(&total.to_be_bytes());
            seal(&mut packet, header);
        } else {
            let length = u16::try_from(packet.len() - LONG_HEADER).ok()?;
            packet[4..6].copy_from_slice(&length.to_be_bytes());
        }
        Some(packet)
    }
}

/// Sets the checksum of an IPv4 header.
pub fn seal(packet: &mut [u8], header: usize) {
    packet[10..12].fill(0);
    let sum = checksum(&[&packet[..header]]);
    packet[10..12].copy_from_slice(&sum.to_be_bytes());
}

impl Fragments {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    /// Checks whether what has arrived is a piece, and whether it completes the packet.
    pub fn add(&mut self, data: &[u8]) -> Added {
        let Some(piece) = Piece::parse(data) else {
            return Added::Other;
        };
        let now = ticks();
        let is_long = data[0] >> 4 == 6;
        let lose = || counters::add_long(is_long, counter::NOT_JOINED);
        self.0.retain(|partial| {
            let is_in_time = partial.until > now;
            if !is_in_time {
                lose();
            }
            is_in_time
        });
        let known = self.0.iter().position(|one| one.key == piece.key);
        let at = known.unwrap_or_else(|| {
            if self.0.len() == MOST {
                lose();
                self.0.remove(0);
            }
            self.0.push(Partial {
                key: piece.key.clone(),
                head: None,
                pieces: Vec::new(),
                total: None,
                until: now + PATIENCE,
            });
            self.0.len() - 1
        });
        if !self.0[at].add(&piece) {
            lose();
            self.0.remove(at);
            return Added::Waiting;
        }
        match self.0[at].whole() {
            Some(packet) => {
                self.0.remove(at);
                Added::Whole(packet)
            }
            None => Added::Waiting,
        }
    }
}

/// Splits a packet into others of up to `largest` bytes. `id` is the number that links them in
/// IPv6; in IPv4 the header already has it.
pub fn split(packet: &[u8], largest: usize, id: u32) -> Vec<Vec<u8>> {
    let is_short = packet[0] >> 4 == 4;
    let header = match is_short {
        true => (packet[0] & 0xF) as usize * 4,
        false => LONG_HEADER,
    };
    let extra = if is_short { 0 } else { FRAGMENT_HEADER };
    let step = (largest - header - extra) & !7;
    let body = &packet[header..];
    let pieces = body.chunks(step).enumerate().map(|(index, data)| {
        let at = index * step;
        let has_more = at + data.len() < body.len();
        let mut piece = packet[..header].to_vec();
        if is_short {
            let place = (at / 8) as u16 | (has_more as u16) << 13;
            piece[2..4].copy_from_slice(&((header + data.len()) as u16).to_be_bytes());
            piece[6..8].copy_from_slice(&place.to_be_bytes());
            seal(&mut piece, header);
        } else {
            let length = (FRAGMENT_HEADER + data.len()) as u16;
            piece[4..6].copy_from_slice(&length.to_be_bytes());
            piece.extend([packet[6], 0]);
            piece[6] = FRAGMENT;
            piece.extend((at as u16 | has_more as u16).to_be_bytes());
            piece.extend(id.to_be_bytes());
        }
        piece.extend_from_slice(data);
        piece
    });
    pieces.collect()
}

/// Checks that joining undoes the split, in any order.
pub fn check(packet: &[u8], largest: usize) {
    let mut pieces = split(packet, largest, 0x1234_5678);
    assert!(pieces.len() > 2 && pieces.iter().all(|piece| piece.len() <= largest));
    let last = pieces.len() - 1;
    pieces.swap(0, last);
    let mut fragments = Fragments::new();
    for piece in &pieces[..last] {
        assert!(matches!(fragments.add(piece), Added::Waiting));
        // Uno repetido no estorba.
        assert!(matches!(fragments.add(piece), Added::Waiting));
    }
    let Added::Whole(found) = fragments.add(&pieces[last]) else {
        panic!("no se ha juntado");
    };
    assert_eq!(u32_at(&found, 0), u32_at(packet, 0));
    assert!(found[12..] == packet[12..], "ha cambiado al juntarlo");
    // One that overlaps another spoils the packet.
    assert!(matches!(fragments.add(&pieces[1]), Added::Waiting));
    let mut bad = pieces[1].clone();
    bad.truncate(bad.len() - 8);
    let length_at = if packet[0] >> 4 == 4 { 2 } else { 4 };
    let length = u16_at(&bad, length_at) - 8;
    bad[length_at..length_at + 2].copy_from_slice(&length.to_be_bytes());
    if length_at == 2 {
        seal(&mut bad, IP_HEADER);
    }
    assert!(matches!(fragments.add(&bad), Added::Waiting));
    assert!(fragments.0.is_empty());
}
