//! `wininet` and `winhttp` through a proxy, which is in this same program.

use crate::{check, read, wide};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::ptr::null;
use std::sync::Mutex;

#[link(name = "wininet", kind = "raw-dylib")]
unsafe extern "system" {
    fn InternetOpenW(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> u64;
    fn InternetOpenUrlW(
        session: u64,
        url: *const u16,
        headers: *const u16,
        length: u32,
        flags: u32,
        context: u64,
    ) -> u64;
    fn InternetReadFile(request: u64, target: *mut u8, size: u32, done: *mut u32) -> i32;
    fn InternetCloseHandle(handle: u64) -> i32;
    fn InternetSetOptionW(handle: u64, what: u32, data: *const u8, size: u32) -> i32;
    fn InternetQueryOptionW(handle: u64, what: u32, target: *mut u8, size: *mut u32) -> i32;
    fn HttpQueryInfoW(
        request: u64,
        what: u32,
        target: *mut u8,
        size: *mut u32,
        index: *mut u32,
    ) -> i32;
}

#[link(name = "winhttp", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinHttpGetIEProxyConfigForCurrentUser(target: *mut [u64; 4]) -> i32;
    fn WinHttpOpen(
        agent: *const u16,
        access: u32,
        proxy: *const u16,
        bypass: *const u16,
        flags: u32,
    ) -> u64;
    fn WinHttpConnect(session: u64, host: *const u16, port: u16, reserved: u32) -> u64;
    fn WinHttpOpenRequest(
        server: u64,
        verb: *const u16,
        path: *const u16,
        version: *const u16,
        referrer: *const u16,
        accepted: *const u64,
        flags: u32,
    ) -> u64;
    fn WinHttpSetCredentials(
        request: u64,
        target: u32,
        scheme: u32,
        user: *const u16,
        password: *const u16,
        parameters: u64,
    ) -> i32;
    fn WinHttpSendRequest(
        request: u64,
        headers: *const u16,
        length: u32,
        data: *const u8,
        size: u32,
        total: u32,
        context: u64,
    ) -> i32;
    fn WinHttpReceiveResponse(request: u64, reserved: u64) -> i32;
    fn WinHttpCloseHandle(handle: u64) -> i32;
}

/// The first line and who asks, of each request the proxy has seen.
static SEEN: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn last() -> (String, String) {
    SEEN.lock().unwrap().last().cloned().unwrap_or_default()
}

/// Answers by itself the ones that are not encrypted. It only connects to other servers with
/// `connects`; without it, it asks who it is.
fn serve(listener: TcpListener, connects: bool) {
    for client in listener.incoming().flatten() {
        std::thread::spawn(move || attend(client, connects));
    }
}

fn attend(mut client: TcpStream, connects: bool) -> std::io::Result<()> {
    let mut reader = BufReader::new(client.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut who = String::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let Some((name, value)) = line.trim_end().split_once(": ") else {
            break;
        };
        if name.eq_ignore_ascii_case("Proxy-Authorization") {
            who = value.into();
        }
    }
    let first = first.trim_end().to_string();
    SEEN.lock().unwrap().push((first.clone(), who));
    let mut words = first.split(' ');
    let (verb, place) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    if verb != "CONNECT" {
        let text = format!("por el proxy a {place}");
        let size = text.len();
        return write!(
            client,
            "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\n\r\n{text}"
        );
    }
    if !connects {
        let line = "HTTP/1.1 407 Proxy Authentication Required";
        let how = "Proxy-Authenticate: Basic realm=\"casa\"";
        return write!(client, "{line}\r\n{how}\r\nContent-Length: 2\r\n\r\nno");
    }
    let mut server = TcpStream::connect(place)?;
    write!(client, "HTTP/1.1 200 Connection established\r\n\r\n")?;
    let (mut from, mut to) = (server.try_clone()?, client.try_clone()?);
    std::thread::spawn(move || std::io::copy(&mut from, &mut to));
    std::io::copy(&mut reader, &mut server)?;
    Ok(())
}

fn start(connects: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || serve(listener, connects));
    format!("127.0.0.1:{port}")
}

/// `INTERNET_PER_CONN_OPTION_LIST`.
#[repr(C)]
struct List {
    size: u32,
    connection: u64,
    count: u32,
    error: u32,
    all: *mut One,
}

const PER_CONNECTION: u32 = 75;

fn with_list<T>(all: &mut [One], work: impl FnOnce(*mut u8, u32) -> T) -> T {
    let size = size_of::<List>() as u32;
    let mut list = List {
        size,
        connection: 0,
        count: all.len() as u32,
        error: 0,
        all: all.as_mut_ptr(),
    };
    work((&raw mut list).cast(), size)
}

/// `INTERNET_PER_CONN_OPTION`.
#[repr(C)]
struct One {
    what: u32,
    value: u64,
}

/// What the settings window does.
fn choose(is_on: bool, server: &str, bypass: &str) -> bool {
    const CHANGED: u32 = 39;
    const REFRESH: u32 = 37;
    let (server, bypass) = (wide(server), wide(bypass));
    let one = |what, value| One { what, value };
    let mut all = [
        one(1, if is_on { 3 } else { 1 }),
        one(2, server.as_ptr() as u64),
        one(3, bypass.as_ptr() as u64),
    ];
    let done = with_list(&mut all, |list, size| unsafe {
        InternetSetOptionW(0, PER_CONNECTION, list, size)
    });
    unsafe {
        InternetSetOptionW(0, CHANGED, null(), 0);
        InternetSetOptionW(0, REFRESH, null(), 0);
    }
    done != 0
}

