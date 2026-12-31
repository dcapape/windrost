//! What each program may do. There is only one user, but not all of the programs have to be trusted
//! the same: each one has credentials (a token) with an integrity level, as in Windows, which its
//! children inherit and which can only go down.
//!
//! Nobody changes anything that belongs to someone of a higher level: neither its processes, nor
//! its named objects, nor its windows, nor the files. The disk does not have
//! the permissions of each file in its own place: if nobody has decided anything about it, they depend on the folder where
//! it is (see `may_change`), and reading it is not restricted; if someone has, see
//! `fs/permissions.rs`.

use crate::object::Object;
use crate::process::Process;
use crate::scheduler;
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::sync::Arc;
use comun::access::{self, CHANGES};
use comun::keeper;
use comun::nt::{Status, file, integrity, rights};
use comun::privilege;
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

/// The credentials of a process, or those that one of its threads takes for a while.
pub struct Token {
    level: AtomicU32,
    /// Those that it has and those that are on (`comun::privilege`).
    privileges: SpinLock<[u64; 2]>,
}

impl Token {
    pub fn new(level: u32) -> Arc<Self> {
        let privileges = [
            privilege::of_level(level),
            privilege::enabled_at_start(level),
        ];
        Arc::new(Self {
            level: AtomicU32::new(level),
            privileges: SpinLock::new(privileges),
        })
    }

    /// Another one just like it, or with fewer rights.
    pub fn copy(&self, level: u32) -> Arc<Self> {
        let copy = Self::new(self.level().min(level));
        let left = privilege::of_level(copy.level());
        *copy.privileges.lock() = self.privileges().map(|bits| bits & left);
        copy
    }

    pub fn privileges(&self) -> [u64; 2] {
        *self.privileges.lock()
    }

    /// Turns on, turns off and takes away privileges. Those that it does not have are not given.
    pub fn adjust(&self, [on, off, gone]: [u64; 3]) {
        let mut privileges = self.privileges.lock();
        let [present, enabled] = &mut *privileges;
        *present &= !gone;
        *enabled = (*enabled & !off | on) & *present;
    }

    pub fn level(&self) -> u32 {
        self.level.load(SeqCst)
    }

    /// There is no way back up.
    pub fn lower(&self, level: u32) -> Result<(), Status> {
        match self.level.fetch_min(level, SeqCst) >= level {
            true => {
                self.adjust([0, 0, !privilege::of_level(level)]);
                Ok(())
            }
            false => Err(Status::PRIVILEGE_NOT_HELD),
        }
    }
}

/// The level with which the current thread acts. What the kernel does on its own has no limits.
pub fn level() -> u32 {
    scheduler::current_thread().map_or(integrity::SYSTEM, |thread| thread.level())
}

/// Fails if the current thread does not have that privilege on.
pub fn need(number: u32) -> Result<(), Status> {
    let is_on = |token: &Token| token.privileges()[1] >> number & 1 != 0;
    let held = scheduler::current_thread().is_none_or(|thread| {
        let own = thread.token.lock().clone();
        is_on(own.as_ref().unwrap_or(&thread.process.token))
    });
    match held {
        true => Ok(()),
        false => Err(Status::PRIVILEGE_NOT_HELD),
    }
}

/// Fails if the current thread has less than that level.
pub fn require(level: u32) -> Result<(), Status> {
    match self::level() >= level {
        true => Ok(()),
        false => Err(Status::ACCESS_DENIED),
    }
}

/// Fails if that process has a higher level than the current thread.
pub fn check_process(process: &Process) -> Result<(), Status> {
    require(process.level())
}

/// What the generic rights mean for a type of object, and which ones those of a lower level can
/// have.
struct Meaning {
    read: u32,
    write: u32,
    execute: u32,
    all: u32,
    lower: u32,
}

/// The types whose handles are looked at. Files and pipes have their own way of doing it.
fn meaning(object: &Object) -> Option<Meaning> {
    use rights::SYNCHRONIZE;
    let new = |read, write, execute, all, lower| {
        Some(Meaning {
            read,
            write,
            execute,
            all,
            lower: lower | rights::READ_CONTROL,
        })
    };
    // The numbers are those of the generic mappings that Windows documents.
    match object {
        Object::Process(_) => {
            let lower = rights::process::QUERY_LIMITED | SYNCHRONIZE;
            new(0x2_0410, 0x2_0BEA, 0x12_1001, 0x1F_FFFF, lower)
        }
        Object::Thread(_) => {
            let lower = rights::thread::QUERY_LIMITED | SYNCHRONIZE;
            new(0x2_0048, 0x2_0437, 0x12_0800, 0x1F_FFFF, lower)
        }
        Object::Token(_) => new(0x2_0008, 0x2_00E0, 0x2_0000, 0xF_01FF, rights::token::QUERY),
        Object::Event(_) | Object::Semaphore(_) | Object::Timer(_) => {
            new(0x2_0001, 0x2_0002, 0x12_0000, 0x1F_0003, 1 | SYNCHRONIZE)
        }
        // Waiting for it is taking it, and whoever takes it can keep the others from going on.
        Object::Mutant(_) => new(0x2_0001, 0x2_0000, 0x12_0000, 0x1F_0001, 1),
        Object::Job(_) => new(
            0x2_0004,
            0x2_000B,
            0x12_0000,
            0x1F_003F,
            rights::job::QUERY | SYNCHRONIZE,
        ),
        Object::Section(_) => new(0x2_0005, 0x2_0002, 0x2_0008, 0xF_001F, 1 | 4 | 8),
        Object::Extra(extra) => {
            let [read, write, execute, all, lower] = extra.rights()?;
            new(read, write, execute, all, lower)
        }
        _ => None,
    }
}

