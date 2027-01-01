//! What is written in each order.

use crate::air::Beat;
use crate::card::Line;
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, kind};
use wifi::station::{Key, KeyKind, Network, rates};
use wifi::{Band, Channel, Mac};
use wifi_card::network::{Body, Faster, ability, every, speeds, waits};
use wifi_card::wide::{self, Place, Used, Width};

/// Each order, with its group and its number. The programs of the new family that are used have
/// different ones for the queue and for the keys, if they are not the newest ones.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Order(pub u8, pub u8);

impl Order {
    pub const PLACE: Self = Self(1, 0x08);
    pub const SEARCHES: Self = Self(1, 0x0C);
    pub const SEARCH: Self = Self(1, 0x0D);
    pub const STOP_SEARCH: Self = Self(1, 0x0E);
    pub const NEW_KEY: Self = Self(1, 0x17);
    pub const PEER: Self = Self(1, 0x18);
    pub const FORGET_PEER: Self = Self(1, 0x19);
    pub const NEW_QUEUE: Self = Self(1, 0x1D);
    pub const EMPTY: Self = Self(1, 0x1E);
    pub const NEW_MANAGEMENT_KEY: Self = Self(1, 0x1F);
    pub const NETWORK: Self = Self(1, 0x28);
    pub const TOGETHER: Self = Self(1, 0x2B);
    pub const RADIO: Self = Self(1, 0x6A);
    pub const POWER: Self = Self(1, 0x77);
    pub const ANTENNAS: Self = Self(1, 0x98);
    pub const BLUETOOTH: Self = Self(1, 0x9B);
    pub const NETWORK_POWER: Self = Self(1, 0xA9);
    pub const COUNTRY: Self = Self(1, 0xC8);
    pub const GROUPS: Self = Self(1, 0xD0);
    pub const KEPT: Self = Self(1, 0xD1);
    pub const BEACONS: Self = Self(1, 0xD2);
    pub const LATENCY: Self = Self(1, 0xEE);
    pub const CHIP: Self = Self(2, 0x01);
    pub const BEGIN: Self = Self(2, 0x03);
    pub const STAY: Self = Self(3, 0x05);
    /// Those that tell the newest programs of a network.
    pub const OWN: Self = Self(3, 0x08);
    pub const JOIN: Self = Self(3, 0x09);
    pub const POINT: Self = Self(3, 0x0A);
    pub const FORGET_POINT: Self = Self(3, 0x0C);
    pub const HEAT: Self = Self(4, 0x04);
    pub const RECEPTION: Self = Self(5, 0x08);
    pub const SPEEDS: Self = Self(5, 0x0F);
    pub const ROW: Self = Self(5, 0x16);
    pub const QUEUE: Self = Self(5, 0x17);
    pub const KEY: Self = Self(5, 0x18);
    pub const READ_ALL: Self = Self(0xC, 0x00);
    pub const FIND_OUT: Self = Self(0xC, 0x02);
}

/// What it says without being asked.
pub mod news {
    pub const LOADED: (u8, u8) = (1, 0x01);
    pub const READY: (u8, u8) = (1, 0x04);
    pub const SEARCHED: (u8, u8) = (1, 0x0F);
    pub const FRAME: (u8, u8) = (1, 0xC1);
    pub const STAYS: (u8, u8) = (3, 0xFB);
    /// It no longer waits for what its radio is told.
    pub const RADIO_READY: (u8, u8) = (0xC, 0xFE);
}

/// What is done with something that it keeps.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do {
    Add = 1,
    Change = 2,
    Remove = 3,
}

/// Which one of each thing: there is only one network, and there it only speaks to its access point.
pub const ONLY: u32 = 0;
pub const NONE: u32 = !0;
/// The same one, where they are said as bits.
const ONLY_ONE: u32 = 1 << ONLY;

