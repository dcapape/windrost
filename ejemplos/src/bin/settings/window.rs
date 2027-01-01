//! What the tests of the settings window do with it: finding its controls and pressing them.

#![allow(dead_code)]

use std::error::Error;
use std::process::{Child, Command};
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

pub type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

// That of `C:\Windows` opens this one and ends, so it could not be closed from here.
const PROGRAM: &str = r"C:\Program Files\Gestor\configuracion\configuracion.exe";
const CLASS: &str = "WindrostSettings";
const CORNER: (i32, i32) = (34, 27);

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn GetClientRect(window: usize, area: *mut i32) -> i32;
    fn IsWindow(window: usize) -> i32;
    fn FindWindowExW(parent: usize, after: usize, class: *const u16, title: *const u16) -> usize;
    fn IsWindowVisible(window: usize) -> i32;
    fn PostMessageW(window: usize, message: u32, w: usize, l: usize) -> i32;
    fn SendMessageW(window: usize, message: u32, w: usize, l: usize) -> isize;
    fn SetWindowPos(
        window: usize,
        after: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn window() -> Option<usize> {
    unsafe {
        let window = FindWindowW(wide(CLASS).as_ptr(), null());
        (window != 0 && IsWindowVisible(window) != 0).then_some(window)
    }
}

/// The controls of the window, in order, with what they say.
pub fn controls() -> Vec<(usize, String)> {
    const GET_TEXT: u32 = 0xD;
    let Some(window) = window() else {
        return Vec::new();
    };
    let mut all = Vec::new();
    let mut control = 0;
    loop {
        let mut text = [0; 256];
        let size = unsafe {
            let last = control;
            control = FindWindowExW(window, last, null(), null());
            if control == 0 {
                if last == 0 || IsWindow(last) != 0 {
                    return all;
                }
                // The page was being changed: what comes after one that is gone is not known.
                all.clear();
                continue;
            }
            SendMessageW(control, GET_TEXT, text.len(), text.as_mut_ptr() as usize)
        };
        let text = String::from_utf16_lossy(&text[..size.max(0) as usize]);
        all.push((control, text));
    }
}

/// What the title of the page says. Before it there are the box to search and the tree.
pub fn title() -> String {
    controls().get(2).cloned().unwrap_or_default().1
}

/// The control that comes that many places after the one that says that.
pub fn after(name: &str, places: usize) -> (usize, String) {
    let all = controls();
    let at = all.iter().position(|(_, text)| text == name);
    at.and_then(|at| all.get(at + places).cloned())
        .unwrap_or_default()
}

pub fn is_checked(name: &str, places: usize) -> bool {
    const GET_CHECK: u32 = 0xF0;
    unsafe { SendMessageW(after(name, places).0, GET_CHECK, 0, 0) != 0 }
}

pub fn press(control: usize) {
    const CLICK: u32 = 0xF5;
    unsafe { SendMessageW(control, CLICK, 0, 0) };
}

/// With the mouse, from one place to another in several steps.
pub fn drag(slider: usize, from: i32, to: i32) {
    const DOWN: u32 = 0x201;
    const MOVE: u32 = 0x200;
    const UP: u32 = 0x202;
    assert_ne!(slider, 0, "there is no slider");
    let point = |x: i32| (13 << 16 | x) as usize;
    unsafe {
        PostMessageW(slider, DOWN, 1, point(from));
        for step in 1..=10 {
            sleep(Duration::from_millis(20));
            PostMessageW(slider, MOVE, 1, point(from + (to - from) * step / 10));
        }
        PostMessageW(slider, UP, 0, point(to));
    }
    sleep(Duration::from_millis(100));
}

pub fn wait(what: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(12) {
        if what() {
            return true;
        }
        sleep(Duration::from_millis(20));
    }
    false
}

pub fn open(page: &str, title: &str) -> Result<Child> {
    const NO_SIZE_OR_ORDER: u32 = 0x1 | 0x4;
    let child = Command::new(PROGRAM).arg(page).spawn()?;
    if !wait(|| self::title() == title) {
        return Err(format!("no se abre {title}").into());
    }
    let window = window().unwrap_or_default();
    unsafe { SetWindowPos(window, 0, CORNER.0, CORNER.1, 0, 0, NO_SIZE_OR_ORDER) };
    Ok(child)
}

pub fn power(how: &str) -> Result {
    Command::new(r"C:\Windows\System32\shutdown.exe")
        .args([how, "/t", "0"])
        .status()?;
    sleep(Duration::from_secs(60));
    Err("no se apaga".into())
}

/// A list: its name, and its number inside the window.
pub type List = (&'static str, u16);

/// Chooses a row of a list, as if with the mouse.
pub fn choose((name, id): List, row: usize) {
    const SELECT: u32 = 0x14E;
    const COMMAND: u32 = 0x111;
    const SELECTION_CHANGED: usize = 1;
    wait(|| after(name, 1).0 != 0);
    let list = after(name, 1).0;
    // What a person does waits in the queue of the window, but not these messages.
    sleep(Duration::from_millis(50));
    unsafe {
        SendMessageW(list, SELECT, row, 0);
        let window = window().unwrap_or_default();
        SendMessageW(
            window,
            COMMAND,
            SELECTION_CHANGED << 16 | usize::from(id),
            list,
        );
    }
}

/// Presses a tile of a grid with the mouse: that many places after the one that says that.
pub fn press_tile(name: &str, places: usize, tile: usize) {
    const DOWN: u32 = 0x201;
    const UP: u32 = 0x202;
    const SPACING: u32 = 0x1033;
    wait(|| after(name, places).0 != 0);
    let grid = after(name, places).0;
    let mut area = [0; 4];
    unsafe {
        let cell = SendMessageW(grid, SPACING, 0, 0) as usize;
        let (width, height) = (cell & 0xFFFF, cell >> 16 & 0xFFFF);
        GetClientRect(grid, area.as_mut_ptr());
        let columns = (area[2] as usize / width.max(1)).max(1);
        let x = tile % columns * width + width / 2;
        let y = tile / columns * height + 20;
        PostMessageW(grid, DOWN, 1, y << 16 | x);
        PostMessageW(grid, UP, 0, y << 16 | x);
    }
}

/// How many tiles a grid has.
pub fn tiles(name: &str, places: usize) -> isize {
    const COUNT: u32 = 0x1004;
    unsafe { SendMessageW(after(name, places).0, COUNT, 0, 0) }
}

/// How many rows a list has.
pub fn rows(name: &str) -> isize {
    const COUNT: u32 = 0x146;
    unsafe { SendMessageW(after(name, 1).0, COUNT, 0, 0) }
}

/// The row of a list that says that. It stays selected, but the window does not know yet.
pub fn row_of(name: &str, text: &str) -> Option<usize> {
    const SELECT: u32 = 0x14E;
    let list = after(name, 1).0;
    (0..rows(name).max(0) as usize).find(|&row| {
        unsafe { SendMessageW(list, SELECT, row, 0) };
        after(name, 1).1 == text
    })
}
