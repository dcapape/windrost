//! DHCPv6 client (RFC 8415). It is only used if the router asks for it when advertising itself: for
//! the whole configuration, or just to know whom to ask for names.

use super::discovery;
use super::packet::{Link, Way, long_address_at, u16_at, u32_at};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::vec::Vec;
use comun::random;
use core::net::{Ipv6Addr, SocketAddr};

const SERVER_PORT: u16 = 547;
pub const CLIENT_PORT: u16 = 546;
/// All the servers on the network.
const SERVERS: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 1, 2);

/// The message types.
const SOLICIT: u8 = 1;
const ADVERTISE: u8 = 2;
const REQUEST: u8 = 3;
const RENEW: u8 = 5;
const REBIND: u8 = 6;
const REPLY: u8 = 7;
const INFORMATION: u8 = 11;

/// The options.
const CLIENT: u16 = 1;
const SERVER: u16 = 2;
const ADDRESSES: u16 = 3;
const ADDRESS: u16 = 5;
const WANTED: u16 = 6;
const ELAPSED: u16 = 8;
const RESULT: u16 = 13;
const NAME_SERVERS: u16 = 23;

/// There is only one card, and any number will do.
const INTERFACE: u32 = 1;
/// How often it is repeated, at first and at most.
const FIRST_RETRY: u64 = TICKS_PER_SECOND;
const LAST_RETRY: u64 = 120 * TICKS_PER_SECOND;
/// How many times what a server offers is requested before looking for another.
const ATTEMPTS: u32 = 5;
/// How often names are asked for again.
const DAY: u64 = 24 * 60 * 60 * TICKS_PER_SECOND;

/// An address given by the server, and its two lifetimes in seconds.
#[derive(Clone, Copy)]
struct Lease {
    address: Ipv6Addr,
    preferred: u32,
    valid: u32,
}

#[derive(Clone, Copy)]
enum State {
    /// Nobody has said that it has to be used.
    Idle,
    Searching,
    /// What a server offers has been chosen.
    Requesting(Lease),
    /// When anyone is asked, and when it stops being valid.
    Bound(Lease, u64, u64),
    /// Only the names are needed.
    Asking,
    Informed,
}

pub struct LongDhcp {
    state: State,
    transaction: u32,
    /// Who has given the address.
    server: Vec<u8>,
    next: u64,
    started: u64,
    attempts: u32,
}

fn option(kind: u16, data: &[u8]) -> Vec<u8> {
    let length = (data.len() as u16).to_be_bytes();
    [&kind.to_be_bytes()[..], &length, data].concat()
}

/// What an option carries.
fn find(mut options: &[u8], wanted: u16) -> Option<&[u8]> {
    while options.len() >= 4 {
        let (kind, length) = (u16_at(options, 0), u16_at(options, 2) as usize);
        let data = options.get(4..4 + length)?;
        if kind == wanted {
            return Some(data);
        }
        options = &options[4 + length..];
    }
    None
}

/// It went well, which is also what is understood if nothing is said.
fn is_good(options: &[u8]) -> bool {
    find(options, RESULT).is_none_or(|data| data.len() >= 2 && u16_at(data, 0) == 0)
}

impl Lease {
    /// The first one that comes, and the seconds until asking for an extension: from whoever gave
    /// it, and from anyone.
    fn find(options: &[u8]) -> Option<(Self, u32, u32)> {
        const INSIDE: usize = 12;
        let data = find(options, ADDRESSES).filter(|data| data.len() >= INSIDE)?;
        let inside = &data[INSIDE..];
        let one = find(inside, ADDRESS).filter(|one| one.len() >= 24)?;
        let lease = Self {
            address: long_address_at(one, 0),
            preferred: u32_at(one, 16),
            valid: u32_at(one, 20),
        };
        let is_fine = is_good(inside) && is_good(&one[24..]) && lease.valid > 0;
        if !is_fine || lease.preferred > lease.valid {
            return None;
        }
        // A zero leaves the decision to each one.
        let or_else = |asked: u32, usual: u32| match asked {
            0 => usual,
            asked => asked.min(lease.valid),
        };
        let first = or_else(u32_at(data, 4), lease.preferred / 2);
        let second = or_else(u32_at(data, 8), lease.preferred - lease.preferred / 5);
        Some((lease, first, second.max(first)))
    }

    fn option(&self) -> Vec<u8> {
        let address = [&self.address.octets()[..], &[0; 8]].concat();
        let inside = option(ADDRESS, &address);
        addresses(&inside)
    }
}

fn addresses(inside: &[u8]) -> Vec<u8> {
    let head = [&INTERFACE.to_be_bytes()[..], &[0; 8], inside].concat();
    option(ADDRESSES, &head)
}

fn after(seconds: u32) -> u64 {
    match seconds {
        u32::MAX => u64::MAX,
        seconds => ticks() + seconds as u64 * TICKS_PER_SECOND,
    }
}

