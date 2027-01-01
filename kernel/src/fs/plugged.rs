//! The drives that can be plugged in and unplugged at any time, such as USB sticks. They go from `D:`
//! onwards. What is written reaches them right away, and what remains to be saved, within a second.

use super::disk::{Disk, Drive};
use super::{Files, OpenOptions, Result, Volume, WRITE_ACCESS, shared};
use crate::sync::Mutex;
use crate::{limine, println, window};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{DriveMap, Status, file};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub struct Local {
    pub letter: char,
    is_removable: bool,
    pub can_write: bool,
    /// Its format.
    pub system: &'static str,
    /// Which volume of the computer it is: that of `C:` is the first one.
    number: u32,
    pub serial: u32,
    pub label: Mutex<String>,
    is_gone: AtomicBool,
    files: Mutex<Files>,
}

static LOCALS: Mutex<Vec<Arc<Local>>> = Mutex::new(Vec::new());
/// Taken while a letter is chosen, by any kind of drive.
pub static LETTERS: Mutex<()> = Mutex::new(());

pub fn all() -> Vec<Arc<Local>> {
    LOCALS.lock().clone()
}

pub fn find(letter: char) -> Option<Arc<Local>> {
    let locals = LOCALS.lock();
    locals.iter().find(|local| local.letter == letter).cloned()
}

/// The drive for records. With `C:` in memory no other one is opened.
pub fn records() -> Option<char> {
    let locals = LOCALS.lock();
    let first = locals.first().filter(|local| local.can_write)?;
    limine::has(limine::IN_MEMORY).then_some(first.letter)
}

impl Local {
    pub fn with<T>(&self, action: impl FnOnce(&mut Files) -> Result<T>) -> Result<T> {
        if self.is_gone.load(Ordering::Relaxed) {
            return Err(Status::NO_SUCH_DEVICE);
        }
        super::with(&mut self.files.lock(), action).finish()
    }

    /// With the values of `GetDriveType`.
    pub fn kind(&self) -> u8 {
        match self.is_removable {
            true => DriveMap::REMOVABLE,
            false => DriveMap::FIXED,
        }
    }

    pub fn device(&self) -> String {
        alloc::format!(r"\Device\HarddiskVolume{}", self.number)
    }

    pub fn open(&self, path: &str, access: u32, options: &OpenOptions) -> Result<(u64, u64)> {
        if self.can_write {
            return self.with(|files| files.open(path, access, options));
        }
        let changes = WRITE_ACCESS | file::WRITE_ATTRIBUTES | file::DELETE;
        let opens = matches!(options.disposition, file::OPEN | file::OPEN_IF);
        if access & changes != 0 || !opens {
            return Err(Status::MEDIA_WRITE_PROTECTED);
        }
        let only_open = OpenOptions {
            disposition: file::OPEN,
            ..*options
        };
        match self.with(|files| files.open(path, access, &only_open)) {
            Err(Status::OBJECT_NAME_NOT_FOUND) if options.disposition != file::OPEN => {
                Err(Status::MEDIA_WRITE_PROTECTED)
            }
            result => result,
        }
    }
}

/// Makes a drive of a disk that has just been plugged in, which is never formatted. Returns its
/// letter.
pub fn plug(drive: Box<dyn Drive>, is_removable: bool, can_write: bool) -> Result<char> {
    static NEXT_NUMBER: AtomicU32 = AtomicU32::new(2);
    let disk = Disk::plugged(drive);
    let mut volume = match limine::has(limine::IN_MEMORY) {
        true => {
            let serial = limine::option(limine::RECORDS);
            let serial = serial.and_then(|serial| u32::from_str_radix(serial, 16).ok());
            // With another stick with the same image, only the first one.
            let serial = serial.filter(|_| records().is_none());
            Volume::open_records(disk, serial.ok_or(Status::UNRECOGNIZED_VOLUME)?)?
        }
        false => Volume::open(disk)?,
    };
    let can_write = can_write && volume.can_write();
    let (serial, label) = volume.identity()?;
    let letters = LETTERS.lock();
    let is_free = |&letter: &char| find(letter).is_none() && shared::drive(letter).is_none();
    let letter = ('D'..='Z').find(is_free);
    let letter = letter.ok_or(Status::NO_MEMORY)?;
    let only = if can_write { "" } else { ", solo para leer" };
    println!("USB: {letter}: es «{label}»{only}");
    LOCALS.lock().push(Arc::new(Local {
        letter,
        is_removable,
        can_write,
        system: volume.system(),
        number: NEXT_NUMBER.fetch_add(1, Ordering::Relaxed),
        serial,
        label: Mutex::new(label),
        is_gone: AtomicBool::new(false),
        files: Mutex::new(Files::new(letter, volume)),
    }));
    drop(letters);
    window::drives_changed();
    Ok(letter)
}

/// It is no longer there. What is still open in it fails from now on.
pub fn unplug(letter: char) {
    let gone = {
        let mut locals = LOCALS.lock();
        let at = locals.iter().position(|local| local.letter == letter);
        at.map(|at| locals.remove(at))
    };
    let Some(gone) = gone else { return };
    _ = gone.with(|files| {
        files.stop_all_watching();
        Ok(())
    });
    gone.is_gone.store(true, Ordering::Relaxed);
    println!("USB: {letter}: ya no está");
    window::drives_changed();
}

/// Whether something is open in it.
pub fn is_used(letter: char) -> bool {
    let is_open = |files: &mut Files| Ok(!files.open.is_empty());
    find(letter).is_some_and(|local| local.with(is_open) == Ok(true))
}

/// Leaves it as any other system expects it and takes it away, unless something is open in it.
pub fn let_go(letter: char) -> Result {
    let Some(local) = find(letter) else {
        return Ok(());
    };
    local.with(|files| {
        if !files.open.is_empty() {
            return Err(Status::DEVICE_BUSY);
        }
        files.volume.flush()?;
        files.remove_pending();
        files.volume.finish()?;
        // Nobody opens anything between both things.
        local.is_gone.store(true, Ordering::Relaxed);
        Ok(())
    })?;
    unplug(letter);
    Ok(())
}

/// Saves whatever has changed in one of them. It has to be called every so often. If it fails,
/// whoever calls will notice that it is no longer there.
pub fn save(letter: char) {
    if let Some(local) = find(letter) {
        _ = local.with(|files| files.volume.tick());
    }
}

/// Leaves them all as any other system expects them, before powering off.
pub fn finish() {
    for local in all() {
        let result = local.with(|files| {
            files.volume.flush()?;
            files.remove_pending();
            files.volume.finish()
        });
        if let Err(error) = result {
            println!("{}: error {:#x} al guardar", local.letter, error.0);
        }
    }
}
