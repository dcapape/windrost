//! What the chip is told of the network in which this computer is, and of who is in it. They are lists
//! of parts, each with its number and its size, and some of them have others inside.

use crate::air::{EVERYONE, NETWORK};
use alloc::vec::Vec;
use wifi::station::{Key, KeyKind, Network};
use wifi::{Band, Mac};
use wifi_card::network::{Body, ability, every, speeds, waits};
use wifi_card::wide::{self, Place, Used, Width};

/// As one of the parts of something, with that number.
pub trait Part {
    fn part(self, number: u16) -> Vec<u8>;
}

impl Part for Body {
    fn part(self, number: u16) -> Vec<u8> {
        let size = 4 + self.0.len() as u16;
        Self::default().half(number).half(size).bytes(&self.0).0
    }
}

/// How this computer is connected: to an access point, as one, and to everyone at once.
const AS_GUEST: u32 = 1 << 16 | 1;
const AS_ACCESS_POINT: u32 = 1 << 16 | 1 << 1;
const AS_EVERYONE_ELSE: u16 = 0xE;

/// How each of them is known among the parts of a station.
pub mod station {
    pub const BASIC: u16 = 0;
    pub const SPEEDS: u16 = 1;
    pub const ROW: u16 = 6;
    pub const STATE: u16 = 7;
    pub const FASTER: u16 = 9;
    pub const FASTEST: u16 = 10;
    pub const TABLE: u16 = 13;
    pub const KEYS: u16 = 17;
    pub const RADIO: u16 = 0x15;
}

/// And among those of its place in the table of the chip, which go inside.
mod table {
    pub const BASIC: u16 = 0;
    pub const RECEPTION: u16 = 1;
    pub const FASTER: u16 = 2;
    pub const FASTEST: u16 = 3;
    pub const HEADERS: u16 = 6;
    pub const ROW: u16 = 8;
    pub const ANTENNAS: u16 = 13;
}

fn join(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

pub fn station(number: u8, parts: &[Vec<u8>]) -> Vec<u8> {
    const ADDS: u8 = 1;
    let whose = if number == EVERYONE {
        AS_EVERYONE_ELSE as u8
    } else {
        0
    };
    let start = Body::new(&[0, number]).half(parts.len() as u16);
    start.bytes(&[ADDS, whose, 0, 0]).bytes(&join(parts)).0
}

/// Its place in the table, which starts from scratch.
fn place(number: u8, parts: &[Vec<u8>]) -> Vec<u8> {
    const FROM_SCRATCH: u8 = 1;
    let start = Body::new(&[number, FROM_SCRATCH]).half(parts.len() as u16);
    start.zeros(4).bytes(&join(parts)).part(station::TABLE)
}

fn basic_place(mac: Mac, number: u16, is_everyone: bool, has_priorities: bool) -> Vec<u8> {
    let whose = if is_everyone {
        AS_EVERYONE_ELSE as u8
    } else {
        0
    };
    let start = Body::new(&mac).bytes(&[whose, 0, 0, has_priorities.into(), 0, 0]);
    start.half(number).zeros(2).part(table::BASIC)
}

/// It receives what is for it and with its keys, and the chip does not touch the headers.
fn reception() -> [Vec<u8>; 2] {
    const TO_NETWORK: u8 = 1;
    const AS_THEY_COME: u8 = 1;
    [
        Body::new(&[0, 1, 1, 1]).zeros(4).part(table::RECEPTION),
        Body::new(&[TO_NETWORK, 0, AS_THEY_COME, 0]).part(table::HEADERS),
    ]
}

/// The state of whoever is already in.
pub const IS_IN: u8 = 2;

/// What the access point is like, once it is in or before.
pub struct Peer<'a> {
    pub network: &'a Network,
    /// The number that it has given to this computer, when it already has.
    pub number: Option<u16>,
    pub has_priorities: bool,
    pub used: Used,
}

