//! Jobs done by a thread pool shared by the whole program, as soon as they are requested or at a
//! given time.

use crate::file::CloseHandle;
use crate::module::FreeLibrary;
use crate::native::{NtQueueApcThread, RtlWaitOnAddress, RtlWakeAddressAll};
use crate::sync::{
    CreateEventW, CreateSemaphoreW, INFINITE, LeaveCriticalSection, ReleaseMutex, ReleaseSemaphore,
    SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use crate::thread::{CreateThread, GetCurrentThreadId, OpenThread};
use crate::time::{now, uptime};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, error, fail};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// What the function of a job receives to request things on finishing. What has not been requested
/// is zero.
#[derive(Default)]
pub struct Instance {
    /// DLL to be released when it returns.
    library: u64,
    event: u64,
    mutex: u64,
    semaphore: u64,
    count: u32,
    section: u64,
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: they belong to the program, which has asked for this to be done when its function
        // returns.
        unsafe {
            if self.section != 0 {
                LeaveCriticalSection(self.section);
            }
            if self.semaphore != 0 {
                ReleaseSemaphore(self.semaphore, self.count as i32, ptr::null_mut());
            }
        }
        if self.mutex != 0 {
            ReleaseMutex(self.mutex);
        }
        if self.event != 0 {
            SetEvent(self.event);
        }
        if self.library != 0 {
            FreeLibrary(self.library);
        }
    }
}

/// Receives what it was given and the job it comes from. The last one is only for waits: how it has
/// ended. The other functions do not look at that register.
type Callback = extern "system" fn(*mut Instance, u64, u64, u32);

/// The functions that a job can have, depending on what it was created with.
#[derive(Clone, Copy)]
enum Action {
    Modern(Callback),
    /// `QueueUserWorkItem`.
    Item(extern "system" fn(u64) -> u32),
    /// `CreateTimerQueueTimer`. Tells it that the time has come.
    Clock(extern "system" fn(u64, u8)),
}

pub struct Work {
    action: Action,
    context: u64,
    /// When it is due, if it is a timer.
    alarm: Lock<Alarm>,
    /// Which object it watches, if it is a wait.
    watch: Lock<Watch>,
    /// The times it is requested or running.
    active: AtomicU32,
    /// Event to be set when there are none left, or zero.
    notify: AtomicU64,
    group: Option<Arc<Group>>,
    /// The threads that do it.
    pool: Arc<Pool>,
}

#[derive(Clone, Copy)]
struct Alarm {
    /// In units of 100 ns since startup.
    due: Option<i64>,
    /// How often it repeats, or zero.
    period: i64,
}

/// `TP_CALLBACK_ENVIRON`, up to what is used.
#[repr(C)]
pub struct Environment {
    version: u32,
    pool: *const Pool,
    group: *const Group,
    cancelled: Option<extern "system" fn(u64, u64)>,
}

/// Jobs that are all closed at once.
pub struct Group {
    members: Lock<Vec<Member>>,
}

struct Member {
    work: *const Work,
    cancelled: Option<extern "system" fn(u64, u64)>,
}

// SAFETY: it is only the reference of the program, which can be released from any thread.
unsafe impl Send for Member {}

impl Work {
    fn new(action: Action, context: u64, group: Option<Arc<Group>>, pool: Arc<Pool>) -> Arc<Self> {
        Arc::new(Self {
            action,
            context,
            alarm: Lock::new(Alarm {
                due: None,
                period: 0,
            }),
            watch: Lock::new(Watch::default()),
            active: AtomicU32::new(0),
            notify: AtomicU64::new(0),
            group,
            pool,
        })
    }

    /// With the reference that the program keeps.
    unsafe fn create(action: Action, context: u64, environment: *const Environment) -> *const Self {
        let environment = unsafe { environment.as_ref() };
        let group = environment.filter(|environment| !environment.group.is_null());
        let shared = group.map(|environment| unsafe {
            Arc::increment_strong_count(environment.group);
            Arc::from_raw(environment.group)
        });
        let pool = Pool::of(environment);
        let work = Arc::into_raw(Self::new(action, context, shared.clone(), pool));
        if let (Some(shared), Some(environment)) = (shared, environment) {
            shared.members.lock().push(Member {
                work,
                cancelled: environment.cancelled,
            });
        }
        work
    }

