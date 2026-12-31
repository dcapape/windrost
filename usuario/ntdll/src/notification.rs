//! Notices of changes (WNF): names with data that a program writes and others are told about.
//! Microsoft does not describe them: see `comun::notification`.
//!
//! The kernel has a subscription for each name that a program follows, and here it is shared out
//! between all those who have asked for it.

use crate::sync::Lock;
use crate::syscalls::notify;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::notification::{
    ANY_STAMP, DATA_CHANGED, Data, Delivery, Guid, LARGEST, Name, New, operation, scope,
};
use comun::nt::Status;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

type Callback = unsafe extern "system" fn(
    name: u64,
    stamp: u32,
    type_id: *const Guid,
    context: u64,
    data: *const u8,
    size: u32,
) -> Status;

/// There is only one of each scope, except for the processes: another one cannot be chosen.
unsafe fn check_scope(name: *const u64, explicit: *const u8) -> Result<(), Status> {
    if explicit.is_null() || name.is_null() {
        return Ok(());
    }
    // SAFETY: the caller guarantees the name.
    match Name::read(unsafe { name.read_unaligned() }).map(|name| name.scope) {
        Some(scope::SESSION | scope::USER | scope::PROCESS) => Err(Status::NOT_SUPPORTED),
        _ => Ok(()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateWnfStateName(
    target: *mut u64,
    lifetime: u32,
    scope: u32,
    is_kept: u8,
    type_id: *const Guid,
    largest: u32,
    descriptor: u64,
) -> Status {
    let new = New {
        lifetime,
        scope,
        largest,
        is_kept: (is_kept != 0).into(),
        type_id: type_id as u64,
        descriptor,
    };
    unsafe {
        notify(
            operation::CREATE,
            target as u64,
            &raw const new as u64,
            0,
            0,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDeleteWnfStateName(name: *const u64) -> Status {
    unsafe { notify(operation::DELETE, name as u64, 0, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtUpdateWnfStateData(
    name: *const u64,
    data: *const u8,
    size: u32,
    type_id: *const Guid,
    explicit: *const u8,
    expected: u32,
    is_checked: u32,
) -> Status {
    if let Err(status) = unsafe { check_scope(name, explicit) } {
        return status;
    }
    let expected = match is_checked {
        0 => ANY_STAMP,
        _ => expected.into(),
    };
    let data = Data {
        at: data as u64,
        size,
        type_id: type_id as u64,
        ..Data::default()
    };
    let data = &raw const data as u64;
    unsafe { notify(operation::UPDATE, name as u64, data, expected, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDeleteWnfStateData(
    name: *const u64,
    explicit: *const u8,
) -> Status {
    match unsafe { check_scope(name, explicit) } {
        Ok(()) => unsafe { notify(operation::DELETE_DATA, name as u64, 0, 0, 0) },
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryWnfStateData(
    name: *const u64,
    type_id: *const Guid,
    explicit: *const u8,
    stamp: *mut u32,
    buffer: *mut u8,
    size: *mut u32,
) -> Status {
    if let Err(status) = unsafe { check_scope(name, explicit) } {
        return status;
    }
    if size.is_null() {
        return Status::ACCESS_VIOLATION;
    }
    let data = Data {
        at: buffer as u64,
        // SAFETY: the caller guarantees it.
        size: unsafe { *size },
        type_id: type_id as u64,
        ..Data::default()
    };
    let data = &raw const data as u64;
    unsafe {
        notify(
            operation::QUERY,
            name as u64,
            data,
            stamp as u64,
            size as u64,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryWnfStateNameInformation(
    name: *const u64,
    class: u32,
    explicit: *const u8,
    buffer: *mut u32,
    size: u32,
) -> Status {
    if size != 4 {
        return Status::INFO_LENGTH_MISMATCH;
    }
    match unsafe { check_scope(name, explicit) } {
        Ok(()) => unsafe { notify(operation::ASK, name as u64, class.into(), buffer as u64, 0) },
        Err(status) => status,
    }
}

/// Only what is known of the mask is here: the changes of the data.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSubscribeWnfStateChange(
    name: *const u64,
    seen: u32,
    mask: u32,
    id: *mut u64,
) -> Status {
    if mask & DATA_CHANGED == 0 {
        return Status::NOT_SUPPORTED;
    }
    unsafe { notify(operation::SUBSCRIBE, name as u64, seen.into(), id as u64, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtUnsubscribeWnfStateChange(name: *const u64) -> Status {
    unsafe { notify(operation::UNSUBSCRIBE, name as u64, 0, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtGetCompleteWnfStateSubscription(
    _old_name: *const u64,
    old_id: *const u64,
    _old_mask: u32,
    old_status: u32,
    target: *mut Delivery,
    size: u32,
) -> Status {
    let done = match old_id.is_null() {
        true => 0,
        // SAFETY: the caller guarantees it.
        false => unsafe { *old_id },
    };
    unsafe {
        notify(
            operation::NEXT,
            done,
            old_status.into(),
            target as u64,
            size.into(),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetWnfProcessNotificationEvent(event: u64) -> Status {
    unsafe { notify(operation::SET_EVENT, event, 0, 0, 0) }
}

// --- What is on top ---

/// What `RtlSubscribeWnfStateChangeNotification` gives.
pub struct Subscription {
    name: u64,
    type_id: Option<Guid>,
    callback: Callback,
    context: u64,
    /// The last stamp that it has been told.
    seen: AtomicU32,
    is_gone: AtomicBool,
}

struct Following {
    all: Vec<Arc<Subscription>>,
    is_waiting: bool,
}

static FOLLOWING: Lock<Following> = Lock::new(Following {
    all: Vec::new(),
    is_waiting: false,
});

/// Leaves someone of the thread pool waiting for the notices of this program.
fn start_waiting() -> Result<(), Status> {
    /// `SynchronizationEvent`: it turns itself off when it is dealt with.
    const SYNCHRONIZATION: u32 = 1;
    const EVERYTHING: u32 = 0x1F_0003;
    const FOREVER: u32 = u32::MAX;
    let (mut event, mut wait) = (0, 0_u64);
    // SAFETY: both places are of this function, and the event lasts as long as the program.
    unsafe {
        crate::syscalls::NtCreateEvent(&mut event, EVERYTHING, null(), SYNCHRONIZATION, 0).ok()?;
        let target = &raw mut wait as u64;
        let deliver = deliver as *const () as u64;
        let status = crate::pool::RtlRegisterWait(target, event, deliver, 0, FOREVER, 0);
        status.ok()?;
        NtSetWnfProcessNotificationEvent(event).ok()?;
    }
    Ok(())
}

/// Gives everybody what there is for them.
unsafe extern "system" fn deliver(_context: u64, _has_expired: u8) {
    const ROOM: usize = size_of::<Delivery>() + LARGEST as usize;
    let mut room = alloc::vec![0_u64; ROOM.div_ceil(8)];
    let target = room.as_mut_ptr().cast::<Delivery>();
    let (mut done, mut result) = (0, Status::SUCCESS);
    loop {
        // SAFETY: there is room for the largest one.
        let status = unsafe {
            NtGetCompleteWnfStateSubscription(null(), &done, 0, result.0, target, ROOM as u32)
        };
        if status != Status::SUCCESS {
            if result == Status::RETRY {
                // It will be tried again, but without taking all the time of the processor.
                const A_WHILE: i64 = -50 * 10_000;
                unsafe { crate::syscalls::NtDelayExecution(0, &A_WHILE) };
                result = Status::SUCCESS;
                done = 0;
                continue;
            }
            return;
        }
        // SAFETY: the kernel has just written it, and its data goes after it.
        let (delivery, data) = unsafe {
            let delivery = target.read();
            (delivery, target.cast::<u8>().add(delivery.data_at as usize))
        };
        done = delivery.subscription;
        result = tell(&delivery, data);
    }
}

fn tell(delivery: &Delivery, data: *const u8) -> Status {
    let own: Vec<_> = {
        let following = FOLLOWING.lock();
        let own = following.all.iter();
        own.filter(|one| one.name == delivery.name)
            .cloned()
            .collect()
    };
    let mut result = Status::SUCCESS;
    for one in own {
        let is_old = one.seen.load(SeqCst) >= delivery.stamp;
        if is_old || one.is_gone.load(SeqCst) {
            continue;
        }
        let type_id = one.type_id.as_ref().map_or(null(), |id| &raw const *id);
        // SAFETY: whoever subscribed guarantees the function until it takes it off.
        let status = unsafe {
            (one.callback)(
                delivery.name,
                delivery.stamp,
                type_id,
                one.context,
                data,
                delivery.size,
            )
        };
        match status {
            Status::RETRY => result = status,
            _ => one.seen.store(delivery.stamp, SeqCst),
        }
    }
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSubscribeWnfStateChangeNotification(
    target: *mut *const Subscription,
    name: u64,
    seen: u32,
    callback: Option<Callback>,
    context: u64,
    type_id: *const Guid,
    _group: u32,
    _flags: u32,
) -> Status {
    let Some(callback) = callback.filter(|_| !target.is_null()) else {
        return Status::INVALID_PARAMETER;
    };
    let new = Arc::new(Subscription {
        name,
        // SAFETY: the caller guarantees it if there is one.
        type_id: unsafe { type_id.as_ref() }.copied(),
        callback,
        context,
        seen: AtomicU32::new(seen),
        is_gone: AtomicBool::new(false),
    });
    // It may be called before this ends.
    unsafe { *target = Arc::as_ptr(&new) };
    let is_first = {
        let mut following = FOLLOWING.lock();
        following.all.push(new.clone());
        !core::mem::replace(&mut following.is_waiting, true)
    };
    let follow = || {
        if is_first {
            start_waiting().inspect_err(|_| FOLLOWING.lock().is_waiting = false)?;
        }
        unsafe { NtSubscribeWnfStateChange(&name, seen, DATA_CHANGED, null_mut()) }.ok()?;
        Ok(())
    };
    match follow() {
        Ok(()) => Status::SUCCESS,
        Err(status) => {
            let mut following = FOLLOWING.lock();
            following.all.retain(|one| !Arc::ptr_eq(one, &new));
            drop(following);
            unsafe { *target = null() };
            status
        }
    }
}

/// It is not called again after this, but it may still be running.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnsubscribeWnfStateChangeNotification(
    subscription: *const Subscription,
) -> Status {
    let mut following = FOLLOWING.lock();
    let mut own = following.all.iter();
    let Some(at) = own.position(|one| Arc::as_ptr(one) == subscription) else {
        return Status::INVALID_PARAMETER;
    };
    let own = following.all.remove(at);
    own.is_gone.store(true, SeqCst);
    if !following.all.iter().any(|one| one.name == own.name) {
        // With the lock, so that nobody subscribes in between.
        unsafe { NtUnsubscribeWnfStateChange(&own.name) };
    }
    Status::SUCCESS
}

/// Gives the data of a name to a function, right now.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryWnfStateData(
    stamp: *mut u32,
    name: u64,
    callback: Option<Callback>,
    context: u64,
    type_id: *const Guid,
) -> Status {
    let Some(callback) = callback.filter(|_| !stamp.is_null()) else {
        return Status::INVALID_PARAMETER;
    };
    let mut data = alloc::vec![0_u8; LARGEST as usize];
    let mut size = LARGEST;
    let (target, room) = (data.as_mut_ptr(), &raw mut size);
    let status = unsafe { NtQueryWnfStateData(&name, type_id, null(), stamp, target, room) };
    match status {
        Status::SUCCESS => unsafe { callback(name, *stamp, type_id, context, data.as_ptr(), size) },
        status => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPublishWnfStateData(
    name: u64,
    type_id: *const Guid,
    data: *const u8,
    size: u32,
    explicit: *const u8,
) -> Status {
    unsafe { NtUpdateWnfStateData(&name, data, size, type_id, explicit, 0, 0) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlEqualWnfChangeStamps(one: u32, other: u32) -> u8 {
    (one == other).into()
}
