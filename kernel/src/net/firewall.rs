//! The firewall: what may come in and go out, for each program. It looks at the first packet of each
//! TCP connection and at every UDP one. What a program has asked for always comes back to it.
//!
//! What goes from this machine to itself is never looked at, nor what the kernel itself says to get
//! an address and to find its neighbours.

use super::{Class, Entry, Kind, Result, STACK, Stack};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use crate::sync::Mutex;
use crate::{kept, println, time};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;
use comun::firewall::{
    self, ANY, BLOCKS, Blocked, ENABLED, EVERYWHERE, HAS_CHANGED, ICMP, LONG_ICMP, MOST_RULES,
    OUTBOUND, PROFILES, Policy, Ports, Profile, Rule, UNUSED,
};
use comun::nt::Status;
use core::net::{IpAddr, SocketAddr};

/// The file with the rules.
const NAME: &str = "firewall";
/// It goes first in it, and changes if the rules change shape.
const FORMAT: u32 = 2;
/// The one before there were kinds of network: all of them were the same.
const WITHOUT_PROFILES: u32 = 1;
/// How many of the ones not let through are remembered.
const REMEMBERED: usize = 128;

/// What is about to come in or go out.
#[derive(Clone, Copy)]
pub struct Traffic<'a> {
    pub is_outbound: bool,
    /// Empty if there is none.
    pub program: &'a str,
    pub protocol: u32,
    /// Zero if it has none.
    pub local: SocketAddr,
    pub peer: SocketAddr,
}

/// The one for echoes of a version.
pub fn icmp(address: IpAddr) -> u32 {
    match address {
        IpAddr::V4(_) => ICMP,
        IpAddr::V6(_) => LONG_ICMP,
    }
}

pub struct Firewall {
    policy: Policy,
    rules: Vec<Rule>,
    /// The programs of the rules, in lowercase.
    programs: Vec<String>,
    blocked: VecDeque<Blocked>,
}

fn is_among(ports: &[Ports], port: u16) -> bool {
    let mut used = ports.iter().filter(|one| !one.is_unused()).peekable();
    used.peek().is_none() || used.any(|one| (one.first..=one.last).contains(&port))
}

impl Firewall {
    /// It lets everything through. The one of each test, until it says otherwise.
    pub fn off() -> Self {
        let profile = Profile {
            is_off: 1,
            ..Profile::INITIAL
        };
        let policy = Policy {
            profiles: [profile; PROFILES],
            ..Policy::INITIAL
        };
        Self::with(policy, Vec::new())
    }

    pub fn with(policy: Policy, rules: Vec<Rule>) -> Self {
        let lower = |rule: &Rule| {
            let letters = firewall::letters(&rule.program);
            letters.flat_map(char::to_lowercase).collect()
        };
        Self {
            policy,
            programs: rules.iter().map(lower).collect(),
            rules,
            blocked: VecDeque::new(),
        }
    }

    // For the tests.
    pub fn policy(&self) -> Policy {
        self.policy
    }

    pub fn blocked(&self) -> &VecDeque<Blocked> {
        &self.blocked
    }

    pub fn check_numbers(&self) {
        let (policy, rules) = read(&self.numbers()).expect("está entero");
        assert!(policy == self.policy && rules == self.rules);
        assert!(read(&self.numbers()[1..]).is_none());
        // What there was before the kinds of network, which is for all of them.
        let mut old = self.numbers();
        old.drain(4..POLICY);
        for flags in old[4..].iter_mut().step_by(RULE) {
            *flags &= !EVERYWHERE;
        }
        let (policy, rules) = read_without_profiles(&old).expect("está entero");
        assert!(policy.profiles == [self.policy.profiles[0]; PROFILES]);
        assert!(rules.iter().all(|rule| rule.is_valid()) && rules.len() == self.rules.len());
    }

    pub fn is_on(&self, profile: usize) -> bool {
        self.policy.profiles[profile].is_off == 0
    }

