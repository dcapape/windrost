//! Memory shared by two processes: with a name, and that of a file that both have open.

use crate::own::check;
use crate::{done, wide};
use std::process::Command;
use std::ptr::null;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const NAME: &str = r"Local\completas-compartida";
const PATH: &str = r"C:\compartido.dat";
const SIZE: usize = 0x3_0000;
/// Where a view that does not show the first part starts.
const SECOND: usize = 0x2_0000;
const READ_WRITE: u32 = 4;
const ALL: u32 = 0xF001F;
const COPY: u32 = 1;
const READ: u32 = 4;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFileMappingW(
        file: u64,
        security: u64,
        protection: u32,
        high: u32,
        low: u32,
        name: *const u16,
    ) -> u64;
    fn OpenFileMappingW(access: u32, inherits: i32, name: *const u16) -> u64;
    fn MapViewOfFile(mapping: u64, access: u32, high: u32, low: u32, size: usize) -> *mut u8;
    fn UnmapViewOfFile(view: *const u8) -> i32;
    fn FlushViewOfFile(view: *const u8, size: usize) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn CloseHandle(handle: u64) -> i32;
    fn GetLastError() -> u32;
    fn GlobalAddAtomW(name: *const u16) -> u16;
    fn GlobalDeleteAtom(atom: u16) -> u16;
    fn GlobalFindAtomW(name: *const u16) -> u16;
    fn GlobalGetAtomNameW(atom: u16, target: *mut u16, size: i32) -> u32;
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

const ATOM: &str = "mi-os átomo compartido";
const ANSWER: &str = "mi-os respuesta";
const SITE: &str = "http://galletas.test/carpeta/pagina";

fn cookies() -> String {
    let mut text = [0u16; 200];
    let mut size = 200;
    let url = wide(SITE);
    unsafe {
        match InternetGetCookieW(url.as_ptr(), null(), text.as_mut_ptr(), &mut size) {
            0 => format!("error {}", GetLastError()),
            _ => String::from_utf16_lossy(&text[..size as usize - 1]),
        }
    }
}

fn set_cookie(name: &str, data: &str) -> i32 {
    let (url, name, data) = (wide(SITE), wide(name), wide(data));
    unsafe { InternetSetCookieW(url.as_ptr(), name.as_ptr(), data.as_ptr()) }
}

/// The other process of `kept`: sees what the first one left, and leaves something else.
pub fn keep(atom: u16) {
    let mut name = [0u16; 60];
    unsafe {
        let count = GlobalGetAtomNameW(atom, name.as_mut_ptr(), 60) as usize;
        check(
            "el átomo del otro",
            String::from_utf16_lossy(&name[..count]),
            ATOM.into(),
        );
        check("se encuentra", GlobalFindAtomW(wide(ATOM).as_ptr()), atom);
        GlobalDeleteAtom(atom);
        GlobalAddAtomW(wide(ANSWER).as_ptr());
    }
    check("solo las guardadas", cookies(), "dura=mucho".into());
    set_cookie("otra", "más; expires=Fri, 01 Jan 2100 00:00:00 GMT");
    set_cookie("dura", "x; max-age=0");
    if crate::own::has_failed() {
        std::process::exit(1);
    }
}

/// Global atoms and saved cookies are for all programs.
fn kept() {
    unsafe {
        let atom = GlobalAddAtomW(wide(ATOM).as_ptr());
        set_cookie("dura", "mucho; expires=Fri, 01 Jan 2100 00:00:00 GMT");
        set_cookie("breve", "poco");
        check("las dos", cookies(), "dura=mucho; breve=poco".into());
        let program = std::env::current_exe().unwrap();
        let status = Command::new(program)
            .args(["keep", &atom.to_string()])
            .status();
        check("lo ve otro programa", status.unwrap().code(), Some(0));
        check("átomo borrado", GlobalFindAtomW(wide(ATOM).as_ptr()), 0);
        let answer = GlobalFindAtomW(wide(ANSWER).as_ptr());
        check("el que ha puesto", answer >= 0xC000, true);
        GlobalDeleteAtom(answer);
        check(
            "lo que ha cambiado",
            cookies(),
            "breve=poco; otra=más".into(),
        );
        set_cookie("otra", "x; max-age=0");
    }
}

unsafe fn open_file() -> u64 {
    const READ_AND_WRITE: u32 = 0xC000_0000;
    const OPEN_EXISTING: u32 = 3;
    unsafe {
        CreateFileW(
            wide(PATH).as_ptr(),
            READ_AND_WRITE,
            7,
            0,
            OPEN_EXISTING,
            0,
            0,
        )
    }
}

