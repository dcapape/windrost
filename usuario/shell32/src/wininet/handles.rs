//! What is behind an `HINTERNET`: the session, the server or the request; and the notifications
//! given to the program.

use super::exchange::Exchange;
use super::proxy::Choice;
use super::{Result, error};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

/// `INTERNET_STATUS_CALLBACK`: the object, what the program gave, what is happening and its data.
pub type Callback = unsafe extern "system" fn(u64, u64, u32, *const u8, u32);

/// What is happening (`INTERNET_STATUS_*`).
pub mod event {
    pub const SENDING_REQUEST: u32 = 30;
    pub const REQUEST_SENT: u32 = 31;
    pub const RECEIVING_RESPONSE: u32 = 40;
    pub const RESPONSE_RECEIVED: u32 = 41;
    pub const HANDLE_CREATED: u32 = 60;
    pub const HANDLE_CLOSING: u32 = 70;
    pub const REQUEST_COMPLETE: u32 = 100;
    pub const REDIRECT: u32 = 110;
}

pub enum Kind {
    Session,
    Server(Server),
    Request(Box<Request>),
}

pub struct Server {
    pub host: String,
    pub port: u16,
    pub user: Option<(String, String)>,
}

/// A request, which does not start until it is sent.
pub struct Request {
    pub flags: u32,
    /// What performs it. It is absent while a thread has it.
    exchange: Lock<Option<Exchange>>,
    /// Another thread is working with it.
    busy: AtomicBool,
}

pub struct Thing {
    pub kind: Kind,
    /// What it comes from: the server of a request, the session of a server.
    pub parent: Option<Arc<Thing>>,
    /// Responses are wanted through notifications.
    pub is_async: bool,
    pub agent: String,
    pub context: AtomicU64,
    callback: AtomicU64,
    /// The notification wants single-byte texts.
    pub narrow_callback: AtomicBool,
    /// Certificate errors that are forgiven, and how long to wait, in ms.
    pub ignored: AtomicU32,
    /// Whether it is looked up if the certificate has been revoked.
    pub checks_revocation: AtomicBool,
    pub timeouts: [AtomicU32; 3],
    proxy: Lock<Choice>,
    closed: AtomicBool,
}

/// How long to wait if not specified: when connecting, sending and receiving.
const TIMEOUTS: [u32; 3] = [60_000, 30_000, 30_000];

impl Thing {
    pub fn session(agent: String, is_async: bool) -> Self {
        Self {
            is_async,
            agent,
            ..Self::new(Kind::Session, None, 0)
        }
    }

    pub fn new(kind: Kind, parent: Option<Arc<Self>>, context: u64) -> Self {
        let inherited = |at: usize| match &parent {
            Some(parent) => parent.timeouts[at].load(Relaxed),
            None => TIMEOUTS[at],
        };
        let timeouts = [inherited(0), inherited(1), inherited(2)].map(AtomicU32::new);
        let of_parent = |get: fn(&Thing) -> u64| parent.as_ref().map_or(0, |parent| get(parent));
        Self {
            is_async: parent.as_ref().is_some_and(|parent| parent.is_async),
            agent: parent.as_ref().map_or(String::new(), |p| p.agent.clone()),
            callback: AtomicU64::new(of_parent(|parent| parent.callback.load(Relaxed))),
            narrow_callback: AtomicBool::new(
                of_parent(|parent| parent.narrow_callback.load(Relaxed) as u64) != 0,
            ),
            ignored: AtomicU32::new(of_parent(|p| p.ignored.load(Relaxed) as u64) as u32),
            checks_revocation: AtomicBool::new(
                parent
                    .as_ref()
                    .is_none_or(|parent| parent.checks_revocation.load(Relaxed)),
            ),
            context: AtomicU64::new(context),
            timeouts,
            proxy: Lock::new(parent.as_ref().map_or(Choice::User, |p| p.proxy())),
            closed: AtomicBool::new(false),
            kind,
            parent,
        }
    }

    pub fn proxy(&self) -> Choice {
        self.proxy.lock().clone()
    }

    pub fn set_proxy(&self, choice: Choice) {
        *self.proxy.lock() = choice;
    }

    pub fn callback(&self) -> Option<Callback> {
        let address = self.callback.load(Relaxed);
        // SAFETY: it is the one the program gave, or none.
        unsafe { core::mem::transmute(address) }
    }

    /// Returns the previous one.
    pub fn set_callback(&self, callback: u64, narrow: bool) -> u64 {
        self.narrow_callback.store(narrow, Relaxed);
        self.callback.swap(callback, Relaxed)
    }

    /// Notifies the program, if it wants it and has said with which value.
    pub fn notify(&self, handle: u64, what: u32, data: &[u8]) {
        let context = self.context.load(Relaxed);
        if let Some(callback) = self.callback()
            && context != 0
        {
            // SAFETY: the data lasts as long as the call.
            unsafe { callback(handle, context, what, data.as_ptr(), data.len() as u32) };
        }
    }

