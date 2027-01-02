//! Who can do what with a file: the identifiers (`SID`) of the accounts and of their groups, and how
//! a list of rules (`ACL`) is read. The kernel applies them, and `kernel32` answers with the same.
//!
//! The formats and the order in which the rules count are in "[MS-DTYP]", from Microsoft's
//! documentation.

use crate::nt::{file, integrity};

/// `S-1-1-0`: everyone.
pub const EVERYONE: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
/// `S-1-3-0`: in what is inherited, whoever owns the new file.
pub const CREATOR_OWNER: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0];
/// `S-1-3-1`: the same with its group.
pub const CREATOR_GROUP: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 3, 1, 0, 0, 0];
/// `S-1-3-4`: if there is a rule for it, the owner has only what it says.
pub const OWNER_RIGHTS: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 3, 4, 0, 0, 0];
/// `S-1-5-4`: those who are in front of the computer.
pub const INTERACTIVE: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 4, 0, 0, 0];
/// `S-1-5-6`: the services.
pub const SERVICE: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 6, 0, 0, 0];
/// `S-1-5-11`: those who have identified themselves.
pub const AUTHENTICATED: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 11, 0, 0, 0];
/// `S-1-5-18`: the system itself.
pub const SYSTEM: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
/// `S-1-5-32-544`: the administrators.
pub const ADMINISTRATORS: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 2, 0, 0];
/// `S-1-5-32-545`: the users.
pub const USERS: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x21, 2, 0, 0];
/// `S-1-5-21-0-0-0-1000`: the user that windrost comes with. The others go after it.
pub const USER: &[u8] = &[
    1, 5, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xE8, 3, 0, 0,
];

/// `S-1-15-2-1`: all the confined programs.
pub const PACKAGES: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 15, 2, 0, 0, 0, 1, 0, 0, 0];
/// `S-1-15-2-2`: all of them, even those that ask to be confined the most.
pub const RESTRICTED_PACKAGES: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 15, 2, 0, 0, 0, 2, 0, 0, 0];
/// `S-1-15-3-1`, `-2` and `-3`: going out to the Internet, being called from it, and the local
/// network.
pub const INTERNET: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 15, 3, 0, 0, 0, 1, 0, 0, 0];
pub const INTERNET_SERVER: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 15, 3, 0, 0, 0, 2, 0, 0, 0];
pub const PRIVATE_NETWORK: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 15, 3, 0, 0, 0, 3, 0, 0, 0];

/// `S-1-5-80-…`, the service that installs Windows: `NT SERVICE\TrustedInstaller`. The folders of the
/// system are its own, so that not even an administrator changes who uses them without taking them
/// first. The numbers come from its name, as those of any service.
pub const INSTALLER: &[u8] = &[
    1, 6, 0, 0, 0, 0, 0, 5, 80, 0, 0, 0, 181, 137, 251, 56, 25, 132, 194, 203, 92, 108, 35, 109,
    87, 0, 119, 110, 192, 2, 100, 135,
];

/// Who can do what with each file of the system: only its owner changes it.
pub const OF_INSTALLER: [(u32, &[u8]); 6] = [
    (ALL, INSTALLER),
    (READ | EXECUTE, ADMINISTRATORS),
    (READ | EXECUTE, SYSTEM),
    (READ | EXECUTE, USERS),
    (READ | EXECUTE, PACKAGES),
    (READ | EXECUTE, RESTRICTED_PACKAGES),
];

/// The groups that every account is in, without anybody putting it there.
pub const IMPLICIT: [&[u8]; 3] = [EVERYONE, INTERACTIVE, AUTHENTICATED];

/// The groups of the user that windrost comes with, as `Identity` wants them: the administrators
/// and the users.
pub const USUAL_GROUPS: &[u8] = &[
    1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 2, 0, 0, // `ADMINISTRATORS`
    1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x21, 2, 0, 0, // `USERS`
];

/// Everything that can be done with a file.
pub const ALL: u32 = 0x1F_01FF;
pub const READ: u32 = 0x12_0089;
pub const WRITE: u32 = 0x12_0116;
pub const EXECUTE: u32 = 0x12_00A0;
/// Reading, writing, executing and deleting, but neither the permissions nor the owner.
pub const MODIFY: u32 = 0x13_01BF;
/// What changes the file. It is what a program of a lower level cannot do.
pub const CHANGES: u32 = file::WRITE_DATA
    | file::APPEND_DATA
    | 0x10
    | file::DELETE_CHILD
    | file::WRITE_ATTRIBUTES
    | file::DELETE
    | file::WRITE_DAC
    | file::WRITE_OWNER;