    /// Can it go through in that kind of network? `is_near`: the other machine is on the same one.
    pub fn allows(&self, traffic: &Traffic, profile: usize, is_near: bool) -> bool {
        if !self.is_on(profile) {
            return true;
        }
        let policy = &self.policy.profiles[profile];
        let direction = if traffic.is_outbound { OUTBOUND } else { 0 };
        let mut is_allowed = match traffic.is_outbound {
            true => policy.blocks_outbound == 0,
            false => policy.blocks_inbound == 0,
        };
        for (rule, program) in self.rules.iter().zip(&self.programs) {
            let mut remotes = rule.remotes.iter().filter(|one| one.kind != UNUSED);
            let is_about = rule.is(ENABLED)
                && rule.is(firewall::applies_in(profile))
                && rule.flags & OUTBOUND == direction
                && [ANY, traffic.protocol].contains(&rule.protocol)
                && is_among(&rule.local_ports, traffic.local.port())
                && is_among(&rule.remote_ports, traffic.peer.port())
                && (rule.remotes.iter().all(|one| one.kind == UNUSED)
                    || remotes.any(|one| one.contains(traffic.peer.ip(), is_near)))
                && (program.is_empty()
                    || (traffic.program.chars().flat_map(char::to_lowercase)).eq(program.chars()));
            match is_about {
                true if rule.is(BLOCKS) => return false,
                true => is_allowed = true,
                false => {}
            }
        }
        is_allowed
    }

    /// Remembers that it has not been let through, to be able to show it.
    fn remember(&mut self, traffic: &Traffic) {
        let flags = if traffic.is_outbound { OUTBOUND } else { 0 };
        let mut new = Blocked {
            when: time::now(),
            count: 1,
            flags,
            protocol: traffic.protocol,
            reserved: 0,
            local: traffic.local.into(),
            peer: traffic.peer.into(),
            program: [0; 260],
        };
        // If the path does not fit, it is better to say nothing than another one.
        if !firewall::put(&mut new.program, traffic.program) {
            new.program.fill(0);
        }
        // Whoever tries again usually does it from another port.
        let own_port = |one: &Blocked| match one.flags {
            0 => one.local.port,
            _ => one.peer.port,
        };
        let is_same = |old: &Blocked| {
            (old.flags, old.protocol, own_port(old)) == (flags, new.protocol, own_port(&new))
                && old.peer.address == new.peer.address
                && old.program == new.program
        };
        if let Some(at) = self.blocked.iter().position(is_same)
            && let Some(old) = self.blocked.remove(at)
        {
            new.count = old.count.saturating_add(1);
        }
        self.blocked.truncate(REMEMBERED - 1);
        self.blocked.push_front(new);
    }

    /// Whoever sends one knows which ones it had read.
    fn change(&mut self, mut policy: Policy, rules: Vec<Rule>) -> Result {
        if policy.version != self.policy.version {
            return Err(HAS_CHANGED);
        }
        if rules.len() > MOST_RULES || !rules.iter().all(Rule::is_valid) {
            return Err(Status::INVALID_PARAMETER);
        }
        policy.version = policy.version.wrapping_add(1);
        let blocked = core::mem::take(&mut self.blocked);
        *self = Self::with(policy, rules);
        self.blocked = blocked;
        Ok(())
    }

    /// As it goes to the disk and to the programs.
    fn numbers(&self) -> Vec<u32> {
        let mut all = Vec::with_capacity(POLICY + self.rules.len() * RULE);
        // SAFETY: the same as the rules, below.
        all.extend(unsafe { *(&raw const self.policy).cast::<[u32; POLICY]>() });
        for rule in &self.rules {
            // SAFETY: the rule is made of whole numbers, without gaps, and its size and alignment
            // are those of an array of them.
            all.extend(unsafe { &*(&raw const *rule).cast::<[u32; RULE]>() });
        }
        all
    }
}

