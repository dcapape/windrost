//! Lo que un programa apunta en cada hilo: quién quiere enterarse de que se inicia o se
//! acaba COM (`IInitializeSpy`) y quién atiende las llamadas mientras espera
//! (`IMessageFilter`). También las cuentas de un servidor de objetos.

use crate::object::{add_reference, interface, method, release};
use crate::{ALONE, E_INVALIDARG, S_OK, state};
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetSystemTimeAsFileTime(time: *mut u64);
}

fn this_thread() -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { GetCurrentThreadId() }
}

// --- `IInitializeSpy` ---

/// El número con el que se quita, que lleva el hilo en la mitad alta, y el objeto.
static SPIES: Lock<Vec<(u64, u64)>> = Lock::new(Vec::new());
/// Para no mirar la lista cada vez: lo normal es que esté vacía.
static COUNT: AtomicU32 = AtomicU32::new(0);

/// Los de este hilo, del último al primero, con una referencia mientras se usan.
fn spies() -> Vec<u64> {
    if COUNT.load(Relaxed) == 0 {
        return Vec::new();
    }
    let thread = this_thread() as u64;
    let spies = SPIES.lock();
    let own = spies.iter().rev().filter(|spy| spy.0 >> 32 == thread);
    let own: Vec<u64> = own.map(|spy| spy.1).collect();
    for spy in &own {
        // SAFETY: siguen apuntados, así que viven.
        unsafe { add_reference(*spy) };
    }
    own
}

type Start = unsafe extern "system" fn(u64, u32, u32) -> i32;
type Started = unsafe extern "system" fn(u64, i32, u32, u32) -> i32;
type End = unsafe extern "system" fn(u64, u32) -> i32;

/// Cuántas veces ha iniciado COM este hilo.
fn times() -> u32 {
    (state() / crate::ONCE) as u32
}

/// Inicia COM, avisando antes y después. Pueden cambiar la respuesta.
pub fn start(mode: u32, start: impl FnOnce() -> i32) -> i32 {
    let spies = spies();
    // SAFETY: son objetos del programa, que cumplen esa interfaz.
    unsafe {
        for &spy in &spies {
            method::<Start>(spy, 3)(spy, mode, times());
        }
        let mut result = start();
        for spy in spies {
            result = method::<Started>(spy, 4)(spy, result, mode, times());
            release(spy);
        }
        result
    }
}

pub fn end(end: impl FnOnce()) {
    let spies = spies();
    // SAFETY: igual que arriba.
    unsafe {
        for &spy in &spies {
            method::<End>(spy, 5)(spy, times());
        }
        end();
        for spy in spies {
            method::<End>(spy, 6)(spy, times());
            release(spy);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoRegisterInitializeSpy(spy: u64, cookie: *mut u64) -> i32 {
    const SPY: u32 = 0x34;
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if spy == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    let mut own = 0;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let status = ask(spy, interface(SPY), &mut own);
        if status < 0 {
            return status;
        }
        let number = (this_thread() as u64) << 32 | NEXT.fetch_add(1, Relaxed) as u64;
        SPIES.lock().push((number, own));
        COUNT.fetch_add(1, Relaxed);
        *cookie = number;
    }
    S_OK
}

/// Solo desde el mismo hilo.
#[unsafe(no_mangle)]
pub extern "system" fn CoRevokeInitializeSpy(cookie: u64) -> i32 {
    let mut spies = SPIES.lock();
    let own = |spy: &(u64, u64)| spy.0 == cookie && cookie >> 32 == this_thread() as u64;
    let Some(at) = spies.iter().position(own) else {
        return E_INVALIDARG;
    };
    let (_, spy) = spies.remove(at);
    COUNT.fetch_sub(1, Relaxed);
    // Puede llamar al programa.
    drop(spies);
    // SAFETY: es la referencia que se guardó.
    unsafe { release(spy) };
    S_OK
}

/// `QueryInterface` con el identificador como número.
pub unsafe fn ask(object: u64, id: u128, target: &mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const crate::Guid, *mut u64) -> i32;
    let id = crate::Guid::from(id);
    unsafe { method::<Query>(object, 0)(object, &id, target) }
}

// --- `IMessageFilter` ---

static FILTERS: Lock<Vec<(u32, u64)>> = Lock::new(Vec::new());

/// Se guarda y se devuelve, pero nadie lo llama: no hay llamadas de otros programas.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoRegisterMessageFilter(new: u64, old: *mut u64) -> i32 {
    const CO_E_NOT_SUPPORTED: i32 = 0x8000_4021_u32 as i32;
    if state() & ALONE == 0 {
        return CO_E_NOT_SUPPORTED;
    }
    let thread = this_thread();
    let mut filters = FILTERS.lock();
    let at = filters.iter().position(|filter| filter.0 == thread);
    let before = at.map_or(0, |at| filters.swap_remove(at).1);
    if new != 0 {
        filters.push((thread, new));
    }
    drop(filters);
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if new != 0 {
            add_reference(new);
        }
        match old.is_null() {
            true => release(before),
            false => *old = before,
        }
    }
    S_OK
}

/// Un hilo que acaba. Sus objetos ya no se pueden llamar: solo se olvidan.
pub fn finish() {
    let thread = this_thread();
    if COUNT.load(Relaxed) != 0 {
        SPIES.lock().retain(|spy| {
            let stays = spy.0 >> 32 != thread as u64;
            if !stays {
                COUNT.fetch_sub(1, Relaxed);
            }
            stays
        });
    }
    FILTERS.lock().retain(|filter| filter.0 != thread);
}

// --- Servidores ---

static USES: AtomicU32 = AtomicU32::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn CoAddRefServerProcess() -> u32 {
    USES.fetch_add(1, Relaxed) + 1
}

#[unsafe(no_mangle)]
pub extern "system" fn CoReleaseServerProcess() -> u32 {
    let less = |uses: u32| uses.checked_sub(1);
    let before = USES.try_update(Relaxed, Relaxed, less);
    before.map_or(0, |before| before - 1)
}

/// Las clases se dan siempre en cuanto se ponen.
#[unsafe(no_mangle)]
pub extern "system" fn CoResumeClassObjects() -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoSuspendClassObjects() -> i32 {
    S_OK
}

/// Mantiene vivo un objeto aunque nadie más lo use, o deja de hacerlo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoLockObjectExternal(object: u64, keep: i32, _last: i32) -> i32 {
    if object == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        match keep {
            0 => release(object),
            _ => add_reference(object),
        }
    }
    S_OK
}

/// Ningún otro programa tiene objetos de este.
#[unsafe(no_mangle)]
pub extern "system" fn CoDisconnectObject(_object: u64, _reserved: u32) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoIsHandlerConnected(_object: u64) -> i32 {
    1
}

/// Fuera de una llamada de otro programa no hay a quién imitar.
const RPC_E_CALL_COMPLETE: i32 = 0x8001_0117_u32 as i32;

#[unsafe(no_mangle)]
pub extern "system" fn CoImpersonateClient() -> i32 {
    RPC_E_CALL_COMPLETE
}

#[unsafe(no_mangle)]
pub extern "system" fn CoRevertToSelf() -> i32 {
    RPC_E_CALL_COMPLETE
}

/// Un número distinto en cada programa.
#[unsafe(no_mangle)]
pub extern "system" fn CoGetCurrentProcess() -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { GetCurrentProcessId() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoFileTimeNow(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { GetSystemTimeAsFileTime(target) };
    S_OK
}
