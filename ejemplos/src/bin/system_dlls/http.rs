//! `winhttp`, against a server that is in this same program.

use crate::{check, read, wide};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

#[link(name = "winhttp", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinHttpOpen(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        direct: *const u16,
        flags: u32,
    ) -> u64;
    fn WinHttpConnect(session: u64, host: *const u16, port: u16, reserved: u32) -> u64;
    fn WinHttpOpenRequest(
        server: u64,
        verb: *const u16,
        path: *const u16,
        version: *const u16,
        referrer: *const u16,
        accepted: *const *const u16,
        flags: u32,
    ) -> u64;
    fn WinHttpSendRequest(
        request: u64,
        headers: *const u16,
        length: u32,
        data: *const u8,
        size: u32,
        total: u32,
        context: u64,
    ) -> i32;
    fn WinHttpWriteData(request: u64, data: *const u8, size: u32, done: *mut u32) -> i32;
    fn WinHttpReceiveResponse(request: u64, reserved: u64) -> i32;
    fn WinHttpQueryHeaders(
        request: u64,
        what: u32,
        name: *const u16,
        target: *mut u8,
        size: *mut u32,
        index: *mut u32,
    ) -> i32;
    fn WinHttpQueryDataAvailable(request: u64, count: *mut u32) -> i32;
    fn WinHttpReadData(request: u64, target: *mut u8, size: u32, done: *mut u32) -> i32;
    fn WinHttpSetOption(handle: u64, what: u32, data: *const u32, size: u32) -> i32;
    fn WinHttpSetTimeouts(handle: u64, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    fn WinHttpSetStatusCallback(
        handle: u64,
        callback: Option<Callback>,
        wanted: u32,
        reserved: u64,
    ) -> u64;
    fn WinHttpCrackUrl(url: *const u16, length: u32, flags: u32, target: *mut Parts) -> i32;
    fn WinHttpGetIEProxyConfigForCurrentUser(target: *mut [u64; 4]) -> i32;
    fn WinHttpCloseHandle(handle: u64) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

#[link(name = "wininet", kind = "raw-dylib")]
unsafe extern "system" {
    fn InternetSetCookieW(url: *const u16, name: *const u16, data: *const u16) -> i32;
    fn InternetGetCookieW(
        url: *const u16,
        name: *const u16,
        target: *mut u16,
        size: *mut u32,
    ) -> i32;
}

type Callback = unsafe extern "system" fn(u64, u64, u32, *const u8, u32);

/// `URL_COMPONENTS`. A null text with a size asks for its place inside the address.
#[repr(C)]
struct Parts {
    size: u32,
    scheme: *const u16,
    scheme_size: u32,
    kind: i32,
    host: *const u16,
    host_size: u32,
    port: u16,
    user: *const u16,
    user_size: u32,
    password: *const u16,
    password_size: u32,
    path: *const u16,
    path_size: u32,
    extra: *const u16,
    extra_size: u32,
}

/// Answers, one connection at a time, until the program ends.
fn serve(listener: TcpListener) {
    for client in listener.incoming().flatten() {
        // A connection that is cut says nothing.
        _ = attend(client);
    }
}

fn attend(client: TcpStream) -> std::io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(client);
    loop {
        let mut first = String::new();
        if reader.read_line(&mut first)? == 0 {
            return Ok(());
        }
        let (mut size, mut cookie) = (0, String::new());
        loop {
            let mut line = String::new();
            reader.read_line(&mut line)?;
            let Some((name, value)) = line.trim_end().split_once(": ") else {
                break;
            };
            match name.to_ascii_lowercase().as_str() {
                "content-length" => size = value.parse().unwrap_or(0),
                "cookie" => cookie = value.into(),
                _ => {}
            }
        }
        let mut body = vec![0; size];
        reader.read_exact(&mut body)?;
        let place = first.split(' ').nth(1).unwrap_or("");
        let (status, headers, body) = match place {
            "/start" => (
                "302 Found",
                "Location: /next\r\nSet-Cookie: a=1\r\n",
                Vec::new(),
            ),
            "/next" => ("200 OK", "X-Prueba: sí\r\n", cookie.into_bytes()),
            "/echo" => ("200 OK", "", body),
            _ => ("404 Not Found", "", b"no".to_vec()),
        };
        let length = body.len();
        let mut answer =
            format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\n\r\n").into_bytes();
        answer.extend(body);
        reader.get_mut().write_all(&answer)?;
    }
}

