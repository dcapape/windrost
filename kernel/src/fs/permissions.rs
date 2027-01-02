//! Who can do what with each file of `C:`. FAT has no room for it, and on NTFS it is done in the same
//! way, so that both do the same: it goes in a separate file, in the folder of the guardian, which only the system can open. Only what someone has decided is
//! written there: each path with its own rules, its owner and its level. What a file inherits is not
//! copied, but worked out when it is needed, by walking the path from the root. The exception is what
//! has been moved from a folder that gave something else: as in Windows, it keeps what it inherited
//! there (`Brought`) until someone changes its rules or those of a folder where it is now.
//!
//! Where nobody has decided anything, the rules are those of `builtin`, which say with permissions
//! what `security::may_change` does without looking at any list: that is all that is done as long as
//! nobody has changed anything in the path, so it costs nothing. The exception is who can change the
//! permissions of the folders of the installer, which does look at them.
//!
//! That is also only enough for the user that windrost comes with: the others always go through the
//! whole of it. And as it is not written down who creates each file, what the others create is noted
//! here. A folder says it for everything that is inside, so their files do not fill the list.
//!
//! A file with several names has the same of its own in all of them, but may inherit something
//! different in each one. Only what all of them allow can be done with it (see `Files::check`), so
//! that one more name never opens what another one closes.
//!
//! Other systems do not know that file. For them, on NTFS each file also has its whole security in the
//! disk (see `mirror.rs`), but what counts here is this.
//!
//! The file is a list of changes, to which each new one is added at the end. As its size is in the
//! folder, which goes through the journal, a power cut either leaves a change whole or removes it.
//! When most of it is old, it is written again.

use super::fat;
use super::{Entry, Result, Volume};
use crate::println;
use crate::security;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use comun::access::{self, Identity, Rule, Rules};
use comun::nt::{Status, file, integrity};

const MAGIC: &[u8; 8] = b"MIOSPER1";
/// Where it is, from the root.
const FOLDERS: [&str; 2] = ["Windows", "keeper"];
const NAME: &str = "permissions";
/// Everything that a descriptor has.
pub const ALL_PARTS: u32 = access::OWNER_PART
    | access::GROUP_PART
    | access::LIST_PART
    | access::AUDIT_PART
    | access::LABEL_PART;
const NEW_NAME: &str = "permissions.new";
/// Below this, it is not worth writing it again.
const SMALL: u64 = 64 << 10;
/// What fits in a change.
const MOST: usize = u16::MAX as usize;

const SET: u8 = 1;
/// Forgets a path and what is inside.
const FORGET: u8 = 2;
/// The same as before for the new path, and then what the old one had goes to it.
const MOVE: u8 = 3;

/// The rules of a file, one after another.
#[derive(Clone, Default, PartialEq)]
enum List {
    /// Nobody has decided: those of `builtin`.
    #[default]
    Unset,
    /// There is no list, and that allows everything.
    Everything,
    These(Vec<u8>),
}

/// What someone has decided about a file.
#[derive(Clone, Default, PartialEq)]
struct Own {
    owner: Vec<u8>,
    group: Vec<u8>,
    /// The rule with its level, or empty.
    label: Vec<u8>,
    list: List,
    /// It inherits nothing, and it says so.
    is_protected: bool,
    /// It inherits nothing because whoever gave the list did not mention it.
    is_exact: bool,
    /// The rules that say what is noted in the security log.
    audit: Vec<u8>,
    /// It does not inherit any of those.
    is_audit_protected: bool,
    brought: Option<Brought>,
    /// Whose is what is inside it, if nobody has given it to anyone. Empty if it says nothing.
    inside: Vec<u8>,
}

/// What something that has been moved inherited where it was, instead of what its folder gives now.
#[derive(Clone, Default, PartialEq)]
struct Brought {
    /// `None` if it is no longer known: what its folder gives.
    rules: Option<Vec<u8>>,
    label: Option<Vec<u8>>,
    audit: Option<Vec<u8>>,
    /// Whose is what is inside it, if nobody has given it to anyone.
    owner: Vec<u8>,
}

/// What a file ends up with.
#[derive(Clone, PartialEq)]
struct Whole {
    owner: Vec<u8>,
    group: Vec<u8>,
    label: Vec<u8>,
    /// `None` allows everything.
    rules: Option<Vec<u8>>,
    is_protected: bool,
    is_exact: bool,
    audit: Vec<u8>,
    is_audit_protected: bool,
    /// Whose is what is inside it, if it is not what its path says.
    owner_inside: Option<Vec<u8>>,
}

impl Whole {
    /// Whose is what is inside it, if nobody has given it to anyone.
    fn owner_of_inside(&self, path: &str) -> Vec<u8> {
        let usual = || security::owner_of(security::Place::Common, path).to_vec();
        self.owner_inside.clone().unwrap_or_else(usual)
    }

    /// Whether it says the same, without counting whose is what is inside.
    fn is_as(&self, other: &Self) -> bool {
        let of_itself = |whole: &Self| Self {
            owner_inside: None,
            ..whole.clone()
        };
        of_itself(self) == of_itself(other)
    }

    /// Everything that its own rules and its level let a program of that account do.
    fn granted(&self, by: Identity, confined: Option<access::Confined>) -> u32 {
        const NOT_UP: u32 = 1;
        const NOT_READ: u32 = 2;
        const NOT_RUN: u32 = 4;
        let mut granted = match &self.rules {
            // A list that lets everybody in was not made for them.
            None if confined.is_some() => 0,
            None => access::ALL,
            Some(rules) => {
                let map = access::map_generic;
                let own = access::granted(Rules(rules), &self.owner, by, map);
                confined.map_or(own, |confined| own & confined.granted(Rules(rules), map))
            }
        };
        if by.level >= integrity::HIGH {
            // An administrator can always make something theirs, and then decide who uses it.
            granted |= file::WRITE_OWNER;
        }
        let label = Rules(&self.label).next();
        let label = label.filter(|label| label.flags & access::ONLY_INHERITED == 0);
        let (needed, policy) = label.map_or((integrity::MEDIUM, NOT_UP), |label| {
            let level = access::level_of(label.who);
            (level.unwrap_or(integrity::MEDIUM), label.rights)
        });
        if by.level < needed {
            for (rule, rights) in [
                (NOT_UP, access::CHANGES),
                (NOT_READ, file::READ_DATA | file::READ_CONTROL),
                (NOT_RUN, file::EXECUTE),
            ] {
                if policy & rule != 0 {
                    granted &= !rights;
                }
            }
        }
        granted
    }
}

