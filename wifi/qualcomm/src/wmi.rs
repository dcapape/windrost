//! The orders for the program of the chip, and what it says on its own. There are two ways of writing
//! them, that say almost the same.

use crate::country::Rules;
use crate::files::{Dialect, word};
use alloc::vec::Vec;
use wifi::station::{Key, KeyKind};
use wifi::{Band, Channel, Mac};
use wifi_card::network::{Body, Wait};
use wifi_card::wide::{Place, Width};

/// The only network interface that is used.
const OWN: u32 = 0;

/// What goes before each part in the first dialect, and what each one is.
mod tag {
    pub const NUMBERS: u16 = 0x10;
    pub const BYTES: u16 = 0x11;
    pub const PARTS: u16 = 0x12;
    pub const FIXED_PARTS: u16 = 0x13;

    pub const SERVICES: u16 = 0x20;
    pub const LIMITS: u16 = 0x21;
    pub const WANTED: u16 = 0x22;
    pub const READY: u16 = 0x23;
    pub const SEARCH: u16 = 0x24;
    pub const STARTED: u16 = 0x28;
    pub const HEARD: u16 = 0x2C;
    pub const SWITCH: u16 = 0xE7;

    pub const INIT: u16 = 0x4A;
    pub const RESOURCES: u16 = 0x4B;
    pub const LENT: u16 = 0x4C;
    pub const START_SEARCH: u16 = 0x4D;
    pub const STOP_SEARCH: u16 = 0x4E;
    pub const CHANNELS: u16 = 0x4F;
    pub const CHANNEL: u16 = 0x50;
    pub const RULES: u16 = 0x51;
    pub const SET_CARD: u16 = 0x52;
    pub const CREATE: u16 = 0x56;
    pub const DELETE: u16 = 0x57;
    pub const START: u16 = 0x58;
    pub const UP: u16 = 0x5C;
    pub const STOP: u16 = 0x5D;
    pub const DOWN: u16 = 0x5E;
    pub const SET_OWN: u16 = 0x5F;
    pub const KEY: u16 = 0x60;
    pub const CREATE_PEER: u16 = 0x61;
    pub const DELETE_PEER: u16 = 0x62;
    pub const SET_PEER: u16 = 0x64;
    pub const ENTER: u16 = 0x65;
    pub const FASTEST: u16 = 0x66;
    pub const SAVES: u16 = 0x6C;
    pub const SAVES_HOW: u16 = 0x6D;
    pub const KEEP_ALIVE: u16 = 0x7F;
    pub const KEEP_ALIVE_MORE: u16 = 0x80;
    pub const ECHO: u16 = 0x95;
    pub const WAITS: u16 = 0xC7;
}

/// An order: which one it is, in each dialect, and what it says.
#[derive(Clone, PartialEq, Debug)]
pub struct Order {
    pub number: u32,
    pub body: Vec<u8>,
}

/// Something of the whole card that can be set. Its numbers are those of each dialect, if it has it.
pub type Setting = (Option<u32>, Option<u32>);

pub mod card {
    use super::Setting;
    pub const SENDS_WITH: Setting = (Some(1), Some(1));
    pub const RECEIVES_WITH: Setting = (Some(2), Some(2));
    /// In units of half a dBm.
    pub const POWER_TWO: Setting = (Some(3), Some(3));
    pub const POWER_FIVE: Setting = (Some(4), Some(4));
    pub const CHANGES_WIDTH: Setting = (Some(0xA), Some(0xA));
    pub const PROTECTS_PRIORITIES: Setting = (Some(0x22), Some(0x1E));
    pub const ARP_PRIORITY: Setting = (Some(0x23), Some(0x1F));
    pub const AVOIDS_NOISE: Setting = (Some(0x25), Some(0x21));
    pub const SAVES_WHEN_IDLE: Setting = (Some(0x2C), None);
    pub const SWITCH_WORKS: Setting = (Some(0x2E), None);
    pub const BURSTS: Setting = (Some(0x30), Some(0x29));
    pub const SWITCH: Setting = (Some(0x31), None);
}

