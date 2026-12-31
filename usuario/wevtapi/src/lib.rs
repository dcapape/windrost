//! `wevtapi.dll`: the functions with which programs look at the event log since Windows Vista.
//! `services.exe` has the events, and what they mean is in `ordenes::events`: this gives it in the
//! structures of Windows.
//!
//! There are no other computers to look at, nor programs that describe their events in a manifest.

// What has to be valid is what Windows says of each one.
#![allow(non_snake_case, clippy::missing_safety_doc)]

mod channels;
mod publishers;
mod render;
mod subscribe;
mod variant;

use ordenes::events::query::{Path, Query};
use ordenes::events::{self, Event, Walk, export, load};
use ordenes::manager::Answer;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const INVALID_HANDLE: u32 = 6;
const NOT_SUPPORTED: u32 = 50;
const INVALID_PARAMETER: u32 = 87;
const INSUFFICIENT_BUFFER: u32 = 122;
const NO_MORE_ITEMS: u32 = 259;
const NOT_FOUND: u32 = 1168;

type Handle = usize;
type Bool = i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

fn fail(error: u32) {
    // SAFETY: it only keeps it.
    unsafe { SetLastError(error) };
}

fn answer(result: Answer) -> Bool {
    match result {
        Ok(()) => 1,
        Err(error) => {
            fail(error);
            0
        }
    }
}

/// Empty if there is none.
///
/// # Safety
///
/// It has to end in a null.
unsafe fn text(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let size = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, size))
    }
}

