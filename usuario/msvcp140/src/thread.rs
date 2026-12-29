//! Threads, locks, condition variables and time: what `<thread>`, `<mutex>`,
//! `<condition_variable>` and `<chrono>` call.
//!
//! Adapted from `mutex.cpp`, `cond.cpp`, `cthread.cpp`, `xtime.cpp` and `xnotify.cpp` of
//! Microsoft's standard library, which carry this notice:
//!
//! > This file is derived from software bearing the following restrictions:
//! >
//! > (c) Copyright William E. Kempf 2001
//! >
//! > Permission to use, copy, modify, distribute and sell this software and its documentation for
//! > any purpose is hereby granted without fee, provided that the above copyright notice appear in
//! > all copies and that both that copyright notice and this permission notice appear in supporting
//! > documentation. William E. Kempf makes no representations about the suitability of this
//! > software for any purpose. It is provided "as is" without express or implied warranty.

use crate::crt::*;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicI32, AtomicI64, AtomicU32, Ordering};

/// `_Thrd_result`.
mod result {
    pub const SUCCESS: i32 = 0;
    pub const NO_MEMORY: i32 = 1;
    pub const TIMED_OUT: i32 = 2;
    pub const BUSY: i32 = 3;
    pub const ERROR: i32 = 4;
}

// --- Time ---

/// `_timespec64`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Time {
    seconds: i64,
    nanoseconds: i32,
}

const NANOSECONDS: i32 = 1_000_000_000;
const PER_MILLISECOND: i32 = 1_000_000;
/// The system counts in hundreds of nanoseconds, since 1601.
const TICKS: i64 = 10_000_000;
const TICKS_TO_1970: i64 = 0x19D_B1DE_D53E_8000;

impl Time {
    fn now() -> Self {
        let ticks = _Xtime_get_ticks();
        Self {
            seconds: ticks / TICKS,
            nanoseconds: (ticks % TICKS) as i32 * 100,
        }
    }

    fn is_before(&self, other: &Self) -> bool {
        (self.seconds, self.nanoseconds) < (other.seconds, other.nanoseconds)
    }

    /// Milliseconds from another one to this one, rounding up. None if it has passed.
    fn since(&self, other: &Self) -> i32 {
        let carry = self.nanoseconds.div_euclid(NANOSECONDS);
        let mut seconds = self.seconds + carry as i64 - other.seconds;
        let mut nanoseconds = self.nanoseconds.rem_euclid(NANOSECONDS) - other.nanoseconds;
        if nanoseconds < 0 {
            seconds -= 1;
            nanoseconds += NANOSECONDS;
        }
        if seconds < 0 {
            return 0;
        }
        let rest = (nanoseconds as i64 + PER_MILLISECOND as i64 - 1) / PER_MILLISECOND as i64;
        seconds.wrapping_mul(1000).wrapping_add(rest) as i32
    }
}

//= _Xtime_get_ticks
pub extern "C" fn _Xtime_get_ticks() -> i64 {
    let mut time = 0;
    // SAFETY: it only writes there.
    unsafe { GetSystemTimePreciseAsFileTime(&mut time) };
    time as i64 - TICKS_TO_1970
}

//= _Xtime_diff_to_millis2
pub unsafe extern "C" fn _Xtime_diff_to_millis2(later: *const Time, sooner: *const Time) -> i32 {
    unsafe { (*later).since(&*sooner) }
}

//= _Xtime_diff_to_millis
pub unsafe extern "C" fn _Xtime_diff_to_millis(later: *const Time) -> i32 {
    unsafe { (*later).since(&Time::now()) }
}

//= xtime_get
pub unsafe extern "C" fn xtime_get(to: *mut Time, base: i32) -> i32 {
    const UTC: i32 = 1;
    if base != UTC || to.is_null() {
        return 0;
    }
    unsafe { to.write(Time::now()) };
    base
}

//= _Query_perf_counter
pub extern "C" fn _Query_perf_counter() -> i64 {
    let mut value = 0;
    // SAFETY: it only writes there.
    unsafe { QueryPerformanceCounter(&mut value) };
    value
}

//= _Query_perf_frequency
pub extern "C" fn _Query_perf_frequency() -> i64 {
    // It never changes.
    static FREQUENCY: AtomicI64 = AtomicI64::new(0);
    let mut value = FREQUENCY.load(Ordering::Relaxed);
    if value == 0 {
        // SAFETY: it only writes there.
        unsafe { QueryPerformanceFrequency(&mut value) };
        FREQUENCY.store(value, Ordering::Relaxed);
    }
    value
}

