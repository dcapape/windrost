//! The keys in memory and the changes made to them, which is what gets saved to disk (see
//! `store.rs`).

use super::security::Own;
use crate::national::upper;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::cmp::Ordering;

/// Number of a key. It is not reused even if the key is deleted: whoever had the old one open must
/// not come across another one with the same name.
pub type Id = u64;

pub const MACHINE: Id = 1;
pub const USERS: Id = 2;
pub const USER: Id = 3;
pub const MACHINE_SOFTWARE: Id = 4;
const USER_SOFTWARE: Id = 5;
pub const MACHINE_CLASSES: Id = 6;
pub const USER_CLASSES: Id = 7;
const SYSTEM: Id = 8;
const CONTROL_SET: Id = 9;
const CONTROL: Id = 10;
/// The time zone (see `zone.rs`).
pub const TIME_ZONE: Id = 11;
const LAYOUTS: Id = 12;
/// The keyboard in use (see `GetKeyboardLayoutNameW`).
const LAYOUT: Id = 13;
/// The first of those created by programs.
const FIRST: Id = 16;
/// From here on, the fixed ones added when there were already disks with program keys.
pub const LATER: Id = 1 << 62;
/// From here up to the previous one, those of a transaction that has not been committed yet.
pub const TRANSACTED: Id = 1 << 61;
/// From here up to the previous one, those that programs create in what belongs to the user, which is
/// saved apart.
const HIVE: Id = 1 << 60;
const MACHINE_MICROSOFT: Id = LATER;
const MACHINE_WINDOWS: Id = LATER + 1;
pub const CURRENT_VERSION: Id = LATER + 2;
const UNINSTALL: Id = LATER + 3;
/// The Visual C++ package, which many `winget` programs ask for and whose installer, a 32-bit one,
/// does not work in windrost. What they almost always look for in it, `VCRUNTIME140.dll`, is already
/// there.
pub const VISUAL_C: Id = LATER + 4;
const ENVIRONMENT: Id = LATER + 5;
/// The 32-bit view of `HKLM\SOFTWARE`.
pub const SOFTWARE_32: Id = LATER + 6;
const POLICIES: Id = LATER + 7;
/// When the user is asked whether a program can have more rights (see `usuario/uac`).
const ACCOUNT_CONTROL: Id = LATER + 8;
const MACHINE_NT: Id = LATER + 9;
/// Which Windows this is, for the programs and installers that look for it here and do not ask.
pub const NT_VERSION: Id = LATER + 10;
const VISUAL_STUDIO: Id = LATER + 11;
const VISUAL_STUDIO_14: Id = LATER + 12;
const VISUAL_C_14: Id = LATER + 13;
const VISUAL_C_RUNTIMES: Id = LATER + 14;
/// The other place where the Visual C++ package is looked for.
pub const VISUAL_C_RUNTIME: Id = LATER + 15;
/// What Windows has there. Some programs look at the first one to find out whether they can ask.
const ACCOUNT_CONTROL_VALUES: [(&str, u32); 3] = [
    ("EnableLUA", 1),
    ("ConsentPromptBehaviorAdmin", 5),
    ("PromptOnSecureDesktop", 1),
];

