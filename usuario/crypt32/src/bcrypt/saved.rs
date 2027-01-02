//! What the guardian keeps, in a folder that the kernel only lets it see: each key in a file, and
//! the authorities that the user trusts. Everything is encrypted with a key that is also there, for
//! whoever only takes one of the files.

use super::Pair;
use super::digest::{Kind, plain};
use super::keeper::{Parts, Reader};
use crate::protect::{self, OF_KEEPER, with_nul};
use crate::{Result, error, file};
use alloc::string::String;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn FindClose(search: u64) -> i32;
    fn FindFirstFileW(pattern: *const u16, found: *mut Found) -> u64;
    fn FindNextFileW(search: u64, found: *mut Found) -> i32;
    fn GetLastError() -> u32;
}

/// `WIN32_FIND_DATAW`, as far as it is looked at.
#[repr(C)]
struct Found {
    about: [u32; 11],
    name: [u16; 260],
    short: [u16; 14],
}

const _: () = assert!(size_of::<Found>() == 592);

/// Where a key is: its name and whose it is.
#[derive(Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub of_machine: bool,
    /// The number of the account that it is of. Only the guardian says it: the programs do not know.
    pub user: u32,
}

/// That of the user that windrost comes with.
pub const USUAL: u32 = 1000;

pub struct Saved {
    pub name: String,
    pub algorithm: String,
    pub exports: u32,
    pub uses: u32,
    pub pair: Pair,
    /// What the user is told about it.
    pub about: String,
    /// It asks every time.
    pub asks: bool,
    /// The program that made it or brought it, and those that the user has allowed.
    pub owner: String,
    pub allowed: Vec<String>,
}

/// The version of what is inside.
const START: &[u8] = b"mios2";
/// That way, nothing else that is protected can pass for a key.
const PURPOSE: &[u8] = b"ncrypt.dll";

/// The one of the guardian, or one inside it.
pub fn folder(inside: &str) -> String {
    let mut folder = alloc::format!("C:{}", comun::keeper::FOLDER);
    let make = |folder: &str| {
        // SAFETY: the text ends in a null. If it already exists, so much the better.
        unsafe { CreateDirectoryW(with_nul(folder).as_ptr(), 0) };
    };
    make(&folder);
    if !inside.is_empty() {
        folder = alloc::format!("{folder}\\{inside}");
        make(&folder);
    }
    folder
}

const KEYS: &str = "keys";

