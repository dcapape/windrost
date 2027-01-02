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
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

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
    /// The controller and the place of the USB device where it is.
    pub place: Option<[u32; 2]>,
    is_gone: AtomicBool,
    /// Who has locked it, with `FSCTL_LOCK_VOLUME`. Zero if nobody. It only changes with `files` taken.
    locked: AtomicU64,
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

impl Files {
    /// Whether something is open, apart from the folders in which someone waits for changes.
    pub(super) fn has_open(&self) -> bool {
        let is_watching = |id: u64| self.watches.iter().any(|watch| watch.is_of(id));
        let mut handles = self.open.iter().flat_map(|shared| &shared.handles);
        handles.any(|handle| !is_watching(handle.id))
    }

    /// Saves everything and leaves the volume as if it had been powered off.
    fn settle(&mut self) -> Result {
        self.volume.flush()?;
        self.volume.finish()
    }
}

impl Local {
    pub(super) fn with<T>(&self, action: impl FnOnce(&mut Files) -> Result<T>) -> Result<T> {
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

    /// The number of its disk: that of `C:` is zero.
    pub fn disk_number(&self) -> u32 {
        self.number - 1
    }

    /// It no longer has a letter: it has been ejected or taken out.
    pub fn is_gone(&self) -> bool {
        self.is_gone.load(Ordering::Relaxed)
    }

    /// Whether something is open in it. Who only waits for changes in a folder, as the Explorer does,
    /// does not count: it is told that there is nothing more to wait for.
    pub fn is_used(&self) -> bool {
        self.with(|files| Ok(files.has_open())) == Ok(true)
    }

    fn check_lock(&self, who: u64) -> Result {
        match self.locked.load(Ordering::Relaxed) {
            0 => Ok(()),
            other if other == who => Ok(()),
            _ => Err(Status::ACCESS_DENIED),
        }
    }

    /// Saves what is left and, until it is unlocked, nobody opens anything in it.
    pub fn lock(&self, who: u64) -> Result {
        self.with(|files| {
            self.check_lock(who)?;
            if files.has_open() {
                return Err(Status::ACCESS_DENIED);
            }
            files.settle()?;
            self.locked.store(who, Ordering::Relaxed);
            Ok(())
        })
    }

    pub fn unlock(&self, who: u64) -> Result {
        self.with(|_| match self.locked.load(Ordering::Relaxed) == who {
            true => {
                self.locked.store(0, Ordering::Relaxed);
                Ok(())
            }
            false => Err(Status::NOT_LOCKED),
        })
    }

    /// Leaves it as any other system expects it. Unlike Windows, it does not close what the programs
    /// have open: with something open, it does nothing.
    pub fn dismount(&self, who: u64) -> Result {
        self.with(|files| {
            self.check_lock(who)?;
            if files.has_open() {
                return Err(Status::ACCESS_DENIED);
            }
            files.settle()
        })
    }

    pub fn open(&self, path: &str, access: u32, options: &OpenOptions) -> Result<(u64, u64)> {
        let open = |options: &OpenOptions| {
            self.with(|files| {
                self.check_lock(0)?;
                files.open(path, access, options)
            })
        };
        if self.can_write {
            return open(options);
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
        match open(&only_open) {
            Err(Status::OBJECT_NAME_NOT_FOUND) if options.disposition != file::OPEN => {
                Err(Status::MEDIA_WRITE_PROTECTED)
            }
            result => result,
        }
    }
}

/// Makes a drive of a disk that has just been plugged in, which is never formatted.
pub fn plug(
    drive: Box<dyn Drive>,
    is_removable: bool,
    can_write: bool,
    place: Option<[u32; 2]>,
) -> Result<Arc<Local>> {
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
    let local = Arc::new(Local {
        letter,
        is_removable,
        can_write,
        system: volume.system(),
        number: NEXT_NUMBER.fetch_add(1, Ordering::Relaxed),
        serial,
        label: Mutex::new(label),
        place,
        is_gone: AtomicBool::new(false),
        locked: AtomicU64::new(0),
        files: Mutex::new(Files::new(letter, volume)),
    });
    LOCALS.lock().push(local.clone());
    drop(letters);
    window::drives_changed();
    Ok(local)
}

/// Takes away its letter. Another drive may already have the same one.
fn forget(gone: &Arc<Local>) -> bool {
    let mut locals = LOCALS.lock();
    let at = locals.iter().position(|local| Arc::ptr_eq(local, gone));
    at.map(|at| locals.remove(at)).is_some()
}

/// It is no longer there. What is still open in it fails from now on.
pub fn unplug(gone: &Arc<Local>) {
    if !forget(gone) {
        return;
    }
    _ = gone.with(|files| {
        files.stop_all_watching();
        Ok(())
    });
    gone.is_gone.store(true, Ordering::Relaxed);
    println!("USB: {}: ya no está", gone.letter);
    window::drives_changed();
}

/// Leaves it as any other system expects it and takes its letter away, unless something is open in it
/// or someone else has locked it. If it cannot be saved, it stays.
pub fn eject(local: &Arc<Local>, who: u64) -> Result {
    local.with(|files| {
        local.check_lock(who)?;
        if files.has_open() {
            return Err(Status::DEVICE_BUSY);
        }
        files.settle()?;
        files.stop_all_watching();
        // Nobody opens anything between both things.
        local.is_gone.store(true, Ordering::Relaxed);
        Ok(())
    })?;
    forget(local);
    println!("USB: {}: se puede retirar", local.letter);
    window::drives_changed();
    Ok(())
}

/// Saves whatever has changed in one of them. It has to be called every so often. If it fails,
/// whoever calls will notice that it is no longer there.
pub fn save(local: &Local) {
    _ = local.with(|files| files.volume.tick());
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
