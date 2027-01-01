//! What they are told of the network, and of who is in it. There are the same parts as in the others,
//! some with other things inside, and some more.

use super::air::slowest;
use crate::air::{EVERYONE, NETWORK};
use crate::records::{Basic, IS_IN, Part, Peer, Row, modes, network, part, station};
use alloc::vec::Vec;
use wifi::station::{Key, KeyKind, Network};
use wifi::{Band, Mac};
use wifi_card::network::{Body, every, speeds, waits};
use wifi_card::wide::{Place, Width, ability};

/// Those that the others do not have.
mod newer {
    /// Of the network.
    pub const SPEEDS: u16 = 11;
    pub const PROTECTION: u16 = 16;
    pub const TIMES: u16 = 23;
    pub const LINKS: u16 = 26;

    /// And of whoever is in it.
    pub const PEER_LINKS: u16 = 0x20;
    pub const WITHOUT_LINKS: u16 = 0x23;
    pub const GONE: u16 = 0x25;
    pub const KEY: u16 = 0x27;
    pub const HEADERS: u16 = 0x2B;
}

/// Which half of its radio: it chooses it.
pub const ANY_HALF: u8 = 0xFF;
/// The number of something that there is not.
const NONE: u8 = 0xFF;

fn band_of(place: Place) -> u8 {
    place.channel.band as u8 + 1
}

/// On which side of its channel the rest of the width is.
fn side(place: Place) -> u8 {
    const ABOVE: u8 = 1;
    const BELOW: u8 = 3;
    match place.is_other_above() {
        None => 0,
        Some(true) => ABOVE,
        Some(false) => BELOW,
    }
}

/// The card itself, with its address, or that it is no longer there.
pub fn card(mac: Mac, half: u8, is_there: bool) -> Vec<u8> {
    let own = Body::new(&[is_there.into(), 0]).bytes(&mac).part(0);
    Body::new(&[0, half, 0, 0]).bytes(&own).0
}

/// No network yet.
pub fn no_network(half: u8) -> Vec<u8> {
    let basic = Basic {
        mac: [0; 6],
        half,
        station: EVERYONE,
        is_out: true,
        interval: 0,
        every: 0,
        modes: 0,
        radios: 0,
    };
    network(&[basic.part()])
}

/// The place for a network is no longer there, not even without one.
pub fn no_place(half: u8) -> Vec<u8> {
    /// After what goes before the parts, and before the first one.
    const IS_THERE: usize = 4 + 4;
    let mut all = no_network(half);
    all[IS_THERE] = 0;
    all
}

/// The network where this computer is, or is going to be, or that it leaves.
pub struct Whole<'a> {
    pub network: &'a Network,
    /// Of the card.
    pub mac: Mac,
    pub antennas: u8,
    pub has_priorities: bool,
    pub is_protected: bool,
    pub half: u8,
    /// `None` if it leaves it.
    pub place: Option<Place>,
}

impl Whole<'_> {
    pub fn record(&self) -> Vec<u8> {
        const OPEN: [u8; 4] = [0, 1, 0, 0];
        /// With keys that are agreed on, and encrypted with AES.
        const PROTECTED: [u8; 4] = [7, 6, 4, 0];
        const SHORT_SLOT: u16 = 1 << 10;
        let own = self.network;
        let is_two = own.channel.band == Band::Two;
        // The kind of its speeds without 802.11n: 802.11g, or 802.11a.
        let old = if is_two { 1 } else { 3 };
        let basic = Basic {
            mac: self.place.map_or([0; 6], |_| own.mac),
            half: self.half,
            station: NETWORK,
            is_out: self.place.is_none(),
            interval: own.interval,
            every: every(own),
            modes: modes(own.channel.band),
            radios: old,
        };
        // It has to come first.
        let mut parts = Vec::from([basic.part()]);
        let protection = if self.is_protected { PROTECTED } else { OPEN };
        parts.push(Body::new(&protection).part(newer::PROTECTION));
        // The first four in one band, and 6, 12 and 24 Mb/s in the other.
        let needed = if is_two { 0xF } else { 0b1_0101 << 6 };
        let slowest = slowest(own.channel.band);
        let speeds = Body::new(&[0, 0]).half(needed).zeros(4);
        let speeds = speeds.bytes(&[is_two.into(), slowest, slowest, 0]);
        parts.push(speeds.part(newer::SPEEDS));
        let priorities = Body::new(&[self.has_priorities.into(), 0, 0, 0]);
        parts.push(priorities.part(part::PRIORITIES));
        // It has a single link, and it says so in all of them.
        const FIRST_OF_CARD: u8 = 32;
        let links = Body::new(&[NONE, FIRST_OF_CARD]).bytes(&self.mac);
        parts.push(links.bytes(&[NONE, NONE]).zeros(6).part(newer::LINKS));
        let is_short = !is_two || own.abilities & SHORT_SLOT != 0;
        let times = Body::new(&[1, 0, 0, 0]);
        let times = times.half(if is_short { 9 } else { 20 }).zeros(10);
        parts.push(times.part(newer::TIMES));
        if let Some(place) = self.place {
            const MAY_BE_WIDER: u8 = 4;
            let is_wider = place.width > Width::Twenty;
            let wider = if is_wider { MAY_BE_WIDER } else { 0 };
            let start = [place.channel.number, place.center(), 0, place.width as u8];
            let start = Body::new(&start).bytes(&[self.antennas, self.antennas, wider]);
            let start = start.bytes(&[side(place), band_of(place), 0, 0, 0]);
            parts.push(start.part(part::CHANNEL));
        }
        network(&parts)
    }
}