const RULE: usize = size_of::<Rule>() / 4;
const _: () = assert!(size_of::<Rule>() % 4 == 0 && align_of::<Rule>() == 4);
const POLICY: usize = size_of::<Policy>() / 4;
const _: () = assert!(size_of::<Policy>() == 4 + PROFILES * 12 && align_of::<Policy>() == 4);

/// The opposite of `numbers`. `None` if something is missing or left over.
fn read(numbers: &[u32]) -> Option<(Policy, Vec<Rule>)> {
    let (policy, rest) = numbers.split_first_chunk::<POLICY>()?;
    let (rules, []) = rest.as_chunks::<RULE>() else {
        return None;
    };
    // SAFETY: both have the same size and alignment, and any number is valid in all their fields.
    let policy = unsafe { *(&raw const *policy).cast::<Policy>() };
    // SAFETY: as above.
    let rules = rules
        .iter()
        .map(|rule| unsafe { *(&raw const *rule).cast::<Rule>() });
    Some((policy, rules.collect()))
}

/// What a version without kinds of network kept: now it is for all of them.
fn read_without_profiles(numbers: &[u32]) -> Option<(Policy, Vec<Rule>)> {
    let (&[version, is_off, blocks_inbound, blocks_outbound], rules) =
        numbers.split_first_chunk::<4>()?;
    let profile = [is_off, blocks_inbound, blocks_outbound];
    let mut now = alloc::vec![version];
    now.extend([profile; PROFILES].as_flattened());
    now.extend(rules);
    let (policy, mut rules) = read(&now)?;
    for rule in &mut rules {
        rule.flags |= EVERYWHERE;
    }
    Some((policy, rules))
}

/// Whom a UDP socket has talked to, who can answer it.
#[derive(Default)]
pub struct Asked {
    peers: BTreeMap<SocketAddr, u64>,
    /// It has asked everyone at once, and anyone may answer until this tick.
    everyone: u64,
}

impl Asked {
    const MOST: usize = 1024;
    /// For how long an answer is waited for, from the last message in either direction.
    const PATIENCE: u64 = 120 * TICKS_PER_SECOND;
    const PATIENCE_WITH_ALL: u64 = 4 * TICKS_PER_SECOND;

    fn note(&mut self, peer: SocketAddr, is_group: bool) {
        let now = ticks();
        if is_group {
            self.everyone = now + Self::PATIENCE_WITH_ALL;
            return;
        }
        if self.peers.len() >= Self::MOST && !self.peers.contains_key(&peer) {
            self.peers.retain(|_, until| *until > now);
            if self.peers.len() >= Self::MOST {
                let oldest = self.peers.iter().min_by_key(|(_, until)| **until);
                let oldest = oldest.map(|(&peer, _)| peer);
                oldest.map(|peer| self.peers.remove(&peer));
            }
        }
        self.peers.insert(peer, now + Self::PATIENCE);
    }

    /// Is it an answer?
    fn expects(&mut self, peer: SocketAddr) -> bool {
        let now = ticks();
        match self.peers.get_mut(&peer) {
            Some(until) if *until > now => {
                *until = now + Self::PATIENCE;
                true
            }
            _ => self.everyone > now,
        }
    }
}

impl Stack {
    fn is_near(&self, address: IpAddr) -> bool {
        match address {
            IpAddr::V4(address) => {
                let config = &self.link.config;
                let differ = address.to_bits() ^ config.address.to_bits();
                config.is_ready() && differ & config.mask.to_bits() == 0
            }
            IpAddr::V6(address) => self.link.discovery.beside(address).is_some(),
        }
    }

    fn allows(&self, traffic: &Traffic) -> bool {
        let is_near = self.is_near(traffic.peer.ip());
        self.firewall.allows(traffic, self.link.profile(), is_near)
    }

    /// Lets it through or not and, if not, remembers it.
    pub fn filter(&mut self, traffic: &Traffic) -> bool {
        let is_allowed = self.allows(traffic);
        if !is_allowed {
            self.firewall.remember(traffic);
        }
        is_allowed
    }

