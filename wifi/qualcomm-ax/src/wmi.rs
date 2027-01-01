//! The orders for the program of the chip, and what it says on its own. Everything goes in parts, each
//! one with what it is and how long it is before it.

use crate::country::{Allowed, POWER, Rule};
use crate::files::word;
use crate::pci::Family;
use alloc::vec::Vec;
use wifi::station::{Key, KeyKind};
use wifi::{Band, Channel, Mac};
use wifi_card::network::{Body, Wait};
use wifi_card::wide::{Place, Width};

/// The only network interface that is used, and the whole card.
const OWN: u32 = 0;
const CARD: u32 = 0;
/// That it is not one of several networks that share what they say, in the last family.
const ALONE: u32 = 1;
/// That no part of the channel is left out, in the last family.
const WHOLE: u32 = !0;

mod tag {
    pub const NUMBERS: u16 = 16;
    pub const BYTES: u16 = 17;
    pub const PARTS: u16 = 18;
    pub const FIXED_PARTS: u16 = 19;

    pub const SERVICES: u16 = 32;
    pub const READY: u16 = 35;
    pub const SEARCH: u16 = 36;
    pub const STARTED: u16 = 40;
    pub const STOPPED: u16 = 41;
    pub const HAS_KEY: u16 = 42;
    pub const PUT_OUT: u16 = 43;
    pub const HEARD: u16 = 44;
    pub const SENT: u16 = 423;
    pub const ENTERED: u16 = 434;
    pub const PEER_DELETED: u16 = 451;
    pub const RADIO: u16 = 528;
    pub const WAY: u16 = 529;
    pub const MORE_SERVICES: u16 = 559;
    pub const RULE: u16 = 608;
    pub const RULES: u16 = 609;
    pub const LONG_RULE: u16 = 937;
    pub const LONG_RULES: u16 = 938;
    pub const LAST_SERVICES: u16 = 820;

    pub const INIT: u16 = 74;
    pub const RESOURCES: u16 = 75;
    pub const START_SEARCH: u16 = 77;
    pub const STOP_SEARCH: u16 = 78;
    pub const CHANNELS: u16 = 79;
    pub const CHANNEL: u16 = 80;
    pub const SET_CARD: u16 = 82;
    pub const CREATE: u16 = 86;
    pub const START: u16 = 88;
    pub const UP: u16 = 92;
    pub const STOP: u16 = 93;
    pub const DOWN: u16 = 94;
    pub const SET_OWN: u16 = 95;
    pub const KEY: u16 = 96;
    pub const CREATE_PEER: u16 = 97;
    pub const DELETE_PEER: u16 = 98;
    pub const SET_PEER: u16 = 100;
    pub const ENTER: u16 = 101;
    pub const FASTEST: u16 = 102;
    pub const SAVES: u16 = 108;
    pub const SAVES_HOW: u16 = 109;
    pub const WAITS: u16 = 199;
    pub const MAKER: u16 = 349;
    pub const ANTENNAS: u16 = 411;
    pub const SEND: u16 = 422;
    pub const TOGETHER: u16 = 426;
    pub const SET_WAY: u16 = 515;
    pub const QUEUE: u16 = 549;
    pub const RADARS: u16 = 592;
    /// How a peer is in a network that uses several channels at once.
    pub const PEER_LINKS: u16 = 981;
}

/// An order: which one it is and what it says.
#[derive(Clone, PartialEq, Debug)]
pub struct Order {
    pub number: u32,
    pub body: Vec<u8>,
}

/// Something of the whole card that can be set.
pub mod card {
    pub const SENDS_WITH: u32 = 1;
    pub const RECEIVES_WITH: u32 = 2;
    /// In units of half a dBm.
    pub const POWER_TWO: u32 = 3;
    pub const POWER_FIVE: u32 = 4;
    pub const CHANGES_WIDTH: u32 = 10;
    pub const PROTECTS_PRIORITIES: u32 = 34;
    pub const ARP_PRIORITY: u32 = 35;
    pub const FOR_EVERYONE: u32 = 143;
}

/// Something of the network interface.
pub mod own {
    pub const ASKS_FIRST_FROM: u32 = 1;
    pub const INTERVAL: u32 = 3;
    pub const SLOTS: u32 = 7;
    pub const PREAMBLE: u32 = 8;
    /// The speed of what is not data.
    pub const SPEED: u32 = 25;
    pub const PROTECTION: u32 = 26;
    pub const GROUP_KEY: u32 = 33;
    pub const ANTENNAS: u32 = 34;
    pub const ASKS_FIRST: u32 = 44;
    /// How the frames are given to it, and how it gives them.
    pub const TAKES: u32 = 48;
    pub const GIVES: u32 = 91;
}