/// Kinds of rules.
pub const ALLOW: u8 = 0;
pub const DENY: u8 = 1;
/// It does not let nor deny: it says what has to be noted in the security log.
pub const AUDIT: u8 = 2;
pub const LABEL: u8 = 0x11;

/// What a rule extends to.
pub const FILES: u8 = 1;
pub const FOLDERS: u8 = 2;
pub const ONLY_CHILDREN: u8 = 4;
/// It does not count for the folder itself.
pub const ONLY_INHERITED: u8 = 8;
/// It comes from the folder.
pub const INHERITED: u8 = 0x10;

/// When a rule of those of the audit counts: with what has been let, or with what has not.
pub const WHEN_LET: u8 = 0x40;
pub const WHEN_DENIED: u8 = 0x80;

/// The options of a descriptor.
pub const LIST_PRESENT: u16 = 4;
pub const AUDIT_PRESENT: u16 = 0x10;
pub const INHERIT_REQUESTED: u16 = 0x100;
pub const AUTO_INHERITED: u16 = 0x400;
pub const PROTECTED: u16 = 0x1000;
/// The same for the list of the audit.
pub const AUDIT_AUTO_INHERITED: u16 = 0x800;
pub const AUDIT_PROTECTED: u16 = 0x2000;
pub const SELF_RELATIVE: u16 = 0x8000;

/// Which parts of a descriptor are asked for or given.
pub const OWNER_PART: u32 = 1;
pub const GROUP_PART: u32 = 2;
pub const LIST_PART: u32 = 4;
pub const AUDIT_PART: u32 = 8;
pub const LABEL_PART: u32 = 0x10;
pub const PROTECT: u32 = 0x8000_0000;
pub const UNPROTECT: u32 = 0x2000_0000;
pub const PROTECT_AUDIT: u32 = 0x4000_0000;
pub const UNPROTECT_AUDIT: u32 = 0x1000_0000;
/// Only ours: what the list says that is inherited stays, even if the folder gives something else.
pub const AS_IT_IS: u32 = 0x0800_0000;
/// Only ours, and only for the system: the owner that is given also owns what is inside, unless
/// something says otherwise.
pub const OWNS_INSIDE: u32 = 0x0400_0000;

/// The names of what is not an account of this computer, which no user or group can have.
pub const NAMES: [&str; 15] = [
    "Administrators",
    "ALL APPLICATION PACKAGES",
    "ALL RESTRICTED APPLICATION PACKAGES",
    "Authenticated Users",
    "CREATOR GROUP",
    "CREATOR OWNER",
    "Everyone",
    "INTERACTIVE",
    "LOCAL SERVICE",
    "LocalSystem",
    "NETWORK SERVICE",
    "OWNER RIGHTS",
    "SYSTEM",
    "TrustedInstaller",
    "Users",
];

/// What goes before the identifier in a rule: kind, options, size and rights.
pub const RULE: usize = 8;
/// What goes before the rules in a list.
pub const LIST: usize = 8;
const MOST_NUMBERS: u8 = 15;

/// The identifier that some data starts with, if it is whole.
pub fn sid(data: &[u8]) -> Option<&[u8]> {
    let &[1, count @ 0..=MOST_NUMBERS, ..] = data else {
        return None;
    };
    data.get(..8 + count as usize * 4)
}

/// `S-1-16-…`, the identifier of an integrity level.
pub fn level_sid(level: u32) -> [u8; 12] {
    let mut sid = [1, 1, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0];
    sid[8..].copy_from_slice(&level.to_le_bytes());
    sid
}

/// And the other way round.
pub fn level_of(sid: &[u8]) -> Option<u32> {
    let level = u32::from_le_bytes(*sid.last_chunk()?);
    (sid == level_sid(level)).then_some(level)
}

/// A rule of a list.
#[derive(Clone, Copy)]
pub struct Rule<'a> {
    pub kind: u8,
    pub flags: u8,
    pub rights: u32,
    pub who: &'a [u8],
}

impl<'a> Rule<'a> {
    /// The first rule of some data and what goes after it. The identifier of those that have
    /// something else in between is empty.
    fn read(data: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let size = u16::from_le_bytes([*data.get(2)?, *data.get(3)?]) as usize;
        let (rule, rest) = data.split_at_checked(size).filter(|_| size >= RULE)?;
        let who = match rule[0] {
            ALLOW | DENY | AUDIT | LABEL => sid(&rule[RULE..])?,
            _ => &[],
        };
        let rule = Self {
            kind: rule[0],
            flags: rule[1],
            rights: u32::from_le_bytes([rule[4], rule[5], rule[6], rule[7]]),
            who,
        };
        Some((rule, rest))
    }
}

