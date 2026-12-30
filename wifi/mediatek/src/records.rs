//! What the chip is told of the network in which this computer is, and of who is in it. They are lists
//! of parts, each with its number and its size, and some of them have others inside.

use crate::air::{EVERYONE, NETWORK};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::station::{Key, KeyKind, Network};
use wifi::{Band, Mac};

/// Writes the numbers one after another.
#[derive(Default, Clone)]
pub struct Body(pub Vec<u8>);

impl Body {
    pub fn new(bytes: &[u8]) -> Self {
        Self(bytes.into())
    }

    pub fn bytes(mut self, bytes: &[u8]) -> Self {
        self.0.extend(bytes);
        self
    }

    pub fn half(self, number: u16) -> Self {
        self.bytes(&number.to_le_bytes())
    }

    pub fn word(self, number: u32) -> Self {
        self.bytes(&number.to_le_bytes())
    }

    pub fn zeros(mut self, count: usize) -> Self {
        self.0.resize(self.0.len() + count, 0);
        self
    }

    /// As one of the parts of something, with that number.
    fn part(self, number: u16) -> Vec<u8> {
        let size = 4 + self.0.len() as u16;
        Self::default().half(number).half(size).bytes(&self.0).0
    }
}

/// How this computer is connected: to an access point, as one, and to everyone at once.
const AS_GUEST: u32 = 1 << 16 | 1;
const AS_ACCESS_POINT: u32 = 1 << 16 | 1 << 1;
const AS_EVERYONE_ELSE: u16 = 0xE;

/// The speeds, as bits: first those of 802.11b, if the band has them, and then those of 802.11a.
pub fn speeds(network: &Network) -> Speeds {
    let all = wifi::station::rates(network.channel.band);
    let mut speeds = Speeds { all: 0, needed: 0 };
    let elements = element::read(&network.elements);
    for one in elements.filter(|one| [piece::RATES, piece::MORE_RATES].contains(&one.kind)) {
        for &rate in one.body {
            const IS_NEEDED: u8 = 0x80;
            if let Some(at) = all.iter().position(|&own| own == rate & !IS_NEEDED) {
                speeds.all |= 1 << at;
                speeds.needed |= u16::from(rate & IS_NEEDED != 0) << at;
            }
        }
    }
    speeds
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Speeds {
    pub all: u16,
    pub needed: u16,
}

/// What an access point can do beyond 802.11g, or this card.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Faster {
    pub abilities: u16,
    /// How much it takes in a row, and with how much time between two.
    pub limits: u8,
    pub speeds: [u8; 10],
}

mod ability {
    /// The good correction of errors.
    pub const CORRECTION: u16 = 1 << 0;
    /// How it saves power with several antennas: it does not.
    pub const ANTENNAS: u16 = 0b11 << 2;
    pub const SHORT_PAUSE: u16 = 1 << 5;
}

impl Faster {
    /// Those of the card, with 20 MHz.
    pub fn own(antennas: u8, has_correction: bool) -> Self {
        let mut speeds = [0; 10];
        speeds[..usize::from(antennas.clamp(1, 4))].fill(0xFF);
        let correction = if has_correction {
            ability::CORRECTION
        } else {
            0
        };
        Self {
            abilities: ability::ANTENNAS | ability::SHORT_PAUSE | correction,
            // 64 KB, and 4 µs.
            limits: 3 | 5 << 2,
            speeds,
        }
    }

    /// As it is said to the network.
    pub fn element(&self) -> Vec<u8> {
        /// It sends with the same speeds with which it receives.
        const ARE_THE_SAME: u8 = 1;
        let body = Body::default().half(self.abilities).bytes(&[self.limits]);
        let body = body.bytes(&self.speeds).zeros(2).bytes(&[ARE_THE_SAME]);
        let mut element = Vec::new();
        // The rest is about antennas, and what is not done.
        element::write(&mut element, piece::HT, &body.zeros(3 + 2 + 4 + 1).0);
        element
    }

    /// What this card and the network have in common, if it has anything of this.
    pub fn shared(&self, elements: &[u8]) -> Option<Self> {
        let theirs = element::find(elements, piece::HT)?.body;
        let (&[low, high, limits], rest) = theirs.split_first_chunk()?;
        let abilities = u16::from_le_bytes([low, high]);
        let mut speeds = *rest.first_chunk::<10>()?;
        for (speed, own) in speeds.iter_mut().zip(self.speeds) {
            *speed &= own;
        }
        let kept = self.abilities & !ability::ANTENNAS;
        Some(Self {
            abilities: abilities & (kept | ability::ANTENNAS),
            limits,
            speeds,
        })
    }
}