// --- Locks ---

/// `_Mtx_internal_imp_t`. The programs reserve its 80 bytes.
#[repr(C)]
pub struct Mutex {
    kind: i32,
    _unused: u64,
    lock: u64,
    _padding: [u64; 6],
    /// Thread that holds it, or -1.
    owner: AtomicI32,
    count: i32,
}

const PLAIN: i32 = 1;
const RECURSIVE: i32 = 0x100;
const NOBODY: i32 = -1;

const fn new_mutex(kind: i32) -> Mutex {
    Mutex {
        kind,
        _unused: 0,
        lock: 0,
        _padding: [0; 6],
        owner: AtomicI32::new(NOBODY),
        count: 0,
    }
}

fn thread_id() -> i32 {
    // SAFETY: it receives nothing.
    unsafe { GetCurrentThreadId() as i32 }
}

impl Mutex {
    fn is_mine(&self) -> bool {
        // Only this thread can have written its own number.
        self.owner.load(Ordering::Relaxed) == thread_id()
    }

    /// Something else is going to release the lock, or has just taken it.
    unsafe fn forget(this: *mut Self) {
        unsafe {
            (*this).owner.store(NOBODY, Ordering::Relaxed);
            (*this).count -= 1;
        }
    }

    unsafe fn claim(this: *mut Self) {
        unsafe {
            (*this).owner.store(thread_id(), Ordering::Relaxed);
            (*this).count += 1;
        }
    }

    /// Waits for the lock until a time, or without limit.
    unsafe fn acquire(this: *mut Self, until: Option<&Time>) -> i32 {
        unsafe {
            let lock = &raw mut (*this).lock;
            let mine = (*this).is_mine();
            if (*this).kind & !RECURSIVE == PLAIN {
                if !mine {
                    AcquireSRWLockExclusive(lock);
                    (*this).owner.store(thread_id(), Ordering::Relaxed);
                }
                (*this).count += 1;
                return result::SUCCESS;
            }
            let attempt = || mine || TryAcquireSRWLockExclusive(lock) != 0;
            let is_now =
                |time: &Time| time.seconds < 0 || (time.seconds == 0 && time.nanoseconds <= 0);
            let mut acquired = match until {
                None => {
                    if !mine {
                        AcquireSRWLockExclusive(lock);
                    }
                    true
                }
                Some(time) if is_now(time) => attempt(),
                Some(time) => loop {
                    if !Time::now().is_before(time) {
                        break false;
                    }
                    if attempt() {
                        break true;
                    }
                    // Windows spins here; this lets the owner advance.
                    SwitchToThread();
                },
            };
            if acquired && mine && (*this).kind & RECURSIVE == 0 {
                acquired = false;
            } else if acquired {
                (*this).owner.store(thread_id(), Ordering::Relaxed);
                (*this).count += 1;
            }
            match until {
                _ if acquired => result::SUCCESS,
                Some(time) if time.seconds != 0 || time.nanoseconds != 0 => result::TIMED_OUT,
                _ => result::BUSY,
            }
        }
    }
}

//= _Mtx_init_in_situ
pub unsafe extern "C" fn _Mtx_init_in_situ(this: *mut Mutex, kind: i32) {
    unsafe { this.write(new_mutex(kind)) };
}

//= _Mtx_destroy_in_situ
pub extern "C" fn _Mtx_destroy_in_situ(_this: *mut Mutex) {}

//= _Mtx_init
pub unsafe extern "C" fn _Mtx_init(to: *mut *mut Mutex, kind: i32) -> i32 {
    unsafe {
        let mutex = calloc(1, size_of::<Mutex>()).cast::<Mutex>();
        to.write(mutex);
        if mutex.is_null() {
            return result::NO_MEMORY;
        }
        _Mtx_init_in_situ(mutex, kind);
    }
    result::SUCCESS
}

//= _Mtx_destroy
pub unsafe extern "C" fn _Mtx_destroy(this: *mut Mutex) {
    unsafe { free(this.cast()) };
}

//= _Mtx_lock
pub unsafe extern "C" fn _Mtx_lock(this: *mut Mutex) -> i32 {
    unsafe { Mutex::acquire(this, None) }
}

