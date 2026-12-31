//! What is written in the orders that an older card wants in another way.

use super::Age;
use crate::orders::{Do, NONE, ONLY, Order, question};
use alloc::vec::Vec;
use wifi::element::kind as piece;
use wifi::station::{Key, KeyKind, Network};
use wifi::{Band, Channel, Mac};
use wifi_card::network::{Body, Faster};

impl Order {
    pub const FRAME_QUEUE: Self = Self(1, 0x1D);
    pub const STAY_OLD: Self = Self(1, 0x29);
    pub const TURNS: Self = Self(1, 0x2C);
    pub const SPEEDS_OLD: Self = Self(1, 0x4E);
    pub const PAGES: Self = Self(1, 0x4F);
    pub const SEARCH_OLD: Self = Self(1, 0x51);
    pub const STOP_SEARCH_OLD: Self = Self(1, 0x52);
    pub const MEASURED: Self = Self(1, 0x6C);
    pub const SLOWS: Self = Self(1, 0x7E);
    pub const OWN_MEMORY: Self = Self(1, 0x88);
    pub const CHOOSES_QUEUES: Self = Self(5, 0x00);
}

/// What it says without being asked.
pub mod news {
    pub const STAYS: (u8, u8) = (1, 0x2A);
    pub const MEASURED: (u8, u8) = (1, 0x6B);
    pub const SEARCHED: (u8, u8) = (1, 0x6D);
    pub const RADIO: (u8, u8) = (1, 0xC0);
    pub const SENT: (u8, u8) = (1, 0x1C);
}

/// Who it speaks to: the access point is the first one, and the second one is who asks when it searches.
const ASKS: u8 = 1;

/// One of the three channels where it can be, which here are kept from the start. The last family
/// has more room for the number.
pub fn place(
    age: Age,
    which: u32,
    channel: Channel,
    action: Do,
    [sends, receives]: [u32; 2],
    count: u32,
) -> Vec<u8> {
    let band = u8::from(channel.band == Band::Two);
    let body = Body::default().word(which).word(action as u32).zeros(4 * 2);
    let body = match age {
        Age::Fourth => body.word(channel.number.into()).bytes(&[band, 0, 0, 0]),
        _ => body.bytes(&[band, channel.number, 0, 0]),
    };
    let how = receives << 1 | count << 10 | count << 12;
    body.word(sends).word(how).zeros(4 * 2).0
}

/// How long what is said of whom it speaks to is.
fn peer_size(age: Age) -> usize {
    if age < Age::Third { 44 } else { 48 }
}

/// Through which queue it is spoken to, and that nothing is sent to it in a row. `peer` is what is said
/// to all the cards.
pub fn peer(age: Age, mut peer: Vec<u8>, queue: u8) -> Vec<u8> {
    const NOT_IN_A_ROW: core::ops::Range<usize> = 2..4;
    const WHAT_CHANGES: usize = 17;
    const QUEUES: core::ops::Range<usize> = 40..44;
    const CHANGES_QUEUES: u8 = 1 << 7;
    const CHANGES_ROWS: u8 = 1 << 1;
    peer[NOT_IN_A_ROW].fill(0xFF);
    peer[QUEUES].copy_from_slice(&(1_u32 << queue).to_le_bytes());
    let is_change = peer[0] != 0;
    if is_change {
        peer[WHAT_CHANGES] = CHANGES_QUEUES | CHANGES_ROWS;
    }
    cut(age, peer)
}

pub fn cut(age: Age, mut peer: Vec<u8>) -> Vec<u8> {
    peer.truncate(peer_size(age));
    peer
}

/// Who asks when it searches.
pub fn who_asks(age: Age, queue: u8) -> Vec<u8> {
    const NO_NETWORK: u32 = 4;
    const ONLY_ASKS: u8 = 4;
    let kind = if age < Age::Third { 0 } else { ONLY_ASKS };
    let body = Body::new(&[0, 0, 0xFF, 0xFF]).word(NO_NETWORK).zeros(8);
    let body = body.bytes(&[ASKS, 0, 0, 0]).zeros(4 * 2 + 4 + 3);
    let body = body.bytes(&[kind]).zeros(4).word(1 << queue).zeros(4);
    cut(age, body.0)
}