pub struct Permissions {
    /// By path, in lowercase and without the drive. That of the root is empty.
    table: BTreeMap<String, Own>,
    /// How many of them say something about what is noted.
    audited: usize,
    /// How large the file was the last time that it was written whole.
    compact: u64,
    /// Part of the file could not be read: nothing can be added after it.
    is_broken: bool,
    /// Some path has got back what it had.
    has_rescued: bool,
}

fn rule(kind: u8, flags: u8, rights: u32, who: &[u8]) -> Vec<u8> {
    let mut rule = alloc::vec![kind, flags];
    rule.extend((access::RULE as u16 + who.len() as u16).to_le_bytes());
    rule.extend(rights.to_le_bytes());
    rule.extend(who);
    rule
}

/// The paths in the table end neither in a backslash nor in uppercase.
pub fn key(path: &str) -> String {
    path.trim_end_matches('\\').to_lowercase()
}

/// The path itself and what is inside it.
pub fn is_within(folder: &str, path: &str) -> bool {
    let rest = path.strip_prefix(folder);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// The folder where something is.
fn parent(path: &str) -> &str {
    path.rfind('\\').map_or("", |at| &path[..at])
}

/// What a path has if nobody has decided anything: whether it inherits, and its own rules.
fn builtin(path: &str, place: security::Place) -> (bool, Vec<u8>) {
    use access::{
        ADMINISTRATORS, ALL, ALLOW, AUTHENTICATED, CREATOR_OWNER, EXECUTE, FILES, FOLDERS,
        INSTALLER, MODIFY, ONLY_INHERITED, PACKAGES, READ, RESTRICTED_PACKAGES, SYSTEM, USER,
        USERS,
    };
    use security::Place;
    const INSIDE: u8 = FILES | FOLDERS;
    const ONLY_INSIDE: u8 = INSIDE | ONLY_INHERITED;
    const ADD_FILES: u32 = file::WRITE_DATA;
    const ADD_FOLDERS: u32 = file::APPEND_DATA;
    let own: &[(u8, u32, &[u8])] = match place {
        Place::Kept => &[(INSIDE, ALL, SYSTEM)],
        Place::OfKeeper => &[
            (0, ALL, SYSTEM),
            (0, READ | EXECUTE, ADMINISTRATORS),
            (0, READ | EXECUTE, USERS),
            (0, READ | EXECUTE, PACKAGES),
            (0, READ | EXECUTE, RESTRICTED_PACKAGES),
        ],
        // The administrators can put things in them and change what is inside, but not who uses them.
        Place::Installer => &[
            (0, ALL, INSTALLER),
            (FOLDERS | ONLY_INHERITED, ALL, INSTALLER),
            (0, MODIFY, SYSTEM),
            (ONLY_INSIDE, ALL, SYSTEM),
            (0, MODIFY, ADMINISTRATORS),
            (ONLY_INSIDE, ALL, ADMINISTRATORS),
            (INSIDE, READ | EXECUTE, USERS),
            (INSIDE, READ | EXECUTE, PACKAGES),
            (INSIDE, READ | EXECUTE, RESTRICTED_PACKAGES),
        ],
        Place::Installed => {
            let own = access::OF_INSTALLER.iter();
            let own = own.flat_map(|(rights, who)| rule(ALLOW, 0, *rights, who));
            return (true, own.collect());
        }
        Place::System => &[
            (INSIDE, ALL, SYSTEM),
            (INSIDE, ALL, ADMINISTRATORS),
            (INSIDE, READ | EXECUTE, USERS),
            (INSIDE, READ | EXECUTE, PACKAGES),
            (INSIDE, READ | EXECUTE, RESTRICTED_PACKAGES),
        ],
        // At the root anyone can add folders, but not files.
        Place::Fixed if security::is_private(path) => &[
            (INSIDE, ALL, SYSTEM),
            (INSIDE, ALL, ADMINISTRATORS),
            (INSIDE, ALL, USER),
        ],
        Place::Fixed => &[
            (INSIDE, ALL, SYSTEM),
            (INSIDE, ALL, ADMINISTRATORS),
            (INSIDE, READ | EXECUTE, USERS),
            (
                0,
                if path.is_empty() {
                    ADD_FOLDERS
                } else {
                    ADD_FOLDERS | ADD_FILES
                },
                AUTHENTICATED,
            ),
            (ONLY_INSIDE, MODIFY, AUTHENTICATED),
            (ONLY_INSIDE, ALL, CREATOR_OWNER),
        ],
        Place::RootFile => &[
            (0, ALL, SYSTEM),
            (0, ALL, ADMINISTRATORS),
            (0, READ | EXECUTE, USERS),
        ],
        Place::Common => return (false, Vec::new()),
    };
    let rules = own.iter();
    let rules = rules.flat_map(|(flags, rights, who)| rule(ALLOW, *flags, *rights, who));
    (true, rules.collect())
}

/// What a file or a folder receives from the folder where it is.
fn inherit(rules: &[u8], is_folder: bool, owner: &[u8], group: &[u8]) -> Vec<u8> {
    use access::{FILES, FOLDERS, INHERITED, ONLY_CHILDREN, ONLY_INHERITED, WHEN_DENIED, WHEN_LET};
    let mut own = Vec::new();
    for Rule {
        kind,
        flags,
        rights,
        who,
    } in Rules(rules)
    {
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
        let come = INHERITED | flags & (WHEN_LET | WHEN_DENIED);
        if !is_folder {
            if flags & FILES != 0 {
                own.extend(rule(kind, come, rights, real));
            }
        } else if flags & FOLDERS == 0 {
            // It is only for the files, and the folder just passes it on.
            if goes_on != 0 {
                own.extend(rule(kind, come | ONLY_INHERITED | goes_on, rights, who));
            }
        } else if real == who {
            own.extend(rule(kind, come | goes_on, rights, who));
        } else {
            own.extend(rule(kind, come, rights, real));
            if goes_on != 0 {
                own.extend(rule(kind, come | ONLY_INHERITED | goes_on, rights, who));
            }
        }
    }
    own
}

/// The parts of the second descriptor that do not say the same as those of the first one. `None` if one
/// of them is wrong. Neither the order of the parts nor what is left over in a list counts.
fn differences(had: &[u8], found: &[u8]) -> Option<u32> {
    let control = |data: &[u8]| Some(u16::from_le_bytes([*data.get(2)?, *data.get(3)?]));
    let (before, after) = (control(had)?, control(found)?);
    let is_same = |mask: u16| (before ^ after) & mask == 0;
    let who = |data, index| access::part(data, index).and_then(access::sid);
    let list = |data, present: u16, index| -> Option<Option<Vec<(u8, u8, u32, Vec<u8>)>>> {
        if control(data)? & present == 0 {
            return Some(None);
        }
        let Some(list) = access::part(data, index) else {
            return Some(None);
        };
        let rules = Rules(access::rules_of(list)?);
        let rights = |rule: &Rule| match rule.kind {
            access::LABEL => rule.rights,
            _ => access::map_generic(rule.rights),
        };
        let rules = rules.map(|rule| (rule.kind, rule.flags, rights(&rule), rule.who.to_vec()));
        Some(Some(rules.collect()))
    };
    let mut parts = 0;
    if who(found, 0)? != who(had, 0)? {
        parts |= access::OWNER_PART;
    }
    if who(found, 1).is_some_and(|group| Some(group) != who(had, 1)) {
        parts |= access::GROUP_PART;
    }
    if !is_same(access::PROTECTED)
        || list(had, access::LIST_PRESENT, 3)? != list(found, access::LIST_PRESENT, 3)?
    {
        parts |= access::LIST_PART;
    }
    // The level and what is noted go in the same list.
    let third = |data, is_label: bool| {
        let rules = list(data, access::AUDIT_PRESENT, 2)?.unwrap_or_default();
        let rules = rules.into_iter();
        let rules = rules.filter(|rule| (rule.0 == access::LABEL) == is_label);
        Some(rules.collect::<Vec<_>>())
    };
    if third(had, true)? != third(found, true)? {
        parts |= access::LABEL_PART;
    }
    if !is_same(access::AUDIT_PROTECTED) || third(had, false)? != third(found, false)? {
        parts |= access::AUDIT_PART;
    }
    Some(parts)
}

// --- Reading and writing changes ---

fn put(target: &mut Vec<u8>, data: &[u8]) {
    target.extend((data.len() as u16).to_le_bytes());
    target.extend(data);
}

/// A piece with its size in front.
fn take<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (size, rest) = data.split_first_chunk()?;
    let (piece, rest) = rest.split_at_checked(u16::from_le_bytes(*size) as usize)?;
    *data = rest;
    Some(piece)
}