/// Something of the network where it is.
pub mod peer {
    pub const SAVES_ANTENNAS: u32 = 1;
    pub const IS_ALLOWED: u32 = 3;
    /// Through which ring what it says comes.
    pub const WAY_IN: u32 = 19;
}

/// What the program says that it can do.
pub mod service {
    /// It says when it has deleted something.
    pub const SAYS_DELETED: usize = 92;
    /// It can search with another address, and wants to know who made the card.
    pub const OTHER_ADDRESS: usize = 155;
    /// It says the rest in one more message.
    pub const SAYS_MORE: usize = 220;
    /// It can say the rules of the countries with more details.
    pub const LONG_RULES: usize = 281;
    /// It says who each frame is from in its second way.
    pub const SECOND_WAY: usize = 365;
    /// It understands the empty frames of those that repeat the network.
    pub const EMPTY_FRAMES: usize = 421;
}

/// What a radio can do in a band.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Radio {
    pub antennas: u8,
    pub faster: u32,
    pub fastest: u32,
}

/// What the program says of itself and of the card before it starts to work.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Services {
    /// 128 with four in each number, and the rest with 32.
    pub first: Vec<u32>,
    pub more: Vec<u32>,
    pub antennas: u8,
    /// The least and the most power, in dBm.
    pub power: [u32; 2],
    pub two: Option<Radio>,
    pub five: Option<Radio>,
}

impl Services {
    pub fn has(&self, which: usize) -> bool {
        const FIRST: usize = 128;
        let (words, bit, each) = match which.checked_sub(FIRST) {
            None => (&self.first, which, 4),
            Some(bit) => (&self.more, bit, 32),
        };
        let word = words.get(bit / each);
        word.is_some_and(|word| word >> (bit % each) & 1 != 0)
    }
}

/// Something that is not data and has come from the air.
#[derive(Clone, PartialEq, Debug)]
pub struct Heard {
    pub channel: Channel,
    pub signal: i8,
    pub frame: Vec<u8>,
}

/// What the program says.
#[derive(Clone, PartialEq, Debug)]
pub enum News {
    /// The first part of what it can do, the second one, and the third one.
    Services(Services),
    MoreServices(Vec<u32>),
    Radios([Option<Radio>; 2]),
    /// With some things that it can do, in the last family.
    LastServices(u32),
    Ready(Mac),
    Rules(Vec<Rule>),
    /// The search with that number is over.
    Searched(u32),
    Heard(Heard),
    /// It is already in the channel, or it cannot be.
    Started(bool),
    Stopped,
    Entered,
    /// It has taken a key, or it does not want it.
    Key(bool),
    PeerDeleted,
    /// The network is no longer there.
    PutOut,
    /// Something that is not data has gone out.
    Sent(u32),
    /// It does not make sense.
    Broken,
    Other,
}

/// What is said of a network when it lets this computer in.
#[derive(Clone, PartialEq, Debug)]
pub struct Peer {
    pub mac: Mac,
    pub number: u16,
    pub flags: u32,
    pub abilities: u16,
    pub faster: u16,
    pub fastest: u32,
    /// How many bytes it takes in a row, and with how much time between two.
    pub in_a_row: u32,
    pub pause: u32,
    pub speed_flags: u32,
    pub antennas: u8,
    pub mode: u32,
    pub speeds: Vec<u8>,
    pub faster_speeds: Vec<u8>,
    pub fastest_receives: u16,
    pub fastest_sends: u16,
}

pub mod peer_flag {
    pub const IS_ALLOWED: u32 = 1 << 0;
    pub const HAS_PRIORITIES: u32 = 1 << 1;
    pub const WAITS_FOR_KEY: u32 = 1 << 2;
    pub const WAITS_FOR_GROUP_KEY: u32 = 1 << 4;
    pub const IS_FASTER: u32 = 1 << 12;
    pub const FORTY: u32 = 1 << 13;
    pub const CORRECTION: u32 = 1 << 16;
    pub const TWICE: u32 = 1 << 21;
    pub const IS_FASTEST: u32 = 1 << 25;
    pub const EIGHTY: u32 = 1 << 26;
    pub const PROTECTS_ORDERS: u32 = 1 << 27;
}

