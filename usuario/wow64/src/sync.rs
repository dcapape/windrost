//! What waits without going through a handle. Its structures are in the memory of the program, and in 32
//! bits they are smaller: those of `ntdll.dll` do not fit.

use crate::gateway::{Call, call_32, give};
use crate::{RtlWaitOnAddress, RtlWakeAddressAll, RtlWakeAddressSingle, fail, read, thread, write};
use comun::nt::Status;
use core::ptr;
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering::SeqCst};

const INFINITE: u32 = u32::MAX;
const TIMED_OUT: u32 = 1460;

fn word(at: u32) -> &'static AtomicU32 {
    // SAFETY: whoever calls gives the address of its own structure.
    unsafe { AtomicU32::from_ptr(at as u64 as *mut u32) }
}

/// Waits while it has that value. `false` if the time runs out.
fn wait(word: &AtomicU32, value: u32, ms: u32) -> bool {
    let timeout = -(ms as i64) * 10_000;
    let timeout = match ms {
        INFINITE => ptr::null(),
        _ => &raw const timeout,
    };
    let (at, value) = (word.as_ptr().cast(), (&raw const value).cast());
    // SAFETY: both are words, and they last during the call.
    unsafe { RtlWaitOnAddress(at, value, 4, timeout) != Status::TIMEOUT }
}

fn wake_one(word: &AtomicU32) {
    // SAFETY: it is a word.
    unsafe { RtlWakeAddressSingle(word.as_ptr().cast()) };
}

fn wake_all(word: &AtomicU32) {
    // SAFETY: it is a word.
    unsafe { RtlWakeAddressAll(word.as_ptr().cast()) };
}

// --- `CRITICAL_SECTION`: information, count, recursion, owner, event and spins ---

const SECTION: u32 = 24;
const COUNT: u32 = 4;
const RECURSION: u32 = 8;
const OWNER: u32 = 12;
const SPINS: u32 = 20;

// Its count is one less than what it means: nobody, one, or one and others waiting.
const FREE: u32 = u32::MAX;
const TAKEN: u32 = 0;
const CONTENDED: u32 = 1;

fn start_section(at: u32, spins: u32) {
    let values = [u32::MAX, FREE, 0, 0, 0, spins & 0xFF_FFFF];
    const _: () = assert!(size_of::<[u32; 6]>() == SECTION as usize);
    // SAFETY: the program gives its room.
    unsafe { write(at, values) };
}

pub unsafe fn initialize(call: &mut Call) -> u64 {
    start_section(call.argument(0), 0);
    0
}

pub unsafe fn initialize_with_spins(call: &mut Call) -> u64 {
    start_section(call.argument(0), call.argument(1));
    1
}

/// Those of `ntdll.dll` return a status.
pub unsafe fn initialize_status(call: &mut Call) -> u64 {
    start_section(call.argument(0), 0);
    0
}

pub unsafe fn set_spins(call: &mut Call) -> u64 {
    word(call.argument(0) + SPINS).swap(call.argument(1), SeqCst) as u64
}

pub unsafe fn delete(call: &mut Call) -> u64 {
    unsafe { write(call.argument(0), [0u32, FREE, 0, 0, 0, 0]) };
    0
}

fn try_enter_section(at: u32) -> bool {
    let me = thread::id();
    let free = word(at + COUNT).compare_exchange(FREE, TAKEN, SeqCst, SeqCst);
    if free.is_ok() {
        word(at + OWNER).store(me, SeqCst);
        word(at + RECURSION).store(1, SeqCst);
        return true;
    }
    if word(at + OWNER).load(SeqCst) == me {
        word(at + RECURSION).fetch_add(1, SeqCst);
        return true;
    }
    false
}

fn enter_section(at: u32) {
    if try_enter_section(at) {
        return;
    }
    let count = word(at + COUNT);
    while count.swap(CONTENDED, SeqCst) != FREE {
        wait(count, CONTENDED, INFINITE);
    }
    word(at + OWNER).store(thread::id(), SeqCst);
    word(at + RECURSION).store(1, SeqCst);
}

fn leave_section(at: u32) {
    if word(at + RECURSION).fetch_sub(1, SeqCst) != 1 {
        return;
    }
    word(at + OWNER).store(0, SeqCst);
    let count = word(at + COUNT);
    if count.swap(FREE, SeqCst) == CONTENDED {
        wake_one(count);
    }
}

