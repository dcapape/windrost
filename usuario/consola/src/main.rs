//! `consola.exe`: the window of a console, like `conhost.exe` in Windows. The characters are drawn
//! by the kernel; here are the frame, the size, the wheel, and copy and paste.
//!
//! `kernel32` opens it with the number of the console when a program needs a new one. Without a
//! number, it opens the command interpreter, which is what is expected of a "Terminal".

#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;
use comun::nt::Status;
use comun::nt::console::{self, Host, InputRecord, ScreenInfo};
use comun::user::Lock;
use comun::window::{Message, Rect};
use core::ptr::{null, null_mut};

comun::runtime!();

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtConsoleControl(operation: u32, console: u64, a: u64, b: u64, c: u64, d: u64) -> Status;
}

/// `STARTUPINFOW`.
#[repr(C)]
#[derive(Default)]
struct Startup {
    size: u32,
    rest: [u64; 12],
}

const _: () = assert!(size_of::<Startup>() == 104);

/// `PROCESS_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct Created {
    process: u64,
    thread: u64,
    process_id: u32,
    thread_id: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        process_security: u64,
        thread_security: u64,
        inherit: i32,
        flags: u32,
        variables: u64,
        folder: *const u16,
        startup: *const Startup,
        result: *mut Created,
    ) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineW() -> *const u16;
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalLock(block: u64) -> *mut u16;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> i32;
}

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: extern "system" fn(u64, u32, u64, u64) -> u64,
    class_extra: i32,
    window_extra: i32,
    instance: u64,
    icon: u64,
    cursor: u64,
    background: u64,
    menu: *const u16,
    name: *const u16,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn AdjustWindowRect(area: *mut Rect, style: u32, menu: i32) -> i32;
    fn CloseClipboard() -> i32;
    fn MiosUseDarkColors(uses: i32) -> i32;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        menu: u64,
        instance: u64,
        parameter: u64,
    ) -> u64;
    fn DefWindowProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn DestroyWindow(window: u64) -> i32;
    fn DispatchMessageW(message: *const Message) -> u64;
    fn EmptyClipboard() -> i32;
    fn GetClientRect(window: u64, area: *mut Rect) -> i32;
    fn GetClipboardData(format: u32) -> u64;
    fn GetMessageW(message: *mut Message, window: u64, first: u32, last: u32) -> i32;
    fn KillTimer(window: u64, id: u64) -> i32;
    fn LoadCursorW(instance: u64, name: u64) -> u64;
    fn OpenClipboard(window: u64) -> i32;
    fn PostQuitMessage(code: i32);
    fn RegisterClassW(class: *const Class) -> u16;
    fn ReleaseCapture() -> i32;
    fn SetCapture(window: u64) -> u64;
    fn SetClipboardData(format: u32, data: u64) -> u64;
    fn SetForegroundWindow(window: u64) -> i32;
    fn SetTimer(window: u64, id: u64, ms: u32, function: u64) -> u64;
    fn SetWindowPos(
        window: u64,
        after: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn SetWindowTextW(window: u64, title: *const u16) -> i32;
    fn ShowWindow(window: u64, command: i32) -> i32;
    fn SystemParametersInfoW(action: u32, parameter: u32, target: *mut Rect, flags: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn VkKeyScanW(character: u16) -> i16;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> u64;
}

/// The background of the console, with red in the low byte.
const BACKGROUND: u32 = 0x30_1810;
/// Timers: releasing the pasted text little by little, following the mouse outside the window, and
/// terminating whoever has not left on their own.
const PASTING: u64 = 1;
const DRAGGING: u64 = 2;
const CLOSING: u64 = 3;

struct State {
    host: Host,
    /// What is left to paste.
    pasted: Vec<u16>,
    /// Where the mouse was pressed, and where it is.
    pressed: Option<(i32, i32)>,
    pointer: (i32, i32),
    /// There is already something selected from where it was pressed.
    marking: bool,
}

static STATE: Lock<State> = Lock::new(State {
    host: Host {
        input: 0,
        output: 0,
        width: 1,
        height: 1,
    },
    pasted: Vec::new(),
    pressed: None,
    pointer: (0, 0),
    marking: false,
});

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn host() -> Host {
    STATE.lock().host
}

fn control(operation: u32, console: u64, [a, b, c, d]: [u64; 4]) -> bool {
    // SAFETY: the kernel checks the addresses.
    unsafe { NtConsoleControl(operation, console, a, b, c, d) }
        .ok()
        .is_ok()
}

/// Requests something from the console being shown.
fn ask(operation: u32, arguments: [u64; 4]) -> bool {
    control(operation, host().output, arguments)
}

fn screen() -> ScreenInfo {
    let mut info = ScreenInfo::default();
    ask(console::GET_SCREEN, [&raw mut info as u64, 0, 0, 0]);
    info
}

/// Reads a text whose length is asked for first.
fn text(operation: u32) -> Vec<u16> {
    let mut length = 0u32;
    ask(operation, [0, 0, &raw mut length as u64, 0]);
    let mut text = alloc::vec![0u16; length as usize + 1];
    let (target, size) = (text.as_mut_ptr() as u64, length as u64);
    ask(operation, [target, size, &raw mut length as u64, 0]);
    text
}

/// The size of the console is that of the window.
fn fit(window: u64) {
    let mut area = Rect::default();
    // SAFETY: the rectangle lasts as long as the call.
    unsafe { GetClientRect(window, &mut area) };
    let host = host();
    let columns = area.width() / host.width as i32;
    let rows = area.height() / host.height as i32;
    if columns > 0 && rows > 0 {
        ask(console::RESIZE, [columns as u64, rows as u64, 0, 0]);
    }
}

/// The cell a point falls in, without leaving the window, and how far it goes out at the top
/// (positive) or at the bottom.
fn cell((x, y): (i32, i32)) -> (u64, u64, i32) {
    let (host, info) = (host(), screen());
    let (width, height) = (host.width as i32, host.height as i32);
    let (columns, rows) = (info.columns as i32, info.rows as i32);
    let column = x.div_euclid(width).clamp(0, columns - 1);
    let row = y.div_euclid(height);
    let outside = match row {
        ..0 => 1,
        row if row >= rows => -1,
        _ => 0,
    };
    (column as u64, row.clamp(0, rows - 1) as u64, outside)
}

fn unselect() {
    let nothing = console::UNSELECT as u64;
    ask(console::SELECT, [nothing, 0, 0, 0]);
}

/// Extends the selection to where the mouse is, and if it goes out of the window, scrolls it.
fn drag() {
    let (pressed, now, marking) = {
        let state = STATE.lock();
        (state.pressed, state.pointer, state.marking)
    };
    let Some(pressed) = pressed else {
        return;
    };
    let (start, end) = (cell(pressed), cell(now));
    if !marking {
        if (start.0, start.1) == (end.0, end.1) {
            return;
        }
        let kind = console::START as u64;
        ask(console::SELECT, [kind, start.0, start.1, 0]);
        STATE.lock().marking = true;
    }
    if end.2 != 0 {
        ask(console::LOOK, [end.2 as u32 as u64, 0, 0, 0]);
    }
    let kind = console::EXTEND as u64;
    ask(console::SELECT, [kind, end.0, end.1, 0]);
}

const UNICODE_TEXT: u32 = 13;

/// Copies the selection. Returns whether there was any.
fn copy(window: u64) -> bool {
    const MOVEABLE: u32 = 2;
    let text = text(console::SELECTED);
    if text.len() <= 1 {
        return false;
    }
    // SAFETY: the block is the size of the text, and becomes the clipboard's.
    unsafe {
        if OpenClipboard(window) != 0 {
            EmptyClipboard();
            let block = GlobalAlloc(MOVEABLE, text.len() * 2);
            let target = GlobalLock(block);
            if !target.is_null() {
                target.copy_from_nonoverlapping(text.as_ptr(), text.len());
                GlobalUnlock(block);
                SetClipboardData(UNICODE_TEXT, block);
            }
            CloseClipboard();
        }
    }
    unselect();
    true
}

fn paste(window: u64) {
    let mut text = Vec::new();
    // SAFETY: only the size of the block is read from it.
    unsafe {
        if OpenClipboard(window) == 0 {
            return;
        }
        let block = GetClipboardData(UNICODE_TEXT);
        if block != 0 {
            let source = GlobalLock(block);
            if !source.is_null() {
                let units = core::slice::from_raw_parts(source, GlobalSize(block) / 2);
                text.extend(units.iter().take_while(|&&unit| unit != 0));
                GlobalUnlock(block);
            }
        }
        CloseClipboard();
    }
    ask(console::LOOK, [i32::MIN as u32 as u64, 0, 0, 0]);
    // A line break is a single key.
    let mut before = 0;
    text.retain(|&unit| core::mem::replace(&mut before, unit) != 13 || unit != 10);
    STATE.lock().pasted.extend(text);
    // SAFETY: the window belongs to this thread.
    unsafe { SetTimer(window, PASTING, 10, 0) };
    type_pasted(window);
}

/// Types the pasted text as the program reads it: not much fits in the queue.
fn type_pasted(window: u64) {
    const AT_ONCE: usize = 64;
    const RETURN: u16 = 13;
    let input = host().input;
    let mut waiting = 0u32;
    control(console::COUNT, input, [&raw mut waiting as u64, 0, 0, 0]);
    let some: Vec<u16> = {
        let mut state = STATE.lock();
        if state.pasted.is_empty() {
            drop(state);
            // SAFETY: the window belongs to this thread.
            unsafe { KillTimer(window, PASTING) };
            return;
        }
        if waiting as usize > AT_ONCE {
            return;
        }
        let count = state.pasted.len().min(AT_ONCE);
        state.pasted.drain(..count).collect()
    };
    let mut records = Vec::new();
    for character in some {
        let character = if character == 10 { RETURN } else { character };
        // SAFETY: it has no requirements.
        let key = unsafe { VkKeyScanW(character) };
        for down in [1, 0] {
            records.push(InputRecord {
                kind: InputRecord::KEY,
                down,
                repeat: 1,
                key: if key == -1 { 0 } else { key as u16 & 0xFF },
                character,
                ..InputRecord::default()
            });
        }
    }
    let arguments = [records.as_ptr() as u64, records.len() as u64, 0, 0];
    control(console::WRITE_RECORDS, input, arguments);
}

fn point(lparam: u64) -> (i32, i32) {
    (lparam as i16 as i32, (lparam >> 16) as i16 as i32)
}

extern "system" fn procedure(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const DESTROY: u32 = 0x0002;
    const SIZE: u32 = 0x0005;
    const CLOSE: u32 = 0x0010;
    const KEY_DOWN: u32 = 0x0100;
    const TIMER: u32 = 0x0113;
    const MOUSE_MOVE: u32 = 0x0200;
    const LEFT_DOWN: u32 = 0x0201;
    const LEFT_UP: u32 = 0x0202;
    const RIGHT_UP: u32 = 0x0205;
    const WHEEL: u32 = 0x020A;
    const CAPTURE_CHANGED: u32 = 0x0215;
    const MINIMIZED: u64 = 1;
    const LINES: i32 = 3;
    const NOTCH: i32 = 120;
    const DRAG_MS: u32 = 50;
    const CLOSE_MS: u32 = 1000;
    let ready = host().output != 0;
    // SAFETY: the window belongs to this thread.
    unsafe {
        match message {
            SIZE if ready && wparam != MINIMIZED => fit(window),
            LEFT_DOWN => {
                unselect();
                let mut state = STATE.lock();
                (state.pressed, state.pointer) = (Some(point(lparam)), point(lparam));
                state.marking = false;
                drop(state);
                SetCapture(window);
                SetTimer(window, DRAGGING, DRAG_MS, 0);
            }
            MOUSE_MOVE => {
                STATE.lock().pointer = point(lparam);
                drag();
            }
            LEFT_UP => {
                ReleaseCapture();
            }
            CAPTURE_CHANGED => {
                STATE.lock().pressed = None;
                KillTimer(window, DRAGGING);
            }
            RIGHT_UP => {
                if !copy(window) {
                    paste(window);
                }
            }
            // The kernel only lets these through, with Control and Shift.
            KEY_DOWN if wparam == b'C' as u64 => {
                copy(window);
            }
            KEY_DOWN if wparam == b'V' as u64 => paste(window),
            WHEEL => {
                let lines = (wparam >> 16) as i16 as i32 * LINES / NOTCH;
                ask(console::LOOK, [lines as u32 as u64, 0, 0, 0]);
            }
            TIMER => match wparam {
                PASTING => type_pasted(window),
                DRAGGING => drag(),
                _ => {
                    ask(console::CLOSE, [0; 4]);
                    DestroyWindow(window);
                }
            },
            console::TITLE_CHANGED => {
                SetWindowTextW(window, text(console::GET_TITLE).as_ptr());
            }
            CLOSE => {
                // Whoever does not say goodbye in time is terminated anyway.
                let event = console::CONTROL_CLOSE as u64;
                ask(console::SEND_CONTROL, [event, 0, 0, 0]);
                SetTimer(window, CLOSING, CLOSE_MS, 0);
            }
            console::ENDED => {
                DestroyWindow(window);
            }
            DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, wparam, lparam),
        }
    }
    0
}

