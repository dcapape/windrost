//! How a network is protected, and how to ask it to come in (9.4.2.24).

use crate::element::{self, kind};
use alloc::vec::Vec;

const OWNER: [u8; 3] = [0x00, 0x0F, 0xAC];
const MICROSOFT: [u8; 3] = [0x00, 0x50, 0xF2];

/// The ciphers that are known, by their number.
mod cipher {
    /// The one from before AES. It is no longer safe, and is only taken for what the network sends to
    /// everyone: many still use it there so that old devices understand it.
    pub const TKIP: u8 = 2;
    pub const CCMP: u8 = 4;
    /// The one of the orders that are for everyone.
    pub const CMAC: u8 = 6;
}

/// Management frames can be protected, and must be.
const CAN_PROTECT: u16 = 1 << 7;
const MUST_PROTECT: u16 = 1 << 6;

/// How whoever comes in shows that they know the password. The numbers are those of the standard.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Method {
    Password = 2,
    PasswordSha256 = 6,
    Sae = 8,
}

/// What a card can do about how a network is protected. Most can do everything.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Skills {
    /// The messages of WPA3 can go through it.
    pub has_proof: bool,
    /// Nobody knows whether they really do, so they are left for when there is no other way.
    pub doubts_proof: bool,
    /// It protects the management frames.
    pub protects: bool,
}

impl Skills {
    pub const ALL: Self = Self {
        has_proof: true,
        doubts_proof: false,
        protects: true,
    };
}

/// What a network is like for whoever wants to come in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Open,
    /// It asks for a password in one of the ways that are known. The best one of them.
    Password(Method),
    /// It has its name encrypted, but anyone can come in. It is not known how.
    Enhanced,
    /// Each user has their own password or their certificate. It is not known how.
    Company,
    /// WEP, or WPA from before WPA2: they are no longer safe, and are not used.
    Old,
    /// Another way.
    Unknown,
}

/// What an element says.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Security {
    group: u8,
    pairwise: Vec<u8>,
    methods: Vec<u8>,
    abilities: u16,
}

fn read(body: &[u8]) -> Option<Security> {
    let mut rest = body;
    let mut take = |size: usize| {
        let (one, more) = rest.split_at_checked(size)?;
        rest = more;
        Some(one)
    };
    if take(2)? != [1, 0] {
        return None;
    }
    let suite = |suite: &[u8; 4]| {
        let is_known = suite[..3] == OWNER;
        if is_known { suite[3] } else { 0 }
    };
    // What is missing at the end is as usual.
    let mut security = Security {
        group: cipher::CCMP,
        pairwise: [cipher::CCMP].into(),
        methods: [1].into(),
        abilities: 0,
    };
    let Some(group) = take(4) else {
        return Some(security);
    };
    security.group = suite(group.try_into().expect("it has four"));
    for is_method in [false, true] {
        let Some(count) = take(2) else {
            return Some(security);
        };
        let count = usize::from(u16::from_le_bytes([count[0], count[1]]));
        let suites = take(4 * count)?;
        let suites = suites.as_chunks::<4>().0.iter().map(suite).collect();
        match is_method {
            false => security.pairwise = suites,
            true => security.methods = suites,
        }
    }
    if let Some(abilities) = take(2) {
        security.abilities = u16::from_le_bytes([abilities[0], abilities[1]]);
    }
    Some(security)
}

/// What it takes to come into a network, from its elements and what it says that it can do.
pub fn kind_of(elements: &[u8], is_private: bool) -> Kind {
    kind_for(elements, is_private, Skills::ALL)
}

