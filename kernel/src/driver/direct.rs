//! The devices of the kernel that programs talk to on their own, like those of a loaded driver: they
//! open them by their name, and what they ask for arrives here as a request, which can end later and
//! be cancelled meanwhile.

use super::io::{self, METHOD_BUFFERED, METHOD_IN_DIRECT, METHOD_NEITHER};
use super::layout::{
    DeviceObject, DriverExtension, DriverObject, FileObject, Irp, Mdl, StackLocation, major,
};
use crate::process::Process;
use crate::sync::Mutex;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use comun::nt::{Status, UnicodeString};
use core::ptr::null_mut;

type Result<T = ()> = core::result::Result<T, Status>;

/// Who attends one of those devices.
pub trait Target: Send + Sync {
    /// Returns the number that the file will have. `access`: whether it can read, and write.
    fn open(&self, access: [bool; 2]) -> Result<u64>;
    fn close(&self, file: u64);
    fn ask(&self, file: u64, request: Pending);
    /// Lets go of that request, if it still has it.
    fn give_up(&self, id: usize) -> Option<Pending>;
}

/// By the address of their devices.
static TARGETS: Mutex<BTreeMap<u64, Arc<dyn Target>>> = Mutex::new(BTreeMap::new());

fn target(device: *mut DeviceObject) -> Option<Arc<dyn Target>> {
    TARGETS.lock().get(&(device as u64)).cloned()
}

/// What is asked for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Read,
    Write,
    Control(u32),
}

/// A request that has not ended. If it is dropped, it ends as a cancelled one.
pub struct Pending {
    irp: *mut Irp,
}

// SAFETY: whoever has it is the only one that touches the request until it ends.
unsafe impl Send for Pending {}

impl Pending {
    fn stack(&self) -> &StackLocation {
        // SAFETY: the request lasts until it ends, which takes this.
        unsafe { &*(*self.irp).stack }
    }

    pub fn id(&self) -> usize {
        self.irp as usize
    }

    pub fn what(&self) -> What {
        let stack = self.stack();
        match stack.major {
            major::READ => What::Read,
            major::WRITE => What::Write,
            _ => What::Control(stack.parameters[2] as u32),
        }
    }

    /// How much fits in the answer, and how much it brings.
    fn sizes(&self) -> [usize; 2] {
        let [first, second, ..] = self.stack().parameters.map(|one| one as u32 as usize);
        match self.what() {
            What::Read => [first, 0],
            What::Write => [0, first],
            What::Control(_) => [first, second],
        }
    }

    /// What it brings.
    pub fn input(&self) -> &[u8] {
        let size = self.sizes()[1];
        // SAFETY: the kernel has made it of that size, except those of `METHOD_NEITHER`, where there
        // is none.
        unsafe {
            match (*self.irp).system_buffer {
                0 => &[],
                at => core::slice::from_raw_parts(at as *const u8, size),
            }
        }
    }

    pub fn room(&self) -> usize {
        self.sizes()[0]
    }

    /// What goes to the device in those of `METHOD_IN_DIRECT`, or where the answer goes.
    pub fn output(&mut self) -> &mut [u8] {
        let size = self.room();
        let method = match self.what() {
            What::Control(code) => code & 3,
            _ => METHOD_BUFFERED,
        };
        // SAFETY: the kernel has made them of that size, and nobody else touches them.
        unsafe {
            let at = match method {
                METHOD_BUFFERED => (*self.irp).system_buffer,
                METHOD_NEITHER => 0,
                _ => (*self.irp).mdl.as_ref().map_or(0, |mdl: &Mdl| mdl.mapped),
            };
            match at {
                0 => &mut [],
                at => core::slice::from_raw_parts_mut(at as *mut u8, size),
            }
        }
    }

    /// The data for the device.
    pub fn data(&mut self) -> &[u8] {
        match self.what() {
            What::Control(code) if code & 3 == METHOD_IN_DIRECT => self.output(),
            _ => self.input(),
        }
    }

    /// Answers with that and ends.
    pub fn answer(mut self, data: &[u8]) {
        if data.len() > self.room() {
            return self.finish(Err(Status::BUFFER_TOO_SMALL));
        }
        let is_direct = !matches!(self.what(), What::Control(code) if code & 3 == METHOD_NEITHER);
        if is_direct {
            self.output()[..data.len()].copy_from_slice(data);
            return self.finish(Ok(data.len()));
        }
        // SAFETY: the process lasts as long as the request, which it made.
        let written = unsafe {
            let process = io::requestor_process(self.irp) as *const Process;
            let is_own = (*self.irp).requestor_mode != 0;
            match is_own {
                true => {
                    let space = (*process).space.lock();
                    space.write((*self.irp).user_buffer, data)
                }
                false => Err(Status::INVALID_PARAMETER),
            }
        };
        self.finish(written.map(|()| data.len()));
    }

    pub fn finish(self, result: Result<usize>) {
        let (status, size) = match result {
            Ok(size) => (Status::SUCCESS, size),
            Err(error) => (error, 0),
        };
        end(self.irp, status, size as u64);
        core::mem::forget(self);
    }