/// The ones that always exist, which are not saved and cannot be deleted. `Software` has to be
/// there: some programs open it without creating it.
const FIXED: [(Id, Id, &str); 29] = [
    (MACHINE, 0, ""),
    (USERS, 0, ""),
    // Its name is the identifier of its user.
    (USER, USERS, ""),
    (MACHINE_SOFTWARE, MACHINE, "SOFTWARE"),
    (USER_SOFTWARE, USER, "Software"),
    (MACHINE_CLASSES, MACHINE_SOFTWARE, "Classes"),
    (USER_CLASSES, USER_SOFTWARE, "Classes"),
    (SYSTEM, MACHINE, "SYSTEM"),
    (CONTROL_SET, SYSTEM, "CurrentControlSet"),
    (CONTROL, CONTROL_SET, "Control"),
    (TIME_ZONE, CONTROL, "TimeZoneInformation"),
    (LAYOUTS, CONTROL, "Keyboard Layouts"),
    (LAYOUT, LAYOUTS, "0000040A"),
    (MACHINE_MICROSOFT, MACHINE_SOFTWARE, "Microsoft"),
    (MACHINE_WINDOWS, MACHINE_MICROSOFT, "Windows"),
    (CURRENT_VERSION, MACHINE_WINDOWS, "CurrentVersion"),
    (UNINSTALL, CURRENT_VERSION, "Uninstall"),
    // The code of one of its versions, by which the `winget` catalog recognizes it.
    (
        VISUAL_C,
        UNINSTALL,
        "{0e3bb569-69d6-4c34-bff9-c2f81db5e5f0}",
    ),
    (ENVIRONMENT, USER, "Environment"),
    (SOFTWARE_32, MACHINE_SOFTWARE, "WOW6432Node"),
    (POLICIES, CURRENT_VERSION, "Policies"),
    (ACCOUNT_CONTROL, POLICIES, "System"),
    (MACHINE_NT, MACHINE_MICROSOFT, "Windows NT"),
    (NT_VERSION, MACHINE_NT, "CurrentVersion"),
    (VISUAL_STUDIO, MACHINE_MICROSOFT, "VisualStudio"),
    (VISUAL_STUDIO_14, VISUAL_STUDIO, "14.0"),
    (VISUAL_C_14, VISUAL_STUDIO_14, "VC"),
    (VISUAL_C_RUNTIMES, VISUAL_C_14, "Runtimes"),
    (VISUAL_C_RUNTIME, VISUAL_C_RUNTIMES, "x64"),
];

fn is_fixed(id: Id) -> bool {
    !(FIRST..LATER).contains(&id)
}

/// Each of the two that the registry is saved in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    /// What all the accounts share.
    Machine,
    /// `HKEY_CURRENT_USER`.
    User,
}

/// The one of a key, by its number. Those of a transaction do not say it (see `Tree::part`).
fn part_of(id: Id) -> Part {
    match id {
        USER | USER_SOFTWARE | USER_CLASSES | ENVIRONMENT | HIVE..TRANSACTED => Part::User,
        _ => Part::Machine,
    }
}

/// A program or a user: its number in `Tree::names`. Zero if unknown.
type Name = u32;
/// The first of those that are noted along with what belongs to the user.
const NAMES_OF_USER: Name = 1 << 31;
/// The "program" of what comes from the factory.
const MIOS: Name = 1;

/// When something was done and who did it. All zeros in what was written before this was recorded.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Mark {
    pub time: i64,
    pub program: Name,
    pub user: Name,
}

/// The one for what comes from the factory.
const FACTORY: Mark = Mark {
    time: 0,
    program: MIOS,
    user: 0,
};

/// Who a key or a value belongs to. Windows only keeps the date of the last change of keys.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Trace {
    pub created: Mark,
    pub modified: Mark,
}

impl Trace {
    /// Of something that has just been created.
    fn new(mark: Mark) -> Self {
        Self {
            created: mark,
            modified: mark,
        }
    }
}

#[derive(Clone, Default)]
pub struct Key {
    parent: Id,
    pub name: Vec<u16>,
    pub class: Vec<u16>,
    pub trace: Trace,
    /// Disappears on restart.
    pub volatile: bool,
    /// Sorted by their uppercase name, as Windows enumerates them.
    pub children: Vec<Id>,
    /// In the order in which they were created.
    pub values: Vec<Value>,
    /// Who can use it, if someone has decided it.
    pub security: Own,
}

#[derive(Clone)]
pub struct Value {
    pub name: Vec<u16>,
    pub kind: u32,
    pub data: Vec<u8>,
    pub trace: Trace,
}

impl Value {
    /// One to be saved: `Tree::apply` sets who it belongs to.
    pub fn new(name: Vec<u16>, kind: u32, data: Vec<u8>) -> Self {
        Self {
            name,
            kind,
            data,
            trace: Trace::default(),
        }
    }

    pub fn holds(&self, other: &Self) -> bool {
        self.kind == other.kind && self.data == other.data
    }
}