/// The chip does not touch the headers.
fn headers() -> Vec<u8> {
    const TO_NETWORK: u8 = 1;
    const AS_THEY_COME: u8 = 1;
    Body::new(&[0, TO_NETWORK, AS_THEY_COME, 0]).part(newer::HEADERS)
}

/// What the access point is like.
pub fn peer(peer: &Peer) -> Vec<u8> {
    let mut parts = Vec::from([peer.basic()]);
    let limits = peer.limits();
    let in_a_row = peer
        .used
        .fastest
        .map_or(0, |one| ((one.abilities & ability::IN_A_ROW) >> 23) as u8);
    let radio = Body::default().half(speeds(peer.network).needed);
    let radio = radio.bytes(&[peer.radios(), limits, 0, 0]);
    let radio = radio.bytes(&[in_a_row.max(limits & 3), 0]);
    parts.push(radio.part(station::RADIO));
    parts.extend(peer.abilities());
    parts.push(peer.speeds());
    let state = if peer.is_in() { IS_IN } else { 0 };
    let state = Body::new(&[state, 0, 0, 0]).word(0);
    parts.push(state.bytes(&[peer.width(), 0, 0, 0]).part(station::STATE));
    if peer.is_in() {
        // Its only link is itself.
        let own = u16::from(NETWORK);
        let links = Body::new(&peer.network.mac).half(own).half(0).half(own);
        let links = links.bytes(&[1, 0, 0, 0]).half(own).zeros(2 + 4);
        parts.push(links.part(newer::PEER_LINKS));
    }
    parts.push(headers());
    station(NETWORK, &parts)
}

/// It no longer has to know it.
pub fn forget() -> Vec<u8> {
    let gone = Body::default().zeros(4).part(newer::GONE);
    let links = Body::default().part(newer::WITHOUT_LINKS);
    station(NETWORK, &[gone, links])
}

/// What goes to everyone.
pub fn everyone() -> Vec<u8> {
    station(EVERYONE, &[headers()])
}

/// Several frames in a row with a single answer.
pub fn row(row: &Row) -> Vec<u8> {
    const SENDS: u8 = 1;
    const RECEIVES: u8 = 2;
    let kind = if row.sends { SENDS } else { RECEIVES };
    // Here it is said as the bit of its priority.
    let is_on = u8::from(row.size > 0) << (row.priority & 7);
    let own = Body::new(&[row.priority, kind, 0, is_on]);
    let own = own.half(row.first).half(row.size).zeros(4);
    station(NETWORK, &[own.part(station::ROW)])
}

/// Installs a key. That of the orders goes with that of the data for everyone, which is `group`.
pub fn key(key: &Key, network: Mac, group: Option<(u8, [u8; 16])>) -> Option<Vec<u8>> {
    const TKIP: u8 = 2;
    const AES: u8 = 4;
    const OF_ORDERS: u8 = 6;
    const LONGEST: usize = 32;
    let is_own = key.kind == KeyKind::Pairwise;
    let whose = if is_own { NETWORK } else { EVERYONE };
    let (kind, number, whole) = match (key.kind, key.signing) {
        (KeyKind::Pairwise, _) | (KeyKind::Group, None) => (AES, key.number, Vec::from(key.key)),
        (KeyKind::Group, Some(signing)) => (TKIP, key.number, [key.key, signing].concat()),
        (KeyKind::Management, _) => {
            let (number, group) = group?;
            (OF_ORDERS, number, [group, key.key].concat())
        }
    };
    let own = Body::new(&[1, is_own.into(), is_own.into(), 0]).bytes(&network);
    let own = own.bytes(&[0, kind, number, whole.len() as u8, whose, 1]);
    // From what number it counts is taken care of here.
    let own = own.bytes(&whole).zeros(LONGEST - whole.len() + 16);
    Some(station(whose, &[own.part(newer::KEY)]))
}

/// How long each kind of traffic waits before it is sent.
pub fn priorities(elements: &[u8], has_priorities: bool) -> Vec<u8> {
    const ALL: u8 = 0b1111;
    const LEAST: u8 = 5;
    const LONGEST: u8 = 10;
    // Here they are exponents.
    let exponent = |wait: u16, usual: u8| match wait {
        0 => usual,
        _ => (u16::BITS - wait.leading_zeros()) as u8,
    };
    let mut body = Body::default().zeros(4);
    for (kind, wait) in (0..).zip(waits(elements, has_priorities)) {
        let (least, longest) = (exponent(wait.least, LEAST), exponent(wait.longest, LONGEST));
        let own = Body::new(&[kind, ALL, least, longest]).half(wait.most);
        body = body.bytes(&own.bytes(&[wait.slots, 0]).part(0));
    }
    body.0
}

/// Asks to stay in a place.
pub fn stay(place: Place, number: u8, milliseconds: u32) -> Vec<u8> {
    const ASKS: u16 = 0;
    const TO_COME_IN: u8 = 0;
    // It only tells apart those that are wider than 40 MHz.
    let width = u8::from(place.width == Width::Eighty);
    let center = place.center();
    let own = Body::new(&[0, number, place.channel.number, side(place)]);
    let own = own.bytes(&[band_of(place), width, center, 0, width, center, 0]);
    let own = own.bytes(&[TO_COME_IN]).word(milliseconds);
    let own = own.bytes(&[ANY_HALF, 0, 0, 0]).part(ASKS);
    Body::default().zeros(4).bytes(&own).0
}

pub fn stop_staying(number: u8) -> Vec<u8> {
    const STOPS: u16 = 1;
    let own = Body::new(&[0, number, ANY_HALF]).zeros(5).part(STOPS);
    Body::default().zeros(4).bytes(&own).0
}
