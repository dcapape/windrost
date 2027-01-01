//! The settings window is an app of `gestor`, which updates it. The system opens its own copy, and that
//! one opens the other while it is installed: without it, there are still settings.

use std::path::Path;
use std::process::Command;
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

const SYSTEM: &str = r"C:\Windows\configuracion.exe";
const FOLDER: &str = r"C:\Program Files\Gestor\configuracion";
const COMMAND: &str = r"C:\Program Files\Gestor\bin\configuracion.exe";
const GESTOR: &str = r"C:\Windows\System32\gestor.exe";

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn GetWindowThreadProcessId(window: usize, process: *mut u32) -> u32;
    fn IsWindowVisible(window: usize) -> i32;
    fn PostMessageW(window: usize, message: u32, w: usize, l: usize) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        window: usize,
        verb: *const u16,
        file: *const u16,
        arguments: *const u16,
        folder: *const u16,
        show: i32,
    ) -> isize;
}

unsafe extern "system" {
    fn CloseHandle(handle: usize) -> i32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> usize;
    fn QueryFullProcessImageNameW(
        process: usize,
        flags: u32,
        path: *mut u16,
        size: *mut u32,
    ) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn window() -> Option<usize> {
    // SAFETY: the class ends in zero.
    unsafe {
        let window = FindWindowW(wide("WindrostSettings").as_ptr(), null());
        (window != 0 && IsWindowVisible(window) != 0).then_some(window)
    }
}

fn wait(what: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if what() {
            return true;
        }
        sleep(Duration::from_millis(50));
    }
    false
}

/// The program that the window belongs to.
fn owner(window: usize) -> String {
    const LIMITED_INFORMATION: u32 = 0x1000;
    let (mut id, mut path, mut size) = (0, [0; 260], 260);
    // SAFETY: the pointers are valid during the calls, and `size` is that of `path`.
    unsafe {
        GetWindowThreadProcessId(window, &mut id);
        let process = OpenProcess(LIMITED_INFORMATION, 0, id);
        if QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size) == 0 {
            size = 0;
        }
        CloseHandle(process);
    }
    String::from_utf16_lossy(&path[..size as usize])
}

/// Says which program shows the window, and closes it.
fn show(how: &str) {
    const CLOSE: u32 = 0x10;
    wait(|| window().is_some());
    let Some(open) = window() else {
        return println!("{how}: no se abre");
    };
    println!("{how}: {}", owner(open));
    // SAFETY: only numbers are given.
    unsafe { PostMessageW(open, CLOSE, 0, 0) };
    if !wait(|| window().is_none()) {
        println!("{how}: no se cierra");
    }
}

fn open_all(when: &str) {
    Command::new(SYSTEM).arg("red").spawn().expect("no se abre");
    show(&format!("{when}, el programa"));
    let page = wide("ms-settings:about");
    // SAFETY: the text ends in zero.
    unsafe { ShellExecuteW(0, null(), page.as_ptr(), null(), null(), 1) };
    show(&format!("{when}, ms-settings"));
}

fn main() {
    open_all("instalada");
    Command::new(COMMAND).spawn().expect("no se abre");
    show("instalada, la orden");
    let removed = Command::new(GESTOR)
        .args(["remove", "configuracion"])
        .status();
    println!("quitada: {:?}", removed.map(|status| status.code()));
    let left = [FOLDER, COMMAND].map(|path| Path::new(path).exists());
    println!("queda algo: {left:?}");
    open_all("quitada");
}