impl Key {
    /// Adds the changes that create this key, with its values and their authors.
    fn describe(&self, id: Id, name: &[u16], changes: &mut Vec<Change>) {
        if !is_fixed(id) {
            changes.push(Change::Create {
                id,
                parent: self.parent,
                volatile: self.volatile,
                modified: self.trace.modified.time,
                name: name.to_vec(),
                class: self.class.clone(),
            });
        }
        if !is_fixed(id) || self.trace != Trace::new(FACTORY) {
            changes.push(Change::SignKey(id, self.trace));
        }
        if !self.security.is_default() {
            changes.push(Change::Protect(id, self.security.clone()));
        }
        for value in &self.values {
            changes.push(Change::Set(id, value.clone()));
            changes.push(Change::SignValue(id, value.name.clone(), value.trace));
        }
    }

    pub fn value(&self, name: &[u16]) -> Option<&Value> {
        self.values.iter().find(|value| same(&value.name, name))
    }
}

/// A change, as it is saved.
pub enum Change {
    /// First change since the machine was turned on, at the given second: any volatile keys there
    /// were are from the previous time.
    Boot(i64),
    /// A program or a user, and the number by which it is referred to from here on.
    Name(Name, Vec<u16>),
    /// Who makes the changes that follow, and when.
    Author(Mark),
    Create {
        id: Id,
        parent: Id,
        volatile: bool,
        modified: i64,
        name: Vec<u16>,
        class: Vec<u16>,
    },
    /// Date of the last change of a key.
    Touch(Id, i64),
    Set(Id, Value),
    DeleteValue(Id, Vec<u16>),
    /// With everything inside it.
    DeleteKey(Id),
    /// Who a key belongs to. This one and the next are for copies and for `rename`.
    SignKey(Id, Trace),
    SignValue(Id, Vec<u16>, Trace),
    /// Who can use a key.
    Protect(Id, Own),
}

#[derive(Clone)]
pub struct Tree {
    keys: BTreeMap<Id, Key>,
    /// The next number in what all share, and in what belongs to the user.
    next: [Id; 2],
    /// In a transaction, the next one in it.
    next_transacted: Option<Id>,
    /// Of each part, the second in which the machine was turned on for its last change.
    boots: [i64; 2],
    /// Whose `HKEY_CURRENT_USER` it is.
    pub user: Vec<u8>,
    /// Keys that a program created before they were fixed, and which one each of them is now.
    replaced: Vec<(Id, Id)>,
    names: BTreeMap<Name, Vec<u16>>,
    /// Who what is being applied belongs to.
    author: Mark,
}

/// The names that are noted in each part. The first one is nobody's.
fn names_of(part: Part) -> core::ops::Range<Name> {
    match part {
        Part::Machine => MIOS..NAMES_OF_USER,
        Part::User => NAMES_OF_USER..Name::MAX,
    }
}

/// The number that a key of the user has apart from the rest.
fn set_apart(id: Id) -> Id {
    match is_fixed(id) || id >= HIVE {
        true => id,
        false => id | HIVE,
    }
}

/// Order of the names, case-insensitive.
pub fn compare(a: &[u16], b: &[u16]) -> Ordering {
    a.iter().map(|&c| upper(c)).cmp(b.iter().map(|&c| upper(c)))
}

pub fn same(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && compare(a, b).is_eq()
}

impl Tree {
    /// Without any keys, not even the fixed ones: only for before the disk is read.
    pub const fn empty() -> Self {
        Self {
            keys: BTreeMap::new(),
            next: [FIRST, HIVE],
            next_transacted: None,
            boots: [0; 2],
            user: Vec::new(),
            replaced: Vec::new(),
            names: BTreeMap::new(),
            author: FACTORY,
        }
    }

