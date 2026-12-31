//! Finding out about the events as they are written.

use super::{Answer, Handle, INVALID_HANDLE, INVALID_PARAMETER, Object, find, keep, lock, opened};
use super::{BACKWARDS, text, walk};
use ordenes::events::{self, Event, Walk};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread;

/// `EVT_SUBSCRIBE_CALLBACK`.
type Callback = unsafe extern "system" fn(u32, usize, Handle) -> u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetEvent(event: usize) -> i32;
}

struct Shared {
    walk: Mutex<Walk>,
    is_over: AtomicBool,
    /// Held while the program is told about one, so that closing it waits.
    turn: Mutex<Option<thread::ThreadId>>,
}

pub struct Subscription(Arc<Shared>);

impl Subscription {
    pub fn take(&self) -> Answer<Option<Event>> {
        let mut walk = lock(&self.0.walk);
        walk.look_again();
        walk.take()
    }

    pub fn channels(&self) -> Vec<String> {
        lock(&self.0.walk).channels().map(str::to_owned).collect()
    }

    pub fn end(&self) {
        self.0.is_over.store(true, SeqCst);
        // The function of the program may be the one that closes it.
        while lock(&self.0.turn).is_some_and(|other| other != thread::current().id()) {
            thread::yield_now();
        }
    }
}

/// Tells the program while it wants to know.
fn watch(shared: &Shared, signal: usize, context: usize, callback: Option<Callback>) {
    const DELIVER: u32 = 1;
    let mut known = events::wait(0).unwrap_or(0);
    let mut is_first = true;
    while !shared.is_over.load(SeqCst) {
        match callback {
            Some(callback) => loop {
                let mut walk = lock(&shared.walk);
                walk.look_again();
                let Ok(Some(event)) = walk.take() else { break };
                drop(walk);
                *lock(&shared.turn) = Some(thread::current().id());
                if !shared.is_over.load(SeqCst) {
                    let event = keep(Object::Event(Box::new(event)));
                    // SAFETY: it is what the program gave. It does not keep the event.
                    unsafe { callback(DELIVER, context, event) };
                    super::EvtClose(event);
                }
                *lock(&shared.turn) = None;
                if shared.is_over.load(SeqCst) {
                    return;
                }
            },
            // The first time there may already be some.
            None if is_first || events::wait(0).is_ok_and(|now| now != known) => {
                // SAFETY: the program keeps it open while it is subscribed.
                unsafe { SetEvent(signal) };
            }
            None => {}
        }
        is_first = false;
        match events::wait(known) {
            Ok(now) => {
                if callback.is_none() && now != known && !shared.is_over.load(SeqCst) {
                    unsafe { SetEvent(signal) };
                }
                known = now;
            }
            // `services.exe` is no longer there.
            Err(_) => return,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtSubscribe(
    session: Handle,
    signal: usize,
    path: *const u16,
    query: *const u16,
    bookmark: Handle,
    context: usize,
    callback: Option<Callback>,
    flags: u32,
) -> Handle {
    const FUTURE: u32 = 1;
    const FROM_OLDEST: u32 = 2;
    const AFTER_BOOKMARK: u32 = 3;
    const STRICT: u32 = 0x1_0000;
    let (path, query) = unsafe { (text(path), text(query)) };
    let start = || {
        if session != 0 {
            return Err(INVALID_HANDLE);
        }
        // One of the two, and only one.
        if (signal == 0) == callback.is_none() || flags & BACKWARDS != 0 {
            return Err(INVALID_PARAMETER);
        }
        let mut walk = walk(&path, &query, 0)?;
        match flags & 3 {
            FUTURE => walk.go_to_end()?,
            FROM_OLDEST => {}
            AFTER_BOOKMARK => {
                let Object::Bookmark(places) = &*find(bookmark)? else {
                    return Err(INVALID_HANDLE);
                };
                for (channel, number) in lock(places).iter() {
                    if flags & STRICT != 0 && events::info(channel)?.oldest > *number {
                        return Err(super::NOT_FOUND);
                    }
                    walk.start_at(channel, number + 1);
                }
            }
            _ => return Err(INVALID_PARAMETER),
        }
        let shared = Arc::new(Shared {
            walk: Mutex::new(walk),
            is_over: AtomicBool::new(false),
            turn: Mutex::new(None),
        });
        let own = shared.clone();
        thread::spawn(move || watch(&own, signal, context, callback));
        Ok(Object::Subscription(Subscription(shared)))
    };
    opened(start())
}
