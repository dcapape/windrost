//! What the drivers wait for (events, mutexes, semaphores, timers), the priority they work with
//! (IRQL), their spin locks and what they leave for later (DPC). They share the lock of the objects
//! of the programs, so that both can use the same event.

use super::layout::{
    Dpc, FastMutex, Header, ListEntry, LockHandle, Mutant, Resource, Semaphore, Timer, waitable,
};
use crate::arch::{cpu, processor};
use crate::scheduler::{self, WaitFor};
use crate::sync::SpinLock;
use crate::time;
use crate::wait::DISPATCHER;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use comun::nt::Status;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

pub const APC_LEVEL: u8 = 1;
use cpu::DISPATCH_LEVEL;

/// What is waited for by address, as the objects of the programs.
fn wake(object: *const Header) {
    scheduler::wake(object as usize);
}

// The priority.

pub extern "win64" fn raise_irql(new: u8) -> u8 {
    let before = cpu::irql();
    assert!(
        new >= before,
        "un controlador sube el IRQL de {before} a {new} (IRQL_NOT_GREATER_OR_EQUAL)"
    );
    cpu::set_irql(new);
    before
}

pub extern "win64" fn raise_irql_to_dpc() -> u8 {
    raise_irql(DISPATCH_LEVEL)
}

pub extern "win64" fn lower_irql(new: u8) {
    let before = cpu::irql();
    assert!(
        new <= before,
        "un controlador baja el IRQL de {before} a {new} (IRQL_NOT_LESS_OR_EQUAL)"
    );
    cpu::set_irql(new);
    // What has been left for this moment goes before going on.
    if before >= DISPATCH_LEVEL
        && new < DISPATCH_LEVEL
        && HAS_DEFERRED.load(SeqCst)
        && cpu::interrupts_enabled()
    {
        scheduler::yield_now();
    }
}

pub extern "win64" fn current_irql() -> u8 {
    cpu::irql()
}

// Spin locks: a number that is zero while nobody has it.

unsafe fn spin(lock: *mut u64) {
    // SAFETY: the driver guarantees that it is one of its locks.
    let lock = unsafe { AtomicU64::from_ptr(lock) };
    while lock.swap(1, SeqCst) != 0 {
        while lock.load(SeqCst) != 0 {
            // Whoever has it may be waiting for this processor to answer.
            processor::serve();
            core::hint::spin_loop();
        }
    }
}

pub unsafe extern "win64" fn initialize_spin_lock(lock: *mut u64) {
    unsafe { *lock = 0 };
}

pub unsafe extern "win64" fn acquire_spin_lock(lock: *mut u64) -> u8 {
    let before = raise_irql(DISPATCH_LEVEL.max(cpu::irql()));
    unsafe { spin(lock) };
    before
}

pub unsafe extern "win64" fn acquire_spin_lock_old(lock: *mut u64, before: *mut u8) {
    unsafe { *before = acquire_spin_lock(lock) };
}

pub unsafe extern "win64" fn acquire_spin_lock_at_dpc(lock: *mut u64) {
    unsafe { spin(lock) };
}

pub unsafe extern "win64" fn try_acquire_spin_lock_at_dpc(lock: *mut u64) -> u8 {
    // SAFETY: as in `spin`.
    unsafe { (AtomicU64::from_ptr(lock).swap(1, SeqCst) == 0) as u8 }
}

pub unsafe extern "win64" fn release_spin_lock_from_dpc(lock: *mut u64) {
    // SAFETY: as in `spin`.
    unsafe { AtomicU64::from_ptr(lock).store(0, SeqCst) };
}

pub unsafe extern "win64" fn release_spin_lock(lock: *mut u64, before: u8) {
    unsafe { release_spin_lock_from_dpc(lock) };
    lower_irql(before);
}

pub unsafe extern "win64" fn acquire_queued_lock(lock: *mut u64, handle: *mut LockHandle) {
    unsafe {
        (*handle).lock = lock;
        (*handle).irql = acquire_spin_lock(lock);
    }
}