    /// Only with the fixed part. Whatever is applied to it also counts as factory, until
    /// `finish_factory`.
    pub fn new(user: &[u8]) -> Self {
        let mut tree = Self::empty();
        tree.user = user.to_vec();
        let user = crate::security::text_of(user);
        tree.names.insert(MIOS, "windrost".encode_utf16().collect());
        for (id, parent, name) in FIXED {
            let name = if id == USER { &user } else { name };
            tree.insert(
                id,
                Key {
                    parent,
                    name: name.encode_utf16().collect(),
                    trace: Trace::new(FACTORY),
                    ..Key::default()
                },
            );
        }
        let name = "Layout Text".encode_utf16().collect();
        let data = super::to_bytes(&"Spanish\0".encode_utf16().collect::<Vec<_>>());
        tree.apply(Change::Set(LAYOUT, Value::new(name, super::SZ, data)));
        for (name, value) in ACCOUNT_CONTROL_VALUES {
            let name = name.encode_utf16().collect();
            let value = Value::new(name, super::DWORD, value.to_le_bytes().to_vec());
            tree.apply(Change::Set(ACCOUNT_CONTROL, value));
        }
        tree
    }

    /// Whatever is applied from now on has an unknown owner, until one is given.
    pub fn finish_factory(&mut self) {
        self.author = Mark::default();
    }

    /// The text of a program or a user, empty if unknown.
    pub fn name(&self, name: Name) -> &[u16] {
        self.names.get(&name).map_or(&[], |text| text)
    }

    /// The part of a key.
    pub fn part(&self, id: Id) -> Part {
        let mut id = self.actual(id);
        while (TRANSACTED..LATER).contains(&id) {
            match self.parent(id) {
                Some(parent) => id = parent,
                None => return Part::Machine,
            }
        }
        part_of(id)
    }

    /// What has to be put before some changes in that part so that it is known who they belong to.
    pub fn sign(&self, part: Part, time: i64, program: &[u16], user: &[u16]) -> Vec<Change> {
        let mut changes = Vec::new();
        let own = names_of(part);
        let last = self.names.range(own.clone()).next_back();
        let mut next = last.map_or(own.start, |(&last, _)| last) + 1;
        let mut number = |text: &[u16]| {
            if text.is_empty() {
                return 0;
            }
            let mut known = self.names.range(own.clone());
            if let Some((&name, _)) = known.find(|(_, known)| *known == text) {
                return name;
            }
            changes.push(Change::Name(next, text.to_vec()));
            next += 1;
            next - 1
        };
        let (program, user) = (number(program), number(user));
        changes.push(Change::Author(Mark {
            time,
            program,
            user,
        }));
        changes
    }

    /// Forgets the programs and users of which nothing remains.
    pub fn forget_names(&mut self) {
        let mut used = BTreeSet::from([MIOS]);
        for key in self.keys.values() {
            let values = key.values.iter().map(|value| value.trace);
            for trace in values.chain([key.trace]) {
                for mark in [trace.created, trace.modified] {
                    used.extend([mark.program, mark.user]);
                }
            }
        }
        self.names.retain(|name, _| used.contains(name));
    }

    pub fn get(&self, id: Id) -> Option<&Key> {
        self.keys.get(&id)
    }

    /// The one that contains another, unless it is one of the roots.
    pub fn parent(&self, id: Id) -> Option<Id> {
        self.get(id).map(|key| key.parent).filter(|&id| id != 0)
    }

    /// The keys that are created from here on get numbers that the real ones do not have.
    pub fn start_transacted(&mut self) {
        self.next_transacted = Some(TRANSACTED);
        self.author = Mark::default();
    }

    /// What a key has, without dates or authors. With `is_whole`, also everything inside.
    pub fn describe_content(&self, id: Id, is_whole: bool, target: &mut Vec<u8>) {
        let id = self.actual(id);
        let Some(key) = self.get(id) else {
            return;
        };
        put_text(target, &key.name);
        put_bytes(target, &key.security.encode());
        for value in &key.values {
            target.extend(value.kind.to_le_bytes());
            put_text(target, &value.name);
            put_bytes(target, &value.data);
        }
        if is_whole {
            for &child in &key.children {
                target.extend(child.to_le_bytes());
                self.describe_content(child, true, target);
            }
        }
    }

    /// Number for the next key inside that one.
    pub fn next(&self, parent: Id) -> Id {
        self.next_transacted
            .unwrap_or_else(|| self.next_in(self.part(parent)))
    }

    /// The same, without a transaction.
    pub fn next_in(&self, part: Part) -> Id {
        self.next[part as usize]
    }