/// Something of the network interface.
pub mod own {
    use super::Setting;
    pub const ASKS_FIRST_FROM: Setting = (Some(1), Some(1));
    pub const SLOTS: Setting = (Some(7), Some(7));
    pub const PREAMBLE: Setting = (Some(8), Some(8));
    pub const PROTECTION: Setting = (Some(0x1A), Some(0x18));
    pub const ANTENNAS: Setting = (Some(0x22), Some(0x20));
    pub const ASKS_FIRST: Setting = (Some(0x2C), Some(0x2B));
    /// The first dialect has it in all its versions; the driver of Linux does not use it in the other.
    pub const FRAMES: Setting = (Some(0x30), None);
}

/// Something of the network where it is.
pub mod peer {
    pub const SAVES_ANTENNAS: u32 = 1;
    pub const IS_ALLOWED: u32 = 3;
    pub const NOTHING: u32 = 0xFF;
}

/// What the program says that it can do.
pub mod service {
    use super::Setting;
    pub const KEEPS_ALIVE: Setting = (Some(0x1D), None);
    pub const BURSTS: Setting = (Some(0x25), Some(0x11));
    /// It puts the frames in order before giving them.
    pub const PUTS_IN_ORDER: Setting = (Some(0x41), None);
    /// It says when it has deleted something.
    pub const SAYS_DELETED: Setting = (Some(0x5C), None);
}

/// Some of the memory that the program wants of the computer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wanted {
    pub number: u32,
    pub size: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lent {
    pub number: u32,
    pub address: u32,
    pub size: u32,
}

/// What the program says of itself and of the card before it starts to work.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Services {
    bits: Vec<u32>,
    pub antennas: u8,
    pub faster: u32,
    pub fastest: u32,
    pub phy: u32,
    pub rules: u32,
    /// From which frequency to which one, in each band.
    pub two: [u32; 2],
    pub five: [u32; 2],
    pub has_switch: bool,
    pub wanted: Vec<Wanted>,
}

impl Services {
    pub fn has(&self, dialect: Dialect, which: Setting) -> bool {
        // It only uses four bits of each number.
        let bit = dialect.of(which);
        bit.is_some_and(|bit| {
            let word = self.bits.get(bit as usize / 4);
            word.is_some_and(|word| word >> (bit % 4) & 1 != 0)
        })
    }
}

/// What the search is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Search {
    Started,
    Finished,
    Other,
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
    Services(Services),
    Ready(Mac),
    Search {
        number: u32,
        state: Search,
    },
    Heard(Heard),
    /// It is already in the channel, or it cannot be.
    Started(bool),
    Stopped,
    PeerDeleted,
    Echo,
    /// The switch of the computer that turns the radio off.
    Switch {
        is_on: bool,
    },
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
    pub const TWICE: u32 = 1 << 15;
    pub const CORRECTION: u32 = 1 << 16;
    pub const IS_FASTEST: u32 = 1 << 25;
    pub const EIGHTY: u32 = 1 << 26;
    /// What is not data is encrypted, in each dialect.
    pub const PROTECTS_ORDERS: u32 = 1 << 27;
    pub const PLAIN_PROTECTS_ORDERS: u32 = 1 << 28;
}

/// The number of a way of using a channel.
pub fn mode(place: Place, is_faster: bool, is_fastest: bool) -> u32 {
    let is_two = place.channel.band == Band::Two;
    match (place.width, is_fastest, is_faster) {
        (Width::Eighty, true, _) => 10,
        (Width::Forty, true, _) => 9,
        (Width::Twenty, true, _) if !is_two => 8,
        (Width::Forty | Width::Eighty, false, true) => 6,
        (_, _, true) if is_two => 5,
        (_, _, true) => 4,
        _ if is_two => 1,
        _ => 0,
    }
}

/// The most that may be sent with, in dBm: no country allows less in what is used.
pub const POWER: u32 = 20;