/// Opens a queue, which starts empty.
pub fn open_queue(queue: u8, is_for_asking: bool) -> Vec<u8> {
    const IS_OPEN: u8 = 1;
    const WINDOW: u8 = 64;
    // That of what goes to everyone and that of the usual traffic, inside the chip, and which traffic
    // goes through it.
    let (who, line, traffic) = if is_for_asking {
        (ASKS, 5, 8)
    } else {
        (ONLY as u8, 1, 0)
    };
    Body::new(&[0, who, traffic, queue, IS_OPEN, 0, line, WINDOW])
        .zeros(4)
        .0
}

/// What is left in that queue is lost.
pub fn empty(queue: u8) -> Vec<u8> {
    const UNTIL_EMPTY: u16 = 1 << 1;
    Body::default().word(1 << queue).half(UNTIL_EMPTY).half(0).0
}

/// How its time is shared out: it is all for the network, if there is one. The third family also wants
/// to know whether there is any hurry.
pub fn turns(age: Age, is_in_network: bool) -> Vec<u8> {
    const ALL: u32 = 128;
    const PLACES: u32 = 4;
    let mut body = Body::default();
    for at in 0..PLACES {
        let (which, time) = match at {
            0 if is_in_network => (ONLY, ALL),
            0 => (ONLY, 0),
            _ => (NONE, 0),
        };
        body = body.word(which).word(time).word(0);
        if age == Age::Third {
            body = body.word(0);
        }
    }
    body.0
}

/// It stays in the channel of the network for that long, which has to begin at once.
pub fn stay(network: &Network, time: u32) -> Vec<u8> {
    const JOINS: u32 = 0;
    const SAYS_START: u16 = 1 << 0;
    const SAYS_END: u16 = 1 << 1;
    const AT_ONCE: u16 = 1 << 11;
    const ONCE: u8 = 1;
    let latest = u32::from(network.interval / 2);
    let body = Body::default().word(ONLY).word(Do::Add as u32);
    let body = body.word(JOINS).word(0).word(latest).word(0);
    let body = body.word(1).word(time).bytes(&[ONCE, 0]);
    body.half(SAYS_START | SAYS_END | AT_ONCE).0
}

/// `which` is the number that it gave to it.
pub fn do_not_stay(which: u32) -> Vec<u8> {
    let body = Body::default().word(ONLY).word(Do::Remove as u32);
    body.word(which).zeros(4 * 5 + 4).0
}

/// A key for what arrives. That of TKIP is not given to it: see [`super::chip`].
pub fn key(key: &Key, protects_orders: bool) -> Vec<u8> {
    const AES: u16 = 2;
    const HAS_NUMBER: u16 = 1 << 3;
    const IS_FOR_ALL: u16 = 1 << 14;
    const PROTECTS_ORDERS: u16 = 1 << 15;
    const SIZE: usize = 32;
    const LAST: usize = 16;
    const FOR_TKIP: usize = 12;
    let is_for_all = key.kind != KeyKind::Pairwise;
    let mut how = AES | HAS_NUMBER | u16::from(key.number & 0b11) << 8;
    if is_for_all {
        how |= IS_FOR_ALL;
    }
    if protects_orders {
        how |= PROTECTS_ORDERS;
    }
    // Each one has its place.
    let body = Body::new(&[ONLY as u8, is_for_all.into()]).half(how);
    let body = body.bytes(&key.key).zeros(SIZE - key.key.len());
    // The number of the last one has a hole, as in the frames.
    let [a, b, c, d, e, f] = key.sequence;
    let body = body.bytes(&[a, b, 0, 0, c, d, e, f]);
    body.zeros(LAST - 8 + FOR_TKIP).0
}

/// That of the orders for everyone, in all the families but the last one.
pub fn management_key(key: &Key) -> Vec<u8> {
    const AES: u32 = 2;
    const DERIVED: usize = 32;
    let body = Body::default().word(AES).bytes(&key.key).zeros(DERIVED);
    let body = body.word(key.number.into()).word(ONLY);
    body.bytes(&key.sequence).zeros(2).0
}