/// Whether handles to it are checked.
pub fn is_checked(object: &Object) -> bool {
    meaning(object).is_some()
}

/// All the rights that its type has.
pub fn all_rights(object: &Object) -> u32 {
    const OF_FILE: u32 = 0x1F_01FF;
    meaning(object).map_or(OF_FILE, |meaning| meaning.all)
}

/// The rights that a handle gets when `wanted` is asked for. `owner` is the level of the object.
pub fn grant(object: &Object, wanted: u32, owner: u32) -> Result<u32, Status> {
    let Some(meaning) = meaning(object) else {
        return Ok(rights::EVERYTHING);
    };
    let is_lower = level() < owner;
    let mut granted = wanted & !(rights::GENERIC | rights::MAXIMUM_ALLOWED);
    for (generic, specific) in [
        (rights::GENERIC_READ, meaning.read),
        (rights::GENERIC_WRITE, meaning.write),
        (rights::GENERIC_EXECUTE, meaning.execute),
        (rights::GENERIC_ALL, meaning.all),
    ] {
        if wanted & generic != 0 {
            granted |= specific;
        }
    }
    if wanted & rights::MAXIMUM_ALLOWED != 0 {
        granted |= match is_lower {
            true => meaning.lower,
            false => meaning.all,
        };
    }
    if is_lower && granted & !meaning.lower != 0 {
        return Err(Status::ACCESS_DENIED);
    }
    // Whoever can do the most can do the least.
    let implied = match object {
        Object::Process(_) => [
            (rights::process::QUERY, rights::process::QUERY_LIMITED),
            (rights::process::SET, rights::process::SET_LIMITED),
        ],
        Object::Thread(_) => [
            (rights::thread::QUERY, rights::thread::QUERY_LIMITED),
            (rights::thread::SET, rights::thread::SET_LIMITED),
        ],
        _ => [(0, 0); 2],
    };
    for (more, less) in implied {
        if granted & more != 0 {
            granted |= less;
        }
    }
    Ok(granted)
}

/// Whether a path is that folder or something inside it. Both in lowercase.
fn is_in(folder: &str, path: &str) -> bool {
    let rest = path.strip_prefix(folder);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// Whether the current thread can open what is at that path to do that with it, whatever its
/// permissions say. What the guardian keeps is not for anyone else, not even to look at; and the
/// folders where it is cannot change their name, because then it would be somewhere else.
pub fn may_open(drive: char, path: &str, access: u32) -> Result<(), Status> {
    if level() >= integrity::SYSTEM || drive != 'C' {
        return Ok(());
    }
    let path = path.trim_end_matches('\\').to_lowercase();
    let is_kept = is_in(keeper::FOLDER, &path);
    let holds = is_in(&path, keeper::FOLDER)
        || is_in(&path, keeper::SYSTEM)
        || level() < integrity::HIGH && FIXED_FOLDERS.contains(&path.as_str());
    let moves = access & file::DELETE != 0 && holds;
    let is_of_keeper = access & CHANGES != 0 && is_keeper_file(&path);
    match is_kept || moves || is_of_keeper {
        true => Err(Status::ACCESS_DENIED),
        false => Ok(()),
    }
}

/// Whether the permissions of a path can be changed. Those of the folders that everything else
/// hangs from cannot: nobody could use the computer.
pub fn may_protect(path: &str) -> bool {
    let path = path.trim_end_matches('\\').to_lowercase();
    level() >= integrity::SYSTEM
        || !(is_in(keeper::FOLDER, &path)
            || is_in(&path, keeper::SYSTEM) && !path.is_empty()
            || is_keeper_file(&path)
            || FIXED_FOLDERS.contains(&path.as_str()))
}

/// What a path is for the permissions that files have if nobody decides otherwise.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// The folder of the guardian.
    Kept,
    /// Something that the guardian is made of.
    OfKeeper,
    /// One of the folders of the system, that is, the first one that is.
    System,
    /// The root, and the folders that cannot change their name.
    Fixed,
    /// A file at the root.
    RootFile,
    /// The rest, which are like the folder where they are.
    Common,
}

