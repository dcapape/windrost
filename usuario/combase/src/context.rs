//! El contexto en el que se usa un objeto: el hilo que ha iniciado COM para él solo, o
//! el grupo de los que lo comparten. Sirve para volver a él más tarde.

use crate::object::{Object, Table, interface, query, release};
use crate::{ALONE, CO_E_NOTINITIALIZED, E_INVALIDARG, apartment, state};
use alloc::vec::Vec;
use comun::user::Lock;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

/// `IContextCallback`.
const CALLBACK: u128 = interface(0x1DA);

struct Context {
    /// El hilo del que es, o cero si es de los que comparten COM.
    thread: u32,
}

type Shared = Object<Context>;
type Function = unsafe extern "system" fn(u64) -> i32;

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { query(this, id, target, &[CALLBACK]) }
}

fn current() -> Context {
    let alone = state() & ALONE != 0;
    Context {
        // SAFETY: no tiene requisitos.
        thread: if alone {
            unsafe { GetCurrentThreadId() }
        } else {
            0
        },
    }
}

/// Llama a `function` en este contexto. Desde otro habría que mandar la llamada de un hilo
/// a otro, y eso todavía no se sabe hacer.
unsafe extern "system" fn call(
    this: u64,
    function: Function,
    data: u64,
    _interface: u64,
    _method: i32,
    _object: u64,
) -> i32 {
    const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
    // SAFETY: es un objeto de aquí, y la función es del programa.
    unsafe {
        if Shared::at(this).data.thread != current().thread {
            return E_NOTIMPL;
        }
        function(data)
    }
}

static TABLE: Table<4> = Table([
    query_interface as *const (),
    Shared::add_reference as *const (),
    Shared::release as *const (),
    call as *const (),
]);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetObjectContext(id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        if state() == 0 && !apartment::is_shared() {
            return CO_E_NOTINITIALIZED;
        }
        let context = Shared::create(&TABLE, current());
        let result = query(context, id, target, &[CALLBACK]);
        release(context);
        result
    }
}

/// El contexto de ahora como un número: sirve para saber si sigue siendo el mismo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetContextToken(target: *mut u64) -> i32 {
    /// Los contextos dados, que duran siempre, con su hilo.
    static KNOWN: Lock<Vec<(u32, u64)>> = Lock::new(Vec::new());
    if target.is_null() {
        return E_INVALIDARG;
    }
    if state() == 0 && !apartment::is_shared() {
        // SAFETY: lo garantiza quien llama.
        unsafe { *target = 0 };
        return CO_E_NOTINITIALIZED;
    }
    let thread = current().thread;
    let mut known = KNOWN.lock();
    let found = known.iter().find(|one| one.0 == thread).map(|one| one.1);
    let context = found.unwrap_or_else(|| {
        let new = Shared::create(&TABLE, Context { thread });
        known.push((thread, new));
        new
    });
    // SAFETY: igual que arriba.
    unsafe { *target = context };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetDefaultContext(
    _kind: i32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { CoGetObjectContext(id, target) }
}
