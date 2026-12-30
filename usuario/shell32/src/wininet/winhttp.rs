//! `winhttp.dll`: the same as `wininet.dll` for services and updaters, without windows and with
//! other names. The connection is the one of `exchange.rs`; the handles and the notifications are
//! its own. There are no proxies, WebSocket or HTTP/2.

use super::cookies;
use super::dates::{InternetTimeFromSystemTimeW, InternetTimeToSystemTimeW, SystemTime};
use super::exchange::{Exchange, Next, flag};
use super::handles::{Kind as Inner, Thing};
use super::proxy::{self, Choice};
use super::requests::{OF_REQUEST, answer, counted, give, merge, text};
use super::{Result, error};
use crate::crack::{Components, InternetCrackUrlW};
use crate::text::units;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use core::{ptr, slice};

/// The ones that `wininet.dll` does not have (`ERROR_WINHTTP_*`).
const AUTODETECTION_FAILED: u32 = 12180;
const UNRECOGNIZED_SCHEME: u32 = 12006;
const SECURE_FAILURE: u32 = 12175;
const INVALID_HANDLE: u32 = 6;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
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

fn finish(result: Result) -> i32 {
    // SAFETY: it only changes the thread's error.
    unsafe { SetLastError(result.err().unwrap_or(0)) };
    result.is_ok() as i32
}

fn finish_handle(result: Result<u64>) -> u64 {
    // SAFETY: same as above.
    unsafe { SetLastError(result.err().unwrap_or(0)) };
    result.unwrap_or(0)
}

/// Certificate errors are all the same one. What was wrong with it goes in a notification.
fn outward(error: u32) -> (u32, Option<u32>) {
    const INVALID_AUTHORITY: u32 = 8;
    const INVALID_NAME: u32 = 0x10;
    const INVALID_DATE: u32 = 0x20;
    const CHANNEL: u32 = 0x8000_0000;
    let why = match error {
        error::CERTIFICATE_AUTHORITY => INVALID_AUTHORITY,
        error::CERTIFICATE_NAME => INVALID_NAME,
        error::CERTIFICATE_DATE => INVALID_DATE,
        error::SECURITY_CHANNEL => CHANNEL,
        error => return (error, None),
    };
    (SECURE_FAILURE, Some(why))
}

// --- The handles ---

/// What is happening (`WINHTTP_CALLBACK_STATUS_*`).
mod event {
    pub const SENDING_REQUEST: u32 = 0x10;
    pub const REQUEST_SENT: u32 = 0x20;
    pub const RECEIVING_RESPONSE: u32 = 0x40;
    pub const RESPONSE_RECEIVED: u32 = 0x80;
    pub const HANDLE_CREATED: u32 = 0x400;
    pub const HANDLE_CLOSING: u32 = 0x800;
    pub const REDIRECT: u32 = 0x4000;
    pub const SECURE_FAILURE: u32 = 0x1_0000;
    pub const HEADERS_AVAILABLE: u32 = 0x2_0000;
    pub const DATA_AVAILABLE: u32 = 0x4_0000;
    pub const READ_COMPLETE: u32 = 0x8_0000;
    pub const WRITE_COMPLETE: u32 = 0x10_0000;
    pub const REQUEST_ERROR: u32 = 0x20_0000;
    pub const SEND_COMPLETE: u32 = 0x40_0000;
}

/// `WINHTTP_STATUS_CALLBACK`.
type Callback = unsafe extern "system" fn(u64, u64, u32, *const u8, u32);

enum Kind {
    Session,
    Server { host: String, port: u16 },
    Request(Box<Request>),
}

struct Request {
    flags: u32,
    /// What performs it. It is absent while a thread has it.
    exchange: Lock<Option<Exchange>>,
    /// What has been sent, in case it has to be sent again to another address.
    body: Lock<Vec<u8>>,
    turn: Lock<Turn>,
}

/// Only one thing is done at a time.
#[derive(Default)]
struct Turn {
    is_busy: bool,
    /// It has been closed meanwhile: whoever finishes says so.
    is_closed: bool,
}

struct Handle {
    kind: Kind,
    parent: Option<Arc<Handle>>,
    is_async: bool,
    /// Whose cookies it uses.
    jar: u64,
    callback: AtomicU64,
    wanted: AtomicU32,
    context: AtomicU64,
    /// `WINHTTP_OPTION_REDIRECT_POLICY`.
    redirects: AtomicU32,
    most_redirects: AtomicU32,
    /// `WINHTTP_DISABLE_*`.
    disabled: AtomicU32,
    /// The waits, the certificate errors that are forgiven and who asks: what the exchange looks
    /// at.
    thing: Thing,
}

const NEVER: u32 = 0;
const ALWAYS: u32 = 1;
const NOT_TO_PLAIN: u32 = 2;

const NO_COOKIES: u32 = 1;
const NO_REDIRECTS: u32 = 2;