/// The rules that go in a row in some data, up to the first one that is wrong.
#[derive(Clone)]
pub struct Rules<'a>(pub &'a [u8]);

impl<'a> Iterator for Rules<'a> {
    type Item = Rule<'a>;

    fn next(&mut self) -> Option<Rule<'a>> {
        let (rule, rest) = Rule::read(self.0)?;
        self.0 = rest;
        Some(rule)
    }
}

/// The rules of a list, without its header. `None` if it is wrong.
pub fn rules_of(list: &[u8]) -> Option<&[u8]> {
    let short = |at: usize| Some(u16::from_le_bytes([*list.get(at)?, *list.get(at + 1)?]));
    let (size, count) = (short(2)? as usize, short(4)?);
    let all = list.get(LIST..size)?;
    let mut rest = all;
    for _ in 0..count {
        rest = Rule::read(rest)?.1;
    }
    Some(&all[..all.len() - rest.len()])
}

/// The generic rights, as those of the files they stand for.
pub fn map_generic(rights: u32) -> u32 {
    let generic = [
        (file::GENERIC_READ, READ),
        (file::GENERIC_WRITE, WRITE),
        (file::GENERIC_EXECUTE, EXECUTE),
        (file::GENERIC_ALL, ALL),
    ];
    let mut mapped = rights;
    for (bit, meaning) in generic {
        if rights & bit != 0 {
            mapped = mapped & !bit | meaning;
        }
    }
    mapped
}

/// The identifiers that go in a row in some data, up to the first one that is wrong.
#[derive(Clone)]
pub struct Sids<'a>(pub &'a [u8]);

impl<'a> Iterator for Sids<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let sid = sid(self.0)?;
        self.0 = &self.0[sid.len()..];
        Some(sid)
    }
}

/// Who a program acts for: its account, the groups that somebody has put it in, and how much it is
/// trusted.
#[derive(Clone, Copy, Debug)]
pub struct Identity<'a> {
    pub level: u32,
    pub user: &'a [u8],
    /// One after another. Those in `IMPLICIT` are not there.
    pub groups: &'a [u8],
}

impl Identity<'static> {
    /// The user that windrost comes with, at that level.
    pub const fn usual(level: u32) -> Self {
        Self {
            level,
            user: USER,
            groups: USUAL_GROUPS,
        }
    }
}

impl Identity<'_> {
    /// Whether the account is an administrator, even if this program does not act as one.
    pub fn is_administrator(&self) -> bool {
        Sids(self.groups).any(|group| group == ADMINISTRATORS)
    }

    /// Whether it is, or belongs to, `who`. The group of the administrators only counts for allowing
    /// if it acts as one.
    pub fn is(&self, who: &[u8], kind: u8) -> bool {
        match who {
            SYSTEM => self.level >= integrity::SYSTEM,
            ADMINISTRATORS if self.level >= integrity::SYSTEM => true,
            ADMINISTRATORS => {
                self.is_administrator() && (self.level >= integrity::HIGH || kind == DENY)
            }
            who => {
                who == self.user
                    || IMPLICIT.contains(&who)
                    || Sids(self.groups).any(|group| group == who)
            }
        }
    }
}

/// One of the four parts of a descriptor in a single block, from where it starts: owner, group, audit
/// and list.
pub fn part(descriptor: &[u8], index: usize) -> Option<&[u8]> {
    let at = *descriptor.get(4 + index * 4..)?.first_chunk()?;
    match u32::from_le_bytes(at) as usize {
        0 => None,
        at => descriptor.get(at..),
    }
}

/// Whether two descriptors in a single block have the same owner and the same rules. Between a file
/// and a folder, what the rules say about what is inside does not count.
pub fn are_alike(one: &[u8], other: &[u8], are_same_kind: bool) -> bool {
    let is_protected = |data: &[u8]| {
        data.get(3)
            .is_some_and(|high| high & (PROTECTED >> 8) as u8 != 0)
    };
    fn owner(data: &[u8]) -> Option<&[u8]> {
        part(data, 0).and_then(sid)
    }
    if (owner(one), is_protected(one)) != (owner(other), is_protected(other)) {
        return false;
    }
    let (one, other) = match (part(one, 3), part(other, 3)) {
        (None, None) => return true,
        (Some(one), Some(other)) => (one, other),
        _ => return false,
    };
    let (Some(one), Some(other)) = (rules_of(one), rules_of(other)) else {
        return false;
    };
    let told = |rule: &Rule| are_same_kind || rule.flags & ONLY_INHERITED == 0;
    let mask = if are_same_kind { !0 } else { INHERITED };
    let (mut one, mut other) = (Rules(one).filter(told), Rules(other).filter(told));
    loop {
        match (one.next(), other.next()) {
            (None, None) => return true,
            (Some(a), Some(b))
                if (a.kind, a.flags & mask, a.rights, a.who)
                    == (b.kind, b.flags & mask, b.rights, b.who) => {}
            _ => return false,
        }
    }
}