unsafe fn open(server: u64, verb: &str, path: &str, flags: u32) -> u64 {
    let (verb, path) = (wide(verb), wide(path));
    unsafe {
        let (verb, path) = (verb.as_ptr(), path.as_ptr());
        WinHttpOpenRequest(server, verb, path, null(), null(), null(), flags)
    }
}

unsafe fn status(request: u64) -> u32 {
    const STATUS: u32 = 19 | 0x2000_0000;
    let (mut status, mut size) = ([0; 4], 4);
    unsafe {
        let target = status.as_mut_ptr();
        WinHttpQueryHeaders(request, STATUS, null(), target, &mut size, null_mut());
    }
    u32::from_le_bytes(status)
}

unsafe fn body(request: u64) -> String {
    let mut body = Vec::new();
    loop {
        let mut ready = 0;
        unsafe { WinHttpQueryDataAvailable(request, &mut ready) };
        if ready == 0 {
            return String::from_utf8_lossy(&body).into();
        }
        let (mut part, mut done) = (vec![0; ready as usize], 0);
        unsafe { WinHttpReadData(request, part.as_mut_ptr(), ready, &mut done) };
        body.extend(&part[..done as usize]);
    }
}

pub unsafe fn run() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(|| serve(listener));
    unsafe {
        address();
        waiting(port);
        notified(port);
        shared_cookies(port);
    }
}

unsafe fn address() {
    const BAD_SCHEME: u32 = 12006;
    unsafe {
        let url = wide("https://ejemplo.org:8443/una/ruta?con=esto");
        let mut parts: Parts = std::mem::zeroed();
        parts.size = size_of::<Parts>() as u32;
        (parts.host_size, parts.path_size, parts.extra_size) = (1, 1, 1);
        check(
            "dirección partida",
            WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts),
            1,
        );
        check("cifrada", (parts.kind, parts.port), (2, 8443));
        let host = std::slice::from_raw_parts(parts.host, parts.host_size as usize);
        check(
            "servidor",
            String::from_utf16_lossy(host),
            "ejemplo.org".into(),
        );
        check("consulta", read(parts.extra), "?con=esto".into());
        let url = wide("ftp://ejemplo.org/");
        // Otherwise it would copy to where it said before.
        (parts.host, parts.path, parts.extra) = (null(), null(), null());
        let done = WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts);
        check("de otra clase", (done, GetLastError()), (0, BAD_SCHEME));
        let mut proxy = [1; 4];
        let done = WinHttpGetIEProxyConfigForCurrentUser(&mut proxy);
        check("sin intermediario", (done, proxy), (1, [0; 4]));
    }
}

