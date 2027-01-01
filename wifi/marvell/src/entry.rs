//! How the chip is told to come into a network: what it is like, and what both have in common.

use crate::orders::{attach, half, word};
use crate::places::Place;
use alloc::vec::Vec;
use wifi::Band;
use wifi::element::{self, kind as piece};
use wifi::station::Network;
use wifi_card::wide::{self, Width};

/// What the chip says that it can do.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Can {
    pub has_five: bool,
    pub antennas: u8,
    /// Of 802.11n, if it knows it.
    pub fast: Option<u32>,
    /// Of 802.11ac, and up to which speed it receives and sends with each number of antennas.
    pub faster: Option<Faster>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Faster {
    abilities: u32,
    receives: u16,
    sends: u16,
}

/// There are none with that number of antennas.
const NONE: u16 = 3;

impl Can {
    /// From what it answers when it is asked who it is.
    pub fn read(answer: &[u8]) -> Option<Self> {
        const FIVE: u32 = 1 << 10;
        const FAST: u32 = 1 << 11;
        const FASTER: u32 = 1 << 13;
        const LEAST: usize = 63;
        let answer = answer.get(..LEAST)?;
        let abilities = word(answer, 34)?;
        let has = |bit| abilities & bit != 0;
        let faster = Faster {
            abilities: word(answer, 55)?,
            receives: half(answer, 59)?,
            sends: half(answer, 61)?,
        };
        let has_speeds = faster.receives & 3 != NONE && faster.sends & 3 != NONE;
        let is_faster = has(FIVE) && has(FAST) && has(FASTER) && has_speeds;
        Some(Self {
            has_five: has(FIVE),
            antennas: (answer[42] & 0xF).clamp(1, 2),
            fast: has(FAST).then_some(word(answer, 38)?),
            faster: (is_faster && faster.abilities != 0).then_some(faster),
        })
    }

    /// What it says of 802.11n, with 40 MHz or without them.
    fn fast(&self, is_wide: bool) -> Option<[u8; 26]> {
        const NO_SAVING: u16 = 3 << 2;
        const LONG_ROWS: u8 = 3;
        const AIMS: u32 = 0x09E1_E008;
        let own = self.fast?;
        let has = |bit: u32| own >> bit & 1 != 0;
        let mut abilities = NO_SAVING;
        // Correction of errors, preambles without the old part, short pauses, and saying the same with two
        // antennas. The last one is that it does not want 40 MHz around.
        for (theirs, bit) in [(22, 0), (29, 4), (23, 5), (25, 7), (8, 14)] {
            abilities |= u16::from(has(theirs)) << bit;
        }
        if has(26) {
            abilities |= u16::from(self.antennas) << 8;
        }
        if is_wide && has(17) {
            abilities |= 1 << 1 | u16::from(has(24)) << 6;
        }
        let mut body = [0; 26];
        body[..2].copy_from_slice(&abilities.to_le_bytes());
        body[2] = LONG_ROWS;
        body[3..3 + usize::from(self.antennas.min(2))].fill(0xFF);
        // The slowest one of 40 MHz, which these always say, and that it sends with the same ones.
        (body[3 + 4], body[3 + 12]) = (1, 1);
        if has(30) {
            body[21..25].copy_from_slice(&AIMS.to_le_bytes());
        }
        Some(body)
    }

    fn has_forty(&self) -> bool {
        self.fast.is_some_and(|own| own >> 17 & 1 != 0)
    }

    /// The elements that say all that in a band.
    pub fn elements(&self, band: Band) -> Vec<u8> {
        let mut elements = Vec::new();
        if let Some(fast) = self.fast(band == Band::Five) {
            element::write(&mut elements, piece::HT, &fast);
        }
        if let Some(own) = self.faster.filter(|_| band == Band::Five) {
            element::write(&mut elements, piece::VHT, &own.body());
        }
        elements
    }
}