pub unsafe extern "win64" fn release_queued_lock(handle: *mut LockHandle) {
    unsafe { release_spin_lock((*handle).lock, (*handle).irql) };
}

pub unsafe extern "win64" fn acquire_queued_lock_at_dpc(lock: *mut u64, handle: *mut LockHandle) {
    unsafe {
        (*handle).lock = lock;
        spin(lock);
    }
}

pub unsafe extern "win64" fn release_queued_lock_from_dpc(handle: *mut LockHandle) {
    unsafe { release_spin_lock_from_dpc((*handle).lock) };
}

// Events.

impl Header {
    fn new(kind: u8, size: usize, signaled: i32, at: *mut ListEntry) -> Self {
        Self {
            kind,
            absolute: 0,
            size: (size / 4) as u8,
            inserted: 0,
            signaled,
            waiters: ListEntry {
                next: at,
                previous: at,
            },
        }
    }

    unsafe fn init<T>(at: *mut Self, kind: u8, signaled: i32) {
        unsafe {
            let waiters = &raw mut (*at).waiters;
            at.write(Self::new(kind, size_of::<T>(), signaled, waiters));
        }
    }

    /// Whether the current thread can go on with it. With the lock held, as the next one.
    unsafe fn is_signaled(at: *const Self) -> bool {
        unsafe {
            (*at).signaled > 0
                || (*at).kind == waitable::MUTANT
                    && (*at.cast::<Mutant>()).owner == processor_thread()
        }
    }

    /// The effect of a wait ending because of it. Returns whether its owner had ended.
    unsafe fn consume(at: *mut Self) -> bool {
        unsafe {
            match (*at).kind {
                waitable::SYNCHRONIZATION_EVENT | waitable::SYNCHRONIZATION_TIMER => {
                    (*at).signaled = 0;
                }
                waitable::SEMAPHORE => (*at).signaled -= 1,
                waitable::MUTANT => {
                    let mutant = at.cast::<Mutant>();
                    (*at).signaled -= 1;
                    (*mutant).owner = processor_thread();
                    return core::mem::take(&mut (*mutant).abandoned) != 0;
                }
                _ => {}
            }
        }
        false
    }
}

/// What the current thread is known by. It is the same wherever it runs.
pub fn processor_thread() -> u64 {
    // SAFETY: that place of the processor's own always has it, and one instruction reads it.
    unsafe {
        let thread;
        core::arch::asm!("mov {}, gs:[0x188]", out(reg) thread, options(nostack, readonly));
        thread
    }
}

pub unsafe extern "win64" fn initialize_event(event: *mut Header, kind: u32, signaled: u8) {
    unsafe { Header::init::<Header>(event, kind as u8, (signaled != 0) as i32) };
}

/// Changes it and returns what it was.
pub unsafe fn change(object: *mut Header, signaled: i32) -> i32 {
    let _guard = DISPATCHER.lock();
    unsafe { core::mem::replace(&mut (*object).signaled, signaled) }
}

pub unsafe extern "win64" fn set_event(event: *mut Header, _increment: i32, _wait: u8) -> i32 {
    let before = unsafe { change(event, 1) };
    wake(event);
    before
}

pub unsafe extern "win64" fn pulse_event(event: *mut Header, _increment: i32, _wait: u8) -> i32 {
    // Whoever is waiting has to be seen by the scheduler while it is active: it is left so for a
    // moment. Microsoft advises against this function for this same reason.
    let before = unsafe { set_event(event, 0, 0) };
    if scheduler::can_wait() {
        scheduler::yield_now();
    }
    unsafe { change(event, 0) };
    before
}

pub unsafe extern "win64" fn reset_event(event: *mut Header) -> i32 {
    unsafe { change(event, 0) }
}

pub unsafe extern "win64" fn clear_event(event: *mut Header) {
    unsafe { change(event, 0) };
}

pub unsafe extern "win64" fn read_state(object: *const Header) -> i32 {
    unsafe { (&raw const (*object).signaled).read_volatile() }
}

pub unsafe extern "win64" fn initialize_semaphore(at: *mut Semaphore, count: i32, limit: i32) {
    unsafe {
        Header::init::<Semaphore>(at.cast(), waitable::SEMAPHORE, count);
        (*at).limit = limit;
    }
}