/// Where a network is, and which half of the card takes care of it.
pub fn place(place: Place, half: u32, action: Do) -> Vec<u8> {
    const IS_ABOVE: u8 = 4;
    let channel = place.channel;
    let band = u8::from(channel.band == Band::Two);
    // How far its channel is from the middle, in pieces of 20 MHz.
    let (own, middle) = (channel.number, place.center());
    let far = own.abs_diff(middle).saturating_sub(2) / 4;
    let far = far | if own > middle { IS_ABOVE } else { 0 };
    let body = Body::default().word(ONLY).word(action as u32);
    let body = body
        .word(channel.number.into())
        .bytes(&[band, place.width as u8, far, 0]);
    body.word(half).zeros(4 * 3).0
}

/// With which antennas it listens, and with how many of them.
pub fn reception(antennas: u32, count: u32) -> Vec<u8> {
    let how = antennas << 1 | count << 10 | count << 12;
    Body::default().word(ONLY).word(how).zeros(4 * 6).0
}

/// The network is in that channel, which that half of the card takes care of.
pub fn together(half: u32, action: Do) -> Vec<u8> {
    let body = Body::default().word(ONLY).word(action as u32);
    let body = body.word(ONLY).word(NONE).word(NONE);
    body.word(ONLY).word(half).0
}

/// What is known of the network when it has accepted.
#[derive(Clone, Copy)]
pub struct Entered<'a> {
    pub number: u16,
    pub beat: Beat,
    /// What it has answered.
    pub elements: &'a [u8],
}

/// Which speeds the answers may go with: those that everyone has to have, and those below them that
/// the standard wants.
pub fn answers(network: &Network) -> [u32; 2] {
    /// 1, 2, 5.5 and 11 Mb/s are the first four; and of the others, 6, 12 and 24.
    const OLD: u32 = 4;
    const ALWAYS: [u32; 3] = [0, 2, 4];
    let needed = u32::from(speeds(network).needed);
    let (old, new) = match network.channel.band {
        Band::Two => (needed & 0xF, needed >> OLD),
        Band::Five | Band::Six => (0, needed),
    };
    let least = |bits: u32| if bits == 0 { 0 } else { bits.trailing_zeros() };
    let below = |bits: u32| (0..OLD).filter(move |&at| at < least(bits));
    let old = below(old).fold(old | 1, |all, at| all | 1 << at);
    let lower = ALWAYS.into_iter().filter(|&at| at < least(new));
    [old, lower.fold(new | 1, |all, at| all | 1 << at)]
}

/// Which queue inside the chip each traffic goes through: that of the usual one, that of the background,
/// that of video and that of voice.
pub const QUEUES: [usize; 4] = [2, 1, 3, 4];

/// Where the network says how long each traffic waits: in what it has answered, or in its beacons.
pub fn said_priorities<'a>(network: &'a Network, answered: &'a [u8]) -> &'a [u8] {
    let says = |one: &[u8]| element::find(one, piece::VENDOR).is_some();
    let said = [answered, &network.elements];
    said.into_iter().find(|one| says(one)).unwrap_or(&[])
}