/// What a channel allows.
mod allows {
    /// It can be joined with the next one.
    pub const NEXT: u32 = 1 << 6;
    /// Only listening, until somebody is heard.
    pub const LISTENING: u32 = 1 << 7;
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
fn channel(place: Place, mode: u32, allowed: u32) -> Body {
    const HALVES: u32 = POWER * 2;
    let center = Channel {
        number: place.center(),
        ..place.channel
    };
    Body::default()
        .word(frequency(place.channel))
        .word(frequency(center))
        .word(0)
        .word(mode | allowed)
        // The least, the most and the most of the country, which is the same.
        .word(HALVES << 8 | HALVES << 16)
        .word(HALVES << 8)
}

fn address(body: Body, mac: Mac) -> Body {
    body.bytes(&mac).zeros(2)
}

fn padded(bytes: &[u8]) -> Body {
    Body::new(bytes).zeros(bytes.len().next_multiple_of(4) - bytes.len())
}

/// A part of the first dialect.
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

/// The parts of something in the first dialect. `None` if one of them is cut.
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

/// How many of each thing there can be at most. It is more than what is used, but it is with what these
/// programs have been tried.
const STATIONS: u32 = 33;
const NETWORKS: u32 = 4;
const PLAIN_STATIONS: u32 = 144;
const PLAIN_NETWORKS: u32 = 16;

impl Dialect {
    fn of(self, setting: Setting) -> Option<u32> {
        match self {
            Self::Tagged => setting.0,
            Self::Plain => setting.1,
        }
    }

    /// An order that is a single part in the first dialect and says the same in the other one.
    fn one(self, numbers: (u32, u32), tag: u16, body: Body) -> Order {
        match self {
            Self::Tagged => Order {
                number: numbers.0,
                body: part(tag, body).0,
            },
            Self::Plain => Order {
                number: numbers.1,
                body: body.0,
            },
        }
    }

    /// Starts the program, with the memory that it wants.
    pub fn init(self, lent: &[Lent], puts_in_order: bool) -> Order {
        const NATIVE: u32 = 1;
        const HIGH: u32 = 100;
        const LOW: u32 = 40;
        match self {
            Self::Tagged => {
                const VERSION: [u32; 6] = [0x0100_0000, 53, 0x5F41_4351, 0x4C4D, 0, 0];
                const SAYS_SENT_TOGETHER: u32 = 1 << 9;
                let offloaded = if puts_in_order { NETWORKS } else { 0 };
                let resources = [
                    NETWORKS,
                    STATIONS,
                    offloaded,
                    offloaded,
                    2,
                    STATIONS * 2,
                    0x10,
                    7,
                    7,
                    HIGH,
                    HIGH,
                    HIGH,
                    LOW,
                    NATIVE,
                    4,
                    NETWORKS,
                    NETWORKS,
                    8,
                    0,
                    0,
                    0,
                    0x400,
                    0x20,
                    0,
                    0,
                    0,
                    0,
                    2,
                    1024 + 32,
                    2,
                    1,
                    0x20,
                    2,
                    5,
                    22,
                    6,
                    0,
                    1,
                    1,
                    0,
                    0,
                    0,
                    0,
                    SAYS_SENT_TOGETHER,
                ];
                let start = numbers(&VERSION).word(lent.len() as u32);
                let chunks = lent.iter().fold(Body::default(), |body, one| {
                    let chunk = numbers(&[one.number, one.address, one.size, 0]);
                    body.bytes(&part(tag::LENT, chunk).0)
                });
                let body = part(tag::INIT, start)
                    .bytes(&part(tag::RESOURCES, numbers(&resources)).0)
                    .bytes(&part(tag::PARTS, chunks).0);
                Order {
                    number: 0x1,
                    body: body.0,
                }
            }
            Self::Plain => {
                const TOGETHER: u32 = 1;
                let resources = [
                    PLAIN_NETWORKS,
                    PLAIN_STATIONS,
                    0,
                    256,
                    16,
                    7,
                    7,
                    HIGH,
                    HIGH,
                    HIGH,
                    LOW,
                    NATIVE,
                    4,
                    2,
                    2,
                    8,
                    0,
                    0,
                    0,
                    1024,
                    32,
                    1,
                    0,
                    1,
                    0,
                    1024 + 400,
                    0,
                    // From here on it is of version 10.2.
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    TOGETHER,
                    lent.len() as u32,
                ];
                let body = lent.iter().fold(numbers(&resources), |body, one| {
                    body.word(one.number).word(one.address).word(one.size)
                });
                Order {
                    number: 0xA000,
                    body: body.0,
                }
            }
        }
    }

