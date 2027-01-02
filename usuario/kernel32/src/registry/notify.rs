//! `RegNotifyChangeKeyValue`.
//!
//! Each point of the journal (see `store.rs`) has a named event, which is set by whoever writes the
//! next block, whatever process it is from. Whoever wants to know about the changes of a key keeps
//! a checksum of its contents, waits for that event and calculates it again: if it is different, it
//! notifies; if not, it waits for the next one. One thread per notification does this.
//!
//! Writing the same thing that was there does not count as a change, and in Windows it does not
//! either.

use super::store::{SUM_START, Store, sum, with};
use super::tree::{Id, Part, Tree, USERS};
use super::{HANDLES, NOTIFY, Result, places, to_bytes};
use crate::file::Handle;
use crate::process::DuplicateHandle;
use crate::sync::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use crate::thread::CreateThread;
use crate::{FALSE, GetLastError, TRUE};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::CURRENT_PROCESS;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

/// Claves creadas o borradas.
const NAMES: u32 = 1;
/// Valores creados, cambiados o borrados.
const VALUES: u32 = 4;
/// With those of attributes and permissions, which never change here, and the one saying that the
/// notification does not depend on the thread that requests it: here it never does.
pub const KNOWN: u32 = 0x1000_000F;

/// A notification requested and not yet given.
pub struct Watch {
    places: Vec<Id>,
    subtree: bool,
    filter: u32,
    /// The contents of the key when it was requested.
    before: u64,
    /// The event, with the number the program gives it and a copy of our own.
    asked: u64,
    event: Handle,
    /// It is set so that the thread stops waiting.
    stop: Handle,
    /// Whether the event must not be set when the wait stops.
    replaced: AtomicBool,
}

fn new_event() -> Result<Handle> {
    // SAFETY: without a name or permissions.
    match unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) } {
        0 => Err(GetLastError()),
        event => Ok(Handle(event)),
    }
}

/// Checksum of what is watched of a key.
fn content(tree: &Tree, id: Id, subtree: bool, filter: u32, start: u64) -> u64 {
    let Some(key) = tree.get(id) else {
        return start;
    };
    let mut total = sum(start, &id.to_le_bytes());
    if filter & VALUES != 0 {
        for value in &key.values {
            let sizes = [value.kind, value.name.len() as u32, value.data.len() as u32];
            for number in sizes {
                total = sum(total, &number.to_le_bytes());
            }
            total = sum(sum(total, &to_bytes(&value.name)), &value.data);
        }
    }
    for &child in &key.children {
        if filter & NAMES != 0 {
            total = sum(total, &child.to_le_bytes());
        }
        if subtree {
            total = content(tree, child, true, filter, total);
        }
    }
    total
}

impl Watch {
    fn content(&self, tree: &Tree) -> u64 {
        content_of(tree, &self.places, self.subtree, self.filter)
    }

    /// Events on which to keep waiting, or `None` if the key has already changed.
    fn pending(&self, store: &Store) -> Result<Option<Vec<Handle>>> {
        let exists = self.places.iter().any(|&id| store.tree.get(id).is_some());
        if !exists || self.content(&store.tree) != self.before {
            return Ok(None);
        }
        // What belongs to the user is inside what all share.
        let is_everything = |id: Id| self.subtree && id == USERS;
        let parts = [Part::Machine, Part::User].into_iter().filter(|&part| {
            let mut places = self.places.iter();
            places.any(|&id| is_everything(id) || store.tree.part(id) == part)
        });
        parts
            .map(|part| store.next_change(part))
            .collect::<Result<_>>()
            .map(Some)
    }

    /// Waits until it has to notify.
    fn wait(&self) {
        // If something fails it notifies: the program will look at the key and see what is going
        // on.
        while let Ok(Some(changes)) = with(|store| self.pending(store)) {
            let mut objects: Vec<u64> = changes.iter().map(|change| change.0).collect();
            objects.push(self.stop.0);
            let count = objects.len() as u32;
            // SAFETY: they are events from here.
            let which = unsafe { WaitForMultipleObjects(count, objects.as_ptr(), FALSE, INFINITE) };
            if which >= count - 1 {
                return;
            }
        }
    }

    /// Closing the key also sets the event.
    pub fn key_closed(&self) {
        SetEvent(self.stop.0);
    }
}

fn content_of(tree: &Tree, places: &[Id], subtree: bool, filter: u32) -> u64 {
    places.iter().fold(SUM_START, |total, &id| {
        content(tree, id, subtree, filter, total)
    })
}

extern "system" fn run(watch: *const Watch) -> u32 {
    // SAFETY: it is the reference that `start` has left for this thread.
    let watch = unsafe { Arc::from_raw(watch) };
    watch.wait();
    // Before notifying: the program may request another one as soon as the event is set.
    for open in HANDLES.lock().open.values_mut() {
        open.watches.retain(|other| !Arc::ptr_eq(other, &watch));
    }
    if !watch.replaced.load(Ordering::Acquire) {
        SetEvent(watch.event.0);
    }
    0
}

/// Watches a key: with another thread, which will set `event`, or with this one if it is zero.
pub fn start(key: u64, subtree: bool, filter: u32, event: u64) -> Result {
    let copy = if event == 0 {
        new_event()?
    } else {
        const SAME_ACCESS: u32 = 2;
        let mut copy = 0;
        let own = CURRENT_PROCESS;
        // SAFETY: the pointer is valid during the call.
        let ok = unsafe { DuplicateHandle(own, event, own, &mut copy, 0, FALSE, SAME_ACCESS) };
        if ok == FALSE {
            return Err(crate::error::INVALID_HANDLE);
        }
        Handle(copy)
    };
    let stop = new_event()?;
    let watch = with(|store| {
        let places = places(&store.tree, key, NOTIFY)?;
        let before = content_of(&store.tree, &places, subtree, filter);
        let mut watch = Watch {
            places,
            subtree,
            filter,
            before,
            asked: event,
            event: copy,
            stop,
            replaced: AtomicBool::new(false),
        };
        let mut handles = HANDLES.lock();
        let Some(open) = handles.open.get_mut(&key) else {
            // A predefined one: it cannot be closed.
            return Ok(Arc::new(watch));
        };
        // There are programs that request it again without the previous one having notified. The
        // new one takes its place, and starts from what there was then so as not to miss any
        // change.
        let old = open.watches.iter().position(|other| {
            event != 0 && other.asked == event && (other.subtree, other.filter) == (subtree, filter)
        });
        if let Some(old) = old {
            let old = open.watches.swap_remove(old);
            old.replaced.store(true, Ordering::Release);
            SetEvent(old.stop.0);
            watch.before = old.before;
        }
        let watch = Arc::new(watch);
        open.watches.push(watch.clone());
        Ok(watch)
    })?;
    if event == 0 {
        watch.wait();
        for open in HANDLES.lock().open.values_mut() {
            open.watches.retain(|other| !Arc::ptr_eq(other, &watch));
        }
        return Ok(());
    }
    let argument = Arc::into_raw(watch);
    // SAFETY: the thread receives the reference that has just been released.
    let thread = unsafe {
        let start = run as *const () as u64;
        CreateThread(ptr::null(), 0, start, argument as u64, 0, ptr::null_mut())
    };
    if thread == 0 {
        // SAFETY: the thread never came to exist.
        drop(unsafe { Arc::from_raw(argument) });
        return Err(crate::error::NOT_ENOUGH_MEMORY);
    }
    drop(Handle(thread));
    Ok(())
}