    fn call(&self, instance: &mut Instance, result: u32) {
        match self.action {
            Action::Modern(callback) => {
                callback(instance, self.context, ptr::from_ref(self) as u64, result);
            }
            Action::Item(callback) => {
                callback(self.context);
            }
            Action::Clock(callback) => callback(self.context, TRUE as u8),
        }
    }

    /// One of the times it was requested has finished.
    fn finished(&self) {
        if self.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            let event = self.notify.swap(0, Ordering::AcqRel);
            if event != 0 {
                SetEvent(event);
            }
        }
        // SAFETY: the address belongs to this job, which is still alive.
        unsafe { RtlWakeAddressAll(self.active.as_ptr() as u64) };
    }

    /// Forgets the times it is requested and has not started yet. Says whether there were any.
    fn forget(&self) -> bool {
        let mut pool = self.pool.0.lock();
        let before = pool.pending.len();
        pool.pending.retain(|(work, _)| !ptr::eq(&**work, self));
        let forgotten = before - pool.pending.len();
        drop(pool);
        for _ in 0..forgotten {
            self.finished();
        }
        forgotten > 0
    }

    /// Waits until there are none left.
    fn settle(&self) {
        loop {
            let active = self.active.load(Ordering::Acquire);
            if active == 0 {
                return;
            }
            // SAFETY: both addresses are valid during the wait.
            unsafe {
                let undesired = &raw const active as u64;
                RtlWaitOnAddress(self.active.as_ptr() as u64, undesired, 4, ptr::null());
            }
        }
    }

    /// Neither the time nor the object it was waiting for starts it any more.
    fn disarm(&self) {
        CLOCK.lock().timers.retain(|other| !ptr::eq(&**other, self));
        let mut watch = self.watch.lock();
        watch.closed = true;
        watch.object = 0;
        if watch.changed != 0 {
            SetEvent(watch.changed);
        }
    }

    fn leave_group(&self) {
        if let Some(group) = &self.group {
            let mut members = group.members.lock();
            members.retain(|member| !ptr::eq(member.work, self));
        }
    }
}

/// Some threads and what they have left to do. The program can have several.
pub struct Pool(Lock<PoolState>);

struct PoolState {
    /// Each one with whatever it has to be told.
    pending: VecDeque<(Arc<Work>, u32)>,
    threads: usize,
    /// Those waiting for a job.
    idle: usize,
    /// How many there always are, even with nothing to do, and how many there can be.
    minimum: usize,
    maximum: usize,
    /// Counts the pending jobs. Zero until there is one.
    semaphore: u64,
    /// The program no longer wants it. It lasts as long as there is something to do.
    is_closed: bool,
}

/// A job may be left waiting for another, so quite a few have to fit at once.
const MAXIMUM_THREADS: usize = 64;

impl Pool {
    fn new() -> Arc<Self> {
        Arc::new(Self(Lock::new(PoolState {
            pending: VecDeque::new(),
            threads: 0,
            idle: 0,
            minimum: 0,
            maximum: MAXIMUM_THREADS,
            semaphore: 0,
            is_closed: false,
        })))
    }

    /// The one of whoever does not ask for any.
    fn common() -> Arc<Self> {
        static COMMON: Lock<Option<Arc<Pool>>> = Lock::new(None);
        COMMON.lock().get_or_insert_with(Self::new).clone()
    }

    fn of(environment: Option<&Environment>) -> Arc<Self> {
        match environment.filter(|environment| !environment.pool.is_null()) {
            // SAFETY: the program has not closed it.
            Some(environment) => unsafe { Self::shared(environment.pool) },
            None => Self::common(),
        }
    }