pub fn network(
    network: &Network,
    own: Mac,
    action: Do,
    has_priorities: bool,
    is_faster: bool,
    entered: Option<Entered>,
    is_old: bool,
) -> Vec<u8> {
    const IS_GUEST: u32 = 5;
    /// What the network says that it can do.
    const SHORT_START: u16 = 1 << 5;
    const SHORT_SLOT: u16 = 1 << 10;
    const HAS_SHORT_START: u32 = 1 << 5;
    const HAS_SHORT_SLOT: u32 = 1 << 4;
    const TAKES_GROUPS: u32 = 1 << 2;
    const TAKES_BEACONS: u32 = 1 << 6;
    const HAS_PRIORITIES: u32 = 1 << 0;
    const IS_FASTER: u32 = 1 << 1;
    /// In the older ones, all of them are one before.
    const OLD_QUEUES: [usize; 4] = [1, 0, 2, 3];
    const NETWORK: usize = 148;
    let start = Body::default().word(ONLY).word(action as u32);
    if action == Do::Remove {
        return start.zeros(NETWORK - 8).0;
    }
    let is_two = network.channel.band == Band::Two;
    let has = |ability: u16| network.abilities & ability != 0;
    let flag = |is_it: bool, flag: u32| if is_it { flag } else { 0 };
    let body = start.word(IS_GUEST).word(0);
    let body = body.bytes(&own).zeros(2).bytes(&network.mac).zeros(2);
    let [old, new] = answers(network);
    let body = body.word(old).word(new);
    const FROM_OLD: u32 = 1 << 3;
    const WHEN_FASTER: u32 = 0b11 << 23;
    let [from_old, when_faster] = protection(&network.elements, is_faster);
    let body = body.word(flag(from_old, FROM_OLD) | flag(when_faster, WHEN_FASTER));
    let body = body.word(flag(is_two && has(SHORT_START), HAS_SHORT_START));
    let body = body.word(flag(!is_two || has(SHORT_SLOT), HAS_SHORT_SLOT));
    let body = body.word(TAKES_GROUPS | flag(entered.is_none(), TAKES_BEACONS));
    let how = flag(has_priorities, HAS_PRIORITIES) | flag(is_faster, IS_FASTER);
    let mut body = body.word(how);

    let answered = entered.map_or(&[][..], |one| one.elements);
    let said = said_priorities(network, answered);
    let mut all = [const { [0; 8] }; 5];
    let queues = if is_old { OLD_QUEUES } else { QUEUES };
    for (queue, wait) in queues.into_iter().zip(waits(said, has_priorities)) {
        let one = Body::default().half(wait.least).half(wait.longest);
        let one = one.bytes(&[wait.slots, 1 << queue]);
        let one = one.half(wait.most.saturating_mul(32));
        all[queue].copy_from_slice(&one.0);
    }
    for one in all {
        body = body.bytes(&one);
    }

    const UNIT: u32 = 1024;
    const LISTENS_EVERY: u32 = 10;
    let (interval, every) = (u32::from(network.interval), u32::from(every(network)));
    let beat = entered.map_or(Beat::default(), |one| one.beat);
    // Anyone can write a beacon, with any numbers. These go around, like the clocks.
    let left = (u32::from(beat.left) * interval).wrapping_mul(UNIT);
    let body = body.word(entered.is_some().into());
    let next = if beat.at == 0 { 0 } else { left };
    let time = beat.time.wrapping_add(next.into());
    let body = body.word(beat.at.wrapping_add(next));
    let body = body.bytes(&time.to_le_bytes());
    // The older ones also want how much one between them is.
    let inverse = |of: u32| match is_old {
        true => u32::MAX.checked_div(of).unwrap_or(0),
        false => 0,
    };
    let body = body.word(interval).word(inverse(interval));
    let body = body.word(interval * every);
    let body = body.word(inverse(interval * every));
    let number = entered.map_or(0, |one| one.number & 0x3FFF);
    let body = body.word(LISTENS_EVERY).word(number.into());
    let size = NETWORK - body.0.len() - 4;
    body.word(beat.at).zeros(size).0
}

/// Whether those that only understand the old have to be told before something is sent: those from before
/// 802.11g, and those from before 802.11n.
pub fn protection(elements: &[u8], is_faster: bool) -> [bool; 2] {
    const OLD_ONES: u8 = 42;
    const PROTECT: u8 = 1 << 1;
    /// Who is there: only those that have the new, others nearby, or also old ones in the network.
    const WHO: u8 = 0b11;
    let byte = |kind, at: usize| element::find(elements, kind)?.body.get(at).copied();
    let from_old = byte(OLD_ONES, 0).is_some_and(|one| one & PROTECT != 0);
    let who = byte(piece::HT_OPERATION, 2);
    let when_faster = is_faster && who.is_some_and(|one| [1, 3].contains(&(one & WHO)));
    [from_old, when_faster]
}

