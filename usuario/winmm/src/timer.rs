//! The time and the notifications. As in Windows, a single thread of the program serves all the
//! notifications and calls their functions one after another.

use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

const NO_ERROR: u32 = 0;
/// `TIMERR_NOCANDO`.
const CANNOT: u32 = 97;

/// The finest wait of the kernel, which counts time a hundred times per second.
const FINEST_PERIOD: u32 = 10;
const LONGEST_PERIOD: u32 = 1_000_000;

const INFINITE: u32 = u32::MAX;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, set: i32, name: u64) -> u64;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn GetCurrentThreadId() -> u32;
    fn GetTickCount64() -> u64;
    fn SetEvent(event: u64) -> i32;
    fn SetThreadPriority(thread: u64, priority: i32) -> i32;
    fn WaitForSingleObject(handle: u64, milliseconds: u32) -> u32;
}

// `kernel32.dll` does not have them, neither here nor on Windows.
#[link(name = "ntdll")]
unsafe extern "system" {
    /// Without a time limit, it waits for as long as it takes.
    fn RtlWaitOnAddress(
        address: *const AtomicU32,
        old: *const u32,
        size: usize,
        limit: *const i64,
    ) -> i32;
    fn RtlWakeAddressAll(address: *const AtomicU32);
}

fn now() -> u64 {
    // SAFETY: it has no requirements.
    unsafe { GetTickCount64() }
}

#[unsafe(no_mangle)]
pub extern "system" fn timeGetTime() -> u32 {
    now() as u32
}

// --- Precision ---

/// Those the program has requested and has not given back.
static PERIODS: Lock<Vec<u32>> = Lock::new(Vec::new());

/// It is not possible to wait with more precision than there already is, and it says so.
#[unsafe(no_mangle)]
pub extern "system" fn timeBeginPeriod(period: u32) -> u32 {
    if period < FINEST_PERIOD {
        return CANNOT;
    }
    PERIODS.lock().push(period);
    NO_ERROR
}

#[unsafe(no_mangle)]
pub extern "system" fn timeEndPeriod(period: u32) -> u32 {
    let mut periods = PERIODS.lock();
    match periods.iter().position(|&begun| begun == period) {
        Some(index) => {
            periods.swap_remove(index);
            NO_ERROR
        }
        None => CANNOT,
    }
}

/// `TIMECAPS`: the finest and the coarsest precision.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn timeGetDevCaps(target: *mut [u32; 2], size: u32) -> u32 {
    if target.is_null() || (size as usize) < size_of::<[u32; 2]>() {
        return CANNOT;
    }
    unsafe { *target = [FINEST_PERIOD, LONGEST_PERIOD] };
    NO_ERROR
}

// --- Avisos ---

/// `TIMECALLBACK`: the notification, two unused values and, between them, that of the program.
type Callback = unsafe extern "system" fn(u32, u32, u64, u64, u64);

#[derive(Clone, Copy)]
enum Action {
    Call(Callback, u64),
    SetEvent(u64),
}

#[derive(Clone, Copy)]
struct Timer {
    id: u32,
    /// When it is due, in milliseconds since startup.
    due: u64,
    /// Zero if it happens only once.
    period: u32,
    action: Action,
    /// `TIME_KILL_SYNCHRONOUS`: removing it waits for its function to finish.
    synchronous: bool,
}

struct Timers {
    list: Vec<Timer>,
    last_id: u32,
    /// Wakes the thread when there is a new notification. Zero if the thread does not exist.
    changed: u64,
}

static TIMERS: Lock<Timers> = Lock::new(Timers {
    list: Vec::new(),
    last_id: 0,
    changed: 0,
});

/// The notification whose function is running, if removing it must wait for it, or zero.
static RUNNING: AtomicU32 = AtomicU32::new(0);
/// The thread of the notifications.
static THREAD: AtomicU32 = AtomicU32::new(0);

impl Timers {
    /// Creates the thread the first time it is needed.
    fn start(&mut self) -> bool {
        const TIME_CRITICAL: i32 = 15;
        if self.changed != 0 {
            return true;
        }
        // SAFETY: `run` receives the event, which is never closed again.
        unsafe {
            let changed = CreateEventW(0, 0, 0, 0);
            if changed == 0 {
                return false;
            }
            let mut id = 0;
            let thread = CreateThread(0, 0, run, changed, 0, &mut id);
            if thread == 0 {
                CloseHandle(changed);
                return false;
            }
            SetThreadPriority(thread, TIME_CRITICAL);
            CloseHandle(thread);
            THREAD.store(id, Ordering::Relaxed);
            self.changed = changed;
        }
        true
    }