    /// Only the second dialect has to be told the address of the card, which it has said before.
    pub fn own_address(self, mac: Mac) -> Option<Order> {
        (self == Self::Plain).then(|| Order {
            number: 0x900C,
            body: address(Body::default(), mac).0,
        })
    }

    pub fn set_card(self, setting: Setting, value: u32) -> Option<Order> {
        let number = self.of(setting)?;
        let body = match self {
            Self::Tagged => numbers(&[0, number, value]),
            Self::Plain => numbers(&[number, value]),
        };
        Some(self.one((0x4003, 0x9006), tag::SET_CARD, body))
    }

    pub fn set_own(self, setting: Setting, value: u32) -> Option<Order> {
        let body = numbers(&[OWN, self.of(setting)?, value]);
        Some(self.one((0x5008, 0x9019), tag::SET_OWN, body))
    }

    pub fn set_peer(self, mac: Mac, setting: u32, value: u32) -> Order {
        let body = address(numbers(&[OWN]), mac).word(setting).word(value);
        self.one((0x6004, 0x901F), tag::SET_PEER, body)
    }

    /// The rules of the country for which the card was made.
    pub fn rules(self, rules: Rules) -> Order {
        let number = rules.number.into();
        let limits = [rules.two, rules.five].map(u32::from);
        let body = numbers(&[number, number, number]).bytes(&numbers(&limits).0);
        let body = match self {
            Self::Tagged => Body::default().word(0).bytes(&body.0),
            // It does not look for radars.
            Self::Plain => body.word(0),
        };
        self.one((0x4001, 0x9004), tag::RULES, body)
    }

    /// Where it may be, and where it cannot speak before having heard somebody.
    pub fn channels(self, all: impl Iterator<Item = Channel> + Clone) -> Order {
        let count = all.clone().count() as u32;
        let list = all.fold(Body::default(), |body, one| {
            let place = Place::narrow(one);
            let wide = Place {
                width: Width::Forty,
                ..place
            };
            let mut allowed = allows::FASTER | allows::FASTEST;
            if wide.is_other_above() == Some(true) {
                allowed |= allows::NEXT;
            }
            if !one.is_free() {
                allowed |= allows::LISTENING;
            }
            let one = channel(place, mode(place, false, false), allowed);
            let one = match self {
                Self::Tagged => part(tag::CHANNEL, one),
                Self::Plain => one,
            };
            body.bytes(&one.0)
        });
        match self {
            Self::Tagged => Order {
                number: 0x3003,
                body: part(tag::CHANNELS, numbers(&[count]))
                    .bytes(&part(tag::PARTS, list).0)
                    .0,
            },
            Self::Plain => Order {
                number: 0x9002,
                body: numbers(&[count]).bytes(&list.0).0,
            },
        }
    }

    pub fn create(self, mac: Mac) -> Order {
        const STATION: u32 = 2;
        let body = address(numbers(&[OWN, STATION, 0]), mac);
        self.one((0x5001, 0x9010), tag::CREATE, body)
    }

    /// It does not have to say on its own that it is still there.
    pub fn keep_quiet(self) -> Option<Order> {
        const EMPTY_FRAME: u32 = 1;
        const NEVER: u32 = 0;
        const REST: usize = 4 + 4 + 8;
        let body = part(tag::KEEP_ALIVE, numbers(&[OWN, 1, EMPTY_FRAME, NEVER]));
        let more = part(tag::KEEP_ALIVE_MORE, Body::default().zeros(REST));
        (self == Self::Tagged).then(|| Order {
            number: 0x1_C005,
            body: body.bytes(&more.0).0,
        })
    }