/// The access point: when it is met, and when it has already accepted.
pub fn peer(mac: Option<Mac>, used: &Used) -> Vec<u8> {
    const WIDTH: u32 = 0b11 << 26;
    const SEVERAL: u32 = 0b11 << 28;
    const TWO: u32 = 1 << 28;
    const IN_A_ROW: u32 = 0xF << 19;
    const BETWEEN: u32 = 0b111 << 23;
    let (mut flags, mut known) = (0, WIDTH | SEVERAL);
    // With 80 MHz, those of 40 are also said.
    flags |= match used.place.width {
        Width::Twenty => 0,
        Width::Forty => 1 << 26,
        Width::Eighty => 0b11 << 26,
    };
    if let Some(faster) = used.faster {
        known |= IN_A_ROW | BETWEEN;
        let in_a_row = used
            .fastest
            .map_or(0, |one| (one.abilities & wide::ability::IN_A_ROW) >> 23);
        flags |= u32::from(faster.limits & 3).max(in_a_row) << 19;
        // Less than 2 µs does not matter to it.
        let between = u32::from(faster.limits >> 2 & 7);
        flags |= if between >= 4 { between } else { 0 } << 23;
        let has_two = match used.fastest {
            Some(fastest) => fastest.antennas() > 1,
            None => faster.speeds[1] != 0,
        };
        flags |= if has_two { TWO } else { 0 };
    }
    change_peer(mac, flags, known)
}

/// It stops sending to it, or goes on.
pub fn drain(is_draining: bool) -> Vec<u8> {
    const DRAINS: u32 = 1 << 12;
    change_peer(None, if is_draining { DRAINS } else { 0 }, DRAINS)
}

fn change_peer(mac: Option<Mac>, flags: u32, known: u32) -> Vec<u8> {
    const PEER: usize = 48;
    let body = Body::new(&[mac.is_none().into(), 0, 0, 0]).word(ONLY);
    let body = body.bytes(&mac.unwrap_or_default()).zeros(2);
    let body = body.bytes(&[ONLY as u8, 0, 0, 0]).word(flags).word(known);
    let size = PEER - body.0.len();
    body.zeros(size).0
}

pub fn forget_peer() -> Vec<u8> {
    Body::default().word(ONLY).0
}

/// What it has left to send to it is lost.
pub fn empty() -> Vec<u8> {
    Body::default().word(ONLY).half(!0).half(0).0
}

/// That of the frames without their own, which here are all of them.
const TRAFFIC: u8 = 15;

/// Of which priority what goes through each queue is.
fn traffic(line: Line) -> u8 {
    match line {
        Line::Rest => TRAFFIC,
        Line::Data => 0,
    }
}

/// 256 places, as an exponent of two that is counted from eight.
const PLACES: u32 = 8 - 3;

/// Its notes and its sizes are there.
pub fn open_queue(line: Line, [notes, sizes]: [u32; 2]) -> Vec<u8> {
    let body = Body::default().word(0).word(ONLY_ONE);
    let body = body.bytes(&[traffic(line), 0, 0, 0]).word(0).word(PLACES);
    body.word(sizes).word(0).word(notes).word(0).0
}

pub fn close_queue(line: Line) -> Vec<u8> {
    const REMOVES: u32 = 1;
    let body = Body::default().word(REMOVES).word(ONLY_ONE);
    body.word(traffic(line).into()).zeros(4 * 6).0
}

pub fn open_new_queue(line: Line, [notes, sizes]: [u32; 2]) -> Vec<u8> {
    const IS_OPEN: u16 = 1;
    let body = Body::new(&[ONLY as u8, traffic(line)]).half(IS_OPEN);
    body.word(PLACES).word(sizes).word(0).word(notes).word(0).0
}

pub fn close_new_queue(line: Line) -> Vec<u8> {
    Body::new(&[ONLY as u8, traffic(line)]).zeros(22).0
}

/// The network is going to send several in a row, from that one on.
pub fn begin_row(priority: u8, first: u16, size: u16) -> Vec<u8> {
    const ADDS: u32 = 0;
    let body = Body::default().word(ADDS).word(ONLY_ONE);
    body.bytes(&[priority, 0, 0, 0]).half(first).half(size).0
}