    /// Would what nobody waits for be let through? It is not remembered: there is no program to
    /// give permission to.
    pub fn answers_nobody(&self, protocol: u32, local: SocketAddr, peer: SocketAddr) -> bool {
        let traffic = Traffic {
            is_outbound: false,
            program: "",
            protocol,
            local,
            peer,
        };
        self.allows(&traffic)
    }

    /// Before a program talks to someone.
    pub fn check_outbound(&mut self, id: u64, to: SocketAddr) -> Result {
        if self.link.is_here(to.ip()) || !self.firewall.is_on(self.link.profile()) {
            return Ok(());
        }
        let source = self.link.source_for(to.ip());
        let entry = self.entry(id).0;
        let program = entry.program.clone();
        let (protocol, port) = match &entry.kind {
            Kind::Udp { class, .. } => match *class {
                Class::Datagrams => (firewall::UDP, entry.port),
                Class::Echoes => (icmp(to.ip()), 0),
                Class::Raw(protocol) => (protocol.into(), 0),
            },
            _ => (firewall::TCP, entry.port),
        };
        // The one of an echo is its number.
        let peer_port = if port == 0 && protocol != firewall::TCP && protocol != firewall::UDP {
            0
        } else {
            to.port()
        };
        let traffic = Traffic {
            is_outbound: true,
            program: &program,
            protocol,
            local: SocketAddr::new(source, port),
            peer: SocketAddr::new(to.ip(), peer_port),
        };
        match self.filter(&traffic) {
            true => Ok(()),
            false => Err(Status::ACCESS_DENIED),
        }
    }

    /// A program has sent a datagram: the answers can come in.
    pub fn note_asked(&mut self, id: u64, to: SocketAddr) {
        let is_group = match to.ip() {
            IpAddr::V4(ip) => {
                let config = &self.link.config;
                let hosts = !config.mask.to_bits();
                let is_all = config.is_ready() && hosts > 1 && ip.to_bits() & hosts == hosts;
                ip.is_multicast() || ip.is_broadcast() || is_all
            }
            IpAddr::V6(ip) => ip.is_multicast(),
        };
        self.entry(id).0.asked.note(to, is_group);
    }

    /// Can this datagram, which comes from outside, go to that socket?
    pub fn lets_datagram_in(&mut self, id: u64, local: SocketAddr, peer: SocketAddr) -> bool {
        let in_private = self.link.is_private();
        let entry = self.entry(id).0;
        if entry.asked.expects(peer) {
            return true;
        }
        if !entry.may_be_called(peer.ip(), in_private) {
            return false;
        }
        let program = entry.program.clone();
        self.filter(&Traffic {
            is_outbound: false,
            program: &program,
            protocol: firewall::UDP,
            local,
            peer,
        })
    }

    /// The rules or the kind of network have changed: the connections that are no longer allowed are
    /// cut.
    pub fn cut_forbidden(&mut self) {
        let is_forbidden = |stack: &Self, entry: &Entry, local, peer: SocketAddr, is_outbound| {
            let traffic = Traffic {
                is_outbound,
                program: &entry.program,
                protocol: firewall::TCP,
                local,
                peer,
            };
            !stack.link.is_here(peer.ip()) && !stack.allows(&traffic)
        };
        let mut open = Vec::new();
        for (&id, entry) in &self.sockets {
            if let Kind::Tcp(tcp) = &entry.kind
                && tcp.is_open().is_ok()
                && is_forbidden(self, entry, tcp.local(), tcp.peer(), !entry.is_accepted)
            {
                open.push(id);
            }
        }
        for id in open {
            let (entry, link) = self.entry(id);
            if let Kind::Tcp(tcp) = &mut entry.kind {
                tcp.reset(link);
            }
        }
        // And those that nobody has accepted yet.
        let forbidden: Vec<bool> = self
            .incoming
            .iter()
            .map(|one| {
                let listener = self.sockets.get(&one.listener);
                listener.is_some_and(|entry| {
                    is_forbidden(self, entry, one.tcp.local(), one.tcp.peer(), false)
                })
            })
            .collect();
        for (one, _) in self
            .incoming
            .iter_mut()
            .zip(&forbidden)
            .filter(|(_, is_forbidden)| **is_forbidden)
        {
            one.tcp.reset(&mut self.link);
        }
        self.incoming.retain(|one| one.tcp.is_open().is_ok());
    }