impl Handle {
    fn new(kind: Kind, parent: Option<Arc<Self>>, agent: String, is_async: bool) -> Self {
        let Some(above) = &parent else {
            let thing = Thing::session(agent, false);
            // Only if the program asks for it.
            thing.checks_revocation.store(false, Relaxed);
            return Self {
                kind,
                parent,
                is_async,
                jar: 0,
                callback: AtomicU64::new(0),
                wanted: AtomicU32::new(0),
                context: AtomicU64::new(0),
                redirects: AtomicU32::new(NOT_TO_PLAIN),
                most_redirects: AtomicU32::new(10),
                disabled: AtomicU32::new(0),
                thing,
            };
        };
        let copy = |value: &AtomicU32| AtomicU32::new(value.load(Relaxed));
        let copy_long = |value: &AtomicU64| AtomicU64::new(value.load(Relaxed));
        let mut thing = Thing::new(Inner::Session, None, 0);
        thing.agent.clone_from(&above.thing.agent);
        thing.set_proxy(above.thing.proxy());
        for (own, other) in thing.timeouts.iter().zip(&above.thing.timeouts) {
            own.store(other.load(Relaxed), Relaxed);
        }
        thing
            .ignored
            .store(above.thing.ignored.load(Relaxed), Relaxed);
        let checks = above.thing.checks_revocation.load(Relaxed);
        thing.checks_revocation.store(checks, Relaxed);
        Self {
            is_async: above.is_async,
            jar: above.jar,
            callback: copy_long(&above.callback),
            wanted: copy(&above.wanted),
            context: copy_long(&above.context),
            redirects: copy(&above.redirects),
            most_redirects: copy(&above.most_redirects),
            disabled: copy(&above.disabled),
            thing,
            kind,
            parent,
        }
    }

    fn notify(&self, handle: u64, what: u32, data: *const u8, size: u32) {
        let callback = self.callback.load(Relaxed);
        if callback == 0 || self.wanted.load(Relaxed) & what == 0 {
            return;
        }
        let context = self.context.load(Relaxed);
        // SAFETY: it is the one the program gave, and the data lasts as long as the call.
        unsafe {
            let callback: Callback = core::mem::transmute(callback);
            callback(handle, context, what, data, size);
        }
    }

    fn notify_bytes(&self, handle: u64, what: u32, data: &[u8]) {
        let place = if data.is_empty() {
            ptr::null()
        } else {
            data.as_ptr()
        };
        self.notify(handle, what, place, data.len() as u32);
    }

    fn request(&self) -> Result<&Request> {
        match &self.kind {
            Kind::Request(request) => Ok(request),
            _ => Err(error::INCORRECT_HANDLE_TYPE),
        }
    }

    fn flags(&self, request: &Request) -> u32 {
        let has_cookies = self.disabled.load(Relaxed) & NO_COOKIES == 0;
        let rest = request.flags & flag::PRAGMA_NO_CACHE;
        rest | if has_cookies { 0 } else { flag::NO_COOKIES }
    }
}

impl Request {
    /// Works with it, without a lock: it may take long.
    fn with<T>(&self, work: impl FnOnce(&mut Exchange) -> Result<T>) -> Result<T> {
        let taken = self.exchange.lock().take();
        let mut exchange = taken.ok_or(error::INCORRECT_HANDLE_STATE)?;
        let result = work(&mut exchange);
        *self.exchange.lock() = Some(exchange);
        result
    }
}

static HANDLES: Lock<BTreeMap<u64, Arc<Handle>>> = Lock::new(BTreeMap::new());
/// Far from those of `wininet.dll`, which are other ones.
static NEXT: AtomicU64 = AtomicU64::new(0x00DD_0004);

fn new_number() -> u64 {
    NEXT.fetch_add(4, Relaxed)
}

fn add(number: u64, handle: Handle) -> u64 {
    let handle = Arc::new(handle);
    HANDLES.lock().insert(number, handle.clone());
    if let Some(parent) = &handle.parent {
        parent.notify_bytes(number, event::HANDLE_CREATED, &number.to_le_bytes());
    }
    number
}

fn find(number: u64) -> Result<Arc<Handle>> {
    let found = HANDLES.lock().get(&number).cloned();
    found.ok_or(INVALID_HANDLE)
}

fn close(number: u64) -> Result {
    let handle = HANDLES.lock().remove(&number).ok_or(INVALID_HANDLE)?;
    handle.thing.cancel();
    if let Ok(request) = handle.request() {
        let mut turn = request.turn.lock();
        if turn.is_busy {
            turn.is_closed = true;
            return Ok(());
        }
    }
    say_closed(number, &handle);
    Ok(())
}

/// The last notification of each handle.
fn say_closed(number: u64, handle: &Handle) {
    handle.notify_bytes(number, event::HANDLE_CLOSING, &number.to_le_bytes());
}