pub unsafe fn enter(call: &mut Call) -> u64 {
    enter_section(call.argument(0));
    0
}

pub unsafe fn try_enter(call: &mut Call) -> u64 {
    try_enter_section(call.argument(0)) as u64
}

pub unsafe fn leave(call: &mut Call) -> u64 {
    leave_section(call.argument(0));
    0
}

// --- `SRWLOCK`: who has it, whether anyone waits and how many are reading ---

const EXCLUSIVE: u32 = 1;
const WAITED: u32 = 2;
const READER: u32 = 4;

fn take_lock(lock: &AtomicU32, is_shared: bool) -> bool {
    let (busy, add) = match is_shared {
        true => (EXCLUSIVE, READER),
        false => (!WAITED, EXCLUSIVE),
    };
    let next = |value: u32| (value & busy == 0).then(|| value + add);
    lock.try_update(SeqCst, SeqCst, next).is_ok()
}

fn lock(lock: &AtomicU32, is_shared: bool) {
    while !take_lock(lock, is_shared) {
        let value = lock.load(SeqCst);
        let is_busy = value & if is_shared { EXCLUSIVE } else { !WAITED } != 0;
        let waited = value | WAITED;
        let marked = lock.compare_exchange(value, waited, SeqCst, SeqCst);
        if is_busy && marked.is_ok() {
            wait(lock, waited, INFINITE);
        }
    }
}

fn unlock(lock: &AtomicU32, is_shared: bool) {
    let taken = if is_shared { READER } else { EXCLUSIVE };
    let mut is_waited = false;
    let _ = lock.try_update(SeqCst, SeqCst, |value| {
        let rest = value.wrapping_sub(taken);
        is_waited = rest == WAITED;
        Some(if is_waited { 0 } else { rest })
    });
    if is_waited {
        wake_all(lock);
    }
}

/// Also for `InitializeConditionVariable` and `InitOnceInitialize`.
pub unsafe fn clear(call: &mut Call) -> u64 {
    unsafe { write(call.argument(0), 0u32) };
    0
}

pub unsafe fn lock_exclusive(call: &mut Call) -> u64 {
    lock(word(call.argument(0)), false);
    0
}

pub unsafe fn lock_shared(call: &mut Call) -> u64 {
    lock(word(call.argument(0)), true);
    0
}

pub unsafe fn try_exclusive(call: &mut Call) -> u64 {
    take_lock(word(call.argument(0)), false) as u64
}

pub unsafe fn try_shared(call: &mut Call) -> u64 {
    take_lock(word(call.argument(0)), true) as u64
}

pub unsafe fn unlock_exclusive(call: &mut Call) -> u64 {
    unlock(word(call.argument(0)), false);
    0
}

pub unsafe fn unlock_shared(call: &mut Call) -> u64 {
    unlock(word(call.argument(0)), true);
    0
}

// --- `CONDITION_VARIABLE`: how many times it has been told ---

pub unsafe fn wake(call: &mut Call) -> u64 {
    let word = word(call.argument(0));
    word.fetch_add(1, SeqCst);
    wake_one(word);
    0
}

pub unsafe fn wake_everyone(call: &mut Call) -> u64 {
    let word = word(call.argument(0));
    word.fetch_add(1, SeqCst);
    wake_all(word);
    0
}

fn slept(in_time: bool) -> u64 {
    match in_time {
        true => 1,
        false => fail(TIMED_OUT),
    }
}

/// `SleepConditionVariableCS(variable, section, ms)`.
pub unsafe fn sleep_section(call: &mut Call) -> u64 {
    let (variable, section) = (word(call.argument(0)), call.argument(1));
    let value = variable.load(SeqCst);
    leave_section(section);
    let in_time = wait(variable, value, call.argument(2));
    enter_section(section);
    slept(in_time)
}

/// `SleepConditionVariableSRW(variable, lock, ms, flags)`.
pub unsafe fn sleep_lock(call: &mut Call) -> u64 {
    let (variable, its_lock) = (word(call.argument(0)), word(call.argument(1)));
    let is_shared = call.argument(3) & 1 != 0;
    let value = variable.load(SeqCst);
    unlock(its_lock, is_shared);
    let in_time = wait(variable, value, call.argument(2));
    lock(its_lock, is_shared);
    slept(in_time)
}