const HAS_LIST: u8 = 1;
const IS_EVERYTHING: u8 = 2;
const IS_PROTECTED: u8 = 4;
const IS_EXACT: u8 = 8;
const HAS_AUDIT: u8 = 16;
const IS_AUDIT_PROTECTED: u8 = 32;
const HAS_BROUGHT: u8 = 64;
const HAS_INSIDE: u8 = 128;

impl Own {
    /// Those parts are again what its folder gives.
    fn forget_brought(&mut self, parts: u32) {
        let Some(brought) = &mut self.brought else {
            return;
        };
        if parts & access::LIST_PART != 0 {
            brought.rules = None;
        }
        if parts & access::LABEL_PART != 0 {
            brought.label = None;
        }
        if parts & access::AUDIT_PART != 0 {
            brought.audit = None;
        }
    }

    fn write(&self, target: &mut Vec<u8>) {
        let (list, rules) = match &self.list {
            List::Unset => (0, &[][..]),
            List::Everything => (IS_EVERYTHING, &[][..]),
            List::These(rules) => (HAS_LIST, &rules[..]),
        };
        let flag = |is, flag| if is { flag } else { 0 };
        target.push(
            list | flag(self.is_protected, IS_PROTECTED)
                | flag(self.is_exact, IS_EXACT)
                | flag(!self.audit.is_empty(), HAS_AUDIT)
                | flag(self.is_audit_protected, IS_AUDIT_PROTECTED)
                | flag(self.brought.is_some(), HAS_BROUGHT)
                | flag(!self.inside.is_empty(), HAS_INSIDE),
        );
        for part in [&self.owner, &self.group, &self.label] {
            put(target, part);
        }
        put(target, rules);
        // Those of before did not have it.
        if !self.audit.is_empty() {
            put(target, &self.audit);
        }
        if let Some(brought) = &self.brought {
            let parts = [&brought.rules, &brought.label, &brought.audit];
            let known = parts.iter().enumerate();
            target.push(known.fold(0, |all, (at, part)| all | u8::from(part.is_some()) << at));
            for part in parts {
                put(target, part.as_deref().unwrap_or_default());
            }
            put(target, &brought.owner);
        }
        if !self.inside.is_empty() {
            put(target, &self.inside);
        }
    }

    fn read(data: &mut &[u8]) -> Option<Self> {
        let (&flags, rest) = data.split_first()?;
        *data = rest;
        let (owner, group, label) = (take(data)?, take(data)?, take(data)?);
        let rules = take(data)?.to_vec();
        let audit = match flags & HAS_AUDIT {
            0 => &[][..],
            _ => take(data)?,
        };
        let brought = match flags & HAS_BROUGHT {
            0 => None,
            _ => {
                let (&known, rest) = data.split_first()?;
                *data = rest;
                let mut part = |at: u8| -> Option<Option<Vec<u8>>> {
                    let part = take(data)?;
                    Some((known >> at & 1 != 0).then(|| part.to_vec()))
                };
                Some(Brought {
                    rules: part(0)?,
                    label: part(1)?,
                    audit: part(2)?,
                    owner: take(data)?.to_vec(),
                })
            }
        };
        let inside = match flags & HAS_INSIDE {
            0 => &[][..],
            _ => take(data)?,
        };
        Some(Self {
            inside: inside.to_vec(),
            owner: owner.to_vec(),
            group: group.to_vec(),
            label: label.to_vec(),
            list: match flags & (HAS_LIST | IS_EVERYTHING) {
                0 => List::Unset,
                HAS_LIST => List::These(rules),
                _ => List::Everything,
            },
            is_protected: flags & IS_PROTECTED != 0,
            is_exact: flags & IS_EXACT != 0,
            audit: audit.to_vec(),
            is_audit_protected: flags & IS_AUDIT_PROTECTED != 0,
            brought,
        })
    }
}

