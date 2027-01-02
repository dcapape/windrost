//! Plug and Play. What starts a card may take seconds, so each device has a thread for it: whoever has
//! plugged it in does not wait.

use crate::host;
use crate::nt::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};
use wifi::apart::About;

/// A card that has been given to this driver.
pub struct Found {
    /// The object of its bus, by which the kernel knows it.
    pub(crate) device: *mut c_void,
    pub about: About,
    leaves: *mut Event,
}

impl Found {
    pub fn ids(&self) -> (u16, u16) {
        (self.about.vendor, self.about.product)
    }

    pub fn is_usb(&self) -> bool {
        self.about.is_usb != 0
    }

    /// Waits up to so many milliseconds. True if this driver has to leave it.
    pub fn leaves_in(&self, milliseconds: u64) -> bool {
        const UNITS: i64 = 10_000;
        // SAFETY: the event lasts longer than the thread.
        let status = unsafe { Event::wait(self.leaves, Some(-(milliseconds as i64) * UNITS)) };
        status == SUCCESS
    }
}

type Attend = fn(&Found) -> bool;

static ATTEND: AtomicU64 = AtomicU64::new(0);

/// What goes with the object of each device.
struct Own {
    bus: *mut Device,
    below: *mut Device,
    leaves: Event,
    /// The object of the thread. Null if there is none.
    thread: *mut c_void,
}

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn PsCreateSystemThread(
        handle: *mut u64,
        access: u32,
        attributes: u64,
        process: u64,
        client: *mut c_void,
        start: unsafe extern "win64" fn(*mut c_void),
        context: *mut c_void,
    ) -> i32;
    fn ObReferenceObjectByHandle(
        handle: u64,
        access: u32,
        kind: u64,
        mode: u8,
        object: *mut *mut c_void,
        information: *mut c_void,
    ) -> i32;
}

unsafe fn own(device: *mut Device) -> *mut Own {
    (*device).extension.cast()
}

pub unsafe fn entry(driver: *mut Driver, attend: Attend) -> i32 {
    if !host::find() {
        return NOT_SUPPORTED;
    }
    ATTEND.store(attend as usize as u64, SeqCst);
    (*(*driver).extension).add_device = Some(add);
    (*driver).unload = Some(unload);
    (*driver).major = [Some(pass); major::COUNT];
    (*driver).major[usize::from(major::PNP)] = Some(plug_and_play);
    (*driver).major[usize::from(major::POWER)] = Some(power);
    SUCCESS
}

unsafe extern "win64" fn unload(_: *mut Driver) {}

unsafe extern "win64" fn add(driver: *mut Driver, bus: *mut Device) -> i32 {
    /// `FILE_DEVICE_NETWORK` and `FILE_DEVICE_SECURE_OPEN`.
    const NETWORK: u32 = 0x12;
    const SECURE_OPEN: u32 = 0x100;
    const INITIALIZING: u32 = 0x80;
    let mut device = null_mut();
    let size = size_of::<Own>() as u32;
    let status = IoCreateDevice(driver, size, null(), NETWORK, SECURE_OPEN, 0, &mut device);
    if !is_good(status) {
        return status;
    }
    let below = IoAttachDeviceToDeviceStack(device, bus);
    if below.is_null() {
        IoDeleteDevice(device);
        return NO_SUCH_DEVICE;
    }
    let own = own(device);
    (*own).bus = bus;
    (*own).below = below;
    (*own).thread = null_mut();
    /// It stays on once it is set.
    const NOTIFICATION: u32 = 0;
    KeInitializeEvent(&raw mut (*own).leaves, NOTIFICATION, 0);
    (*device).flags &= !INITIALIZING;
    SUCCESS
}

unsafe extern "win64" fn work(own: *mut c_void) {
    let own = own.cast::<Own>();
    let device = (*own).bus.cast();
    let mut about = About::default();
    if (host::get().about)(device, &mut about) == 0 {
        return;
    }
    let found = Found {
        device,
        about,
        leaves: &raw mut (*own).leaves,
    };
    let attend: Attend = core::mem::transmute(ATTEND.load(SeqCst) as usize);
    if !attend(&found) && !found.leaves_in(0) {
        (host::get().fail)(device);
    }
}

unsafe fn start(own: *mut Own) -> i32 {
    const EVERYTHING: u32 = 0x1F_0FFF;
    let mut handle = 0;
    let none = null_mut();
    let status = PsCreateSystemThread(&mut handle, EVERYTHING, 0, 0, none, work, own.cast());
    if !is_good(status) {
        return status;
    }
    let thread = &raw mut (*own).thread;
    let status = ObReferenceObjectByHandle(handle, EVERYTHING, 0, 0, thread, null_mut());
    ZwClose(handle);
    status
}

/// Its thread ends, and lets go of the card.
unsafe fn stop(own: *mut Own) {
    Event::set(&raw mut (*own).leaves);
    let thread = core::mem::replace(&mut (*own).thread, null_mut());
    if !thread.is_null() {
        KeWaitForSingleObject(thread, 0, 0, 0, null());
        ObfDereferenceObject(thread);
    }
}

unsafe extern "win64" fn arrived(_: *mut Device, _: *mut Irp, event: *mut c_void) -> i32 {
    Event::set(event.cast());
    MORE_PROCESSING_REQUIRED
}

/// Gives it to those below, and waits until they end.
unsafe fn forward(below: *mut Device, irp: *mut Irp) -> i32 {
    let mut event = core::mem::zeroed::<Event>();
    KeInitializeEvent(&mut event, 0, 0);
    Irp::copy_to_next(irp);
    Irp::when_done(irp, arrived, (&raw mut event).cast());
    if IofCallDriver(below, irp) == PENDING {
        Event::wait(&mut event, None);
    }
    (*irp).io.status
}

unsafe extern "win64" fn plug_and_play(device: *mut Device, irp: *mut Irp) -> i32 {
    const START: u8 = 0x00;
    const QUERY_REMOVE: u8 = 0x01;
    const REMOVE: u8 = 0x02;
    const CANCEL_REMOVE: u8 = 0x03;
    const SURPRISE: u8 = 0x17;
    let own = own(device);
    let below = (*own).below;
    match (*(*irp).stack).minor {
        START => {
            let mut status = forward(below, irp);
            if is_good(status) {
                status = start(own);
            }
            Irp::finish(irp, status, 0)
        }
        REMOVE => {
            stop(own);
            (*irp).io.status = SUCCESS;
            Irp::skip(irp);
            let status = IofCallDriver(below, irp);
            IoDetachDevice(below);
            IoDeleteDevice(device);
            status
        }
        minor => {
            if minor == SURPRISE {
                stop(own);
            }
            if [QUERY_REMOVE, CANCEL_REMOVE, SURPRISE].contains(&minor) {
                (*irp).io.status = SUCCESS;
            }
            Irp::skip(irp);
            IofCallDriver(below, irp)
        }
    }
}

unsafe extern "win64" fn power(device: *mut Device, irp: *mut Irp) -> i32 {
    PoStartNextPowerIrp(irp);
    Irp::skip(irp);
    PoCallDriver((*own(device)).below, irp)
}

/// No program has anything to ask of it here.
unsafe extern "win64" fn pass(device: *mut Device, irp: *mut Irp) -> i32 {
    Irp::skip(irp);
    IofCallDriver((*own(device)).below, irp)
}
