//! La cola de letras por bajar de Internet (`IDWriteFontDownloadQueue`). Se apuntan solas
//! las que hacen falta y no están, y se bajan cuando lo pide el programa.

use crate::draw::ask;
use crate::object::{Object, Table, method, query};
use crate::{BAD_FILE, E_FAIL, E_INVALIDARG, Reference, S_OK, files, remote};
use alloc::vec::Vec;
use comun::user::Lock;
use core::mem;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

const QUEUE: u128 = 0xB71E6052_5AEA_4FA3_832E_F60D431F7E91;
const LISTENER: u128 = 0xB06FE5B9_43EC_4393_881B_DBE4DC72FDA7;

/// Quienes quieren saber cuándo acaba una descarga, con el número que se les dio.
struct Listeners {
    last: u32,
    all: Vec<(u32, Reference)>,
}

static LISTENERS: Lock<Listeners> = Lock::new(Listeners {
    last: 0,
    all: Vec::new(),
});

/// Las que hay que bajar: quién las baja y cuál es.
static WAITING: Lock<Vec<(Reference, Vec<u8>)>> = Lock::new(Vec::new());
/// Cuántas veces ha acabado, para que el programa sepa si tiene que volver a mirar.
static GENERATIONS: AtomicU64 = AtomicU64::new(0);
static IS_CANCELLED: AtomicBool = AtomicBool::new(false);

type Queue = Object<()>;

static TABLE: Table<9> = Table([
    query_queue as *const (),
    Queue::add_reference as *const (),
    Queue::release as *const (),
    add as *const (),
    remove as *const (),
    is_empty as *const (),
    begin as *const (),
    cancel as *const (),
    generations as *const (),
]);

/// Siempre la misma.
pub unsafe extern "system" fn create(_: u64, target: *mut u64) -> i32 {
    static ONLY: Lock<u64> = Lock::new(0);
    let mut only = ONLY.lock();
    if *only == 0 {
        *only = Queue::create(&TABLE, ());
    }
    // SAFETY: la primera referencia no se suelta nunca.
    unsafe { *target = mem::ManuallyDrop::new(Reference::new(*only)).0 };
    S_OK
}

/// Apunta una letra para la próxima descarga.
pub fn want(loader: &Reference, key: &[u8]) {
    let mut waiting = WAITING.lock();
    let mut known = waiting.iter();
    if !known.any(|(own, other)| **own == **loader && other == key) {
        waiting.push((loader.clone(), key.to_vec()));
    }
}

unsafe extern "system" fn query_queue(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[QUEUE]) }
}

unsafe extern "system" fn add(_: u64, listener: u64, token: *mut u32) -> i32 {
    if listener == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let mut listeners = LISTENERS.lock();
        listeners.last += 1;
        let number = listeners.last;
        listeners.all.push((number, Reference::new(listener)));
        *token = number;
    }
    S_OK
}

unsafe extern "system" fn remove(_: u64, token: u32) -> i32 {
    let mut listeners = LISTENERS.lock();
    let found = listeners.all.iter().position(|(own, _)| *own == token);
    let Some(at) = found else {
        return E_INVALIDARG;
    };
    let gone = listeners.all.swap_remove(at);
    // Al soltarlo puede volver a llamar aquí.
    drop(listeners);
    drop(gone);
    S_OK
}

extern "system" fn is_empty(_: u64) -> i32 {
    WAITING.lock().is_empty() as i32
}

/// Las baja en otro hilo y avisa al acabar, aunque no hubiera ninguna.
unsafe extern "system" fn begin(this: u64, context: u64) -> i32 {
    // SAFETY: quien llama da un objeto o un nulo.
    let context = unsafe { Reference::new(context) };
    let waiting = mem::take(&mut *WAITING.lock());
    IS_CANCELLED.store(false, SeqCst);
    let is_begun = remote::run(move || {
        /// `DWRITE_E_DOWNLOADCANCELLED`.
        const CANCELLED: i32 = 0x8898_500E_u32 as i32;
        let mut status = S_OK;
        for (loader, key) in waiting {
            status = match IS_CANCELLED.load(SeqCst) {
                true => CANCELLED,
                false => one(&loader, &key),
            };
        }
        GENERATIONS.fetch_add(1, SeqCst);
        tell(this, &context, status);
    });
    if is_begun { S_OK } else { E_FAIL }
}

fn one(loader: &Reference, key: &[u8]) -> i32 {
    // SAFETY: la referencia está viva mientras esté en la cola.
    let status = unsafe { remote::bring(**loader, key) };
    if status < 0 {
        return status;
    }
    let reference = Reference(files::reference(loader.clone(), key.to_vec()));
    // SAFETY: se acaba de crear.
    match unsafe { files::file_of(*reference) } {
        Ok(file) if ttf_parser::Face::parse(file.data, 0).is_err() => BAD_FILE,
        Ok(_) => S_OK,
        Err(status) => status,
    }
}

/// Avisa a todos, y también a lo que ha dado el programa si sabe recibir avisos.
fn tell(queue: u64, context: &Reference, status: i32) {
    type Completed = unsafe extern "system" fn(u64, u64, u64, i32);
    let listeners = LISTENERS.lock();
    let mut all: Vec<_> = listeners.all.iter().map(|(_, own)| own.clone()).collect();
    // Se avisa con el cerrojo suelto, porque pueden volver a llamar aquí.
    drop(listeners);
    // SAFETY: las referencias están vivas, y la cola no se suelta nunca.
    unsafe {
        if **context != 0 {
            all.extend(ask(**context, LISTENER));
        }
        for listener in all {
            method::<Completed>(*listener, 3)(*listener, queue, **context, status);
        }
    }
}

extern "system" fn cancel(_: u64) -> i32 {
    IS_CANCELLED.store(true, SeqCst);
    S_OK
}

extern "system" fn generations(_: u64) -> u64 {
    GENERATIONS.load(SeqCst)
}