/// How each of them is known among the parts of a station.
mod station {
    pub const BASIC: u16 = 0;
    pub const SPEEDS: u16 = 1;
    pub const STATE: u16 = 7;
    pub const FASTER: u16 = 9;
    pub const TABLE: u16 = 13;
    pub const KEYS: u16 = 17;
    pub const RADIO: u16 = 0x15;
}

/// And among those of its place in the table of the chip, which go inside.
mod table {
    pub const BASIC: u16 = 0;
    pub const RECEPTION: u16 = 1;
    pub const FASTER: u16 = 2;
    pub const HEADERS: u16 = 6;
    pub const ANTENNAS: u16 = 13;
}

fn join(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

fn station(number: u8, parts: &[Vec<u8>]) -> Vec<u8> {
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

/// What the access point is like, once it is in or before.
pub struct Peer<'a> {
    pub network: &'a Network,
    /// The number that it has given to this computer, when it already has.
    pub number: Option<u16>,
    pub has_priorities: bool,
    pub faster: Option<Faster>,
}

impl Peer<'_> {
    pub fn record(&self) -> Vec<u8> {
        const IS_CONNECTED: u8 = 2;
        const IS_OURS: u16 = 1;
        const IS_NEW: u16 = 2;
        const IS_IN: u8 = 2;
        let network = self.network;
        let news = if self.number.is_none() { IS_NEW } else { 0 };
        let number = self.number.unwrap_or(0);
        let band = network.channel.band;
        let speeds = speeds(network);
        let mut parts = Vec::new();
        let basic = Body::default().word(AS_ACCESS_POINT);
        let basic = basic.bytes(&[IS_CONNECTED, self.has_priorities.into()]);
        let basic = basic.half(number).bytes(&network.mac).half(IS_OURS | news);
        parts.push(basic.part(station::BASIC));
        if let Some(faster) = self.faster {
            let body = Body::default().half(faster.abilities).zeros(2);
            parts.push(body.part(station::FASTER));
        }
        let limits = self.faster.map_or(0, |faster| faster.limits & 0x1F);
        let heard = (i16::from(network.signal) * 2 + 220).clamp(0, 255) as u8;
        let radio = Body::default().half(speeds.needed);
        let radio = radio.bytes(&[self.radios(), limits, 0, heard]).zeros(2);
        parts.push(radio.part(station::RADIO));
        // Those of 802.11a from the sixth bit on, and those of 802.11b in the first ones.
        let old = match band {
            Band::Two => speeds.all >> 4 << 6 | speeds.all & 0xF,
            Band::Five | Band::Six => speeds.all << 6,
        };
        let faster = self.faster.map_or([0; 10], |faster| faster.speeds);
        parts.push(
            Body::default()
                .half(old)
                .bytes(&faster)
                .part(station::SPEEDS),
        );
        let state = if self.number.is_some() { IS_IN } else { 0 };
        let state = Body::default().word(0).bytes(&[state, 0, 0, 0]);
        parts.push(state.part(station::STATE));

        let mut inner = Vec::from([basic_place(network.mac, number, false, self.has_priorities)]);
        inner.extend(reception());
        let mut is_careful = 0;
        if let Some(faster) = self.faster {
            // It has to be told before it is sent anything with several antennas.
            is_careful = u8::from((faster.abilities & ability::ANTENNAS) >> 2 == 1);
            let correction = (faster.abilities & ability::CORRECTION) as u8;
            let (row, pause) = (faster.limits & 3, faster.limits >> 2 & 7);
            let body = Body::new(&[1, correction, row, pause]).zeros(4);
            inner.push(body.part(table::FASTER));
        }
        inner.push(Body::new(&[is_careful, 0, 0, 0]).part(table::ANTENNAS));
        parts.push(place(NETWORK, &inner));
        station(NETWORK, &parts)
    }

    fn radios(&self) -> u8 {
        radios(self.network.channel.band, self.faster.is_some())
    }
}