impl Peer<'_> {
    pub fn is_in(&self) -> bool {
        self.number.is_some()
    }

    pub fn basic(&self) -> Vec<u8> {
        const IS_CONNECTED: u8 = 2;
        const IS_OURS: u16 = 1;
        const IS_NEW: u16 = 2;
        let news = if self.is_in() { 0 } else { IS_NEW };
        let basic = Body::default().word(AS_ACCESS_POINT);
        let basic = basic.bytes(&[IS_CONNECTED, self.has_priorities.into()]);
        let basic = basic.half(self.number.unwrap_or(0));
        let basic = basic.bytes(&self.network.mac).half(IS_OURS | news);
        basic.part(station::BASIC)
    }

    /// What it can do of 802.11n and of 802.11ac.
    pub fn abilities(&self) -> Vec<Vec<u8>> {
        let mut parts = Vec::new();
        if let Some(faster) = self.used.faster {
            let body = Body::default().half(faster.abilities).zeros(2);
            parts.push(body.part(station::FASTER));
        }
        if let Some(fastest) = self.used.fastest {
            let body = Body::default().word(fastest.abilities);
            let body = body.half(fastest.receives).half(fastest.sends);
            parts.push(body.zeros(4).part(station::FASTEST));
        }
        parts
    }

    /// How much it takes in a row, and with how much time between two.
    pub fn limits(&self) -> u8 {
        self.used.faster.map_or(0, |faster| faster.limits & 0x1F)
    }

    pub fn speeds(&self) -> Vec<u8> {
        let speeds = speeds(self.network);
        // Those of 802.11a from the sixth bit on, and those of 802.11b in the first ones.
        let old = match self.network.channel.band {
            Band::Two => speeds.all >> 4 << 6 | speeds.all & 0xF,
            Band::Five | Band::Six => speeds.all << 6,
        };
        let faster = self.used.faster.map_or([0; 10], |faster| faster.speeds);
        let body = Body::default().half(old).bytes(&faster);
        body.part(station::SPEEDS)
    }

    /// How wide it is, and with how many antennas.
    pub fn width(&self) -> u8 {
        self.used.fastest.map_or(0, |one| {
            self.used.place.width as u8 | one.antennas().saturating_sub(1) << 4
        })
    }

    pub fn record(&self) -> Vec<u8> {
        let network = self.network;
        let number = self.number.unwrap_or(0);
        let Used {
            faster, fastest, ..
        } = self.used;
        let mut parts = Vec::from([self.basic()]);
        parts.extend(self.abilities());
        let heard = (i16::from(network.signal) * 2 + 220).clamp(0, 255) as u8;
        let radio = Body::default().half(speeds(network).needed);
        let radio = radio.bytes(&[self.radios(), self.limits(), 0, heard]);
        parts.push(radio.zeros(2).part(station::RADIO));
        parts.push(self.speeds());
        let state = if self.is_in() { IS_IN } else { 0 };
        let state = Body::default().word(0).bytes(&[state, self.width(), 0, 0]);
        parts.push(state.part(station::STATE));

        let mut inner = Vec::from([basic_place(network.mac, number, false, self.has_priorities)]);
        inner.extend(reception());
        let mut is_careful = 0;
        if let Some(faster) = faster {
            // It has to be told before it is sent anything with several antennas.
            is_careful = u8::from((faster.abilities & ability::ANTENNAS) >> 2 == 1);
            let correction = (faster.abilities & ability::CORRECTION) as u8;
            let (mut row, pause) = (faster.limits & 3, faster.limits >> 2 & 7);
            if let Some(fastest) = fastest {
                let in_a_row = fastest.abilities & wide::ability::IN_A_ROW;
                row = row.max((in_a_row >> 23) as u8);
            }
            let body = Body::new(&[1, correction, row, pause]).zeros(4);
            inner.push(body.part(table::FASTER));
        }
        if let Some(fastest) = fastest {
            let correction = fastest.abilities & wide::ability::CORRECTION != 0;
            let body = Body::new(&[correction.into(), 0, 1, 0]).zeros(4);
            inner.push(body.part(table::FASTEST));
        }
        inner.push(Body::new(&[is_careful, 0, 0, 0]).part(table::ANTENNAS));
        parts.push(place(NETWORK, &inner));
        station(NETWORK, &parts)
    }

    pub fn radios(&self) -> u8 {
        let Used {
            faster, fastest, ..
        } = self.used;
        let band = self.network.channel.band;
        radios(band, faster.is_some(), fastest.is_some())
    }
}