    pub fn request(&self) -> Result<&Request> {
        match &self.kind {
            Kind::Request(request) => Ok(request),
            _ => Err(error::INCORRECT_HANDLE_TYPE),
        }
    }

    /// Whatever is waiting for the server gives up.
    pub fn cancel(&self) {
        self.closed.store(true, Relaxed);
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Relaxed)
    }
}

impl Request {
    /// Works with it. Without a lock, because it may take long and notify the program, which in
    /// turn may ask for something.
    pub fn with<T>(&self, work: impl FnOnce(&mut Exchange) -> Result<T>) -> Result<T> {
        let taken = self.exchange.lock().take();
        let mut exchange = taken.ok_or(error::INCORRECT_HANDLE_STATE)?;
        let result = work(&mut exchange);
        *self.exchange.lock() = Some(exchange);
        result
    }

    pub fn new(flags: u32, exchange: Exchange) -> Self {
        Self {
            flags,
            exchange: Lock::new(Some(exchange)),
            busy: AtomicBool::new(false),
        }
    }
}

static THINGS: Lock<BTreeMap<u64, Arc<Thing>>> = Lock::new(BTreeMap::new());
static NEXT: AtomicU64 = AtomicU64::new(0x00CC_0004);

pub fn add(thing: Thing) -> u64 {
    let handle = NEXT.fetch_add(4, Relaxed);
    let thing = Arc::new(thing);
    THINGS.lock().insert(handle, thing.clone());
    if !matches!(thing.kind, Kind::Session) {
        thing.notify(handle, event::HANDLE_CREATED, &result_bytes(handle, 0));
    }
    handle
}

pub fn find(handle: u64) -> Result<Arc<Thing>> {
    const INVALID_HANDLE: u32 = 6;
    let found = THINGS.lock().get(&handle).cloned();
    found.ok_or(INVALID_HANDLE)
}

/// And everything that has come from it.
pub fn close(handle: u64) -> Result {
    let thing = find(handle)?;
    let children: Vec<u64> = {
        let things = THINGS.lock();
        let is_child = |other: &Arc<Thing>| {
            let parent = other.parent.as_ref();
            parent.is_some_and(|parent| Arc::ptr_eq(parent, &thing))
        };
        let found = things.iter().filter(|(_, other)| is_child(other));
        found.map(|(&handle, _)| handle).collect()
    };
    for child in children {
        // Another thread may have closed it already.
        _ = close(child);
    }
    thing.closed.store(true, Relaxed);
    THINGS.lock().remove(&handle);
    thing.notify(handle, event::HANDLE_CLOSING, &handle.to_le_bytes());
    Ok(())
}

/// `INTERNET_ASYNC_RESULT`.
pub fn result_bytes(result: u64, error: u32) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&result.to_le_bytes());
    bytes[8..12].copy_from_slice(&error.to_le_bytes());
    bytes
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
}

type Work = Box<dyn FnOnce() -> Result<u64>>;

struct Task {
    handle: u64,
    thing: Arc<Thing>,
    work: Work,
}

unsafe extern "system" fn work(argument: u64) -> u32 {
    // SAFETY: it was left by `run`.
    let task = unsafe { Box::from_raw(argument as *mut Task) };
    let result = (task.work)();
    if let Ok(request) = task.thing.request() {
        request.busy.store(false, Relaxed);
    }
    let bytes = match result {
        Ok(result) => result_bytes(result, 0),
        Err(error) => result_bytes(0, error),
    };
    task.thing
        .notify(task.handle, event::REQUEST_COMPLETE, &bytes);
    0
}

/// Does a long job. If notifications are wanted, on another thread: it then returns the error
/// saying that it is in progress.
pub fn run(
    handle: u64,
    thing: &Arc<Thing>,
    job: impl FnOnce() -> Result<u64> + 'static,
) -> Result<u64> {
    let by_notice =
        thing.is_async && thing.callback().is_some() && thing.context.load(Relaxed) != 0;
    if !by_notice {
        return job();
    }
    let request = thing.request();
    if let Ok(request) = request
        && request.busy.swap(true, Relaxed)
    {
        return Err(error::INCORRECT_HANDLE_STATE);
    }
    let task = Box::into_raw(Box::new(Task {
        handle,
        thing: thing.clone(),
        work: Box::new(job),
    }));
    // SAFETY: the task belongs to the new thread, if it was created.
    unsafe {
        let thread = CreateThread(0, 0, work, task as u64, 0, core::ptr::null_mut());
        if thread == 0 {
            drop(Box::from_raw(task));
            if let Ok(request) = request {
                request.busy.store(false, Relaxed);
            }
            return Err(error::NOT_ENOUGH_MEMORY);
        }
        CloseHandle(thread);
    }
    Err(error::IO_PENDING)
}