    pub fn save_power(self, saves: bool) -> Order {
        let body = numbers(&[OWN, saves.into()]);
        self.one((0x9001, 0x9030), tag::SAVES, body)
    }

    pub fn save_power_how(self, which: u32, value: u32) -> Order {
        let body = numbers(&[OWN, which, value]);
        self.one((0x9002, 0x9031), tag::SAVES_HOW, body)
    }

    /// Goes to a channel. `is_again` if it already was in another one.
    pub fn start(self, place: Place, is_faster: bool, how: Start) -> Order {
        const NAME: usize = 36;
        // The computer has just heard the network there.
        let where_to = channel(place, mode(place, is_faster, how.is_fastest), 0);
        let start = numbers(&[OWN, 0, how.interval.into(), how.every.into(), 0]);
        let start = start.zeros(NAME).zeros(4 * 4);
        match self {
            Self::Tagged => Order {
                number: if how.is_again { 0x5004 } else { 0x5003 },
                body: part(tag::START, start)
                    .bytes(&part(tag::CHANNEL, where_to).0)
                    .bytes(&part(tag::PARTS, Body::default()).0)
                    .0,
            },
            Self::Plain => Order {
                number: if how.is_again { 0x9013 } else { 0x9012 },
                body: where_to.bytes(&start.0).zeros(2 * 16).0,
            },
        }
    }

    pub fn up(self, number: u16, mac: Mac) -> Order {
        let body = address(numbers(&[OWN, number.into()]), mac);
        self.one((0x5005, 0x9014), tag::UP, body)
    }

    pub fn down(self) -> Order {
        self.one((0x5007, 0x9016), tag::DOWN, numbers(&[OWN]))
    }

    pub fn stop(self) -> Order {
        self.one((0x5006, 0x9015), tag::STOP, numbers(&[OWN]))
    }

    pub fn create_peer(self, mac: Mac) -> Order {
        const USUAL: u32 = 0;
        let body = address(numbers(&[OWN]), mac).word(USUAL);
        self.one((0x6001, 0x901C), tag::CREATE_PEER, body)
    }

    pub fn delete_peer(self, mac: Mac) -> Order {
        let body = address(numbers(&[OWN]), mac);
        self.one((0x6002, 0x901D), tag::DELETE_PEER, body)
    }