    /// What distinguishes a key from those of the other users too.
    pub fn unique(&self, id: Id) -> Id {
        let id = self.actual(id);
        let account = accounts::id_of(&self.user).unwrap_or(0);
        match self.part(id) {
            Part::Machine => id,
            // None of the two has so many keys.
            Part::User => id ^ (Id::from(account) << 24),
        }
    }

    /// Where a key is among those of its parent, or where it should be.
    fn position(&self, parent: &Key, name: &[u16]) -> Result<usize, usize> {
        parent
            .children
            .binary_search_by(|id| compare(&self.keys[id].name, name))
    }

    pub fn child(&self, parent: Id, name: &[u16]) -> Option<Id> {
        let parent = self.get(parent)?;
        let at = self.position(parent, name).ok()?;
        Some(parent.children[at])
    }

    /// Can it be deleted, with everything inside it?
    pub fn can_delete(&self, id: Id) -> bool {
        !is_fixed(id)
            && self
                .get(id)
                .is_some_and(|key| key.children.iter().all(|&child| self.can_delete(child)))
    }

    fn insert(&mut self, id: Id, key: Key) {
        if let Some(parent) = self.keys.get(&key.parent)
            && let Err(at) = self.position(parent, &key.name)
        {
            let parent = key.parent;
            self.keys.insert(id, key);
            if let Some(parent) = self.keys.get_mut(&parent) {
                parent.children.insert(at, id);
            }
        } else if key.parent == 0 {
            self.keys.insert(id, key);
        }
    }

    fn remove(&mut self, id: Id) {
        let Some(key) = self.keys.remove(&id) else {
            return;
        };
        if let Some(parent) = self.keys.get_mut(&key.parent) {
            parent.children.retain(|&child| child != id);
        }
        for child in key.children {
            self.remove(child);
        }
    }

    pub fn boot(&self, part: Part) -> i64 {
        self.boots[part as usize]
    }

    pub fn remove_volatile(&mut self, part: Part) {
        let volatile = self.keys.iter().filter(|(_, key)| key.volatile);
        let volatile = volatile.map(|(&id, _)| id);
        let volatile: Vec<Id> = volatile.filter(|&id| part_of(id) == part).collect();
        for id in volatile {
            self.remove(id);
        }
    }

    /// The one that has taken the place of a key, or itself.
    pub fn actual(&self, id: Id) -> Id {
        let replaced = self.replaced.iter().find(|(old, _)| *old == id);
        replaced.map_or(id, |(_, new)| *new)
    }

    /// Applies some of those that are saved in that part.
    pub fn apply_all(&mut self, part: Part, changes: Vec<Change>) {
        for change in changes {
            match change {
                Change::Boot(boot) => {
                    if self.boot(part) != boot {
                        self.remove_volatile(part);
                    }
                    self.boots[part as usize] = boot;
                }
                change => self.apply(change),
            }
        }
    }