    /// The next one due. If it is periodic, leaves it for the next time.
    fn take_due(&mut self, now: u64) -> Option<Timer> {
        let index = self.next()?;
        let timer = self.list[index];
        if timer.due > now {
            return None;
        }
        if timer.period == 0 {
            self.list.remove(index);
        } else {
            // Counted from when it was due: delayed ones are recovered, and all of them go out.
            self.list[index].due += timer.period as u64;
        }
        Some(timer)
    }

    fn next(&self) -> Option<usize> {
        (0..self.list.len()).min_by_key(|&index| self.list[index].due)
    }
}

unsafe extern "system" fn run(changed: u64) -> u32 {
    loop {
        let mut timers = TIMERS.lock();
        let now = now();
        let Some(timer) = timers.take_due(now) else {
            let next = timers.next().map(|index| timers.list[index].due - now);
            drop(timers);
            // SAFETY: the event is never closed.
            unsafe { WaitForSingleObject(changed, next.map_or(INFINITE, |ms| ms as u32)) };
            continue;
        };
        // With the lock: after `timeKillEvent` it can no longer start.
        let running = if timer.synchronous { timer.id } else { 0 };
        RUNNING.store(running, Ordering::Release);
        drop(timers);
        // SAFETY: whoever requested the notification guarantees it.
        unsafe {
            match timer.action {
                Action::Call(callback, user) => callback(timer.id, 0, user, 0, 0),
                Action::SetEvent(event) => drop(SetEvent(event)),
            }
            RUNNING.store(0, Ordering::Release);
            RtlWakeAddressAll(&RUNNING);
        }
    }
}

/// Notifies after some time, once or periodically. Returns the number of the notification, or zero
/// if it cannot.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn timeSetEvent(
    delay: u32,
    _resolution: u32,
    target: u64,
    user: u64,
    flags: u32,
) -> u32 {
    const PERIODIC: u32 = 1;
    const SET_EVENT: u32 = 0x10;
    const PULSE_EVENT: u32 = 0x20;
    const KILL_SYNCHRONOUS: u32 = 0x100;
    // `PulseEvent` is not in windrost.
    if target == 0 || !(1..=LONGEST_PERIOD).contains(&delay) || flags & PULSE_EVENT != 0 {
        return 0;
    }
    let action = if flags & SET_EVENT != 0 {
        Action::SetEvent(target)
    } else {
        // SAFETY: without that option, it is the address of a function.
        Action::Call(
            unsafe { core::mem::transmute::<u64, Callback>(target) },
            user,
        )
    };
    let mut timers = TIMERS.lock();
    if !timers.start() {
        return 0;
    }
    timers.last_id = timers.last_id.checked_add(1).unwrap_or(1);
    let id = timers.last_id;
    timers.list.push(Timer {
        id,
        due: now() + delay as u64,
        period: if flags & PERIODIC != 0 { delay } else { 0 },
        action,
        synchronous: flags & KILL_SYNCHRONOUS != 0,
    });
    // SAFETY: it is the event `start` created.
    unsafe { SetEvent(timers.changed) };
    id
}

/// A removed notification does not start again. If its function is running, it only waits when that
/// was requested, and never if that function is the caller.
#[unsafe(no_mangle)]
pub extern "system" fn timeKillEvent(id: u32) -> u32 {
    let found = {
        let mut timers = TIMERS.lock();
        let index = timers.list.iter().position(|timer| timer.id == id);
        index.map(|index| timers.list.remove(index)).is_some()
    };
    // SAFETY: it has no requirements.
    let own_thread = THREAD.load(Ordering::Relaxed) == unsafe { GetCurrentThreadId() };
    while !own_thread && id != 0 && RUNNING.load(Ordering::Acquire) == id {
        // SAFETY: `RUNNING` and `id` are valid during the call.
        unsafe { RtlWaitOnAddress(&RUNNING, &id, size_of::<u32>(), ptr::null()) };
    }
    if found { NO_ERROR } else { CANNOT }
}