/// Everything that some rules let a program of that account do. Each right is decided by the first
/// rule that mentions it. `map` gives the meaning of the generic ones.
pub fn granted(rules: Rules, owner: &[u8], by: Identity, map: impl Fn(u32) -> u32) -> u32 {
    decide(rules, owner, map, |who, kind| by.is(who, kind))
}

/// Which of those rights, asked for by a program of that account, have to be noted. `is_let`: whether
/// they have been given to it.
pub fn audited(
    rules: Rules,
    by: Identity,
    rights: u32,
    is_let: bool,
    map: impl Fn(u32) -> u32,
) -> u32 {
    let when = if is_let { WHEN_LET } else { WHEN_DENIED };
    let told = rules.filter(|rule| {
        rule.kind == AUDIT
            && rule.flags & when != 0
            && rule.flags & ONLY_INHERITED == 0
            // An administrator is one of them even if it does not act as one, but the system is
            // not the user.
            && by.is(rule.who, DENY)
            && !(rule.who == by.user && by.level >= integrity::SYSTEM)
    });
    told.fold(0, |all, rule| all | map(rule.rights) & rights)
}

/// The same for an account, without any program of it running: the user counts as the administrator
/// that it can become.
pub fn granted_to(rules: Rules, owner: &[u8], who: &[u8], map: impl Fn(u32) -> u32) -> u32 {
    decide(rules, owner, map, |other, kind| belongs(who, other, kind))
}

/// Whether an account is, or belongs to, another one. Everybody is in the first one.
fn belongs(who: &[u8], other: &[u8], kind: u8) -> bool {
    match who {
        _ if who == other || other == EVERYONE => true,
        USER => Identity::usual(integrity::HIGH).is(other, kind),
        SYSTEM => [ADMINISTRATORS, AUTHENTICATED].contains(&other),
        _ => false,
    }
}

fn decide(
    rules: Rules,
    owner: &[u8],
    map: impl Fn(u32) -> u32,
    is_member: impl Fn(&[u8], u8) -> bool,
) -> u32 {
    let (mut allowed, mut denied) = (0, 0);
    let is_owner = is_member(owner, ALLOW);
    let mut limits_owner = false;
    for rule in rules.filter(|rule| rule.flags & ONLY_INHERITED == 0) {
        let is_for_owner = rule.who == OWNER_RIGHTS;
        limits_owner |= is_for_owner;
        if !(is_for_owner && is_owner || is_member(rule.who, rule.kind)) {
            continue;
        }
        match rule.kind {
            ALLOW => allowed |= map(rule.rights) & !denied,
            DENY => denied |= map(rule.rights) & !allowed,
            _ => {}
        }
    }
    if is_owner && !limits_owner {
        // Whoever owns something can always decide who uses it.
        allowed |= file::READ_CONTROL | file::WRITE_DAC;
    }
    allowed
}

/// What a confined program is: its number, whether it asked for being confined the most, how many
/// capabilities it has, its package, and the options and the identifier of each capability.
#[derive(Clone, Copy)]
pub struct Confined<'a>(pub &'a [u8]);

impl<'a> Confined<'a> {
    pub const HEADER: usize = 12;

    fn number_at(&self, at: usize) -> u32 {
        let four = self.0.get(at..).and_then(|rest| rest.first_chunk());
        four.map_or(0, |four| u32::from_le_bytes(*four))
    }

    pub fn number(&self) -> u32 {
        self.number_at(0)
    }

    pub fn is_less(&self) -> bool {
        self.number_at(4) != 0
    }

