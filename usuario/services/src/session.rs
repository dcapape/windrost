//! Locking the computer, and telling whoever wants to know what happens with the session. There is
//! only one session, and its user has no password: as in Windows then, it is unlocked with a key or
//! a click.
//!
//! The window goes above all the others, and the kernel only lets the keyboard and the mouse reach
//! the windows of a program of this level while one is seen.

use crate::{events, manager, tasks};
use comun::nt::SESSION;
use ordenes::either;
use ordenes::events::{SECURITY, level, messages::AUDITING};
use ordenes::line::wide;
use ordenes::manager::Answer;
use ordenes::tasks::definition::Change;
use ordenes::tasks::time::{parts, week_day};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

struct State {
    is_locked: bool,
    is_disconnected: bool,
    /// Those that want to be told.
    windows: Vec<usize>,
}

static STATE: Mutex<State> = Mutex::new(State {
    is_locked: false,
    is_disconnected: false,
    windows: Vec::new(),
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn is_locked() -> (bool, bool) {
    let state = state();
    (state.is_locked, state.is_disconnected)
}

pub fn listen(window: usize, is_added: bool) {
    let mut state = state();
    state.windows.retain(|other| *other != window);
    if is_added {
        state.windows.push(window);
    }
}

fn tell(change: Change) {
    const SESSION_CHANGE: u32 = 0x2B1;
    let windows = {
        let mut state = state();
        // SAFETY: if they are no longer there, it says so.
        state
            .windows
            .retain(|window| unsafe { IsWindow(*window) } != 0);
        state.windows.clone()
    };
    for window in windows {
        // SAFETY: the same.
        unsafe { PostMessageW(window, SESSION_CHANGE, change as usize, SESSION as isize) };
    }
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "usuario".into());
    let id = match change {
        Change::Lock => 4800,
        Change::Unlock => 4801,
        _ => 0,
    };
    if id != 0 {
        let data = [("TargetUserName", user.as_str()), ("SessionId", "1")];
        events::log(SECURITY, AUDITING, id, level::INFORMATION, &data);
    }
    manager::session_changed(change as u32);
    tasks::session_changed(change);
}

/// Returns before the window is there, as in Windows.
pub fn lock(is_disconnected: bool) -> Answer {
    {
        let mut state = state();
        if state.is_locked {
            return Ok(());
        }
        (state.is_locked, state.is_disconnected) = (true, is_disconnected);
    }
    thread::spawn(move || {
        if is_disconnected {
            tell(Change::Disconnect);
        }
        tell(Change::Lock);
        show();
        {
            let mut state = state();
            (state.is_locked, state.is_disconnected) = (false, false);
        }
        if is_disconnected {
            tell(Change::Connect);
        }
        tell(Change::Unlock);
    });
    Ok(())
}

/// Windows and L. It does not end.
pub fn watch() {
    const HOT_KEY: u32 = 0x312;
    const WITH_WINDOWS: u32 = 8;
    let mut message = Message::default();
    // SAFETY: the pointer is valid during the calls.
    unsafe {
        RegisterHotKey(0, 1, WITH_WINDOWS, b'L' as u32);
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            if message.kind == HOT_KEY {
                _ = lock(false);
            }
        }
    }
}

// --- The window ---

#[repr(C)]
#[derive(Default)]
struct Message {
    window: usize,
    kind: u32,
    rest: [usize; 5],
}

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(usize, u32, usize, usize) -> isize,
    extra: [i32; 2],
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu: usize,
    name: *const u16,
}

type Rect = [i32; 4];

