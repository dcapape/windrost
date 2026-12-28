//! Open, save, color, font and find dialogs (`comdlg32.dll`). With `compare`, it drives them from
//! inside and writes how they answer, to compare them with Windows. With the name of one, it opens
//! it for use.

mod files;
mod modern;
mod others;
mod tasks;

use std::ptr::null;

pub type Handle = u64;
/// A function placed in front of the dialog box's own.
pub type Hook = unsafe extern "system" fn(Handle, u32, u64, u64) -> u64;

pub const INIT_DIALOG: u32 = 0x110;
pub const COMMAND: u32 = 0x111;
pub const NOTIFY: u32 = 0x4E;
pub const TIMER: u32 = 0x113;
pub const OK: u64 = 1;
pub const CANCEL: u64 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Message {
    pub window: Handle,
    pub message: u32,
    pub wparam: u64,
    pub lparam: u64,
    pub rest: [u32; 4],
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn SendMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn PostMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> i32;
    pub fn GetParent(window: Handle) -> Handle;
    pub fn GetDlgItem(window: Handle, id: i32) -> Handle;
    pub fn SetWindowPos(w: Handle, a: Handle, x: i32, y: i32, cx: i32, cy: i32, f: u32) -> i32;
    pub fn SetTimer(window: Handle, id: u64, ms: u32, function: u64) -> u64;
    pub fn KillTimer(window: Handle, id: u64) -> i32;
    pub fn GetWindow(window: Handle, which: u32) -> Handle;
    pub fn GetLastActivePopup(window: Handle) -> Handle;
    pub fn GetClassNameW(window: Handle, text: *mut u16, size: i32) -> i32;
    pub fn SetWindowTextW(window: Handle, text: *const u16) -> i32;
    pub fn GetWindowTextW(window: Handle, text: *mut u16, size: i32) -> i32;
    pub fn SetWindowLongPtrW(window: Handle, at: i32, value: i64) -> i64;
    pub fn IsWindow(window: Handle) -> i32;
    pub fn IsWindowVisible(window: Handle) -> i32;
    pub fn IsWindowEnabled(window: Handle) -> i32;
    pub fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    pub fn PeekMessageW(m: *mut Message, window: Handle, a: u32, b: u32, how: u32) -> i32;
    pub fn TranslateMessage(message: *const Message) -> i32;
    pub fn DispatchMessageW(message: *const Message) -> u64;
    pub fn IsDialogMessageW(dialog: Handle, message: *const Message) -> i32;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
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
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    pub fn CommDlgExtendedError() -> u32;
}

pub fn module() -> Handle {
    // SAFETY: without a name, it is this program.
    unsafe { GetModuleHandleW(null()) }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Up to the null.
pub fn narrow(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

pub fn error() -> String {
    // SAFETY: it only reads a number.
    format!("{:#x}", unsafe { CommDlgExtendedError() })
}

/// Moves it off the screen before it is seen.
pub fn hide(window: Handle) {
    const NO_SIZE: u32 = 1;
    const NO_ORDER: u32 = 4;
    const NO_ACTIVATE: u32 = 0x10;
    // SAFETY: no lleva punteros.
    unsafe {
        SetWindowPos(
            window,
            0,
            -4000,
            -3000,
            0,
            0,
            NO_SIZE | NO_ORDER | NO_ACTIVATE,
        );
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["compare"] => {
            // This one first: on Windows, the other dialog boxes leave COM initialized in another
            // thread.
            modern::compare(None);
            files::compare();
            others::compare();
        }
        ["compare", "files"] => files::compare(),
        ["compare", "others"] => others::compare(),
        ["compare", "new"] => modern::compare(None),
        ["compare", "new", part] => modern::compare(Some(part)),
        ["tasks"] => tasks::interactive(),
        ["new", ..] => modern::interactive(&arguments[1..]),
        ["color" | "font" | "find" | "replace", ..] => others::interactive(arguments[0]),
        _ => files::interactive(&arguments),
    }
}
