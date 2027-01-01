//! The permissions of the keys. Each key keeps only what someone has decided for it: its owner,
//! its group and its own rules. What it inherits is worked out each time from the keys above, up to
//! the first one that inherits nothing.
//!
//! As in Windows, `RegSetKeySecurity` only changes that key: those right inside that were inheriting
//! keep what they had, written down. It is `SetSecurityInfo` that passes the changes on.
//!
//! What a key cannot be used for is told by the functions of the program itself, which reads the
//! file of the registry: hiding a value from a program does not protect it from one that reads that
//! file on its own. Writing is different: `regserver.exe` checks it for the programs without the
//! rights of an administrator, which cannot write the file.

use super::transacted::{change_key, with_key};
use super::tree::{Change, Id, TIME_ZONE, Tree, USER, USERS};
use super::{
    ALL_ACCESS, DELETE, READ, Result, SET_VALUE, SYSTEM_SECURITY, WRITE, finish, noted, places,
};
use crate::entries::Whole;
use crate::error;
use crate::security;
use alloc::vec::Vec;
use comun::access::{self, Rule, Rules};
use comun::nt::{file, integrity};
use comun::privilege;

pub const CREATE_SUB_KEY: u32 = 0x4;
const CREATE_LINK: u32 = 0x20;
pub const READ_CONTROL: u32 = file::READ_CONTROL;
pub const WRITE_DAC: u32 = file::WRITE_DAC;
pub const WRITE_OWNER: u32 = file::WRITE_OWNER;
/// Setting values, creating keys and links, deleting it and changing its permissions. The programs
/// that are trusted less than the others cannot do any of it.
const CHANGES: u32 = SET_VALUE | CREATE_SUB_KEY | CREATE_LINK | DELETE | WRITE_DAC | WRITE_OWNER;

const INVALID_ACL: u32 = 1336;
const INVALID_OWNER: u32 = 1307;
const INVALID_DESCRIPTOR: u32 = 1338;
const PRIVILEGE_NOT_HELD: u32 = 1314;

/// `S-1-5-12`, the programs that have been restricted.
const RESTRICTED: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 12, 0, 0, 0];
/// `registryRead`, the capability with which a confined program can read the registry:
/// `S-1-15-3-1024-1065365936-…`.
const CAN_READ: &[u8] = &{
    let numbers: [u32; 10] = [
        3, 1024, 1065365936, 1281604716, 3511738428, 1654721687, 432734479, 3232135806, 4053264122,
        3456934681,
    ];
    let mut sid = [0; 8 + 40];
    (sid[0], sid[1], sid[7]) = (1, 10, 15);
    let mut at = 0;
    while at < 40 {
        sid[8 + at] = numbers[at / 4].to_le_bytes()[at % 4];
        at += 1;
    }
    sid
};

/// The rules of a key, one after another.
#[derive(Clone, Default, PartialEq)]
enum List {
    /// Nobody has decided: those of `builtin`.
    #[default]
    Unset,
    /// There is no list, and that allows everything.
    Everything,
    These(Vec<u8>),
}

/// What someone has decided about a key.
#[derive(Clone, Default, PartialEq)]
pub struct Own {
    /// Who created it, if it is not the usual one: the rules for it do not change with the owner.
    creator: Vec<u8>,
    owner: Vec<u8>,
    group: Vec<u8>,
    list: List,
    /// It inherits nothing, and it says so.
    is_protected: bool,
    /// The list is as it was given: it inherits nothing, and it does not say that it has been worked
    /// out.
    is_exact: bool,
    /// What it inherited is in its own list, and it no longer changes with the key where it is.
    is_kept: bool,
    /// The rules that say what is noted in the security log.
    audit: Vec<u8>,
    /// It does not inherit any of those.
    is_audit_protected: bool,
    /// As `is_kept`, for these.
    is_audit_kept: bool,
}

/// How the permissions of a key are changed.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    /// They are left as they are given, and those of the keys inside do not change.
    Exact,
    /// What the key inherits is added to them, and those inside inherit from it.
    Inherit,
}

/// What a key ends up with.
struct Rights {
    owner: Vec<u8>,
    group: Vec<u8>,
    /// `None` allows everything.
    rules: Option<Vec<u8>>,
    is_protected: bool,
    /// It says that what it inherits has been worked out, and which rules are.
    is_auto: bool,
}

