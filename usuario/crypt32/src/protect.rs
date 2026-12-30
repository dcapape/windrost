//! `CryptProtectData`: storing an encrypted secret without having to store the key. There is one
//! for the user and another for the machine, each in its own file.
//!
//! The disk has no permissions, so whoever can read that file can read the secrets: this protects
//! against someone who takes only the data, not against someone who takes the disk.

use crate::bcrypt::{self, Kind, Mode, Secret, keyed};
use crate::memory::local;
use crate::{Blob, Bool, Result, error, file, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn GetLastError() -> u32;
    fn GetEnvironmentVariableW(name: *const u16, target: *mut u16, size: u32) -> u32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}

const KEY: usize = 32;
type Key = [u8; KEY];

pub fn with_nul(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The user's key, the machine's or the guardian's, by its flag. The first time, it is made up.
fn master(whose: u32) -> Result<Key> {
    static KNOWN: Lock<[Option<Key>; 3]> = Lock::new([None; 3]);
    let at = match whose {
        0 => 0,
        OF_MACHINE => 1,
        _ => 2,
    };
    let mut known = KNOWN.lock();
    if let Some(key) = known[at] {
        return Ok(key);
    }
    let folder = match whose {
        OF_KEEPER => bcrypt::keeper_folder(),
        _ => folder(whose == OF_MACHINE, &["Protect"])?,
    };
    let key = read_or_make(&folder)?;
    known[at] = Some(key);
    Ok(key)
}

/// A folder of the user or of the machine, inside the one for the data of programs. If it is not
/// there, it is made.
fn folder(of_machine: bool, parts: &[&str]) -> Result<String> {
    path_of(of_machine, parts, |folder| {
        // SAFETY: the text ends in a null. If it already exists, so much the better.
        unsafe { CreateDirectoryW(with_nul(folder).as_ptr(), 0) };
    })
}

/// The same, doing something with each of the folders on the way.
pub fn path_of(of_machine: bool, parts: &[&str], visit: impl Fn(&str)) -> Result<String> {
    let (variable, start): (_, &[&str]) = match of_machine {
        true => ("SystemDrive", &["ProgramData"]),
        false => ("USERPROFILE", &["AppData", "Roaming"]),
    };
    let mut folder = [0u16; 260];
    // SAFETY: what is stated fits.
    let length = unsafe {
        let name = with_nul(variable);
        GetEnvironmentVariableW(name.as_ptr(), folder.as_mut_ptr(), folder.len() as u32) as usize
    };
    if length == 0 || length >= folder.len() {
        return Err(error::FILE_NOT_FOUND);
    }
    let mut folder = String::from_utf16_lossy(&folder[..length]);
    for part in start.iter().chain(&["Microsoft"]).chain(parts) {
        folder = alloc::format!("{folder}\\{part}");
        visit(&folder);
    }
    Ok(folder)
}

/// Writes a file apart and gives it its name at the end: that way nobody reads half of it. If
/// there is already one, it only changes with `replaces`.
pub fn write_whole(path: &str, data: &[u8], replaces: bool) -> Result {
    const REPLACE_EXISTING: u32 = 1;
    // SAFETY: the texts end in a null.
    unsafe {
        let new = with_nul(&alloc::format!("{path}-{}.tmp", GetCurrentProcessId()));
        let flags = if replaces { REPLACE_EXISTING } else { 0 };
        file::write(&new, data)?;
        if MoveFileExW(new.as_ptr(), with_nul(path).as_ptr(), flags) == 0 {
            let error = GetLastError();
            DeleteFileW(new.as_ptr());
            return Err(error);
        }
    }
    Ok(())
}

fn read_or_make(folder: &str) -> Result<Key> {
    let name = alloc::format!("{folder}\\clave.bin");
    let path = with_nul(&name);
    let read = || {
        // SAFETY: same as above.
        let data = unsafe { file::read(path.as_ptr()) }?;
        Key::try_from(&data[..]).ok()
    };
    if let Some(key) = read() {
        return Ok(key);
    }
    let mut key = [0; KEY];
    bcrypt::random(&mut key);
    // If another program gets there first, its key is the one used.
    let written = write_whole(&name, &key, false);
    read().ok_or(written.err().unwrap_or(error::INVALID_DATA))
}

/// What goes in front: the version and who encrypted it, as in Windows, and then what is specific
/// to this.
const START: [u8; 20] = [
    1, 0, 0, 0, 0xD0, 0x8C, 0x9D, 0xDF, 0x01, 0x15, 0xD1, 0x11, 0x8C, 0x7A, 0x00, 0xC0, 0x4F, 0xC2,
    0x97, 0xEB,
];
pub const OF_MACHINE: u32 = 4;
/// Only the guardian can read its key.
pub const OF_KEEPER: u32 = 0x8000_0000;
const SALT: usize = 32;
const BLOCK: usize = 16;
/// The keyed hash that goes at the end.
const SEAL: usize = 32;

/// One key for encrypting and another for the hash, different for each secret.
fn keys(master: &Key, salt: &[u8], entropy: &[u8]) -> (Key, Key) {
    let both = keyed(Kind::Sha512, master, &[salt, entropy]);
    let (mut first, mut second) = ([0; KEY], [0; KEY]);
    first.copy_from_slice(&both[..KEY]);
    second.copy_from_slice(&both[KEY..]);
    (first, second)
}

fn whose(flags: u32) -> u32 {
    match flags & OF_KEEPER {
        0 => flags & OF_MACHINE,
        _ => OF_KEEPER,
    }
}

pub fn protect(data: &[u8], description: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>> {
    let mut salt = [0; SALT];
    bcrypt::random(&mut salt);
    let whose = whose(flags);
    let (key, seal) = keys(&master(whose)?, &salt, entropy);
    let mut body = (description.len() as u32).to_le_bytes().to_vec();
    body.extend(description);
    body.extend(data);
    // The last block is padded with the number of spare bytes.
    let padding = BLOCK - body.len() % BLOCK;
    body.resize(body.len() + padding, padding as u8);
    let secret = Secret::new(&key).ok_or(error::INVALID_DATA)?;
    // The key is not repeated, so it can always start the same way.
    secret.blocks(Mode::Cbc, &mut [0; BLOCK], &mut body, true);
    let mut whole = [&START[..], &whose.to_le_bytes(), &salt, &body].concat();
    let end = keyed(Kind::Sha256, &seal, &[&whole]);
    whole.extend(end);
    Ok(whole)
}

/// What was stored, and its description.
pub fn unprotect(whole: &[u8], entropy: &[u8]) -> Option<Result<(Vec<u8>, Vec<u8>)>> {
    let (whole, end) = whole.split_at_checked(whole.len().checked_sub(SEAL)?)?;
    let rest = whole.strip_prefix(&START)?;
    let (flags, rest) = rest.split_first_chunk::<4>()?;
    let (salt, body) = rest.split_at_checked(SALT)?;
    let master = match master(whose(u32::from_le_bytes(*flags))) {
        Ok(master) => master,
        Err(error) => return Some(Err(error)),
    };
    let (key, seal) = keys(&master, salt, entropy);
    let right = keyed(Kind::Sha256, &seal, &[whole]);
    // Without stopping at the first one that does not match, which would reveal how far it got.
    let differences = right.iter().zip(end).fold(0, |all, (a, b)| all | (a ^ b));
    if differences != 0 || body.is_empty() || !body.len().is_multiple_of(BLOCK) {
        return None;
    }
    let mut body = body.to_vec();
    Secret::new(&key)?.blocks(Mode::Cbc, &mut [0; BLOCK], &mut body, false);
    let padding = *body.last()? as usize;
    body.truncate(body.len().checked_sub(padding)?);
    let (length, rest) = body.split_first_chunk::<4>()?;
    let (description, data) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
    Some(Ok((data.to_vec(), description.to_vec())))
}

unsafe fn optional<'a>(blob: *const Blob) -> &'a [u8] {
    // SAFETY: the caller guarantees it.
    unsafe { blob.as_ref().map_or(&[], |blob| blob.bytes()) }
}

/// It never asks the user anything.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptProtectData(
    data: *const Blob,
    description: *const u16,
    entropy: *const Blob,
    _reserved: u64,
    _prompt: u64,
    flags: u32,
    target: *mut Blob,
) -> Bool {
    if data.is_null() || target.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut text = Vec::new();
        if !description.is_null() {
            let units = (0..).map(|at| description.add(at).read_unaligned());
            text.extend(
                units
                    .take_while(|&unit| unit != 0)
                    .flat_map(u16::to_le_bytes),
            );
        }
        let done = protect(
            (*data).bytes(),
            &text,
            optional(entropy),
            flags & OF_MACHINE,
        );
        finish(done.map(|whole| {
            *target = Blob {
                size: whole.len() as u32,
                data: local(&whole),
            }
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptUnprotectData(
    data: *const Blob,
    description: *mut *mut u8,
    entropy: *const Blob,
    _reserved: u64,
    _prompt: u64,
    _flags: u32,
    target: *mut Blob,
) -> Bool {
    if data.is_null() || target.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let done = unprotect((*data).bytes(), optional(entropy));
        finish(
            done.unwrap_or(Err(error::INVALID_DATA))
                .map(|(plain, text)| {
                    *target = Blob {
                        size: plain.len() as u32,
                        data: local(&plain),
                    };
                    if !description.is_null() {
                        *description = local(&[&text[..], &[0, 0]].concat());
                    }
                }),
        )
    }
}

/// The same without room to leave anything else: only for updating the key, which does not change.
#[unsafe(no_mangle)]
pub extern "system" fn CryptUpdateProtectedState(
    _owner: u64,
    _password: u64,
    _flags: u32,
    succeeded: *mut u32,
    failed: *mut u32,
) -> Bool {
    for number in [succeeded, failed] {
        if !number.is_null() {
            // SAFETY: the caller guarantees it.
            unsafe { *number = 0 };
        }
    }
    finish(Ok(()))
}

// --- Data in memory ---

/// Whole blocks, in place. The key belongs to this process or to the user.
unsafe fn in_memory(data: *mut u8, size: u32, flags: u32, encrypts: bool) -> Result {
    const FOR_OTHERS: u32 = 1;
    const FOR_USER: u32 = 2;
    static OWN: Lock<Option<Key>> = Lock::new(None);
    if data.is_null() || size == 0 || !(size as usize).is_multiple_of(BLOCK) {
        return Err(error::INVALID_PARAMETER);
    }
    let key = match flags {
        FOR_OTHERS | FOR_USER => {
            let master = master(if flags == FOR_OTHERS { OF_MACHINE } else { 0 })?;
            keys(&master, b"memoria", &[]).0
        }
        _ => *OWN.lock().get_or_insert_with(|| {
            let mut key = [0; KEY];
            bcrypt::random(&mut key);
            key
        }),
    };
    // SAFETY: the caller guarantees it.
    let data = unsafe { core::slice::from_raw_parts_mut(data, size as usize) };
    let secret = Secret::new(&key).ok_or(error::INVALID_DATA)?;
    secret.blocks(Mode::Cbc, &mut [0; BLOCK], data, encrypts);
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptProtectMemory(data: *mut u8, size: u32, flags: u32) -> Bool {
    // SAFETY: the caller guarantees it.
    finish(unsafe { in_memory(data, size, flags, true) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptUnprotectMemory(data: *mut u8, size: u32, flags: u32) -> Bool {
    // SAFETY: the caller guarantees it.
    finish(unsafe { in_memory(data, size, flags, false) })
}