/// How what it brings from the computer is there: a signature and then groups of pages.
pub fn pages(places: &[u32], in_last: u32) -> Vec<u8> {
    const IS_SIGNED: u32 = 1 << 9;
    const IS_ON: u32 = 1 << 8;
    /// How long each group is, as an exponent of two.
    const GROUP: u32 = 15;
    const MOST: usize = super::firmware::GROUPS + 1;
    let body = Body::default().word(IS_SIGNED | IS_ON | in_last);
    let body = body.word(GROUP).word(places.len() as u32 - 1);
    let body = places
        .iter()
        .fold(body, |body, place| body.word(place >> 12));
    body.zeros((MOST - places.len()) * 4).0
}

/// What all the searches have in common.
pub struct Search<'a> {
    pub channels: &'a [Channel],
    /// Empty for any network.
    pub name: &'a [u8],
    pub own: Mac,
    pub faster: Option<&'a Faster>,
    pub is_in_network: bool,
    /// With which antennas it receives, and the speed at which it asks in each band.
    pub receives: u32,
    pub speeds: [u32; 2],
}

/// The kinds of names that a search can have, of which only one is used.
const NAMES: usize = 20;
const NAME: usize = 34;
const ACTIVE: u8 = 10;
const PASSIVE: u8 = 110;
const IN_PIECES: u8 = 44;
const PRIORITY: u32 = 2;
/// It goes back to its network, in units of 1.024 ms, after so long away from it, and for so long.
const AWAY: u32 = 120;