impl Faster {
    /// What it says of 802.11ac. It does not aim at others, nor at several at the same time.
    fn body(&self) -> [u8; 12] {
        const NOT_USED: u32 = 1 << 11 | 7 << 16 | 1 << 19 | 1 << 20;
        /// The fastest speed with 80 MHz, in Mb/s, with each number of antennas.
        const FASTEST: [[u16; 3]; 2] = [[292, 351, 390], [585, 702, 780]];
        let fastest = |map: u16| {
            let last = |at: &usize| map >> (at * 2) & 3 != NONE;
            let last = (0..FASTEST.len()).rev().find(last);
            last.map_or(0, |at| FASTEST[at][usize::from(map >> (at * 2) & 3)])
        };
        let mut body = [0; 12];
        body[..4].copy_from_slice(&(self.abilities & !NOT_USED).to_le_bytes());
        let rest = [
            self.receives,
            fastest(self.receives),
            self.sends,
            fastest(self.sends),
        ];
        for (place, one) in body[4..].as_chunks_mut::<2>().0.iter_mut().zip(rest) {
            *place = one.to_le_bytes();
        }
        body
    }

    /// The lowest of what both have: what one receives is what the other one sends.
    fn shared(&self, theirs: &[u8]) -> Option<Self> {
        let theirs: &[u8; 12] = theirs.first_chunk()?;
        let lowest = |one: u16, other: u16| {
            (0..8).fold(0, |all, at| {
                let [one, other] = [one, other].map(|map| map >> (at * 2) & 3);
                let is_none = one == NONE || other == NONE;
                all | if is_none { NONE } else { one.min(other) } << (at * 2)
            })
        };
        let shared = Self {
            receives: lowest(self.receives, half(theirs, 8)?),
            sends: lowest(self.sends, half(theirs, 4)?),
            ..*self
        };
        (shared.receives & 3 != NONE && shared.sends & 3 != NONE).then_some(shared)
    }
}

/// How whoever comes in shows that they know the password.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Way {
    /// Also that of WPA2: the keys come later.
    Open,
    /// WPA3: the computer has already done it.
    Proof,
}

/// Which way those elements of security ask for. `None` if there is something that the chip is not going
/// to be able to do here.
pub(crate) fn way(security: &[u8]) -> Option<Way> {
    const OWNER: [u8; 3] = [0x00, 0x0F, 0xAC];
    const TKIP: u8 = 2;
    const AES: u8 = 4;
    let body = security.get(4..)?;
    let suite = |at: usize| {
        let (number, owner) = body.get(at..at + 4)?.split_last()?;
        (*owner == OWNER).then_some(*number)
    };
    let is_one = |at: usize| half(body, at) == Some(1);
    let is_right = matches!(suite(0)?, TKIP | AES) && is_one(4) && suite(6)? == AES && is_one(10);
    match suite(12)? {
        2 | 6 if is_right => Some(Way::Open),
        8 if is_right => Some(Way::Proof),
        _ => None,
    }
}

/// The elements with which a network says that it follows the rules about radar and power.
mod rules {
    pub const LIMIT: u8 = 32;
    pub const POWER: u8 = 33;
    pub const REPORT: u8 = 35;
    pub const CHANNELS: u8 = 36;
    pub const MOVES: u8 = 37;
    pub const SILENCE: u8 = 40;
}

pub(crate) struct Entry<'a> {
    pub network: &'a Network,
    /// Where it is.
    pub place: Place,
    /// All the places where the card can be.
    pub places: &'a [Place],
    pub can: Can,
    pub way: Way,
    /// The elements of security, and the others that the computer wants to say of it.
    pub security: &'a [u8],
    pub more_security: &'a [u8],
    /// The clock of the chip and that of the network when it was heard.
    pub times: [u64; 2],
}

