use crate::native::*;
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, FALSE, SetLastError, TRUE, check, error, fail};
use comun::nt::{ObjectAttributes, Status, UnicodeString, object};
use core::ptr;

pub const INFINITE: u32 = u32::MAX;
const WAIT_FAILED: u32 = u32::MAX;
const UNITS_PER_MS: i64 = 10_000;

/// `SECURITY_ATTRIBUTES`.
#[repr(C)]
pub struct Security {
    length: u32,
    descriptor: u64,
    pub inherit: Bool,
}

impl Security {
    /// With that descriptor, which has to last as long as this.
    pub fn new(descriptor: u64) -> Self {
        Self {
            length: size_of::<Self>() as u32,
            descriptor,
            inherit: FALSE,
        }
    }
}

pub unsafe fn inherits(security: *const Security) -> bool {
    !security.is_null() && unsafe { (*security).inherit } != FALSE
}

/// The permissions for what is created, or zero.
pub unsafe fn descriptor(security: *const Security) -> u64 {
    match security.is_null() {
        true => 0,
        false => unsafe { (*security).descriptor },
    }
}

/// Timeout for the kernel. `None` is to wait forever.
pub fn timeout(ms: u32) -> Option<i64> {
    (ms != INFINITE).then_some(-(ms as i64) * UNITS_PER_MS)
}

pub fn timeout_pointer(timeout: &Option<i64>) -> *const i64 {
    timeout.as_ref().map_or(ptr::null(), |t| t)
}