    pub fn apply(&mut self, change: Change) {
        match change {
            // Only what is saved says it.
            Change::Boot(_) => {}
            Change::Name(name, text) => {
                self.names.insert(name, text);
            }
            Change::Author(author) => self.author = author,
            Change::Create {
                id,
                parent,
                volatile,
                modified,
                name,
                class,
            } => {
                match &mut self.next_transacted {
                    Some(next) if (TRANSACTED..LATER).contains(&id) => *next = (*next).max(id + 1),
                    _ => {
                        let next = &mut self.next[part_of(id) as usize];
                        *next = (*next).max(id + 1);
                    }
                }
                let parent = self.actual(parent);
                if let Some(fixed) = self.child(parent, &name).filter(|&id| is_fixed(id)) {
                    self.replaced.push((id, fixed));
                    return;
                }
                let mark = Mark {
                    time: modified,
                    ..self.author
                };
                // In old journals, the date may be that of a later change.
                let created = if self.author.time == 0 {
                    Mark::default()
                } else {
                    mark
                };
                self.insert(
                    id,
                    Key {
                        parent,
                        name,
                        class,
                        trace: Trace {
                            created,
                            modified: mark,
                        },
                        volatile,
                        ..Key::default()
                    },
                );
            }
            Change::Touch(id, time) => {
                let id = self.actual(id);
                if let Some(key) = self.keys.get_mut(&id) {
                    key.trace.modified = Mark {
                        time,
                        ..self.author
                    };
                }
            }
            Change::Set(id, mut new) => {
                let id = self.actual(id);
                let Some(key) = self.keys.get_mut(&id) else {
                    return;
                };
                match key.values.iter_mut().find(|old| same(&old.name, &new.name)) {
                    // Writing what was already there is not changing it.
                    Some(old) if old.holds(&new) => {}
                    // The case of the name is that of the first time.
                    Some(old) => {
                        (old.kind, old.data) = (new.kind, new.data);
                        old.trace.modified = self.author;
                    }
                    None => {
                        new.trace = Trace::new(self.author);
                        key.values.push(new);
                    }
                }
            }
            Change::DeleteValue(id, name) => {
                let id = self.actual(id);
                if let Some(key) = self.keys.get_mut(&id) {
                    key.values.retain(|value| !same(&value.name, &name));
                }
            }
            // Of one that is now fixed, only what it had inside goes away.
            Change::DeleteKey(id) => match self.actual(id) {
                fixed if fixed != id => {
                    self.replaced.retain(|(old, _)| *old != id);
                    let children = self.get(fixed).map(|key| key.children.clone());
                    let mut children = children.unwrap_or_default();
                    children.retain(|&child| !is_fixed(child));
                    children.into_iter().for_each(|child| self.remove(child));
                }
                id => self.remove(id),
            },
            Change::SignKey(id, trace) => {
                let id = self.actual(id);
                if let Some(key) = self.keys.get_mut(&id) {
                    key.trace = trace;
                }
            }
            Change::SignValue(id, name, trace) => {
                let id = self.actual(id);
                let values = self.keys.get_mut(&id).map(|key| key.values.iter_mut());
                let found = values.and_then(|mut all| all.find(|v| same(&v.name, &name)));
                if let Some(value) = found {
                    value.trace = trace;
                }
            }
            Change::Protect(id, own) => {
                let id = self.actual(id);
                if let Some(key) = self.keys.get_mut(&id) {
                    key.security = own;
                }
            }
        }
    }

    /// The changes that, applied to a new registry, produce that part of this one.
    pub fn snapshot(&self, part: Part) -> Vec<Change> {
        let mut changes = alloc::vec![Change::Boot(self.boot(part))];
        let names = self.names.range(names_of(part));
        let names = names.filter(|(name, _)| **name != MIOS);
        changes.extend(names.map(|(&name, text)| Change::Name(name, text.clone())));
        // Parents go before children because their number is lower.
        for (&id, key) in self.keys.iter().filter(|(id, _)| part_of(**id) == part) {
            key.describe(id, &key.name, &mut changes);
        }
        changes
    }

    /// In the journals of before there were several accounts, what belongs to the user is among the
    /// rest: it gets the numbers that it will have when it is saved apart. They are always the same
    /// ones, so that whoever has read it before and after knows the same keys.
    pub fn set_user_apart(&mut self) {
        let mut pending = alloc::vec![USER];
        while let Some(id) = pending.pop() {
            let Some(mut key) = self.keys.remove(&id) else {
                continue;
            };
            pending.extend(&key.children);
            for child in &mut key.children {
                *child = set_apart(*child);
            }
            if id != USER {
                key.parent = set_apart(key.parent);
            }
            let traces = key.values.iter_mut().map(|value| &mut value.trace);
            for trace in traces.chain([&mut key.trace]) {
                for mark in [&mut trace.created, &mut trace.modified] {
                    for name in [&mut mark.program, &mut mark.user] {
                        *name = self.set_name_apart(*name);
                    }
                }
            }
            self.keys.insert(set_apart(id), key);
        }
        for (old, new) in &mut self.replaced {
            if part_of(*new) == Part::User {
                *old = set_apart(*old);
            }
        }
        self.next[Part::User as usize] = set_apart(self.next_in(Part::Machine));
        self.boots[Part::User as usize] = self.boot(Part::Machine);
    }

