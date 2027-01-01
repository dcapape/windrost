//! `WDFINTERRUPT`: that of a line, or that of each message that the device writes (MSI).

use crate::device::{self, Own};
use crate::locks;
use crate::nt::*;
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::resources::{self, Resource};
use crate::work::Work;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};

type Deferred = unsafe extern "win64" fn(Handle, Handle);
type Change = unsafe extern "win64" fn(Handle, Handle) -> i32;

/// `WDF_INTERRUPT_CONFIG`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    size: u32,
    lock: Handle,
    is_shared: u32,
    saves_float: u8,
    takes_turns: u8,
    service: Option<unsafe extern "win64" fn(Handle, u32) -> u8>,
    dpc: Option<Deferred>,
    enable: Option<Change>,
    disable: Option<Change>,
    work: Option<Deferred>,
    raw: *const Resource,
    translated: *const Resource,
    wait_lock: Handle,
    is_passive: u8,
    others: [u8; 2],
}

/// `WDF_INTERRUPT_INFO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Information {
    size: u32,
    reserved: u64,
    processors: u64,
    other: u32,
    message: u32,
    vector: u32,
    irql: u8,
    mode: u32,
    polarity: u32,
    is_message: u8,
    sharing: u8,
    group: u16,
}

struct Interrupt {
    config: Config,
    device: Handle,
    /// That of the kernel, while it is connected.
    connected: Cell<u64>,
    lock: UnsafeCell<u64>,
    irql: Cell<u8>,
    dpc: UnsafeCell<Dpc>,
    work: Work,
    /// Which of the two the service routine has asked for.
    wants_dpc: AtomicBool,
    wants_work: AtomicBool,
    resource: Cell<Option<Resource>>,
    /// Its turn among those of the device, which does not change.
    message: u32,
}

impl Body for Interrupt {
    const KIND: Kind = Kind::Interrupt;

    unsafe fn dispose(&self, own: Handle) {
        self.disconnect(own);
        body::<Own>(self.device)
            .interrupts
            .lock()
            .retain(|&one| one != own);
    }
}

/// `CmResourceTypeInterrupt`.
const INTERRUPT: u8 = 2;

pub unsafe extern "win64" fn create(
    _: Handle,
    device: Handle,
    config: *const Config,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    unsafe extern "win64" fn deferred(
        _: *mut Dpc,
        interrupt: *mut c_void,
        _: *mut c_void,
        _: *mut c_void,
    ) {
        let interrupt: Handle = interrupt.cast();
        let own = body::<Interrupt>(interrupt);
        if own.wants_work.swap(false, SeqCst) {
            own.work.queue(work, interrupt);
        }
        if !own.wants_dpc.swap(false, SeqCst) {
            return;
        }
        if let Some(call) = own.config.dpc {
            locks::with(own.turn(interrupt), || {
                call(interrupt, object::parent(interrupt));
            });
        }
    }
    let config = object::read(config);
    // A line cannot be left asking while a thread gets to it.
    if config.is_passive != 0 {
        return NOT_SUPPORTED;
    }
    if config.service.is_none() {
        return INVALID_PARAMETER;
    }
    let own = Interrupt {
        config,
        device,
        connected: Cell::new(0),
        lock: UnsafeCell::new(0),
        irql: Cell::new(0),
        dpc: UnsafeCell::new(Dpc::NEW),
        work: Work::new(),
        wants_dpc: AtomicBool::new(false),
        wants_work: AtomicBool::new(false),
        resource: Cell::new(None),
        message: body::<Own>(device).interrupts.lock().len() as u32,
    };
    let interrupt = match object::create_under(device, settings, own) {
        Ok(interrupt) => interrupt,
        Err(error) => return error,
    };
    let own = body::<Interrupt>(interrupt);
    KeInitializeDpc(own.dpc.get(), deferred, interrupt.cast());
    if !config.translated.is_null() {
        let raw = config
            .raw
            .as_ref()
            .map(|raw| core::ptr::read_unaligned(raw));
        let translated = config.translated.read_unaligned();
        let count = raw.map_or(1, |raw| raw.messages());
        own.resource.set(Some(translated.message(match count {
            1 => 0,
            _ => own.message,
        })));
    }
    body::<Own>(device).interrupts.lock().push(interrupt);
    *result = interrupt;
    SUCCESS
}

/// Each one has that of its turn. Those of a block of messages (MSI) are in a single resource.
pub unsafe fn assign(device: &Own, raw: Handle, translated: Handle) {
    let pairs = resources::all(raw).iter().zip(resources::all(translated));
    let pairs = pairs.filter(|(_, translated)| translated.kind == INTERRUPT);
    let mut left = pairs.flat_map(|(raw, translated)| {
        (0..raw.messages()).map(|message| translated.message(message))
    });
    for &interrupt in device.interrupts.lock().iter() {
        let own = body::<Interrupt>(interrupt);
        if own.config.translated.is_null() {
            own.resource.set(left.next());
        }
    }
}

pub unsafe fn connect_all(device: Handle, own: &Own) -> Result {
    let all = own.interrupts.lock().clone();
    for interrupt in all {
        body::<Interrupt>(interrupt).connect(interrupt, device)?;
    }
    Ok(())
}

pub unsafe fn disconnect_all(_: Handle, own: &Own) {
    let all = own.interrupts.lock().clone();
    for &interrupt in all.iter().rev() {
        body::<Interrupt>(interrupt).disconnect(interrupt);
    }
}

