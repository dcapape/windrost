//! Lo que hay detrás de un `HINTERNET`: la sesión, el servidor o la petición; y los avisos
//! que se dan al programa.

use super::exchange::Exchange;
use super::{Result, error};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

/// `INTERNET_STATUS_CALLBACK`: el objeto, lo que dio el programa, qué pasa y sus datos.
pub type Callback = unsafe extern "system" fn(u64, u64, u32, *const u8, u32);

/// Qué pasa (`INTERNET_STATUS_*`).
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

/// Una petición, que no empieza hasta que se manda.
pub struct Request {
    pub flags: u32,
    /// Quien la hace. No está mientras la lleva un hilo.
    exchange: Lock<Option<Exchange>>,
    /// Trabaja otro hilo con ella.
    busy: AtomicBool,
}

pub struct Thing {
    pub kind: Kind,
    /// De quién sale: el servidor de una petición, la sesión de un servidor.
    pub parent: Option<Arc<Thing>>,
    /// Se quieren las respuestas por aviso.
    pub is_async: bool,
    pub agent: String,
    pub context: AtomicU64,
    callback: AtomicU64,
    /// El aviso quiere los textos de un byte.
    pub narrow_callback: AtomicBool,
    /// Fallos de certificado que se perdonan, y en qué orden de tiempos se espera, en ms.
    pub ignored: AtomicU32,
    pub timeouts: [AtomicU32; 3],
    closed: AtomicBool,
}

/// Cuánto se espera si no se dice: al conectar, al mandar y al recibir.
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
            context: AtomicU64::new(context),
            timeouts,
            closed: AtomicBool::new(false),
            kind,
            parent,
        }
    }

    pub fn callback(&self) -> Option<Callback> {
        let address = self.callback.load(Relaxed);
        // SAFETY: es la que dio el programa, o ninguna.
        unsafe { core::mem::transmute(address) }
    }

    /// Devuelve la que había.
    pub fn set_callback(&self, callback: u64, narrow: bool) -> u64 {
        self.narrow_callback.store(narrow, Relaxed);
        self.callback.swap(callback, Relaxed)
    }

    /// Avisa al programa, si quiere y ha dicho con qué dato.
    pub fn notify(&self, handle: u64, what: u32, data: &[u8]) {
        let context = self.context.load(Relaxed);
        if let Some(callback) = self.callback()
            && context != 0
        {
            // SAFETY: los datos duran lo que la llamada.
            unsafe { callback(handle, context, what, data.as_ptr(), data.len() as u32) };
        }
    }

    pub fn request(&self) -> Result<&Request> {
        match &self.kind {
            Kind::Request(request) => Ok(request),
            _ => Err(error::INCORRECT_HANDLE_TYPE),
        }
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Relaxed)
    }
}

impl Request {
    /// Trabaja con ella. Sin cerrojo, porque puede tardar y avisar al programa, que a su vez
    /// puede preguntar algo.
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

/// Y todo lo que haya salido de ella.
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
        // Puede haberlo cerrado ya otro hilo.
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
    // SAFETY: lo ha dejado `run`.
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

/// Hace un trabajo largo. Si se quiere por aviso, en otro hilo: entonces da el error de que
/// está en marcha.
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
    // SAFETY: la tarea es del hilo nuevo, si se ha creado.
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