    /// Changes the rules and applies them to what there already is.
    pub fn set_firewall(&mut self, policy: Policy, rules: Vec<Rule>) -> Result {
        self.firewall.change(policy, rules)?;
        self.cut_forbidden();
        self.settle(true);
        Ok(())
    }
}

/// What is on disk, or nothing if there is no file or it is not valid.
static ON_DISK: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// The one that has been chosen, or that of the start.
pub fn restore() -> Firewall {
    let initial = || Firewall::with(Policy::INITIAL, Rule::initial().to_vec());
    let Some(saved) = kept::read(NAME) else {
        return initial();
    };
    let found = match saved.split_first() {
        Some((&FORMAT, rest)) => read(rest),
        Some((&WITHOUT_PROFILES, rest)) => read_without_profiles(rest),
        _ => None,
    };
    let is_valid = |rules: &[Rule]| rules.len() <= MOST_RULES && rules.iter().all(Rule::is_valid);
    match found.filter(|(_, rules)| is_valid(rules)) {
        Some((policy, rules)) => {
            *ON_DISK.lock() = saved;
            Firewall::with(policy, rules)
        }
        None => {
            println!("Firewall: las reglas guardadas no valen; se usan las del principio");
            initial()
        }
    }
}

/// Writes it, if it is not what is on disk.
pub fn save() {
    let now = match &*STACK.lock() {
        Some(stack) => stack.firewall.numbers(),
        None => return,
    };
    let now: Vec<u32> = core::iter::once(FORMAT).chain(now).collect();
    let mut on_disk = ON_DISK.lock();
    if now != *on_disk && kept::write(NAME, &now).is_ok() {
        *on_disk = now;
    }
}

/// The policy and the rules, or what has not been let through, as the programs receive it.
pub fn query(what: u32) -> Result<Vec<u8>> {
    let stack = STACK.lock();
    let firewall = &stack.as_ref().ok_or(Status::NETWORK_UNREACHABLE)?.firewall;
    match what {
        firewall::POLICY => {
            let numbers = firewall.numbers();
            Ok(numbers.into_iter().flat_map(u32::to_le_bytes).collect())
        }
        firewall::BLOCKED => {
            const SIZE: usize = size_of::<Blocked>();
            const {
                assert!(SIZE == 24 + 2 * size_of::<comun::nt::Endpoint>() + 520);
            }
            let all = firewall.blocked.iter();
            // SAFETY: it has no gaps, as has just been checked.
            Ok(all
                .flat_map(|one| unsafe { *(&raw const *one).cast::<[u8; SIZE]>() })
                .collect())
        }
        _ => Err(Status::INVALID_INFO_CLASS),
    }
}

/// What a program sends has at most this size.
pub const LARGEST: usize = size_of::<Policy>() + MOST_RULES * size_of::<Rule>();

/// Uses the rules that a program sends, and keeps them.
pub fn set(data: &[u8]) -> Result {
    let (numbers, []) = data.as_chunks::<4>() else {
        return Err(Status::INVALID_PARAMETER);
    };
    let numbers: Vec<u32> = numbers.iter().copied().map(u32::from_le_bytes).collect();
    let (policy, rules) = read(&numbers).ok_or(Status::INVALID_PARAMETER)?;
    {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        stack.set_firewall(policy, rules)?;
    }
    kept::changed();
    Ok(())
}