/// The number of a way of using a channel.
pub fn mode(place: Place, is_faster: bool, is_fastest: bool) -> u32 {
    let is_two = place.channel.band == Band::Two;
    match (place.width, is_fastest, is_faster) {
        (Width::Eighty, true, _) => 10,
        (Width::Forty, true, _) => 9,
        (Width::Twenty, true, _) if !is_two => 8,
        (Width::Forty | Width::Eighty, false, true) => {
            if is_two {
                7
            } else {
                6
            }
        }
        (_, _, true) if is_two => 5,
        (_, _, true) => 4,
        _ if is_two => 1,
        _ => 0,
    }
}

/// What a channel allows.
mod allows {
    /// Only listening, until somebody is heard.
    pub const LISTENING: u32 = 1 << 7;
    pub const HAS_RADARS: u32 = 1 << 10;
    pub const FASTER: u32 = 1 << 11;
    pub const FASTEST: u32 = 1 << 12;
}

/// In MHz, also when it is the middle of several together, where there is no channel.
pub fn frequency(channel: Channel) -> u32 {
    match channel.band {
        Band::Five => 5000 + 5 * u32::from(channel.number),
        // Nobody asks for one that does not exist.
        Band::Two | Band::Six => channel.frequency().unwrap_or(0).into(),
    }
}

/// A frequency, and how it is used.
fn channel(place: Place, how: u32, power: u8) -> Body {
    let center = Channel {
        number: place.center(),
        ..place.channel
    };
    let power = u32::from(power);
    let body = Body::default()
        .word(frequency(place.channel))
        .word(frequency(center))
        .word(0)
        .word(how);
    // The most, and the most of the country, which is the same.
    let body = body.word(power << 8 | power << 16).word(power << 8);
    part(tag::CHANNEL, body)
}

fn address(body: Body, mac: Mac) -> Body {
    body.bytes(&mac).zeros(2)
}

fn padded(bytes: &[u8]) -> Body {
    Body::new(bytes).zeros(bytes.len().next_multiple_of(4) - bytes.len())
}

fn part(tag: u16, body: Body) -> Body {
    Body::default()
        .half(body.0.len() as u16)
        .half(tag)
        .bytes(&body.0)
}

fn numbers(all: &[u32]) -> Body {
    all.iter()
        .fold(Body::default(), |body, &one| body.word(one))
}

/// The parts of something. `None` if one of them is cut.
fn parts(mut bytes: &[u8]) -> Option<Vec<(u16, &[u8])>> {
    let mut parts = Vec::new();
    while !bytes.is_empty() {
        let (start, rest) = bytes.split_first_chunk::<4>()?;
        let [size, tag] = [[start[0], start[1]], [start[2], start[3]]].map(u16::from_le_bytes);
        let (body, rest) = rest.split_at_checked(size.into())?;
        parts.push((tag, body));
        bytes = rest;
    }
    Some(parts)
}

/// An order with a single part.
fn one(number: u32, tag: u16, body: Body) -> Order {
    Order {
        number,
        body: part(tag, body).0,
    }
}

/// What the last family is told besides, which depends on what it can do.
#[derive(Clone, Copy, Default)]
pub struct More {
    flags: u32,
    says: u32,
}

impl More {
    pub fn new(services: &Services, said: u32) -> Self {
        /// It counts the beacons on its own, and does not say where it notes each peer.
        const USUAL: u32 = 1 << 9 | 1 << 18;
        const EMPTY_FRAMES: u32 = 1 << 22;
        const LONG_RULES: u32 = 1 << 4;
        let way = match services.has(service::SECOND_WAY) {
            true => 2,
            false => said & 0b11,
        };
        let has = |which, bit| if services.has(which) { bit } else { 0 };
        Self {
            flags: USUAL | way << 4 | has(service::EMPTY_FRAMES, EMPTY_FRAMES),
            says: has(service::LONG_RULES, LONG_RULES),
        }
    }
}