    pub fn enter(self, peer: &Peer) -> Order {
        const LISTENS: u32 = 1;
        const IS_NEW: u32 = 1;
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
            ])
            .0,
        );
        let last = [peer.antennas.into(), peer.fastest, peer.mode];
        let fastest = [
            0,
            peer.fastest_receives.into(),
            0,
            peer.fastest_sends.into(),
        ];
        let (speeds, faster) = (&peer.speeds, &peer.faster_speeds);
        match self {
            Self::Tagged => {
                let counts = [0, 0, speeds.len() as u32, faster.len() as u32];
                let start = start.bytes(&numbers(&last).0).bytes(&numbers(&counts).0);
                let body = part(tag::ENTER, start)
                    .bytes(&part(tag::BYTES, padded(speeds)).0)
                    .bytes(&part(tag::BYTES, padded(faster)).0)
                    .bytes(&part(tag::FASTEST, numbers(&fastest)).0);
                Order {
                    number: 0x6005,
                    body: body.0,
                }
            }
            Self::Plain => {
                const ROOM: usize = 132;
                /// Up to any speed, and with any number of antennas.
                const ANY: u32 = 0xFF;
                let list = |body: Body, some: &[u8]| {
                    let body = body.word(some.len() as u32).bytes(some);
                    body.zeros(ROOM - some.len())
                };
                let body = list(list(start, speeds), faster);
                let body = body.bytes(&numbers(&last).0).bytes(&numbers(&fastest).0);
                Order {
                    number: 0x9020,
                    body: body.word(ANY).0,
                }
            }
        }
    }

    /// How long each kind of traffic waits: the usual one, that of the background, video and voice.
    pub fn waits(self, waits: [Wait; 4]) -> Order {
        const UNIT: u32 = 32;
        let mut body = Body::default();
        if self == Self::Tagged {
            body = body.word(OWN);
        }
        for wait in waits {
            if self == Self::Tagged {
                body = body.word(0);
            }
            let [least, longest, most] = [wait.least, wait.longest, wait.most].map(u32::from);
            body = body.bytes(&numbers(&[least, longest, wait.slots.into(), most * UNIT, 0, 0]).0);
        }
        self.one((0x500D, 0x9009), tag::WAITS, body)
    }

    /// `None` if it is not for the chip.
    pub fn key(self, mac: Mac, key: &Key) -> Option<Order> {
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
        let body = body.bytes(&numbers(&[data.len() as u32, signature, signature]).0);
        Some(match self {
            Self::Tagged => Order {
                number: 0x5009,
                body: part(tag::KEY, body)
                    .bytes(&part(tag::BYTES, Body(data)).0)
                    .0,
            },
            Self::Plain => Order {
                number: 0x901A,
                body: body.bytes(&data).0,
            },
        })
    }

    pub fn search(
        self,
        number: u32,
        name: &[u8],
        channels: impl Iterator<Item = Channel>,
        elements: &[u8],
    ) -> Order {
        const LOW: u32 = 1;
        /// It says when it starts, when it finishes and when it changes channels.
        const SAYS: u32 = 1 | 2 | 4 | 8 | 0x10 | 0x100;
        const ACTIVE: u32 = 50;
        const PASSIVE: u32 = 150;
        /// How long it is in its network between two channels.
        const REST: [u32; 2] = [50, 500];
        /// Less than the time that is waited for it.
        const WHOLE: u32 = 14_000;
        const BEFORE_ASKING: u32 = 5;
        const SAYS_CHANNELS: u32 = 1 << 4;
        /// In the first dialect this is that what others ask is not given, and in the other, that it is.
        const ASKED: u32 = 1 << 5;
        let how = match self {
            Self::Tagged => SAYS_CHANNELS | ASKED,
            Self::Plain => SAYS_CHANNELS,
        };
        let common = numbers(&[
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
            WHOLE,
            BEFORE_ASKING,
            how,
        ]);
        let frequencies: Vec<u32> = channels.map(frequency).collect();
        let count = frequencies.len() as u32;
        let frequencies = numbers(&frequencies);
        let names = Body::default().word(name.len() as u32).bytes(name);
        let names = names.zeros(32 - name.len());
        let everyone = address(Body::default(), wifi::EVERYONE);
        let size = elements.len() as u32;
        match self {
            Self::Tagged => {
                const PROBES: u32 = 3;
                let start = common.bytes(&numbers(&[0, count, 1, 1, size, PROBES]).0);
                let body = part(tag::START_SEARCH, start.zeros(8 + 8))
                    .bytes(&part(tag::NUMBERS, frequencies).0)
                    .bytes(&part(tag::FIXED_PARTS, names).0)
                    .bytes(&part(tag::FIXED_PARTS, everyone).0)
                    .bytes(&part(tag::BYTES, padded(elements)).0);
                Order {
                    number: 0x3001,
                    body: body.0,
                }
            }
            Self::Plain => {
                let body = common
                    .word(1)
                    .word(count)
                    .bytes(&frequencies.0)
                    .word(2)
                    .word(1)
                    .bytes(&names.0)
                    .word(3)
                    .word(1)
                    .bytes(&everyone.0)
                    .word(4)
                    .word(size)
                    .bytes(&padded(elements).0);
                Order {
                    number: 0x9000,
                    body: body.0,
                }
            }
        }
    }

    pub fn stop_search(self, number: u32) -> Order {
        const THIS_ONE: u32 = 0;
        let body = numbers(&[REQUESTER, number, THIS_ONE, OWN]);
        self.one((0x3002, 0x9001), tag::STOP_SEARCH, body)
    }

    /// It answers when it has done everything that it was told before.
    pub fn echo(self) -> Order {
        const ANY: u32 = 0x0BA1_1ECC;
        self.one((0x1_D001, 0x9003), tag::ECHO, numbers(&[ANY]))
    }

    pub fn delete(self) -> Order {
        self.one((0x5002, 0x9011), tag::DELETE, numbers(&[OWN]))
    }

    /// Reads what the program says. `is_long` if there is more before the frames.
    pub fn read(self, number: u32, body: &[u8], is_long: bool) -> News {
        let news = match self {
            Self::Tagged => match parts(body) {
                Some(parts) => read_tagged(number, &parts),
                None => None,
            },
            Self::Plain => read_plain(number, body, is_long),
        };
        news.unwrap_or(News::Broken)
    }
}

