//! The firewall: what `NtQueryFirewall` gives and `NtSetFirewall` takes. In Windows they are requests
//! to a service, so these calls are specific to windrost.
//!
//! The rules travel all together, after a `Policy`. Whoever changes them sends back the number that
//! came with the ones it read, so that two programs cannot undo each other's changes unawares.

use crate::nt::{Endpoint, Status};
use core::net::{IpAddr, Ipv6Addr};

// What is asked of `NtQueryFirewall`.
/// A `Policy` and its rules.
pub const POLICY: u32 = 0;
/// The last things that have not been let through (`Blocked`), the newest first.
pub const BLOCKED: u32 = 1;

/// `STATUS_REVISION_MISMATCH`: someone else has changed the rules in the meantime.
pub const HAS_CHANGED: Status = Status(0xC000_0059);

/// How many rules there can be.
pub const MOST_RULES: usize = 512;

/// What is done in one kind of network.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    pub is_off: u32,
    /// What is done with what no rule mentions: let it through or not. Replies always come in.
    pub blocks_inbound: u32,
    pub blocks_outbound: u32,
}

impl Profile {
    pub const INITIAL: Self = Self {
        is_off: 0,
        blocks_inbound: 1,
        blocks_outbound: 0,
    };
}

// The place of each kind in `Policy::profiles`.
/// Those of a company. windrost is never in one, but it keeps what is chosen for them.
pub const DOMAIN: usize = 0;
pub const PRIVATE: usize = 1;
pub const PUBLIC: usize = 2;
pub const PROFILES: usize = 3;

/// The one of `Rule::flags` that says that it is applied in that kind of network.
pub const fn applies_in(profile: usize) -> u32 {
    1 << (8 + profile)
}

pub const EVERYWHERE: u32 = applies_in(DOMAIN) | applies_in(PRIVATE) | applies_in(PUBLIC);

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Policy {
    /// It changes every time that something is changed.
    pub version: u32,
    pub profiles: [Profile; PROFILES],
}

impl Policy {
    pub const INITIAL: Self = Self {
        version: 1,
        profiles: [Profile::INITIAL; PROFILES],
    };
}

// `Rule::flags`, with `applies_in`.
pub const ENABLED: u32 = 1;
/// About what goes out. Without it, about what comes in.
pub const OUTBOUND: u32 = 2;
/// Without it, it lets through. Those that block win.
pub const BLOCKS: u32 = 4;

// `Rule::protocol`: that of the IP header, or any of them, with the number Windows uses.
pub const ICMP: u32 = 1;
pub const TCP: u32 = 6;
pub const UDP: u32 = 17;
pub const LONG_ICMP: u32 = 58;
pub const ANY: u32 = 256;

/// Both included. The ones that are left over have two zeros.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ports {
    pub first: u16,
    pub last: u16,
}

impl Ports {
    pub fn is_unused(self) -> bool {
        self == Self::default()
    }
}

// `Network::kind`.
pub const UNUSED: u32 = 0;
/// Those that start with the same `length` bits. The IPv4 ones go as `::ffff:10.0.2.2`.
pub const PREFIX: u32 = 1;
/// Those that are reached without going through a router.
pub const NEAR: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Network {
    pub kind: u32,
    pub length: u32,
    pub address: [u8; 16],
}

/// As IPv6, whichever it is.
fn long(address: IpAddr) -> Ipv6Addr {
    match address {
        IpAddr::V4(address) => address.to_ipv6_mapped(),
        IpAddr::V6(address) => address,
    }
}

impl Network {
    pub const NEAR: Self = Self {
        kind: NEAR,
        length: 0,
        address: [0; 16],
    };

    /// `length` is that of its version. `None` if it is too long.
    pub fn new(address: IpAddr, length: u32) -> Option<Self> {
        let (most, extra) = match address {
            IpAddr::V4(_) => (32, 96),
            IpAddr::V6(_) => (128, 0),
        };
        if length > most {
            return None;
        }
        let length = length + extra;
        Some(Self {
            kind: PREFIX,
            length,
            address: (long(address).to_bits() & mask(length)).to_be_bytes(),
        })
    }