impl Drop for Handle {
    /// The requests keep their session alive.
    fn drop(&mut self) {
        if matches!(self.kind, Kind::Session) {
            cookies::empty(self.jar);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpCloseHandle(handle: u64) -> i32 {
    finish(close(handle))
}

// --- Doing something, here or on another thread ---

/// What is notified at the end: the event, a place of the program and a size, or some bytes.
enum Done {
    Nothing(u32),
    Bytes(u32, Vec<u8>),
    Place(u32, *const u8, u32),
}

/// Which function was called (`API_*`), which goes with the errors.
#[derive(Clone, Copy)]
enum Function {
    Receive = 1,
    Available = 2,
    Read = 3,
    Write = 4,
    Send = 5,
}

type Work = Box<dyn FnOnce(&Handle, &Request) -> Result<Done>>;

struct Task {
    number: u64,
    handle: Arc<Handle>,
    function: Function,
    work: Work,
}

impl Task {
    fn run(self) -> Result<Done> {
        let Self {
            number,
            handle,
            function,
            work,
        } = self;
        let request = handle.request()?;
        let result = work(&handle, request);
        let result = result.map_err(|error| {
            let (error, why) = outward(error);
            if let Some(why) = why {
                let why = why.to_le_bytes();
                handle.notify_bytes(number, event::SECURE_FAILURE, &why);
            }
            match handle.thing.is_closed() {
                true => error::OPERATION_CANCELLED,
                false => error,
            }
        });
        // Before notifying: the notification usually asks for the next thing.
        request.turn.lock().is_busy = false;
        if handle.is_async {
            tell(&handle, number, function, &result);
        }
        let mut turn = request.turn.lock();
        let is_last = turn.is_closed && !turn.is_busy;
        // Only one of those that finish says it.
        turn.is_closed &= !is_last;
        drop(turn);
        if is_last {
            say_closed(number, &handle);
        }
        result
    }
}

fn tell(handle: &Handle, number: u64, function: Function, result: &Result<Done>) {
    match result {
        Ok(Done::Nothing(what)) => handle.notify(number, *what, ptr::null(), 0),
        Ok(Done::Bytes(what, bytes)) => handle.notify_bytes(number, *what, bytes),
        Ok(Done::Place(what, place, size)) => handle.notify(number, *what, *place, *size),
        Err(error) => {
            // `WINHTTP_ASYNC_RESULT`.
            let mut bytes = [0; 16];
            bytes[..8].copy_from_slice(&(function as u64).to_le_bytes());
            bytes[8..12].copy_from_slice(&error.to_le_bytes());
            handle.notify_bytes(number, event::REQUEST_ERROR, &bytes);
        }
    }
}

unsafe extern "system" fn run_task(argument: u64) -> u32 {
    // SAFETY: it was left by `run`.
    let task = unsafe { Box::from_raw(argument as *mut Task) };
    _ = task.run();
    0
}

/// If the session is asynchronous, it is done on another thread and the result goes in a
/// notification.
fn run(
    number: u64,
    function: Function,
    work: impl FnOnce(&Handle, &Request) -> Result<Done> + 'static,
) -> Result {
    let handle = find(number)?;
    let mut turn = handle.request()?.turn.lock();
    if turn.is_busy {
        return Err(error::INCORRECT_HANDLE_STATE);
    }
    turn.is_busy = true;
    drop(turn);
    let task = Task {
        number,
        handle: handle.clone(),
        function,
        work: Box::new(work),
    };
    if !handle.is_async {
        return task.run().map(|_| ());
    }
    let task = Box::into_raw(Box::new(task));
    // SAFETY: the task belongs to the new thread, if it was created.
    unsafe {
        let thread = CreateThread(0, 0, run_task, task as u64, 0, ptr::null_mut());
        if thread == 0 {
            drop(Box::from_raw(task));
            handle.request()?.turn.lock().is_busy = false;
            return Err(error::NOT_ENOUGH_MEMORY);
        }
        CloseHandle(thread);
    }
    Ok(())
}

// --- Opening ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpOpen(
    agent: *const u16,
    access: u32,
    servers: *const u16,
    bypass: *const u16,
    flags: u32,
) -> u64 {
    const ASYNC: u32 = 0x1000_0000;
    // SAFETY: the caller guarantees it.
    let (agent, proxy) = unsafe {
        (
            text(agent),
            Choice::from_wide(access, servers, bypass, Choice::Direct),
        )
    };
    let proxy = match proxy {
        Ok(proxy) => proxy,
        Err(error) => return finish_handle(Err(error)),
    };
    let number = new_number();
    let mut session = Handle::new(Kind::Session, None, agent, flags & ASYNC != 0);
    session.jar = number;
    session.thing.set_proxy(proxy);
    finish_handle(Ok(add(number, session)))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpConnect(
    session: u64,
    host: *const u16,
    port: u16,
    _reserved: u32,
) -> u64 {
    let connect = || {
        let parent = find(session)?;
        if !matches!(parent.kind, Kind::Session) {
            return Err(error::INCORRECT_HANDLE_TYPE);
        }
        // SAFETY: the caller guarantees it.
        let host = unsafe { text(host) };
        if host.is_empty() {
            return Err(error::INVALID_PARAMETER);
        }
        let kind = Kind::Server { host, port };
        Ok(add(
            new_number(),
            Handle::new(kind, Some(parent), String::new(), false),
        ))
    };
    finish_handle(connect())
}

/// What cannot go in the first line of a request is written with `%XX`.
fn escape(path: &str) -> String {
    let mut escaped = String::with_capacity(path.len());
    if !path.starts_with('/') && path != "*" {
        escaped.push('/');
    }
    for byte in path.bytes() {
        match byte {
            0x21..0x7F => escaped.push(byte as char),
            _ => escaped.push_str(&alloc::format!("%{byte:02X}")),
        }
    }
    escaped
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpOpenRequest(
    server: u64,
    verb: *const u16,
    path: *const u16,
    _version: *const u16,
    referrer: *const u16,
    accepted: *const *const u16,
    flags: u32,
) -> u64 {
    // SAFETY: the caller guarantees it.
    let open = || unsafe {
        let parent = find(server)?;
        let Kind::Server { host, port } = &parent.kind else {
            return Err(error::INCORRECT_HANDLE_TYPE);
        };
        let secure = flags & flag::SECURE != 0;
        let port = match (*port, secure) {
            (0, true) => 443,
            (0, false) => 80,
            (port, _) => port,
        };
        let verb = match text(verb) {
            verb if verb.is_empty() => "GET".into(),
            verb => verb,
        };
        let path = escape(&text(path));
        let mut exchange = Exchange::new(secure, host.clone(), port, verb, path);
        exchange.jar = parent.jar;
        let referrer = text(referrer);
        if !referrer.is_empty() {
            exchange.headers.push(("Referer".into(), referrer));
        }
        let accepted: Vec<String> = (0..)
            .map_while(|at| {
                let kind = (!accepted.is_null()).then(|| *accepted.add(at))?;
                (!kind.is_null()).then(|| text(kind))
            })
            .collect();
        if !accepted.is_empty() {
            let accepted = accepted.join(", ");
            exchange.headers.push(("Accept".into(), accepted));
        }
        let kind = Kind::Request(Box::new(Request {
            flags,
            exchange: Lock::new(Some(exchange)),
            body: Lock::new(Vec::new()),
            turn: Lock::new(Turn::default()),
        }));
        let parent = parent.clone();
        Ok(add(
            new_number(),
            Handle::new(kind, Some(parent), String::new(), false),
        ))
    };
    finish_handle(open())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpAddRequestHeaders(
    request: u64,
    headers: *const u16,
    length: u32,
    how: u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    let headers = unsafe { counted(headers, length) };
    finish(find(request).and_then(|handle| {
        let request = handle.request()?;
        request.with(|exchange| merge(exchange, &headers, how))
    }))
}

// --- Sending and receiving ---

/// `total` is the size of the whole body. What is missing is written with `WinHttpWriteData`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpSendRequest(
    request: u64,
    headers: *const u16,
    length: u32,
    data: *const u8,
    size: u32,
    total: u32,
    context: u64,
) -> i32 {
    const ADD_OR_REPLACE: u32 = 0xA000_0000;
    // SAFETY: the caller guarantees it.
    let (headers, data) = unsafe {
        let data = match data.is_null() {
            true => Vec::new(),
            false => slice::from_raw_parts(data, size as usize).to_vec(),
        };
        (counted(headers, length), data)
    };
    if let Ok(handle) = find(request)
        && context != 0
    {
        handle.context.store(context, Relaxed);
    }
    finish(run(request, Function::Send, move |handle, own| {
        let flags = handle.flags(own);
        own.with(|exchange| {
            if !headers.is_empty() {
                merge(exchange, &headers, ADD_OR_REPLACE)?;
            }
            handle.notify_bytes(request, event::SENDING_REQUEST, &[]);
            let total = total.max(data.len() as u32) as u64;
            exchange.start(request, &handle.thing, flags, &data, total)
        })?;
        let sent = (data.len() as u32).to_le_bytes();
        *own.body.lock() = data;
        handle.notify_bytes(request, event::REQUEST_SENT, &sent);
        Ok(Done::Nothing(event::SEND_COMPLETE))
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpWriteData(
    request: u64,
    data: *const u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    let data = unsafe {
        match data.is_null() {
            true => Vec::new(),
            false => slice::from_raw_parts(data, size as usize).to_vec(),
        }
    };
    let result = run(request, Function::Write, move |_, own| {
        own.with(|exchange| exchange.write(&data))?;
        own.body.lock().extend(&data);
        Ok(Done::Bytes(
            event::WRITE_COMPLETE,
            size.to_le_bytes().to_vec(),
        ))
    });
    if !done.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *done = if result.is_ok() { size } else { 0 } };
    }
    finish(result)
}

/// Waits for the response, following the ones that send it to another address.
fn receive(handle: &Handle, own: &Request, number: u64) -> Result<Done> {
    let flags = handle.flags(own);
    let policy = match handle.disabled.load(Relaxed) & NO_REDIRECTS {
        0 => handle.redirects.load(Relaxed),
        _ => NEVER,
    };
    let most = handle.most_redirects.load(Relaxed);
    let mut body = core::mem::take(&mut *own.body.lock());
    handle.notify_bytes(number, event::RECEIVING_RESPONSE, &[]);
    own.with(|exchange| {
        for count in 0.. {
            exchange.finish(number, &handle.thing, flags)?;
            if policy == NEVER {
                break;
            }
            match exchange.follow(policy == ALWAYS) {
                // It would stop being encrypted: the program sees the response that says so.
                Err(error::REDIRECT_FAILED) | Ok(Next::Stay) => break,
                Err(error) => return Err(error),
                Ok(Next::AgainEmpty) => body.clear(),
                Ok(Next::Again) => {}
            }
            if count >= most {
                return Err(error::REDIRECT_FAILED);
            }
            let url: Vec<u16> = exchange.url().encode_utf16().chain([0]).collect();
            handle.notify(
                number,
                event::REDIRECT,
                url.as_ptr().cast(),
                url.len() as u32,
            );
            exchange.start(number, &handle.thing, flags, &body, body.len() as u64)?;
        }
        Ok(())
    })?;
    handle.notify_bytes(number, event::RESPONSE_RECEIVED, &0u32.to_le_bytes());
    Ok(Done::Nothing(event::HEADERS_AVAILABLE))
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpReceiveResponse(request: u64, _reserved: u64) -> i32 {
    finish(run(request, Function::Receive, move |handle, own| {
        receive(handle, own, request)
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpQueryDataAvailable(request: u64, count: *mut u32) -> i32 {
    let result = run(request, Function::Available, move |_, own| {
        let ready = own.with(Exchange::available)?.min(u32::MAX as usize) as u32;
        if !count.is_null() {
            // SAFETY: the caller guarantees it, until the notification.
            unsafe { *count = ready };
        }
        Ok(Done::Bytes(
            event::DATA_AVAILABLE,
            ready.to_le_bytes().to_vec(),
        ))
    });
    finish(result)
}

/// Gives what has arrived, without waiting to fill the space.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpReadData(
    request: u64,
    target: *mut u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    if target.is_null() && size > 0 {
        return finish(Err(error::INVALID_PARAMETER));
    }
    let result = run(request, Function::Read, move |_, own| {
        let data = own.with(|exchange| {
            let ready = if size == 0 { 0 } else { exchange.available()? };
            exchange.read(ready.min(size as usize))
        })?;
        // SAFETY: the caller guarantees both places, until the notification.
        unsafe {
            target.copy_from_nonoverlapping(data.as_ptr(), data.len());
            if !done.is_null() {
                *done = data.len() as u32;
            }
        }
        Ok(Done::Place(event::READ_COMPLETE, target, data.len() as u32))
    });
    finish(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpQueryHeaders(
    request: u64,
    what: u32,
    name: *const u16,
    target: *mut u8,
    size: *mut u32,
    index: *mut u32,
) -> i32 {
    let query = || {
        let handle = find(request)?;
        let own = handle.request()?;
        // SAFETY: the caller guarantees it.
        let name = unsafe { text(name) };
        own.with(|exchange| {
            let sent = match what & OF_REQUEST {
                0 if exchange.status == 0 => return Err(error::INCORRECT_HANDLE_STATE),
                0 => None,
                _ => Some(exchange.request_text(&handle.thing, handle.flags(own), None)),
            };
            answer(exchange, sent, what, &name, index)
        })
    };
    // SAFETY: the caller guarantees it.
    finish(query().and_then(|answer| unsafe { give(answer, target, size, true) }))
}

// --- Who asks ---

/// `WINHTTP_AUTH_SCHEME_*`.
const SCHEMES: [(&str, u32); 5] = [
    ("Basic", 1),
    ("NTLM", 2),
    ("Passport1.4", 4),
    ("Digest", 8),
    ("Negotiate", 0x10),
];
const BASIC: u32 = 1;
const SERVER: u32 = 0;
const PROXY: u32 = 1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpQueryAuthSchemes(
    request: u64,
    supported: *mut u32,
    first: *mut u32,
    target: *mut u32,
) -> i32 {
    if supported.is_null() || first.is_null() || target.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    let result = find(request).and_then(|handle| {
        handle.request()?.with(|exchange| {
            let (header, who) = match exchange.status {
                401 => ("WWW-Authenticate", SERVER),
                407 => ("Proxy-Authenticate", PROXY),
                _ => return Err(error::INVALID_PARAMETER),
            };
            let mut found = Vec::new();
            for (name, value) in &exchange.answer {
                let scheme = value.split([' ', ',']).next().unwrap_or("");
                let same = |(known, _): &&(&str, u32)| known.eq_ignore_ascii_case(scheme);
                let known = SCHEMES.iter().find(same);
                if name.eq_ignore_ascii_case(header)
                    && let Some((_, scheme)) = known
                {
                    found.push(*scheme);
                }
            }
            let all = found.iter().fold(0, |all, scheme| all | scheme);
            Ok((all, found.first().copied().unwrap_or(0), who))
        })
    });
    finish(result.map(|(all, preferred, who)| {
        // SAFETY: the caller guarantees it.
        unsafe { (*supported, *first, *target) = (all, preferred, who) };
    }))
}

/// The one for the server or, with `of_proxy`, for the proxy.
fn set_user(
    request: u64,
    of_proxy: bool,
    user: Option<String>,
    password: Option<String>,
) -> Result {
    let handle = find(request)?;
    handle.request()?.with(|exchange| {
        let place = match of_proxy {
            true => &mut exchange.proxy_user,
            false => &mut exchange.user,
        };
        let (old_user, old_password) = place.take().unwrap_or_default();
        let (user, password) = (user.unwrap_or(old_user), password.unwrap_or(old_password));
        *place = Some((user, password));
        Ok(())
    })
}

/// Only with the password in plain sight, which is what `exchange` knows how to send.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpSetCredentials(
    request: u64,
    target: u32,
    scheme: u32,
    user: *const u16,
    password: *const u16,
    _parameters: u64,
) -> i32 {
    if ![SERVER, PROXY].contains(&target) || scheme != BASIC || user.is_null() {
        return finish(Err(error::NOT_SUPPORTED));
    }
    // SAFETY: the caller guarantees it.
    let (user, password) = unsafe { (text(user), text(password)) };
    finish(set_user(
        request,
        target == PROXY,
        Some(user),
        Some(password),
    ))
}

// --- Options ---

/// `WINHTTP_OPTION_*`.
mod option {
    pub const CALLBACK: u32 = 1;
    pub const RESOLVE_TIMEOUT: u32 = 2;
    pub const CONNECT_TIMEOUT: u32 = 3;
    pub const CONNECT_RETRIES: u32 = 4;
    pub const SEND_TIMEOUT: u32 = 5;
    pub const RECEIVE_TIMEOUT: u32 = 6;
    pub const RESPONSE_TIMEOUT: u32 = 7;
    pub const HANDLE_TYPE: u32 = 9;
    pub const READ_BUFFER: u32 = 12;
    pub const WRITE_BUFFER: u32 = 13;
    pub const SECURITY_FLAGS: u32 = 31;
    pub const URL: u32 = 34;
    pub const PROXY: u32 = 38;
    pub const USER_AGENT: u32 = 41;
    pub const CONTEXT: u32 = 45;
    pub const CLIENT_CERTIFICATE: u32 = 47;
    pub const DISABLE: u32 = 63;
    pub const CODE_PAGE: u32 = 68;
    pub const MOST_CONNECTIONS: u32 = 73;
    pub const MOST_CONNECTIONS_OLD: u32 = 74;
    pub const AUTOLOGON: u32 = 77;
    pub const ENABLE: u32 = 79;
    pub const PROTOCOLS: u32 = 84;
    pub const REDIRECT_POLICY: u32 = 88;
    pub const MOST_REDIRECTS: u32 = 89;
    pub const MOST_CONTINUES: u32 = 90;
    pub const MOST_HEADERS: u32 = 91;
    pub const MOST_DRAINED: u32 = 92;
    pub const USER: u32 = 0x1000;
    pub const PASSWORD: u32 = 0x1001;
    pub const PROXY_USER: u32 = 0x1002;
    pub const PROXY_PASSWORD: u32 = 0x1003;
}

const INVALID_OPTION: u32 = 12009;
const LOCKED_OPTION: u32 = 12010;

/// Zero and -1 mean waiting forever, which is a zero in the connection.
fn wait(value: u32) -> u32 {
    if value == u32::MAX { 0 } else { value }
}

unsafe fn set(number: u64, what: u32, data: *const u8, size: u32) -> Result {
    let handle = find(number)?;
    let value = || match data.is_null() || size < 4 {
        true => Err(error::INVALID_PARAMETER),
        // SAFETY: the caller guarantees it.
        false => Ok(unsafe { data.cast::<u32>().read_unaligned() }),
    };
    let own_text = || {
        // SAFETY: the caller guarantees it.
        let units = unsafe { slice::from_raw_parts(data.cast::<u16>(), size as usize) };
        let end = units
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    };
    let timeouts = &handle.thing.timeouts;
    match what {
        option::CONNECT_TIMEOUT => timeouts[0].store(wait(value()?), Relaxed),
        option::SEND_TIMEOUT => timeouts[1].store(wait(value()?), Relaxed),
        option::RECEIVE_TIMEOUT | option::RESPONSE_TIMEOUT => {
            timeouts[2].store(wait(value()?), Relaxed);
        }
        option::SECURITY_FLAGS => {
            const FORGIVABLE: u32 = 0x3300;
            let value = value()?;
            handle.request()?;
            if value & !FORGIVABLE != 0 {
                return Err(error::INVALID_PARAMETER);
            }
            // Accepting any authority is 0x80 or 0x100, depending on which one is asked.
            const UNKNOWN_AUTHORITY: u32 = 0x100;
            let more = if value & UNKNOWN_AUTHORITY != 0 {
                0x80
            } else {
                0
            };
            handle.thing.ignored.store(value | more, Relaxed);
        }
        option::CONTEXT if size >= 8 && !data.is_null() => {
            // SAFETY: the caller guarantees it.
            let context = unsafe { data.cast::<u64>().read_unaligned() };
            handle.context.store(context, Relaxed);
        }
        option::REDIRECT_POLICY => match value()? {
            policy @ (NEVER | ALWAYS | NOT_TO_PLAIN) => handle.redirects.store(policy, Relaxed),
            _ => return Err(error::INVALID_PARAMETER),
        },
        option::MOST_REDIRECTS => handle.most_redirects.store(value()?, Relaxed),
        option::ENABLE => {
            const REVOCATION: u32 = 1;
            if value()? & REVOCATION != 0 {
                handle.thing.checks_revocation.store(true, Relaxed);
            }
        }
        option::DISABLE => {
            handle.disabled.fetch_or(value()?, Relaxed);
        }
        option::USER if !data.is_null() => set_user(number, false, Some(own_text()), None)?,
        option::PASSWORD if !data.is_null() => set_user(number, false, None, Some(own_text()))?,
        option::PROXY => {
            // SAFETY: the caller guarantees it.
            let choice = unsafe { proxy::from_info(data, size, true, Choice::Direct)? };
            handle.thing.set_proxy(choice);
        }
        option::PROXY_USER if !data.is_null() => {
            set_user(number, true, Some(own_text()), None)?;
        }
        option::PROXY_PASSWORD if !data.is_null() => {
            set_user(number, true, None, Some(own_text()))?;
        }
        // Saying that there is none is fine.
        option::CLIENT_CERTIFICATE if data.is_null() => {}
        // They only tune how it works inside.
        option::RESOLVE_TIMEOUT
        | option::CONNECT_RETRIES
        | option::READ_BUFFER
        | option::WRITE_BUFFER
        | option::CODE_PAGE
        | option::MOST_CONNECTIONS
        | option::MOST_CONNECTIONS_OLD
        | option::AUTOLOGON
        | option::PROTOCOLS
        | option::MOST_CONTINUES
        | option::MOST_HEADERS
        | option::MOST_DRAINED => _ = value()?,
        option::URL | option::HANDLE_TYPE => return Err(LOCKED_OPTION),
        // Uncompressing, HTTP/2, WebSocket and the like: it is better that they know.
        _ => return Err(INVALID_OPTION),
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpSetOption(
    handle: u64,
    what: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    finish(unsafe { set(handle, what, data, size) })
}

unsafe fn query(number: u64, what: u32, target: *mut u8, size: *mut u32) -> Result {
    use super::requests::Answer;
    let handle = find(number)?;
    let number = |value: u32| Ok(Answer::Number(value as u64, false));
    let long = |value: u64| Ok(Answer::Number(value, true));
    let answer = match what {
        option::PROXY => {
            if size.is_null() {
                return Err(error::INVALID_PARAMETER);
            }
            // SAFETY: the caller guarantees it. It frees the texts.
            unsafe {
                let room = core::mem::replace(&mut *size, proxy::INFO);
                if target.is_null() || room < proxy::INFO {
                    return Err(error::INSUFFICIENT_BUFFER);
                }
                let info = proxy::to_info(&handle.thing.proxy(), |text| proxy::copy(text, true));
                target.cast::<proxy::Info>().write_unaligned(info);
            }
            return Ok(());
        }
        option::CALLBACK => long(handle.callback.load(Relaxed)),
        option::RESOLVE_TIMEOUT => number(0),
        option::CONNECT_TIMEOUT => number(handle.thing.timeouts[0].load(Relaxed)),
        option::SEND_TIMEOUT => number(handle.thing.timeouts[1].load(Relaxed)),
        option::RECEIVE_TIMEOUT | option::RESPONSE_TIMEOUT => {
            number(handle.thing.timeouts[2].load(Relaxed))
        }
        option::HANDLE_TYPE => number(match handle.kind {
            Kind::Session => 1,
            Kind::Server { .. } => 2,
            Kind::Request(_) => 3,
        }),
        option::SECURITY_FLAGS => {
            const SECURE: u32 = 1;
            const STRONG: u32 = 0x2000_0000;
            let secure = handle.request()?.with(|exchange| Ok(exchange.secure))?;
            let ignored = handle.thing.ignored.load(Relaxed) & 0x3300;
            number(ignored | if secure { SECURE | STRONG } else { 0 })
        }
        option::URL => {
            let url = handle.request()?.with(|exchange| Ok(exchange.url()))?;
            Ok(Answer::Text(url))
        }
        option::USER_AGENT => Ok(Answer::Text(handle.thing.agent.clone())),
        option::CONTEXT => long(handle.context.load(Relaxed)),
        option::REDIRECT_POLICY => number(handle.redirects.load(Relaxed)),
        option::MOST_REDIRECTS => number(handle.most_redirects.load(Relaxed)),
        _ => Err(INVALID_OPTION),
    };
    // SAFETY: the caller guarantees it.
    unsafe { give(answer?, target, size, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpQueryOption(
    handle: u64,
    what: u32,
    target: *mut u8,
    size: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    finish(unsafe { query(handle, what, target, size) })
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpSetTimeouts(
    handle: u64,
    resolve: i32,
    connect: i32,
    send: i32,
    receive: i32,
) -> i32 {
    let values = [connect, send, receive];
    if resolve < -1 || values.iter().any(|&value| value < -1) {
        return finish(Err(error::INVALID_PARAMETER));
    }
    finish(find(handle).map(|handle| {
        for (timeout, value) in handle.thing.timeouts.iter().zip(values) {
            timeout.store(wait(value as u32), Relaxed);
        }
    }))
}

/// Returns the previous function.
#[unsafe(no_mangle)]
pub extern "system" fn WinHttpSetStatusCallback(
    handle: u64,
    callback: u64,
    wanted: u32,
    _reserved: u64,
) -> u64 {
    const INVALID: u64 = u64::MAX;
    match find(handle) {
        Ok(handle) => {
            handle.wanted.store(wanted, Relaxed);
            finish(Ok(()));
            handle.callback.swap(callback, Relaxed)
        }
        Err(error) => {
            finish(Err(error));
            INVALID
        }
    }
}

// --- Proxies: that of the user, or the one each program names ---

/// `WINHTTP_CURRENT_USER_IE_PROXY_CONFIG`: whether to look for one, and three texts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpGetIEProxyConfigForCurrentUser(target: *mut [u64; 4]) -> i32 {
    if target.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    let settings = proxy::Settings::read();
    let text = |text| proxy::copy(text, true);
    let (servers, bypass) = match settings.is_on {
        true => (text(&settings.names.servers), text(&settings.names.bypass)),
        false => (0, 0),
    };
    // SAFETY: the caller guarantees it. It frees the texts.
    unsafe { *target = [0, text(&settings.script), servers, bypass] };
    finish(Ok(()))
}

/// `WINHTTP_PROXY_INFO`: how to connect, and two texts. The one of this DLL alone, which nobody can
/// choose yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpGetDefaultProxyConfiguration(target: *mut [u64; 3]) -> i32 {
    const NO_PROXY: u64 = 1;
    if target.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = [NO_PROXY, 0, 0] };
    finish(Ok(()))
}

macro_rules! failing {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            finish(Err($error))
        }
    )*)* };
}

failing! {
    // Nobody on the network says that there is one.
    AUTODETECTION_FAILED => { WinHttpGetProxyForUrl WinHttpDetectAutoProxyConfigUrl }
    error::NOT_SUPPORTED => { WinHttpSetDefaultProxyConfiguration }
}

/// These say the error directly.
macro_rules! saying {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $error
        }
    )*)* };
}

saying! {
    AUTODETECTION_FAILED => { WinHttpGetProxyForUrlEx WinHttpGetProxyResult }
    error::NOT_SUPPORTED => {
        WinHttpWebSocketSend WinHttpWebSocketReceive WinHttpWebSocketShutdown
        WinHttpWebSocketClose WinHttpWebSocketQueryCloseStatus
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpCreateProxyResolver(_session: u64, target: *mut u64) -> u32 {
    if !target.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *target = 0 };
    }
    error::NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpFreeProxyResult(_result: u64) {}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpResetAutoProxy(_session: u64, _flags: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpWebSocketCompleteUpgrade(_request: u64, _context: u64) -> u64 {
    finish_handle(Err(error::NOT_SUPPORTED))
}

// --- Addresses and dates ---

/// The same as `InternetCrackUrlW`, but only for these two and with other numbers.
const HTTP: (i32, i32) = (3, 1);
const HTTPS: (i32, i32) = (4, 2);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpCrackUrl(
    url: *const u16,
    length: u32,
    flags: u32,
    target: *mut Components,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if InternetCrackUrlW(url, length, flags, target) == 0 {
            return 0;
        }
        let kind = (*target).kind_mut();
        *kind = match *kind {
            kind if kind == HTTP.0 => HTTP.1,
            kind if kind == HTTPS.0 => HTTPS.1,
            _ => return finish(Err(UNRECOGNIZED_SCHEME)),
        };
    }
    finish(Ok(()))
}

/// The size is in characters, and includes the null only if it does not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpCreateUrl(
    parts: *mut Components,
    flags: u32,
    target: *mut u16,
    size: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if parts.is_null() || size.is_null() {
            return finish(Err(error::INVALID_PARAMETER));
        }
        // It is changed only while it is read.
        let own = *(*parts).kind_mut();
        *(*parts).kind_mut() = match own {
            kind if kind == HTTPS.1 => HTTPS.0,
            kind if kind == HTTP.1 => HTTP.0,
            kind => kind,
        };
        let done = super::options::InternetCreateUrlW(parts, flags, target, size);
        *(*parts).kind_mut() = own;
        done
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpTimeFromSystemTime(
    time: *const SystemTime,
    target: *mut u16,
) -> i32 {
    /// `WINHTTP_TIME_FORMAT_BUFSIZE`, in bytes.
    const SIZE: u32 = 62;
    // SAFETY: the caller guarantees it.
    unsafe { InternetTimeFromSystemTimeW(time, 0, target, SIZE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinHttpTimeToSystemTime(
    text: *const u16,
    target: *mut SystemTime,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if units(text).is_empty() {
            return finish(Err(error::INVALID_PARAMETER));
        }
        InternetTimeToSystemTimeW(text, target, 0)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHttpCheckPlatform() -> i32 {
    1
}