/// Starts the program, and says how many of each thing there can be.
pub fn init(family: Family, antennas: u8, more: More) -> Order {
    const NATIVE: u32 = 1;
    const HIGH: u32 = 100;
    const LOW: u32 = 40;
    const VERSION: usize = 24;
    const MORE_OF_CHANNELS: u32 = 1 << 5;
    /// The strength with which what is sent is heard.
    const STRENGTH: u32 = 1 << 18;
    const REST: usize = 72;
    let is_last = family == Family::Wcn7850;
    let what = MORE_OF_CHANNELS | if is_last { STRENGTH } else { 0 };
    let mask = every_antenna(antennas);
    let resources = numbers(&[
        4, 16, 3, 3, 2, 32, 16, mask, mask, HIGH, HIGH, HIGH, LOW, NATIVE, 4, 3, 3, 8, 0, 0, 0,
        1024, 0, 0, 0, 0, 0, 2, 0x400, 0xA, 1, 8, 2, 0x20, 0x16,
    ]);
    let resources = resources
        .zeros(4 * 8)
        .word(what)
        .zeros(4 * 9)
        // It is told in each order which part of the card it is for.
        .word(1);
    let resources = if is_last {
        // Which way of saying who is there, and then the rest.
        let resources = resources.zeros(4 * 2).word(1).zeros(4 * 10);
        let resources = resources.word(more.flags).word(more.says);
        resources.zeros(4 * 3)
    } else {
        resources.zeros(REST)
    };
    let start = Body::default().zeros(VERSION).word(0);
    let body = part(tag::INIT, start).bytes(&part(tag::RESOURCES, resources).0);
    Order {
        number: 0x1,
        body: body.bytes(&part(tag::PARTS, Body::default()).0).0,
    }
}

pub fn every_antenna(antennas: u8) -> u32 {
    (1 << antennas) - 1
}

/// That it uses both radios at the same time, one for each band.
pub fn use_both() -> Order {
    const BOTH: u32 = 1;
    one(0x401E, tag::SET_WAY, numbers(&[CARD, BOTH, 0]))
}

pub fn set_card(setting: u32, value: u32) -> Order {
    one(0x4003, tag::SET_CARD, numbers(&[CARD, setting, value]))
}

pub fn set_own(setting: u32, value: u32) -> Order {
    one(0x5008, tag::SET_OWN, numbers(&[OWN, setting, value]))
}

pub fn set_peer(mac: Mac, setting: u32, value: u32) -> Order {
    let body = address(numbers(&[OWN]), mac).word(setting).word(value);
    one(0x6004, tag::SET_PEER, body)
}

/// Who made the card, for the searches.
pub fn maker(mac: Mac) -> Order {
    let maker = u32::from_be_bytes([0, mac[0], mac[1], mac[2]]);
    one(0x3006, tag::MAKER, numbers(&[maker]))
}

/// It looks for radars on its own where it has to.
pub fn mind_radars() -> Order {
    one(0xA005, tag::RADARS, numbers(&[CARD]))
}

/// How it shares out what it receives. It always gives it frame by frame.
pub fn give_apart() -> Order {
    const SEEDS: u32 = 16;
    const ANY: u32 = 0x9E37_79B9;
    let seeds = (1..=SEEDS).map(|one| ANY.wrapping_mul(one));
    let body = seeds.fold(numbers(&[0, 0]), |body, one| body.word(one));
    one(0x1_D010, tag::TOGETHER, body.word(CARD))
}

/// Where it may be, and where it cannot speak before having heard somebody.
pub fn channels(all: &[Allowed]) -> Order {
    let list = all.iter().fold(Body::default(), |body, one| {
        let place = Place::narrow(one.channel);
        let mut how = mode(place, false, false) | allows::FASTER;
        if one.channel.band == Band::Five {
            how |= allows::FASTEST;
        }
        if !one.channel.is_free() {
            how |= allows::LISTENING;
        }
        if one.has_radars {
            how |= allows::HAS_RADARS;
        }
        body.bytes(&channel(place, how, one.power).0)
    });
    let start = part(tag::CHANNELS, numbers(&[all.len() as u32, 0, CARD]));
    Order {
        number: 0x3003,
        body: start.bytes(&part(tag::PARTS, list).0).0,
    }
}

/// Creates the network interface.
pub fn create(family: Family, mac: Mac, [two, five]: [u8; 2]) -> Order {
    const STATION: u32 = 2;
    const BANDS: u32 = 2;
    let body = address(numbers(&[OWN, STATION, 0]), mac).word(BANDS);
    let body = body.word(CARD);
    let body = match family {
        Family::Qca6390 | Family::Wcn6855 => body.zeros(8),
        // It does not share its name with others, and what is counted of it goes in the first place.
        Family::Wcn7850 => body.word(ALONE).word(0).word(1).word(0),
    };
    let body = part(tag::CREATE, body);
    let antennas = [(0, two), (1, five)].map(|(band, count)| {
        let count = u32::from(count);
        part(tag::ANTENNAS, numbers(&[band, count, count])).0
    });
    let antennas = Body::default().bytes(&antennas.concat());
    Order {
        number: 0x5001,
        body: body.bytes(&part(tag::PARTS, antennas).0).0,
    }
}