pub unsafe extern "win64" fn release_semaphore(
    at: *mut Semaphore,
    _increment: i32,
    adjustment: i32,
    _wait: u8,
) -> i32 {
    let (before, limit) = unsafe {
        let _guard = DISPATCHER.lock();
        let before = (*at).header.signaled;
        if adjustment > 0 && adjustment <= (*at).limit - before {
            (*at).header.signaled += adjustment;
        }
        (before, (*at).limit)
    };
    assert!(
        adjustment > 0 && adjustment <= limit - before,
        "un controlador suelta un semáforo más de lo que cabe (STATUS_SEMAPHORE_LIMIT_EXCEEDED)"
    );
    wake(at.cast());
    before
}

pub unsafe extern "win64" fn initialize_mutex(at: *mut Mutant, _level: u32) {
    unsafe {
        Header::init::<Mutant>(at.cast(), waitable::MUTANT, 1);
        (*at).link = ListEntry::NONE;
        ((*at).owner, (*at).abandoned, (*at).apc_disable) = (0, 0, 1);
    }
}

pub unsafe extern "win64" fn release_mutex(at: *mut Mutant, _wait: u8) -> i32 {
    let (before, is_mine) = unsafe {
        let _guard = DISPATCHER.lock();
        let is_mine = (*at).owner == processor_thread();
        let before = (*at).header.signaled;
        if is_mine {
            (*at).header.signaled += 1;
            if before == 0 {
                (*at).owner = 0;
            }
        }
        (before, is_mine)
    };
    assert!(
        is_mine,
        "un controlador suelta un KMUTEX que no es de este hilo (THREAD_NOT_MUTEX_OWNER)"
    );
    if before == 0 {
        wake(at.cast());
    }
    before
}

// Waiting.

/// The tick that a time limit means: with a minus, from now, and without it, the time of the clock.
pub fn deadline(units: i64) -> u64 {
    const UNITS_PER_MS: u64 = 10_000;
    let units = match units {
        units if units <= 0 => units.unsigned_abs(),
        units => units.saturating_sub(time::now()).max(0) as u64,
    };
    match units {
        0 => scheduler::ticks(),
        units => scheduler::deadline(units.div_ceil(UNITS_PER_MS)),
    }
}

/// # Safety
/// The address must be null or valid.
pub unsafe fn limit(timeout: *const i64) -> Option<u64> {
    // SAFETY: the caller guarantees it.
    unsafe { timeout.as_ref() }.map(|&units| deadline(units))
}

/// Waits for one of the objects or for all of them. If it is on behalf of a program, it ends when
/// the program does.
///
/// # Safety
/// The objects must be valid until it returns.
pub unsafe fn wait(
    objects: &[*mut Header],
    all: bool,
    for_user: bool,
    until: Option<u64>,
) -> Status {
    const ABANDONED: u32 = 0x80;
    let is_ready = || {
        // SAFETY: the caller guarantees it.
        let mut signaled = objects.iter().map(|&o| unsafe { Header::is_signaled(o) });
        match all {
            true => signaled.all(|s| s),
            false => signaled.any(|s| s),
        }
    };
    let program = for_user.then(scheduler::current_thread).flatten();
    let is_doomed = || program.as_ref().is_some_and(|thread| thread.is_doomed());
    let mut keys = Vec::new();
    loop {
        {
            let _guard = DISPATCHER.lock();
            // SAFETY: the caller guarantees it.
            unsafe {
                let index = match all {
                    true => is_ready().then_some(0),
                    false => objects.iter().position(|&o| Header::is_signaled(o)),
                };
                if let Some(index) = index {
                    let taken = if all {
                        objects
                    } else {
                        &objects[index..=index]
                    };
                    let abandoned = taken.iter().fold(false, |any, &o| Header::consume(o) | any);
                    return Status(index as u32 + if abandoned { ABANDONED } else { 0 });
                }
            }
        }
        if is_doomed() {
            return Status::USER_APC;
        }
        if until.is_some_and(|until| scheduler::ticks() >= until) {
            return Status::TIMEOUT;
        }
        assert!(
            scheduler::can_wait(),
            "un controlador espera con el IRQL en {} (IRQL_NOT_LESS_OR_EQUAL)",
            cpu::irql()
        );
        if keys.is_empty() {
            keys = objects.iter().map(|&object| object as usize).collect();
        }
        scheduler::block(WaitFor::Any(&raw const *keys), until, || {
            !is_ready() && !is_doomed()
        });
    }
}

