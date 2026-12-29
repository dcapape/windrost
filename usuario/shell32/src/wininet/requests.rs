//! The functions that open an address and read what it sends.

use super::exchange::{self, Exchange, flag};
use super::handles::{self, Kind, Request, Server, Thing};
use super::proxy::Choice;
use super::{Result, dates, error, find, finish, finish_handle};
use crate::text::units;
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::slice;

pub unsafe fn text(text: *const u16) -> String {
    String::from_utf16_lossy(unsafe { units(text) })
}

/// With length -1 it goes up to the null.
pub unsafe fn counted(text: *const u16, length: u32) -> String {
    match length {
        _ if text.is_null() => String::new(),
        u32::MAX => unsafe { self::text(text) },
        _ => String::from_utf16_lossy(unsafe { slice::from_raw_parts(text, length as usize) }),
    }
}

pub fn open(agent: String, proxy: Choice, flags: u32) -> Result<u64> {
    const ASYNC: u32 = 0x1000_0000;
    const OFFLINE: u32 = 0x0100_0000;
    // Without stored pages it is not possible to work offline.
    if flags & OFFLINE != 0 {
        return Err(error::NOT_SUPPORTED);
    }
    let session = Thing::session(agent, flags & ASYNC != 0);
    session.set_proxy(proxy);
    Ok(handles::add(session))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetOpenW(
    agent: *const u16,
    access: u32,
    servers: *const u16,
    bypass: *const u16,
    flags: u32,
) -> u64 {
    let open = || unsafe {
        let proxy = Choice::from_wide(access, servers, bypass, Choice::User)?;
        open(text(agent), proxy, flags)
    };
    finish_handle(open())
}

pub fn connect(
    session: u64,
    host: String,
    port: u16,
    user: Option<(String, String)>,
    service: u32,
    context: u64,
) -> Result<u64> {
    const HTTP: u32 = 3;
    let parent = find(session)?;
    if !matches!(parent.kind, Kind::Session) {
        return Err(error::INCORRECT_HANDLE_TYPE);
    }
    if host.is_empty() {
        return Err(error::INVALID_PARAMETER);
    }
    // The other two are FTP and Gopher.
    if service != HTTP {
        return Err(error::CANNOT_CONNECT);
    }
    let server = Server { host, port, user };
    let thing = Thing::new(Kind::Server(server), Some(parent), context);
    Ok(handles::add(thing))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetConnectW(
    session: u64,
    host: *const u16,
    port: u16,
    user: *const u16,
    password: *const u16,
    service: u32,
    _flags: u32,
    context: u64,
) -> u64 {
    unsafe {
        let user = (!user.is_null()).then(|| (text(user), text(password)));
        finish_handle(connect(session, text(host), port, user, service, context))
    }
}

pub fn request(
    server: u64,
    verb: String,
    path: String,
    referrer: String,
    accepted: Vec<String>,
    flags: u32,
    context: u64,
) -> Result<u64> {
    let parent = find(server)?;
    let Kind::Server(server) = &parent.kind else {
        return Err(error::INCORRECT_HANDLE_TYPE);
    };
    let secure = flags & flag::SECURE != 0;
    let port = match (server.port, secure) {
        (0, true) => 443,
        (0, false) => 80,
        (port, _) => port,
    };
    let verb = if verb.is_empty() { "GET".into() } else { verb };
    let path = match path.starts_with('/') {
        true => path,
        false => alloc::format!("/{path}"),
    };
    // Spaces cannot go in the first line, and would cut the request.
    let path = path.replace(' ', "%20").replace(['\r', '\n'], "");
    let mut exchange = Exchange::new(secure, server.host.clone(), port, verb, path);
    exchange.user = server.user.clone();
    if !referrer.is_empty() {
        exchange.headers.push(("Referer".into(), referrer));
    }
    if !accepted.is_empty() {
        exchange
            .headers
            .push(("Accept".into(), accepted.join(", ")));
    }
    let kind = Kind::Request(Box::new(Request::new(flags, exchange)));
    let thing = Thing::new(kind, Some(parent.clone()), context);
    Ok(handles::add(thing))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpOpenRequestW(
    server: u64,
    verb: *const u16,
    path: *const u16,
    _version: *const u16,
    referrer: *const u16,
    accepted: *const *const u16,
    flags: u32,
    context: u64,
) -> u64 {
    unsafe {
        let accepted = (0..).map_while(|at| {
            let kind = (!accepted.is_null()).then(|| *accepted.add(at))?;
            (!kind.is_null()).then(|| text(kind))
        });
        finish_handle(request(
            server,
            text(verb),
            text(path),
            text(referrer),
            accepted.collect(),
            flags,
            context,
        ))
    }
}

// --- Request headers ---

pub fn add_headers(handle: u64, text: &str, how: u32) -> Result {
    let thing = find(handle)?;
    thing.request()?.with(|exchange| merge(exchange, text, how))
}

pub fn merge(exchange: &mut Exchange, text: &str, how: u32) -> Result {
    const ADD_NEW: u32 = 0x1000_0000;
    const ADD: u32 = 0x2000_0000;
    const REPLACE: u32 = 0x8000_0000;
    const WITH_SEMICOLON: u32 = 0x0100_0000;
    const WITH_COMMA: u32 = 0x4000_0000;
    const EXISTS: u32 = 183;
    for (name, value) in exchange::split_headers(text) {
        let same = |(key, _): &(String, String)| key.eq_ignore_ascii_case(&name);
        let old = exchange.headers.iter().position(same);
        match old {
            None if how & REPLACE != 0 && how & ADD == 0 && how != REPLACE => {
                return Err(error::HEADER_NOT_FOUND);
            }
            None => {
                if !value.is_empty() {
                    exchange.headers.push((name, value));
                }
            }
            Some(_) if how & ADD_NEW != 0 => return Err(EXISTS),
            Some(at) if how & REPLACE != 0 => match value.is_empty() {
                true => _ = exchange.headers.remove(at),
                false => exchange.headers[at].1 = value,
            },
            Some(at) if how & (WITH_COMMA | WITH_SEMICOLON) != 0 => {
                let separator = if how & WITH_COMMA != 0 { ", " } else { "; " };
                let joined = [&exchange.headers[at].1, separator, &value].concat();
                exchange.headers[at].1 = joined;
            }
            Some(_) => exchange.headers.push((name, value)),
        }
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpAddRequestHeadersW(
    request: u64,
    headers: *const u16,
    length: u32,
    how: u32,
) -> i32 {
    finish(add_headers(
        request,
        &unsafe { counted(headers, length) },
        how,
    ))
}

// --- Mandarla ---

const ADD_OR_REPLACE: u32 = 0xA000_0000;

pub fn send(handle: u64, headers: &str, data: Vec<u8>) -> Result {
    if !headers.is_empty() {
        add_headers(handle, headers, ADD_OR_REPLACE)?;
    }
    let thing = find(handle)?;
    thing.request()?;
    let own = thing.clone();
    handles::run(handle, &thing, move || {
        let request = own.request()?;
        request.with(|exchange| exchange.send(handle, &own, request.flags, &data))?;
        Ok(1)
    })
    .map(|_| ())
}

unsafe fn bytes(data: *const u8, size: u32) -> Vec<u8> {
    match data.is_null() {
        true => Vec::new(),
        false => unsafe { slice::from_raw_parts(data, size as usize) }.to_vec(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpSendRequestW(
    request: u64,
    headers: *const u16,
    length: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    unsafe {
        let headers = counted(headers, length);
        finish(send(request, &headers, bytes(data, size)))
    }
}

/// `INTERNET_BUFFERSW` and `INTERNET_BUFFERSA`.
#[repr(C)]
pub struct Parts {
    size: u32,
    next: *const Parts,
    pub headers: *const u8,
    pub headers_length: u32,
    headers_total: u32,
    data: *const u8,
    data_length: u32,
    data_total: u32,
    offset: [u32; 2],
}

/// Sends the beginning. The rest is written later with `InternetWriteFile`.
pub unsafe fn send_start(handle: u64, headers: &str, parts: *const Parts) -> Result {
    if !headers.is_empty() {
        add_headers(handle, headers, ADD_OR_REPLACE)?;
    }
    let (data, total) = match unsafe { parts.as_ref() } {
        Some(parts) => (
            unsafe { bytes(parts.data, parts.data_length) },
            parts.data_total.max(parts.data_length) as u64,
        ),
        None => (Vec::new(), 0),
    };
    let thing = find(handle)?;
    thing.request()?;
    let own = thing.clone();
    handles::run(handle, &thing, move || {
        let request = own.request()?;
        request.with(|exchange| exchange.start(handle, &own, request.flags, &data, total))?;
        Ok(1)
    })
    .map(|_| ())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpSendRequestExW(
    request: u64,
    parts: *const Parts,
    _out: *mut Parts,
    _flags: u32,
    _context: u64,
) -> i32 {
    unsafe {
        let headers = parts.as_ref().map_or(String::new(), |parts| {
            counted(parts.headers.cast(), parts.headers_length)
        });
        finish(send_start(request, &headers, parts))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetWriteFile(
    request: u64,
    data: *const u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    let data = unsafe { bytes(data, size) };
    let result = find(request).and_then(|thing| {
        let own = thing.clone();
        thing.request()?;
        handles::run(request, &thing, move || {
            own.request()?.with(|exchange| exchange.write(&data))?;
            Ok(1)
        })
    });
    if !done.is_null() {
        unsafe { *done = if result.is_ok() { size } else { 0 } };
    }
    finish(result.map(|_| ()))
}

#[unsafe(no_mangle)]
pub extern "system" fn HttpEndRequestW(request: u64, _out: u64, _flags: u32, _context: u64) -> i32 {
    let result = find(request).and_then(|thing| {
        let own = thing.clone();
        thing.request()?;
        handles::run(request, &thing, move || {
            let flags = own.request()?.flags;
            own.request()?
                .with(|exchange| exchange.finish(request, &own, flags))?;
            Ok(1)
        })
    });
    finish(result.map(|_| ()))
}

#[unsafe(no_mangle)]
pub extern "system" fn HttpEndRequestA(request: u64, out: u64, flags: u32, context: u64) -> i32 {
    HttpEndRequestW(request, out, flags, context)
}

// --- All at once ---

pub fn open_url(session: u64, url: &[u16], headers: &str, flags: u32, context: u64) -> Result<u64> {
    let place = crate::crack::Place::parse(url)?;
    let parent = find(session)?;
    if !matches!(parent.kind, Kind::Session) {
        return Err(error::INCORRECT_HANDLE_TYPE);
    }
    let server = Server {
        host: place.host,
        port: place.port,
        user: place.user,
    };
    let headers = headers.to_string();
    let own = parent.clone();
    // The notification that it is ready is given by the session itself, with the value from this
    // call.
    let before = context != 0 && parent.is_async && parent.callback().is_some();
    let job = move || {
        // The server is not given to anyone: it lives as long as the request does.
        let server = Arc::new(Thing::new(Kind::Server(server), Some(own), 0));
        let Kind::Server(place_of) = &server.kind else {
            return Err(error::INCORRECT_HANDLE_TYPE);
        };
        let mut exchange = Exchange::new(
            place.secure,
            place_of.host.clone(),
            place_of.port,
            "GET".into(),
            place.path,
        );
        exchange.user = place_of.user.clone();
        let kind = Kind::Request(Box::new(Request::new(flags, exchange)));
        let handle = handles::add(Thing::new(kind, Some(server.clone()), context));
        let result = add_headers(handle, &headers, ADD_OR_REPLACE).and_then(|()| {
            let thing = find(handle)?;
            thing
                .request()?
                .with(|exchange| exchange.send(handle, &thing, flags, &[]))
        });
        match result {
            Ok(()) => Ok(handle),
            Err(error) => {
                _ = handles::close(handle);
                Err(error)
            }
        }
    };
    if before {
        parent
            .context
            .store(context, core::sync::atomic::Ordering::Relaxed);
    }
    handles::run(session, &parent, job)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetOpenUrlW(
    session: u64,
    url: *const u16,
    headers: *const u16,
    length: u32,
    flags: u32,
    context: u64,
) -> u64 {
    unsafe {
        let headers = counted(headers, length);
        finish_handle(open_url(session, units(url), &headers, flags, context))
    }
}

// --- Leer ---

/// A pointer from the program that is filled in on another thread: it must last until the
/// notification.
struct Target(*mut u8, *mut u32);

unsafe fn read(handle: u64, target: *mut u8, size: u32, done: *mut u32) -> Result {
    let thing = find(handle)?;
    thing.request()?;
    if done.is_null() || target.is_null() && size > 0 {
        return Err(error::INVALID_PARAMETER);
    }
    unsafe { *done = 0 };
    let own = thing.clone();
    let place = Target(target, done);
    handles::run(handle, &thing, move || {
        let place = place;
        let data = own
            .request()?
            .with(|exchange| exchange.read(size as usize))?;
        // SAFETY: the caller guarantees it, and no more is read than what fits.
        unsafe {
            place.0.copy_from_nonoverlapping(data.as_ptr(), data.len());
            *place.1 = data.len() as u32;
        }
        Ok(1)
    })
    .map(|_| ())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetReadFile(
    request: u64,
    target: *mut u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    finish(unsafe { read(request, target, size, done) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetReadFileExW(
    request: u64,
    parts: *mut Parts,
    _flags: u32,
    _context: u64,
) -> i32 {
    unsafe {
        let Some(parts) = parts.as_mut() else {
            return finish(Err(error::INVALID_PARAMETER));
        };
        let size = parts.data_length;
        let done = &raw mut parts.data_length;
        finish(read(request, parts.data.cast_mut(), size, done))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetReadFileExA(
    request: u64,
    parts: *mut Parts,
    flags: u32,
    context: u64,
) -> i32 {
    unsafe { InternetReadFileExW(request, parts, flags, context) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetQueryDataAvailable(
    request: u64,
    count: *mut u32,
    _flags: u32,
    _context: u64,
) -> i32 {
    let result = find(request).and_then(|thing| {
        thing.request()?;
        let own = thing.clone();
        let place = Target(core::ptr::null_mut(), count);
        handles::run(request, &thing, move || {
            let place = place;
            let ready = own.request()?.with(Exchange::available)?;
            if !place.1.is_null() {
                // SAFETY: the caller guarantees it.
                unsafe { *place.1 = ready as u32 };
            }
            Ok(1)
        })
    });
    finish(result.map(|_| ()))
}

/// It is not possible to go back in what has already arrived.
#[unsafe(no_mangle)]
pub extern "system" fn InternetSetFilePointer(
    _request: u64,
    _distance: i32,
    _high: u64,
    _from: u32,
    _context: u64,
) -> u32 {
    const NO_BACKWARD: u32 = 12003;
    finish(Err(NO_BACKWARD));
    u32::MAX
}

// --- Asking about the response ---

/// The names of the headers that have a number (`HTTP_QUERY_*`).
const NAMES: [(u32, &str); 42] = [
    (0, "MIME-Version"),
    (1, "Content-Type"),
    (2, "Content-Transfer-Encoding"),
    (3, "Content-ID"),
    (4, "Content-Description"),
    (5, "Content-Length"),
    (6, "Content-Language"),
    (7, "Allow"),
    (8, "Public"),
    (9, "Date"),
    (10, "Expires"),
    (11, "Last-Modified"),
    (13, "URI"),
    (15, "Cost"),
    (17, "Pragma"),
    (24, "Accept"),
    (25, "Accept-Charset"),
    (26, "Accept-Encoding"),
    (27, "Accept-Language"),
    (28, "Authorization"),
    (29, "Content-Encoding"),
    (33, "Location"),
    (35, "Referer"),
    (36, "Retry-After"),
    (37, "Server"),
    (39, "User-Agent"),
    (40, "WWW-Authenticate"),
    (42, "Accept-Ranges"),
    (43, "Set-Cookie"),
    (44, "Cookie"),
    (47, "Age"),
    (49, "Cache-Control"),
    (50, "Content-Base"),
    (51, "Content-Location"),
    (52, "Content-MD5"),
    (53, "Content-Range"),
    (54, "ETag"),
    (55, "Host"),
    (62, "If-Range"),
    (64, "Transfer-Encoding"),
    (65, "Upgrade"),
    (67, "Vary"),
];

/// What is answered.
pub enum Answer {
    Text(String),
    /// With nulls in between.
    Lines(String),
    Number(u64, bool),
    Time(dates::SystemTime),
}

/// `custom` is the name of the header if it has no number.
pub fn query(handle: u64, what: u32, custom: &str, index: *mut u32) -> Result<Answer> {
    let thing = find(handle)?;
    let request = thing.request()?;
    request.with(|exchange| {
        let sent = match what & OF_REQUEST {
            0 => None,
            _ => Some(exchange.request_text(&thing, request.flags, None)),
        };
        answer(exchange, sent, what, custom, index)
    })
}

pub const OF_REQUEST: u32 = 0x8000_0000;

/// `sent` are the request headers, if they are what is being asked about.
pub fn answer(
    exchange: &Exchange,
    sent: Option<String>,
    what: u32,
    custom: &str,
    index: *mut u32,
) -> Result<Answer> {
    const NUMBER: u32 = 0x2000_0000;
    const TIME: u32 = 0x4000_0000;
    const NUMBER_64: u32 = 0x0800_0000;
    const VERSION: u32 = 18;
    const STATUS: u32 = 19;
    const STATUS_TEXT: u32 = 20;
    const RAW: u32 = 21;
    const RAW_LINES: u32 = 22;
    const VERB: u32 = 45;
    const CUSTOM: u32 = 65535;
    let level = what & 0xFFFF;
    let text = match level {
        VERSION => exchange.status_line.split(' ').next().unwrap_or("").into(),
        STATUS => exchange.status.to_string(),
        STATUS_TEXT => {
            let words = exchange.status_line.splitn(3, ' ').nth(2);
            words.unwrap_or("").into()
        }
        VERB => exchange.verb.clone(),
        RAW | RAW_LINES => {
            let end = if level == RAW { "\0" } else { "\r\n" };
            let text = match &sent {
                Some(sent) => sent.trim_end().replace("\r\n", end) + end,
                None => exchange.answer_text(end),
            };
            return Ok(match level {
                RAW => Answer::Lines(text),
                _ => Answer::Text(text + end),
            });
        }
        _ => {
            let name = match level {
                CUSTOM => custom,
                _ => {
                    let known = NAMES.iter().find(|(number, _)| *number == level);
                    known.ok_or(error::HEADER_NOT_FOUND)?.1
                }
            };
            let own;
            let headers = match &sent {
                Some(sent) => {
                    own = exchange::split_headers(sent);
                    &own
                }
                None => &exchange.answer,
            };
            // SAFETY: the caller guarantees it.
            let skipped = unsafe { index.as_ref() }.copied().unwrap_or(0);
            let mut found = headers
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case(name));
            let (_, value) = found.nth(skipped as usize).ok_or(error::HEADER_NOT_FOUND)?;
            if !index.is_null() {
                // SAFETY: same as above.
                unsafe { *index = skipped + 1 };
            }
            value.clone()
        }
    };
    let invalid = error::HEADER_NOT_FOUND;
    Ok(match () {
        _ if what & NUMBER_64 != 0 => Answer::Number(text.parse().map_err(|_| invalid)?, true),
        _ if what & NUMBER != 0 => Answer::Number(text.parse().map_err(|_| invalid)?, false),
        _ if what & TIME != 0 => Answer::Time(dates::parse_parts(&text).ok_or(invalid)?),
        _ => Answer::Text(text),
    })
}

/// Copies it and says how many bytes long it is: without the null if it fits, and with it if not.
/// `unit` is the size of each character.
pub unsafe fn give(answer: Answer, target: *mut u8, size: *mut u32, wide: bool) -> Result {
    let unit = if wide { 2 } else { 1 };
    let (bytes, ending) = match answer {
        Answer::Text(text) | Answer::Lines(text) => {
            let bytes: Vec<u8> = match wide {
                true => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
                false => text.into_bytes(),
            };
            (bytes, unit)
        }
        Answer::Number(number, true) => (number.to_le_bytes().to_vec(), 0),
        Answer::Number(number, false) => ((number as u32).to_le_bytes().to_vec(), 0),
        Answer::Time(time) => {
            // SAFETY: they are eight consecutive numbers.
            let bytes = unsafe { core::mem::transmute::<dates::SystemTime, [u8; 16]>(time) };
            (bytes.to_vec(), 0)
        }
    };
    if size.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    unsafe {
        if target.is_null() || (*size as usize) < bytes.len() + ending {
            *size = (bytes.len() + ending) as u32;
            return Err(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        target.add(bytes.len()).write_bytes(0, ending);
        *size = bytes.len() as u32;
    }
    Ok(())
}

/// If a header without a number is requested, its name comes where the answer goes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpQueryInfoW(
    request: u64,
    what: u32,
    target: *mut u8,
    size: *mut u32,
    index: *mut u32,
) -> i32 {
    const CUSTOM: u32 = 65535;
    unsafe {
        let name = match what & 0xFFFF {
            CUSTOM => text(target.cast()),
            _ => String::new(),
        };
        let answer = query(request, what, &name, index);
        finish(answer.and_then(|answer| give(answer, target, size, true)))
    }
}