/// A change, with its size and what adds up to it in front.
fn record(kind: u8, path: &str, body: &[u8]) -> Result<Vec<u8>> {
    let mut data = alloc::vec![kind];
    put(&mut data, path.as_bytes());
    data.extend(body);
    if data.len() > MOST {
        return Err(Status::INVALID_ACL);
    }
    let mut record = Vec::new();
    record.extend((data.len() as u16).to_le_bytes());
    record.extend(sum(&data).to_le_bytes());
    record.extend(data);
    Ok(record)
}

fn sum(data: &[u8]) -> u16 {
    let add = |sum: u16, &byte: &u8| sum.rotate_left(3).wrapping_add(byte as u16);
    data.iter().fold(0x5AA5, add)
}

impl Permissions {
    pub fn none() -> Self {
        Self {
            table: BTreeMap::new(),
            audited: 0,
            compact: 0,
            is_broken: false,
            has_rescued: false,
        }
    }

    pub fn load(volume: &mut Volume) -> Self {
        let mut new = Self::none();
        let data = Self::place(volume, None).and_then(|folder| {
            let entry = volume.find(&folder, NAME)?;
            let entry = entry.ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
            let mut data = alloc::vec![0; entry.size as usize];
            volume.read(&entry, 0, &mut data)?;
            Ok(data)
        });
        let Ok(data) = data else {
            return new;
        };
        let mut rest = data.strip_prefix(MAGIC).unwrap_or_default();
        while new.replay(&mut rest).is_some() {}
        if !rest.is_empty() || !data.starts_with(MAGIC) {
            new.is_broken = true;
            println!(
                "C: la lista de permisos esta mal a partir de {}",
                data.len() - rest.len()
            );
        } else {
            new.compact = data.len() as u64 / 2;
        }
        new.rescue(volume);
        new
    }

    /// Windows does not start either if the user cannot read its folders, but it can be repaired from
    /// another disk. Here, those that the programs of the user need get back what they had.
    pub fn rescue(&mut self, volume: &mut Volume) {
        const RUN: u32 = access::READ | access::EXECUTE;
        const NEEDED: [(&str, u32); 4] = [
            (r"\windows", RUN),
            (r"\windows\system32", RUN),
            (r"\program files", RUN),
            (security::PROFILE, access::MODIFY),
        ];
        for (path, needed) in NEEDED {
            let is_usable = |now: &Self| {
                [("", true), ("\\file", false)]
                    .iter()
                    .all(|&(inside, is_folder)| {
                        let path = alloc::format!("{path}{inside}");
                        let granted =
                            now.granted(&path, is_folder, Identity::usual(integrity::MEDIUM), None);
                        let needed = if is_folder {
                            access::READ | access::EXECUTE
                        } else {
                            needed
                        };
                        granted & needed == needed
                    })
            };
            if !self.has(path) || is_usable(self) {
                continue;
            }
            println!("C:{path}: el usuario no podia usarla, y recupera sus permisos");
            self.restore(volume, path);
        }
    }

    /// A path has again what it had when nobody had decided anything.
    fn restore(&mut self, volume: &mut Volume, path: &str) {
        let mut body = Vec::new();
        Own::default().write(&mut body);
        let saved = record(SET, path, &body).and_then(|record| self.save(volume, &record));
        if let Err(status) = saved {
            println!("no se pueden guardar: {status:?}");
        }
        self.take_out(path);
        self.has_rescued = true;
    }

    /// Whether some path has got back what it had when nobody had decided anything.
    pub fn has_rescued(&self) -> bool {
        self.has_rescued
    }

    /// The same as `rescue` for the files that windrost brings, one by one, which are not known until
    /// they have been installed.
    pub fn rescue_files(&mut self, volume: &mut Volume, files: &BTreeSet<String>) {
        const RUN: u32 = access::READ | access::EXECUTE;
        let mut count = 0;
        for file in files {
            if !self.has(file)
                || self.granted(file, false, Identity::usual(integrity::MEDIUM), None) & RUN == RUN
            {
                continue;
            }
            count += 1;
            // It may be because of any of the folders where it is. The root is not touched: what
            // comes from it does not reach here.
            let mut path = file.as_str();
            while !path.is_empty() {
                if self.table.contains_key(path) {
                    self.restore(volume, path);
                }
                path = parent(path);
            }
        }
        if count > 0 {
            println!("C: archivos del sistema que recuperan sus permisos: {count}");
        }
    }

    /// Does again the next change.
    fn replay(&mut self, rest: &mut &[u8]) -> Option<()> {
        let (header, after) = rest.split_first_chunk::<4>()?;
        let size = u16::from_le_bytes([header[0], header[1]]) as usize;
        let (mut data, after) = after.split_at_checked(size)?;
        if sum(data) != u16::from_le_bytes([header[2], header[3]]) {
            return None;
        }
        let (&kind, body) = data.split_first()?;
        data = body;
        let path = String::from_utf8(take(&mut data)?.to_vec()).ok()?;
        match kind {
            SET => self.keep(path, Own::read(&mut data)?),
            FORGET => self.forget(&path),
            MOVE => {
                let to = String::from_utf8(take(&mut data)?.to_vec()).ok()?;
                self.shift(&path, &to);
            }
            _ => return None,
        }
        *rest = after;
        Some(())
    }

    /// The folder where the file goes, which is created if there is who says its permissions.
    pub fn place(volume: &mut Volume, creator: Option<&Self>) -> Result<Entry> {
        let mut folder = volume.root();
        let mut path = String::new();
        for name in FOLDERS {
            path = alloc::format!("{path}\\{name}");
            folder = match (volume.find(&folder, name)?, creator) {
                (Some(found), _) if found.is_directory() => found,
                (None, Some(creator)) => {
                    let security = creator.describe(&path, true, ALL_PARTS);
                    volume.create_with(&folder, name, fat::DIRECTORY, Some(&security))?
                }
                _ => return Err(Status::OBJECT_PATH_NOT_FOUND),
            };
        }
        Ok(folder)
    }

    /// Creates a file in that folder.
    pub fn create(&self, volume: &mut Volume, folder: &Entry, name: &str) -> Result<Entry> {
        let path = alloc::format!("\\{}\\{}\\{name}", FOLDERS[0], FOLDERS[1]);
        let security = self.describe(&path, false, ALL_PARTS);
        volume.create_with(folder, name, fat::ARCHIVE, Some(&security))
    }

