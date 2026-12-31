//! The less common of the controls and the explorer: vertical tabs, boxes in the list, the toolbar
//! the user chooses, shortcuts and file lists. It checks what they answer and leaves the window
//! open for use.
//!
//! With `tasks`, the dialogs with a progress bar; with `shapes`, the windows that are not
//! rectangles, the custom cursors and the global hotkeys; with `dialogs`, the program's templates,
//! and with `system`, the timers with a callback and the folders as objects and the registry type
//! libraries; with `console`, the virtual consoles.
//!
//! The bar stores its buttons in the registry: this program only runs on windrost, and cannot take
//! part in the comparisons with Windows.

mod consoles;
mod dialogs;
mod files;
mod groups;
mod libraries;
mod shapes;
mod system;
mod tabs;
mod tasks;
mod toolbar;

use std::cell::{Cell, RefCell};
use std::ptr::null;
use std::sync::atomic::{AtomicU32, Ordering};

pub type Handle = u64;
type Procedure = unsafe extern "system" fn(Handle, u32, u64, u64) -> u64;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
struct Class {
    style: u32,
    procedure: Procedure,
    extra: [i32; 2],
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}

#[repr(C)]
#[derive(Default)]
struct Message {
    window: Handle,
    message: u32,
    wparam: u64,
    lparam: u64,
    rest: [u32; 4],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Handle,
        menu: u64,
        instance: Handle,
        parameter: u64,
    ) -> Handle;
    fn DefWindowProcW(window: Handle, message: u32, w: u64, l: u64) -> u64;
    pub fn SendMessageW(window: Handle, message: u32, w: u64, l: u64) -> u64;
    pub fn PostMessageW(window: Handle, message: u32, w: u64, l: u64) -> i32;
    pub fn SetKeyboardState(keys: *const [u8; 256]) -> i32;
    fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> u64;
    fn PostQuitMessage(code: i32);
    fn ShowWindow(window: Handle, how: i32) -> i32;
    fn DestroyWindow(window: Handle) -> i32;
    fn LoadCursorW(instance: Handle, name: u64) -> Handle;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    fn InitCommonControlsEx(which: *const [u32; 2]) -> i32;
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Up to the null.
pub fn narrow(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

/// Copies a text with its null where a control asks for it.
///
/// # Safety
/// There is room for `room` letters.
pub unsafe fn give(target: u64, room: i32, text: &str) {
    let text = wide(text);
    let count = text.len().min(room as usize);
    // SAFETY: the caller guarantees it.
    unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), target as *mut u16, count) };
}

/// Reads a field of a structure given by a control.
///
/// # Safety
/// The address is that of a structure that has that field.
pub unsafe fn field<T: Copy>(address: u64, at: usize) -> T {
    // SAFETY: the caller guarantees it.
    unsafe { ((address as usize + at) as *const T).read_unaligned() }
}

static FAILURES: AtomicU32 = AtomicU32::new(0);

pub fn check<T: PartialEq + std::fmt::Debug>(name: &str, found: T, expected: T) {
    if found == expected {
        println!("  bien: {name}");
    } else {
        FAILURES.fetch_add(1, Ordering::Relaxed);
        println!("  MAL: {name}: {found:?}, y no {expected:?}");
    }
}

pub fn finish(which: &str) {
    println!("fallos de {which}: {}", FAILURES.load(Ordering::Relaxed));
}

/// A control of the window.
#[derive(Clone, Copy)]
pub struct Control(pub Handle);

impl Control {
    pub fn new(class: &str, style: u32, area: [i32; 4], parent: Handle, id: u64) -> Self {
        const CHILD: u32 = 0x5000_0000;
        Self(create(class, "", CHILD | style, area, parent, id))
    }

    pub fn send(&self, message: u32, w: u64, l: u64) -> i64 {
        // SAFETY: the caller gives valid pointers if the message needs them.
        unsafe { SendMessageW(self.0, message, w, l) as i64 }
    }

    /// Sends a message that receives or returns a structure.
    pub fn with<T>(&self, message: u32, w: u64, data: &mut T) -> i64 {
        self.send(message, w, &raw mut *data as u64)
    }

    pub fn destroy(self) {
        // SAFETY: it is a window from here.
        unsafe { DestroyWindow(self.0) };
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

pub const LEFT: u64 = 1;
pub const RIGHT: u64 = 2;
pub const LIST: u64 = 3;
pub const BAR: u64 = 4;

thread_local! {
    /// The window is ready, and whatever happens is the user's doing.
    pub static READY: Cell<bool> = const { Cell::new(false) };
    /// The last notifications that have arrived.
    pub static CODES: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn procedure(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    const DESTROY: u32 = 2;
    const NOTIFY: u32 = 0x4E;
    const COMMAND: u32 = 0x111;
    match message {
        DESTROY => {
            // SAFETY: no lleva punteros.
            unsafe { PostQuitMessage(0) };
            0
        }
        NOTIFY => {
            // SAFETY: it is the data that the control sends.
            let (id, code): (u64, i32) = unsafe { (field(l, 8), field(l, 16)) };
            CODES.with_borrow_mut(|codes| codes.push(code));
            match id {
                LEFT | RIGHT => tabs::told(id, code, l),
                LIST => groups::told(code, l),
                BAR => toolbar::told(code, l),
                _ => 0,
            }
        }
        COMMAND => {
            println!("orden {}", w & 0xFFFF);
            0
        }
        // SAFETY: it is the data that has arrived.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

fn main() {
    const OVERLAPPED: u32 = 0x00CF_0000 | 0x0200_0000;
    // SAFETY: it is an `INITCOMMONCONTROLSEX`.
    unsafe { InitCommonControlsEx(&[8, 0xFFFF]) };
    match std::env::args().nth(1).as_deref() {
        Some("tasks") => return tasks::run(),
        Some("shapes") => return shapes::run(),
        Some("dialogs") => return dialogs::run(),
        Some("system") => {
            libraries::run();
            return system::run();
        }
        Some("console") => {
            consoles::run();
            return finish("consola");
        }
        Some("console-child") => return consoles::child(),
        _ => {}
    }
    // What the shortcut in `files` opens.
    if std::env::args().nth(1).as_deref() == Some("code") {
        let code = std::env::args().nth(2).and_then(|code| code.parse().ok());
        std::process::exit(code.unwrap_or(1));
    }
    let name = wide("piezas");
    // SAFETY: the pointers are valid during the call.
    unsafe {
        RegisterClassW(&Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: GetModuleHandleW(null()),
            icon: 0,
            cursor: LoadCursorW(0, 32512),
            background: 16,
            menu: null(),
            name: name.as_ptr(),
        });
    }
    let area = [40, 40, 760, 520];
    let window = create("piezas", "Piezas de los controles", OVERLAPPED, area, 0, 0);
    toolbar::build(window);
    tabs::build(window);
    groups::build(window);
    files::build(window);
    finish("ventana");
    // SAFETY: they carry no pointers, and the one in the message is valid.
    unsafe {
        ShowWindow(window, 5);
        READY.set(true);
        println!("ventana lista");
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    println!("adiós");
}