    /// The address and the length, of its version.
    pub fn parts(&self) -> (IpAddr, u32) {
        let address = Ipv6Addr::from(self.address);
        match address.to_ipv4_mapped() {
            Some(short) if self.length >= 96 => (short.into(), self.length - 96),
            _ => (address.into(), self.length),
        }
    }

    /// `is_near`: whether that address is reached without a router.
    pub fn contains(&self, address: IpAddr, is_near: bool) -> bool {
        match self.kind {
            NEAR => is_near,
            PREFIX => {
                // `::/0` is all of IPv6, not of IPv4.
                let is_long = Ipv6Addr::from(self.address).to_ipv4_mapped().is_none();
                let same = long(address).to_bits() ^ u128::from_be_bytes(self.address);
                is_long == address.is_ipv6() && same & mask(self.length) == 0
            }
            _ => false,
        }
    }
}

fn mask(length: u32) -> u128 {
    u128::MAX
        .checked_shl(128_u32.saturating_sub(length))
        .unwrap_or(0)
}

pub const PORTS: usize = 8;
pub const NETWORKS: usize = 4;

/// What it does not mention can be anything.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rule {
    pub flags: u32,
    pub protocol: u32,
    /// Only with TCP and UDP.
    pub local_ports: [Ports; PORTS],
    pub remote_ports: [Ports; PORTS],
    pub remotes: [Network; NETWORKS],
    /// These two end in a null.
    pub name: [u16; 128],
    /// The full path of the program.
    pub program: [u16; 260],
}

/// Puts a text in its place, which must have room for the null too.
pub fn put(place: &mut [u16], text: &str) -> bool {
    place.fill(0);
    if text.encode_utf16().count() >= place.len() {
        return false;
    }
    for (unit, new) in place.iter_mut().zip(text.encode_utf16()) {
        *unit = new;
    }
    true
}

/// The letters up to the null.
pub fn letters(units: &[u16]) -> impl Iterator<Item = char> + '_ {
    let units = units.iter().copied().take_while(|&unit| unit != 0);
    char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
}

impl Rule {
    pub const EMPTY: Self = Self {
        flags: ENABLED | EVERYWHERE,
        protocol: ANY,
        local_ports: [Ports { first: 0, last: 0 }; PORTS],
        remote_ports: [Ports { first: 0, last: 0 }; PORTS],
        remotes: [Network {
            kind: UNUSED,
            length: 0,
            address: [0; 16],
        }; NETWORKS],
        name: [0; 128],
        program: [0; 260],
    };

    pub fn is(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    pub fn has_ports(protocol: u32) -> bool {
        matches!(protocol, TCP | UDP)
    }

    /// Does it make sense? The kernel does not keep any other.
    pub fn is_valid(&self) -> bool {
        let no_ports = |all: &[Ports]| all.iter().all(|one| one.is_unused());
        let ports = [self.local_ports, self.remote_ports];
        let has_end = |units: &[u16]| units.last() == Some(&0);
        self.flags & !(ENABLED | OUTBOUND | BLOCKS | EVERYWHERE) == 0
            && self.is(EVERYWHERE)
            && self.protocol <= ANY
            && ports.as_flattened().iter().all(|one| one.first <= one.last)
            && (Self::has_ports(self.protocol) || ports.iter().all(|all| no_ports(all)))
            && self
                .remotes
                .iter()
                .all(|one| one.kind <= NEAR && one.length <= 128)
            && self.name[0] != 0
            && has_end(&self.name)
            && has_end(&self.program)
    }

    /// Those that a new disk brings: answering to `ping`, but only to the same network.
    pub fn initial() -> [Self; 2] {
        [
            ("Responder a ping (ICMPv4)", ICMP),
            ("Responder a ping (ICMPv6)", LONG_ICMP),
        ]
        .map(|(name, protocol)| {
            let mut rule = Self::EMPTY;
            rule.protocol = protocol;
            rule.remotes[0] = Network::NEAR;
            put(&mut rule.name, name);
            rule
        })
    }
}

/// Something that has not been let through.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Blocked {
    /// The last time, like those of files.
    pub when: i64,
    /// How many times in a row.
    pub count: u32,
    /// `OUTBOUND` or zero.
    pub flags: u32,
    pub protocol: u32,
    pub reserved: u32,
    pub local: Endpoint,
    pub peer: Endpoint,
    /// It ends in a null. Empty if it was for the system itself.
    pub program: [u16; 260],
}
