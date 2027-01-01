//! What is left for later: DPCs, timers and work, and how it is made sure that they have ended.

use crate::locks;
use crate::nt::*;
use crate::object::{self, Body, Handle, Kind, Settings, body};
use alloc::boxed::Box;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};

type Routine = unsafe extern "win64" fn(*mut c_void);

const DELAYED: u32 = 1;

/// Calls it from a thread of the kernel, where it is possible to wait.
pub unsafe fn later(routine: Routine, parameter: *mut c_void) {
    struct Once {
        item: WorkItem,
        routine: Routine,
        parameter: *mut c_void,
    }
    unsafe extern "win64" fn run(once: *mut c_void) {
        let Once {
            routine, parameter, ..
        } = *Box::from_raw(once.cast::<Once>());
        routine(parameter);
    }
    let once = Box::into_raw(Box::new(Once {
        item: new_item(run),
        routine,
        parameter,
    }));
    (*once).item.parameter = once.cast();
    ExQueueWorkItem(&raw mut (*once).item, DELAYED);
}

fn new_item(routine: Routine) -> WorkItem {
    WorkItem {
        link: ListEntry {
            next: null_mut(),
            previous: null_mut(),
        },
        routine: Some(routine),
        parameter: null_mut(),
    }
}

/// Work that is only queued once at a time.
pub struct Work {
    item: UnsafeCell<WorkItem>,
    /// Queued, and not started.
    is_queued: AtomicU32,
    /// Those that have not ended, with the ones that are queued.
    count: AtomicU32,
    runner: AtomicU64,
}

impl Work {
    pub fn new() -> Self {
        Self {
            item: UnsafeCell::new(new_item(Self::nothing)),
            is_queued: AtomicU32::new(0),
            count: AtomicU32::new(0),
            runner: AtomicU64::new(0),
        }
    }

    unsafe extern "win64" fn nothing(_: *mut c_void) {}

    /// The routine has to go through `run`.
    pub unsafe fn queue(&self, routine: Routine, object: Handle) -> bool {
        if self.is_queued.swap(1, SeqCst) != 0 {
            return false;
        }
        self.count.fetch_add(1, SeqCst);
        object::refer(object);
        let mut item = new_item(routine);
        item.parameter = object.cast();
        self.item.get().write(item);
        ExQueueWorkItem(self.item.get(), DELAYED);
        true
    }

    pub unsafe fn run(&self, object: Handle, action: impl FnOnce()) {
        self.is_queued.store(0, SeqCst);
        self.runner.store(KeGetCurrentThread(), SeqCst);
        action();
        self.runner.store(0, SeqCst);
        self.count.fetch_sub(1, SeqCst);
        object::leave(object);
    }

    /// Waits until it has ended, unless it is the one that asks.
    pub unsafe fn flush(&self) {
        while self.count.load(SeqCst) != 0 && self.runner.load(SeqCst) != KeGetCurrentThread() {
            pause();
        }
    }
}

/// A millisecond.
pub unsafe fn pause() {
    const MILLISECOND: i64 = -10_000;
    let mut event = Event::NEW;
    Event::prepare(&raw mut event);
    Event::wait(&raw mut event, Some(MILLISECOND));
}

type Callback = unsafe extern "win64" fn(Handle);

/// The three of them have the same thing in the same place (`WDF_DPC_CONFIG`, `WDF_WORKITEM_CONFIG`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    size: u32,
    routine: Option<Callback>,
    takes_turns: u8,
}

/// `WDF_TIMER_CONFIG`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TimerConfig {
    size: u32,
    routine: Option<Callback>,
    period: u32,
    takes_turns: u8,
    tolerable: u32,
}

/// What is common to them: whom they are for, and what they call.
struct Call {
    routine: Callback,
    takes_turns: bool,
}

impl Call {
    unsafe fn new(routine: Option<Callback>, takes_turns: u8) -> Result<Self> {
        Ok(Self {
            routine: routine.ok_or(INVALID_PARAMETER)?,
            takes_turns: takes_turns != 0,
        })
    }

    unsafe fn run(&self, object: Handle) {
        let turn = match self.takes_turns {
            true => object::turn(object),
            false => core::ptr::null(),
        };
        locks::with(turn, || (self.routine)(object));
    }
}

unsafe fn create<T: Body>(
    settings: *const Settings,
    own: Result<T>,
    result: *mut Handle,
) -> Result<&'static T> {
    let own = own?;
    if settings.is_null() || (*settings).parent.is_null() {
        return Err(WDF_PARENT_NOT_SPECIFIED);
    }
    let object = object::create_under((*settings).parent, settings, own)?;
    *result = object;
    Ok(body::<T>(object))
}

fn status(result: Result) -> i32 {
    result.err().unwrap_or(SUCCESS)
}

pub unsafe extern "win64" fn parent(_: Handle, object: Handle) -> Handle {
    object::parent(object)
}

// `WDFDPC`.

struct DpcBody {
    dpc: UnsafeCell<Dpc>,
    call: Call,
}

impl Body for DpcBody {
    const KIND: Kind = Kind::Dpc;