fn wait_result(status: Status) -> u32 {
    if status.is_success() {
        status.0
    } else {
        check(status);
        WAIT_FAILED
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitForSingleObjectEx(object: u64, ms: u32, alertable: Bool) -> u32 {
    let timeout = timeout(ms);
    // SAFETY: the pointer is valid during the call.
    let status =
        unsafe { NtWaitForSingleObject(object, alertable as u8, timeout_pointer(&timeout)) };
    wait_result(status)
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitForSingleObject(object: u64, ms: u32) -> u32 {
    WaitForSingleObjectEx(object, ms, FALSE)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitForMultipleObjectsEx(
    count: u32,
    objects: *const u64,
    all: Bool,
    ms: u32,
    alertable: Bool,
) -> u32 {
    let timeout = timeout(ms);
    wait_result(unsafe {
        NtWaitForMultipleObjects(
            count,
            objects,
            (all == FALSE) as u32,
            alertable as u8,
            timeout_pointer(&timeout),
        )
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitForMultipleObjects(
    count: u32,
    objects: *const u64,
    all: Bool,
    ms: u32,
) -> u32 {
    unsafe { WaitForMultipleObjectsEx(count, objects, all, ms, FALSE) }
}

/// Creates or opens an object that may have a name and records whether it already existed.
pub unsafe fn named(
    name: *const u16,
    inherit: bool,
    create: impl FnOnce(*mut u64, *const ObjectAttributes) -> Status,
) -> u64 {
    let text = unsafe { wide(name) };
    // All programs share the only session there is.
    let is_prefix = |prefix: &str| {
        let mut units = prefix.encode_utf16();
        text.len() >= prefix.len()
            && text[..prefix.len()]
                .iter()
                .all(|&c| units.next() == Some(c))
    };
    let skip = ["Global\\", "Local\\"].into_iter().find(|p| is_prefix(p));
    let text = &text[skip.map_or(0, str::len)..];
    let (root_directory, text) = crate::misc::namespace_of(text).unwrap_or((0, text));
    let string = UnicodeString {
        length: text.len() as u16 * 2,
        maximum_length: text.len() as u16 * 2,
        buffer: text.as_ptr().cast_mut(),
    };
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory,
        object_name: if text.is_empty() {
            ptr::null()
        } else {
            &string
        },
        attributes: if inherit { object::INHERIT } else { 0 },
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    let mut handle = 0;
    let status = create(&mut handle, &attributes);
    if check(status) == FALSE {
        return 0;
    }
    SetLastError(match status {
        Status::OBJECT_NAME_EXISTS => error::ALREADY_EXISTS,
        _ => 0,
    });
    handle
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEventW(
    security: *const Security,
    manual: Bool,
    signaled: Bool,
    name: *const u16,
) -> u64 {
    let kind = (manual == FALSE) as u32;
    unsafe {
        named(name, inherits(security), |handle, attributes| {
            NtCreateEvent(handle, 0, attributes, kind, (signaled != 0) as u8)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEventA(
    security: *const Security,
    manual: Bool,
    signaled: Bool,
    name: *const u8,
) -> u64 {
    unsafe { CreateEventW(security, manual, signaled, pointer(&to_wide(name))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEventExW(
    security: *const Security,
    name: *const u16,
    flags: u32,
    _access: u32,
) -> u64 {
    unsafe { CreateEventW(security, flags as i32 & 1, flags as i32 & 2, name) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetEvent(event: u64) -> Bool {
    // SAFETY: if the handle is not valid, the kernel rejects it.
    check(unsafe { NtSetEvent(event, ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub extern "system" fn ResetEvent(event: u64) -> Bool {
    // SAFETY: same as above.
    check(unsafe { NtResetEvent(event, ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMutexW(
    security: *const Security,
    owned: Bool,
    name: *const u16,
) -> u64 {
    unsafe {
        named(name, inherits(security), |handle, attributes| {
            NtCreateMutant(handle, 0, attributes, (owned != 0) as u8)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMutexA(
    security: *const Security,
    owned: Bool,
    name: *const u8,
) -> u64 {
    unsafe { CreateMutexW(security, owned, pointer(&to_wide(name))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMutexExW(
    security: *const Security,
    name: *const u16,
    flags: u32,
    _access: u32,
) -> u64 {
    unsafe { CreateMutexW(security, flags as i32 & 1, name) }
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseMutex(mutex: u64) -> Bool {
    // SAFETY: same as above.
    check(unsafe { NtReleaseMutant(mutex, ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateSemaphoreW(
    security: *const Security,
    count: i32,
    maximum: i32,
    name: *const u16,
) -> u64 {
    unsafe {
        named(name, inherits(security), |handle, attributes| {
            NtCreateSemaphore(handle, 0, attributes, count, maximum)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateSemaphoreA(
    security: *const Security,
    count: i32,
    maximum: i32,
    name: *const u8,
) -> u64 {
    unsafe { CreateSemaphoreW(security, count, maximum, pointer(&to_wide(name))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateSemaphoreExW(
    security: *const Security,
    count: i32,
    maximum: i32,
    name: *const u16,
    _flags: u32,
    _access: u32,
) -> u64 {
    unsafe { CreateSemaphoreW(security, count, maximum, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseSemaphore(
    semaphore: u64,
    count: i32,
    before: *mut i32,
) -> Bool {
    check(unsafe { NtReleaseSemaphore(semaphore, count, before) })
}

/// `access` is what is wanted to do with it.
pub unsafe fn open(name: *const u16, access: u32, inherit: Bool, kind: u32) -> u64 {
    if unsafe { wide(name) }.is_empty() {
        fail(error::INVALID_PARAMETER);
        return 0;
    }
    unsafe {
        named(name, inherit != 0, |handle, attributes| {
            NtOpenNamedObject(handle, access, attributes, kind)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenEventW(access: u32, inherit: Bool, name: *const u16) -> u64 {
    unsafe { open(name, access, inherit, object::EVENT) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenEventA(access: u32, inherit: Bool, name: *const u8) -> u64 {
    unsafe { OpenEventW(access, inherit, pointer(&to_wide(name))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenMutexW(access: u32, inherit: Bool, name: *const u16) -> u64 {
    unsafe { open(name, access, inherit, object::MUTANT) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenMutexA(access: u32, inherit: Bool, name: *const u8) -> u64 {
    unsafe { OpenMutexW(access, inherit, pointer(&to_wide(name))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenSemaphoreW(access: u32, inherit: Bool, name: *const u16) -> u64 {
    unsafe { open(name, access, inherit, object::SEMAPHORE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeCriticalSection(section: u64) {
    unsafe { RtlInitializeCriticalSection(section) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeCriticalSectionAndSpinCount(
    section: u64,
    spins: u32,
) -> Bool {
    unsafe { RtlInitializeCriticalSectionAndSpinCount(section, spins) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeCriticalSectionEx(
    section: u64,
    spins: u32,
    _flags: u32,
) -> Bool {
    unsafe { RtlInitializeCriticalSectionAndSpinCount(section, spins) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetCriticalSectionSpinCount(section: u64, count: u32) -> u32 {
    unsafe { RtlSetCriticalSectionSpinCount(section, count) }
}

/// Functions that only change name with respect to those of `ntdll`.
macro_rules! forward {
    ($($name:ident($($arg:ident: $kind:ty),*) $(-> $result:ty)? = $native:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: $kind),*) $(-> $result)? {
            unsafe { $native($($arg),*) $(as $result)? }
        }
    )* };
}

forward! {
    TryEnterCriticalSection(section: u64) -> Bool = RtlTryEnterCriticalSection;
    InitializeSRWLock(lock: u64) = RtlInitializeSRWLock;
    AcquireSRWLockExclusive(lock: u64) = RtlAcquireSRWLockExclusive;
    TryAcquireSRWLockExclusive(lock: u64) -> u8 = RtlTryAcquireSRWLockExclusive;
    ReleaseSRWLockExclusive(lock: u64) = RtlReleaseSRWLockExclusive;
    AcquireSRWLockShared(lock: u64) = RtlAcquireSRWLockShared;
    TryAcquireSRWLockShared(lock: u64) -> u8 = RtlTryAcquireSRWLockShared;
    ReleaseSRWLockShared(lock: u64) = RtlReleaseSRWLockShared;
    InitializeConditionVariable(variable: u64) = RtlInitializeConditionVariable;
    WakeConditionVariable(variable: u64) = RtlWakeConditionVariable;
    WakeAllConditionVariable(variable: u64) = RtlWakeAllConditionVariable;
    WakeByAddressSingle(address: u64) = RtlWakeAddressSingle;
    WakeByAddressAll(address: u64) = RtlWakeAddressAll;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnterCriticalSection(section: u64) {
    unsafe { RtlEnterCriticalSection(section) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LeaveCriticalSection(section: u64) {
    unsafe { RtlLeaveCriticalSection(section) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteCriticalSection(section: u64) {
    unsafe { RtlDeleteCriticalSection(section) };
}

/// An expired timeout is a success for `ntdll`, but an error for Win32.
fn timed(status: Status) -> Bool {
    if status == Status::TIMEOUT {
        return fail(error::TIMEOUT);
    }
    check(status)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SleepConditionVariableCS(
    variable: u64,
    section: u64,
    ms: u32,
) -> Bool {
    let timeout = timeout(ms);
    timed(unsafe { RtlSleepConditionVariableCS(variable, section, timeout_pointer(&timeout)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SleepConditionVariableSRW(
    variable: u64,
    lock: u64,
    ms: u32,
    flags: u32,
) -> Bool {
    let timeout = timeout(ms);
    let timeout = timeout_pointer(&timeout);
    timed(unsafe { RtlSleepConditionVariableSRW(variable, lock, timeout, flags) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitOnAddress(
    address: u64,
    undesired: u64,
    size: usize,
    ms: u32,
) -> Bool {
    let timeout = timeout(ms);
    timed(unsafe { RtlWaitOnAddress(address, undesired, size, timeout_pointer(&timeout)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitOnceInitialize(once: *mut u64) {
    unsafe { *once = 0 };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitOnceExecuteOnce(
    once: u64,
    function: u64,
    parameter: u64,
    context: u64,
) -> Bool {
    unsafe { RtlRunOnceExecuteOnce(once, function, parameter, context) }.is_success() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitOnceBeginInitialize(
    once: u64,
    flags: u32,
    pending: *mut Bool,
    context: u64,
) -> Bool {
    let status = unsafe { RtlRunOnceBeginInitialize(once, flags, context) };
    unsafe { *pending = (status == Status::PENDING) as Bool };
    check(status)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitOnceComplete(once: u64, flags: u32, context: u64) -> Bool {
    check(unsafe { RtlRunOnceComplete(once, flags, context) })
}

// --- Temporizadores ---

/// There is no more precision than the usual one, even if requested.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWaitableTimerExW(
    security: *const Security,
    name: *const u16,
    flags: u32,
    access: u32,
) -> u64 {
    const MANUAL: u32 = 1;
    let kind = (flags & MANUAL == 0) as u32;
    unsafe {
        named(name, inherits(security), |handle, attributes| {
            NtCreateTimer(handle, access, attributes, kind)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWaitableTimerW(
    security: *const Security,
    manual: Bool,
    name: *const u16,
) -> u64 {
    unsafe { CreateWaitableTimerExW(security, name, (manual != FALSE) as u32, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWaitableTimerA(
    security: *const Security,
    manual: Bool,
    name: *const u8,
) -> u64 {
    unsafe { CreateWaitableTimerW(security, manual, pointer(&to_wide(name))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenWaitableTimerW(
    access: u32,
    inherit: Bool,
    name: *const u16,
) -> u64 {
    unsafe { open(name, access, inherit, object::TIMER) }
}

/// The time is like that of `FILETIME` or, if negative, the time remaining. If a function is given,
/// this thread calls it when it waits alertably, as with `SleepEx`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWaitableTimer(
    timer: u64,
    due: *const i64,
    period: i32,
    routine: u64,
    argument: u64,
    resume: Bool,
) -> Bool {
    unsafe {
        let before = ptr::null_mut();
        let status = NtSetTimer(timer, due, 0, 0, resume as u8, period, before);
        if check(status) == FALSE {
            return FALSE;
        }
        crate::pool::call_at(timer, due, period as u32, routine, argument)
    }
}

/// The delay that is tolerated is not used for anything.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWaitableTimerEx(
    timer: u64,
    due: *const i64,
    period: i32,
    routine: u64,
    argument: u64,
    _reason: u64,
    _delay: u32,
) -> Bool {
    unsafe { SetWaitableTimer(timer, due, period, routine, argument, FALSE) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelWaitableTimer(timer: u64) -> Bool {
    crate::pool::closed(timer);
    // SAFETY: if the handle is not valid, the kernel rejects it.
    check(unsafe { NtCancelTimer(timer, ptr::null_mut()) })
}

/// `SLIST_HEADER`: a stack of linked items.
#[repr(C, align(16))]
pub struct ListHeader {
    pub lock: u64,
    pub first: *mut *mut u8,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSListHead(list: *mut ListHeader) {
    unsafe {
        list.write(ListHeader {
            lock: 0,
            first: ptr::null_mut(),
        })
    };
}

unsafe fn change_list(
    list: *mut ListHeader,
    change: impl FnOnce(*mut *mut u8) -> *mut *mut u8,
) -> *mut *mut u8 {
    unsafe {
        let lock = &raw mut (*list).lock as u64;
        RtlAcquireSRWLockExclusive(lock);
        let before = (*list).first;
        (*list).first = change(before);
        RtlReleaseSRWLockExclusive(lock);
        before
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InterlockedPushEntrySList(
    list: *mut ListHeader,
    entry: *mut *mut u8,
) -> *mut *mut u8 {
    unsafe {
        change_list(list, |first| {
            *entry = first.cast();
            entry
        })
    }
}

/// Several already linked, from the first to the last.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InterlockedPushListSListEx(
    list: *mut ListHeader,
    first_entry: *mut *mut u8,
    last_entry: *mut *mut u8,
    _count: u32,
) -> *mut *mut u8 {
    unsafe {
        change_list(list, |first| {
            *last_entry = first.cast();
            first_entry
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InterlockedPopEntrySList(list: *mut ListHeader) -> *mut *mut u8 {
    unsafe {
        change_list(list, |first| {
            if first.is_null() {
                first
            } else {
                (*first).cast()
            }
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InterlockedFlushSList(list: *mut ListHeader) -> *mut *mut u8 {
    unsafe { change_list(list, |_| ptr::null_mut()) }
}