unsafe fn waiting(port: u16) {
    const CUSTOM: u32 = 65535;
    const REDIRECT_POLICY: u32 = 88;
    const HTTP2: u32 = 133;
    const INVALID_OPTION: u32 = 12009;
    const NOT_FOUND: u32 = 12150;
    const INVALID_HANDLE: u32 = 6;
    unsafe {
        let session = WinHttpOpen(wide("mi-os").as_ptr(), 1, null(), null(), 0);
        check(
            "esperas",
            WinHttpSetTimeouts(session, 0, 5000, 5000, 5000),
            1,
        );
        let server = WinHttpConnect(session, wide("127.0.0.1").as_ptr(), port, 0);
        let send = |request| {
            let sent = WinHttpSendRequest(request, null(), 0, null(), 0, 0, 0);
            (sent, WinHttpReceiveResponse(request, 0))
        };

        let request = open(server, "GET", "/start", 0);
        check("pedida", send(request), (1, 1));
        check("llevada a otra", status(request), 200);
        let (mut text, mut size) = ([0u16; 16], 32);
        let (name, target) = (wide("X-Prueba"), text.as_mut_ptr().cast());
        WinHttpQueryHeaders(
            request,
            CUSTOM,
            name.as_ptr(),
            target,
            &mut size,
            null_mut(),
        );
        check("cabecera", size > 0 && text[0] == b's' as u16, true);
        let name = wide("X-Nada");
        let done = WinHttpQueryHeaders(
            request,
            CUSTOM,
            name.as_ptr(),
            target,
            &mut size,
            null_mut(),
        );
        check(
            "cabecera que no está",
            (done, GetLastError()),
            (0, NOT_FOUND),
        );
        check("con su galleta", body(request), "a=1".into());
        WinHttpCloseHandle(request);

        let request = open(server, "GET", "/start", 0);
        check(
            "sin seguir",
            WinHttpSetOption(request, REDIRECT_POLICY, &0, 4),
            1,
        );
        send(request);
        check("se queda", status(request), 302);
        let done = WinHttpSetOption(request, HTTP2, &1, 4);
        check("sin HTTP/2", (done, GetLastError()), (0, INVALID_OPTION));
        WinHttpCloseHandle(request);

        let request = open(server, "POST", "/echo", 0);
        let data = b"uno y dos";
        let headers = wide("Content-Type: text/plain\r\n");
        WinHttpSendRequest(request, headers.as_ptr(), u32::MAX, data.as_ptr(), 3, 9, 0);
        let mut written = 0;
        WinHttpWriteData(request, data[3..].as_ptr(), 6, &mut written);
        check(
            "escrito en dos partes",
            (written, WinHttpReceiveResponse(request, 0)),
            (6, 1),
        );
        check("devuelto", body(request), "uno y dos".into());
        WinHttpCloseHandle(request);

        let request = open(server, "GET", "/nada", 0);
        send(request);
        check(
            "no está",
            (status(request), body(request)),
            (404, "no".into()),
        );
        WinHttpCloseHandle(server);
        WinHttpCloseHandle(session);
        // What it hung from is closed, but it is not.
        check("sigue abierta", status(request), 404);
        check("cerrada", WinHttpCloseHandle(request), 1);
        let again = (WinHttpCloseHandle(request), GetLastError());
        check("ya cerrada", again, (0, INVALID_HANDLE));
    }
}

/// What the callback was told, with the text of the read data.
type Event = (u32, u32, String);

unsafe extern "system" fn callback(
    _handle: u64,
    context: u64,
    what: u32,
    data: *const u8,
    size: u32,
) {
    const READ_COMPLETE: u32 = 0x8_0000;
    if context == 0 {
        return;
    }
    // SAFETY: the context is the channel, which lasts longer than the handles.
    let channel = unsafe { &*(context as *const Sender<Event>) };
    let (number, text) = unsafe {
        match what {
            READ_COMPLETE if size > 0 => {
                let bytes = std::slice::from_raw_parts(data, size as usize);
                (size, String::from_utf8_lossy(bytes).into())
            }
            _ if size == 4 => (data.cast::<u32>().read_unaligned(), String::new()),
            // `WINHTTP_ASYNC_RESULT`.
            _ if size == 16 => (data.add(8).cast::<u32>().read_unaligned(), String::new()),
            _ => (0, String::new()),
        }
    };
    _ = channel.send((what, number, text));
}