    unsafe fn dispose(&self, _: Handle) {
        KeRemoveQueueDpc(self.dpc.get());
        KeFlushQueuedDpcs();
    }
}

pub unsafe extern "win64" fn create_dpc(
    _: Handle,
    config: *const Config,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    unsafe extern "win64" fn run(_: *mut Dpc, object: *mut c_void, _: *mut c_void, _: *mut c_void) {
        body::<DpcBody>(object.cast()).call.run(object.cast());
    }
    let config = object::read(config);
    let own = Call::new(config.routine, config.takes_turns).map(|call| DpcBody {
        dpc: UnsafeCell::new(Dpc::NEW),
        call,
    });
    status(create(settings, own, result).map(|own| {
        KeInitializeDpc(own.dpc.get(), run, (*result).cast());
    }))
}

pub unsafe extern "win64" fn queue_dpc(_: Handle, dpc: Handle) -> u8 {
    KeInsertQueueDpc(body::<DpcBody>(dpc).dpc.get(), null_mut(), null_mut())
}

pub unsafe extern "win64" fn cancel_dpc(_: Handle, dpc: Handle, waits: u8) -> u8 {
    let was_queued = KeRemoveQueueDpc(body::<DpcBody>(dpc).dpc.get());
    if waits != 0 {
        KeFlushQueuedDpcs();
    }
    was_queued
}

pub unsafe extern "win64" fn kernel_dpc(_: Handle, dpc: Handle) -> *mut Dpc {
    body::<DpcBody>(dpc).dpc.get()
}

// `WDFTIMER`.

struct TimerBody {
    timer: UnsafeCell<Timer>,
    dpc: UnsafeCell<Dpc>,
    period: i32,
    call: Call,
    /// If its functions have to be able to wait.
    work: Work,
    is_stopped: Cell<bool>,
}

impl Body for TimerBody {
    const KIND: Kind = Kind::Timer;

    unsafe fn dispose(&self, _: Handle) {
        self.is_stopped.set(true);
        KeCancelTimer(self.timer.get());
        KeRemoveQueueDpc(self.dpc.get());
        KeFlushQueuedDpcs();
        self.work.flush();
    }
}

pub unsafe extern "win64" fn create_timer(
    _: Handle,
    config: *const TimerConfig,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    unsafe extern "win64" fn run(_: *mut Dpc, object: *mut c_void, _: *mut c_void, _: *mut c_void) {
        let object: Handle = object.cast();
        let own = body::<TimerBody>(object);
        if (*object).is_passive {
            own.work.queue(run_passive, object);
        } else {
            own.call.run(object);
        }
    }
    unsafe extern "win64" fn run_passive(object: *mut c_void) {
        let object: Handle = object.cast();
        let own = body::<TimerBody>(object);
        own.work.run(object, || {
            if !own.is_stopped.get() {
                own.call.run(object);
            }
        });
    }
    let config = object::read(config);
    let own = Call::new(config.routine, config.takes_turns).map(|call| TimerBody {
        timer: UnsafeCell::new(Timer::NEW),
        dpc: UnsafeCell::new(Dpc::NEW),
        period: config.period as i32,
        call,
        work: Work::new(),
        is_stopped: Cell::new(false),
    });
    status(create(settings, own, result).map(|own| {
        KeInitializeTimer(own.timer.get());
        KeInitializeDpc(own.dpc.get(), run, (*result).cast());
    }))
}

pub unsafe extern "win64" fn start_timer(_: Handle, timer: Handle, due: i64) -> u8 {
    let own = body::<TimerBody>(timer);
    own.is_stopped.set(false);
    KeSetTimerEx(own.timer.get(), due, own.period, own.dpc.get())
}

pub unsafe extern "win64" fn stop_timer(_: Handle, timer: Handle, waits: u8) -> u8 {
    let own = body::<TimerBody>(timer);
    let was_waiting = KeCancelTimer(own.timer.get());
    if waits != 0 {
        own.is_stopped.set(true);
        KeFlushQueuedDpcs();
        own.work.flush();
    }
    was_waiting
}

// `WDFWORKITEM`.

struct WorkBody {
    work: Work,
    call: Call,
}

impl Body for WorkBody {
    const KIND: Kind = Kind::WorkItem;

    unsafe fn dispose(&self, _: Handle) {
        self.work.flush();
    }
}

pub unsafe extern "win64" fn create_work(
    _: Handle,
    config: *const Config,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let config = object::read(config);
    let own = Call::new(config.routine, config.takes_turns).map(|call| WorkBody {
        work: Work::new(),
        call,
    });
    status(create(settings, own, result).map(|_| ()))
}

pub unsafe extern "win64" fn queue_work(_: Handle, item: Handle) {
    unsafe extern "win64" fn run(object: *mut c_void) {
        let object: Handle = object.cast();
        let own = body::<WorkBody>(object);
        own.work.run(object, || own.call.run(object));
    }
    body::<WorkBody>(item).work.queue(run, item);
}

pub unsafe extern "win64" fn flush_work(_: Handle, item: Handle) {
    body::<WorkBody>(item).work.flush();
}