/// Opens the window of a console and serves it until it is closed.
fn show(id: u32) {
    const OVERLAPPED: u32 = 0x00CF_0000;
    const USE_DEFAULT: i32 = i32::MIN;
    const TEXT_CURSOR: u64 = 32513;
    const WORK_AREA: u32 = 0x30;
    const NO_MOVE_NOR_ORDER: u32 = 2 | 4;
    const COLUMNS: i32 = 100;
    const ROWS: i32 = 30;
    let name = wide("ConsoleWindowClass");
    // SAFETY: the texts end in a null and everything lasts as long as each call.
    unsafe {
        let instance = GetModuleHandleW(null());
        RegisterClassW(&Class {
            style: 0,
            procedure,
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: 0,
            cursor: LoadCursorW(0, TEXT_CURSOR),
            background: CreateSolidBrush(BACKGROUND),
            menu: null(),
            name: name.as_ptr(),
        });
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            null(),
            OVERLAPPED,
            USE_DEFAULT,
            0,
            USE_DEFAULT,
            0,
            0,
            0,
            instance,
            0,
        );
        let mut host = Host::default();
        let arguments = [id as u64, window, &raw mut host as u64, 0];
        // It fails if the program has already ended: there is nothing to show.
        if window == 0 || !control(console::HOST, 0, arguments) {
            return;
        }
        STATE.lock().host = host;
        let mut work = Rect::default();
        SystemParametersInfoW(WORK_AREA, 0, &mut work, 0);
        let (width, height) = (host.width as i32, host.height as i32);
        let columns = COLUMNS.min(work.width() * 7 / 8 / width);
        let rows = ROWS.min(work.height() * 7 / 8 / height);
        let mut area = Rect::new(0, 0, columns * width, rows * height);
        AdjustWindowRect(&mut area, OVERLAPPED, 0);
        let (width, height) = (area.width(), area.height());
        SetWindowPos(window, 0, 0, 0, width, height, NO_MOVE_NOR_ORDER);
        SetWindowTextW(window, text(console::GET_TITLE).as_ptr());
        fit(window);
        ShowWindow(window, 5);
        SetForegroundWindow(window);
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// Opens the command interpreter in a new console: brush, or `cmd` if it is not there.
fn open_shell() -> bool {
    const NEW_CONSOLE: u32 = 0x10;
    let programs = [
        r"C:\Program Files\Gestor\brush\brush.exe",
        r"C:\Windows\System32\cmd.exe",
    ];
    programs.iter().any(|program| {
        let startup = Startup {
            size: size_of::<Startup>() as u32,
            ..Startup::default()
        };
        let mut created = Created::default();
        let program = wide(program);
        // SAFETY: the text ends in a null and everything lasts as long as the call.
        unsafe {
            let (name, line) = (program.as_ptr(), null_mut());
            let opened = CreateProcessW(
                name,
                line,
                0,
                0,
                0,
                NEW_CONSOLE,
                0,
                null(),
                &startup,
                &mut created,
            ) != 0;
            if opened {
                CloseHandle(created.process);
                CloseHandle(created.thread);
            }
            opened
        }
    })
}

/// The number given after the name of the program.
fn argument() -> Option<u32> {
    // SAFETY: the command line ends in a null.
    let line = unsafe {
        let line = GetCommandLineW();
        let length = (0..).take_while(|&at| *line.add(at) != 0).count();
        core::slice::from_raw_parts(line, length)
    };
    let last = line.rsplit(|&unit| unit == b' ' as u16).next()?;
    let digit = |number: u32, &unit: &u16| {
        let digit = char::from_u32(unit as u32)?.to_digit(10)?;
        number.checked_mul(10)?.checked_add(digit)
    };
    let number = last.iter().try_fold(0, digit);
    number.filter(|_| !last.is_empty())
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    // SAFETY: it carries no pointers.
    unsafe { MiosUseDarkColors(1) };
    let code = match argument() {
        Some(id) => {
            show(id);
            0
        }
        None => !open_shell() as u32,
    };
    // SAFETY: it has no requirements.
    unsafe { ExitProcess(code) }
}
