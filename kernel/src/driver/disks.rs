//! The disks that a driver offers, such as the card of a reader. They are as those of USB: they get a letter,
//! and can leave at any time. Here there are only sectors that come and go; how they are moved is known by
//! the driver.

use super::enter;
use crate::fs::{self, Drive, Local, SECTOR};
use crate::sync::Mutex;
use crate::{println, scheduler};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// How often what has changed is saved.
const LOOK_EVERY_MS: u64 = 500;

mod flag {
    pub const REMOVABLE: u32 = 1;
    pub const ONLY_READ: u32 = 2;
    pub const ALL: u32 = REMOVABLE | ONLY_READ;
}

/// What the driver gives. Its routines are called one at a time, where it is possible to wait.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Offer {
    size: u32,
    flags: u32,
    sectors: u64,
    context: u64,
    /// The first sector, how many, where, and whether it is to write them.
    transfer: unsafe extern "win64" fn(u64, u64, u32, *mut u8, u32) -> Status,
    /// What was written has to be there even if it is taken out.
    flush: unsafe extern "win64" fn(u64) -> Status,
}

struct Offered {
    id: u64,
    offer: Offer,
    /// Taken while the driver is being called. Once it is `true`, it is not called any more.
    is_gone: Mutex<bool>,
    /// It is a drive for as long as it has a letter.
    drive: Mutex<Option<Arc<Local>>>,
}

static ALL: Mutex<Vec<Arc<Offered>>> = Mutex::new(Vec::new());

impl Offered {
    fn call(&self, action: impl FnOnce(&Offer) -> Status) -> fs::Result {
        let is_gone = self.is_gone.lock();
        if *is_gone {
            return Err(Status::NO_SUCH_DEVICE);
        }
        enter(|| action(&self.offer)).ok().map(drop)
    }

    fn transfer(&self, sector: u32, place: *mut u8, count: usize, is_write: bool) -> fs::Result {
        // SAFETY: whoever calls gives that many sectors, and the driver has not been let go of.
        self.call(|offer| unsafe {
            let sector = sector.into();
            (offer.transfer)(offer.context, sector, count as u32, place, is_write.into())
        })
    }

    fn can_write(&self) -> bool {
        self.offer.flags & flag::ONLY_READ == 0
    }

    fn is_removable(&self) -> bool {
        self.offer.flags & flag::REMOVABLE != 0
    }

    fn mount(self: &Arc<Self>, wanted: Option<char>) -> Option<Arc<Local>> {
        let disk = Box::new(Disk(self.clone()));
        match fs::plug(disk, self.is_removable(), self.can_write(), None, wanted) {
            Ok(drive) => {
                *self.drive.lock() = Some(drive.clone());
                Some(drive)
            }
            Err(error) => {
                println!("Disco de un controlador: no se usa ({:#x})", error.0);
                None
            }
        }
    }

    /// From when it is offered until it leaves or is ejected.
    fn look_after(self: Arc<Self>) {
        let mut drive = self.mount(None);
        while let Some(now) = drive.clone() {
            if *self.is_gone.lock() {
                fs::unplug(&now);
                break;
            }
            if now.is_gone() {
                // It has been ejected, unless somebody wants it with another format.
                let Some(request) = now.take_request() else {
                    break;
                };
                let result = match self.can_write() {
                    true => request.attend(Box::new(Disk(self.clone()))),
                    false => Err(Status::MEDIA_WRITE_PROTECTED),
                };
                drive = self.mount(Some(now.letter));
                let letter = drive.as_ref().map(|drive| drive.letter);
                now.answer(result.and(letter.ok_or(Status::NO_SUCH_DEVICE)));
                continue;
            }
            fs::save(&now);
            scheduler::sleep_ms(LOOK_EVERY_MS);
        }
        *self.drive.lock() = None;
    }
}

struct Disk(Arc<Offered>);

impl Drive for Disk {
    fn sectors(&self) -> u64 {
        self.0.offer.sectors
    }

    fn read(&mut self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> fs::Result {
        let (place, count) = (buffer.as_mut_ptr().cast(), buffer.len());
        self.0.transfer(sector, place, count, false)
    }

    fn write(&mut self, sector: u32, data: &[[u8; SECTOR]]) -> fs::Result {
        let (place, count) = (data.as_ptr().cast_mut().cast(), data.len());
        self.0.transfer(sector, place, count, true)
    }

    fn flush(&mut self) -> fs::Result {
        // SAFETY: the driver has not been let go of.
        self.0.call(|offer| unsafe { (offer.flush)(offer.context) })
    }
}

/// There is a disk. Returns the number by which it is known in `target`.
pub unsafe extern "win64" fn attach(offer: *const Offer, target: *mut u64) -> Status {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let offer = unsafe { *offer };
    let is_right = offer.size as usize == size_of::<Offer>()
        && offer.flags & !flag::ALL == 0
        && offer.sectors != 0;
    if !is_right {
        return Status::INVALID_PARAMETER;
    }
    let id = NEXT.fetch_add(1, SeqCst);
    let own = Arc::new(Offered {
        id,
        offer,
        is_gone: Mutex::new(false),
        drive: Mutex::new(None),
    });
    let worker = own.clone();
    let name = "disco de un controlador";
    if scheduler::spawn(name, scheduler::NORMAL, move || worker.look_after()).is_err() {
        return Status::NO_MEMORY;
    }
    ALL.lock().push(own);
    unsafe { *target = id };
    Status::SUCCESS
}

fn find(id: u64) -> Option<Arc<Offered>> {
    ALL.lock().iter().find(|one| one.id == id).cloned()
}

/// Before the driver leaves: it is saved, and loses its letter. Fails if something is open in it.
pub extern "win64" fn let_go(id: u64) -> Status {
    let Some(own) = find(id) else {
        return Status::SUCCESS;
    };
    let drive = own.drive.lock().clone();
    let Some(drive) = drive.filter(|drive| !drive.is_gone()) else {
        return Status::SUCCESS;
    };
    if drive.is_used() {
        return Status::DEVICE_BUSY;
    }
    fs::eject(&drive, 0).map_or_else(|error| error, |()| Status::SUCCESS)
}

/// It is no longer there. When it returns, the driver is not called for it again.
pub extern "win64" fn detach(id: u64) {
    let Some(own) = find(id) else { return };
    *own.is_gone.lock() = true;
    ALL.lock().retain(|one| one.id != id);
}