    /// Adds a change to the file.
    fn save(&mut self, volume: &mut Volume, record: &[u8]) -> Result {
        // What it is about has to go in the same step of the journal.
        volume.make_room()?;
        let folder = Self::place(volume, Some(self))?;
        let found = volume.find(&folder, NAME)?;
        if let Some(mut entry) = found
            && !self.is_broken
            && entry.size > 0
            && entry.size + (record.len() as u64) < self.compact * 2 + SMALL
        {
            let end = entry.size;
            return volume.write(&mut entry, end, record);
        }
        // Whole, in another file that then takes its place.
        let mut data = MAGIC.to_vec();
        for (path, own) in &self.table {
            let mut body = Vec::new();
            own.write(&mut body);
            data.extend(self::record(SET, path, &body)?);
        }
        data.extend(record);
        if let Some(left) = volume.find(&folder, NEW_NAME)? {
            volume.remove(&left)?;
        }
        let mut new = self.create(volume, &folder, NEW_NAME)?;
        volume.write(&mut new, 0, &data)?;
        let old = volume.find(&folder, NAME)?;
        volume.rename(&new, &folder, NAME, old.as_ref())?;
        self.compact = data.len() as u64;
        self.is_broken = false;
        volume.make_room()
    }

    fn keep(&mut self, path: String, own: Own) {
        match own == Own::default() {
            true => drop(self.take_out(&path)),
            false => self.put_in(path, own),
        }
    }

    fn put_in(&mut self, path: String, own: Own) {
        self.audited += usize::from(!own.audit.is_empty());
        let old = self.table.insert(path, own);
        self.audited -= usize::from(old.is_some_and(|old| !old.audit.is_empty()));
    }

    fn take_out(&mut self, path: &str) -> Option<Own> {
        let own = self.table.remove(path)?;
        self.audited -= usize::from(!own.audit.is_empty());
        Some(own)
    }

    fn within(&self, folder: &str) -> Vec<String> {
        let from = self
            .table
            .range(String::from(folder)..)
            .map(|(path, _)| path);
        let near = from.take_while(|path| path.starts_with(folder));
        near.filter(|path| is_within(folder, path))
            .cloned()
            .collect()
    }

    fn forget(&mut self, folder: &str) {
        for path in self.within(folder) {
            self.take_out(&path);
        }
    }

    fn shift(&mut self, from: &str, to: &str) {
        let moved = self.within(from).into_iter();
        let moved = moved.filter_map(|path| self.take_out(&path).map(|own| (path, own)));
        let moved: Vec<_> = moved.collect();
        self.forget(to);
        for (path, own) in moved {
            let path = alloc::format!("{to}{}", &path[from.len()..]);
            self.put_in(path, own);
        }
    }

    // --- What happens to the files ---

    /// There is something new, or nothing any more, in that path.
    pub fn forgotten(&mut self, volume: &mut Volume, path: &str) -> Result {
        let path = key(path);
        if self.table.is_empty() || self.within(&path).is_empty() {
            return Ok(());
        }
        self.save(volume, &record(FORGET, &path, &[])?)?;
        self.forget(&path);
        Ok(())
    }

    /// Something is going to be created in that path, where there is nothing. If in the end it is not,
    /// it has to be forgotten.
    pub fn created(
        &mut self,
        volume: &mut Volume,
        path: &str,
        is_folder: bool,
        by: &security::Who,
    ) -> Result {
        let path = key(path);
        // What is not in the table is of the usual user or of the system.
        if by.level >= integrity::SYSTEM || by.is_usual() && !self.has(&path) {
            return Ok(());
        }
        let usual = self.whole(&path, is_folder).0.owner;
        let owner = by.owner_of_new(&usual);
        if owner == usual {
            return Ok(());
        }
        let mut own = self.table.get(&path).cloned().unwrap_or_default();
        if is_folder {
            own.inside = owner.clone();
        }
        own.owner = owner;
        let mut body = Vec::new();
        own.write(&mut body);
        self.save(volume, &record(SET, &path, &body)?)?;
        self.keep(path, own);
        Ok(())
    }

    /// Something is going to change its path. If in the end it does not, it has to be moved back.
    /// `keeps`: as in Windows, it goes on having what it inherited where it was.
    pub fn moved(
        &mut self,
        volume: &mut Volume,
        from: &str,
        to: &str,
        is_folder: bool,
        keeps: bool,
    ) -> Result {
        let (from, to) = (key(from), key(to));
        if from == to || !keeps && self.table.is_empty() {
            return Ok(());
        }
        let had = self.whole(&from, is_folder).0;
        self.relocate(volume, &from, &to)?;
        let own = self.table.get(&to).cloned().unwrap_or_default();
        // What windrost itself decides for a path does not depend on what was there before.
        let kept = match keeps && security::place(&to, is_folder) == security::Place::Common {
            true => self.keeping(&to, is_folder, own.clone(), &had, &from),
            false => Own {
                brought: None,
                ..own.clone()
            },
        };
        if kept == own {
            return Ok(());
        }
        let mut body = Vec::new();
        kept.write(&mut body);
        let saved = record(SET, &to, &body).and_then(|record| self.save(volume, &record));
        if let Err(error) = saved {
            let _ = self.relocate(volume, &to, &from);
            return Err(error);
        }
        self.keep(to, kept);
        Ok(())
    }

    /// What is known of a path and of what is inside goes to another one.
    fn relocate(&mut self, volume: &mut Volume, from: &str, to: &str) -> Result {
        if self.within(from).is_empty() && self.within(to).is_empty() {
            return Ok(());
        }
        let mut body = Vec::new();
        put(&mut body, to.as_bytes());
        self.save(volume, &record(MOVE, from, &body)?)?;
        self.shift(from, to);
        Ok(())
    }

    /// What a path would have with that of its own.
    fn with(&mut self, path: &str, is_folder: bool, own: &Own) -> Whole {
        let before = self.table.get(path).cloned().unwrap_or_default();
        self.keep(String::from(path), own.clone());
        let whole = self.whole(path, is_folder).0;
        self.keep(String::from(path), before);
        whole
    }