pub fn save_power(saves: bool) -> Order {
    one(0x9001, tag::SAVES, numbers(&[OWN, saves.into()]))
}

pub fn save_power_how(which: u32, value: u32) -> Order {
    one(0x9002, tag::SAVES_HOW, numbers(&[OWN, which, value]))
}

#[derive(Clone, Copy)]
pub struct Start {
    pub interval: u16,
    pub every: u8,
    pub is_faster: bool,
    pub is_fastest: bool,
    pub protects_orders: bool,
    pub antennas: u8,
    pub power: u8,
    pub is_again: bool,
}

/// Goes to a channel. `is_again` if it already was in another one.
pub fn start(family: Family, place: Place, how: Start) -> Order {
    const NAME: usize = 36;
    const PROTECTS_ORDERS: u32 = 1 << 1;
    const CORRECTS: u32 = 1 << 3;
    /// From here on, the program itself listens for radars.
    const HAS_RADARS: u8 = 52;
    let mut flags = CORRECTS;
    if how.protects_orders {
        flags |= PROTECTS_ORDERS;
    }
    let mut allowed = 0;
    if place.channel.band == Band::Five && place.channel.number >= HAS_RADARS {
        allowed |= allows::LISTENING;
    }
    let antennas = how.antennas.into();
    let start = numbers(&[OWN, 0, how.interval.into(), how.every.into(), flags]);
    let start = start.zeros(NAME + 4 * 4).word(antennas).word(antennas);
    let start = match family {
        Family::Qca6390 | Family::Wcn6855 => start.zeros(4 * 6),
        Family::Wcn7850 => start.zeros(4 * 4).word(ALONE).zeros(4 * 2).word(WHOLE),
    };
    let start = part(tag::START, start);
    let mode = mode(place, how.is_faster, how.is_fastest);
    let where_to = channel(place, mode | allowed, how.power.min(POWER));
    Order {
        number: if how.is_again { 0x5004 } else { 0x5003 },
        body: start
            .bytes(&where_to.0)
            .bytes(&part(tag::PARTS, Body::default()).0)
            .0,
    }
}

pub fn up(number: u16, mac: Mac) -> Order {
    let body = address(numbers(&[OWN, number.into()]), mac);
    one(0x5005, tag::UP, body.zeros(16))
}

pub fn down() -> Order {
    one(0x5007, tag::DOWN, numbers(&[OWN]))
}

pub fn stop() -> Order {
    one(0x5006, tag::STOP, numbers(&[OWN]))
}

pub fn create_peer(family: Family, mac: Mac) -> Order {
    const USUAL: u32 = 0;
    const NUMBER: u32 = 0x6001;
    let body = address(numbers(&[OWN]), mac).word(USUAL);
    match family {
        Family::Qca6390 | Family::Wcn6855 => one(NUMBER, tag::CREATE_PEER, body),
        Family::Wcn7850 => {
            // It is not one of those that use several channels at once.
            let links = part(tag::PEER_LINKS, numbers(&[0]));
            let body = part(tag::CREATE_PEER, body.zeros(4 * 3));
            Order {
                number: NUMBER,
                body: body.bytes(&part(tag::PARTS, links).0).0,
            }
        }
    }
}

pub fn delete_peer(mac: Mac) -> Order {
    one(0x6002, tag::DELETE_PEER, address(numbers(&[OWN]), mac))
}

/// Where what is noted of the frames of a priority is, and how many of them can come in a row.
pub fn queue(mac: Mac, priority: u8, place: u32, size: u16) -> Order {
    let priority = u32::from(priority);
    let body = address(numbers(&[OWN]), mac);
    let body = body.word(priority).word(place).word(0).word(priority);
    one(0x6013, tag::QUEUE, body.word(1).word(size.into()))
}

