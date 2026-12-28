//! Notifying of network changes. Here there is only one: at startup, when the address arrives. If
//! it is already there, whoever asks to be notified keeps waiting.

use crate::routes::interface;
use crate::{NO_WAIT, TYPE_LOOPBACK, cards, error, set_error};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Endpoint;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use core::{ffi::c_void, ptr};

const FOREVER: u32 = u32::MAX;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, set: i32, name: u64) -> u64;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(*mut c_void) -> u32,
        argument: *mut c_void,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn GetModuleHandleExW(flags: u32, inside: *const c_void, module: *mut u64) -> i32;
    fn SetEvent(event: u64) -> i32;
    fn Sleep(ms: u32);
}

fn is_ready() -> bool {
    cards(NO_WAIT).iter().any(|card| card.kind != TYPE_LOOPBACK)
}

fn wait_until_ready() {
    /// How often it is checked, in units of 100 ns.
    const TURN: i64 = -60 * 10_000_000;
    while !cards(TURN).iter().any(|card| card.kind != TYPE_LOOPBACK) {
        // Without a card it answers without waiting. SAFETY: it has no requirements.
        unsafe { Sleep(1000) };
    }
}

type Work = Box<dyn FnOnce() + Send>;

unsafe extern "system" fn run(argument: *mut c_void) -> u32 {
    // SAFETY: `spawn` left it.
    let work = unsafe { Box::from_raw(argument.cast::<Work>()) };
    work();
    0
}

/// Does it on another thread. The DLL is no longer unloaded: the thread could still be in it.
pub fn spawn(work: Work) -> bool {
    const PIN: u32 = 1;
    const FROM_ADDRESS: u32 = 4;
    let argument = Box::into_raw(Box::new(work));
    // SAFETY: the job belongs to the new thread, if it has been created.
    unsafe {
        let mut module = 0;
        GetModuleHandleExW(PIN | FROM_ADDRESS, run as *const c_void, &mut module);
        let thread = CreateThread(0, 0, run, argument.cast(), 0, ptr::null_mut());
        if thread == 0 {
            drop(Box::from_raw(argument));
            return false;
        }
        CloseHandle(thread);
    }
    true
}

// --- With `OVERLAPPED` ---

/// `OVERLAPPED`.
#[repr(C)]
pub struct Overlapped {
    status: u64,
    size: u64,
    offset: u64,
    event: u64,
}

const PENDING: u64 = 0x103;
const CANCELLED: u64 = 0xC000_0120;

/// Those waiting. Whoever removes them from here is who notifies them.
static WAITING: Lock<Vec<u64>> = Lock::new(Vec::new());

fn finish(overlapped: u64, status: u64) -> bool {
    let mut waiting = WAITING.lock();
    let Some(at) = waiting.iter().position(|&one| one == overlapped) else {
        return false;
    };
    waiting.swap_remove(at);
    drop(waiting);
    // SAFETY: it was in the list, so the program keeps it.
    unsafe {
        let overlapped = overlapped as *mut Overlapped;
        (*overlapped).status = status;
        // The low bit asks for no port to be notified.
        SetEvent((*overlapped).event & !1);
    }
    true
}

unsafe fn notify(handle: *mut u64, overlapped: *mut Overlapped) -> u32 {
    /// The same for everyone: it is only good for passing it to `GetOverlappedResult`.
    static HANDLE: AtomicU64 = AtomicU64::new(0);
    if overlapped.is_null() {
        // Without it, the wait happens right here.
        match is_ready() {
            true => unsafe { Sleep(FOREVER) },
            false => wait_until_ready(),
        }
        return 0;
    }
    if handle.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if HANDLE.load(Relaxed) == 0 {
            let new = CreateEventW(0, 1, 0, 0);
            if HANDLE.compare_exchange(0, new, Relaxed, Relaxed).is_err() {
                CloseHandle(new);
            }
        }
        *handle = HANDLE.load(Relaxed);
        (*overlapped).status = PENDING;
    }
    let overlapped = overlapped as u64;
    WAITING.lock().push(overlapped);
    if !is_ready() {
        spawn(Box::new(move || {
            wait_until_ready();
            finish(overlapped, 0);
        }));
    }
    error::IO_PENDING
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyAddrChange(
    handle: *mut u64,
    overlapped: *mut Overlapped,
) -> u32 {
    unsafe { notify(handle, overlapped) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyRouteChange(
    handle: *mut u64,
    overlapped: *mut Overlapped,
) -> u32 {
    unsafe { notify(handle, overlapped) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelIPChangeNotify(overlapped: u64) -> i32 {
    let found = finish(overlapped, CANCELLED);
    if !found {
        set_error(error::INVALID_PARAMETER);
    }
    found as i32
}

// --- With a function ---

type Callback = unsafe extern "system" fn(u64, *const c_void, u32);

/// What is behind the given `HANDLE`: whether it is still wanted.
struct Wanted(AtomicBool);

unsafe fn call_on_change(
    callback: Option<Callback>,
    context: u64,
    initial: u8,
    handle: *mut u64,
    with_row: bool,
) -> u32 {
    const ADDED: u32 = 1;
    const INITIAL: u32 = 3;
    let Some(callback) = callback.filter(|_| !handle.is_null()) else {
        return error::INVALID_PARAMETER;
    };
    let wanted = Arc::new(Wanted(AtomicBool::new(true)));
    if !is_ready() {
        let wanted = wanted.clone();
        spawn(Box::new(move || {
            wait_until_ready();
            let cards = cards(NO_WAIT);
            let card = cards.iter().find(|card| card.kind != TYPE_LOOPBACK);
            let row = card.map(|card| interface(card, Endpoint::V4));
            if let Some(row) = row.filter(|_| wanted.0.load(Relaxed)) {
                let row = if with_row {
                    (&raw const row).cast()
                } else {
                    ptr::null()
                };
                // SAFETY: the program has not canceled it.
                unsafe { callback(context, row, ADDED) };
            }
        }));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *handle = Arc::into_raw(wanted) as u64;
        if initial != 0 {
            callback(context, ptr::null(), INITIAL);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyIpInterfaceChange(
    _family: u16,
    callback: Option<Callback>,
    context: u64,
    initial: u8,
    handle: *mut u64,
) -> u32 {
    unsafe { call_on_change(callback, context, initial, handle, true) }
}

/// The row is of another kind, and not giving it only says that everything should be looked at
/// again.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyRouteChange2(
    _family: u16,
    callback: Option<Callback>,
    context: u64,
    initial: u8,
    handle: *mut u64,
) -> u32 {
    unsafe { call_on_change(callback, context, initial, handle, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyUnicastIpAddressChange(
    _family: u16,
    callback: Option<Callback>,
    context: u64,
    initial: u8,
    handle: *mut u64,
) -> u32 {
    unsafe { call_on_change(callback, context, initial, handle, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CancelMibChangeNotify2(handle: *const c_void) -> u32 {
    if handle.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: it comes from `call_on_change`, and is not used any more.
    let wanted = unsafe { Arc::from_raw(handle.cast::<Wanted>()) };
    wanted.0.store(false, Relaxed);
    0
}