    /// From now on it can be cancelled: whoever has it has to be able to give it up. `false` if it
    /// already has been, and it has to end.
    #[must_use]
    pub fn hold(&self) -> bool {
        // SAFETY: the request lasts until it ends.
        unsafe { io::allow_cancel(self.irp, cancel) }
    }

    /// It can no longer be cancelled. `false` if someone is already doing it, who will come for it.
    #[must_use]
    pub fn take(&self) -> bool {
        // SAFETY: as above.
        unsafe { io::forbid_cancel(self.irp) }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        end(self.irp, Status::CANCELLED, 0);
    }
}

fn end(irp: *mut Irp, status: Status, information: u64) {
    // SAFETY: nobody else has the request, which ends here.
    super::enter(|| unsafe {
        (*irp).io_status.status = status;
        (*irp).io_status.information = information;
        io::complete_request(irp, 0);
    });
}

unsafe extern "win64" fn cancel(device: *mut DeviceObject, irp: *mut Irp) {
    // SAFETY: whoever cancels it brings the lock.
    unsafe { io::release_cancel_lock((*irp).cancel_irql) };
    if let Some(target) = target(device) {
        // Dropping it says that it is cancelled.
        drop(target.give_up(irp as usize));
    }
}

unsafe extern "win64" fn dispatch(device: *mut DeviceObject, irp: *mut Irp) -> Status {
    // SAFETY: the request is well made, and is only ended once.
    unsafe {
        let stack = (*irp).stack;
        let file: *mut FileObject = (*stack).file;
        (*stack).control |= StackLocation::PENDING;
        let request = Pending { irp };
        let kind = (*stack).major;
        let Some(target) = target(device) else {
            let is_closing = [major::CLEANUP, major::CLOSE].contains(&kind);
            request.finish(match is_closing {
                true => Ok(0),
                false => Err(Status::DEVICE_NOT_CONNECTED),
            });
            return Status::PENDING;
        };
        if file.is_null() {
            request.finish(Err(Status::INVALID_DEVICE_REQUEST));
            return Status::PENDING;
        }
        match kind {
            major::CREATE => {
                let access = [(*file).read_access, (*file).write_access].map(|one| one != 0);
                let opened = target.open(access);
                request.finish(opened.map(|number| {
                    (*file).context[0] = number;
                    // `FILE_OPENED`.
                    1
                }));
            }
            major::CLEANUP => {
                target.close((*file).context[0]);
                request.finish(Ok(0));
            }
            major::CLOSE => request.finish(Ok(0)),
            major::READ | major::WRITE | major::DEVICE_CONTROL => {
                target.ask((*file).context[0], request);
            }
            _ => request.finish(Err(Status::INVALID_DEVICE_REQUEST)),
        }
    }
    Status::PENDING
}

/// The one that all of them are of.
fn driver() -> *mut DriverObject {
    static KEPT: Mutex<u64> = Mutex::new(0);
    let mut kept = KEPT.lock();
    if *kept == 0 {
        let text = |text: &str| super::string(Box::leak(super::wide(text).into_boxed_slice()));
        let extension = Box::leak(Box::new(DriverExtension {
            driver: null_mut(),
            add_device: 0,
            count: 0,
            key: text("HidUsb"),
        }));
        let object = Box::leak(Box::new(DriverObject {
            kind: DriverObject::TYPE,
            size: size_of::<DriverObject>() as i16,
            device: null_mut(),
            flags: 0,
            start: 0,
            image_size: 0,
            section: 0,
            extension: null_mut(),
            name: text(r"\Driver\HidUsb"),
            hardware: core::ptr::null(),
            fast_io: 0,
            init: 0,
            start_io: None,
            unload: None,
            major: [Some(dispatch); major::COUNT],
        }));
        object.extension = extension;
        extension.driver = object;
        *kept = &raw mut *object as u64;
    }
    *kept as *mut DriverObject
}

/// A device that programs can open, until it is dropped.
pub struct Door {
    device: u64,
    name: alloc::string::String,
}

impl Door {
    /// `name`: as programs see it, after `\\?\`. With `is_exclusive`, only one at a time opens it.
    pub fn new(name: &str, is_exclusive: bool, target: Arc<dyn Target>) -> Result<Self> {
        const UNKNOWN: u32 = 0x22;
        const NO_NAME: *const UnicodeString = core::ptr::null();
        {
            let _changing = super::CHANGING.lock();
            super::prepare()?;
        }
        let name = alloc::format!(r"\??\{name}");
        let mut device = null_mut();
        // SAFETY: the driver is never freed, and the device is new.
        unsafe {
            let driver = driver();
            let is_exclusive = is_exclusive.into();
            io::create_device(driver, 0, NO_NAME, UNKNOWN, 0, is_exclusive, &mut device).ok()?;
            (*device).flags |= DeviceObject::BUFFERED_IO;
            (*device).flags &= !DeviceObject::INITIALIZING;
        }
        TARGETS.lock().insert(device as u64, target);
        let door = Self {
            device: device as u64,
            name,
        };
        // SAFETY: as above.
        unsafe { io::name_device(&door.name, device)? };
        Ok(door)
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        TARGETS.lock().remove(&self.device);
        // SAFETY: it was made in `new`. If a file still has it, it goes away with the file.
        unsafe { io::delete_device(self.device as *mut DeviceObject) };
    }
}
