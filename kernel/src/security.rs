//! What each program may do. There is only one user, but not all of the programs have to be trusted
//! the same: each one has credentials (a token) with an integrity level, as in Windows, which its
//! children inherit and which can only go down.
//!
//! Nobody changes anything that belongs to someone of a higher level: neither its processes, nor
//! its named objects, nor its windows, nor the files. The disk is FAT and has no room for the level
//! of each file, so it depends on the folder where it is (see `may_change`). Reading files is not
//! restricted, as in Windows.

use crate::object::Object;
use crate::process::Process;
use crate::scheduler;
use alloc::string::String;
use alloc::sync::Arc;
use comun::keeper;
use comun::nt::{Status, file, integrity, rights};
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

/// The credentials of a process, or those that one of its threads takes for a while.
pub struct Token {
    level: AtomicU32,
}

impl Token {
    pub fn new(level: u32) -> Arc<Self> {
        Arc::new(Self {
            level: AtomicU32::new(level),
        })
    }

    pub fn level(&self) -> u32 {
        self.level.load(SeqCst)
    }

    /// There is no way back up.
    pub fn lower(&self, level: u32) -> Result<(), Status> {
        match self.level.fetch_min(level, SeqCst) >= level {
            true => Ok(()),
            false => Err(Status::PRIVILEGE_NOT_HELD),
        }
    }
}

/// The level with which the current thread acts. What the kernel does on its own has no limits.
pub fn level() -> u32 {
    scheduler::current_thread().map_or(integrity::SYSTEM, |thread| thread.level())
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
        _ => None,
    }
}

/// Whether handles to it are checked.
pub fn is_checked(object: &Object) -> bool {
    meaning(object).is_some()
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

/// Whether the current thread can open what is at that path to do that with it. What the guardian
/// keeps is not for anyone else, not even to look at; and the folders where it is cannot change
/// their name, because then it would be somewhere else.
pub fn may_open(drive: char, path: &str, access: u32) -> Result<(), Status> {
    if level() >= integrity::SYSTEM || drive != 'C' {
        return Ok(());
    }
    let path = path.trim_end_matches('\\').to_lowercase();
    let is_in = |folder: &str, path: &str| {
        let rest = path.strip_prefix(folder);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
    };
    let is_kept = is_in(keeper::FOLDER, &path);
    let holds = is_in(&path, keeper::FOLDER)
        || is_in(&path, keeper::SYSTEM)
        || level() < integrity::HIGH && FIXED_FOLDERS.contains(&path.as_str());
    let moves = access & file::DELETE != 0 && holds;
    match is_kept || moves {
        true => Err(Status::ACCESS_DENIED),
        false => Ok(()),
    }
}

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

/// Those that the guardian is made of. They only change when mi-os itself is updated.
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
    match drive == 'C' && LOW_FOLDERS.iter().any(|folder| is_inside(&folder)) {
        true => Ok(()),
        false => Err(Status::ACCESS_DENIED),
    }
}