/// How the searches of this computer are told from those that the program could do on its own.
const REQUESTER: u32 = 0xA001;
pub const SEARCHES: u32 = 0xA000;

#[derive(Clone, Copy)]
pub struct Start {
    pub interval: u16,
    pub every: u8,
    pub is_fastest: bool,
    pub is_again: bool,
}

/// Reads all the numbers that there are.
fn read_numbers(bytes: &[u8]) -> Vec<u32> {
    let words = bytes.as_chunks::<4>().0.iter();
    words.map(|&one| u32::from_le_bytes(one)).collect()
}

fn wanted(four: &[u32], [networks, stations]: [u32; 2]) -> Option<Wanted> {
    const IS_BY_NETWORK: u32 = 1 << 0;
    const IS_BY_STATION: u32 = 0b11 << 1;
    let &[number, size, by, count] = four.first_chunk()?;
    let count = if by & IS_BY_STATION != 0 {
        stations + 1
    } else if by & IS_BY_NETWORK != 0 {
        networks + 1
    } else {
        count
    };
    let size = (size as usize).checked_next_multiple_of(4)?;
    let size = size.checked_mul(count as usize)?;
    Some(Wanted { number, size })
}

fn search(body: &[u8]) -> Option<News> {
    const STARTED: u32 = 1 << 0;
    const FINISHED: u32 = 1 << 1;
    const NOT_STARTED: u32 = 1 << 6;
    let state = match word(body, 0)? {
        STARTED => Search::Started,
        FINISHED | NOT_STARTED => Search::Finished,
        _ => Search::Other,
    };
    let number = word(body, 16)?;
    Some(News::Search { number, state })
}

fn heard(about: &[u8], rest: &[u8]) -> Option<News> {
    /// Its sum is wrong, it could not be decrypted, its signature is wrong, or there was no key.
    const IS_BAD: u32 = 1 << 0 | 1 << 3 | 1 << 4 | 1 << 5;
    const FLOOR: i32 = -95;
    const LAST_OF_TWO: u32 = 14;
    let [number, above, size, state] = [0, 4, 16, 20].map(|at| word(about, at));
    let frame = rest.get(..size? as usize)?;
    if state? & IS_BAD != 0 {
        return Some(News::Other);
    }
    let number = number?;
    let band = if number <= LAST_OF_TWO {
        Band::Two
    } else {
        Band::Five
    };
    let signal = FLOOR.saturating_add_unsigned(above?);
    Some(News::Heard(Heard {
        channel: Channel {
            band,
            number: u8::try_from(number).ok()?,
        },
        signal: signal.clamp(-127, 0) as i8,
        frame: frame.into(),
    }))
}

fn mac(body: &[u8], at: usize) -> Option<Mac> {
    body.get(at..)?.first_chunk().copied()
}

/// The numbers with which the first dialect says the bands and the rules.
fn limits(services: &mut Services, limits: &[u32]) -> Option<()> {
    let &[rules, _, _, _, _, two, last_two, five, last_five] = limits.first_chunk()?;
    services.rules = rules;
    (services.two, services.five) = ([two, last_two], [five, last_five]);
    Some(())
}