/// The names of what there is in a folder.
fn list(folder: &str) -> Vec<String> {
    const NONE: u64 = u64::MAX;
    let mut found = Found {
        about: [0; 11],
        name: [0; 260],
        short: [0; 14],
    };
    let mut all = Vec::new();
    // SAFETY: the text ends in a null, and the search is closed.
    unsafe {
        let pattern = with_nul(&alloc::format!("{folder}\\*"));
        let search = FindFirstFileW(pattern.as_ptr(), &mut found);
        if search == NONE {
            return all;
        }
        loop {
            let name = found.name.split(|&unit| unit == 0).next();
            let name = String::from_utf16_lossy(name.unwrap_or_default());
            // Not those half written nor the folders themselves.
            if !name.contains('.') {
                all.push(name);
            }
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        FindClose(search);
    }
    all
}

pub fn remove(path: &str) -> Result {
    // SAFETY: the text ends in a null.
    unsafe {
        match DeleteFileW(with_nul(path).as_ptr()) {
            0 => Err(GetLastError()),
            _ => Ok(()),
        }
    }
}

impl Place {
    /// As the programs say it.
    pub fn new(name: String, of_machine: bool) -> Self {
        Self {
            name,
            of_machine,
            user: USUAL,
        }
    }

    /// What it is called for the programs: two names that only differ in the case are the same.
    pub fn file(&self) -> String {
        let hash = plain(Kind::Sha256, &[self.name.to_lowercase().as_bytes()]);
        let hash = hash[..20].iter();
        hash.map(|byte| alloc::format!("{byte:02x}")).collect()
    }

    fn path(&self) -> String {
        let folder = folder(KEYS);
        alloc::format!(
            "{folder}\\{}{}",
            start(self.of_machine, self.user),
            self.file()
        )
    }

    pub fn load(&self) -> Result<Saved> {
        read(&self.path(), START)
    }

    pub fn delete(&self) -> Result {
        remove(&self.path())
    }
}

/// Those of the machine and those of each user are together.
fn start(of_machine: bool, user: u32) -> String {
    match (of_machine, user) {
        (true, _) => "m-".into(),
        (_, USUAL) => "u-".into(),
        (_, user) => alloc::format!("u{user}-"),
    }
}

/// `version` is what it has to start with.
fn read(path: &str, version: &[u8]) -> Result<Saved> {
    // SAFETY: the text ends in a null.
    let data = unsafe { file::read(with_nul(path).as_ptr()) }.ok_or(error::FILE_NOT_FOUND)?;
    let data = protect::unprotect(&data, PURPOSE).unwrap_or(Err(error::INVALID_DATA))?;
    let data = data.0.strip_prefix(version).ok_or(error::INVALID_DATA)?;
    parse(data).ok_or(error::INVALID_DATA)
}

fn parse(data: &[u8]) -> Option<Saved> {
    let mut parts = Reader(data);
    let (name, algorithm) = (parts.text()?, parts.text()?);
    let (exports, uses) = (parts.number()?, parts.number()?);
    let pair = Pair::from_pkcs8(parts.take()?, algorithm.starts_with("ECDH")).ok()?;
    Some(Saved {
        name,
        algorithm,
        exports,
        uses,
        pair,
        // The first version did not have the rest.
        about: parts.text().unwrap_or_default(),
        asks: parts.number().unwrap_or_default() != 0,
        owner: parts.text().unwrap_or_default(),
        allowed: core::iter::from_fn(|| parts.text()).collect(),
    })
}

impl Saved {
    /// If there is already one with that name, it only changes with `replaces`.
    pub fn save(&self, of_machine: bool, user: u32, replaces: bool) -> Result {
        let key = self.pair.to_pkcs8().map_err(|_| error::KEY_NOT_SUPPORTED)?;
        let mut parts = Parts(START.to_vec())
            .put(self.name.as_bytes())
            .put(self.algorithm.as_bytes())
            .number(self.exports)
            .number(self.uses)
            .put(&key)
            .put(self.about.as_bytes())
            .number(self.asks as u32)
            .put(self.owner.as_bytes());
        for program in &self.allowed {
            parts = parts.put(program.as_bytes());
        }
        let data = protect::protect(&parts.0, &[], PURPOSE, OF_KEEPER)?;
        let place = Place {
            name: self.name.clone(),
            of_machine,
            user,
        };
        protect::write_whole(&place.path(), &data, replaces)
    }
}

/// Those that can be read, in the order of their names.
pub fn all(of_machine: bool, user: u32) -> Vec<Saved> {
    let folder = folder(KEYS);
    let names = list(&folder).into_iter();
    let start = start(of_machine, user);
    let names = names.filter(|name| name.starts_with(&start));
    let all = names.filter_map(|name| read(&alloc::format!("{folder}\\{name}"), START).ok());
    let mut all: Vec<Saved> = all.collect();
    all.sort_by_key(|saved| saved.name.to_lowercase());
    all
}

/// Those that programs kept before there was a guardian, and where.
pub fn old_ones(of_machine: bool) -> Vec<(String, Saved)> {
    const OLD_START: &[u8] = b"mios1";
    let Ok(folder) = protect::path_of(of_machine, &["Crypto", "Keys"], |_| {}) else {
        return Vec::new();
    };
    let paths = list(&folder).into_iter();
    let paths = paths.map(|name| alloc::format!("{folder}\\{name}"));
    paths
        .filter_map(|path| read(&path, OLD_START).ok().map(|saved| (path, saved)))
        .collect()
}

// --- The authorities ---

const ROOTS: &[u8] = b"roots";

fn roots_path(user: u32) -> String {
    let folder = folder("");
    match user {
        USUAL => alloc::format!("{folder}\\roots"),
        user => alloc::format!("{folder}\\roots-{user}"),
    }
}

/// The hashes (SHA-256) of those that a user has accepted.
pub fn roots(user: u32) -> Vec<[u8; 32]> {
    // SAFETY: the text ends in a null.
    let data = unsafe { file::read(with_nul(&roots_path(user)).as_ptr()) };
    let data = data.and_then(|data| protect::unprotect(&data, ROOTS)?.ok());
    data.map_or(Vec::new(), |(data, _)| data.as_chunks().0.to_vec())
}

pub fn save_roots(roots: &[[u8; 32]], user: u32) -> Result {
    let data = protect::protect(roots.as_flattened(), &[], ROOTS, OF_KEEPER)?;
    protect::write_whole(&roots_path(user), &data, true)
}
