//! More ways for the threads to wait for each other: `RTL_RESOURCE`, barriers and alerts.

use crate::bridge::as_status;
use crate::sync::{
    CriticalSection, Lock, RtlWaitOnAddress, RtlWakeAddressAll, RtlWakeAddressSingle,
};
use crate::syscalls::{
    NtClose, NtOpenThread, NtReleaseMutant, NtReleaseSemaphore, NtSetEvent, NtWaitForSingleObject,
};
use crate::teb;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use comun::nt::{ClientId, ObjectAttributes, Status};
use core::ptr;
use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};

fn thread_id() -> u64 {
    // SAFETY: the environment block is always valid.
    unsafe { (*teb()).thread_id }
}

/// `RTL_RESOURCE`: many can read, or a single one write, and both can take it again.
#[repr(C)]
pub struct Resource {
    section: CriticalSection,
    /// How many times it is taken to read or, in negative, to write.
    active: AtomicI32,
    unused: u32,
    owner: AtomicU64,
    reserved: [u64; 5],
}

const _: () = assert!(size_of::<Resource>() == 0x60);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeResource(resource: *mut Resource) {
    let new = Resource {
        section: CriticalSection::new(),
        active: AtomicI32::new(0),
        unused: 0,
        owner: AtomicU64::new(0),
        reserved: [0; 5],
    };
    unsafe { resource.write(new) };
}

/// For whoever is debugging the program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDumpResource(resource: *const Resource) {
    unsafe {
        let active = (*resource).active.load(Relaxed);
        let owner = (*resource).owner.load(Relaxed);
        let text = alloc::format!(
            "Resource {resource:p}: NumberOfActive {active}, ExclusiveOwnerThread {owner:x}\n\0"
        );
        crate::debug::write(text.as_bytes());
    }
}

/// Nothing outside of it has to be freed.
#[unsafe(no_mangle)]
pub extern "system" fn RtlDeleteResource(_resource: *mut Resource) {}

impl Resource {
    /// Tries until `take` gives the new count for the current one.
    fn acquire(&self, wait: u8, take: impl Fn(i32) -> Option<i32>) -> u8 {
        loop {
            self.section.enter();
            let active = self.active.load(Relaxed);
            let new = take(active);
            if let Some(new) = new {
                self.active.store(new, Relaxed);
                if new < 0 {
                    self.owner.store(thread_id(), Relaxed);
                }
            }
            self.section.leave();
            if new.is_some() || wait == 0 {
                return new.is_some() as u8;
            }
            let (address, seen) = ((&raw const self.active).cast(), (&raw const active).cast());
            // SAFETY: both are valid during the call.
            unsafe { RtlWaitOnAddress(address, seen, size_of::<i32>(), ptr::null()) };
        }
    }

    fn change(&self, new: impl Fn(i32) -> i32) {
        self.section.enter();
        let count = new(self.active.load(Relaxed));
        if count >= 0 {
            self.owner.store(0, Relaxed);
        }
        self.active.store(count, Relaxed);
        self.section.leave();
        // SAFETY: only its address is used.
        unsafe { RtlWakeAddressAll((&raw const self.active).cast()) };
    }

    fn is_mine(&self) -> bool {
        self.owner.load(Relaxed) == thread_id()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAcquireResourceExclusive(
    resource: *const Resource,
    wait: u8,
) -> u8 {
    let resource = unsafe { &*resource };
    resource.acquire(wait, |active| {
        (active == 0 || active < 0 && resource.is_mine()).then_some(active - 1)
    })
}

/// Whoever is writing already has more than that.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAcquireResourceShared(resource: *const Resource, wait: u8) -> u8 {
    let resource = unsafe { &*resource };
    resource.acquire(wait, |active| match active {
        0.. => Some(active + 1),
        _ => resource.is_mine().then_some(active - 1),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReleaseResource(resource: *const Resource) {
    unsafe { &*resource }.change(|active| active - active.signum());
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlConvertExclusiveToShared(resource: *const Resource) {
    unsafe { &*resource }.change(|active| active.abs());
}

/// Others can write in between.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlConvertSharedToExclusive(resource: *const Resource) {
    unsafe {
        RtlReleaseResource(resource);
        RtlAcquireResourceExclusive(resource, 1);
    }
}

same! {
    RtlInitBarrier = "InitializeSynchronizationBarrier"(barrier: u64, count: i32, spins: i32);
    RtlDeleteBarrier = "DeleteSynchronizationBarrier"(barrier: u64);
}

renamed! {
    RtlBarrier = "EnterSynchronizationBarrier"(barrier: u64, flags: u32) -> i32;
}

// --- Alerts ---

/// The threads that are waiting for an alert or have one that they have not yet collected.
static ALERTS: Lock<BTreeMap<u64, Arc<AtomicU32>>> = Lock::new(BTreeMap::new());

/// It must be a thread of this program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlertThreadByThreadId(id: u64) -> Status {
    const QUERY_LIMITED: u32 = 0x800;
    if !ALERTS.lock().contains_key(&id) && id != thread_id() {
        let who = ClientId {
            process: unsafe { (*teb()).process_id },
            thread: id,
        };
        let mut attributes: ObjectAttributes = unsafe { core::mem::zeroed() };
        attributes.length = size_of::<ObjectAttributes>() as u32;
        let mut thread = 0;
        let opened = unsafe { NtOpenThread(&mut thread, QUERY_LIMITED, &attributes, &who) };
        if !opened.is_success() {
            return Status(0xC000_000B); // STATUS_INVALID_CID
        }
        unsafe { NtClose(thread) };
    }
    let alert = {
        let mut alerts = ALERTS.lock();
        let alert = alerts.entry(id).or_default().clone();
        alert.store(1, Relaxed);
        alert
    };
    unsafe { RtlWakeAddressSingle(alert.as_ptr().cast()) };
    Status::SUCCESS
}

/// The address is only so that a debugger can tell what it is waiting for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtWaitForAlertByThreadId(
    _address: u64,
    timeout: *const i64,
) -> Status {
    const ALERTED: Status = Status(0x101);
    const TIMEOUT: Status = Status(0x102);
    let id = thread_id();
    let alert = ALERTS.lock().entry(id).or_default().clone();
    loop {
        let quiet = 0_u32;
        let quiet = (&raw const quiet).cast();
        let address = alert.as_ptr().cast_const().cast();
        let waited = unsafe { RtlWaitOnAddress(address, quiet, size_of::<u32>(), timeout) };
        let mut alerts = ALERTS.lock();
        let is_alerted = alert.load(Relaxed) != 0;
        if is_alerted || waited != Status::SUCCESS {
            alerts.remove(&id);
            return if is_alerted { ALERTED } else { TIMEOUT };
        }
    }
}

/// Sets an event, releases a mutex or adds one to a semaphore, and then waits for something else.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSignalAndWaitForSingleObject(
    signal: u64,
    wait: u64,
    alertable: u8,
    timeout: *const i64,
) -> Status {
    const TYPE_MISMATCH: Status = Status(0xC000_0024);
    let mut status = unsafe { NtSetEvent(signal, ptr::null_mut()) };
    if status == TYPE_MISMATCH {
        status = unsafe { NtReleaseMutant(signal, ptr::null_mut()) };
    }
    if status == TYPE_MISMATCH {
        status = unsafe { NtReleaseSemaphore(signal, 1, ptr::null_mut()) };
    }
    match status.is_success() {
        true => unsafe { NtWaitForSingleObject(wait, alertable, timeout) },
        false => status,
    }
}