pub fn enter(family: Family, peer: &Peer) -> Order {
    const LISTENS: u32 = 1;
    const IS_NEW: u32 = 1;
    /// That the network does not know the first speeds of those of 802.11ax.
    const WITHOUT_AX: u32 = 1 << 24;
    let (speeds, faster) = (&peer.speeds, &peer.faster_speeds);
    let start = address(Body::default(), peer.mac).bytes(
        &numbers(&[
            OWN,
            IS_NEW,
            peer.number.into(),
            peer.flags,
            peer.abilities.into(),
            LISTENS,
            peer.faster.into(),
            peer.in_a_row,
            peer.pause,
            peer.speed_flags,
            peer.antennas.into(),
            peer.fastest,
            peer.mode,
            0,
            0,
            speeds.len() as u32,
            faster.len() as u32,
        ])
        .0,
    );
    // What is only of 802.11ax.
    let (start, nothing) = match family {
        Family::Qca6390 | Family::Wcn6855 => (start.zeros(164 - 80), 1),
        // And what is only of 802.11be.
        Family::Wcn7850 => (start.zeros(4 * 25).word(WHOLE).zeros(4 * 16), 9),
    };
    let fastest = match peer.flags & peer_flag::IS_FASTEST != 0 {
        true => [
            // What the network sends goes first, and then what it receives.
            0,
            u32::from(peer.fastest_sends) | WITHOUT_AX,
            0,
            peer.fastest_receives.into(),
            0xFF,
        ],
        false => [0; 5],
    };
    let body = part(tag::ENTER, start)
        .bytes(&part(tag::BYTES, padded(speeds)).0)
        .bytes(&part(tag::BYTES, padded(faster)).0)
        .bytes(&part(tag::FASTEST, numbers(&fastest)).0);
    let body = (0..nothing).fold(body, |body, _| {
        body.bytes(&part(tag::PARTS, Body::default()).0)
    });
    Order {
        number: 0x6005,
        body: body.0,
    }
}

/// How long each kind of traffic waits: the usual one, that of the background, video and voice.
pub fn waits(waits: [Wait; 4]) -> Order {
    let body = waits.iter().fold(numbers(&[OWN]), |body, wait| {
        let numbers = numbers(&[
            wait.least.into(),
            wait.longest.into(),
            wait.slots.into(),
            wait.most.into(),
            0,
            0,
        ]);
        body.bytes(&part(tag::WAITS, numbers).0)
    });
    one(0x500D, tag::WAITS, body.word(0))
}

/// `None` if it is not for the chip.
pub fn key(mac: Mac, key: &Key) -> Option<Order> {
    const FOR_EVERYONE: u32 = 1;
    const TKIP: u32 = 2;
    const CCMP: u32 = 4;
    const COUNTS: usize = 3 * 8 + 2 * 16;
    let flags = match key.kind {
        KeyKind::Pairwise => 0,
        KeyKind::Group => FOR_EVERYONE,
        KeyKind::Management => return None,
    };
    let (kind, signature) = if key.signing.is_some() {
        (TKIP, 8)
    } else {
        (CCMP, 0)
    };
    let mut data = Vec::from(key.key);
    if let Some(signing) = key.signing {
        // First that of what is sent, and the network keeps its own one first.
        data.extend(&signing[8..]);
        data.extend(&signing[..8]);
    }
    let body = address(numbers(&[OWN]), mac);
    let body = body.bytes(&numbers(&[key.number.into(), flags, kind]).0);
    let body = body.zeros(COUNTS);
    let size = data.len() as u32;
    let body = body.bytes(&numbers(&[size, signature, signature, 0, 0]).0);
    Some(Order {
        number: 0x5009,
        body: part(tag::KEY, body)
            .bytes(&part(tag::BYTES, Body(data)).0)
            .0,
    })
}

/// How the searches of this computer are told from those that the program could do on its own.
pub const SEARCHES: u32 = 0xA000;
const REQUESTER: u32 = 1;

pub fn search(number: u32, name: &[u8], all: &[Allowed], elements: &[u8]) -> Order {
    const LOW: u32 = 1;
    /// It says when it starts, when it finishes, when it changes channels, and when it cannot be.
    const SAYS: u32 = 1 | 2 | 4 | 8 | 0x10 | 0x40;
    const ACTIVE: u32 = 50;
    const PASSIVE: u32 = 150;
    /// How long it is in its network between two channels.
    const REST: [u32; 2] = [50, 500];
    /// Less than the time that is waited for it.
    const LONGEST: u32 = 14_000;
    const BEFORE_ASKING: u32 = 5;
    const SAYS_CHANNELS: u32 = 1 << 4;
    /// The addresses, the elements, who made it and the times of 6 GHz.
    const ADDRESSES: usize = 16 + 32 + 4 + 4 + 4;
    let count = all.len() as u32;
    let start = numbers(&[
        number,
        REQUESTER,
        OWN,
        LOW,
        SAYS,
        ACTIVE,
        PASSIVE,
        REST[0],
        REST[1],
        0,
        0,
        0,
        LONGEST,
        BEFORE_ASKING,
        SAYS_CHANNELS,
        0,
        count,
        1,
        1,
        elements.len() as u32,
        0,
    ]);
    let start = start.zeros(ADDRESSES).word(40).word(30).word(0);
    let all: Vec<u32> = all.iter().map(|one| frequency(one.channel)).collect();
    let names = Body::default().word(name.len() as u32).bytes(name);
    let names = names.zeros(32 - name.len());
    let everyone = address(Body::default(), wifi::EVERYONE);
    let body = part(tag::START_SEARCH, start)
        .bytes(&part(tag::NUMBERS, numbers(&all)).0)
        .bytes(&part(tag::FIXED_PARTS, names).0)
        .bytes(&part(tag::FIXED_PARTS, everyone).0)
        .bytes(&part(tag::BYTES, padded(elements)).0);
    Order {
        number: 0x3001,
        body: body.0,
    }
}

