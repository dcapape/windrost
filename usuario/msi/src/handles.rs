//! What programs have open. To them, each thing is a number.

use crate::databases::{Base, Query};
use crate::error;
use crate::preview::Preview;
use crate::records::Held;
use crate::session::Session;
use crate::summaries::Open;
use installer::Answer;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};

#[derive(Clone)]
pub enum Object {
    Database(Base),
    View(Arc<Query>),
    Record(Arc<Mutex<Held>>),
    Summary(Arc<Mutex<Open>>),
    Session(Arc<Session>),
    Preview(Arc<Preview>),
    Transaction,
}

struct Handles {
    last: u32,
    open: BTreeMap<u32, (ThreadId, Object)>,
}

static HANDLES: Mutex<Handles> = Mutex::new(Handles {
    last: 0,
    open: BTreeMap::new(),
});

/// Nobody leaves it halfway when failing.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn keep(object: Object) -> u32 {
    let mut handles = lock(&HANDLES);
    handles.last = handles.last.wrapping_add(1).max(1);
    let number = handles.last;
    handles
        .open
        .insert(number, (thread::current().id(), object));
    number
}

pub fn find(handle: u32) -> Answer<Object> {
    let handles = lock(&HANDLES);
    let found = handles.open.get(&handle);
    found
        .map(|(_, object)| object.clone())
        .ok_or(error::INVALID_HANDLE)
}

/// The one with that number, if it is of that kind.
macro_rules! finder {
    ($($name:ident: $kind:ident -> $type:ty;)*) => { $(
        pub fn $name(handle: u32) -> Answer<$type> {
            match find(handle)? {
                Object::$kind(found) => Ok(found),
                _ => Err(error::INVALID_HANDLE),
            }
        }
    )* };
}

finder! {
    database: Database -> Base;
    view: View -> Arc<Query>;
    record: Record -> Arc<Mutex<Held>>;
    summary: Summary -> Arc<Mutex<Open>>;
    session: Session -> Arc<Session>;
    preview: Preview -> Arc<Preview>;
}

pub unsafe fn close_handle(handle: u32) -> u32 {
    if handle == 0 {
        return error::SUCCESS;
    }
    let removed = lock(&HANDLES).open.remove(&handle);
    // What it does when it goes away is done with the list free.
    match removed {
        Some(_) => error::SUCCESS,
        None => error::INVALID_HANDLE,
    }
}

/// Those that this thread opened, and how many there were.
pub unsafe fn close_all_handles() -> u32 {
    let own = thread::current().id();
    let mut removed = Vec::new();
    {
        let mut handles = lock(&HANDLES);
        let numbers: Vec<u32> = handles.open.keys().copied().collect();
        for number in numbers {
            if handles.open[&number].0 == own {
                removed.extend(handles.open.remove(&number));
            }
        }
    }
    removed.len() as u32
}
