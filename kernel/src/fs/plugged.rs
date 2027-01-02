//! The drives that can be plugged in and unplugged at any time, such as USB sticks. They go from `D:`
//! onwards. What is written reaches them right away, and what remains to be saved, within a second.

use super::disk::{Disk, Drive};
use super::reformat;
use super::volume::{Format, FormatOptions, OnlyRead};
use super::{Files, Finished, OpenOptions, Result, Volume, WRITE_ACCESS, shared};
use crate::sync::Mutex;
use crate::{limine, println, scheduler, window};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::volume::only_read;
use comun::nt::{DriveMap, Status, file};
use core::mem;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// A volume of someone's, on a disk that they have to have confirmed that is erased.
pub struct Request {
    format: Format,
    /// In sectors.
    cluster: Option<u32>,
    label: String,
}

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
    /// Nothing if it is not known how to use what it has: it is only there to be formatted.
    files: Mutex<Option<Files>>,
    /// Why it can only be read, with the values of `only_read`.
    pub reason: u32,
    /// How many bytes formatting it would erase, or why it cannot be done.
    pub erases: Result<u64>,
    /// What it has been asked to be. Whoever takes care of its stick does it, and answers with the
    /// letter.
    request: Mutex<Option<Request>>,
    answer: Mutex<Option<Result<char>>>,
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
    /// Whether something is open, apart from the folders in which someone waits for changes, and from
    /// what those who have asked to be told have.
    pub(super) fn has_open(&self) -> bool {
        let is_watching = |id: u64| self.watches.iter().any(|watch| watch.is_of(id));
        let mut handles = self.open.iter().flat_map(|shared| &shared.handles);
        handles.any(|handle| !handle.steps_aside && !is_watching(handle.id))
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
        self.with_any(|files| match files {
            Some(files) => action(files),
            None => Err(Status::UNRECOGNIZED_VOLUME),
        })
    }

    /// The same, also if it has no volume. Whoever was waiting for something is told once it is no
    /// longer busy.
    fn with_any<T>(&self, action: impl FnOnce(&mut Option<Files>) -> Result<T>) -> Result<T> {
        let finished = {
            let mut files = self.files.lock();
            // It may have gone meanwhile.
            if self.is_gone() {
                return Err(Status::NO_SUCH_DEVICE);
            }
            let result = action(&mut files);
            let (ended, notes) = match &mut *files {
                Some(files) => (mem::take(&mut files.ended), mem::take(&mut files.notes)),
                None => Default::default(),
            };
            Finished {
                result,
                ended,
                notes,
            }
        };
        finished.finish()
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

    /// Saves what is left, unless something is open.
    fn settle(&self, files: &mut Option<Files>, busy: Status) -> Result {
        let Some(files) = files else {
            return Ok(());
        };
        match files.has_open() {
            true => Err(busy),
            false => files.settle(),
        }
    }

    /// Saves what is left and, until it is unlocked, nobody opens anything in it.
    pub fn lock(&self, who: u64) -> Result {
        self.with_any(|files| {
            self.check_lock(who)?;
            self.settle(files, Status::ACCESS_DENIED)?;
            self.locked.store(who, Ordering::Relaxed);
            Ok(())
        })
    }

    pub fn unlock(&self, who: u64) -> Result {
        self.with_any(|_| match self.locked.load(Ordering::Relaxed) == who {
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
        self.with_any(|files| {
            self.check_lock(who)?;
            self.settle(files, Status::ACCESS_DENIED)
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

impl Request {
    /// `format` has the values of `volume::format`, and `cluster` is in bytes, or zero.
    pub fn new(format: u32, cluster: u32, label: &[u16]) -> Result<Self> {
        use comun::nt::volume::format;
        let bad = Status::INVALID_PARAMETER;
        let sectors = cluster / super::SECTOR as u32;
        if sectors * super::SECTOR as u32 != cluster {
            return Err(bad);
        }
        Ok(Self {
            format: match format {
                format::FAT32 => Format::Fat32,
                format::EXFAT => Format::ExFat,
                format::NTFS => Format::Ntfs,
                _ => return Err(bad),
            },
            cluster: (cluster != 0).then_some(sectors),
            label: String::from_utf16(label).map_err(|_| Status::INVALID_VOLUME_LABEL)?,
        })
    }

    /// Erases that disk, which has to be the one of the drive that was asked for.
    pub fn attend(&self, drive: Box<dyn Drive>) -> Result {
        let options = FormatOptions {
            label: &self.label,
            cluster: self.cluster,
            is_own: false,
        };
        reformat::format(Disk::plugged(drive), self.format, &options).map(|_| ())
    }
}

impl Local {
    /// What it has been asked to be, for whoever takes care of its stick.
    pub fn take_request(&self) -> Option<Request> {
        self.request.lock().take()
    }

    /// Only the first answer counts.
    pub fn answer(&self, answer: Result<char>) {
        self.answer.lock().get_or_insert(answer);
    }
}

/// Erases a drive and leaves it empty. `who` has to have locked it, and it goes away as if it had been
/// taken out until it is done. It returns the letter that it has then.
pub fn format(local: &Arc<Local>, who: u64, request: Request) -> Result<char> {
    const LOOK_EVERY_MS: u64 = 20;
    // With `C:` in memory it is a computer that is only being tried, and nothing of it is erased.
    if limine::has(limine::IN_MEMORY) {
        return Err(Status::ACCESS_DENIED);
    }
    local.erases?;
    local.with_any(|files| {
        if local.locked.load(Ordering::Relaxed) != who {
            return Err(Status::NOT_LOCKED);
        }
        if let Some(files) = files {
            if files.has_open() {
                return Err(Status::DEVICE_BUSY);
            }
            files.stop_all_watching();
        }
        *local.request.lock() = Some(request);
        local.is_gone.store(true, Ordering::Relaxed);
        Ok(())
    })?;
    forget(local);
    window::drives_changed();
    loop {
        if let Some(answer) = *local.answer.lock() {
            return answer;
        }
        scheduler::sleep_ms(LOOK_EVERY_MS);
    }
}

/// How the kernel says why a drive is only read.
fn explain(reason: u32) -> &'static str {
    match reason {
        0 => "",
        only_read::FAILED => ", solo para leer: ha fallado al escribir",
        only_read::IN_USE => {
            ", solo para leer: se retiró sin expulsar, y Windows tiene que repasarla"
        }
        only_read::LOG => ", solo para leer: Windows tiene cambios a medias en su registro",
        only_read::HIBERNATED => ", solo para leer: hay un Windows hibernado en ella",
        only_read::UNKNOWN => ", solo para leer: es de una versión que no se conoce",
        only_read::PROTECTED => ", solo para leer: está protegida contra escritura",
        only_read::FOREIGN => ", solo para leer: su formato es de otros sistemas",
        _ => ", solo para leer: tiene algo dañado",
    }
}

/// Makes a drive of a disk that has just been plugged in, which is never formatted unless someone asks
/// for it. `wanted` is the letter that it had, if it is the same one.
pub fn plug(
    drive: Box<dyn Drive>,
    is_removable: bool,
    can_write: bool,
    place: Option<[u32; 2]>,
    wanted: Option<char>,
) -> Result<Arc<Local>> {
    static NEXT_NUMBER: AtomicU32 = AtomicU32::new(2);
    let mut disk = Disk::plugged(drive);
    let target = reformat::target(&mut disk).map(|target| target.bytes());
    let volume = match limine::has(limine::IN_MEMORY) {
        true => {
            let serial = limine::option(limine::RECORDS);
            let serial = serial.and_then(|serial| u32::from_str_radix(serial, 16).ok());
            // With another stick with the same image, only the first one.
            let serial = serial.filter(|_| records().is_none());
            Volume::open_records(disk, serial.ok_or(Status::UNRECOGNIZED_VOLUME)?).map(Some)
        }
        false => match Volume::open(disk) {
            Err(error @ (Status::NO_SUCH_DEVICE | Status::IO_DEVICE_ERROR)) => Err(error),
            // It may still be formatted.
            result => Ok(result.ok()),
        },
    };
    let mut volume = volume?;
    let about = volume.as_mut().map(|volume| volume.identity()).transpose();
    let Ok(about) = about else {
        // What was there is not right after all.
        return Err(Status::FILE_CORRUPT);
    };
    let (serial, label) = about.unwrap_or_default();
    let reason = match &volume {
        _ if !can_write => only_read::PROTECTED,
        None => only_read::STRANGE,
        Some(volume) => volume
            .only_read()
            .map_or(0, |reason: OnlyRead| reason as u32),
    };
    let erases = match can_write {
        true => target,
        false => Err(Status::MEDIA_WRITE_PROTECTED),
    };
    let can_write = reason == 0;
    let letters = LETTERS.lock();
    let is_free = |&letter: &char| {
        find(letter).is_none() && shared::drive(letter).is_none() && !crate::names::is_given(letter)
    };
    let letter = wanted.into_iter().chain('D'..='Z').find(is_free);
    let letter = letter.ok_or(Status::NO_MEMORY)?;
    match &volume {
        Some(_) => println!("USB: {letter}: es «{label}»{}", explain(reason)),
        None => println!("USB: {letter}: no se conoce su formato"),
    }
    let local = Arc::new(Local {
        letter,
        is_removable,
        can_write,
        system: volume.as_ref().map_or("RAW", |volume| volume.system()),
        number: NEXT_NUMBER.fetch_add(1, Ordering::Relaxed),
        serial,
        label: Mutex::new(label),
        place,
        is_gone: AtomicBool::new(false),
        locked: AtomicU64::new(0),
        files: Mutex::new(volume.map(|volume| Files::new(letter, volume))),
        reason,
        erases,
        request: Mutex::new(None),
        answer: Mutex::new(None),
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
        gone.answer(Err(Status::NO_SUCH_DEVICE));
        return;
    }
    _ = gone.with(|files| {
        files.stop_all_watching();
        Ok(())
    });
    gone.is_gone.store(true, Ordering::Relaxed);
    gone.answer(Err(Status::NO_SUCH_DEVICE));
    println!("USB: {}: ya no está", gone.letter);
    window::drives_changed();
}

/// Leaves it as any other system expects it and takes its letter away, unless something is open in it
/// or someone else has locked it. If it cannot be saved, it stays.
pub fn eject(local: &Arc<Local>, who: u64) -> Result {
    local.with_any(|files| {
        local.check_lock(who)?;
        local.settle(files, Status::DEVICE_BUSY)?;
        if let Some(files) = files {
            files.stop_all_watching();
        }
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
        if let Err(error) = result
            && error != Status::UNRECOGNIZED_VOLUME
        {
            println!("{}: error {:#x} al guardar", local.letter, error.0);
        }
    }
}