pub fn stop_search(number: u32) -> Order {
    const THIS_ONE: u32 = 0;
    let body = numbers(&[REQUESTER, number, THIS_ONE, OWN, CARD]);
    one(0x3002, tag::STOP_SEARCH, body)
}

/// Sends something that is not data, which is in the memory. The program also wants to see its start.
pub fn send(number: u32, place: u32, frame: &[u8]) -> Order {
    const SEEN: usize = 64;
    let seen = &frame[..frame.len().min(SEEN)];
    let body = numbers(&[
        OWN,
        number,
        0,
        place,
        0,
        frame.len() as u32,
        seen.len() as u32,
        0,
    ]);
    Order {
        number: 0x7008,
        body: part(tag::SEND, body)
            .bytes(&part(tag::BYTES, padded(seen)).0)
            .0,
    }
}

/// Reads what the program says.
pub fn read(number: u32, body: &[u8]) -> News {
    let news = parts(body).and_then(|parts| read_parts(number, &parts));
    news.unwrap_or(News::Broken)
}

/// Reads all the numbers that there are.
fn read_numbers(bytes: &[u8]) -> Vec<u32> {
    let words = bytes.as_chunks::<4>().0.iter();
    words.map(|&one| u32::from_le_bytes(one)).collect()
}

fn heard(about: &[u8], rest: &[u8]) -> Option<News> {
    /// Its sum is wrong, it could not be decrypted, its signature is wrong, or there was no key.
    const IS_BAD: u32 = 1 << 0 | 1 << 3 | 1 << 4 | 1 << 5;
    const FLOOR: i32 = -95;
    let [number, above, size, state] = [0, 4, 16, 20].map(|at| word(about, at));
    let frame = rest.get(..size? as usize)?;
    // Those of 6 GHz have their frequency apart.
    const FREQUENCY: usize = 64;
    let is_six = word(about, FREQUENCY).is_some_and(|one| one >= 5945);
    if state? & IS_BAD != 0 || is_six {
        return Some(News::Other);
    }
    let channel = channel_of(number?)?;
    let signal = FLOOR.saturating_add_unsigned(above?);
    Some(News::Heard(Heard {
        channel,
        signal: signal.clamp(-127, 0) as i8,
        frame: frame.into(),
    }))
}

/// The channel with that number, in the bands that are used.
pub fn channel_of(number: u32) -> Option<Channel> {
    const LAST_OF_TWO: u8 = 14;
    let number = u8::try_from(number).ok().filter(|&one| one != 0)?;
    let band = if number <= LAST_OF_TWO {
        Band::Two
    } else {
        Band::Five
    };
    Some(Channel { band, number })
}

fn mac(body: &[u8], at: usize) -> Option<Mac> {
    body.get(at..)?.first_chunk().copied()
}

/// What each radio can do, in the best of the ways in which they can work together.
fn radios(parts: &[(u16, &[u8])]) -> Option<[Option<Radio>; 2]> {
    /// The ways, from the best one: two radios at once in any of its forms, or only one.
    const BEST: [u32; 6] = [4, 1, 5, 3, 2, 0];
    const IN_TWO: u32 = 1 << 0;
    const IN_FIVE: u32 = 1 << 1;
    let mut lists = parts.iter().filter(|one| one.0 == tag::PARTS);
    let ways = self::parts(lists.next()?.1)?;
    let radios = self::parts(lists.next()?.1)?;
    let ways = ways.iter().filter(|one| one.0 == tag::WAY);
    let ways: Vec<u32> = ways.filter_map(|one| word(one.1, 0)).collect();
    let way = BEST.into_iter().find(|one| ways.contains(one))?;
    let mut found = [None; 2];
    for (_, radio) in radios.iter().filter(|one| one.0 == tag::RADIO) {
        if word(radio, 0)? != way {
            continue;
        }
        let bands = word(radio, 16)?;
        let of = |[antennas, faster, fastest]: [usize; 3]| {
            Some(Radio {
                antennas: word(radio, antennas)?.count_ones() as u8,
                faster: word(radio, faster)?,
                fastest: word(radio, fastest)?,
            })
        };
        if bands & IN_TWO != 0 {
            found[0] = Some(of([52, 28, 32])?);
        }
        if bands & IN_FIVE != 0 {
            found[1] = Some(of([84, 60, 64])?);
        }
    }
    Some(found)
}