    /// Leaves what belongs to the user as if nobody had touched it.
    pub fn clear_user(&mut self) {
        let new = Self::new(&self.user);
        self.keys.retain(|&id, _| part_of(id) == Part::Machine);
        let own = new.keys.into_iter();
        self.keys
            .extend(own.filter(|(id, _)| part_of(*id) == Part::User));
        self.replaced
            .retain(|(_, new)| part_of(*new) == Part::Machine);
        self.names.retain(|&name, _| name < NAMES_OF_USER);
        self.next[Part::User as usize] = HIVE;
    }

    fn set_name_apart(&mut self, name: Name) -> Name {
        match self.names.get(&name) {
            Some(text) if name != MIOS && name < NAMES_OF_USER => {
                let text = text.clone();
                self.names.insert(name | NAMES_OF_USER, text);
                name | NAMES_OF_USER
            }
            _ => name,
        }
    }

    /// The changes that give a key another name: it is removed and put back with what it has
    /// inside. They are still the same keys, with their numbers and their authors.
    pub fn rename(&self, id: Id, name: &[u16]) -> Vec<Change> {
        let mut changes = alloc::vec![Change::DeleteKey(id)];
        let mut pending = Vec::from([id]);
        while let Some(next) = pending.pop() {
            if let Some(key) = self.get(next) {
                let name = if next == id { name } else { &key.name };
                key.describe(next, name, &mut changes);
                pending.extend(&key.children);
            }
        }
        changes
    }
}

// --- How changes are written ---
//
// A byte that says which one it is, followed by its data. Numbers are little endian, and texts and
// data are preceded by their size in bytes, as four bytes.

const BOOT: u8 = 1;
const CREATE: u8 = 2;
const TOUCH: u8 = 3;
const SET: u8 = 4;
const DELETE_VALUE: u8 = 5;
const DELETE_KEY: u8 = 6;
// From here on, only in version 2 journals.
const NAME: u8 = 7;
const AUTHOR: u8 = 8;
const SIGN_KEY: u8 = 9;
const SIGN_VALUE: u8 = 10;
const PROTECT: u8 = 11;

fn put_bytes(target: &mut Vec<u8>, data: &[u8]) {
    target.extend((data.len() as u32).to_le_bytes());
    target.extend(data);
}

fn put_text(target: &mut Vec<u8>, text: &[u16]) {
    target.extend((text.len() as u32 * 2).to_le_bytes());
    target.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
}

fn put_mark(target: &mut Vec<u8>, mark: &Mark) {
    target.extend(mark.time.to_le_bytes());
    target.extend(mark.program.to_le_bytes());
    target.extend(mark.user.to_le_bytes());
}

fn put_trace(target: &mut Vec<u8>, trace: &Trace) {
    put_mark(target, &trace.created);
    put_mark(target, &trace.modified);
}

impl Change {
    /// The key that it is about.
    pub fn subject(&self) -> Option<Id> {
        match self {
            Self::Boot(_) | Self::Name(..) | Self::Author(_) => None,
            Self::Create { id, .. }
            | Self::Touch(id, _)
            | Self::Set(id, _)
            | Self::DeleteValue(id, _)
            | Self::DeleteKey(id)
            | Self::SignKey(id, _)
            | Self::SignValue(id, ..)
            | Self::Protect(id, _) => Some(*id),
        }
    }

    /// Changes the numbers of the keys.
    pub fn renumber(&mut self, new: &impl Fn(Id) -> Id) {
        match self {
            Self::Boot(_) | Self::Name(..) | Self::Author(_) => {}
            Self::Create { id, parent, .. } => (*id, *parent) = (new(*id), new(*parent)),
            Self::Touch(id, _)
            | Self::Set(id, _)
            | Self::DeleteValue(id, _)
            | Self::DeleteKey(id)
            | Self::SignKey(id, _)
            | Self::SignValue(id, ..)
            | Self::Protect(id, _) => *id = new(*id),
        }
    }