    unsafe fn shared(pool: *const Self) -> Arc<Self> {
        unsafe {
            Arc::increment_strong_count(pool);
            Arc::from_raw(pool)
        }
    }

    /// One more thread, which keeps the pool for as long as it lasts. Says whether it could be
    /// created.
    fn grow(self: &Arc<Self>, state: &mut PoolState) -> bool {
        let own = Arc::into_raw(self.clone());
        let is_done = launch(run, own as u64);
        match is_done {
            true => state.threads += 1,
            // SAFETY: nobody has received it.
            false => drop(unsafe { Arc::from_raw(own) }),
        }
        is_done
    }

    /// The threads that are missing for what is pending, up to the most there can be.
    fn fill(self: &Arc<Self>, state: &mut PoolState) {
        let mut missing = state.pending.len().saturating_sub(state.idle);
        while missing > 0 && state.threads < state.maximum && self.grow(state) {
            missing -= 1;
        }
    }
}

impl PoolState {
    fn semaphore(&mut self) -> u64 {
        if self.semaphore == 0 {
            // SAFETY: no pointer is passed to it.
            self.semaphore = unsafe { CreateSemaphoreW(ptr::null(), 0, i32::MAX, ptr::null()) };
        }
        self.semaphore
    }
}

impl Drop for PoolState {
    fn drop(&mut self) {
        if self.semaphore != 0 {
            CloseHandle(self.semaphore);
        }
    }
}

extern "system" fn run(pool: u64) -> u32 {
    /// How long a thread lasts with nothing to do, in milliseconds.
    const PATIENCE: u32 = 5000;
    const SIGNALED: u32 = 0;
    // SAFETY: whoever launches it gives it a reference.
    let own = unsafe { Arc::from_raw(pool as *const Pool) };
    let semaphore = own.0.lock().semaphore();
    loop {
        own.0.lock().idle += 1;
        let result = WaitForSingleObject(semaphore, PATIENCE);
        let work = {
            let mut pool = own.0.lock();
            pool.idle -= 1;
            // If a job has arrived just when it got tired of waiting, its notification is still
            // there.
            if pool.pending.is_empty() && (result != SIGNALED || pool.is_closed) {
                if pool.threads > pool.minimum {
                    pool.threads -= 1;
                    return 0;
                }
                continue;
            }
            if result != SIGNALED {
                continue;
            }
            pool.pending.pop_front()
        };
        // It may have been forgotten in the meantime.
        let Some((work, result)) = work else {
            continue;
        };
        let mut instance = Instance::default();
        work.call(&mut instance, result);
        drop(instance);
        work.finished();
    }
}

/// The priority of `environment` is not taken into account.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateThreadpoolWork(
    callback: Callback,
    context: u64,
    environment: *const Environment,
) -> *const Work {
    unsafe { Work::create(Action::Modern(callback), context, environment) }
}

/// It can be requested several times, and is done as many.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SubmitThreadpoolWork(work: *const Work) {
    // SAFETY: the caller has a reference and another one is taken here.
    submit(unsafe { shared(work) }, 0);
}

/// Another reference to a job of the program, which has its own.
unsafe fn shared(work: *const Work) -> Arc<Work> {
    unsafe {
        Arc::increment_strong_count(work);
        Arc::from_raw(work)
    }
}

fn submit(work: Arc<Work>, result: u32) {
    work.active.fetch_add(1, Ordering::AcqRel);
    let own = work.pool.clone();
    let mut pool = own.0.lock();
    pool.pending.push_back((work, result));
    // SAFETY: no pointer is passed to it.
    unsafe { ReleaseSemaphore(pool.semaphore(), 1, ptr::null_mut()) };
    if pool.pending.len() > pool.idle && pool.threads < pool.maximum {
        own.grow(&mut pool);
    }
}

