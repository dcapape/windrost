//! Avisar de los cambios de la red. Aquí solo hay uno: al arrancar, cuando llega la
//! dirección. Si ya la hay, quien pide que le avisen se queda esperando.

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
    /// Cada cuánto se mira, en unidades de 100 ns.
    const TURN: i64 = -60 * 10_000_000;
    while !cards(TURN).iter().any(|card| card.kind != TYPE_LOOPBACK) {
        // Sin tarjeta contesta sin esperar.
        // SAFETY: no tiene requisitos.
        unsafe { Sleep(1000) };
    }
}

type Work = Box<dyn FnOnce() + Send>;

unsafe extern "system" fn run(argument: *mut c_void) -> u32 {
    // SAFETY: lo ha dejado `spawn`.
    let work = unsafe { Box::from_raw(argument.cast::<Work>()) };
    work();
    0
}

/// Lo hace en otro hilo. La DLL ya no se descarga: el hilo podría seguir en ella.
pub fn spawn(work: Work) -> bool {
    const PIN: u32 = 1;
    const FROM_ADDRESS: u32 = 4;
    let argument = Box::into_raw(Box::new(work));
    // SAFETY: el trabajo es del hilo nuevo, si se ha creado.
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

// --- Con `OVERLAPPED` ---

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

/// Los que esperan. Quien los quita de aquí es quien les avisa.
static WAITING: Lock<Vec<u64>> = Lock::new(Vec::new());

fn finish(overlapped: u64, status: u64) -> bool {
    let mut waiting = WAITING.lock();
    let Some(at) = waiting.iter().position(|&one| one == overlapped) else {
        return false;
    };
    waiting.swap_remove(at);
    drop(waiting);
    // SAFETY: estaba en la lista, así que el programa lo conserva.
    unsafe {
        let overlapped = overlapped as *mut Overlapped;
        (*overlapped).status = status;
        // El bit de abajo pide que no se avise a ningún puerto.
        SetEvent((*overlapped).event & !1);
    }
    true
}

unsafe fn notify(handle: *mut u64, overlapped: *mut Overlapped) -> u32 {
    /// El mismo para todos: solo sirve para pasarlo a `GetOverlappedResult`.
    static HANDLE: AtomicU64 = AtomicU64::new(0);
    if overlapped.is_null() {
        // Sin él se espera aquí mismo.
        match is_ready() {
            true => unsafe { Sleep(FOREVER) },
            false => wait_until_ready(),
        }
        return 0;
    }
    if handle.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: lo garantiza quien llama.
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

// --- Con una función ---

type Callback = unsafe extern "system" fn(u64, *const c_void, u32);

/// Lo que hay detrás del `HANDLE` que se da: si sigue queriéndolo.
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
                // SAFETY: el programa no lo ha cancelado.
                unsafe { callback(context, row, ADDED) };
            }
        }));
    }
    // SAFETY: lo garantiza quien llama.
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

/// La fila es de otra clase, y no darla solo dice que se mire todo otra vez.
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
    // SAFETY: es de `call_on_change`, y no se usa más.
    let wanted = unsafe { Arc::from_raw(handle.cast::<Wanted>()) };
    wanted.0.store(false, Relaxed);
    0
}