    pub fn package(&self) -> &'a [u8] {
        self.0.get(Self::HEADER..).and_then(sid).unwrap_or_default()
    }

    /// The identifier and the options of each one.
    pub fn capabilities(&self) -> impl Iterator<Item = (&'a [u8], u32)> + use<'a> {
        let mut rest = self.0.get(Self::HEADER + self.package().len()..);
        core::iter::from_fn(move || {
            let (options, after) = rest?.split_first_chunk()?;
            let who = sid(after)?;
            rest = Some(&after[who.len()..]);
            Some((who, u32::from_le_bytes(*options)))
        })
    }

    /// Whether it has a capability, and it is on.
    pub fn can(&self, capability: &[u8]) -> bool {
        const ENABLED: u32 = 4;
        self.capabilities()
            .any(|(who, options)| who == capability && options & ENABLED != 0)
    }

    /// Whether what a rule says of `who` is for it.
    pub fn is(&self, who: &[u8]) -> bool {
        who == self.package()
            || who == RESTRICTED_PACKAGES
            || who == PACKAGES && !self.is_less()
            || self.can(who)
    }

    /// Everything that some rules let it do. It is besides what they let the user do: both have to
    /// be allowed. Being the owner is worth nothing.
    pub fn granted(&self, rules: Rules, map: impl Fn(u32) -> u32) -> u32 {
        let (mut allowed, mut denied) = (0, 0);
        for rule in rules.filter(|rule| rule.flags & ONLY_INHERITED == 0 && self.is(rule.who)) {
            match rule.kind {
                ALLOW => allowed |= map(rule.rights) & !denied,
                DENY => denied |= map(rule.rights) & !allowed,
                _ => {}
            }
        }
        allowed
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use super::*;
    use alloc::vec::Vec;

    /// `S-1-5-21-0-0-0-1001` and `-1002`: another user, and a group that somebody has made.
    const OTHER: &[u8] = &[
        1, 5, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xE9, 3, 0, 0,
    ];
    const TEAM: &[u8] = &[
        1, 5, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xEA, 3, 0, 0,
    ];

    fn rules(all: &[(u8, u32, &[u8])]) -> Vec<u8> {
        let mut data = Vec::new();
        for (kind, rights, who) in all {
            data.extend([*kind, 0]);
            data.extend(((RULE + who.len()) as u16).to_le_bytes());
            data.extend(rights.to_le_bytes());
            data.extend(*who);
        }
        data
    }

    fn other(level: u32, groups: &[u8]) -> Identity<'_> {
        Identity {
            level,
            user: OTHER,
            groups,
        }
    }

    fn can(list: &[u8], owner: &[u8], by: Identity) -> u32 {
        granted(Rules(list), owner, by, map_generic)
    }

    #[test]
    fn the_usual_groups_are_read() {
        let groups: Vec<_> = Sids(USUAL_GROUPS).collect();
        assert_eq!(groups, [ADMINISTRATORS, USERS]);
    }

    #[test]
    fn what_is_of_one_is_not_of_another() {
        let list = rules(&[(ALLOW, ALL, USER), (ALLOW, ALL, ADMINISTRATORS)]);
        assert_eq!(can(&list, USER, Identity::usual(integrity::MEDIUM)), ALL);
        assert_eq!(can(&list, USER, other(integrity::MEDIUM, USERS)), 0);
        // Being trusted more does not make one an administrator.
        assert_eq!(can(&list, USER, other(integrity::HIGH, USERS)), 0);
    }

    #[test]
    fn administrators_have_to_act_as_such() {
        let list = rules(&[(ALLOW, ALL, ADMINISTRATORS)]);
        let at = |level| can(&list, SYSTEM, other(level, USUAL_GROUPS));
        assert_eq!((at(integrity::MEDIUM), at(integrity::HIGH)), (0, ALL));
        let denied = rules(&[(DENY, ALL, ADMINISTRATORS), (ALLOW, ALL, EVERYONE)]);
        let at = |groups| can(&denied, SYSTEM, other(integrity::MEDIUM, groups));
        assert_eq!((at(USUAL_GROUPS), at(USERS)), (0, ALL));
    }

    #[test]
    fn groups_count() {
        let list = rules(&[(ALLOW, READ, TEAM)]);
        let groups = [USERS, TEAM].concat();
        assert_eq!(can(&list, USER, other(integrity::MEDIUM, &groups)), READ);
        assert_eq!(can(&list, USER, other(integrity::MEDIUM, USERS)), 0);
        let usual = Identity::usual(integrity::MEDIUM);
        assert_eq!(can(&list, SYSTEM, usual), 0);
    }

    #[test]
    fn owners_decide() {
        let none = rules(&[]);
        let decides = file::READ_CONTROL | file::WRITE_DAC;
        assert_eq!(can(&none, OTHER, other(integrity::MEDIUM, USERS)), decides);
        assert_eq!(can(&none, OTHER, Identity::usual(integrity::MEDIUM)), 0);
    }

    #[test]
    fn a_broken_list_of_groups_gives_nothing_more() {
        let groups = [USERS, &ADMINISTRATORS[..9]].concat();
        assert!(!other(integrity::HIGH, &groups).is_administrator());
    }
}