    /// What something has to have of its own in a path to be as it was in another one.
    fn keeping(
        &mut self,
        path: &str,
        is_folder: bool,
        mut own: Own,
        had: &Whole,
        from: &str,
    ) -> Own {
        // Its folder may give the same, and then there is nothing to remember.
        own.brought = None;
        let is_empty = matches!(&own.list, List::These(rules) if rules.is_empty());
        if is_empty && !own.is_protected && !own.is_exact {
            own.list = List::Unset;
        }
        let now = self.with(path, is_folder, &own);
        let inside = had.owner_of_inside(from);
        if now.is_as(had) && (!is_folder || inside == now.owner_of_inside(path)) {
            return own;
        }
        let split = |rules: &[u8]| {
            let (mut its, mut inherited) = (Vec::new(), Vec::new());
            for one in Rules(rules) {
                let target = match one.flags & access::INHERITED {
                    0 => &mut its,
                    _ => &mut inherited,
                };
                target.extend(rule(one.kind, one.flags, one.rights, one.who));
            }
            (its, inherited)
        };
        let (mut brought, rules) = (Brought::default(), had.rules.as_deref().map(split));
        own.list = match rules {
            None => List::Everything,
            Some((its, inherited)) => {
                brought.rules = Some(inherited);
                List::These(its)
            }
        };
        let (label, inherited) = split(&had.label);
        own.label = label;
        brought.label = Some(inherited);
        let (audit, inherited) = split(&had.audit);
        own.audit = audit;
        brought.audit = Some(inherited);
        brought.owner = inside;
        own.owner = had.owner.clone();
        own.group = had.group.clone();
        own.is_protected = had.is_protected;
        own.is_exact = had.is_exact;
        own.is_audit_protected = had.is_audit_protected;
        own.brought = Some(brought);
        own
    }

    /// A file has one more name, `to`, which has the same of its own as the one it had.
    pub fn linked(&mut self, volume: &mut Volume, from: &str, to: &str) -> Result {
        let (from, to) = (key(from), key(to));
        if self.table.is_empty() || from == to {
            return Ok(());
        }
        self.forgotten(volume, &to)?;
        let Some(own) = self.table.get(&from).cloned() else {
            return Ok(());
        };
        let mut body = Vec::new();
        own.write(&mut body);
        self.save(volume, &record(SET, &to, &body)?)?;
        self.keep(to, own);
        Ok(())
    }

    // --- What each file has ---

    /// Whether someone has decided something about that path or a folder where it is.
    pub fn has(&self, path: &str) -> bool {
        if self.table.is_empty() {
            return false;
        }
        let path = key(path);
        let mut path = path.as_str();
        loop {
            if self.table.contains_key(path) {
                return true;
            }
            if path.is_empty() {
                return false;
            }
            path = parent(path);
        }
    }

    /// What a path has, given what the folder where it is has.
    fn step(&self, path: &str, is_folder: bool, above: Option<&Whole>) -> Whole {
        let none = Own::default();
        let own = self.table.get(path).unwrap_or(&none);
        let place = security::place(path, is_folder);
        let or = |own: &[u8], other: &[u8]| match own.is_empty() {
            true => other.to_vec(),
            false => own.to_vec(),
        };
        let brought = own.brought.as_ref();
        let owner_above = above.and_then(|above| above.owner_inside.clone());
        let owner_above = owner_above.filter(|_| place == security::Place::Common);
        let usual = || security::owner_of(place, path).to_vec();
        let owner = or(&own.owner, &owner_above.clone().unwrap_or_else(usual));
        let group = or(&own.group, &owner);

        let (is_protected, first) = match &own.list {
            List::Unset => {
                let (is_protected, rules) = builtin(path, place);
                (is_protected, Some(rules))
            }
            List::Everything => (own.is_protected, None),
            List::These(rules) => (own.is_protected, Some(rules.clone())),
        };
        let is_exact = own.is_exact;
        let rules = first.map(|mut rules| {
            if !is_protected && !is_exact {
                let from = above.and_then(|above| above.rules.as_ref());
                match brought.and_then(|brought| brought.rules.as_ref()) {
                    Some(brought) => rules.extend(brought),
                    None => rules.extend(
                        from.map_or(Vec::new(), |from| inherit(from, is_folder, &owner, &group)),
                    ),
                }
            }
            // If nobody can use the folder, what is inside is closed too.
            let is_closed =
                above.is_some_and(|above| above.rules.as_ref().is_some_and(Vec::is_empty));
            if rules.is_empty() && own.list == List::Unset && !is_closed {
                // Its folder gives nothing: what Windows gives to what a program creates.
                for who in [access::SYSTEM, access::ADMINISTRATORS, &owner[..]] {
                    rules.extend(rule(access::ALLOW, 0, access::ALL, who));
                }
            }
            rules
        });

        let label = if !own.label.is_empty() {
            own.label.clone()
        } else if let Some(label) = brought.and_then(|brought| brought.label.clone()) {
            label
        } else if security::is_low(path) {
            const NOT_UP: u32 = 1;
            let level = access::level_sid(integrity::LOW);
            rule(
                access::LABEL,
                access::FILES | access::FOLDERS,
                NOT_UP,
                &level,
            )
        } else {
            above.map_or(Vec::new(), |above| {
                inherit(&above.label, is_folder, &[], &[])
            })
        };
        let mut audit = own.audit.clone();
        if !own.is_audit_protected {
            match (brought.and_then(|brought| brought.audit.as_ref()), above) {
                (Some(brought), _) => audit.extend(brought),
                (None, Some(above)) => {
                    audit.extend(inherit(&above.audit, is_folder, &owner, &group));
                }
                (None, None) => {}
            }
        }
        Whole {
            owner,
            group,
            label,
            rules,
            is_protected,
            is_exact,
            audit,
            is_audit_protected: own.is_audit_protected,
            owner_inside: match brought {
                _ if !own.inside.is_empty() => Some(own.inside.clone()),
                Some(brought) => Some(brought.owner.clone()),
                None => owner_above,
            },
        }
    }