/// Waits for the other process to put that number at the beginning of the view.
unsafe fn wait(view: *mut u8, turn: u32) -> bool {
    let place = unsafe { AtomicU32::from_ptr(view.cast()) };
    let start = Instant::now();
    while place.load(Ordering::Acquire) != turn {
        if start.elapsed() > Duration::from_secs(20) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

unsafe fn pass(view: *mut u8, turn: u32) {
    unsafe { AtomicU32::from_ptr(view.cast()).store(turn, Ordering::Release) };
}

unsafe fn text<'a>(place: *const u8, size: usize) -> &'a [u8] {
    unsafe { std::slice::from_raw_parts(place, size) }
}

unsafe fn put(place: *mut u8, text: &[u8]) {
    unsafe { place.copy_from_nonoverlapping(text.as_ptr(), text.len()) };
}

/// The other process. It exits with the number of the first thing that goes wrong.
pub fn child() -> i32 {
    unsafe {
        let mapping = OpenFileMappingW(ALL, 0, wide(NAME).as_ptr());
        let view = MapViewOfFile(mapping, ALL, 0, 0, 0);
        if view.is_null() {
            return 1;
        }
        // The view is enough for it to stay there.
        CloseHandle(mapping);
        if text(view.add(SECOND), 5) != b"padre" {
            return 2;
        }
        let file = open_file();
        let mapped = CreateFileMappingW(file, 0, READ_WRITE, 0, 0, null());
        let other = MapViewOfFile(mapped, ALL, 0, 0, 0);
        if other.is_null() || text(other, 6) != b"XXXXXX" {
            return 3;
        }
        put(view.add(SECOND), b"hijo!");
        put(other.add(8), b"hijo");
        pass(view, 1);
        // Both are still alive: what the parent writes now is seen without opening anything again.
        if !wait(view, 2) {
            return 4;
        }
        if text(view.add(SECOND), 5) != b"vuelt" || text(other.add(12), 5) != b"padre" {
            return 5;
        }
        UnmapViewOfFile(other);
        CloseHandle(mapped);
        CloseHandle(file);
        // The named one is left without being removed, as if the process ended badly.
        7
    }
}

pub fn run() {
    kept();
    unsafe {
        let name = wide(NAME);
        let mapping = CreateFileMappingW(u64::MAX, 0, READ_WRITE, 0, SIZE as u32, name.as_ptr());
        check(
            "memoria con nombre",
            (mapping != 0, GetLastError()),
            (true, 0),
        );
        let again = CreateFileMappingW(u64::MAX, 0, READ_WRITE, 0, SIZE as u32, name.as_ptr());
        check("ya existe", (again != 0, GetLastError()), (true, 183));
        CloseHandle(again);

        let view = MapViewOfFile(mapping, ALL, 0, 0, 0);
        check(
            "empieza a cero",
            text(view, SIZE).iter().all(|&byte| byte == 0),
            true,
        );
        let second = MapViewOfFile(mapping, READ, 0, SECOND as u32, 0);
        let own = MapViewOfFile(mapping, COPY, 0, SECOND as u32, 0);
        put(view.add(SECOND), b"padre");
        check("dos vistas", text(second, 5), b"padre");
        check("la que copia", text(own, 5), b"padre");
        put(own, b"nadie");
        check("no la ve nadie", text(second, 5), b"padre");
        let odd = MapViewOfFile(mapping, READ, 0, 0x1000, 0);
        check(
            "mal colocada",
            (odd.is_null(), GetLastError()),
            (true, 1132),
        );
        let long = MapViewOfFile(mapping, READ, 0, 0, SIZE + 0x1000);
        check(
            "demasiado larga",
            (long.is_null(), GetLastError()),
            (true, 5),
        );

        std::fs::write(PATH, [b'X'; 40]).unwrap();
        let file = open_file();
        let mapped = CreateFileMappingW(file, 0, READ_WRITE, 0, 0, null());
        let other = MapViewOfFile(mapped, ALL, 0, 0, 0);
        check("la de un archivo", text(other, 6), b"XXXXXX");

        let program = std::env::current_exe().unwrap();
        let mut process = Command::new(program).arg("share").spawn().unwrap();
        check("el otro proceso contesta", wait(view, 1), true);
        check("lo que escribe", text(second, 5), b"hijo!");
        check("y en el archivo", text(other.add(8), 4), b"hijo");
        put(view.add(SECOND), b"vuelta");
        put(other.add(12), b"padre");
        pass(view, 2);
        check("lo que ve", process.wait().unwrap().code(), Some(7));
        check("sigue aquí", text(second, 6), b"vuelta");
        check("la copia no cambia", text(own, 5), b"nadie");

        // Reading the file gives the same even if it has not been saved yet.
        put(other.add(17), b"fin");
        let now = std::fs::read(PATH).unwrap();
        check("leído a la vez", &now[8..20], b"hijopadrefin");
        check("guardarlo", done(FlushViewOfFile(other, 0)), Ok(()));
        for view in [other, own, second, view] {
            check("quitar una vista", done(UnmapViewOfFile(view)), Ok(()));
        }
        CloseHandle(mapped);
        CloseHandle(file);
        CloseHandle(mapping);
        let now = std::fs::read(PATH).unwrap();
        check(
            "lo guardado",
            (now.len(), &now[6..22]),
            (40, b"XXhijopadrefinXX"),
        );
        let gone = OpenFileMappingW(ALL, 0, name.as_ptr());
        check("sin nadie, no queda", (gone, GetLastError()), (0, 2));
        std::fs::remove_file(PATH).unwrap();
    }
}
