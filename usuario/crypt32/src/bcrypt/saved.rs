//! The keys with a name, which are still there the next time: each one in a file, where Windows has
//! its own and encrypted like what `CryptProtectData` protects, with the key of the user or of the
//! machine. There is no other protection: no TPM and no question before using them.

use super::Pair;
use super::digest::{Kind, plain};
use crate::protect::{self, OF_MACHINE, with_nul};
use crate::{Result, error, file};
use alloc::string::String;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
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
}

pub struct Saved {
    pub name: String,
    pub algorithm: String,
    pub exports: u32,
    pub uses: u32,
    pub pair: Pair,
}

/// The version of what is inside.
const START: &[u8] = b"mios1";
/// That way, nothing else that is protected can pass for a key.
const PURPOSE: &[u8] = b"ncrypt.dll";

fn folder(of_machine: bool) -> Result<String> {
    protect::folder(of_machine, &["Crypto", "Keys"])
}

impl Place {
    /// What its file is called: two names that only differ in the case are the same.
    pub fn file(&self) -> String {
        let hash = plain(Kind::Sha256, &[self.name.to_lowercase().as_bytes()]);
        let hash = hash[..20].iter();
        hash.map(|byte| alloc::format!("{byte:02x}")).collect()
    }

    fn path(&self) -> Result<String> {
        let folder = folder(self.of_machine)?;
        Ok(alloc::format!("{folder}\\{}", self.file()))
    }

    pub fn load(&self) -> Result<Saved> {
        read(&self.path()?)
    }

    pub fn exists(&self) -> bool {
        self.load().is_ok()
    }

    pub fn delete(&self) -> Result {
        // SAFETY: the text ends in a null.
        unsafe {
            match DeleteFileW(with_nul(&self.path()?).as_ptr()) {
                0 => Err(GetLastError()),
                _ => Ok(()),
            }
        }
    }
}

fn read(path: &str) -> Result<Saved> {
    // SAFETY: the text ends in a null.
    let data = unsafe { file::read(with_nul(path).as_ptr()) }.ok_or(error::FILE_NOT_FOUND)?;
    let data = protect::unprotect(&data, PURPOSE).unwrap_or(Err(error::INVALID_DATA))?;
    parse(&data.0).ok_or(error::INVALID_DATA)
}

fn parse(data: &[u8]) -> Option<Saved> {
    let mut rest = data.strip_prefix(START)?;
    let mut take = || {
        let (size, after) = rest.split_first_chunk::<4>()?;
        let (part, after) = after.split_at_checked(u32::from_le_bytes(*size) as usize)?;
        rest = after;
        Some(part)
    };
    let text = |part: &[u8]| String::from_utf8(part.to_vec()).ok();
    let number = |part: &[u8]| Some(u32::from_le_bytes(part.try_into().ok()?));
    let (name, algorithm) = (text(take()?)?, text(take()?)?);
    let (exports, uses) = (number(take()?)?, number(take()?)?);
    let pair = Pair::from_pkcs8(take()?, algorithm.starts_with("ECDH")).ok()?;
    Some(Saved {
        name,
        algorithm,
        exports,
        uses,
        pair,
    })
}

impl Saved {
    /// If there is already one with that name, it only changes with `replaces`.
    pub fn save(&self, of_machine: bool, replaces: bool) -> Result {
        let key = self.pair.to_pkcs8().map_err(|_| error::KEY_NOT_SUPPORTED)?;
        let mut data = START.to_vec();
        for part in [
            self.name.as_bytes(),
            self.algorithm.as_bytes(),
            &self.exports.to_le_bytes(),
            &self.uses.to_le_bytes(),
            &key,
        ] {
            data.extend((part.len() as u32).to_le_bytes());
            data.extend(part);
        }
        let flags = if of_machine { OF_MACHINE } else { 0 };
        let data = protect::protect(&data, &[], PURPOSE, flags)?;
        let place = Place {
            name: self.name.clone(),
            of_machine,
        };
        protect::write_whole(&place.path()?, &data, replaces)
    }
}

/// Those that can be read, in the order of their names.
pub fn all(of_machine: bool) -> Vec<Saved> {
    const NONE: u64 = u64::MAX;
    let Ok(folder) = folder(of_machine) else {
        return Vec::new();
    };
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
                all.extend(read(&alloc::format!("{folder}\\{name}")));
            }
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        FindClose(search);
    }
    all.sort_by_key(|saved: &Saved| saved.name.to_lowercase());
    all
}