#[link(name = "user32")]
unsafe extern "system" {
    fn BeginPaint(window: usize, paint: *mut [usize; 9]) -> usize;
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        owner: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    fn DefWindowProcW(window: usize, message: u32, first: usize, second: usize) -> isize;
    fn DestroyWindow(window: usize) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn DrawTextW(target: usize, text: *const u16, count: i32, area: *mut Rect, how: u32) -> i32;
    fn EndPaint(window: usize, paint: *const [usize; 9]) -> i32;
    fn FillRect(target: usize, area: *const Rect, brush: usize) -> i32;
    fn GetClientRect(window: usize, area: *mut Rect) -> i32;
    fn GetMessageW(message: *mut Message, window: usize, first: u32, last: u32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn InvalidateRect(window: usize, area: usize, erases: i32) -> i32;
    fn IsWindow(window: usize) -> i32;
    fn LoadCursorW(instance: usize, name: usize) -> usize;
    fn PostMessageW(window: usize, message: u32, first: usize, second: isize) -> i32;
    fn PostQuitMessage(code: i32);
    fn RegisterClassW(class: *const Class) -> u16;
    fn RegisterHotKey(window: usize, id: i32, with: u32, key: u32) -> i32;
    fn SetFocus(window: usize) -> usize;
    fn SetForegroundWindow(window: usize) -> i32;
    fn SetTimer(window: usize, id: usize, every: u32, function: usize) -> usize;
    fn ShowWindow(window: usize, how: i32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        precision: u32,
        clip: u32,
        quality: u32,
        family: u32,
        name: *const u16,
    ) -> usize;
    fn CreateSolidBrush(color: u32) -> usize;
    fn DeleteObject(object: usize) -> i32;
    fn SelectObject(target: usize, object: usize) -> usize;
    fn SetBkMode(target: usize, mode: i32) -> i32;
    fn SetTextColor(target: usize, color: u32) -> u32;
}

fn date_text(date: i64) -> String {
    let [_, month, day, ..] = parts(date);
    let week = week_day(date.div_euclid(ordenes::tasks::time::DAY)) as usize;
    either!(
        {
            let week = [
                "domingo",
                "lunes",
                "martes",
                "miércoles",
                "jueves",
                "viernes",
                "sábado",
            ][week];
            let month = [
                "enero",
                "febrero",
                "marzo",
                "abril",
                "mayo",
                "junio",
                "julio",
                "agosto",
                "septiembre",
                "octubre",
                "noviembre",
                "diciembre",
            ][month as usize - 1];
            format!("{week}, {day} de {month}")
        },
        {
            let week = ordenes::tasks::definition::WEEK[week];
            let month = ordenes::tasks::definition::MONTHS[month as usize - 1];
            format!("{week}, {month} {day}")
        }
    )
}

unsafe fn paint(window: usize) {
    const TRANSPARENT: i32 = 1;
    const BLUE: u32 = 0x50_2810;
    const WHITE: u32 = 0xFF_FFFF;
    /// In the middle, in one line, without looking for `&`.
    const CENTRED: u32 = 0x1 | 0x20 | 0x800;
    let now = ordenes::tasks::now();
    let [_, _, _, hour, minute, _] = parts(now);
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "usuario".into());
    let hint = either!(
        "Pulsa una tecla o haz clic para entrar",
        "Press a key or click to sign in"
    );
    let face = wide("Segoe UI");
    // SAFETY: the pointers are valid during the calls, and what is created is deleted.
    unsafe {
        let (mut data, mut area) = ([0; 9], [0; 4]);
        let target = BeginPaint(window, &mut data);
        GetClientRect(window, &mut area);
        let brush = CreateSolidBrush(BLUE);
        FillRect(target, &area, brush);
        DeleteObject(brush);
        SetBkMode(target, TRANSPARENT);
        SetTextColor(target, WHITE);
        let height = area[3];
        // What it says, the size of its letters and where it starts, in thousandths.
        let lines = [
            (format!("{hour:02}:{minute:02}"), 130, 200),
            (date_text(now), 40, 350),
            (user, 45, 600),
            (hint.to_owned(), 25, 690),
        ];
        for (text, size, top) in lines {
            let size = height * size / 1000;
            let font = CreateFontW(-size, 0, 0, 0, 300, 0, 0, 0, 1, 0, 0, 0, 0, face.as_ptr());
            let before = SelectObject(target, font);
            let text = wide(&text);
            let top = height * top / 1000;
            let mut line = [0, top, area[2], top + size * 2];
            DrawTextW(target, text.as_ptr(), -1, &mut line, CENTRED);
            SelectObject(target, before);
            DeleteObject(font);
        }
        EndPaint(window, &data);
    }
}

unsafe extern "system" fn procedure(
    window: usize,
    message: u32,
    first: usize,
    second: usize,
) -> isize {
    const DESTROY: u32 = 2;
    const PAINT: u32 = 0xF;
    const CLOSE: u32 = 0x10;
    const ERASE: u32 = 0x14;
    const KEY: u32 = 0x100;
    const SYSTEM_KEY: u32 = 0x104;
    const TIMER: u32 = 0x113;
    const CLICK: u32 = 0x201;
    // Those with which it was locked may still be coming.
    const ALONE: [usize; 9] = [0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3];
    const IS_REPEATED: usize = 1 << 30;
    // SAFETY: they are those that it has received.
    unsafe {
        match message {
            PAINT => paint(window),
            ERASE => return 1,
            TIMER => _ = InvalidateRect(window, 0, 0),
            KEY | SYSTEM_KEY if ALONE.contains(&first) || second & IS_REPEATED != 0 => {}
            KEY | CLICK => _ = DestroyWindow(window),
            // Nor with Alt and F4.
            CLOSE | SYSTEM_KEY => {}
            DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, first, second),
        }
    }
    0
}

/// Until it is unlocked. Without a screen it is at once.
fn show() {
    const TOPMOST: u32 = 8;
    const TOOL: u32 = 0x80;
    const POPUP: u32 = 0x8000_0000;
    const ARROW: usize = 32512;
    const SHOW: i32 = 5;
    const VIRTUAL_SCREEN: [i32; 4] = [76, 77, 78, 79];
    ordenes::language::follow_user();
    let name = wide("mi-os lock");
    let mut message = Message::default();
    // SAFETY: the pointers are valid during the calls. Registering it again does nothing.
    unsafe {
        RegisterClassW(&Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: 0,
            icon: 0,
            cursor: LoadCursorW(0, ARROW),
            background: 0,
            menu: 0,
            name: name.as_ptr(),
        });
        let [x, y, width, height] = VIRTUAL_SCREEN.map(|index| GetSystemMetrics(index));
        let (class, title) = (name.as_ptr(), name.as_ptr());
        let window = CreateWindowExW(
            TOPMOST | TOOL,
            class,
            title,
            POPUP,
            x,
            y,
            width,
            height,
            0,
            0,
            0,
            0,
        );
        if window == 0 {
            return;
        }
        ShowWindow(window, SHOW);
        SetForegroundWindow(window);
        SetFocus(window);
        SetTimer(window, 1, 1000, 0);
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}