//= _Mtx_trylock
pub unsafe extern "C" fn _Mtx_trylock(this: *mut Mutex) -> i32 {
    let now = Time {
        seconds: 0,
        nanoseconds: 0,
    };
    unsafe { Mutex::acquire(this, Some(&now)) }
}

//= _Mtx_timedlock
pub unsafe extern "C" fn _Mtx_timedlock(this: *mut Mutex, until: *const Time) -> i32 {
    match unsafe { Mutex::acquire(this, until.as_ref()) } {
        result::BUSY => result::TIMED_OUT,
        other => other,
    }
}

//= _Mtx_unlock
pub unsafe extern "C" fn _Mtx_unlock(this: *mut Mutex) -> i32 {
    unsafe {
        (*this).count -= 1;
        if (*this).count == 0 {
            (*this).owner.store(NOBODY, Ordering::Relaxed);
            ReleaseSRWLockExclusive(&raw mut (*this).lock);
        }
    }
    result::SUCCESS
}

//= _Mtx_current_owns
pub unsafe extern "C" fn _Mtx_current_owns(this: *const Mutex) -> i32 {
    unsafe { ((*this).is_mine() && (*this).count != 0) as i32 }
}

//= _Mtx_getconcrtcs
pub unsafe extern "C" fn _Mtx_getconcrtcs(this: *mut Mutex) -> *mut u64 {
    unsafe { &raw mut (*this)._unused }
}

//= _Mtx_clear_owner
pub unsafe extern "C" fn _Mtx_clear_owner(this: *mut Mutex) {
    unsafe { Mutex::forget(this) };
}

//= _Mtx_reset_owner
pub unsafe extern "C" fn _Mtx_reset_owner(this: *mut Mutex) {
    unsafe { Mutex::claim(this) };
}

//= __set_stl_sync_api_mode
pub extern "C" fn __set_stl_sync_api_mode(_mode: i32) {}

static SHARED_POINTERS: AtomicI64 = AtomicI64::new(0);

//= _Lock_shared_ptr_spin_lock
pub extern "C" fn _Lock_shared_ptr_spin_lock() {
    // SAFETY: it is an initialized `SRWLOCK`.
    unsafe { AcquireSRWLockExclusive(SHARED_POINTERS.as_ptr().cast()) };
}

//= _Unlock_shared_ptr_spin_lock
pub extern "C" fn _Unlock_shared_ptr_spin_lock() {
    // SAFETY: this thread holds it.
    unsafe { ReleaseSRWLockExclusive(SHARED_POINTERS.as_ptr().cast()) };
}

//= int _Execute_once(once_flag&,int(*)(void*,void*,void**),void*)
pub unsafe extern "C" fn _Execute_once(once: *mut u64, start: u64, data: u64) -> i32 {
    unsafe { InitOnceExecuteOnce(once, start, data, 0) }
}

// --- Condition variables ---

/// `_Cnd_internal_imp_t`. The programs reserve its 72 bytes.
#[repr(C)]
pub struct Condition {
    _unused: u64,
    variable: u64,
}

const CONDITION_SIZE: usize = 72;

//= _Cnd_init_in_situ
pub unsafe extern "C" fn _Cnd_init_in_situ(this: *mut Condition) {
    let new = Condition {
        _unused: 0,
        variable: 0,
    };
    unsafe { this.write(new) };
}

//= _Cnd_destroy_in_situ
pub extern "C" fn _Cnd_destroy_in_situ(_this: *mut Condition) {}

//= _Cnd_init
pub unsafe extern "C" fn _Cnd_init(to: *mut *mut Condition) -> i32 {
    unsafe {
        let new = calloc(1, CONDITION_SIZE).cast::<Condition>();
        to.write(new);
        if new.is_null() {
            return result::NO_MEMORY;
        }
    }
    result::SUCCESS
}

//= _Cnd_destroy
pub unsafe extern "C" fn _Cnd_destroy(this: *mut Condition) {
    unsafe { free(this.cast()) };
}

/// Whether something woke it up before the time ran out.
unsafe fn wait(this: *mut Condition, mutex: *mut Mutex, milliseconds: u32) -> bool {
    unsafe {
        Mutex::forget(mutex);
        let (variable, lock) = (&raw mut (*this).variable, &raw mut (*mutex).lock);
        let awake = SleepConditionVariableSRW(variable, lock, milliseconds, 0) != 0;
        if !awake && milliseconds == INFINITE {
            abort();
        }
        Mutex::claim(mutex);
        awake
    }
}