// --- `INIT_ONCE`: how it is in the two low bits, and the value in the others ---

const NOT_DONE: u32 = 0;
const IN_PROGRESS: u32 = 1;
const DONE: u32 = 2;
const STATE: u32 = 3;

/// Whether the one who asks has to do it.
fn begin_once(once: &AtomicU32) -> bool {
    loop {
        let value = once.load(SeqCst);
        match value & STATE {
            DONE => return false,
            NOT_DONE => {
                let taken = once.compare_exchange(value, IN_PROGRESS, SeqCst, SeqCst);
                if taken.is_ok() {
                    return true;
                }
            }
            _ => {
                wait(once, value, INFINITE);
            }
        }
    }
}

fn end_once(once: &AtomicU32, value: u32) {
    once.store(value, SeqCst);
    wake_all(once);
}

/// `InitOnceExecuteOnce(once, function, parameter, context)`.
pub unsafe fn execute_once(call: &mut Call) -> u64 {
    let once = word(call.argument(0));
    unsafe {
        if begin_once(once) {
            let mut value = 0u32;
            let value_at = crate::low(&raw mut value as u64);
            let arguments = [call.argument(0), call.argument(2), value_at];
            if call_32(call.argument(1), &arguments) as u32 == 0 {
                end_once(once, NOT_DONE);
                return 0;
            }
            end_once(once, read::<u32>(value_at) & !STATE | DONE);
        }
        give(call.argument(3), once.load(SeqCst) & !STATE);
    }
    1
}

/// `InitOnceBeginInitialize(once, flags, pending, context)`.
pub unsafe fn begin_initialize(call: &mut Call) -> u64 {
    const ONLY_ASK: u32 = 1;
    const SEVERAL: u32 = 2;
    const NOT_READY: u32 = 31;
    let (once, flags) = (word(call.argument(0)), call.argument(1));
    let value = once.load(SeqCst);
    let is_pending = match value & STATE == DONE {
        true => false,
        false if flags & ONLY_ASK != 0 => return fail(NOT_READY),
        false if flags & SEVERAL != 0 => true,
        false => begin_once(once),
    };
    unsafe {
        give(call.argument(2), is_pending as u32);
        if !is_pending {
            give(call.argument(3), once.load(SeqCst) & !STATE);
        }
    }
    1
}

/// `InitOnceComplete(once, flags, context)`.
pub unsafe fn complete_once(call: &mut Call) -> u64 {
    const FAILED: u32 = 4;
    const SEVERAL: u32 = 2;
    let (once, flags) = (word(call.argument(0)), call.argument(1));
    if flags & FAILED != 0 {
        end_once(once, NOT_DONE);
        return 1;
    }
    let value = call.argument(2) & !STATE | DONE;
    if flags & SEVERAL != 0 {
        const ALREADY_EXISTS: u32 = 183;
        let first = once.compare_exchange(NOT_DONE, value, SeqCst, SeqCst);
        return if first.is_ok() {
            1
        } else {
            fail(ALREADY_EXISTS)
        };
    }
    end_once(once, value);
    1
}

const SUCCESS: u64 = 0;
const UNSUCCESSFUL: u64 = 0xC000_0001;

/// `RtlRunOnceExecuteOnce`, which is the same one with a status.
pub unsafe fn rtl_execute_once(call: &mut Call) -> u64 {
    match unsafe { execute_once(call) } {
        0 => UNSUCCESSFUL,
        _ => SUCCESS,
    }
}

/// `RtlRunOnceBeginInitialize(once, flags, context)`, which says whether it is pending with the status.
pub unsafe fn rtl_begin_initialize(call: &mut Call) -> u64 {
    const ONLY_ASK: u32 = 1;
    const SEVERAL: u32 = 2;
    const PENDING: u64 = 0x103;
    let (once, flags) = (word(call.argument(0)), call.argument(1));
    if once.load(SeqCst) & STATE != DONE {
        if flags & ONLY_ASK != 0 {
            return UNSUCCESSFUL;
        }
        if flags & SEVERAL != 0 || begin_once(once) {
            return PENDING;
        }
    }
    unsafe { give(call.argument(2), once.load(SeqCst) & !STATE) };
    SUCCESS
}