/// Writes something if it fits. `room` and `used` are in what `T` is.
///
/// # Safety
///
/// `target` has to have that room.
unsafe fn give<T: Copy>(data: &[T], room: u32, target: *mut T, used: *mut u32) -> Answer {
    if used.is_null() {
        return Err(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it, and the size is checked.
    unsafe {
        *used = data.len() as u32;
        if target.is_null() || (room as usize) < data.len() {
            return Err(INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Ok(())
}

// --- What there is behind each handle ---

enum Object {
    Results(Mutex<Walk>),
    Subscription(subscribe::Subscription),
    Event(Box<Event>),
    Bookmark(Mutex<Vec<(String, u64)>>),
    Context(render::Context),
    Publisher(String),
    /// The names that are left.
    Names(Mutex<std::vec::IntoIter<String>>),
    Log(events::Info),
    Channel(Mutex<channels::Channel>),
    /// Nothing is known about what a publisher says.
    Nothing,
}

type Objects = HashMap<Handle, Arc<Object>>;

/// The objects, and the number of the last one.
static OBJECTS: Mutex<Option<(Objects, Handle)>> = Mutex::new(None);

fn objects() -> MutexGuard<'static, Option<(Objects, Handle)>> {
    OBJECTS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn keep(object: Object) -> Handle {
    let mut objects = objects();
    // They look like those of the system, and are not mistaken for any of them.
    let (all, last) = objects.get_or_insert_with(|| (HashMap::new(), 0x5E00_0000));
    *last += 16;
    all.insert(*last, Arc::new(object));
    *last
}

fn find(handle: Handle) -> Answer<Arc<Object>> {
    let objects = objects();
    let found = objects.as_ref().and_then(|(all, _)| all.get(&handle));
    found.cloned().ok_or(INVALID_HANDLE)
}

fn opened(result: Answer<Object>) -> Handle {
    match result {
        Ok(object) => keep(object),
        Err(error) => {
            fail(error);
            0
        }
    }
}

fn event_of(handle: Handle) -> Answer<Event> {
    match &*find(handle)? {
        Object::Event(event) => Ok((**event).clone()),
        _ => Err(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EvtClose(handle: Handle) -> Bool {
    let gone = objects().as_mut().and_then(|(all, _)| all.remove(&handle));
    // Outside the lock: a subscription waits for its thread.
    answer(gone.ok_or(INVALID_HANDLE).map(|object| {
        if let Object::Subscription(one) = &*object {
            one.end();
        }
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn EvtCancel(handle: Handle) -> Bool {
    answer(find(handle).map(drop))
}

/// Another computer.
#[unsafe(no_mangle)]
pub extern "system" fn EvtOpenSession(
    _class: u32,
    _login: usize,
    _timeout: u32,
    _flags: u32,
) -> Handle {
    opened(Err(NOT_SUPPORTED))
}

/// Why a query is wrong: there is no more than the error.
#[unsafe(no_mangle)]
pub extern "system" fn EvtGetExtendedStatus(_room: u32, _target: *mut u16, _used: *mut u32) -> u32 {
    NOT_FOUND
}

// --- Queries ---

const OF_FILE: u32 = 2;
const BACKWARDS: u32 = 0x200;

fn walk(path: &str, query: &str, flags: u32) -> Answer<Walk> {
    let is_backwards = flags & BACKWARDS != 0;
    let parsed = Query::parse(path, query).ok_or(events::INVALID_QUERY)?;
    if flags & OF_FILE != 0 {
        return Ok(Walk::of(load(path)?, parsed, is_backwards));
    }
    if parsed.channels().iter().any(String::is_empty) {
        return Err(INVALID_PARAMETER);
    }
    Walk::new(parsed, is_backwards)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtQuery(
    session: Handle,
    path: *const u16,
    query: *const u16,
    flags: u32,
) -> Handle {
    let (path, query) = unsafe { (text(path), text(query)) };
    opened(match session {
        0 => walk(&path, &query, flags).map(|walk| Object::Results(Mutex::new(walk))),
        _ => Err(INVALID_HANDLE),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtNext(
    results: Handle,
    count: u32,
    target: *mut Handle,
    _timeout: u32,
    _flags: u32,
    given: *mut u32,
) -> Bool {
    answer((|| {
        if target.is_null() || given.is_null() || count == 0 {
            return Err(INVALID_PARAMETER);
        }
        // SAFETY: the caller guarantees both.
        unsafe { *given = 0 };
        let object = find(results)?;
        for at in 0..count as usize {
            let event = match &*object {
                Object::Results(walk) => lock(walk).take()?,
                Object::Subscription(one) => one.take()?,
                _ => return Err(INVALID_HANDLE),
            };
            let Some(event) = event else { break };
            // SAFETY: the same.
            unsafe {
                *target.add(at) = keep(Object::Event(Box::new(event)));
                *given += 1;
            }
        }
        match unsafe { *given } {
            0 => Err(NO_MORE_ITEMS),
            _ => Ok(()),
        }
    })())
}

/// Moves in the results, which are gone through again.
#[unsafe(no_mangle)]
pub extern "system" fn EvtSeek(
    results: Handle,
    position: i64,
    bookmark: Handle,
    _timeout: u32,
    flags: u32,
) -> Bool {
    const FROM_FIRST: u32 = 1;
    const FROM_CURRENT: u32 = 3;
    const FROM_BOOKMARK: u32 = 4;
    answer((|| {
        let object = find(results)?;
        let Object::Results(walk) = &*object else {
            return Err(INVALID_HANDLE);
        };
        let mut walk = lock(walk);
        let forwards = u64::try_from(position).map_err(|_| NOT_SUPPORTED)?;
        match flags & 7 {
            // Those of a file go by only once.
            FROM_FIRST if !walk.start_again() => return Err(NOT_SUPPORTED),
            FROM_FIRST => {}
            FROM_CURRENT => {}
            FROM_BOOKMARK => {
                let Object::Bookmark(places) = &*find(bookmark)? else {
                    return Err(INVALID_HANDLE);
                };
                for (channel, number) in lock(places).iter() {
                    walk.start_at(channel, *number);
                }
            }
            _ => return Err(NOT_SUPPORTED),
        }
        for _ in 0..forwards {
            if walk.take()?.is_none() {
                return Err(NOT_FOUND);
            }
        }
        Ok(())
    })())
}

// --- Bookmarks ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtCreateBookmark(xml: *const u16) -> Handle {
    let xml = unsafe { text(xml) };
    opened(render::parse_bookmark(&xml).map(|places| Object::Bookmark(Mutex::new(places))))
}

#[unsafe(no_mangle)]
pub extern "system" fn EvtUpdateBookmark(bookmark: Handle, event: Handle) -> Bool {
    answer((|| {
        let object = find(bookmark)?;
        let Object::Bookmark(places) = &*object else {
            return Err(INVALID_HANDLE);
        };
        let event = event_of(event)?;
        let mut places = lock(places);
        places.retain(|(channel, _)| *channel != event.channel);
        // The last one is the current one.
        places.push((event.channel, event.record));
        Ok(())
    })())
}

// --- What is done with a log ---

const REPLACES: u32 = 0x100;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtClearLog(
    _session: Handle,
    channel: *const u16,
    target: *const u16,
    _flags: u32,
) -> Bool {
    let (channel, target) = unsafe { (text(channel), text(target)) };
    answer((|| {
        if !target.is_empty() {
            export(&mut walk(&channel, "", 0)?, &target, false)?;
        }
        events::clear(&channel)
    })())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtExportLog(
    _session: Handle,
    path: *const u16,
    query: *const u16,
    target: *const u16,
    flags: u32,
) -> Bool {
    let (path, query, target) = unsafe { (text(path), text(query), text(target)) };
    answer(
        walk(&path, &query, flags & OF_FILE)
            .and_then(|mut walk| export(&mut walk, &target, flags & REPLACES != 0)),
    )
}

/// It would add the texts to a copy.
#[unsafe(no_mangle)]
pub extern "system" fn EvtArchiveExportedLog(
    _session: Handle,
    _path: *const u16,
    _locale: u32,
    _flags: u32,
) -> Bool {
    answer(Err(NOT_SUPPORTED))
}

/// The values that `EvtCreateRenderContext` asks for.
fn paths(texts: &[String]) -> Answer<Vec<(String, Path)>> {
    let read = |text: &String| Some((text.clone(), Path::parse(text)?));
    let found = texts.iter().map(read);
    found.collect::<Option<_>>().ok_or(events::INVALID_QUERY)
}