/// The same, with a card that may not be able to do everything.
pub fn kind_for(elements: &[u8], is_private: bool, skills: Skills) -> Kind {
    const COMPANY: [u8; 6] = [1, 3, 5, 11, 12, 13];
    const ENHANCED: u8 = 18;
    let Some(own) = element::find(elements, kind::SECURITY) else {
        let is_old = element::read(elements)
            .filter(|one| one.kind == kind::VENDOR)
            .any(|one| {
                one.body
                    .starts_with(&[MICROSOFT[0], MICROSOFT[1], MICROSOFT[2], 1])
            });
        return match is_old || is_private {
            true => Kind::Old,
            false => Kind::Open,
        };
    };
    let Some(security) = read(own.body) else {
        return Kind::Unknown;
    };
    if !security.pairwise.contains(&cipher::CCMP) {
        let is_old = security.pairwise.contains(&cipher::TKIP);
        return if is_old { Kind::Old } else { Kind::Unknown };
    }
    let has_old_group = security.group == cipher::TKIP;
    let is_known = has_old_group || security.group == cipher::CCMP;
    // The new things do not go with TKIP.
    let cannot_protect = has_old_group || !skills.protects;
    if !is_known || cannot_protect && security.abilities & MUST_PROTECT != 0 {
        return Kind::Unknown;
    }
    let has = |method: Method| {
        let goes = method == Method::Password || !has_old_group;
        goes && security.methods.contains(&(method as u8))
    };
    let mut known = [Method::Sae, Method::PasswordSha256, Method::Password];
    if skills.doubts_proof {
        known.rotate_left(1);
    }
    // WPA3 does not exist without protecting the orders.
    let has_proof = skills.has_proof && skills.protects && security.abilities & CAN_PROTECT != 0;
    let can = |method: &Method| *method != Method::Sae || has_proof;
    if let Some(method) = known.into_iter().filter(can).find(|&method| has(method)) {
        return Kind::Password(method);
    }
    match security
        .methods
        .iter()
        .any(|method| COMPANY.contains(method))
    {
        true => Kind::Company,
        false if security.methods.contains(&ENHANCED) => Kind::Enhanced,
        false => Kind::Unknown,
    }
}

/// Whether the orders of that network are going to be protected, if the card can. With what this computer
/// has asked with, whether it has said that they are.
pub fn is_protected(elements: &[u8]) -> bool {
    let own = element::find(elements, kind::SECURITY).and_then(|own| read(own.body));
    own.is_some_and(|own| own.abilities & CAN_PROTECT != 0 && own.group != cipher::TKIP)
}

/// Whether what that network sends to everyone goes with TKIP. What it sends only to this computer goes
/// with AES anyway.
pub fn has_old_group(elements: &[u8]) -> bool {
    let own = element::find(elements, kind::SECURITY).and_then(|own| read(own.body));
    own.is_some_and(|own| own.group == cipher::TKIP)
}

/// Whether WPA3 is started in the direct way, which the network has to say that it knows.
pub fn is_direct(elements: &[u8]) -> bool {
    const DIRECT: u8 = 1 << 5;
    let more = element::find(elements, kind::MORE_SECURITY);
    more.is_some_and(|more| more.body.first().is_some_and(|first| first & DIRECT != 0))
}

/// The elements with which this computer asks to come in.
pub fn ask(method: Method, elements: &[u8], skills: Skills) -> Vec<u8> {
    let mut body = Vec::from([1, 0]);
    let suite = |body: &mut Vec<u8>, number: u8| {
        body.extend(OWNER);
        body.push(number);
    };
    // That of everyone is the one that the network has, which has to be repeated to it.
    let group = match has_old_group(elements) {
        true => cipher::TKIP,
        false => cipher::CCMP,
    };
    suite(&mut body, group);
    for number in [cipher::CCMP, method as u8] {
        body.extend([1, 0]);
        suite(&mut body, number);
    }
    let is_protected = skills.protects && is_protected(elements);
    let mut abilities = 0;
    if is_protected {
        abilities |= CAN_PROTECT;
    }
    if method == Method::Sae {
        abilities |= MUST_PROTECT;
    }
    body.extend(abilities.to_le_bytes());
    if is_protected {
        // Without any key from before.
        body.extend([0, 0]);
        suite(&mut body, cipher::CMAC);
    }
    let mut asked = Vec::new();
    element::write(&mut asked, kind::SECURITY, &body);
    asked
}