/// The kinds of radio, as bits: 802.11b, g, a, n and ac.
fn radios(band: Band, is_faster: bool, is_fastest: bool) -> u8 {
    let old = match band {
        Band::Two => 0b0011,
        Band::Five | Band::Six => 0b1000,
    };
    old | u8::from(is_faster) << 4 | u8::from(is_fastest) << 5
}

/// Several frames in a row with a single answer, of one priority.
pub struct Row {
    pub priority: u8,
    pub first: u16,
    /// Zero if they are over.
    pub size: u16,
    pub sends: bool,
}

impl Row {
    /// Those that the network sends.
    pub fn receive(priority: u8, first: u16, size: u16) -> Self {
        Self {
            priority,
            first,
            size,
            sends: false,
        }
    }

    /// Those that this computer sends.
    pub fn send(priority: u8, first: u16, size: u16) -> Self {
        Self {
            sends: true,
            ..Self::receive(priority, first, size)
        }
    }

    /// First for its place in the table and then for its program.
    pub fn records(&self, network: Mac) -> [Vec<u8>; 2] {
        const SENDS: u8 = 1;
        const RECEIVES: u8 = 2;
        const CHANGES: u8 = 2;
        let Self {
            priority,
            first,
            size,
            sends,
        } = *self;
        let is_on = u8::from(size > 0);
        let kind = if sends { SENDS } else { RECEIVES };
        let start = Body::new(&[priority, kind, 0, 0]);
        let body = match sends {
            true => start.half(first).bytes(&[is_on, 0]).half(size).zeros(14),
            // What it had written down of that priority is cleared.
            false => {
                let body = start.zeros(4).half(size).bytes(&network);
                body.bytes(&[priority, 0, 1, 0]).zeros(4)
            }
        };
        let place = Body::new(&[NETWORK, CHANGES, 1, 0]).zeros(4);
        let place = place.bytes(&body.part(table::ROW)).part(station::TABLE);
        let own = Body::new(&[priority, kind, 0, is_on]);
        let own = own.half(first).half(size).part(station::ROW);
        [station(NETWORK, &[place]), station(NETWORK, &[own])]
    }
}

/// The access point is no longer one.
pub fn forget(mac: Mac) -> Vec<u8> {
    const IS_OURS: u16 = 1;
    let basic = Body::default().word(AS_ACCESS_POINT).zeros(2 + 2);
    let basic = basic.bytes(&mac).half(IS_OURS).part(station::BASIC);
    station(NETWORK, &[basic, place(NETWORK, &[])])
}

/// With what everyone in the network receives.
pub fn everyone(mac: Mac) -> Vec<u8> {
    let mut inner = Vec::from([basic_place(mac, 0, true, false)]);
    inner.extend(reception());
    station(EVERYONE, &[place(EVERYONE, &inner)])
}

/// The card itself, with its address.
pub fn card(mac: Mac) -> Vec<u8> {
    let own = Body::new(&[1, 0]).bytes(&mac).part(0);
    Body::default().zeros(4).bytes(&own).0
}

/// Of the parts that say what the network is like.
pub mod part {
    pub const BASIC: u16 = 0;
    pub const CHANNEL: u16 = 2;
    pub const PRIORITIES: u16 = 15;
    pub const POWER: u16 = 21;
}

pub struct Basic {
    pub mac: Mac,
    /// Which half of its radio, or that it chooses it.
    pub half: u8,
    /// Whose is the rest that is told of the network.
    pub station: u8,
    /// It is the other way round from what it seems: one when there is no connection.
    pub is_out: bool,
    pub interval: u16,
    pub every: u8,
    /// The kinds of radio, which are said in two ways.
    pub modes: u8,
    pub radios: u8,
}

/// 802.11b, g and n, or a, n and ac.
pub fn modes(band: Band) -> u8 {
    match band {
        Band::Two => 0b0_1110,
        Band::Five | Band::Six => 0b11_0001,
    }
}

impl Basic {
    pub fn part(&self) -> Vec<u8> {
        let start = Body::new(&[1, 0, 0, self.half]).word(AS_GUEST);
        let start = start.bytes(&[self.is_out.into(), 0]).bytes(&self.mac);
        let start = start.half(EVERYONE.into()).half(self.interval);
        let start = start.bytes(&[self.every, self.modes]);
        let start = start.half(self.station.into());
        start
            .half(self.radios.into())
            .bytes(&[0, 0])
            .part(part::BASIC)
    }
}