    /// What is inside a folder that had been brought from somewhere else inherits again those parts
    /// from it, unless something in between inherits nothing.
    fn inherits_again(&mut self, volume: &mut Volume, folder: &str, parts: u32) -> Result {
        for path in self.within(folder) {
            let Some(own) = self.table.get(&path).filter(|own| own.brought.is_some()) else {
                continue;
            };
            let is_cut = |part: u32| {
                let mut at = path.as_str();
                while at != folder {
                    if self.table.get(at).is_some_and(|own| match part {
                        access::LIST_PART => own.is_protected || own.is_exact,
                        access::AUDIT_PART => own.is_audit_protected,
                        _ => !own.label.is_empty(),
                    }) {
                        return true;
                    }
                    at = parent(at);
                }
                false
            };
            let kinds = [access::LIST_PART, access::LABEL_PART, access::AUDIT_PART];
            let given = kinds.into_iter().filter(|&part| parts & part != 0);
            let given = given.filter(|&part| !is_cut(part));
            let mut new = own.clone();
            new.forget_brought(given.fold(0, |all, part| all | part));
            if new != *own {
                let mut body = Vec::new();
                new.write(&mut body);
                self.save(volume, &record(SET, &path, &body)?)?;
                self.keep(path, new);
            }
        }
        Ok(())
    }

    /// What a path has, and what the folder where it is has.
    fn whole(&self, path: &str, is_folder: bool) -> (Whole, Option<Whole>) {
        let mut now = self.step("", true, None);
        let mut above = None;
        let ends = path.match_indices('\\').map(|(at, _)| at).skip(1);
        for end in ends.chain([path.len()]).filter(|&end| end > 0) {
            let is_folder = is_folder || end < path.len();
            let next = self.step(&path[..end], is_folder, Some(&now));
            above = Some(core::mem::replace(&mut now, next));
        }
        (now, above)
    }

    /// Everything that a program of that account can do with it.
    pub fn granted(
        &self,
        path: &str,
        is_folder: bool,
        by: Identity,
        confined: Option<access::Confined>,
    ) -> u32 {
        // The system would get around it anyway, and that way nobody can lock it out.
        if by.level >= integrity::SYSTEM && confined.is_none() {
            return access::ALL;
        }
        let (whole, above) = self.whole(&key(path), is_folder);
        let mut granted = whole.granted(by, confined);
        // The folder lets it whatever the file says, even if it denies it. It is its own level that
        // counts there, and not that of the file.
        let by_folder = above.map_or(0, |above| above.granted(by, confined));
        if by_folder & file::READ_DATA != 0 {
            granted |= file::READ_ATTRIBUTES;
        }
        if by_folder & file::DELETE_CHILD != 0 {
            granted |= file::DELETE;
        }
        granted
    }

    /// Whether there is any file with something to note.
    pub fn has_audit(&self) -> bool {
        self.audited > 0
    }

    /// Which of those rights have to be noted, if a program of that account asks for them.
    pub fn audited(
        &self,
        path: &str,
        is_folder: bool,
        by: Identity,
        rights: u32,
        is_let: bool,
    ) -> u32 {
        // Everything is opened with it.
        let rights = rights & !file::SYNCHRONIZE;
        let (whole, _) = self.whole(&key(path), is_folder);
        let rules = Rules(&whole.audit);
        access::audited(rules, by, rights, is_let, access::map_generic)
    }

    /// The parts that are asked for, in a single block.
    pub fn describe(&self, path: &str, is_folder: bool, wanted: u32) -> Vec<u8> {
        const START: usize = 20;
        let (whole, _) = self.whole(&key(path), is_folder);
        let mut control = access::SELF_RELATIVE;
        let (mut positions, mut body) = ([0u32; 4], Vec::<u8>::new());
        let mut place = |at: usize, data: &[u8]| {
            positions[at] = (START + body.len()) as u32;
            body.extend(data);
        };
        let list = |rules: &[u8]| {
            const REVISION: u16 = 2;
            let size = (access::LIST + rules.len()) as u16;
            let count = Rules(rules).count() as u16;
            let header = [REVISION, size, count, 0];
            let mut list: Vec<u8> = header.iter().flat_map(|part| part.to_le_bytes()).collect();
            list.extend(rules);
            list
        };
        let mut third = Vec::new();
        if wanted & access::AUDIT_PART != 0 {
            control |= match whole.is_audit_protected {
                true => access::AUDIT_PROTECTED,
                false => access::AUDIT_AUTO_INHERITED,
            };
            third.extend(&whole.audit);
        }
        if wanted & access::LABEL_PART != 0 {
            third.extend(&whole.label);
        }
        if !third.is_empty() {
            control |= access::AUDIT_PRESENT;
            place(2, &list(&third));
        }
        if wanted & access::LIST_PART != 0 {
            control |= access::LIST_PRESENT;
            if whole.is_protected {
                control |= access::PROTECTED;
            }
            if !whole.is_exact {
                control |= access::AUTO_INHERITED;
            }
            if let Some(rules) = &whole.rules {
                place(3, &list(rules));
            }
        }
        if wanted & access::OWNER_PART != 0 {
            place(0, &whole.owner);
        }
        if wanted & access::GROUP_PART != 0 {
            place(1, &whole.group);
        }
        let mut data = alloc::vec![1, 0];
        data.extend(control.to_le_bytes());
        data.extend(positions.iter().flat_map(|at| at.to_le_bytes()));
        data.extend(body);
        data
    }

    /// Another system has left that descriptor in a file. What is not as it was is what someone has
    /// decided. Returns whether there is something.
    pub fn take_in(
        &mut self,
        volume: &mut Volume,
        path: &str,
        is_folder: bool,
        found: &[u8],
    ) -> Result<bool> {
        let had = self.describe(path, is_folder, ALL_PARTS);
        let given = differences(&had, found).ok_or(Status::INVALID_ACL)?;
        if given != 0 {
            self.change(
                volume,
                path,
                given,
                found,
                Identity::usual(integrity::SYSTEM),
            )?;
        }
        Ok(given != 0)
    }

