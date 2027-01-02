//! The accounts and the local policy in the disk, in the folder that only the programs of the system
//! can read. What changes is written whole in another file, which then takes the place of the other
//! one: a power cut leaves one of the two. The one before stays too, in case the disk damages the
//! last one.

use accounts::model::Accounts;
use accounts::policy::Policy;
use accounts::sealed::{Hashes, SystemKey};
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

/// What can be kept, each one in its file.
pub trait Kept: Clone + Default {
    const NAME: &str;

    fn decode(data: &[u8]) -> Answer<Self>;
    fn encode(&self) -> Vec<u8>;
}

impl Kept for Accounts {
    const NAME: &str = "accounts";

    fn decode(data: &[u8]) -> Answer<Self> {
        Self::read(data)
    }

    fn encode(&self) -> Vec<u8> {
        self.write()
    }
}

impl Kept for Policy {
    const NAME: &str = "policy";

    fn decode(data: &[u8]) -> Answer<Self> {
        Self::read(data)
    }

    fn encode(&self) -> Vec<u8> {
        self.write()
    }
}

/// Of these two, whatever cannot be read is as if it were not there: it is made again with the next
/// password that is right, and nobody comes in because of it.
impl Kept for Hashes {
    const NAME: &str = "hashes";

    fn decode(data: &[u8]) -> Answer<Self> {
        Ok(Self::read(data).unwrap_or_default())
    }

    fn encode(&self) -> Vec<u8> {
        self.write()
    }
}

impl Kept for Option<SystemKey> {
    const NAME: &str = "key";

    fn decode(data: &[u8]) -> Answer<Self> {
        Ok(data.try_into().ok())
    }

    fn encode(&self) -> Vec<u8> {
        self.iter().flatten().copied().collect()
    }
}

pub struct Store<T>(Mutex<Option<T>>);

pub static ACCOUNTS: Store<Accounts> = Store::new();
pub static POLICY: Store<Policy> = Store::new();
pub static HASHES: Store<Hashes> = Store::new();
static KEY: Store<Option<SystemKey>> = Store::new();

/// What `HASHES` is encrypted with. It is made the first time.
pub fn key() -> Answer<SystemKey> {
    match KEY.get()? {
        Some(key) => Ok(key),
        // Somebody else may have made it meanwhile.
        None => KEY.change(|key| match key {
            Some(key) => Ok(*key),
            None => Ok(*key.insert(crate::native::random()?)),
        }),
    }
}

impl<T: Kept> Store<T> {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn read() -> Answer<T> {
        const DAMAGED: u32 = error::INVALID_DATA;
        let mut is_missing = true;
        for name in [T::NAME.into(), format!("{}.old", T::NAME)] {
            match fs::read(path(&name)) {
                Ok(data) => match T::decode(&data) {
                    Ok(all) => return Ok(all),
                    Err(_) => is_missing = false,
                },
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(code(error)),
            }
        }
        // If they were there and cannot be read, nobody goes in with those of a new windrost.
        match is_missing {
            true => Ok(T::default()),
            false => Err(DAMAGED),
        }
    }

    fn write(all: &T) -> io::Result<()> {
        let [now, old, new] = ["", ".old", ".new"].map(|end| path(&format!("{}{end}", T::NAME)));
        fs::create_dir_all(path(""))?;
        let mut file = File::create(&new)?;
        file.write_all(&all.encode())?;
        file.sync_all()?;
        drop(file);
        // Only a good one takes the place of the one before.
        if fs::read(&now).is_ok_and(|data| T::decode(&data).is_ok()) {
            fs::copy(&now, &old)?;
        }
        fs::rename(&new, &now)
    }

    fn lock(&self) -> MutexGuard<'_, Option<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What there is now.
    pub fn get(&self) -> Answer<T> {
        let mut all = self.lock();
        if all.is_none() {
            *all = Some(Self::read()?);
        }
        all.clone().ok_or(error::INVALID_DATA)
    }

    /// Changes something. If it cannot be written, nothing has happened.
    pub fn change<R>(&self, act: impl FnOnce(&mut T) -> Answer<R>) -> Answer<R> {
        let mut all = self.lock();
        let mut new = match all.as_ref() {
            Some(all) => all.clone(),
            None => Self::read()?,
        };
        let result = act(&mut new)?;
        Self::write(&new).map_err(code)?;
        *all = Some(new);
        Ok(result)
    }
}

pub fn all() -> Answer<Accounts> {
    ACCOUNTS.get()
}

pub fn change<R>(act: impl FnOnce(&mut Accounts) -> Answer<R>) -> Answer<R> {
    ACCOUNTS.change(act)
}