impl Entry<'_> {
    fn find(&self, kind: u8) -> Option<&[u8]> {
        element::find(&self.network.elements, kind).map(|one| one.body)
    }

    /// It has said that it is going to another channel: it is not come into there.
    pub fn is_moving(&self) -> bool {
        self.find(rules::MOVES).is_some()
    }

    pub fn has_rules(&self) -> bool {
        const THOSE: [u8; 5] = [
            rules::LIMIT,
            rules::MOVES,
            rules::POWER,
            rules::REPORT,
            rules::SILENCE,
        ];
        THOSE.into_iter().any(|one| self.find(one).is_some())
    }

    fn has_priorities(&self) -> bool {
        const PRIORITIES: [u8; 4] = [0x00, 0x50, 0xF2, 2];
        element::read(&self.network.elements)
            .any(|one| one.kind == piece::VENDOR && one.body.starts_with(&PRIORITIES))
    }

    /// Whether 802.11n is used, without which nothing that came later is.
    pub fn is_fast(&self) -> bool {
        self.can.fast.is_some() && self.has_priorities() && self.find(piece::HT).is_some()
    }

    /// The speeds that both have, with the mark of those that are needed to be in it.
    fn speeds(&self) -> Vec<u8> {
        const IS_NEEDED: u8 = 0x80;
        let own = wifi::station::rates(self.network.channel.band);
        let mut speeds: Vec<u8> = Vec::new();
        let all = element::read(&self.network.elements)
            .filter(|one| [piece::RATES, piece::MORE_RATES].contains(&one.kind));
        for &rate in all.flat_map(|one| one.body) {
            let is_same = |one: &u8| (one ^ rate) & !IS_NEEDED == 0;
            if own.iter().any(is_same) && !speeds.iter().any(is_same) {
                speeds.push(rate);
            }
        }
        speeds
    }

    /// The order.
    pub fn write(&self) -> Vec<u8> {
        /// Every how many beacons it listens.
        const LISTENS: u16 = 10;
        const NOT_SAID: u16 = 1 << 9 | 1 << 11 | 1 << 12 | 1 << 14 | 1 << 15;
        const HAS_RULES: u16 = 1 << 8;
        const HOW: u16 = 0x11F;
        const DIRECT: u16 = 0x253;
        const BY_COMPUTER: u16 = 0x233;
        const WHOLE: u16 = 0x10A;
        const TIMES: u16 = 0x113;
        const PRIORITIES: [u8; 7] = [0x00, 0x50, 0xF2, 2, 0, 1, 0];
        let network = self.network;
        let rules = if self.has_rules() { HAS_RULES } else { 0 };
        let abilities = network.abilities & !(NOT_SAID | HAS_RULES) | rules;
        let mut order = Vec::from(network.mac);
        for one in [abilities, LISTENS, network.interval] {
            order.extend(one.to_le_bytes());
        }
        // It does not say every how many beacons there is something for everyone.
        order.push(0);

        attach(&mut order, piece::NAME.into(), &network.name);
        let channel = [network.channel.number];
        attach(&mut order, piece::CHANNEL.into(), &channel);
        attach(&mut order, 4, &[0; 6]);
        attach(&mut order, piece::RATES.into(), &self.speeds());
        let is_proof = self.way == Way::Proof;
        let how: u16 = if is_proof { 6 } else { 0 };
        attach(&mut order, HOW, &how.to_le_bytes());
        if let Some(&[first, ..]) = self.find(piece::MORE_SECURITY)
            && is_proof
            && first & 1 << 5 != 0
        {
            attach(&mut order, DIRECT, &[first]);
        }
        let is_fast = self.is_fast();
        if self.can.has_five && !is_fast {
            attach(&mut order, CHANNEL, &self.channel(0));
        }
        if is_proof {
            attach(&mut order, BY_COMPUTER, &[1]);
        }
        if let Some(own) = element::find(self.security, piece::SECURITY) {
            attach(&mut order, own.kind.into(), own.body);
        }
        if is_fast {
            self.write_fast(&mut order);
        }
        if self.has_priorities() {
            attach(&mut order, piece::VENDOR.into(), &PRIORITIES);
        }
        if !self.more_security.is_empty() {
            attach(&mut order, WHOLE, self.more_security);
        }
        let times: Vec<u8> = self.times.into_iter().flat_map(u64::to_le_bytes).collect();
        attach(&mut order, TIMES, &times);
        if self.has_rules() {
            self.write_rules(&mut order);
        }
        order
    }

    /// Its channel, and where the other half is: 0 if there is none, 1 if above and 3 if below.
    fn channel(&self, other: u8) -> [u8; 7] {
        let band = u8::from(self.network.channel.band == Band::Five);
        [
            band | other << 4,
            self.network.channel.number,
            0,
            0,
            0,
            0,
            0,
        ]
    }

    fn write_fast(&self, order: &mut Vec<u8>) {
        const NEIGHBOURS: u8 = 72;
        const NOW: u8 = 199;
        let elements = &self.network.elements;
        let is_five = self.network.channel.band == Band::Five;
        let faster = self
            .can
            .faster
            .filter(|_| is_five)
            .and_then(|own| own.shared(self.find(piece::VHT)?));
        let most = match faster {
            _ if !self.place.has_forty || !self.can.has_forty() => Width::Twenty,
            Some(_) if self.place.has_eighty => Width::Eighty,
            _ => Width::Forty,
        };
        let place = wide::Place::read(self.network.channel, elements, most);
        if let Some(fast) = self.can.fast(most > Width::Twenty) {
            attach(order, piece::HT.into(), &fast);
        }
        let other = match place.is_other_above() {
            None => 0,
            Some(true) => 1,
            Some(false) => 3,
        };
        attach(order, CHANNEL, &self.channel(other));
        if let Some(&[first, ..]) = self.find(NEIGHBOURS) {
            attach(order, NEIGHBOURS.into(), &[first]);
        }
        let Some(faster) = faster else {
            return;
        };
        attach(order, piece::VHT.into(), &faster.body());
        let operation = self.find(piece::VHT_OPERATION);
        if let Some(operation) = operation.and_then(|body| body.first_chunk::<5>()) {
            let mut operation = *operation;
            operation[0] = u8::from(place.width == Width::Eighty);
            attach(order, piece::VHT_OPERATION.into(), &operation);
        }
        if let Some(&[first, ..]) = self.find(NOW) {
            attach(order, NOW.into(), &[first]);
        }
    }

    fn write_rules(&self, order: &mut Vec<u8>) {
        const WHOLE: u16 = 0x10A;
        let limit = self.find(rules::LIMIT).and_then(|body| body.first());
        attach(order, rules::POWER.into(), &[0; 2]);
        let both = [self.network.channel.number, *limit.unwrap_or(&0)];
        attach(order, rules::LIMIT.into(), &both);
        let own = self.places.iter().map(|one| one.channel);
        let own = own.filter(|one| one.band == self.network.channel.band);
        let own: Vec<u8> = own.flat_map(|one| [one.number, 1]).collect();
        let mut channels = Vec::new();
        element::write(&mut channels, rules::CHANNELS, &own);
        attach(order, WHOLE, &channels);
    }
}