impl Search<'_> {
    fn has_name(&self) -> bool {
        (1..=32).contains(&self.name.len())
    }

    fn away(&self) -> u32 {
        if self.is_in_network { AWAY } else { 0 }
    }

    fn names(&self) -> Vec<u8> {
        let mut names = Vec::new();
        if self.has_name() {
            names.extend([piece::NAME, self.name.len() as u8]);
            names.extend(self.name);
        }
        names.resize(NAMES * NAME, 0);
        names
    }

    /// What the first two families want.
    pub fn early(&self) -> Vec<u8> {
        const CHANNELS: usize = 40;
        const LONGER: u8 = 90;
        const EVERYTHING: u32 = 1 << 0;
        const ONLY_LISTENS: u32 = 1 << 1;
        const TO_JOIN: u32 = 1 << 2;
        const SAYS_EACH_TURN: u32 = 1 << 3;
        const CAN_STAY_LONGER: u32 = 1 << 7;
        const TWO: u32 = 1;
        const TAKES_GROUPS: u32 = 1 << 2;
        const TAKES_BEACONS: u32 = 1 << 6;
        const NUMBERS_THEM: u32 = 1 << 13;
        const WITHOUT_BLUETOOTH: u32 = 1 << 12;
        const IN_PART: u32 = 1 << 28;
        const WITH_NAME: u32 = 1 << 1;
        let has_name = self.has_name();
        let channels = &self.channels[..self.channels.len().min(CHANNELS)];
        let kind = if has_name { TO_JOIN } else { ONLY_LISTENS };
        let how = EVERYTHING | SAYS_EACH_TURN | CAN_STAY_LONGER | kind;
        let antennas = self.receives;
        let antennas = 1 | antennas << 1 | antennas << 4 | antennas << 7;

        let body = Body::default().word(0).bytes(&[channels.len() as u8]);
        let body = body.bytes(&[ACTIVE, PASSIVE, IN_PIECES, LONGER, 0]);
        let body = body.half(antennas as u16).word(how);
        let body = body.word(self.away()).word(self.away());
        let mut body = body.word(TWO).word(TAKES_GROUPS | TAKES_BEACONS);
        for speed in self.speeds {
            body = body.word(NUMBERS_THEM | WITHOUT_BLUETOOTH).word(speed);
            body = body.bytes(&[ASKS, 0, 0, 0]);
        }
        let body = body.bytes(&self.names()).word(PRIORITY);
        // Only one turn, and without leaving out any channel.
        let body = body.word(1).word(0).bytes(&[0, 0, 1, 1]).zeros(4);
        let mut body = body.half(0).half(1).half(0).half(1);
        let flags = IN_PART | if has_name { WITH_NAME } else { 0 };
        for channel in channels {
            let one = body.word(flags).half(channel.number.into());
            body = one.half(1).word(0);
        }
        let body = body.zeros((CHANNELS - channels.len()) * 12);
        body.bytes(&question(self.own, self.faster, 2, false)).0
    }

    /// And the other ones.
    pub fn late(&self, age: Age) -> Vec<u8> {
        const CHANNELS: usize = 52;
        const EVERYTHING: u16 = 1 << 2;
        const ONLY_LISTENS: u16 = 1 << 3;
        const TO_JOIN: u16 = 1 << 4;
        const SAYS_EACH_TURN: u16 = 1 << 5;
        const CAN_STAY_LONGER: u16 = 1 << 13;
        const IN_ANY_ORDER: u8 = 1 << 1;
        /// How many networks it expects to hear in each channel, and in the most used ones.
        const EXPECTED: [u8; 2] = [2, 10];
        let has_name = self.has_name();
        let channels = &self.channels[..self.channels.len().min(CHANNELS)];
        let kind = if has_name { TO_JOIN } else { ONLY_LISTENS };
        let how = EVERYTHING | SAYS_EACH_TURN | CAN_STAY_LONGER | kind;
        let most = if has_name { 100 } else { 300 };
        let is_last = age == Age::Fourth;

        let body = Body::default().word(0).word(0).word(PRIORITY);
        let body = body.half(how).bytes(&[0, ONLY as u8]);
        let body = match is_last {
            true => body.bytes(&[ACTIVE, 0, 0]).bytes(&EXPECTED),
            false => body.bytes(&[ACTIVE, PASSIVE, IN_PIECES]).bytes(&EXPECTED),
        };
        let body = body.bytes(&[if is_last { IN_ANY_ORDER } else { 0 }]);
        let body = body.half(most).word(self.away()).word(0);
        let mut body = body.word(self.away()).word(0).word(PRIORITY);
        if is_last {
            body = body.bytes(&[PASSIVE, 0, 0, 0]);
        }
        body = body.bytes(&[0, channels.len() as u8, 0, 0]);
        for channel in channels {
            body = body.word(has_name.into());
            body = body.bytes(&[channel.number, 1, 0, 0]);
        }
        let body = body.zeros((CHANNELS - channels.len()) * 8);
        // Only one turn.
        let body = body.bytes(&[0, 0, 1, 0]).zeros(4 + 4);
        let body = body.bytes(&question(self.own, self.faster, 2, true));
        body.bytes(&self.names()).0
    }
}

/// What all the searches of the last two families have in common, which is said only once.
pub fn searches(channels: &[Channel], own: Mac, [sends, receives]: [u32; 2]) -> Vec<u8> {
    /// It is on, the chip may also search on its own, and everything that comes is said: with which
    /// antennas, who asks, for how long, how the channels are, at which speeds and with which address.
    const HOW: u32 = 1 << 0
        | 1 << 3
        | 1 << 8
        | 1 << 9
        | 1 << 10
        | 1 << 11
        | 1 << 13
        | 1 << 14
        | 1 << 15
        | 1 << 17;
    const CHANNELS: usize = 52;
    const SPEEDS: u32 = 0xFFF;
    const LONGER: u8 = 90;
    let channels = &channels[..channels.len().min(CHANNELS)];
    let body = Body::default().word(HOW | (channels.len() as u32) << 26);
    let body = body.word(sends).word(receives).word(SPEEDS << 16 | SPEEDS);
    let body = body.word(0).word(0);
    let body = body.bytes(&[ACTIVE, PASSIVE, IN_PIECES, LONGER]);
    let body = body.bytes(&own).bytes(&[ASKS, 0]);
    let numbers: Vec<u8> = channels.iter().map(|one| one.number).collect();
    body.bytes(&numbers).zeros(CHANNELS - numbers.len()).0
}