fn rule(kind: u8, flags: u8, rights: u32, who: &[u8]) -> Vec<u8> {
    let mut rule = alloc::vec![kind, flags];
    rule.extend((access::RULE as u16 + who.len() as u16).to_le_bytes());
    rule.extend(rights.to_le_bytes());
    rule.extend(who);
    rule
}

/// The generic rights, as those of the keys they stand for.
fn map(rights: u32) -> u32 {
    let generic = [
        (file::GENERIC_READ, READ),
        (file::GENERIC_WRITE, WRITE),
        (file::GENERIC_EXECUTE, READ),
        (file::GENERIC_ALL, ALL_ACCESS),
    ];
    let given = generic.iter().filter(|(bit, _)| rights & bit != 0);
    given.fold(rights & 0x0FFF_FFFF, |all, (_, meaning)| all | meaning)
}

/// What a key receives from the one where it is. Without `is_auto` they look as if they were its own:
/// this is how Windows does it in a key whose rules do not say that they have been worked out.
fn inherit(rules: &[u8], owner: &[u8], group: &[u8], is_auto: bool) -> Vec<u8> {
    use access::{FILES, FOLDERS, INHERITED, ONLY_CHILDREN, ONLY_INHERITED, WHEN_DENIED, WHEN_LET};
    let mark = if is_auto { INHERITED } else { 0 };
    let mut own = Vec::new();
    for Rule {
        kind,
        flags,
        rights,
        who,
    } in Rules(rules)
    {
        // Those that are only for files do not reach any key.
        if flags & FOLDERS == 0 {
            continue;
        }
        let real = match who {
            access::CREATOR_OWNER => owner,
            access::CREATOR_GROUP => group,
            who => who,
        };
        let goes_on = match flags & ONLY_CHILDREN {
            0 => flags & (FILES | FOLDERS),
            _ => 0,
        };
        // Only those of the audit have them.
        let come = mark | flags & (WHEN_LET | WHEN_DENIED);
        if real == who {
            own.extend(rule(kind, come | goes_on, rights, who));
        } else {
            // Windows leaves out the one that would say again what another one says.
            let says_it = |one: Rule| {
                let is_same =
                    (one.kind, one.who) == (kind, real) && one.flags & ONLY_INHERITED == 0;
                is_same && map(rights) & !map(one.rights) == 0 && kind == access::ALLOW
            };
            if !Rules(&own).any(says_it) {
                own.extend(rule(kind, come, rights, real));
            }
            if goes_on != 0 {
                own.extend(rule(kind, come | ONLY_INHERITED | goes_on, rights, who));
            }
        }
    }
    own
}

/// What a key has if nobody has decided anything: whether it inherits nothing, and its own rules.
/// They are those of Windows.
fn builtin(tree: &Tree, id: Id) -> (bool, Vec<u8>) {
    use access::{ALLOW, FILES, FOLDERS, ONLY_INHERITED};
    let all = |given: &[(u8, u32, &[u8])]| -> Vec<u8> {
        let rules = given.iter();
        let rules = rules.flat_map(|(flags, rights, who)| rule(ALLOW, *flags, *rights, who));
        rules.collect()
    };
    let system = (FOLDERS, ALL_ACCESS, access::SYSTEM);
    let administrators = (FOLDERS, ALL_ACCESS, access::ADMINISTRATORS);
    if id == USER {
        const BOTH: u8 = FILES | FOLDERS;
        let rules = [
            (BOTH, ALL_ACCESS, access::USER),
            (BOTH, ALL_ACCESS, access::SYSTEM),
            (BOTH, ALL_ACCESS, access::ADMINISTRATORS),
            (BOTH, READ, RESTRICTED),
        ];
        return (true, all(&rules));
    }
    if tree.parent(id).is_none() || id == USERS {
        let owner = (FOLDERS | ONLY_INHERITED, ALL_ACCESS, access::CREATOR_OWNER);
        let users = (FOLDERS, READ, access::USERS);
        let packages = (FOLDERS, READ, access::PACKAGES);
        let readers = (FOLDERS, READ, CAN_READ);
        let rules = [users, administrators, system, owner, packages, readers];
        return (true, all(&rules));
    }
    // Whoever uses the computer can choose the time zone.
    if id == TIME_ZONE {
        return (
            false,
            all(&[(FOLDERS, READ | WRITE | DELETE, access::USER)]),
        );
    }
    (false, Vec::new())
}