/// A list of channels, also that of a search.
pub(crate) const CHANNEL: u16 = 0x101;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ways_of_coming_in() {
        let with = |group, own, method| {
            Vec::from([
                48, 20, 1, 0, 0x00, 0x0F, 0xAC, group, 1, 0, 0x00, 0x0F, 0xAC, own, 1, 0, 0x00,
                0x0F, 0xAC, method, 0, 0,
            ])
        };
        assert_eq!(way(&with(4, 4, 2)), Some(Way::Open));
        assert_eq!(way(&with(2, 4, 6)), Some(Way::Open));
        assert_eq!(way(&with(4, 4, 8)), Some(Way::Proof));
        // Of 256 bits, old, of a company, and GCMP.
        for (group, own, method) in [(10, 4, 2), (4, 2, 2), (4, 4, 1), (8, 8, 8), (4, 9, 2)] {
            assert_eq!(way(&with(group, own, method)), None);
        }
        for size in 0..20 {
            assert_eq!(way(&with(4, 4, 2)[..size]), None);
        }
    }

    #[test]
    fn faster_ones() {
        let own = Faster {
            abilities: 0x339F_79B2,
            receives: 0xFFFA,
            sends: 0xFFFA,
        };
        let body = own.body();
        assert_eq!(word(&body, 0), Some(0x3380_71B2));
        assert_eq!(body[4..], [0xFA, 0xFF, 0x0C, 3, 0xFA, 0xFF, 0x0C, 3]);
        // One that only receives with one antenna, up to the second fastest.
        let mut theirs = body;
        theirs[4] = 0xFD;
        let shared = own.shared(&theirs).unwrap();
        assert_eq!((shared.receives, shared.sends), (0xFFFA, 0xFFFD));
        assert_eq!(half(&shared.body(), 10), Some(351));
        theirs[4] = 0xFF;
        assert_eq!(own.shared(&theirs), None);
        assert_eq!(own.shared(&theirs[..11]), None);
    }
}