/// The kinds of radio, as bits: 802.11b, g, a and n.
fn radios(band: Band, is_faster: bool) -> u8 {
    let old = match band {
        Band::Two => 0b0011,
        Band::Five | Band::Six => 0b1000,
    };
    old | u8::from(is_faster) << 4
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
mod part {
    pub const BASIC: u16 = 0;
    pub const CHANNEL: u16 = 2;
    pub const PRIORITIES: u16 = 15;
    pub const POWER: u16 = 21;
}

struct Basic {
    mac: Mac,
    /// It is the other way round from what it seems: one when there is no connection.
    is_out: bool,
    interval: u16,
    every: u8,
    /// The kinds of radio, which are said in two ways.
    modes: u8,
    radios: u8,
}

impl Basic {
    fn part(&self) -> Vec<u8> {
        let everyone = EVERYONE.into();
        let start = Body::new(&[1, 0, 0, 0]).word(AS_GUEST);
        let start = start.bytes(&[self.is_out.into(), 0]).bytes(&self.mac);
        let start = start.half(everyone).half(self.interval);
        let start = start.bytes(&[self.every, self.modes]).half(everyone);
        start
            .half(self.radios.into())
            .bytes(&[0, 0])
            .part(part::BASIC)
    }
}

fn network(parts: &[Vec<u8>]) -> Vec<u8> {
    Body::default().zeros(4).bytes(&join(parts)).0
}

/// No network yet.
pub fn no_network() -> Vec<u8> {
    network(&[Basic {
        mac: [0; 6],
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
    // Every how many beacons it sends what is for everyone.
    let traffic = element::find(&own.elements, piece::TRAFFIC);
    let every = traffic.and_then(|one| one.body.get(1).copied());
    let band = own.channel.band;
    let basic = Basic {
        mac: if is_in { own.mac } else { [0; 6] },
        is_out: !is_in,
        interval: own.interval,
        every: every.unwrap_or(1).max(1),
        // 802.11b, g and n, or a and n.
        modes: match band {
            Band::Two => 0b0_1110,
            Band::Five | Band::Six => 0b1_0001,
        },
        radios: radios(band, true),
    };
    let priorities = Body::new(&[has_priorities.into(), 0, 0, 0]);
    network(&[basic.part(), priorities.part(part::PRIORITIES)])
}

/// Its channel, always with 20 MHz.
pub fn own_channel(own: &Network, antennas: u8) -> Vec<u8> {
    const HAS_SHORT_SLOT: u8 = 1;
    let number = own.channel.number;
    let start = Body::new(&[number, number, 0, 0]);
    // Those that send are counted, and those that receive go as bits.
    let receives = (1 << antennas) - 1;
    let start = start.bytes(&[antennas, receives, HAS_SHORT_SLOT, 0]);
    let start = start.bytes(&[0, own.channel.band as u8, 0, 0]);
    network(&[start.part(part::CHANNEL)])
}

/// It never sleeps.
pub fn awake() -> Vec<u8> {
    network(&[Body::default().zeros(4).part(part::POWER)])
}

/// How long each kind of traffic waits before it is sent. The network says it, or else it is what the
/// standard says.
pub fn priorities(elements: &[u8], has_priorities: bool) -> Vec<u8> {
    const SAID: [u8; 6] = [0x00, 0x50, 0xF2, 2, 1, 1];
    // The usual one, that of the background, that of video and that of voice: how many slots, the two
    // exponents and how much can be sent in a row.
    const USUAL: [(u8, u8, u8, u16); 4] =
        [(3, 4, 10, 0), (7, 4, 10, 0), (2, 3, 4, 94), (2, 2, 3, 47)];
    let mut all = USUAL;
    let vendors = element::read(elements).filter(|one| one.kind == piece::VENDOR);
    let said = vendors.filter_map(|one| one.body.strip_prefix(&SAID));
    if !has_priorities {
        all = [(2, 4, 10, 0); 4];
    } else if let Some(said) = said.into_iter().next()
        && let Some(four) = said.get(2..18)
    {
        for one in four.chunks_exact(4) {
            let [slots, waits, low, high] = *one else {
                continue;
            };
            let slots_least = (slots & 0xF).max(1);
            let most = u16::from_le_bytes([low, high]);
            all[usize::from(slots >> 5 & 3)] = (slots_least, waits & 0xF, waits >> 4, most);
        }
    }
    let mut body = Body::default();
    for (slots, least, longest, most) in all {
        let wait = |exponent: u8| ((1_u32 << exponent) - 1) as u16;
        body = body.half(wait(least)).half(wait(longest)).half(most);
        body = body.half(slots.into()).zeros(2);
    }
    body.bytes(&[0, has_priorities.into(), 0, 0]).0
}

/// Installs a key. That of the orders goes with that of the data for everyone, which is `group`.
pub fn key(key: &Key, group: Option<(u8, [u8; 16])>) -> Option<Vec<u8>> {
    const AES: u8 = 5;
    const OF_ORDERS: u8 = 10;
    let one = |kind: u8, number: u8, key: &[u8; 16]| {
        const SIZE: u8 = 36;
        let start = Body::new(&[kind, SIZE, number, key.len() as u8]);
        start.bytes(key).zeros(16).0
    };
    let (whose, keys) = match key.kind {
        KeyKind::Pairwise => (NETWORK, Vec::from([one(AES, key.number, &key.key)])),
        KeyKind::Group => (EVERYONE, Vec::from([one(AES, key.number, &key.key)])),
        KeyKind::Management => {
            let (number, group) = group?;
            let both = [one(AES, number, &group), one(OF_ORDERS, 0, &key.key)];
            (EVERYONE, Vec::from(both))
        }
    };
    let body = Body::new(&[0, keys.len() as u8, 0, 0]).bytes(&join(&keys));
    Some(station(whose, &[body.part(station::KEYS)]))
}