pub unsafe extern "win64" fn wait_for_single_object(
    object: *mut Header,
    _reason: u32,
    mode: u8,
    _alertable: u8,
    timeout: *const i64,
) -> Status {
    unsafe { wait(&[object], false, mode != 0, limit(timeout)) }
}

pub unsafe extern "win64" fn wait_for_multiple_objects(
    count: u32,
    objects: *const *mut Header,
    kind: u32,
    _reason: u32,
    mode: u8,
    _alertable: u8,
    timeout: *const i64,
    _blocks: u64,
) -> Status {
    const MOST: u32 = 64;
    const ALL: u32 = 0;
    assert!(
        (1..=MOST).contains(&count),
        "un controlador espera a {count} objetos a la vez (MAXIMUM_WAIT_OBJECTS_EXCEEDED)"
    );
    unsafe {
        let objects = core::slice::from_raw_parts(objects, count as usize);
        wait(objects, kind == ALL, mode != 0, limit(timeout))
    }
}

pub unsafe extern "win64" fn delay_execution(
    mode: u8,
    _alertable: u8,
    interval: *const i64,
) -> Status {
    let never = Header::new(
        waitable::NOTIFICATION_EVENT,
        size_of::<Header>(),
        0,
        core::ptr::null_mut(),
    );
    match unsafe {
        wait(
            &[(&raw const never).cast_mut()],
            false,
            mode != 0,
            limit(interval),
        )
    } {
        Status::TIMEOUT => Status::SUCCESS,
        status => status,
    }
}

// Fast mutexes. Whoever has one works at `APC_LEVEL`.

unsafe fn take_fast(mutex: *mut FastMutex) -> bool {
    let _guard = DISPATCHER.lock();
    unsafe {
        let is_free = (*mutex).count == 1;
        if is_free {
            (*mutex).count = 0;
            (*mutex).owner = processor_thread();
        }
        is_free
    }
}

pub unsafe extern "win64" fn acquire_fast_mutex_unsafe(mutex: *mut FastMutex) {
    let count = unsafe { &raw const (*mutex).count };
    while !unsafe { take_fast(mutex) } {
        scheduler::block_while(mutex as usize, || unsafe { count.read_volatile() } != 1);
    }
}

pub unsafe extern "win64" fn release_fast_mutex_unsafe(mutex: *mut FastMutex) {
    {
        let _guard = DISPATCHER.lock();
        unsafe { ((*mutex).owner, (*mutex).count) = (0, 1) };
    }
    scheduler::wake_one(mutex as usize);
}

pub unsafe extern "win64" fn acquire_fast_mutex(mutex: *mut FastMutex) {
    let before = raise_irql(APC_LEVEL.max(cpu::irql()));
    unsafe {
        acquire_fast_mutex_unsafe(mutex);
        (*mutex).irql = before as u32;
    }
}

pub unsafe extern "win64" fn try_acquire_fast_mutex(mutex: *mut FastMutex) -> u8 {
    let before = raise_irql(APC_LEVEL.max(cpu::irql()));
    unsafe {
        if take_fast(mutex) {
            (*mutex).irql = before as u32;
            return 1;
        }
    }
    lower_irql(before);
    0
}

pub unsafe extern "win64" fn release_fast_mutex(mutex: *mut FastMutex) {
    unsafe {
        let before = (*mutex).irql as u8;
        release_fast_mutex_unsafe(mutex);
        lower_irql(before);
    }
}

// `ERESOURCE`: several read, or one writes.