/// It no longer does. The programs of the AX210 and the AX211 that are used are from before, and want the
/// number that they had given it.
pub fn end_row(priority: u8, row: u32, by_number: bool) -> Vec<u8> {
    const REMOVES: u32 = 2;
    let body = Body::default().word(REMOVES);
    match by_number {
        true => body.word(row).zeros(8).0,
        false => body.word(ONLY_ONE).word(priority.into()).zeros(4).0,
    }
}

/// It stays in the channel of the network for a while, although it is not in it yet.
pub fn stay(action: Do, time: u32) -> Vec<u8> {
    let body = Body::default().word(ONLY).word(action as u32);
    body.word(0).word(time).zeros(8).0
}

/// With which speeds it can send: its program chooses among them.
pub fn speeds_of(network: &Network, used: &Used, antennas: u8) -> Vec<u8> {
    const LONGEST: u16 = 2346;
    const LONGEST_FASTER: u16 = 3839;
    let all = speeds(network).all;
    let all = match network.channel.band {
        Band::Two => all,
        Band::Five | Band::Six => all << 4,
    };
    let start = Body::new(&[ONLY as u8, 0, 0, 0]);
    let Some(faster) = used.faster else {
        let body = start.bytes(&[0, 0, 0b01, 0]).half(0).half(all);
        return body.zeros(2 * 6).half(LONGEST).half(0).0;
    };
    let several = antennas > 1;
    let chains = if several { 0b11 } else { 0b01 };
    const FORTY_SHORT: u16 = 1 << 6;
    let fast = |bit: u16| u8::from(faster.abilities & bit != 0);
    // With which widths the pauses can be short, as bits.
    let mut short = fast(ability::SHORT_PAUSE);
    let mut speeds = [0, 1].map(|at| u16::from(faster.speeds[at]));
    let width = used.place.width;
    if width > Width::Twenty {
        short |= fast(FORTY_SHORT) << 1;
    }
    let (mut mode, mut corrects) = (1, faster.abilities & ability::CORRECTION != 0);
    if let Some(fastest) = used.fastest {
        mode = 2;
        speeds = [1, 2].map(|antennas| fastest.speeds(antennas, width));
        short |= u8::from(fastest.abilities & wide::ability::SHORT_PAUSE != 0) << 2;
        corrects |= fastest.abilities & wide::ability::CORRECTION != 0;
    }
    let second = if several { speeds[1] } else { 0 };
    let body = start.bytes(&[width as u8, mode, chains, short]);
    let body = body.half(u16::from(corrects) << 1).half(all);
    let body = body.half(speeds[0]).zeros(4);
    let body = body.half(second).zeros(4);
    body.half(LONGEST_FASTER).half(0).0
}

/// How much it keeps of what arrives before it hands it over, and for how long, in µs: with nothing
/// else to do it can wait for a second.
pub fn kept(is_in_network: bool, has_two: bool) -> Vec<u8> {
    const WORKS: u32 = 1;
    const IS_OFF: u32 = 3;
    const LITTLE: u32 = 4096;
    const MUCH: u32 = 8192;
    const KINDS: usize = 5;
    const LONGEST: u32 = 1_000_000;
    const IDLE: [u32; 2] = [400, 160];
    const USUAL: [u32; 2] = [2016, 320];
    const FOR_GROUPS: [u32; 2] = [10016, 2016];
    let state = if is_in_network { WORKS } else { IS_OFF };
    let is_much = !is_in_network || has_two;
    let mut body = Body::default().word(state).word(LITTLE);
    body = body.word(if is_much { MUCH } else { LITTLE });
    for _ in 0..KINDS * 2 {
        body = body.word(LONGEST);
    }
    for kind in 0..KINDS {
        const GROUPS: usize = 2;
        let [longest, idle] = match kind {
            _ if !is_in_network => IDLE,
            GROUPS => FOR_GROUPS,
            _ => USUAL,
        };
        body = body.word(longest).word(idle);
    }
    body.0
}