impl LongDhcp {
    pub fn new() -> Self {
        Self {
            state: State::Idle,
            transaction: 0,
            server: Vec::new(),
            next: 0,
            started: 0,
            attempts: 0,
        }
    }

    /// Whether something is still being asked for.
    pub fn is_asking(&self) -> bool {
        matches!(
            self.state,
            State::Searching | State::Requesting(_) | State::Asking
        )
    }

    /// Starts another conversation.
    fn turn(&mut self, state: State) {
        self.state = state;
        self.transaction = random::next() as u32 & 0xFF_FFFF;
        self.attempts = 0;
        self.next = 0;
        self.started = ticks();
    }

    pub fn tick(&mut self, link: &mut Link) {
        let now = ticks();
        let (all, names) = link.discovery.wants_dhcp();
        match self.state {
            State::Idle if all => self.turn(State::Searching),
            State::Idle if names => self.turn(State::Asking),
            State::Asking | State::Informed if all => self.turn(State::Searching),
            State::Informed if now >= self.next => self.turn(State::Asking),
            State::Bound(_, _, valid) if now >= valid => self.turn(State::Searching),
            State::Requesting(_) if self.attempts >= ATTEMPTS && now >= self.next => {
                self.turn(State::Searching);
            }
            _ => {}
        }
        if now < self.next || matches!(self.state, State::Idle | State::Informed) {
            return;
        }
        // The address used to talk is the one only valid on this network, which takes a while.
        if link.discovery.source(SERVERS).is_none() {
            return;
        }
        self.next = now + (FIRST_RETRY << self.attempts.min(7)).min(LAST_RETRY);
        self.attempts += 1;
        self.send(link);
    }

    fn send(&self, link: &mut Link) {
        /// A physical address, an Ethernet one.
        const BY_MAC: [u8; 4] = [0, 3, 0, 1];
        let server = option(SERVER, &self.server);
        let (kind, extra) = match self.state {
            State::Searching => (SOLICIT, addresses(&[])),
            State::Requesting(lease) => (REQUEST, [server, lease.option()].concat()),
            State::Bound(lease, rebind, _) if ticks() < rebind => {
                (RENEW, [server, lease.option()].concat())
            }
            State::Bound(lease, ..) => (REBIND, lease.option()),
            State::Asking => (INFORMATION, Vec::new()),
            State::Idle | State::Informed => return,
        };
        let elapsed = (ticks() - self.started) * 100 / TICKS_PER_SECOND;
        let elapsed = elapsed.min(u16::MAX as u64) as u16;
        let message = [
            &(self.transaction | (kind as u32) << 24).to_be_bytes()[..],
            &option(CLIENT, &[&BY_MAC[..], &link.mac()].concat()),
            &option(ELAPSED, &elapsed.to_be_bytes()),
            &option(WANTED, &NAME_SERVERS.to_be_bytes()),
            &extra,
        ];
        let to = SocketAddr::new(SERVERS.into(), SERVER_PORT);
        link.send_udp(CLIENT_PORT, to, Way::with_hops(1), &message.concat());
    }

    pub fn receive(&mut self, link: &mut Link, data: &[u8]) {
        if data.len() < 4 || u32_at(data, 0) & 0xFF_FFFF != self.transaction {
            return;
        }
        let (kind, options) = (data[0], &data[4..]);
        let own = find(options, CLIENT).is_some_and(|client| client.ends_with(&link.mac()));
        let Some(server) = find(options, SERVER).filter(|_| own) else {
            return;
        };
        match (self.state, kind) {
            (State::Searching, ADVERTISE) => {
                if let Some((lease, ..)) = Lease::find(options).filter(|_| is_good(options)) {
                    self.server = server.to_vec();
                    self.turn(State::Requesting(lease));
                    self.tick(link);
                }
            }
            (State::Requesting(_) | State::Bound(..), REPLY) => {
                let Some((lease, renew, rebind)) =
                    Lease::find(options).filter(|_| is_good(options))
                else {
                    // What was being requested is no longer possible.
                    return self.turn(State::Searching);
                };
                self.server = server.to_vec();
                discovery::set_address(link, lease.address, lease.preferred, lease.valid);
                self.turn(State::Bound(lease, after(rebind), after(lease.valid)));
                self.next = after(renew);
                learn_names(link, options, lease.valid);
            }
            (State::Asking, REPLY) => {
                learn_names(link, options, u32::MAX);
                self.turn(State::Informed);
                self.next = ticks() + DAY;
            }
            _ => {}
        }
    }
}

/// Who is asked for names.
fn learn_names(link: &mut Link, options: &[u8], seconds: u32) {
    if let Some(data) = find(options, NAME_SERVERS).filter(|data| data.len() >= 16) {
        link.discovery
            .set_names(long_address_at(data, 0), after(seconds));
    }
}