pub unsafe extern "win64" fn initialize_resource(at: *mut Resource) -> Status {
    unsafe {
        at.write(core::mem::zeroed());
        ListEntry::init(&raw mut (*at).link);
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn delete_resource(_at: *mut Resource) -> Status {
    Status::SUCCESS
}

/// Waits until `take` can. `is_writer` makes the readers that come later wait.
unsafe fn acquire(
    at: *mut Resource,
    may_wait: bool,
    is_writer: bool,
    take: impl Fn(&mut Resource) -> bool,
) -> bool {
    let attempt = || {
        let _guard = DISPATCHER.lock();
        // SAFETY: the driver guarantees that it is one of its resources, and the lock is held.
        take(unsafe { &mut *at })
    };
    if attempt() {
        return true;
    }
    if !may_wait {
        return false;
    }
    let count = |change: i32| {
        let _guard = DISPATCHER.lock();
        // SAFETY: as above.
        unsafe { (*at).waiting = (*at).waiting.wrapping_add_signed(change) };
    };
    if is_writer {
        count(1);
    }
    while !attempt() {
        // It is looked at again now and then: `take` cannot be called with the scheduler's lock.
        let until = scheduler::deadline(10);
        scheduler::block(WaitFor::Key(at as usize), Some(until), || true);
    }
    if is_writer {
        count(-1);
    }
    true
}

pub unsafe extern "win64" fn acquire_resource_exclusive(at: *mut Resource, wait: u8) -> u8 {
    let own = processor_thread();
    let take = |resource: &mut Resource| {
        let is_mine = resource.exclusive > 0 && resource.owner == own;
        let is_free = resource.exclusive == 0 && resource.shared == 0;
        if is_mine || is_free {
            resource.exclusive += 1;
            resource.owner = own;
        }
        is_mine || is_free
    };
    unsafe { acquire(at, wait != 0, true, take) as u8 }
}

pub unsafe extern "win64" fn acquire_resource_shared(at: *mut Resource, wait: u8) -> u8 {
    unsafe { acquire_shared(at, wait != 0, false) }
}

pub unsafe extern "win64" fn acquire_resource_shared_starving(at: *mut Resource, wait: u8) -> u8 {
    unsafe { acquire_shared(at, wait != 0, true) }
}

unsafe fn acquire_shared(at: *mut Resource, may_wait: bool, goes_first: bool) -> u8 {
    let own = processor_thread();
    let take = |resource: &mut Resource| {
        if resource.exclusive > 0 && resource.owner == own {
            resource.exclusive += 1;
            return true;
        }
        // Whoever already reads can do so again.
        let first = goes_first || resource.waiting == 0 || resource.shared > 0;
        let can = resource.exclusive == 0 && first;
        resource.shared += can as u32;
        can
    };
    unsafe { acquire(at, may_wait, false, take) as u8 }
}

pub unsafe extern "win64" fn release_resource(at: *mut Resource) {
    let is_free = {
        let _guard = DISPATCHER.lock();
        // SAFETY: as in `acquire`.
        let resource = unsafe { &mut *at };
        if resource.exclusive > 0 {
            resource.exclusive -= 1;
        } else {
            assert!(
                resource.shared > 0,
                "un controlador suelta un ERESOURCE que no tenía (RESOURCE_NOT_OWNED)"
            );
            resource.shared -= 1;
        }
        resource.exclusive == 0 && resource.shared == 0
    };
    if is_free {
        scheduler::wake(at as usize);
    }
}

pub unsafe extern "win64" fn release_resource_for_thread(at: *mut Resource, _thread: u64) {
    unsafe { release_resource(at) };
}

pub unsafe extern "win64" fn convert_to_shared(at: *mut Resource) {
    {
        let _guard = DISPATCHER.lock();
        // SAFETY: as in `acquire`.
        let resource = unsafe { &mut *at };
        (resource.shared, resource.exclusive) = (resource.exclusive, 0);
    }
    scheduler::wake(at as usize);
}

pub unsafe extern "win64" fn is_acquired_exclusive(at: *const Resource) -> u8 {
    let _guard = DISPATCHER.lock();
    unsafe { ((*at).exclusive > 0 && (*at).owner == processor_thread()) as u8 }
}

/// How many times. Of those that only read it is not known who they are: all of them count.
pub unsafe extern "win64" fn is_acquired_shared(at: *const Resource) -> u32 {
    unsafe {
        if is_acquired_exclusive(at) != 0 {
            return (*at).exclusive;
        }
        (*at).shared
    }
}

pub extern "win64" fn enter_critical_region() {}

pub unsafe extern "win64" fn enter_and_acquire_exclusive(at: *mut Resource) -> u64 {
    unsafe { acquire_resource_exclusive(at, 1) };
    0
}

pub unsafe extern "win64" fn enter_and_acquire_shared(at: *mut Resource) -> u64 {
    unsafe { acquire_resource_shared(at, 1) };
    0
}

// Protection against something ending while it is used: twice how many use it, plus one when it is
// ending.

unsafe fn atomic<'a>(at: *mut u64) -> &'a AtomicU64 {
    // SAFETY: the driver guarantees that it is one of its numbers.
    unsafe { AtomicU64::from_ptr(at) }
}

pub unsafe extern "win64" fn initialize_rundown(at: *mut u64) {
    unsafe { *at = 0 };
}

pub unsafe extern "win64" fn acquire_rundown(at: *mut u64) -> u8 {
    let add = |value: u64| (value & 1 == 0).then_some(value + 2);
    unsafe { atomic(at) }
        .try_update(SeqCst, SeqCst, add)
        .is_ok() as u8
}

pub unsafe extern "win64" fn release_rundown(at: *mut u64) {
    if unsafe { atomic(at) }.fetch_sub(2, SeqCst) == 3 {
        scheduler::wake(at as usize);
    }
}

pub unsafe extern "win64" fn wait_for_rundown(at: *mut u64) {
    let state = unsafe { atomic(at) };
    state.fetch_or(1, SeqCst);
    while state.load(SeqCst) != 1 {
        scheduler::block_while(at as usize, || state.load(SeqCst) != 1);
    }
}

// Push locks: twice how many read, plus one if someone writes.

pub unsafe extern "win64" fn acquire_push_exclusive(at: *mut u64, _flags: u32) {
    let state = unsafe { atomic(at) };
    while state.compare_exchange(0, 1, SeqCst, SeqCst).is_err() {
        scheduler::block_while(at as usize, || state.load(SeqCst) != 0);
    }
}

pub unsafe extern "win64" fn acquire_push_shared(at: *mut u64, _flags: u32) {
    let state = unsafe { atomic(at) };
    let add = |value: u64| (value & 1 == 0).then_some(value + 2);
    while state.try_update(SeqCst, SeqCst, add).is_err() {
        scheduler::block_while(at as usize, || state.load(SeqCst) & 1 != 0);
    }
}

pub unsafe extern "win64" fn release_push_exclusive(at: *mut u64, _flags: u32) {
    unsafe { atomic(at) }.store(0, SeqCst);
    scheduler::wake(at as usize);
}

pub unsafe extern "win64" fn release_push_shared(at: *mut u64, _flags: u32) {
    if unsafe { atomic(at) }.fetch_sub(2, SeqCst) == 2 {
        scheduler::wake(at as usize);
    }
}

// What is left for later (DPC) and the timers. A thread of the highest priority attends both.

struct Deferred(VecDeque<*mut Dpc>);
// SAFETY: whoever has the lock has them.
unsafe impl Send for Deferred {}

struct Armed(Vec<(*mut Timer, u64)>);
// SAFETY: as above.
unsafe impl Send for Armed {}

static DEFERRED: SpinLock<Deferred> = SpinLock::new(Deferred(VecDeque::new()));
static HAS_DEFERRED: AtomicBool = AtomicBool::new(false);
static IS_RUNNING: AtomicBool = AtomicBool::new(false);
static TIMERS: SpinLock<Armed> = SpinLock::new(Armed(Vec::new()));
/// When the first one of them is due.
static NEXT: AtomicU64 = AtomicU64::new(u64::MAX);

fn deferred_key() -> usize {
    HAS_DEFERRED.as_ptr() as usize
}

fn idle_key() -> usize {
    IS_RUNNING.as_ptr() as usize
}

pub unsafe extern "win64" fn initialize_dpc(
    at: *mut Dpc,
    routine: Option<super::layout::Deferred>,
    context: u64,
) {
    const DPC: u8 = 19;
    const MEDIUM: u8 = 1;
    unsafe {
        at.write(Dpc {
            kind: DPC,
            importance: MEDIUM,
            processor: 0,
            link: ListEntry::NONE,
            routine,
            context,
            arguments: [0; 2],
            data: 0,
        });
    }
}

pub unsafe extern "win64" fn set_dpc_importance(at: *mut Dpc, importance: u32) {
    unsafe { (*at).importance = importance as u8 };
}

/// They all run in the same thread, wherever it is.
pub unsafe extern "win64" fn set_dpc_target(at: *mut Dpc, processor: i8) {
    unsafe { (*at).processor = processor as u16 };
}

pub unsafe extern "win64" fn insert_dpc(at: *mut Dpc, one: u64, two: u64) -> u8 {
    {
        let mut deferred = DEFERRED.lock();
        unsafe {
            if (*at).data != 0 {
                return 0;
            }
            (*at).data = 1;
            (*at).arguments = [one, two];
        }
        deferred.0.push_back(at);
        HAS_DEFERRED.store(true, SeqCst);
    }
    scheduler::wake(deferred_key());
    1
}

pub unsafe extern "win64" fn remove_dpc(at: *mut Dpc) -> u8 {
    let mut deferred = DEFERRED.lock();
    unsafe {
        if (*at).data == 0 {
            return 0;
        }
        (*at).data = 0;
    }
    deferred.0.retain(|&one| one != at);
    1
}

pub extern "win64" fn flush_dpcs() {
    let is_busy = || HAS_DEFERRED.load(SeqCst) || IS_RUNNING.load(SeqCst);
    while is_busy() {
        let until = scheduler::deadline(10);
        scheduler::block(WaitFor::Key(idle_key()), Some(until), is_busy);
    }
}

unsafe fn initialize_timer_with(at: *mut Timer, kind: u8) {
    unsafe {
        Header::init::<Timer>(at.cast(), kind, 0);
        ((*at).due, (*at).link) = (0, ListEntry::NONE);
        ((*at).dpc, (*at).processor, (*at).period) = (core::ptr::null_mut(), 0, 0);
    }
}

pub unsafe extern "win64" fn initialize_timer(at: *mut Timer) {
    unsafe { initialize_timer_with(at, waitable::NOTIFICATION_TIMER) };
}

pub unsafe extern "win64" fn initialize_timer_ex(at: *mut Timer, kind: u32) {
    unsafe { initialize_timer_with(at, waitable::NOTIFICATION_TIMER + (kind != 0) as u8) };
}

impl Armed {
    fn remove(&mut self, timer: *mut Timer) -> bool {
        let before = self.0.len();
        self.0.retain(|&(one, _)| one != timer);
        self.update();
        self.0.len() != before
    }

    fn update(&self) {
        let next = self.0.iter().map(|&(_, due)| due).min();
        NEXT.store(next.unwrap_or(u64::MAX), SeqCst);
    }
}

pub unsafe extern "win64" fn set_timer_ex(
    at: *mut Timer,
    due: i64,
    period: i32,
    dpc: *mut Dpc,
) -> u8 {
    let tick = deadline(due);
    let mut timers = TIMERS.lock();
    let was_armed = timers.remove(at);
    unsafe {
        {
            let _guard = DISPATCHER.lock();
            (*at).header.signaled = 0;
        }
        (*at).header.inserted = 1;
        ((*at).due, (*at).dpc, (*at).period) = (tick, dpc, period.max(0) as u32);
    }
    timers.0.push((at, tick));
    timers.update();
    drop(timers);
    if tick <= scheduler::ticks() {
        scheduler::wake(deferred_key());
    }
    was_armed as u8
}

pub unsafe extern "win64" fn set_timer(at: *mut Timer, due: i64, dpc: *mut Dpc) -> u8 {
    unsafe { set_timer_ex(at, due, 0, dpc) }
}

pub unsafe extern "win64" fn cancel_timer(at: *mut Timer) -> u8 {
    let mut timers = TIMERS.lock();
    let was_armed = timers.remove(at);
    unsafe { (*at).header.inserted = 0 };
    was_armed as u8
}

/// Whether something of what is waiting is in that range, or calls it.
pub fn uses(range: &core::ops::Range<u64>) -> bool {
    // SAFETY: those that are waiting are valid: the drivers guarantee it.
    let of_dpc = |dpc: *mut Dpc| unsafe {
        range.contains(&(dpc as u64))
            || (*dpc)
                .routine
                .is_some_and(|routine| range.contains(&(routine as usize as u64)))
    };
    let is_deferred = DEFERRED.lock().0.iter().any(|&dpc| of_dpc(dpc));
    let timers = TIMERS.lock();
    is_deferred
        || timers.0.iter().any(|&(timer, _)| {
            // SAFETY: as above.
            let dpc = unsafe { (*timer).dpc };
            range.contains(&(timer as u64)) || !dpc.is_null() && of_dpc(dpc)
        })
}

/// From the interrupt of the clock.
pub fn tick(now: u64) -> bool {
    NEXT.load(SeqCst) <= now
}

pub fn wake_deferred() {
    scheduler::wake(deferred_key());
}

/// Activates the timers whose time has come.
fn expire() {
    let now = scheduler::ticks();
    loop {
        let mut timers = TIMERS.lock();
        let Some(index) = timers.0.iter().position(|&(_, due)| due <= now) else {
            timers.update();
            return;
        };
        let (timer, due) = timers.0[index];
        // SAFETY: a timer that is waiting is valid: the driver guarantees it.
        let dpc = unsafe {
            let period = (*timer).period as u64 * scheduler::TICKS_PER_SECOND / 1000;
            if (*timer).period == 0 {
                timers.0.swap_remove(index);
                (*timer).header.inserted = 0;
            } else {
                timers.0[index].1 = (due + period.max(1)).max(now);
                (*timer).due = timers.0[index].1;
                if timers.0[index].1 <= now {
                    timers.0[index].1 = now + 1;
                }
            }
            change(timer.cast(), 1);
            (*timer).dpc
        };
        // With the lock still held: until then nobody can free it.
        wake(timer.cast());
        if !dpc.is_null() {
            unsafe { insert_dpc(dpc, 0, 0) };
        }
        drop(timers);
    }
}

/// The thread.
pub fn attend() {
    super::enter(|| {
        loop {
            let has_work = || HAS_DEFERRED.load(SeqCst) || NEXT.load(SeqCst) <= scheduler::ticks();
            if !has_work() {
                scheduler::block_while(deferred_key(), || !has_work());
            }
            expire();
            loop {
                // One that goes back to the queue each time does not stop the timers.
                if NEXT.load(SeqCst) <= scheduler::ticks() {
                    expire();
                }
                let found = {
                    let mut deferred = DEFERRED.lock();
                    let found = deferred.0.pop_front();
                    IS_RUNNING.store(found.is_some(), SeqCst);
                    if deferred.0.is_empty() {
                        HAS_DEFERRED.store(false, SeqCst);
                    }
                    found.map(|dpc| {
                        // SAFETY: it was waiting. From here on the driver can use it again, or
                        // free it.
                        unsafe {
                            (*dpc).data = 0;
                            (dpc, (*dpc).routine, (*dpc).context, (*dpc).arguments)
                        }
                    })
                };
                let Some((dpc, routine, context, [one, two])) = found else {
                    break;
                };
                if let Some(routine) = routine {
                    cpu::set_irql(DISPATCH_LEVEL);
                    // SAFETY: it is the function of the driver, which is still loaded.
                    unsafe { routine(dpc, context, one, two) };
                    cpu::set_irql(0);
                }
            }
            scheduler::wake(idle_key());
        }
    });
}