/// `path` is in lowercase and does not end in a backslash.
pub fn place(path: &str, is_folder: bool) -> Place {
    let is_system = |folder: &&str| folder.trim_end_matches('\\') == path;
    if path == keeper::FOLDER {
        Place::Kept
    } else if is_keeper_file(path) {
        Place::OfKeeper
    } else if SYSTEM_FOLDERS.iter().any(|folder| is_system(folder)) {
        Place::System
    } else if path.is_empty() || FIXED_FOLDERS.contains(&path) {
        Place::Fixed
    } else if !is_folder && path.rfind('\\') == Some(0) {
        Place::RootFile
    } else {
        Place::Common
    }
}

/// Whose is what nobody has given to anyone. It is not written down who creates each file.
pub fn owner_of(place: Place, path: &str) -> &'static [u8] {
    let is_system = |folder: &&str| is_in(folder.trim_end_matches('\\'), path);
    match place {
        Place::Kept | Place::OfKeeper => access::SYSTEM,
        _ if is_in(keeper::FOLDER, path) => access::SYSTEM,
        Place::Fixed if path == PROFILE => access::USER,
        Place::System | Place::Fixed | Place::RootFile => access::ADMINISTRATORS,
        _ if SYSTEM_FOLDERS.iter().any(|folder| is_system(folder)) => access::ADMINISTRATORS,
        _ => access::USER,
    }
}

/// One of the folders where a program of low integrity can write.
pub fn is_low(path: &str) -> bool {
    LOW_FOLDERS
        .iter()
        .any(|folder| folder.trim_end_matches('\\') == path)
}

/// The folder of the user.
pub const PROFILE: &str = r"\users\usuario";

/// Where a program of low integrity can write, with everything there is inside.
const LOW_FOLDERS: [&str; 2] = [
    r"\users\usuario\appdata\locallow\",
    r"\users\usuario\appdata\local\temp\low\",
];

/// What only those of high integrity can change, with everything there is inside. The registry is
/// in the first one, and the last one is the Start menu of all the users.
const SYSTEM_FOLDERS: [&str; 4] = [
    r"\windows\",
    r"\program files\",
    r"\program files (x86)\",
    r"\programdata\microsoft\windows\start menu\",
];

/// The folders that the ones above are in, and those of the users, which cannot change their name
/// either: the rest of the system would not find them.
const FIXED_FOLDERS: [&str; 5] = [
    r"\users",
    r"\users\usuario",
    r"\programdata",
    r"\programdata\microsoft",
    r"\programdata\microsoft\windows",
];

/// Those that the guardian is made of. They only change when windrost itself is updated.
fn is_keeper_file(path: &str) -> bool {
    let path = path.to_lowercase();
    let name = path.strip_prefix(keeper::SYSTEM);
    let name = name.and_then(|name| name.strip_prefix('\\'));
    name.is_some_and(|name| keeper::FILES.contains(&name))
}

/// What something that is going to change is.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    File,
    Folder,
}

/// Whether the current thread can create, write, delete or rename what is at that path, which has
/// already been walked: it has no links and starts with a backslash.
pub fn may_change(drive: char, path: &str, kind: Kind) -> Result<(), Status> {
    let level = level();
    if level >= integrity::HIGH {
        let is_of_keeper = level < integrity::SYSTEM && drive == 'C' && is_keeper_file(path);
        return match is_of_keeper {
            true => Err(Status::ACCESS_DENIED),
            false => Ok(()),
        };
    }
    let mut path: String = path.to_lowercase();
    if level >= integrity::MEDIUM {
        let trimmed = path.trim_end_matches('\\').len();
        path.truncate(trimmed);
        // As in Windows, at the root anyone can create folders, but not files: that is where what
        // the machine starts with is.
        let is_at_root = path.rfind('\\').is_none_or(|at| at == 0);
        let is_fixed = path.is_empty()
            || is_at_root && (kind == Kind::File || FIXED_FOLDERS.contains(&path.as_str()));
        // The folders themselves count too.
        path.push('\\');
        let is_system = is_fixed || SYSTEM_FOLDERS.iter().any(|folder| path.starts_with(folder));
        return match drive == 'C' && is_system {
            true => Err(Status::ACCESS_DENIED),
            false => Ok(()),
        };
    }
    let is_inside = |folder: &&str| path.len() > folder.len() && path.starts_with(*folder);
    match drive == 'C' && LOW_FOLDERS.iter().any(|folder| is_inside(folder)) {
        true => Ok(()),
        false => Err(Status::ACCESS_DENIED),
    }
}