/// The rules of 2.4 GHz and of 5 GHz. `None` if they do not make sense.
fn rules(about: &[u8], parts: &[(u16, &[u8])]) -> Option<Vec<Rule>> {
    /// More than this is not said by any country.
    const MOST: u32 = 64;
    const SIX: u16 = 5945;
    let [state, two, five] = [0, 48, 52].map(|at| word(about, at));
    if state? != 0 {
        return Some(Vec::new());
    }
    let count = two?.min(MOST) + five?.min(MOST);
    let list = parts.iter().find(|one| one.0 == tag::PARTS)?;
    let list = self::parts(list.1)?;
    let list = list
        .iter()
        .filter(|one| matches!(one.0, tag::RULE | tag::LONG_RULE));
    let mut all = Vec::new();
    for (_, one) in list.take(count as usize) {
        let [range, power, flags] = [0, 4, 8].map(|at| word(one, at));
        let (range, power) = (range?, power?);
        let rule = Rule {
            from: range as u16,
            to: (range >> 16) as u16,
            power: (power >> 16) as u8,
            flags: flags? as u16,
        };
        if rule.from < SIX {
            all.push(rule);
        }
    }
    Some(all)
}

fn read_parts(number: u32, parts: &[(u16, &[u8])]) -> Option<News> {
    let find = |tag: u16| {
        let found = parts.iter().find(|one| one.0 == tag);
        found.map(|one| one.1)
    };
    Some(match number {
        0x1 => {
            let own = find(tag::SERVICES)?;
            let [antennas, least, most] = [36, 52, 56].map(|at| word(own, at));
            News::Services(Services {
                first: read_numbers(find(tag::NUMBERS)?),
                antennas: antennas?.min(8) as u8,
                power: [least?, most?],
                ..Services::default()
            })
        }
        0x3 => {
            let mut all = read_numbers(find(tag::MORE_SERVICES)?.get(4..)?);
            const FIRST: usize = 4;
            all.resize(FIRST, 0);
            all.extend(find(tag::NUMBERS).into_iter().flat_map(read_numbers));
            News::MoreServices(all)
        }
        0x4009 => News::Radios(radios(parts)?),
        0x4022 => {
            let flags = find(tag::LAST_SERVICES).and_then(|body| word(body, 28));
            News::LastServices(flags.unwrap_or(0))
        }
        0x2 => {
            let body = find(tag::READY)?;
            word(body, 32)?;
            News::Ready(mac(body, 24)?)
        }
        0x3_A001 => News::Rules(rules(find(tag::RULES)?, parts)?),
        0x3_A003 => News::Rules(rules(find(tag::LONG_RULES)?, parts)?),
        0x3001 => {
            const FINISHED: u32 = 1 << 1;
            const REMOVED: u32 = 1 << 4;
            const NOT_STARTED: u32 = 1 << 6;
            let body = find(tag::SEARCH)?;
            let number = word(body, 16)?;
            match word(body, 0)? {
                FINISHED | REMOVED | NOT_STARTED => News::Searched(number),
                _ => News::Other,
            }
        }
        0x7001 => heard(find(tag::HEARD)?, find(tag::BYTES)?)?,
        0x7006 => News::Sent(word(find(tag::SENT)?, 0)?),
        0x5001 => News::Started(word(find(tag::STARTED)?, 12)? == 0),
        0x5002 => find(tag::STOPPED).map(|_| News::Stopped)?,
        0x5003 => News::Key(word(find(tag::HAS_KEY)?, 20)? == 0),
        0x6001 => find(tag::PUT_OUT).map(|_| News::PutOut)?,
        0x6006 => find(tag::ENTERED).map(|_| News::Entered)?,
        0x6007 => find(tag::PEER_DELETED).map(|_| News::PeerDeleted)?,
        _ => News::Other,
    })
}