/// More than this is not asked by anyone.
const MOST_WANTED: usize = 16;

fn read_tagged(number: u32, parts: &[(u16, &[u8])]) -> Option<News> {
    let all = |tag: u16| {
        let found = parts.iter().filter(move |one| one.0 == tag);
        found.map(|one| one.1)
    };
    let find = |tag: u16| all(tag).next();
    Some(match number {
        0x1 => {
            const VERSION: [(usize, u32); 5] = [
                (1, 0x0100_0000),
                (3, 0x5F41_4351),
                (4, 0x4C4D),
                (5, 0),
                (6, 0),
            ];
            const HAS_SWITCH: u32 = 1 << 1;
            let own = read_numbers(find(tag::SERVICES)?);
            if own.len() < 18 || VERSION.iter().any(|&(at, value)| own[at] != value) {
                return None;
            }
            let mut services = Services {
                bits: read_numbers(find(tag::NUMBERS)?),
                antennas: own[9].min(8) as u8,
                faster: own[10],
                fastest: own[11],
                phy: own[7],
                has_switch: own[15] & HAS_SWITCH != 0,
                ..Services::default()
            };
            limits(&mut services, &read_numbers(find(tag::LIMITS)?))?;
            let some = self::parts(find(tag::PARTS)?)?;
            let some = some.iter().filter(|one| one.0 == tag::WANTED);
            for (_, one) in some.take(MOST_WANTED + 1) {
                let one = wanted(&read_numbers(one), [NETWORKS, STATIONS])?;
                services.wanted.push(one);
            }
            if services.wanted.len() > MOST_WANTED {
                return None;
            }
            News::Services(services)
        }
        0x2 => {
            let body = find(tag::READY)?;
            word(body, 32)?;
            News::Ready(mac(body, 24)?)
        }
        0x3001 => search(find(tag::SEARCH)?)?,
        0x7001 => heard(find(tag::HEARD)?, find(tag::BYTES)?)?,
        0x5001 => News::Started(word(find(tag::STARTED)?, 12)? == 0),
        0x5002 => News::Stopped,
        0x6007 => News::PeerDeleted,
        0x1_D001 => News::Echo,
        0x1_E004 => {
            const IS_OFF: u32 = 1;
            let state = word(find(tag::SWITCH)?, 8)?;
            News::Switch {
                is_on: state != IS_OFF,
            }
        }
        _ => News::Other,
    })
}

fn read_plain(number: u32, body: &[u8], is_long: bool) -> Option<News> {
    Some(match number {
        0x8000 => {
            const BITS: usize = 16;
            const REST: usize = 4 + BITS;
            const WANTED: usize = REST + 6 + 9 + 3;
            let own = read_numbers(body);
            if own.len() < WANTED {
                return None;
            }
            let mut services = Services {
                bits: own[4..REST].into(),
                antennas: own[REST].min(8) as u8,
                faster: own[REST + 1],
                fastest: own[REST + 2],
                phy: own[2],
                ..Services::default()
            };
            limits(&mut services, &own[REST + 6..])?;
            let count = own[WANTED - 1] as usize;
            let some = own[WANTED..].get(..count.checked_mul(4)?)?;
            if count > MOST_WANTED {
                return None;
            }
            for one in some.chunks(4) {
                let one = wanted(one, [PLAIN_NETWORKS, PLAIN_STATIONS])?;
                services.wanted.push(one);
            }
            News::Services(services)
        }
        0x8001 => {
            word(body, 16)?;
            News::Ready(mac(body, 8)?)
        }
        0x9000 => search(body)?,
        0x900B => {
            let start = if is_long { 40 } else { 24 };
            heard(body.get(..24)?, body.get(start..)?)?
        }
        0x9004 => News::Started(word(body, 12)? == 0),
        0x9007 => News::Stopped,
        0x9001 => News::Echo,
        _ => News::Other,
    })
}
