//! What the drivers leave for later: work that can wait, and timers.

use crate::layout::*;
use crate::nt::*;
use alloc::boxed::Box;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::null_mut;

const DELAYED: u32 = 1;

type Job = Box<dyn FnOnce()>;

/// Runs something in a thread that can wait. It can be called from a DPC.
pub unsafe fn run(job: impl FnOnce() + 'static) {
    struct Work {
        item: WorkItem,
        job: Job,
    }
    unsafe extern "win64" fn start(work: *mut c_void) {
        let work = Box::from_raw(work.cast::<Work>());
        (work.job)();
    }
    let work = Box::into_raw(Box::new(Work {
        item: WorkItem {
            link: ListEntry {
                next: null_mut(),
                previous: null_mut(),
            },
            routine: Some(start),
            parameter: null_mut(),
        },
        job: Box::new(job),
    }));
    (*work).item.parameter = work.cast();
    ExQueueWorkItem(&raw mut (*work).item, DELAYED);
}

/// A number that only says which one it is.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateIoWorkItem(_: *mut c_void) -> *mut c_void {
    Box::into_raw(Box::new(0u64)).cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeIoWorkItem(item: *mut c_void) {
    drop(Box::from_raw(item.cast::<u64>()));
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisQueueIoWorkItem(
    item: *mut c_void,
    routine: unsafe extern "win64" fn(Context, *mut c_void),
    context: Context,
) {
    run(move || routine(context, item));
}

/// `NDIS_WORK_ITEM`.
#[repr(C)]
pub struct OldWorkItem {
    context: Context,
    routine: unsafe extern "win64" fn(*mut OldWorkItem, Context),
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisScheduleWorkItem(item: *mut OldWorkItem) -> i32 {
    run(move || ((*item).routine)(item, (*item).context));
    SUCCESS
}

struct TimerObject {
    timer: UnsafeCell<Timer>,
    dpc: UnsafeCell<Dpc>,
    own: TimerCharacteristics,
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisAllocateTimerObject(
    _: *mut c_void,
    characteristics: *const TimerCharacteristics,
    result: *mut *mut c_void,
) -> i32 {
    unsafe extern "win64" fn fire(
        dpc: *mut Dpc,
        object: *mut c_void,
        one: *mut c_void,
        two: *mut c_void,
    ) {
        let own = (*object.cast::<TimerObject>()).own;
        if let Some(routine) = own.routine {
            routine(dpc.cast(), own.context, one, two);
        }
    }
    let own = read(characteristics);
    if own.routine.is_none() {
        return INVALID_PARAMETER;
    }
    let object = Box::into_raw(Box::new(TimerObject {
        timer: UnsafeCell::new(Timer::NEW),
        dpc: UnsafeCell::new(Dpc::NEW),
        own,
    }));
    KeInitializeTimer((*object).timer.get());
    KeInitializeDpc((*object).dpc.get(), fire, object.cast());
    *result = object.cast();
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisSetTimerObject(
    object: *mut c_void,
    due: i64,
    period: u32,
    context: Context,
) -> u8 {
    let object = object.cast::<TimerObject>();
    if !context.is_null() {
        (*object).own.context = context;
    }
    let dpc = (*object).dpc.get();
    KeSetTimerEx((*object).timer.get(), due, period as i32, dpc)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisSetCoalescableTimerObject(
    object: *mut c_void,
    due: i64,
    period: u32,
    context: Context,
    _tolerance: u32,
) -> u8 {
    NdisSetTimerObject(object, due, period, context)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisCancelTimerObject(object: *mut c_void) -> u8 {
    KeCancelTimer((*object.cast::<TimerObject>()).timer.get())
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisFreeTimerObject(object: *mut c_void) {
    const PASSIVE: u8 = 0;
    NdisCancelTimerObject(object);
    KeRemoveQueueDpc((*object.cast::<TimerObject>()).dpc.get());
    if KeGetCurrentIrql() == PASSIVE {
        KeFlushQueuedDpcs();
    }
    drop(Box::from_raw(object.cast::<TimerObject>()));
}

/// `NDIS_TIMER`, which the drivers keep.
#[repr(C)]
pub struct OldTimer {
    timer: Timer,
    dpc: Dpc,
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisInitializeTimer(
    timer: *mut OldTimer,
    routine: Deferred,
    context: Context,
) {
    KeInitializeTimer(&raw mut (*timer).timer);
    KeInitializeDpc(&raw mut (*timer).dpc, routine, context);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisSetTimer(timer: *mut OldTimer, milliseconds: u32) {
    let due = -10_000 * i64::from(milliseconds);
    KeSetTimerEx(&raw mut (*timer).timer, due, 0, &raw mut (*timer).dpc);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisCancelTimer(timer: *mut OldTimer, was_set: *mut u8) {
    *was_set = KeCancelTimer(&raw mut (*timer).timer);
}