unsafe fn notified(port: u16) {
    const ASYNC: u32 = 0x1000_0000;
    const SEND_COMPLETE: u32 = 0x40_0000;
    const HEADERS_AVAILABLE: u32 = 0x2_0000;
    const DATA_AVAILABLE: u32 = 0x4_0000;
    const READ_COMPLETE: u32 = 0x8_0000;
    const REQUEST_ERROR: u32 = 0x20_0000;
    const HANDLE_CLOSING: u32 = 0x800;
    const WANTED: u32 = SEND_COMPLETE
        | HEADERS_AVAILABLE
        | DATA_AVAILABLE
        | READ_COMPLETE
        | REQUEST_ERROR
        | HANDLE_CLOSING;
    const CANNOT_CONNECT: u32 = 12029;
    let (sender, receiver): (Sender<Event>, Receiver<Event>) = channel();
    let next = || {
        receiver
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_default()
    };
    let context = &raw const sender as u64;
    unsafe {
        let session = WinHttpOpen(null(), 1, null(), null(), ASYNC);
        WinHttpSetStatusCallback(session, Some(callback), WANTED, 0);
        let server = WinHttpConnect(session, wide("127.0.0.1").as_ptr(), port, 0);
        let request = open(server, "GET", "/next", 0);
        let done = WinHttpSendRequest(request, null(), 0, null(), 0, 0, context);
        check("en otro hilo", (done, next().0), (1, SEND_COMPLETE));
        let done = WinHttpReceiveResponse(request, 0);
        check(
            "avisa de la respuesta",
            (done, next().0),
            (1, HEADERS_AVAILABLE),
        );
        check("la respuesta", status(request), 200);
        WinHttpQueryDataAvailable(request, null_mut());
        // The other session's cookies are not this one's.
        check(
            "sin galletas de otra",
            next(),
            (DATA_AVAILABLE, 0, String::new()),
        );
        WinHttpCloseHandle(request);
        check("avisa de que se cierra", next().0, HANDLE_CLOSING);

        let request = open(server, "POST", "/echo", 0);
        WinHttpSendRequest(request, null(), 0, b"hola".as_ptr(), 4, 4, context);
        next();
        WinHttpReceiveResponse(request, 0);
        next();
        let mut target = [0; 16];
        WinHttpReadData(request, target.as_mut_ptr(), 16, null_mut());
        check(
            "avisa de lo leído",
            next(),
            (READ_COMPLETE, 4, "hola".into()),
        );
        WinHttpCloseHandle(request);
        next();
        WinHttpCloseHandle(server);

        // Nobody listens there: whoever did has just left.
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let server = WinHttpConnect(session, wide("127.0.0.1").as_ptr(), port, 0);
        let request = open(server, "GET", "/", 0);
        WinHttpSendRequest(request, null(), 0, null(), 0, 0, context);
        let (what, error, _) = next();
        check(
            "avisa del error",
            (what, error),
            (REQUEST_ERROR, CANNOT_CONNECT),
        );
        WinHttpCloseHandle(request);
        next();
        WinHttpCloseHandle(server);
        WinHttpCloseHandle(session);
    }
}

/// Those of `wininet` are kept apart from those of each session of `winhttp`.
unsafe fn shared_cookies(port: u16) {
    unsafe {
        let url = wide("http://127.0.0.1/next");
        let (name, value) = (wide("b"), wide("2"));
        let done = InternetSetCookieW(url.as_ptr(), name.as_ptr(), value.as_ptr());
        let (mut text, mut size) = ([0; 32], 32);
        InternetGetCookieW(url.as_ptr(), null(), text.as_mut_ptr(), &mut size);
        check(
            "galleta de wininet",
            (done, read(text.as_ptr())),
            (1, "b=2".into()),
        );
        let session = WinHttpOpen(null(), 1, null(), null(), 0);
        let server = WinHttpConnect(session, wide("127.0.0.1").as_ptr(), port, 0);
        let request = open(server, "GET", "/next", 0);
        WinHttpSendRequest(request, null(), 0, null(), 0, 0, 0);
        WinHttpReceiveResponse(request, 0);
        check(
            "no llega a winhttp",
            (status(request), body(request)),
            (200, String::new()),
        );
        for handle in [request, server, session] {
            WinHttpCloseHandle(handle);
        }
    }
}

/// Needs Internet.
pub unsafe fn encrypted() {
    const SECURE: u32 = 0x80_0000;
    unsafe {
        let session = WinHttpOpen(wide("mi-os").as_ptr(), 1, null(), null(), 0);
        let server = WinHttpConnect(session, wide("example.org").as_ptr(), 443, 0);
        let request = open(server, "GET", "/", SECURE);
        let sent = WinHttpSendRequest(request, null(), 0, null(), 0, 0, 0);
        let received = WinHttpReceiveResponse(request, 0);
        check(
            "página cifrada",
            (sent, received, status(request)),
            (1, 1, 200),
        );
        check("entera", body(request).contains("Example Domain"), true);
        for handle in [request, server, session] {
            WinHttpCloseHandle(handle);
        }
    }
}