/// It takes everything that is sent to groups.
pub fn groups(network: Mac) -> Vec<u8> {
    Body::new(&[1, 0, 0, 1]).bytes(&network).zeros(2).0
}

/// Whether the card can switch parts of it off when it has nothing to do.
pub fn power(saves: bool) -> [u8; 4] {
    [saves.into(), 0, 0, 0]
}

/// Now and then it says that it is still in the network. If it saves power, it tells the network that it
/// sleeps when nothing has come or gone for a while, and it wakes up to hear whether there is something
/// for it, or for everyone.
pub fn network_power(network: &Network, saves: bool) -> Vec<u8> {
    const LEAST: u32 = 25;
    const SWITCHES_OFF: u16 = 1 << 0;
    const TELLS_THE_NETWORK: u16 = 1 << 1;
    /// In µs.
    const A_WHILE: u32 = 100_000;
    let every = u32::from(network.interval) * u32::from(every(network));
    let seconds = (3 * every).div_ceil(1000).max(LEAST);
    let (how, wait) = match saves {
        true => (SWITCHES_OFF | TELLS_THE_NETWORK, A_WHILE),
        false => (0, 0),
    };
    let body = Body::default().word(ONLY).half(how).half(seconds as u16);
    body.word(wait).word(wait).zeros(24).0
}

/// How the card is told what each key is of.
fn cipher(key: &Key) -> u16 {
    const AES: u16 = 2;
    const TKIP: u16 = 3;
    if key.signing.is_some() { TKIP } else { AES }
}

/// The network can also protect the orders, and then its keys are used for them too.
pub fn key(key: &Key, protects_orders: bool) -> Vec<u8> {
    const PROTECTS_ORDERS: u32 = 1 << 5;
    const IS_FOR_ALL: u32 = 1 << 6;
    const SIZE: usize = 32;
    let how = match key.kind {
        KeyKind::Pairwise if protects_orders => PROTECTS_ORDERS,
        KeyKind::Pairwise => 0,
        KeyKind::Group => IS_FOR_ALL,
        KeyKind::Management => IS_FOR_ALL | PROTECTS_ORDERS,
    };
    let body = Body::default().word(Do::Add as u32).word(ONLY_ONE);
    let how = u32::from(cipher(key)) | how;
    let body = body.word(key.number.into()).word(how);
    let body = body.bytes(&key.key).zeros(SIZE - key.key.len());
    let body = body.bytes(&key.signing.unwrap_or_default());
    let mut used = [0; 8];
    used[..key.sequence.len()].copy_from_slice(&key.sequence);
    body.bytes(&used).zeros(8).0
}

/// The same for the new family, where that of the management goes in another order. It is not told the
/// number of the last thing that was received with it, because the guides do not agree on how that is
/// written. Nothing is lost: each frame that arrives is compared with it afterwards.
pub fn new_key(key: &Key, protects_orders: bool) -> Vec<u8> {
    const HAS_NUMBER: u16 = 1 << 3;
    const IS_FOR_ALL: u16 = 1 << 14;
    const PROTECTS_ORDERS: u16 = 1 << 15;
    const SIZE: usize = 32;
    let is_for_all = key.kind != KeyKind::Pairwise;
    let how = match is_for_all {
        true => IS_FOR_ALL,
        false if protects_orders => PROTECTS_ORDERS,
        false => 0,
    };
    let number = u16::from(key.number & 0b11) << 8;
    // Each one has its place.
    let body = Body::new(&[ONLY as u8, is_for_all.into()]);
    let body = body.half(cipher(key) | HAS_NUMBER | how | number);
    let body = body.bytes(&key.key).zeros(SIZE - key.key.len() + 16);
    body.bytes(&key.signing.unwrap_or_default()).zeros(8).0
}

pub fn new_management_key(key: &Key) -> Vec<u8> {
    const AES: u32 = 2;
    const SIZE: usize = 32;
    let body = Body::default().word(AES).bytes(&key.key);
    let body = body.zeros(SIZE - key.key.len());
    let body = body.word(key.number.into()).word(ONLY);
    let mut used = [0; 8];
    used[..key.sequence.len()].copy_from_slice(&key.sequence);
    body.bytes(&used).0
}