/// A thread that looks after itself. Says whether it could be created.
fn launch(entry: extern "system" fn(u64) -> u32, argument: u64) -> bool {
    let entry = entry as *const () as u64;
    // SAFETY: the thread only receives the argument, and knows what to do with it.
    let thread = unsafe { CreateThread(ptr::null(), 0, entry, argument, 0, ptr::null_mut()) };
    if thread != 0 {
        CloseHandle(thread);
    }
    thread != 0
}

/// It no longer belongs to the program. What has already been requested is still done, and until
/// then it does not disappear.
unsafe fn close(work: *const Work) -> Arc<Work> {
    // SAFETY: the program gives back the reference it was given.
    let work = unsafe { Arc::from_raw(work) };
    work.leave_group();
    work.disarm();
    work
}

unsafe fn wait_for_callbacks(work: *const Work, cancel: Bool) {
    // SAFETY: the program has a reference.
    let work = unsafe { shared(work) };
    if cancel != FALSE {
        work.forget();
    }
    work.settle();
}

macro_rules! same_for_each_kind {
    ($($close:ident $wait:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $close(work: *const Work) {
            drop(unsafe { close(work) });
        }

        /// Waits for its functions to return. With `cancel`, those that have not started will no
        /// longer do so.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wait(work: *const Work, cancel: Bool) {
            unsafe { wait_for_callbacks(work, cancel) };
        }
    )* };
}

same_for_each_kind! {
    CloseThreadpoolWork WaitForThreadpoolWorkCallbacks
    CloseThreadpoolTimer WaitForThreadpoolTimerCallbacks
    CloseThreadpoolWait WaitForThreadpoolWaitCallbacks
}

/// A one-time job, with nothing to close afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TrySubmitThreadpoolCallback(
    callback: extern "system" fn(*mut Instance, u64),
    context: u64,
    environment: *const Environment,
) -> Bool {
    let pool = Pool::of(unsafe { environment.as_ref() });
    // SAFETY: only the extra arguments change, which go in registers that it does not look at.
    let callback = unsafe { core::mem::transmute::<*const (), Callback>(callback as *const ()) };
    submit(Work::new(Action::Modern(callback), context, None, pool), 0);
    TRUE
}

/// The same from before there were pools. The options change nothing.
#[unsafe(no_mangle)]
pub extern "system" fn QueueUserWorkItem(
    callback: extern "system" fn(u64) -> u32,
    context: u64,
    _flags: u32,
) -> Bool {
    let pool = Pool::common();
    submit(Work::new(Action::Item(callback), context, None, pool), 0);
    TRUE
}

// --- Grupos ---

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolCleanupGroup() -> *const Group {
    Arc::into_raw(Arc::new(Group {
        members: Lock::new(Vec::new()),
    }))
}