//= _Cnd_wait
pub unsafe extern "C" fn _Cnd_wait(this: *mut Condition, mutex: *mut Mutex) -> i32 {
    unsafe { wait(this, mutex, INFINITE) };
    result::SUCCESS
}

//= _Cnd_timedwait
pub unsafe extern "C" fn _Cnd_timedwait(
    this: *mut Condition,
    mutex: *mut Mutex,
    until: *const Time,
) -> i32 {
    unsafe {
        let Some(until) = until.as_ref() else {
            return _Cnd_wait(this, mutex);
        };
        let awake = wait(this, mutex, until.since(&Time::now()) as u32);
        if !awake && until.since(&Time::now()) == 0 {
            return result::TIMED_OUT;
        }
    }
    result::SUCCESS
}

//= _Cnd_signal
pub unsafe extern "C" fn _Cnd_signal(this: *mut Condition) -> i32 {
    unsafe { WakeConditionVariable(&raw mut (*this).variable) };
    result::SUCCESS
}

//= _Cnd_broadcast
pub unsafe extern "C" fn _Cnd_broadcast(this: *mut Condition) -> i32 {
    unsafe { WakeAllConditionVariable(&raw mut (*this).variable) };
    result::SUCCESS
}

/// What has to be announced when a thread ends.
struct Announcement {
    thread: i32,
    mutex: *mut Mutex,
    condition: *mut Condition,
    done: *mut i32,
}

static ANNOUNCEMENTS: Lock<alloc::vec::Vec<Announcement>> = Lock::new(alloc::vec::Vec::new());

//= _Cnd_register_at_thread_exit
pub extern "C" fn _Cnd_register_at_thread_exit(
    condition: *mut Condition,
    mutex: *mut Mutex,
    done: *mut i32,
) {
    ANNOUNCEMENTS.lock().push(Announcement {
        thread: thread_id(),
        mutex,
        condition,
        done,
    });
}

//= _Cnd_unregister_at_thread_exit
pub extern "C" fn _Cnd_unregister_at_thread_exit(mutex: *mut Mutex) {
    ANNOUNCEMENTS.lock().retain(|each| each.mutex != mutex);
}

//= _Cnd_do_broadcast_at_thread_exit
pub extern "C" fn _Cnd_do_broadcast_at_thread_exit() {
    let thread = thread_id();
    ANNOUNCEMENTS.lock().retain(|each| {
        if each.thread != thread {
            return true;
        }
        // SAFETY: whoever registered it guarantees that it is still there.
        unsafe {
            if let Some(done) = each.done.as_mut() {
                *done = 1;
            }
            _Cnd_broadcast(each.condition);
            _Mtx_unlock(each.mutex);
        }
        false
    });
}

// --- Threads ---

/// `_Thrd_t`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Thread {
    handle: Handle,
    id: u32,
}

//= _Thrd_abort
pub unsafe extern "C" fn _Thrd_abort(text: *const u8) -> ! {
    unsafe { _Rng_abort(text) }
}

//= void _Rng_abort(const char*)
pub unsafe extern "C" fn _Rng_abort(text: *const u8) -> ! {
    unsafe {
        let errors = __acrt_iob_func(2);
        fputs(text, errors);
        fputc(b'\n' as i32, errors);
        abort()
    }
}

//= _Thrd_exit
pub extern "C" fn _Thrd_exit(code: i32) -> ! {
    // SAFETY: it only ends this thread.
    unsafe { _endthreadex(code as u32) }
}

//= _Thrd_start
pub unsafe extern "C" fn _Thrd_start(to: *mut Thread, start: u64, data: *mut u8) -> i32 {
    unsafe {
        (*to).handle = _beginthreadex(0, 0, start, data, 0, &raw mut (*to).id);
        if (*to).handle == 0 {
            result::ERROR
        } else {
            result::SUCCESS
        }
    }
}

/// What a new thread runs. It stays in the frame of its creator, which waits for it to be read.
struct Start {
    function: extern "C" fn(*mut u8) -> i32,
    data: *mut u8,
    read: AtomicU32,
    condition: Condition,
    mutex: Mutex,
}

unsafe extern "C" fn run(start: *mut u8) -> u32 {
    unsafe {
        let start = start.cast::<Start>();
        let (function, data) = ((*start).function, (*start).data);
        _Mtx_lock(&raw mut (*start).mutex);
        (*start).read.store(1, Ordering::Release);
        _Cnd_signal(&raw mut (*start).condition);
        _Mtx_unlock(&raw mut (*start).mutex);
        let code = function(data);
        _Cnd_do_broadcast_at_thread_exit();
        code as u32
    }
}