/// A search in those channels, for one network or for any. The newest programs are told the band of each
/// one in another place.
pub fn search(
    channels: &[Channel],
    name: &[u8],
    own: Mac,
    faster: &Faster,
    is_in_network: bool,
    is_apart: bool,
) -> Vec<u8> {
    const PRIORITY: u32 = 6;
    const EVERYTHING: u16 = 1 << 1;
    const SAYS_EACH_TURN: u16 = 1 << 2;
    const CAN_STAY_LONGER: u16 = 1 << 7;
    const ONLY_LISTENS: u16 = 1 << 11;
    let has_name = (1..=32).contains(&name.len());
    let name = if has_name { name } else { &[] };
    let mut how = EVERYTHING | SAYS_EACH_TURN | CAN_STAY_LONGER;
    if !has_name {
        how |= ONLY_LISTENS;
    }
    // How much it is in each channel, and how many networks it expects to hear in them.
    const ASKING: [u8; 2] = [10, 10];
    const LISTENING: [u8; 2] = [110, 110];
    const EXPECTED: [u8; 4] = [2, 8, 10, 0];
    // It goes back now and then to the network where it is.
    let (most, away) = if is_in_network { (100, 120) } else { (300, 0) };
    let body = Body::default().word(0).word(PRIORITY);
    let body = body.half(how).bytes(&[0, 0]).bytes(&ASKING);
    let body = body.bytes(&EXPECTED).half(most);
    let body = body.word(away).word(away).word(away).word(away);
    let body = body.word(PRIORITY).bytes(&LISTENING).zeros(2);

    const IN_ORDER: u8 = 1 << 5;
    const CHANNELS: usize = 67;
    let count = channels.len().min(CHANNELS);
    let mut body = body.bytes(&[IN_ORDER, count as u8, 10, 2]);
    for channel in &channels[..count] {
        let band = u8::from(channel.band == Band::Two);
        let (above, own) = if is_apart { (band, 0) } else { (0, band) };
        body = body.word(u32::from(has_name) | u32::from(above) << 30);
        body = body.bytes(&[channel.number, own, 1, 0]);
    }
    let body = body.zeros((CHANNELS - count) * 8);
    // Only once.
    let body = body.bytes(&[0, 0, 1, 0]).zeros(4 + 4);
    let body = body.bytes(&question(own, Some(faster), 3, true)).zeros(4);
    let body = body.bytes(&[piece::NAME, name.len() as u8]);
    let body = body.bytes(name).zeros(32 - name.len());
    body.zeros(19 * 34 + 8 * 4 + 16 * 6).0
}

/// What it asks with: a frame, and what is added to it in each of the bands that the card knows. Not all
/// of them know how to put the channel.
pub fn question(own: Mac, faster: Option<&Faster>, bands: usize, says_channel: bool) -> Vec<u8> {
    const SIZE: usize = 512;
    let everyone = wifi::EVERYONE;
    // The card puts the name.
    let mut all = frame::management(kind::PROBE, everyone, own, everyone, &[piece::NAME, 0]);
    let mut parts = Body::default().half(0).half(all.len() as u16);
    let mut add = |parts: Body, elements: &[u8]| {
        let start = all.len() as u16;
        all.extend(elements);
        parts.half(start).half(elements.len() as u16)
    };
    let mut two = Vec::new();
    element::write_rates(&mut two, rates(Band::Two));
    if says_channel {
        element::write(&mut two, piece::CHANNEL, &[0]);
    }
    parts = add(parts, &two);
    let mut five = Vec::new();
    element::write_rates(&mut five, rates(Band::Five));
    parts = add(parts, &five);
    const USED: usize = 2;
    parts = parts.zeros(4 * (bands - USED));
    parts = add(parts, &faster.map(Faster::element).unwrap_or_default());
    let size = all.len();
    parts.bytes(&all).zeros(SIZE - size).0
}