fn chosen() -> (u32, String, String) {
    let mut all = [1, 2, 3].map(|what| One { what, value: 0 });
    let mut room = size_of::<List>() as u32;
    with_list(&mut all, |list, _| unsafe {
        InternetQueryOptionW(0, PER_CONNECTION, list, &mut room)
    });
    let text = |at: usize| unsafe { read(all[at].value as *const u16) };
    (all[0].value as u32, text(1), text(2))
}

/// The code and what it brings.
fn get(url: &str, access: u32, server: &str) -> (u32, String) {
    const CODE_AS_NUMBER: u32 = 19 | 0x2000_0000;
    let (server, none) = (wide(server), wide(""));
    unsafe {
        let session = InternetOpenW(
            wide("prueba").as_ptr(),
            access,
            server.as_ptr(),
            none.as_ptr(),
            0,
        );
        let request = InternetOpenUrlW(session, wide(url).as_ptr(), null(), 0, 0, 0);
        if request == 0 {
            println!("{url}: {}", std::io::Error::last_os_error());
        }
        let (mut code, mut size) = (0u32, 4);
        let target = (&raw mut code).cast();
        let index = std::ptr::null_mut();
        HttpQueryInfoW(request, CODE_AS_NUMBER, target, &mut size, index);
        let mut text = Vec::new();
        loop {
            let (mut piece, mut done) = ([0; 1000], 0);
            let is_right = InternetReadFile(request, piece.as_mut_ptr(), 1000, &mut done);
            if is_right == 0 || done == 0 {
                break;
            }
            text.extend(&piece[..done as usize]);
        }
        InternetCloseHandle(session);
        (code, String::from_utf8_lossy(&text).into_owned())
    }
}

pub fn run() {
    let server = start(false);
    check("sin proxy al empezar", chosen().0, 1);
    check(
        "elegir el proxy",
        choose(true, &server, "*.casa;<local>"),
        true,
    );
    let expected = (3, server.clone(), "*.casa;<local>".to_string());
    check("el proxy elegido", chosen(), expected);
    let url = "http://fuera.test/uno?dos";
    let through = (200, format!("por el proxy a {url}"));
    check("wininet pasa por él", get(url, 0, ""), through.clone());
    check("y dice adónde", last().0, format!("GET {url} HTTP/1.1"));
    check("directo, no", get(url, 1, "").0, 0);
    let count = || SEEN.lock().unwrap().len();
    let before = count();
    check("una excepción", get("http://algo.casa/", 0, "").0, 0);
    check("los de aquí", get("http://servidor/", 0, "").0, 0);
    check("ninguno ha pasado", count(), before);

    let secure = get("https://fuera.test/", 0, "");
    check("cifrada y rechazada", secure, (407, "no".into()));
    check(
        "cómo lo pide",
        last().0,
        "CONNECT fuera.test:443 HTTP/1.1".into(),
    );

    unsafe {
        let mut config = [0u64; 4];
        WinHttpGetIEProxyConfigForCurrentUser(&mut config);
        let found = read(config[2] as *const u16);
        check("winhttp lo cuenta", found, server.clone());

        let none = null();
        let session = WinHttpOpen(wide("prueba").as_ptr(), 3, wide(&server).as_ptr(), none, 0);
        let host = WinHttpConnect(session, wide("otro.test").as_ptr(), 8080, 0);
        let path = wide("/tres");
        let request = WinHttpOpenRequest(host, none, path.as_ptr(), none, none, null(), 0);
        let (user, password) = (wide("ana"), wide("clave"));
        WinHttpSetCredentials(request, 1, 1, user.as_ptr(), password.as_ptr(), 0);
        let sent = WinHttpSendRequest(request, none, 0, null(), 0, 0, 0);
        let is_right = sent != 0 && WinHttpReceiveResponse(request, 0) != 0;
        check("winhttp pasa por el que se le dice", is_right, true);
        WinHttpCloseHandle(session);
    }
    let line = "GET http://otro.test:8080/tres HTTP/1.1".to_string();
    check("y se presenta", last(), (line, "Basic YW5hOmNsYXZl".into()));

    check("apagarlo", choose(false, &server, "*.casa;<local>"), true);
    check("se guarda para otra vez", chosen().1, server.clone());
    check("ya no pasa por él", get(url, 0, "").0, 0);
    check("salvo que se pida", get(url, 3, &server), through);
    choose(false, "", "");
}

pub fn online() {
    check(
        "cifrada sin proxy",
        get("https://example.org/", 1, "").0,
        200,
    );
    let server = start(true);
    let (code, text) = get("https://example.org/", 3, &server);
    check("cifrada por el proxy", code, 200);
    check("con su página", text.contains("Example Domain"), true);
    check(
        "ha pasado por él",
        last().0,
        "CONNECT example.org:443 HTTP/1.1".into(),
    );
}