//= _Thrd_create
pub unsafe extern "C" fn _Thrd_create(
    to: *mut Thread,
    function: extern "C" fn(*mut u8) -> i32,
    data: *mut u8,
) -> i32 {
    let mut start = Start {
        function,
        data,
        read: AtomicU32::new(0),
        condition: Condition {
            _unused: 0,
            variable: 0,
        },
        mutex: new_mutex(PLAIN),
    };
    unsafe {
        let start = &raw mut start;
        let mutex = &raw mut (*start).mutex;
        _Mtx_lock(mutex);
        let code = _Thrd_start(to, run as *const () as u64, start.cast());
        while code == result::SUCCESS && (*start).read.load(Ordering::Acquire) == 0 {
            _Cnd_wait(&raw mut (*start).condition, mutex);
        }
        _Mtx_unlock(mutex);
        code
    }
}

//= _Thrd_join
pub unsafe extern "C" fn _Thrd_join(thread: Thread, code: *mut i32) -> i32 {
    unsafe {
        if WaitForSingleObjectEx(thread.handle, INFINITE, 0) == u32::MAX {
            return result::ERROR;
        }
        if !code.is_null() && GetExitCodeThread(thread.handle, code.cast()) == 0 {
            return result::ERROR;
        }
    }
    _Thrd_detach(thread)
}

//= _Thrd_detach
pub extern "C" fn _Thrd_detach(thread: Thread) -> i32 {
    // SAFETY: a handle that is not valid only gives an error.
    if unsafe { CloseHandle(thread.handle) } != 0 {
        result::SUCCESS
    } else {
        result::ERROR
    }
}

//= _Thrd_sleep
pub unsafe extern "C" fn _Thrd_sleep(until: *const Time) {
    unsafe {
        loop {
            let now = Time::now();
            Sleep((*until).since(&now) as u32);
            if !Time::now().is_before(&*until) {
                break;
            }
        }
    }
}

//= _Thrd_yield
pub extern "C" fn _Thrd_yield() {
    // SAFETY: it receives nothing.
    unsafe { SwitchToThread() };
}

//= _Thrd_equal
pub extern "C" fn _Thrd_equal(first: Thread, second: Thread) -> i32 {
    (first.id == second.id) as i32
}

//= _Thrd_current
pub extern "C" fn _Thrd_current() -> Thread {
    Thread {
        handle: 0,
        id: _Thrd_id(),
    }
}

//= _Thrd_id
pub extern "C" fn _Thrd_id() -> u32 {
    thread_id() as u32
}

//= _Thrd_hardware_concurrency
pub extern "C" fn _Thrd_hardware_concurrency() -> u32 {
    const PACKAGES: u32 = 3;
    // Positions in `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX`.
    const SIZE: usize = 4;
    const GROUPS: usize = 30;
    const MASKS: usize = 32;
    const MASK: usize = 16;
    let mut size = 0;
    // SAFETY: with no room, it only says how much it needs.
    unsafe { GetLogicalProcessorInformationEx(PACKAGES, ptr::null_mut(), &mut size) };
    let mut buffer = alloc::vec![0; size as usize];
    // SAFETY: it has the size that was requested.
    let done =
        unsafe { GetLogicalProcessorInformationEx(PACKAGES, buffer.as_mut_ptr(), &mut size) };
    if done == 0 {
        return 0;
    }
    let number = |at: usize, count: usize| {
        let bytes = buffer.get(at..at + count).unwrap_or_default();
        bytes
            .iter()
            .rev()
            .fold(0, |value, &byte| value << 8 | byte as u64)
    };
    let (mut at, mut count) = (0, 0);
    while at < size as usize {
        for group in 0..number(at + GROUPS, 2) as usize {
            count += number(at + MASKS + group * MASK, 8).count_ones();
        }
        at += (number(at + SIZE, 4) as usize).max(MASKS);
    }
    count
}

//= uint _Random_device()
pub extern "C" fn _Random_device() -> u32 {
    let mut value = 0;
    // SAFETY: it only writes there.
    if unsafe { rand_s(&mut value) } != 0 {
        crate::throw::_Xout_of_range(c"invalid random_device value".as_ptr().cast());
    }
    value
}