/// `RtlRunOnceComplete(once, flags, context)`.
pub unsafe fn rtl_complete_once(call: &mut Call) -> u64 {
    match unsafe { complete_once(call) } {
        0 => UNSUCCESSFUL,
        _ => SUCCESS,
    }
}

// --- `SLIST_HEADER`: the first one and, in the top half, how many and how many changes ---

fn list(at: u32) -> &'static AtomicU64 {
    // SAFETY: whoever calls gives the address of its own list.
    unsafe { AtomicU64::from_ptr(at as u64 as *mut u64) }
}

/// A change does not alter the count of changes going backwards.
fn change(old: u64, first: u32, by: i32) -> u64 {
    let depth = ((old >> 32) as u16).wrapping_add_signed(by as i16);
    let changes = ((old >> 48) as u16).wrapping_add(1);
    first as u64 | (depth as u64) << 32 | (changes as u64) << 48
}

pub unsafe fn start_list(call: &mut Call) -> u64 {
    list(call.argument(0)).store(0, SeqCst);
    0
}

pub unsafe fn push(call: &mut Call) -> u64 {
    let entry = call.argument(1);
    let put = |old: u64| {
        // SAFETY: the entry still belongs to the one that puts it.
        unsafe { write(entry, old as u32) };
        Some(change(old, entry, 1))
    };
    let old = list(call.argument(0)).try_update(SeqCst, SeqCst, put);
    old.unwrap_or(0) as u32 as u64
}

pub unsafe fn pop(call: &mut Call) -> u64 {
    let take = |old: u64| {
        let first = old as u32;
        // SAFETY: as in Windows, the memory of an entry that was on the list is not freed.
        (first != 0).then(|| change(old, unsafe { read(first) }, -1))
    };
    let old = list(call.argument(0)).try_update(SeqCst, SeqCst, take);
    old.unwrap_or(0) as u32 as u64
}

pub unsafe fn flush(call: &mut Call) -> u64 {
    let empty = |old: u64| Some((change(old, 0, 0) >> 48) << 48);
    let old = list(call.argument(0)).try_update(SeqCst, SeqCst, empty);
    old.unwrap_or(0) as u32 as u64
}

pub unsafe fn depth(call: &mut Call) -> u64 {
    list(call.argument(0)).load(SeqCst) >> 32 & 0xFFFF
}

pub unsafe fn first(call: &mut Call) -> u64 {
    list(call.argument(0)).load(SeqCst) as u32 as u64
}

// --- Those that `kernel32.dll` only has in 32 bits ---

fn signed_word(at: u32) -> &'static AtomicI32 {
    // SAFETY: whoever calls gives the address of its own number.
    unsafe { AtomicI32::from_ptr(at as u64 as *mut i32) }
}

pub unsafe fn increment(call: &mut Call) -> u64 {
    signed_word(call.argument(0))
        .fetch_add(1, SeqCst)
        .wrapping_add(1) as u32 as u64
}

pub unsafe fn decrement(call: &mut Call) -> u64 {
    signed_word(call.argument(0))
        .fetch_sub(1, SeqCst)
        .wrapping_sub(1) as u32 as u64
}

pub unsafe fn exchange(call: &mut Call) -> u64 {
    word(call.argument(0)).swap(call.argument(1), SeqCst) as u64
}

pub unsafe fn exchange_add(call: &mut Call) -> u64 {
    word(call.argument(0)).fetch_add(call.argument(1), SeqCst) as u64
}

fn previous<T>(result: Result<T, T>) -> T {
    match result {
        Ok(value) | Err(value) => value,
    }
}

/// `InterlockedCompareExchange(number, new, expected)`.
pub unsafe fn compare_exchange(call: &mut Call) -> u64 {
    let (new, expected) = (call.argument(1), call.argument(2));
    previous(word(call.argument(0)).compare_exchange(expected, new, SeqCst, SeqCst)) as u64
}

/// `InterlockedCompareExchange64(number, new, expected)`.
pub unsafe fn compare_exchange_64(call: &mut Call) -> u64 {
    let (new, expected) = (call.long(1), call.long(3));
    previous(list(call.argument(0)).compare_exchange(expected, new, SeqCst, SeqCst))
}
