//! Common controls (`comctl32.dll`). With `compare`, it writes how they answer and what
//! notifications they send, to compare them with Windows without anything being seen on screen.
//! With nothing, it opens a window with all of them and accounts for what the user does with it.
//! With `others`, the same with the less common ones, after checking what they answer.
//!
//! So that Windows uses version 6, the one of modern programs, `cargo xtask test` leaves a
//! `comunes.exe.manifest` next to this program.

mod bars;
mod hooks;
mod images;
mod limits;
mod lists;
mod others;
mod tabs;
mod trees;
mod window;

use std::cell::{Cell, RefCell};
use std::ptr::null;

pub type Handle = u64;
pub type Procedure = unsafe extern "system" fn(Handle, u32, u64, u64) -> u64;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Shorter than with the names: many are written.
impl std::fmt::Debug for Rect {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Self {
            left,
            top,
            right,
            bottom,
        } = self;
        write!(f, "({left} {top} {right} {bottom})")
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct Class {
    pub style: u32,
    pub procedure: Option<Procedure>,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: Handle,
    pub icon: Handle,
    pub cursor: Handle,
    pub background: Handle,
    pub menu: *const u16,
    pub name: *const u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Message {
    pub window: Handle,
    pub message: u32,
    pub wparam: u64,
    pub lparam: u64,
    pub time: u32,
    pub x: i32,
    pub y: i32,
    pub private: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn RegisterClassW(class: *const Class) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: u64,
    ) -> Handle;
    pub fn DestroyWindow(window: Handle) -> i32;
    pub fn DefWindowProcW(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn SendMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn PostMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> i32;
    pub fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    pub fn TranslateMessage(message: *const Message) -> i32;
    pub fn DispatchMessageW(message: *const Message) -> u64;
    pub fn PostQuitMessage(code: i32);
    pub fn GetClientRect(window: Handle, area: *mut Rect) -> i32;
    pub fn GetWindowRect(window: Handle, area: *mut Rect) -> i32;
    pub fn MapWindowPoints(from: Handle, to: Handle, points: *mut Rect, count: u32) -> i32;
    pub fn GetWindowLongPtrW(window: Handle, at: i32) -> i64;
    pub fn SetWindowLongPtrW(window: Handle, at: i32, value: i64) -> i64;
    pub fn MoveWindow(window: Handle, x: i32, y: i32, w: i32, h: i32, redraw: i32) -> i32;
    pub fn GetWindowTextW(window: Handle, text: *mut u16, size: i32) -> i32;
    pub fn SetWindowTextW(window: Handle, text: *const u16) -> i32;
    pub fn GetClassNameW(window: Handle, text: *mut u16, size: i32) -> i32;
    pub fn GetParent(window: Handle) -> Handle;
    pub fn GetFocus() -> Handle;
    pub fn SetFocus(window: Handle) -> Handle;
    pub fn ShowWindow(window: Handle, how: i32) -> i32;
    pub fn IsWindowVisible(window: Handle) -> i32;
    pub fn GetDC(window: Handle) -> Handle;
    pub fn ReleaseDC(window: Handle, context: Handle) -> i32;
    pub fn LoadIconW(instance: Handle, name: u64) -> Handle;
    pub fn GetIconInfo(icon: Handle, info: *mut IconInfo) -> i32;
    pub fn DestroyIcon(icon: Handle) -> i32;
    pub fn IsDialogMessageW(dialog: Handle, message: *const Message) -> i32;
}

/// `ICONINFO`.
#[repr(C)]
#[derive(Default)]
pub struct IconInfo {
    pub icon: i32,
    pub x: u32,
    pub y: u32,
    pub mask: Handle,
    pub color: Handle,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn CreateSolidBrush(color: u32) -> Handle;
    pub fn DeleteObject(object: Handle) -> i32;
    pub fn SelectObject(context: Handle, object: Handle) -> Handle;
    pub fn CreateCompatibleDC(context: Handle) -> Handle;
    pub fn DeleteDC(context: Handle) -> i32;
    pub fn CreateCompatibleBitmap(context: Handle, w: i32, h: i32) -> Handle;
    pub fn PatBlt(context: Handle, x: i32, y: i32, w: i32, h: i32, operation: u32) -> i32;
    pub fn GetPixel(context: Handle, x: i32, y: i32) -> u32;
    pub fn SetPixel(context: Handle, x: i32, y: i32, color: u32) -> u32;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch: u32,
        name: *const u16,
    ) -> Handle;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetLastError() -> u32;
    pub fn SetLastError(error: u32);
    pub fn GetModuleHandleW(name: *const u16) -> Handle;
}

pub const POPUP: u32 = 0x8000_0000;
pub const CHILD: u32 = 0x4000_0000;
pub const VISIBLE: u32 = 0x1000_0000;
pub const BORDER: u32 = 0x0080_0000;

pub const SET_FONT: u32 = 0x30;
pub const NOTIFY: u32 = 0x4E;
pub const KEY_DOWN: u32 = 0x100;
pub const CHARACTER: u32 = 0x102;
pub const COMMAND: u32 = 0x111;
pub const LEFT_DOWN: u32 = 0x201;
pub const LEFT_UP: u32 = 0x202;

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Up to the null.
pub fn narrow(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

/// Two numbers in an `LPARAM`.
pub fn pair(x: i32, y: i32) -> u64 {
    (y as u16 as u64) << 16 | x as u16 as u64
}

pub fn low(value: u64) -> i32 {
    value as i16 as i32
}

pub fn high(value: u64) -> i32 {
    (value >> 16) as i16 as i32
}

pub fn error() -> u32 {
    // SAFETY: it only reads a number.
    unsafe { GetLastError() }
}

/// Reads a field of a structure given by Windows.
///
/// # Safety
/// The address is that of a structure that has that field.
pub unsafe fn field<T: Copy>(address: u64, at: usize) -> T {
    // SAFETY: the caller guarantees it.
    unsafe { ((address as usize + at) as *const T).read_unaligned() }
}

/// Writes a field of a structure given by Windows.
///
/// # Safety
/// The address is that of a structure that has that field.
pub unsafe fn put<T>(address: u64, at: usize, value: T) {
    // SAFETY: the caller guarantees it.
    unsafe { ((address as usize + at) as *mut T).write_unaligned(value) }
}

/// Null-terminated text, or whatever is in its place.
///
/// # Safety
/// The address is that of a text, or one of the values that act as text.
pub unsafe fn text_at(address: u64) -> String {
    match address {
        0 => "(nulo)".into(),
        u64::MAX => "(a pedir)".into(),
        // SAFETY: the caller guarantees it.
        _ => unsafe {
            let mut units = Vec::new();
            let mut at = address as *const u16;
            while *at != 0 {
                units.push(*at);
                at = at.add(1);
            }
            String::from_utf16_lossy(&units)
        },
    }
}

/// What `listener` replies to a notification: `None`, the normal reply.
type Answer = Box<dyn Fn(i32, u64) -> Option<u64>>;

thread_local! {
    pub static LOGGING: Cell<bool> = const { Cell::new(false) };
    pub static ANSWER: RefCell<Option<Answer>> = const { RefCell::new(None) };
    /// Notifications that change with the version of Windows and are not written.
    static QUIET: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

pub fn quiet(codes: &[i32]) {
    QUIET.replace(codes.to_vec());
}

/// Writes the notifications while an action lasts.
pub fn logged<T>(action: impl FnOnce() -> T) -> T {
    LOGGING.set(true);
    let result = action();
    LOGGING.set(false);
    result
}

/// Writes the notifications of the controls it contains.
unsafe extern "system" fn listener(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    // SAFETY: it is the data that Windows sends.
    unsafe {
        if message == NOTIFY {
            let (id, code): (u64, i32) = (field(l, 8), field(l, 16));
            // LVN_GETDISPINFO with only the indent: Windows asks for it when it sees fit.
            let is_indent = code == -177 && field::<u32>(l, 24) == 0x10;
            let is_quiet = is_indent || QUIET.with_borrow(|quiet| quiet.contains(&code));
            if LOGGING.get() && !is_quiet {
                let details = match code {
                    -199..=-100 => lists::describe(code, l),
                    -499..=-400 => trees::describe(code, l),
                    -549..=-520 => images::describe_tip(code, l),
                    -399..=-300 => tabs::describe_header(code, l),
                    -999..=-700 => bars::describe(code, l),
                    _ => String::new(),
                };
                println!("    {id}: {code}{details}");
            }
            let answer = ANSWER.with_borrow(|answer| answer.as_ref().and_then(|f| f(code, l)));
            return answer.unwrap_or(0);
        }
        if LOGGING.get() {
            match message {
                COMMAND => println!("    orden {:#x} de {}", w >> 16 & 0xFFFF, w & 0xFFFF),
                0x114 | 0x115 => {
                    println!("    desplazar {message:#x}: {} {}", low(w), high(w));
                }
                _ => {}
            }
        }
        DefWindowProcW(window, message, w, l)
    }
}

pub fn register(name: &str, procedure: Procedure, background: Handle) {
    let name = wide(name);
    // SAFETY: the pointers are valid during the call.
    unsafe {
        RegisterClassW(&Class {
            style: 3,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 0,
            instance: GetModuleHandleW(null()),
            icon: 0,
            cursor: 0,
            background,
            menu: null(),
            name: name.as_ptr(),
        });
    }
}

pub fn create(
    class: &str,
    title: &str,
    style: u32,
    [x, y, w, h]: [i32; 4],
    parent: Handle,
    id: u64,
) -> Handle {
    let (class, title) = (wide(class), wide(title));
    // SAFETY: the pointers are valid during the call.
    unsafe {
        let instance = GetModuleHandleW(null());
        let (class, title) = (class.as_ptr(), title.as_ptr());
        CreateWindowExW(0, class, title, style, x, y, w, h, parent, id, instance, 0)
    }
}

pub fn parent() -> Handle {
    create("madre", "", POPUP, [-4000, -3000, 500, 400], 0, 0)
}

/// For what does not work in a window that is not seen: it is opened off the screen and without
/// taking the keyboard from anyone.
pub fn shown_parent() -> Handle {
    const NOT_ACTIVE: i64 = 0x0800_0000;
    const TOOL: i64 = 0x80;
    let window = parent();
    // SAFETY: no llevan punteros.
    unsafe {
        SetWindowLongPtrW(window, -20, NOT_ACTIVE | TOOL);
        ShowWindow(window, 8);
    }
    window
}

/// Not at size 12, at which Windows widens some letters by hand.
pub fn font() -> Handle {
    let name = wide("Segoe UI");
    // SAFETY: the name is valid during the call.
    unsafe { CreateFontW(-13, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, name.as_ptr()) }
}

/// A control inside a window that listens.
pub struct Control(pub Handle);

impl Control {
    pub fn new(class: &str, style: u32, area: [i32; 4], parent: Handle, id: u64) -> Self {
        let new = Self(create(class, "", CHILD | VISIBLE | style, area, parent, id));
        new.send(SET_FONT, font(), 0);
        new
    }

    pub fn send(&self, message: u32, w: u64, l: u64) -> i64 {
        // SAFETY: the caller gives valid pointers if the message needs them.
        unsafe { SendMessageW(self.0, message, w, l) as i64 }
    }

    /// Sends a message that receives or returns a structure.
    pub fn with<T>(&self, message: u32, w: u64, data: &mut T) -> i64 {
        self.send(message, w, &raw mut *data as u64)
    }

    /// Sends and writes the reply, with the notifications.
    pub fn ask(&self, name: &str, message: u32, w: u64, l: u64) -> i64 {
        let answer = logged(|| self.send(message, w, l));
        println!("  {name}: {answer}");
        answer
    }

    pub fn key(&self, name: &str, code: u64) {
        logged(|| self.send(KEY_DOWN, code, 1));
        println!("  tecla {name}");
    }

    /// A click. Windows waits for the release: it has to be in the queue already.
    pub fn click(&self, x: i32, y: i32, keys: u64) {
        // SAFETY: no lleva punteros.
        unsafe { PostMessageW(self.0, LEFT_UP, keys, pair(x, y)) };
        logged(|| {
            self.send(LEFT_DOWN, keys | 1, pair(x, y));
            pump();
        });
        println!("  clic en {x} {y}");
    }

    pub fn client(&self) -> Rect {
        let mut area = Rect::default();
        // SAFETY: the pointer is valid.
        unsafe { GetClientRect(self.0, &mut area) };
        area
    }

    /// Position in the window that contains it.
    pub fn place(&self) -> Rect {
        place(self.0)
    }

    pub fn style(&self) -> u32 {
        // SAFETY: it only reads a number.
        unsafe { GetWindowLongPtrW(self.0, -16) as u32 }
    }
}

/// Types in the box that changes a name as the user would, and presses a key.
pub fn write_label(edit: Handle, text: &str, key: u64) {
    // SAFETY: no llevan punteros.
    unsafe {
        for letter in text.encode_utf16() {
            SendMessageW(edit, CHARACTER, letter as u64, 1);
        }
        logged(|| SendMessageW(edit, KEY_DOWN, key, 1));
    }
}

pub fn place(window: Handle) -> Rect {
    let mut area = Rect::default();
    // SAFETY: the pointer is valid; a `RECT` is two points.
    unsafe {
        GetWindowRect(window, &mut area);
        MapWindowPoints(0, GetParent(window), &mut area, 2);
    }
    area
}

pub fn title(window: Handle) -> String {
    let mut text = [0; 200];
    // SAFETY: what is stated fits.
    unsafe { GetWindowTextW(window, text.as_mut_ptr(), 200) };
    narrow(&text)
}

/// Handles whatever is in the queue.
pub fn pump() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn PeekMessageW(m: *mut Message, window: Handle, first: u32, last: u32, how: u32) -> i32;
    }
    let mut message = Message::default();
    // SAFETY: the pointer is valid.
    unsafe {
        while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[link(name = "comctl32")]
unsafe extern "system" {
    pub fn InitCommonControlsEx(classes: *const [u32; 2]) -> i32;
}

fn main() {
    // SAFETY: it is an `INITCOMMONCONTROLSEX`.
    unsafe {
        println!(
            "{} {}",
            InitCommonControlsEx(&[8, 0xFFFF]),
            InitCommonControlsEx(&[4, 1])
        );
    }
    register("madre", listener, 16);
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let only = arguments.get(1).map(String::as_str);
    if arguments.first().map(String::as_str) == Some("others") {
        return others::run();
    }
    if arguments.first().map(String::as_str) != Some("compare") {
        return window::interactive();
    }
    for (name, test) in [
        ("listas", lists::compare as fn()),
        ("árboles", trees::compare),
        ("pestañas", tabs::compare),
        ("barras", bars::compare),
        ("imágenes", images::compare),
        ("ganchos", hooks::compare),
        ("límites", limits::compare),
    ] {
        if only.is_none_or(|only| only == name) {
            println!("== {name}");
            test();
        }
    }
}
