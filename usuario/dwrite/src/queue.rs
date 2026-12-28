//! The queue of fonts to be downloaded from the Internet (`IDWriteFontDownloadQueue`). The ones
//! that are needed and missing are added on their own, and they are downloaded when the program
//! asks.

use crate::draw::ask;
use crate::object::{Object, Table, method, query};
use crate::{BAD_FILE, E_FAIL, E_INVALIDARG, Reference, S_OK, files, remote};
use alloc::vec::Vec;
use comun::user::Lock;
use core::mem;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

const QUEUE: u128 = 0xB71E6052_5AEA_4FA3_832E_F60D431F7E91;
const LISTENER: u128 = 0xB06FE5B9_43EC_4393_881B_DBE4DC72FDA7;

/// Those who want to know when a download finishes, with the number they were given.
struct Listeners {
    last: u32,
    all: Vec<(u32, Reference)>,
}

static LISTENERS: Lock<Listeners> = Lock::new(Listeners {
    last: 0,
    all: Vec::new(),
});

/// The ones to download: who downloads them and which one it is.
static WAITING: Lock<Vec<(Reference, Vec<u8>)>> = Lock::new(Vec::new());
/// How many times it has finished, so the program knows whether it has to look again.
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

/// Always the same one.
pub unsafe extern "system" fn create(_: u64, target: *mut u64) -> i32 {
    static ONLY: Lock<u64> = Lock::new(0);
    let mut only = ONLY.lock();
    if *only == 0 {
        *only = Queue::create(&TABLE, ());
    }
    // SAFETY: the first reference is never released.
    unsafe { *target = mem::ManuallyDrop::new(Reference::new(*only)).0 };
    S_OK
}

/// Adds a font to the next download.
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
    // Releasing it may call back in here.
    drop(listeners);
    drop(gone);
    S_OK
}

extern "system" fn is_empty(_: u64) -> i32 {
    WAITING.lock().is_empty() as i32
}

/// Downloads them in another thread and notifies when done, even if there were none.
unsafe extern "system" fn begin(this: u64, context: u64) -> i32 {
    // SAFETY: the caller gives an object or a null.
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
    // SAFETY: the reference is alive while it is in the queue.
    let status = unsafe { remote::bring(**loader, key) };
    if status < 0 {
        return status;
    }
    let reference = Reference(files::reference(loader.clone(), key.to_vec()));
    // SAFETY: it has just been created.
    match unsafe { files::file_of(*reference) } {
        Ok(file) if ttf_parser::Face::parse(file.data, 0).is_err() => BAD_FILE,
        Ok(_) => S_OK,
        Err(status) => status,
    }
}

/// Notifies everyone, and also what the program has given if it can receive notifications.
fn tell(queue: u64, context: &Reference, status: i32) {
    type Completed = unsafe extern "system" fn(u64, u64, u64, i32);
    let listeners = LISTENERS.lock();
    let mut all: Vec<_> = listeners.all.iter().map(|(_, own)| own.clone()).collect();
    // Notifications are sent with the lock released, because they may call back in here.
    drop(listeners);
    // SAFETY: the references are alive, and the queue is never released.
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