    /// Changes the parts that are given. `by` is whoever asks for it, whose handle has
    /// already been checked.
    pub fn change(
        &mut self,
        volume: &mut Volume,
        path: &str,
        given: u32,
        descriptor: &[u8],
        by: Identity,
    ) -> Result {
        let invalid = Status::INVALID_SECURITY_DESCRIPTOR;
        let path = key(path);
        let control = match descriptor {
            [1, _, low, high, ..] => u16::from_le_bytes([*low, *high]),
            _ => return Err(invalid),
        };
        // The owner, the group, the audit list and the other one, in that order.
        let part = |index: usize| -> Result<Option<&[u8]>> {
            let at = descriptor.get(4 + index * 4..8 + index * 4);
            let at = at.and_then(|at| at.first_chunk()).ok_or(invalid)?;
            match u32::from_le_bytes(*at) as usize {
                0 => Ok(None),
                at => descriptor.get(at..).map(Some).ok_or(invalid),
            }
        };
        let who = |index: usize| -> Result<Vec<u8>> {
            let sid = part(index)?.and_then(access::sid);
            Ok(sid.ok_or(Status::INVALID_OWNER)?.to_vec())
        };
        let mut own = self.table.get(&path).cloned().unwrap_or_default();
        if given & access::OWNER_PART != 0 {
            let owner = who(0)?;
            // The rest can only take things for themselves.
            if by.level < integrity::HIGH && owner != by.user {
                return Err(Status::INVALID_OWNER);
            }
            if given & access::OWNS_INSIDE != 0 {
                own.inside = owner.clone();
            }
            own.owner = owner;
        }
        if given & access::OWNS_INSIDE != 0
            && (given & access::OWNER_PART == 0 || by.level < integrity::SYSTEM)
        {
            return Err(Status::PRIVILEGE_NOT_HELD);
        }
        if given & access::GROUP_PART != 0 {
            own.group = who(1)?;
        }
        if given & access::LIST_PART != 0 {
            let list = match control & access::LIST_PRESENT {
                0 => None,
                _ => part(3)?,
            };
            own.is_protected = control & access::PROTECTED != 0 && given & access::UNPROTECT == 0
                || given & access::PROTECT != 0;
            let mut inherits = given & access::UNPROTECT != 0
                || control & (access::AUTO_INHERITED | access::INHERIT_REQUESTED) != 0;
            let mut brought = Vec::new();
            own.list = match list {
                None => List::Everything,
                Some(list) => {
                    let mut kept = Vec::new();
                    for given in Rules(access::rules_of(list).ok_or(Status::INVALID_ACL)?) {
                        if !matches!(given.kind, access::ALLOW | access::DENY) {
                            return Err(Status::NOT_SUPPORTED);
                        }
                        // What it inherits is worked out each time.
                        if given.flags & access::INHERITED != 0 && !own.is_protected {
                            inherits = true;
                            let rights = access::map_generic(given.rights);
                            brought.extend(rule(given.kind, given.flags, rights, given.who));
                            continue;
                        }
                        let flags = given.flags & !access::INHERITED;
                        let rights = access::map_generic(given.rights);
                        kept.extend(rule(given.kind, flags, rights, given.who));
                    }
                    List::These(kept)
                }
            };
            own.is_exact = !inherits && !own.is_protected;
            own.forget_brought(access::LIST_PART);
            let is_common = security::place(&path, false) == security::Place::Common;
            if given & access::AS_IT_IS != 0 && inherits && !own.is_protected && is_common {
                let inside = self.whole(&path, true).0.owner_of_inside(&path);
                let usual = || Brought {
                    owner: inside,
                    ..Brought::default()
                };
                own.brought.get_or_insert_with(usual).rules = Some(brought);
            }
        } else if given & (access::PROTECT | access::UNPROTECT) != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        if given & access::AUDIT_PART != 0 {
            let list = match control & access::AUDIT_PRESENT {
                0 => None,
                _ => part(2)?,
            };
            own.is_audit_protected = control & access::AUDIT_PROTECTED != 0
                && given & access::UNPROTECT_AUDIT == 0
                || given & access::PROTECT_AUDIT != 0;
            own.audit = Vec::new();
            own.forget_brought(access::AUDIT_PART);
            let rules = list.map(|list| access::rules_of(list).ok_or(Status::INVALID_ACL));
            for given in Rules(rules.transpose()?.unwrap_or_default()) {
                match given.kind {
                    access::AUDIT => {}
                    // It is another part.
                    access::LABEL => continue,
                    _ => return Err(Status::NOT_SUPPORTED),
                }
                if given.flags & access::INHERITED != 0 && !own.is_audit_protected {
                    continue;
                }
                let flags = given.flags & !access::INHERITED;
                let rights = access::map_generic(given.rights);
                own.audit.extend(rule(given.kind, flags, rights, given.who));
            }
        } else if given & (access::PROTECT_AUDIT | access::UNPROTECT_AUDIT) != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        if given & access::LABEL_PART != 0 {
            let list = match control & access::AUDIT_PRESENT {
                0 => None,
                _ => part(2)?,
            };
            own.label = Vec::new();
            own.forget_brought(access::LABEL_PART);
            if let Some(list) = list {
                let rules = access::rules_of(list).ok_or(Status::INVALID_ACL)?;
                let label = Rules(rules).find(|rule| rule.kind == access::LABEL);
                if let Some(label) = label.filter(|label| label.flags & access::INHERITED == 0) {
                    let wanted = access::level_of(label.who).ok_or(Status::INVALID_SID)?;
                    if wanted > by.level {
                        return Err(Status::PRIVILEGE_NOT_HELD);
                    }
                    own.label = rule(label.kind, label.flags, label.rights, label.who);
                }
            }
        }
        // If everything is as if nobody had decided anything, it is not kept. This is also how the
        // folders of the system get theirs back: with those of the root anyone could change them.
        let is_plain = matches!(&own.list, List::These(rules) if rules.is_empty())
            && !own.is_protected
            && !own.is_exact;
        if is_plain {
            own.list = List::Unset;
        }
        self.inherits_again(volume, &path, given)?;
        // What it brought is forgotten when it is what its folder gives.
        if own.brought.is_some() {
            let plain = Own {
                brought: None,
                ..own.clone()
            };
            let is_same = |is_folder| {
                let [now, then] = [&own, &plain].map(|own| self.with(&path, is_folder, own));
                now.is_as(&then) && now.owner_of_inside(&path) == then.owner_of_inside(&path)
            };
            if [false, true].into_iter().all(is_same) {
                own = plain;
            }
        }
        let is_usual =
            |is_folder| own.owner == security::owner_of(security::place(&path, is_folder), &path);
        let is_above_usual =
            parent(&path) == path || self.whole(parent(&path), true).0.owner_inside.is_none();
        let says_inside = own.brought.is_some() || !own.inside.is_empty();
        if !says_inside && is_above_usual && is_usual(false) && is_usual(true) {
            own.owner = Vec::new();
        }
        if self.table.get(&path).cloned().unwrap_or_default() == own {
            return Ok(());
        }
        let mut body = Vec::new();
        own.write(&mut body);
        self.save(volume, &record(SET, &path, &body)?)?;
        self.keep(path, own);
        Ok(())
    }
}