pub fn network(parts: &[Vec<u8>]) -> Vec<u8> {
    Body::default().zeros(4).bytes(&join(parts)).0
}

/// No network yet.
pub fn no_network() -> Vec<u8> {
    network(&[Basic {
        mac: [0; 6],
        half: 0,
        station: EVERYONE,
        is_out: true,
        interval: 0,
        every: 0,
        modes: 0,
        radios: 0,
    }
    .part()])
}

/// The network where this computer is, or that it leaves.
pub fn own_network(own: &Network, has_priorities: bool, is_in: bool) -> Vec<u8> {
    let band = own.channel.band;
    let basic = Basic {
        mac: if is_in { own.mac } else { [0; 6] },
        half: 0,
        station: EVERYONE,
        is_out: !is_in,
        interval: own.interval,
        every: every(own),
        modes: modes(band),
        radios: radios(band, true, band == Band::Five),
    };
    let priorities = Body::new(&[has_priorities.into(), 0, 0, 0]);
    network(&[basic.part(), priorities.part(part::PRIORITIES)])
}

/// Where it is.
pub fn own_channel(place: Place, antennas: u8) -> Vec<u8> {
    const HAS_SHORT_SLOT: u8 = 1;
    const MAY_BE_WIDER: u8 = 4;
    let is_wider = place.width > Width::Twenty;
    let width = if is_wider { MAY_BE_WIDER } else { 0 };
    let other = match place.is_other_above() {
        None => 0,
        Some(true) => 1,
        Some(false) => 3,
    };
    let start = Body::new(&[place.channel.number, place.center(), 0, place.width as u8]);
    // Those that send are counted, and those that receive go as bits.
    let receives = (1 << antennas) - 1;
    let start = start.bytes(&[antennas, receives, HAS_SHORT_SLOT, width]);
    let start = start.bytes(&[other, place.channel.band as u8, 0, 0]);
    network(&[start.part(part::CHANNEL)])
}

/// Whether it sleeps when nothing has come or gone for a while. If it does, it tells the network on its
/// own, and it wakes up to hear whether there is something for it, or for everyone.
pub fn power(saves: bool) -> Vec<u8> {
    const WHEN_IT_CAN: u8 = 2;
    let how = if saves { WHEN_IT_CAN } else { 0 };
    network(&[Body::new(&[how]).zeros(3).part(part::POWER)])
}

/// How long each kind of traffic waits before it is sent.
pub fn priorities(elements: &[u8], has_priorities: bool) -> Vec<u8> {
    let mut body = Body::default();
    for wait in waits(elements, has_priorities) {
        body = body.half(wait.least).half(wait.longest).half(wait.most);
        body = body.half(wait.slots.into()).zeros(2);
    }
    body.bytes(&[0, has_priorities.into(), 0, 0]).0
}

/// Installs a key. That of the orders goes with that of the data for everyone, which is `group`.
pub fn key(key: &Key, group: Option<(u8, [u8; 16])>) -> Option<Vec<u8>> {
    const TKIP: u8 = 4;
    const AES: u8 = 5;
    const OF_ORDERS: u8 = 10;
    let one = |kind: u8, number: u8, key: &[u8]| {
        const SIZE: u8 = 36;
        const LONGEST: usize = 32;
        let start = Body::new(&[kind, SIZE, number, key.len() as u8]);
        start.bytes(key).zeros(LONGEST - key.len()).0
    };
    let (whose, keys) = match key.kind {
        KeyKind::Pairwise => (NETWORK, Vec::from([one(AES, key.number, &key.key)])),
        KeyKind::Group => {
            let own = match key.signing {
                Some(signing) => one(TKIP, key.number, &[key.key, signing].concat()),
                None => one(AES, key.number, &key.key),
            };
            (EVERYONE, Vec::from([own]))
        }
        KeyKind::Management => {
            let (number, group) = group?;
            let both = [one(AES, number, &group), one(OF_ORDERS, 0, &key.key)];
            (EVERYONE, Vec::from(both))
        }
    };
    let body = Body::new(&[0, keys.len() as u8, 0, 0]).bytes(&join(&keys));
    Some(station(whose, &[body.part(station::KEYS)]))
}