/// The owner of what has none written down.
fn usual_owner(tree: &Tree, id: Id) -> &'static [u8] {
    let mut at = Some(id);
    while let Some(id) = at {
        if id == USER {
            return access::USER;
        }
        at = tree.parent(id);
    }
    access::ADMINISTRATORS
}

impl Own {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Whether nothing of what is above reaches its list.
    fn is_closed(&self) -> bool {
        self.is_protected || self.is_exact || self.is_kept
    }

    /// What this one has been given by whoever creates it, who has that level. Nothing if it is
    /// what it would have anyway.
    pub fn created(tree: &Tree, parent: Id, level: u32) -> Self {
        let owner = match level >= integrity::HIGH {
            true => access::ADMINISTRATORS,
            false => access::USER,
        };
        // What an administrator creates among what belongs to the user is still of the user.
        match usual_owner(tree, parent) {
            access::ADMINISTRATORS if owner != access::ADMINISTRATORS => Self {
                creator: owner.to_vec(),
                owner: owner.to_vec(),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }

    /// Changes the parts that are given. `level` is that of whoever asks for it.
    pub fn change(&mut self, given: u32, new: &Whole, level: u32, way: Way) -> Result {
        const KNOWN: u32 = access::OWNER_PART
            | access::GROUP_PART
            | access::LIST_PART
            | access::PROTECT
            | access::UNPROTECT
            | access::AUDIT_PART
            | access::PROTECT_AUDIT
            | access::UNPROTECT_AUDIT;
        if given & !KNOWN != 0 {
            // The keys have no level.
            return Err(PRIVILEGE_NOT_HELD);
        }
        let who = |index: usize| {
            let sid = new.parts[index].as_deref().and_then(access::sid);
            sid.map(<[u8]>::to_vec).ok_or(INVALID_OWNER)
        };
        if given & access::OWNER_PART != 0 {
            let owner = who(0)?;
            // Anyone can take things for themselves. Giving them to another is for those who restore
            // copies.
            let is_own = owner == access::USER
                || level >= integrity::HIGH && owner == access::ADMINISTRATORS;
            let can_give =
                || level >= integrity::SYSTEM || crate::privileges::is_on(privilege::RESTORE);
            if !is_own && !can_give() {
                return Err(INVALID_OWNER);
            }
            self.owner = owner;
        }
        if given & access::GROUP_PART != 0 {
            self.group = who(1)?;
        }
        self.change_audit(given, new, way)?;
        if given & access::LIST_PART == 0 {
            return match given & (access::PROTECT | access::UNPROTECT) {
                0 => Ok(()),
                _ => Err(error::INVALID_PARAMETER),
            };
        }
        self.is_protected = new.control & access::PROTECTED != 0 && given & access::UNPROTECT == 0
            || given & access::PROTECT != 0;
        const AUTO: u16 = access::AUTO_INHERITED | access::INHERIT_REQUESTED;
        let mut inherits = match way {
            // It only says so if both are given.
            Way::Exact => new.control & AUTO == AUTO,
            Way::Inherit => given & access::UNPROTECT != 0 || new.control & AUTO != 0,
        };
        let list = new.parts[3].as_ref();
        self.list = match list.filter(|_| new.control & access::LIST_PRESENT != 0) {
            None => List::Everything,
            Some(list) => {
                let mut kept = Vec::new();
                for given in Rules(access::rules_of(list).ok_or(INVALID_ACL)?) {
                    if !matches!(given.kind, access::ALLOW | access::DENY) {
                        return Err(error::NOT_SUPPORTED);
                    }
                    let mut flags = given.flags;
                    if way == Way::Inherit {
                        // What it inherits is worked out each time.
                        if flags & access::INHERITED != 0 && !self.is_protected {
                            inherits = true;
                            continue;
                        }
                        flags &= !access::INHERITED;
                    }
                    kept.extend(rule(given.kind, flags, map(given.rights), given.who));
                }
                List::These(kept)
            }
        };
        self.is_exact = !inherits;
        self.is_kept = inherits && way == Way::Exact && !self.is_protected;
        Ok(())
    }

    fn change_audit(&mut self, given: u32, new: &Whole, way: Way) -> Result {
        if given & access::AUDIT_PART == 0 {
            return match given & (access::PROTECT_AUDIT | access::UNPROTECT_AUDIT) {
                0 => Ok(()),
                _ => Err(error::INVALID_PARAMETER),
            };
        }
        self.is_audit_protected = new.control & access::AUDIT_PROTECTED != 0
            && given & access::UNPROTECT_AUDIT == 0
            || given & access::PROTECT_AUDIT != 0;
        self.is_audit_kept = way == Way::Exact && !self.is_audit_protected;
        self.audit = Vec::new();
        let list = new.parts[2].as_ref();
        let list = list.filter(|_| new.control & access::AUDIT_PRESENT != 0);
        let rules = list.map(|list| access::rules_of(list).ok_or(INVALID_ACL));
        for given in Rules(rules.transpose()?.unwrap_or_default()) {
            match given.kind {
                access::AUDIT => {}
                access::LABEL => continue,
                _ => return Err(error::NOT_SUPPORTED),
            }
            let mut flags = given.flags;
            if way == Way::Inherit {
                // What it inherits is worked out each time.
                if flags & access::INHERITED != 0 && !self.is_audit_protected {
                    continue;
                }
                flags &= !access::INHERITED;
            }
            let rights = map(given.rights);
            self.audit
                .extend(rule(given.kind, flags, rights, given.who));
        }
        Ok(())
    }

    /// If its rules are none and it only inherits, it is as if nobody had decided anything.
    pub fn simplify(&mut self, tree: &Tree, id: Id) {
        let is_plain = matches!(&self.list, List::These(rules) if rules.is_empty())
            && !self.is_closed()
            && builtin(tree, id) == (false, Vec::new());
        if is_plain {
            self.list = List::Unset;
        }
    }

    /// Whether they are the rights that whoever changes one for the other needs.
    pub fn needed(&self, new: &Self) -> u32 {
        let mut needed = 0;
        // Who created it does not change.
        if (&self.creator, &self.owner, &self.group) != (&new.creator, &new.owner, &new.group) {
            needed |= WRITE_OWNER;
        }
        let list = |own: &Self| {
            (
                own.list.clone(),
                [own.is_protected, own.is_exact, own.is_kept],
            )
        };
        if list(self) != list(new) {
            needed |= WRITE_DAC;
        }
        let audit = |own: &Self| {
            let state = [own.is_audit_protected, own.is_audit_kept];
            (own.audit.clone(), state)
        };
        if audit(self) != audit(new) {
            needed |= SYSTEM_SECURITY;
        }
        needed
    }

    /// Whether someone who is not an administrator can say that the owner is this one.
    pub fn is_owner_allowed(&self, old: &Self) -> bool {
        let is_allowed = |own: &[u8], old: &[u8]| own == old || own == access::USER;
        is_allowed(&self.owner, &old.owner) && is_allowed(&self.creator, &old.creator)
    }
}

// --- How it is written ---

const HAS_LIST: u8 = 1;
const IS_EVERYTHING: u8 = 2;
const IS_PROTECTED: u8 = 4;
const IS_EXACT: u8 = 8;
const HAS_AUDIT: u8 = 16;
const IS_AUDIT_PROTECTED: u8 = 32;
const IS_KEPT: u8 = 64;
const IS_AUDIT_KEPT: u8 = 128;

impl Own {
    pub fn encode(&self) -> Vec<u8> {
        let (list, rules) = match &self.list {
            List::Unset => (0, &[][..]),
            List::Everything => (IS_EVERYTHING, &[][..]),
            List::These(rules) => (HAS_LIST, &rules[..]),
        };
        let flag = |is, flag| if is { flag } else { 0 };
        let mut data = alloc::vec![
            list | flag(self.is_protected, IS_PROTECTED)
                | flag(self.is_exact, IS_EXACT)
                | flag(!self.audit.is_empty(), HAS_AUDIT)
                | flag(self.is_audit_protected, IS_AUDIT_PROTECTED)
                | flag(self.is_kept, IS_KEPT)
                | flag(self.is_audit_kept, IS_AUDIT_KEPT)
        ];
        for part in [&self.creator, &self.owner, &self.group] {
            data.push(part.len() as u8);
            data.extend(part);
        }
        if !self.audit.is_empty() {
            data.extend((self.audit.len() as u16).to_le_bytes());
            data.extend(&self.audit);
        }
        data.extend(rules);
        data
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        let (&flags, mut rest) = data.split_first()?;
        let mut who = || -> Option<Vec<u8>> {
            let (&size, more) = rest.split_first()?;
            let (part, more) = more.split_at_checked(size as usize)?;
            rest = more;
            (part.is_empty() || access::sid(part) == Some(part)).then(|| part.to_vec())
        };
        let (creator, owner, group) = (who()?, who()?, who()?);
        let mut audit = &[][..];
        if flags & HAS_AUDIT != 0 {
            let (size, more) = rest.split_first_chunk()?;
            (audit, rest) = more.split_at_checked(u16::from_le_bytes(*size) as usize)?;
        }
        // Only whole rules, one after another.
        let is_whole = |rules: &[u8]| {
            let size: usize = Rules(rules).map(|one| access::RULE + one.who.len()).sum();
            size == rules.len() && size <= u16::MAX as usize - access::LIST
        };
        if !is_whole(audit) || !is_whole(rest) {
            return None;
        }
        Some(Self {
            creator,
            owner,
            group,
            list: match flags & (HAS_LIST | IS_EVERYTHING) {
                0 => List::Unset,
                HAS_LIST => List::These(rest.to_vec()),
                _ => List::Everything,
            },
            is_protected: flags & IS_PROTECTED != 0,
            is_exact: flags & IS_EXACT != 0,
            audit: audit.to_vec(),
            is_audit_protected: flags & IS_AUDIT_PROTECTED != 0,
            is_kept: flags & IS_KEPT != 0,
            is_audit_kept: flags & IS_AUDIT_KEPT != 0,
        })
    }
}

// --- What a key ends up with ---

fn rights_of(tree: &Tree, id: Id) -> Rights {
    /// After this many in a row with nothing of their own, they all have the same.
    const SAME: usize = 2;
    let id = tree.actual(id);
    let none = Own::default();
    let own_of = |id: Id| tree.get(id).map_or(&none, |key| &key.security);
    // From the key up to the first one that inherits nothing.
    let mut path = Vec::new();
    let mut at = Some(id);
    while let Some(next) = at {
        path.push(next);
        let own = own_of(next);
        let is_first = match own.list {
            List::Unset => builtin(tree, next).0,
            List::Everything => true,
            List::These(_) => own.is_closed(),
        };
        at = tree.parent(next).filter(|_| !is_first);
    }
    let usual = usual_owner(tree, id);
    let mut above: Option<Vec<u8>> = Some(Vec::new());
    let mut is_auto = true;
    let mut plain = 0;
    let mut found = None;
    for (index, &next) in path.iter().enumerate().rev() {
        let own = own_of(next);
        let (is_protected, first) = match &own.list {
            List::Unset => {
                let (is_protected, rules) = builtin(tree, next);
                // Those of the user do not say it in Windows either, nor the ones inside then.
                is_auto = next != USER && (is_auto || is_protected);
                (is_protected, Some(rules))
            }
            List::Everything => (own.is_protected, None),
            List::These(rules) => (own.is_protected, Some(rules.clone())),
        };
        if own.list != List::Unset {
            is_auto = !own.is_exact;
        }
        let is_plain = own.is_default() && first.as_ref().is_some_and(Vec::is_empty);
        plain = if is_plain { plain + 1 } else { 0 };
        if plain > SAME && index != 0 {
            continue;
        }
        let or = |own: &[u8], other: &[u8]| match own.is_empty() {
            true => other.to_vec(),
            false => own.to_vec(),
        };
        let owner = or(&own.owner, usual);
        let creator = or(&own.creator, usual);
        let group = or(&own.group, &owner);
        let rules = first.map(|mut rules| {
            if !is_protected && !own.is_closed() {
                match &above {
                    Some(from) => rules.extend(inherit(from, &creator, &group, is_auto)),
                    // The one above lets everyone do everything, and gives nothing: what Windows
                    // gives to what a program creates.
                    None if rules.is_empty() => {
                        for who in [access::SYSTEM, access::ADMINISTRATORS, &owner[..]] {
                            rules.extend(rule(access::ALLOW, 0, ALL_ACCESS, who));
                        }
                    }
                    None => {}
                }
            }
            rules
        });
        above.clone_from(&rules);
        found = Some(Rights {
            owner,
            group,
            rules,
            is_protected,
            is_auto,
        });
    }
    found.unwrap_or(Rights {
        owner: usual.to_vec(),
        group: usual.to_vec(),
        rules: Some(Vec::new()),
        is_protected: true,
        is_auto: true,
    })
}

/// The rules of the audit that a key ends up with. Almost never there are any.
fn audit_of(tree: &Tree, id: Id) -> Vec<u8> {
    let mut path = Vec::new();
    let mut at = Some(tree.actual(id));
    let mut has_some = false;
    while let Some(key) = at.and_then(|id| tree.get(id)) {
        let own = &key.security;
        has_some |= !own.audit.is_empty();
        path.push(own);
        at = at.and_then(|id| tree.parent(id));
        if own.is_audit_protected || own.is_audit_kept {
            break;
        }
    }
    if !has_some {
        return Vec::new();
    }
    let usual = usual_owner(tree, tree.actual(id));
    path.iter().rev().fold(Vec::new(), |above, own| {
        let mut rules = own.audit.clone();
        let creator = if own.creator.is_empty() {
            usual
        } else {
            &own.creator[..]
        };
        rules.extend(inherit(&above, creator, usual, true));
        rules
    })
}

/// Which of those rights have to be noted, if a program of that level asks for them.
pub fn audited(tree: &Tree, id: Id, level: u32, rights: u32, is_let: bool) -> u32 {
    match audit_of(tree, id) {
        rules if rules.is_empty() => 0,
        rules => access::audited(Rules(&rules), level, rights, is_let, map),
    }
}

/// Fails if this program cannot see nor change what is noted. With the keys, Windows does not say that
/// it is for lack of the privilege.
pub fn need_audit() -> Result {
    match crate::privileges::is_on(privilege::SECURITY) {
        true => Ok(()),
        false => Err(error::ACCESS_DENIED),
    }
}

/// Everything that a program of that level can do with a key.
pub fn granted(tree: &Tree, id: Id, level: u32) -> u32 {
    // The system would get around it anyway, and that way nobody can lock it out.
    if level >= integrity::SYSTEM {
        return ALL_ACCESS;
    }
    let own = rights_of(tree, id);
    let mut granted = match &own.rules {
        None => ALL_ACCESS,
        Some(rules) => access::granted(Rules(rules), &own.owner, level, map),
    };
    // An administrator can always make something theirs, and then decide who uses it. They have to say
    // that they want to.
    let can_take = || crate::privileges::is_on(privilege::TAKE_OWNERSHIP);
    if level >= integrity::HIGH && granted & WRITE_OWNER == 0 && can_take() {
        granted |= WRITE_OWNER;
    }
    if level < integrity::MEDIUM {
        granted &= !CHANGES;
    }
    granted
}

/// Fails if this program cannot do all that with it.
pub fn need(tree: &Tree, id: Id, access: u32) -> Result {
    if access & SYSTEM_SECURITY != 0 {
        need_audit()?;
    }
    match access & !SYSTEM_SECURITY & !granted(tree, id, security::level()) {
        0 => Ok(()),
        _ => {
            noted::used(tree, id, access, None);
            Err(error::ACCESS_DENIED)
        }
    }
}

/// The parts that are asked for, in a single block.
pub fn describe(tree: &Tree, id: Id, wanted: u32) -> Vec<u8> {
    let own = rights_of(tree, id);
    let mut control = access::LIST_PRESENT;
    if own.is_protected {
        control |= access::PROTECTED;
    }
    if own.is_auto {
        control |= access::AUTO_INHERITED;
    }
    let list = |rules: Vec<u8>| {
        const REVISION: u16 = 2;
        let size = (access::LIST + rules.len()) as u16;
        let header = [REVISION, size, Rules(&rules).count() as u16, 0];
        let mut list: Vec<u8> = header.iter().flat_map(|part| part.to_le_bytes()).collect();
        list.extend(rules);
        list
    };
    let mut audit = None;
    if wanted & access::AUDIT_PART != 0 {
        let is_protected = tree
            .get(tree.actual(id))
            .is_some_and(|key| key.security.is_audit_protected);
        control |= match is_protected {
            true => access::AUDIT_PROTECTED,
            false => access::AUDIT_AUTO_INHERITED,
        };
        audit = Some(audit_of(tree, id)).filter(|rules| !rules.is_empty());
        if audit.is_some() {
            control |= access::AUDIT_PRESENT;
        }
    }
    let whole = Whole {
        control,
        parts: [
            Some(own.owner),
            Some(own.group),
            audit.map(list),
            own.rules.map(list),
        ],
    };
    whole.keep(wanted).bytes()
}

// --- The functions ---

/// What the descriptor of a key is asked for has to have.
pub fn needed_for(given: u32) -> u32 {
    let mut needed = 0;
    if given & access::LIST_PART != 0 {
        needed |= WRITE_DAC;
    }
    if given & (access::OWNER_PART | access::GROUP_PART) != 0 {
        needed |= WRITE_OWNER;
    }
    if given & access::AUDIT_PART != 0 {
        needed |= SYSTEM_SECURITY;
    }
    needed
}

/// The parts of the descriptor of an open key.
pub fn read(key: u64, wanted: u32) -> Result<Vec<u8>> {
    with_key(key, |store| {
        let audit = match wanted & access::AUDIT_PART {
            0 => 0,
            _ => SYSTEM_SECURITY,
        };
        let places = places(&store.tree, key, READ_CONTROL | audit)?;
        Ok(describe(&store.tree, places[0], wanted))
    })
}

/// What a key has to have so that nothing changes in it when the one where it is does. `None` if it
/// inherits nothing of those parts.
pub fn kept(tree: &Tree, id: Id, parts: u32) -> Option<Own> {
    let own = &tree.get(id)?.security;
    let mut new = own.clone();
    if parts & access::LIST_PART != 0 && own.list != List::Everything && !own.is_closed() {
        let rights = rights_of(tree, id);
        if let Some(rules) = rights.rules.filter(|_| !rights.is_protected) {
            new.list = List::These(rules);
            new.is_exact = !rights.is_auto;
            new.is_kept = rights.is_auto;
        }
    }
    let is_audit = parts & access::AUDIT_PART != 0;
    if is_audit && !own.is_audit_protected && !own.is_audit_kept {
        new.audit = audit_of(tree, id);
        new.is_audit_kept = true;
    }
    (new != *own).then_some(new)
}

/// Makes what is inside a key inherit from it again, except for what is protected and what whoever has
/// that level cannot change.
fn pass_on(tree: &Tree, id: Id, parts: u32, level: u32, changes: &mut Vec<Change>) {
    let children = tree.get(id).map(|key| &key.children[..]);
    for &child in children.unwrap_or_default() {
        let Some(key) = tree.get(child) else { continue };
        let own = &key.security;
        let mut left = parts;
        let is_fixed = own.list == List::Unset && builtin(tree, child).0;
        if own.is_protected || own.list == List::Everything || is_fixed {
            left &= !access::LIST_PART;
        }
        if own.is_audit_protected {
            left &= !access::AUDIT_PART;
        }
        if left == 0 {
            continue;
        }
        let mut new = own.clone();
        let only_own = |rules: &[u8]| -> Vec<u8> {
            let rules = Rules(rules).filter(|one| one.flags & access::INHERITED == 0);
            rules
                .flat_map(|one| rule(one.kind, one.flags, one.rights, one.who))
                .collect()
        };
        if left & access::LIST_PART != 0
            && own.is_closed()
            && let List::These(rules) = &own.list
        {
            new.list = List::These(only_own(rules));
            (new.is_exact, new.is_kept) = (false, false);
        }
        if left & access::AUDIT_PART != 0 && own.is_audit_kept {
            new.audit = only_own(&own.audit);
            new.is_audit_kept = false;
        }
        new.simplify(tree, child);
        if new != *own {
            let needed = own.needed(&new) & !SYSTEM_SECURITY;
            if granted(tree, child, level) & needed != needed {
                continue;
            }
            changes.push(Change::Protect(child, new));
        }
        pass_on(tree, child, left, level, changes);
    }
}

/// Changes them.
pub fn write(key: u64, given: u32, new: &Whole, way: Way) -> Result {
    let level = security::level();
    change_key(key, |store| {
        let id = places(&store.tree, key, needed_for(given))?[0];
        let id = store.tree.actual(id);
        let old = &store.tree.get(id).ok_or(super::KEY_DELETED)?.security;
        let mut own = old.clone();
        own.change(given, new, level, way)?;
        own.simplify(&store.tree, id);
        let parts = given & (access::LIST_PART | access::AUDIT_PART);
        let mut changes = Vec::new();
        if own != *old {
            if way == Way::Exact && parts != 0 {
                let children = store.tree.get(id).map(|key| &key.children[..]);
                let children = children.unwrap_or_default().iter();
                changes.extend(children.filter_map(|&child| {
                    kept(&store.tree, child, parts).map(|own| Change::Protect(child, own))
                }));
            }
            changes.push(Change::Protect(id, own));
        }
        if way == Way::Inherit && parts != 0 {
            pass_on(&store.tree, id, parts, level, &mut changes);
        }
        match changes.is_empty() {
            true => Ok(()),
            false => store.commit(changes),
        }
    })
}

/// What `SECURITY_ATTRIBUTES` says for a new key.
pub unsafe fn requested(attributes: u64) -> Result<Option<Whole>> {
    if attributes == 0 {
        return Ok(None);
    }
    // SAFETY: the caller guarantees it: its size, the descriptor and whether it is inherited.
    unsafe {
        let descriptor = (attributes as *const u64).add(1).read_unaligned() as *const u8;
        if descriptor.is_null() {
            return Ok(None);
        }
        Whole::read(descriptor).map(Some).ok_or(INVALID_DESCRIPTOR)
    }
}

/// The permissions that a key is created with. `None` if they are those it would have anyway.
pub fn for_new(tree: &Tree, parent: Id, asked: Option<&Whole>) -> Result<Option<Own>> {
    let level = security::level();
    let mut own = Own::created(tree, parent, level);
    if let Some(asked) = asked {
        let mut given = 0;
        for (index, part) in [(0, access::OWNER_PART), (1, access::GROUP_PART)] {
            if asked.parts[index].is_some() {
                given |= part;
            }
        }
        // Without a list, it is as if it was not mentioned; an empty place for one allows everything.
        if asked.control & access::LIST_PRESENT != 0 {
            given |= access::LIST_PART;
        }
        if asked.control & access::AUDIT_PRESENT != 0 && asked.parts[2].is_some() {
            need_audit()?;
            given |= access::AUDIT_PART;
        }
        own.change(given, asked, level, Way::Exact)?;
    }
    Ok((!own.is_default()).then_some(own))
}

/// Whether it is an open key, or one of those that always are.
pub fn is_key(key: u64) -> bool {
    super::predefined(key).is_some() || super::HANDLES.lock().open.contains_key(&key)
}

/// Opens a key by the name that the functions of permissions use: `MACHINE\SOFTWARE\…`. `view` is
/// the one of 32 bits, or zero.
pub fn open_named(name: &[u16], access: u32, view: u32) -> Result<u64> {
    const SLASH: u16 = b'\\' as u16;
    let name = match name {
        // That of another computer, which can only be this one.
        [SLASH, SLASH, ..] => return Err(error::NOT_SUPPORTED),
        name => name,
    };
    let end = name.iter().position(|&c| c == SLASH).unwrap_or(name.len());
    let (root, path) = (&name[..end], name.get(end + 1..).unwrap_or_default());
    let roots: [(&str, u64); 8] = [
        ("CLASSES_ROOT", 0x8000_0000),
        ("CURRENT_USER", 0x8000_0001),
        ("MACHINE", 0x8000_0002),
        ("USERS", 0x8000_0003),
        ("HKEY_CLASSES_ROOT", 0x8000_0000),
        ("HKEY_CURRENT_USER", 0x8000_0001),
        ("HKEY_LOCAL_MACHINE", 0x8000_0002),
        ("HKEY_USERS", 0x8000_0003),
    ];
    let is_it = |text: &str| {
        let text: Vec<u16> = text.encode_utf16().collect();
        super::tree::same(&text, root)
    };
    let root = roots.iter().find(|(name, _)| is_it(name));
    let (_, root) = root.ok_or(error::INVALID_PARAMETER)?;
    let mut path = path.to_vec();
    path.push(0);
    let mut key = 0;
    // SAFETY: the path ends in a null.
    match unsafe { super::RegOpenKeyExW(*root, path.as_ptr(), 0, access | view, &mut key) } {
        0 => Ok(key),
        code => Err(code),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetKeySecurity(
    key: u64,
    given: u32,
    descriptor: *const u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    match unsafe { Whole::read(descriptor) } {
        Some(new) => finish(write(key, given, &new, Way::Exact)),
        None => INVALID_DESCRIPTOR,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegGetKeySecurity(
    key: u64,
    wanted: u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let data = match read(key, wanted) {
        Ok(data) => data,
        Err(code) => return code,
    };
    // SAFETY: the caller guarantees the room that it says there is.
    unsafe {
        let room = size.replace(data.len() as u32) as usize;
        if target.is_null() || room < data.len() {
            return error::INSUFFICIENT_BUFFER;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    0
}