unsafe extern "win64" fn service(_: u64, interrupt: *mut c_void) -> u8 {
    let interrupt: Handle = interrupt.cast();
    let own = body::<Interrupt>(interrupt);
    match own.config.service {
        Some(service) => service(interrupt, own.message),
        None => 0,
    }
}

impl Interrupt {
    /// Whether it had not been asked for yet.
    unsafe fn ask(&self, which: fn(&Self) -> &AtomicBool) -> u8 {
        let is_new = !which(self).swap(true, SeqCst);
        KeInsertQueueDpc(self.dpc.get(), null_mut(), null_mut());
        is_new.into()
    }

    unsafe fn turn(&self, own: Handle) -> *const locks::Lock {
        if self.config.takes_turns != 0 {
            object::turn(own)
        } else {
            core::ptr::null()
        }
    }

    unsafe fn connect(&self, own: Handle, device: Handle) -> Result {
        // Drivers create as many as they would like, and there may be fewer.
        let Some(resource) = self.resource.get() else {
            return Ok(());
        };
        const WHOLE: u32 = 1;
        let mut connected = 0;
        let level = resource.first as u32;
        check(IoConnectInterruptEx(&mut Connect {
            version: WHOLE,
            device: body::<Own>(device).bus,
            result: &mut connected,
            service,
            context: own.cast(),
            lock: self.lock.get(),
            synchronize_level: level as u8,
            saves_float: 0,
            is_shared: u8::from(!resource.is_message()),
            vector: (resource.first >> 32) as u32,
            level: level as u8,
            mode: (resource.flags & 1).into(),
            affinity: resource.second,
        }))?;
        self.connected.set(connected);
        if let Some(enable) = self.config.enable {
            check(self.locked(|| enable(own, self.device)))?;
        }
        Ok(())
    }

    unsafe fn disconnect(&self, own: Handle) {
        if self.connected.get() == 0 {
            return;
        }
        if let Some(disable) = self.config.disable {
            self.locked(|| disable(own, self.device));
        }
        IoDisconnectInterruptEx(&mut Disconnect {
            version: 1,
            interrupt: self.connected.take(),
        });
        // What it had left for later still needs the device on.
        KeFlushQueuedDpcs();
        self.work.flush();
    }

    unsafe fn acquire(&self) {
        let irql = match self.connected.get() {
            0 => KeAcquireSpinLockRaiseToDpc(self.lock.get()),
            connected => KeAcquireInterruptSpinLock(connected),
        };
        self.irql.set(irql);
    }

    unsafe fn release(&self) {
        let irql = self.irql.get();
        match self.connected.get() {
            0 => KeReleaseSpinLock(self.lock.get(), irql),
            connected => KeReleaseInterruptSpinLock(connected, irql),
        }
    }

    unsafe fn locked<T>(&self, action: impl FnOnce() -> T) -> T {
        self.acquire();
        let result = action();
        self.release();
        result
    }
}

unsafe extern "win64" fn work(interrupt: *mut c_void) {
    let interrupt: Handle = interrupt.cast();
    let own = body::<Interrupt>(interrupt);
    own.work.run(interrupt, || {
        if let Some(call) = own.config.work {
            locks::with(own.turn(interrupt), || {
                call(interrupt, object::parent(interrupt));
            });
        }
    });
}

pub unsafe extern "win64" fn queue_dpc(_: Handle, interrupt: Handle) -> u8 {
    body::<Interrupt>(interrupt).ask(|own| &own.wants_dpc)
}

/// The service routine is above the priority from which work can be queued: the DPC does it.
pub unsafe extern "win64" fn queue_work(_: Handle, interrupt: Handle) -> u8 {
    body::<Interrupt>(interrupt).ask(|own| &own.wants_work)
}

pub unsafe extern "win64" fn synchronize(
    _: Handle,
    interrupt: Handle,
    call: unsafe extern "win64" fn(Handle, *mut c_void) -> u8,
    context: *mut c_void,
) -> u8 {
    body::<Interrupt>(interrupt).locked(|| call(interrupt, context))
}

pub unsafe extern "win64" fn acquire(_: Handle, interrupt: Handle) {
    body::<Interrupt>(interrupt).acquire();
}

pub unsafe extern "win64" fn release(_: Handle, interrupt: Handle) {
    body::<Interrupt>(interrupt).release();
}

pub unsafe extern "win64" fn enable(_: Handle, interrupt: Handle) {
    let own = body::<Interrupt>(interrupt);
    if let Some(enable) = own.config.enable {
        own.locked(|| enable(interrupt, own.device));
    }
}

pub unsafe extern "win64" fn disable(_: Handle, interrupt: Handle) {
    let own = body::<Interrupt>(interrupt);
    if let Some(disable) = own.config.disable {
        own.locked(|| disable(interrupt, own.device));
    }
}

pub unsafe extern "win64" fn kernel_interrupt(_: Handle, interrupt: Handle) -> u64 {
    body::<Interrupt>(interrupt).connected.get()
}

pub unsafe extern "win64" fn get_device(_: Handle, interrupt: Handle) -> Handle {
    device::owner(interrupt)
}

pub unsafe extern "win64" fn information(_: Handle, interrupt: Handle, target: *mut Information) {
    let mut found = core::mem::zeroed::<Information>();
    let own = body::<Interrupt>(interrupt);
    found.message = own.message;
    if let Some(resource) = own.resource.get() {
        found.is_message = resource.is_message().into();
        found.processors = resource.second;
        found.vector = (resource.first >> 32) as u32;
        found.irql = resource.first as u8;
        found.mode = (resource.flags & 1).into();
        found.sharing = resource.sharing;
    }
    object::write(target, &found);
}