/// Waits for all the jobs of the group and closes them. For those that have not started, if they
/// are canceled, it notifies the function given by the program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CloseThreadpoolCleanupGroupMembers(
    group: *const Group,
    cancel: Bool,
    context: u64,
) {
    // Closing each one takes the lock again.
    let members = core::mem::take(&mut *unsafe { &*group }.members.lock());
    for member in members {
        // SAFETY: the reference of the program becomes this one.
        let work = unsafe { close(member.work) };
        if cancel != FALSE
            && work.forget()
            && let Some(cancelled) = member.cancelled
        {
            cancelled(work.context, context);
        }
        work.settle();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CloseThreadpoolCleanupGroup(group: *const Group) {
    drop(unsafe { Arc::from_raw(group) });
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpool(_reserved: u64) -> *const Pool {
    Arc::into_raw(Pool::new())
}

/// What has already been requested is still done.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CloseThreadpool(pool: *const Pool) {
    // SAFETY: the program gives back its reference.
    let own = unsafe { Arc::from_raw(pool) };
    let mut pool = own.0.lock();
    (pool.is_closed, pool.minimum) = (true, 0);
    if pool.idle > 0 {
        // SAFETY: no pointer is passed to it.
        unsafe { ReleaseSemaphore(pool.semaphore, pool.idle as i32, ptr::null_mut()) };
    }
}

/// Those that are left over end when they have nothing to do.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolThreadMaximum(pool: *const Pool, count: u32) {
    let own = unsafe { Pool::shared(pool) };
    let mut pool = own.0.lock();
    pool.maximum = count.max(1) as usize;
    pool.minimum = pool.minimum.min(pool.maximum);
    own.fill(&mut pool);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolThreadMinimum(pool: *const Pool, count: u32) -> Bool {
    let own = unsafe { Pool::shared(pool) };
    let mut pool = own.0.lock();
    while pool.threads < count as usize {
        if !own.grow(&mut pool) {
            return FALSE;
        }
    }
    pool.minimum = count as usize;
    pool.maximum = pool.maximum.max(pool.minimum);
    TRUE
}

// --- Temporizadores ---

struct Clock {
    /// Those that are set.
    timers: Vec<Arc<Work>>,
    /// Notifies the thread that there are changes. Zero until there is one.
    changed: u64,
}

static CLOCK: Lock<Clock> = Lock::new(Clock {
    timers: Vec::new(),
    changed: 0,
});

/// Passes those already due to the pool and gives the time left until the next one, in
/// milliseconds.
fn ring() -> u32 {
    const FOREVER: u32 = u32::MAX;
    const UNITS_PER_MS: i64 = 10_000;
    let mut clock = CLOCK.lock();
    let time = uptime();
    let mut next = None;
    clock.timers.retain(|timer| {
        let mut alarm = timer.alarm.lock();
        if alarm.due.is_some_and(|due| due <= time) {
            submit(timer.clone(), 0);
            // The times that have been missed are not made up for.
            let again = |due: i64| (due + alarm.period).max(time);
            alarm.due = alarm.due.filter(|_| alarm.period > 0).map(again);
        }
        next = next.into_iter().chain(alarm.due).min();
        alarm.due.is_some()
    });
    match next {
        // Never ahead of time.
        Some(due) => {
            ((due - time + UNITS_PER_MS - 1) / UNITS_PER_MS).min(FOREVER as i64 - 1) as u32
        }
        None => FOREVER,
    }
}

extern "system" fn keep_time(changed: u64) -> u32 {
    loop {
        WaitForSingleObject(changed, ring());
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateThreadpoolTimer(
    callback: Callback,
    context: u64,
    environment: *const Environment,
) -> *const Work {
    unsafe { Work::create(Action::Modern(callback), context, environment) }
}

/// Sets it to go off in `due`, or stops it. Says whether it was already set.
fn set_timer(timer: &Arc<Work>, due: Option<i64>, period_ms: u32) -> bool {
    let mut clock = CLOCK.lock();
    let before = clock.timers.len();
    clock.timers.retain(|other| !Arc::ptr_eq(other, timer));
    let was_set = clock.timers.len() != before;
    *timer.alarm.lock() = Alarm {
        due: due.map(|due| uptime() + due),
        period: period_ms as i64 * 10_000,
    };
    if due.is_none() {
        return was_set;
    }
    clock.timers.push(timer.clone());
    if clock.changed == 0 {
        // SAFETY: no pointer is passed to it.
        clock.changed = unsafe { CreateEventW(ptr::null(), FALSE, FALSE, ptr::null()) };
        launch(keep_time, clock.changed);
    }
    SetEvent(clock.changed);
    was_set
}

/// The time left until a time like that of `FILETIME`, which if negative is already the time left.
/// If null, there is no time.
unsafe fn remaining(due: *const i64) -> Option<i64> {
    // SAFETY: it is null or valid, perhaps unaligned.
    let due = (!due.is_null()).then(|| unsafe { due.read_unaligned() })?;
    Some(match due {
        ..=0 => -due,
        _ => (due - now()).max(0),
    })
}

/// With a null time, it stops it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolTimer(
    timer: *const Work,
    due: *const i64,
    period_ms: u32,
    window: u32,
) {
    unsafe { SetThreadpoolTimerEx(timer, due, period_ms, window) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolTimerEx(
    timer: *const Work,
    due: *const i64,
    period_ms: u32,
    _window: u32,
) -> Bool {
    // SAFETY: the program has a reference.
    unsafe { set_timer(&shared(timer), remaining(due), period_ms) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsThreadpoolTimerSet(timer: *const Work) -> Bool {
    unsafe { &*timer }.alarm.lock().due.is_some() as Bool
}

// --- The functions of `SetWaitableTimer` ---

/// A kernel timer with a function, which is called by the thread that set it.
struct Routine {
    /// The timer of the program.
    handle: u64,
    /// The thread, with permission to leave it things to do.
    thread: u64,
    function: extern "system" fn(u64, u32, u32),
    argument: u64,
    /// It must no longer be called, even if it was about to be.
    is_off: AtomicBool,
}

impl Drop for Routine {
    fn drop(&mut self) {
        CloseHandle(self.thread);
    }
}

type Pending = (Arc<Routine>, Arc<Work>);

static ROUTINES: Lock<Vec<Pending>> = Lock::new(Vec::new());
/// How many there are, to avoid taking the lock each time something is closed.
static HAS_ROUTINES: AtomicU32 = AtomicU32::new(0);

/// A timer has been closed, stopped or set again: its function is no longer called.
pub fn closed(handle: u64) {
    if HAS_ROUTINES.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut gone = Vec::new();
    {
        let mut routines = ROUTINES.lock();
        while let Some(at) = routines.iter().position(|one| one.0.handle == handle) {
            gone.push(routines.swap_remove(at));
        }
        HAS_ROUTINES.store(routines.len() as u32, Ordering::Release);
    }
    // Outside the lock: dropping them closes the thread, which goes through here again.
    for (routine, work) in gone {
        routine.is_off.store(true, Ordering::Relaxed);
        set_timer(&work, None, 0);
    }
}

/// It is time: it is left to the thread.
extern "system" fn hand_over(_: *mut Instance, routine: u64, _: u64, _: u32) {
    let routine = {
        let routines = ROUTINES.lock();
        let mut known = routines.iter().map(|one| &one.0);
        // It may have been removed while it was arriving.
        match known.find(|known| Arc::as_ptr(known) as u64 == routine) {
            Some(routine) => routine.clone(),
            None => return,
        }
    };
    let (thread, time) = (routine.thread, now() as u64);
    let given = Arc::into_raw(routine);
    // SAFETY: the reference passes to the thread, which releases it in `run_routine`.
    unsafe {
        let start = run_routine as *const () as u64;
        if NtQueueApcThread(thread, start, given as u64, time, 0) != Status::SUCCESS {
            // The thread is no longer there.
            drop(Arc::from_raw(given));
        }
    }
}

/// What the thread does.
extern "system" fn run_routine(routine: u64, time: u64, _: u64) {
    // SAFETY: it comes from `hand_over`.
    let routine = unsafe { Arc::from_raw(routine as *const Routine) };
    if !routine.is_off.load(Ordering::Relaxed) {
        let (function, argument) = (routine.function, routine.argument);
        // The program may end the thread from its function.
        drop(routine);
        function(argument, time as u32, (time >> 32) as u32);
    }
}

/// Calls a function at the time of a timer. Without a function, removes the one it had.
pub unsafe fn call_at(
    handle: u64,
    due: *const i64,
    period: u32,
    routine: u64,
    argument: u64,
) -> Bool {
    const SET_CONTEXT: u32 = 0x10;
    closed(handle);
    if routine == 0 {
        return TRUE;
    }
    let thread = OpenThread(SET_CONTEXT, FALSE, GetCurrentThreadId());
    if thread == 0 {
        return FALSE;
    }
    let routine = Arc::new(Routine {
        handle,
        thread,
        // SAFETY: the program gives it.
        function: unsafe {
            core::mem::transmute::<u64, extern "system" fn(u64, u32, u32)>(routine)
        },
        argument,
        is_off: AtomicBool::new(false),
    });
    let context = Arc::as_ptr(&routine) as u64;
    let work = Work::new(Action::Modern(hand_over), context, None, Pool::common());
    {
        let mut routines = ROUTINES.lock();
        routines.push((routine, work.clone()));
        HAS_ROUTINES.store(routines.len() as u32, Ordering::Release);
    }
    // SAFETY: the kernel has already read the time.
    set_timer(&work, unsafe { remaining(due) }, period);
    TRUE
}

// --- Timers from before the pools ---

/// The queue only serves to delete them all at once.
#[unsafe(no_mangle)]
pub extern "system" fn CreateTimerQueue() -> *const Group {
    CreateThreadpoolCleanupGroup()
}

/// In milliseconds. Without a queue, it uses the common one. The options only say on which thread
/// the function is called, except the one-time one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateTimerQueueTimer(
    result: *mut *const Work,
    queue: *const Group,
    callback: extern "system" fn(u64, u8),
    context: u64,
    due_ms: u32,
    period_ms: u32,
    flags: u32,
) -> Bool {
    const ONLY_ONCE: u32 = 8;
    let environment = Environment {
        version: 1,
        pool: ptr::null(),
        group: queue,
        cancelled: None,
    };
    let period = if flags & ONLY_ONCE == 0 { period_ms } else { 0 };
    unsafe {
        let timer = Work::create(Action::Clock(callback), context, &environment);
        // Before setting it: its function may use it.
        *result = timer;
        set_timer(&shared(timer), Some(due_ms as i64 * 10_000), period);
    }
    TRUE
}

/// A one-time one that has already called does not do it again.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeTimerQueueTimer(
    _queue: *const Group,
    timer: *const Work,
    due_ms: u32,
    period_ms: u32,
) -> Bool {
    if timer.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    const FOREVER: u32 = u32::MAX;
    let due = (due_ms != FOREVER).then_some(due_ms as i64 * 10_000);
    unsafe { set_timer(&shared(timer), due, period_ms) };
    TRUE
}

/// With `INVALID_HANDLE` it waits for the function to return, if it is running. With an event, it
/// sets it then.
unsafe fn finish_deleting(work: &Work, event: u64) -> Bool {
    work.forget();
    if event == INVALID_HANDLE {
        work.settle();
        return TRUE;
    }
    work.notify.store(event, Ordering::Release);
    if work.active.load(Ordering::Acquire) != 0 {
        return fail(error::IO_PENDING);
    }
    // If it has just returned, it may have already set it itself.
    let event = work.notify.swap(0, Ordering::AcqRel);
    if event != 0 {
        SetEvent(event);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteTimerQueueTimer(
    _queue: *const Group,
    timer: *const Work,
    event: u64,
) -> Bool {
    if timer.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { finish_deleting(&close(timer), event) }
}

/// Also deletes its timers.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteTimerQueueEx(queue: *const Group, event: u64) -> Bool {
    if queue.is_null() {
        return fail(error::INVALID_HANDLE);
    }
    let queue = unsafe { Arc::from_raw(queue) };
    let members = core::mem::take(&mut *queue.members.lock());
    let mut busy = false;
    for member in members {
        let wait = if event == INVALID_HANDLE { event } else { 0 };
        busy |= unsafe { finish_deleting(&close(member.work), wait) } == FALSE;
    }
    if event != 0 && event != INVALID_HANDLE {
        SetEvent(event);
    }
    if busy { fail(error::IO_PENDING) } else { TRUE }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteTimerQueue(queue: *const Group) -> Bool {
    unsafe { DeleteTimerQueueEx(queue, 0) }
}

// --- Esperas ---

#[derive(Default)]
struct Watch {
    /// What is waited for, or zero.
    object: u64,
    /// Until when, in units of 100 ns since startup.
    until: Option<i64>,
    /// Notifies the thread that there are changes. Zero until it exists.
    changed: u64,
    closed: bool,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateThreadpoolWait(
    callback: Callback,
    context: u64,
    environment: *const Environment,
) -> *const Work {
    unsafe { Work::create(Action::Modern(callback), context, environment) }
}

/// Each wait has its thread, which is created the first time it is set.
extern "system" fn keep_watch(work: u64) -> u32 {
    const CHANGED: u32 = 0;
    const SIGNALED: u32 = 1;
    const TIMEOUT: u32 = 258;
    // SAFETY: `SetThreadpoolWaitEx` hands over a reference to this thread.
    let work = unsafe { Arc::from_raw(work as *const Work) };
    loop {
        let (objects, until) = {
            let watch = work.watch.lock();
            if watch.closed {
                CloseHandle(watch.changed);
                return 0;
            }
            ([watch.changed, watch.object], watch.until)
        };
        let count = if objects[1] == 0 { 1 } else { 2 };
        let ms = match until {
            Some(until) if count == 2 => {
                let ms = ((until - uptime()).max(0) + 9999) / 10_000;
                ms.min(INFINITE as i64 - 1) as u32
            }
            _ => INFINITE,
        };
        // SAFETY: the handles are in `objects`.
        let result = unsafe { WaitForMultipleObjects(count, objects.as_ptr(), FALSE, ms) };
        if result == CHANGED {
            continue;
        }
        let mut watch = work.watch.lock();
        // It may have been changed just now.
        if watch.closed || watch.object != objects[1] || watch.until != until {
            continue;
        }
        // It only notifies once, until it is set again.
        watch.object = 0;
        drop(watch);
        match result {
            SIGNALED => submit(work.clone(), 0),
            TIMEOUT => submit(work.clone(), TIMEOUT),
            // The object no longer exists.
            _ => {}
        }
    }
}

/// With a zero object, it stops waiting.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolWait(work: *const Work, object: u64, due: *const i64) {
    unsafe { SetThreadpoolWaitEx(work, object, due, 0) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadpoolWaitEx(
    work: *const Work,
    object: u64,
    due: *const i64,
    _reserved: u64,
) -> Bool {
    // SAFETY: the program has a reference.
    let (work, due) = unsafe { (shared(work), remaining(due)) };
    let mut watch = work.watch.lock();
    let was_set = watch.object != 0;
    watch.object = object;
    watch.until = due.map(|due| uptime() + due);
    if watch.changed != 0 {
        SetEvent(watch.changed);
    } else if object != 0 {
        // SAFETY: no pointer is passed to it.
        watch.changed = unsafe { CreateEventW(ptr::null(), FALSE, FALSE, ptr::null()) };
        let given = Arc::into_raw(work.clone());
        if !launch(keep_watch, given as u64) {
            // SAFETY: the thread never came to exist.
            drop(unsafe { Arc::from_raw(given) });
        }
    }
    was_set as Bool
}

// --- What the function of a job can request ---

// SAFETY of all: it is the one given to the function of the job, which is running.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeLibraryWhenCallbackReturns(instance: *mut Instance, module: u64) {
    unsafe { (*instance).library = module };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEventWhenCallbackReturns(instance: *mut Instance, event: u64) {
    unsafe { (*instance).event = event };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseMutexWhenCallbackReturns(instance: *mut Instance, mutex: u64) {
    unsafe { (*instance).mutex = mutex };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseSemaphoreWhenCallbackReturns(
    instance: *mut Instance,
    semaphore: u64,
    count: u32,
) {
    unsafe {
        (*instance).semaphore = semaphore;
        (*instance).count = count;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LeaveCriticalSectionWhenCallbackReturns(
    instance: *mut Instance,
    section: u64,
) {
    unsafe { (*instance).section = section };
}

/// There is always another thread for the rest, or it is created.
#[unsafe(no_mangle)]
pub extern "system" fn CallbackMayRunLong(_instance: *mut Instance) -> Bool {
    TRUE
}

/// It only counts for whoever waits for it to empty, who also waits for this one.
#[unsafe(no_mangle)]
pub extern "system" fn DisassociateCurrentThreadFromCallback(_instance: *mut Instance) {}