    pub fn encode(&self, target: &mut Vec<u8>) {
        match self {
            Self::Boot(boot) => {
                target.push(BOOT);
                target.extend(boot.to_le_bytes());
            }
            Self::Create {
                id,
                parent,
                volatile,
                modified,
                name,
                class,
            } => {
                target.push(CREATE);
                target.extend(id.to_le_bytes());
                target.extend(parent.to_le_bytes());
                target.push(*volatile as u8);
                target.extend(modified.to_le_bytes());
                put_text(target, name);
                put_text(target, class);
            }
            Self::Touch(id, time) => {
                target.push(TOUCH);
                target.extend(id.to_le_bytes());
                target.extend(time.to_le_bytes());
            }
            Self::Set(id, value) => {
                target.push(SET);
                target.extend(id.to_le_bytes());
                target.extend(value.kind.to_le_bytes());
                put_text(target, &value.name);
                put_bytes(target, &value.data);
            }
            Self::DeleteValue(id, name) => {
                target.push(DELETE_VALUE);
                target.extend(id.to_le_bytes());
                put_text(target, name);
            }
            Self::DeleteKey(id) => {
                target.push(DELETE_KEY);
                target.extend(id.to_le_bytes());
            }
            Self::Name(name, text) => {
                target.push(NAME);
                target.extend(name.to_le_bytes());
                put_text(target, text);
            }
            Self::Author(mark) => {
                target.push(AUTHOR);
                put_mark(target, mark);
            }
            Self::SignKey(id, trace) => {
                target.push(SIGN_KEY);
                target.extend(id.to_le_bytes());
                put_trace(target, trace);
            }
            Self::SignValue(id, name, trace) => {
                target.push(SIGN_VALUE);
                target.extend(id.to_le_bytes());
                put_text(target, name);
                put_trace(target, trace);
            }
            Self::Protect(id, own) => {
                target.push(PROTECT);
                target.extend(id.to_le_bytes());
                put_bytes(target, &own.encode());
            }
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (data, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*data)
    }

    fn number(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let size = u32::from_le_bytes(self.array()?);
        let (data, rest) = self.0.split_at_checked(size as usize)?;
        self.0 = rest;
        Some(data)
    }

    fn text(&mut self) -> Option<Vec<u16>> {
        Some(crate::registry::units(self.bytes()?))
    }

    fn mark(&mut self) -> Option<Mark> {
        Some(Mark {
            time: self.number()? as i64,
            program: u32::from_le_bytes(self.array()?),
            user: u32::from_le_bytes(self.array()?),
        })
    }

    fn trace(&mut self) -> Option<Trace> {
        Some(Trace {
            created: self.mark()?,
            modified: self.mark()?,
        })
    }

    fn change(&mut self) -> Option<Change> {
        let [kind] = self.array()?;
        // These are the two that do not start with an eight-byte number.
        match kind {
            NAME => {
                let name = u32::from_le_bytes(self.array()?);
                return Some(Change::Name(name, self.text()?));
            }
            AUTHOR => return self.mark().map(Change::Author),
            _ => {}
        }
        let number = self.number()?;
        Some(match kind {
            BOOT => Change::Boot(number as i64),
            CREATE => Change::Create {
                id: number,
                parent: self.number()?,
                volatile: self.array::<1>()? != [0],
                modified: self.number()? as i64,
                name: self.text()?,
                class: self.text()?,
            },
            TOUCH => Change::Touch(number, self.number()? as i64),
            SET => {
                let kind = u32::from_le_bytes(self.array()?);
                let name = self.text()?;
                Change::Set(number, Value::new(name, kind, self.bytes()?.to_vec()))
            }
            DELETE_VALUE => Change::DeleteValue(number, self.text()?),
            DELETE_KEY => Change::DeleteKey(number),
            SIGN_KEY => Change::SignKey(number, self.trace()?),
            SIGN_VALUE => Change::SignValue(number, self.text()?, self.trace()?),
            PROTECT => Change::Protect(number, Own::decode(self.bytes()?)?),
            _ => return None,
        })
    }
}

/// The opposite of `encode`. `None` if it is not understood.
pub fn decode(data: &[u8]) -> Option<Vec<Change>> {
    let mut reader = Reader(data);
    let mut changes = Vec::new();
    while !reader.0.is_empty() {
        changes.push(reader.change()?);
    }
    Some(changes)
}
