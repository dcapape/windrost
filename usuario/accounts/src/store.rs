//! The accounts in the disk, in the folder that only the programs of the system can read. What
//! changes is written whole in another file, which then takes the place of the other one: a power cut
//! leaves one of the two. The one before stays too, in case the disk damages the last one.

use accounts::model::Accounts;
use accounts::{Answer, error};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

fn path(name: &str) -> PathBuf {
    PathBuf::from(r"C:\Windows\keeper").join(name)
}

pub fn code(error: io::Error) -> u32 {
    error.raw_os_error().unwrap_or(0) as u32
}

fn read() -> Answer<Accounts> {
    const DAMAGED: u32 = error::INVALID_DATA;
    let mut is_missing = true;
    for name in ["accounts", "accounts.old"] {
        match fs::read(path(name)) {
            Ok(data) => match Accounts::read(&data) {
                Ok(all) => return Ok(all),
                Err(_) => is_missing = false,
            },
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(code(error)),
        }
    }
    // If they were there and cannot be read, nobody goes in with those of a new windrost.
    match is_missing {
        true => Ok(Accounts::default()),
        false => Err(DAMAGED),
    }
}

fn write(all: &Accounts) -> io::Result<()> {
    let [now, old, new] = ["accounts", "accounts.old", "accounts.new"].map(path);
    fs::create_dir_all(path(""))?;
    let mut file = File::create(&new)?;
    file.write_all(&all.write())?;
    file.sync_all()?;
    drop(file);
    // Only a good one takes the place of the one before.
    if fs::read(&now).is_ok_and(|data| Accounts::read(&data).is_ok()) {
        fs::copy(&now, &old)?;
    }
    fs::rename(&new, &now)
}

static ALL: Mutex<Option<Accounts>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Accounts>> {
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What there is now.
pub fn all() -> Answer<Accounts> {
    let mut all = lock();
    if all.is_none() {
        *all = Some(read()?);
    }
    all.clone().ok_or(error::INVALID_DATA)
}

/// Changes something. If it cannot be written, nothing has happened.
pub fn change<T>(act: impl FnOnce(&mut Accounts) -> Answer<T>) -> Answer<T> {
    let mut all = lock();
    let mut new = match all.as_ref() {
        Some(all) => all.clone(),
        None => read()?,
    };
    let result = act(&mut new)?;
    write(&new).map_err(code)?;
    *all = Some(new);
    Ok(result)
}
