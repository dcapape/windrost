//! What is used from `user32`, `shell32`, `ole32` and `gdi32`.

#![allow(non_snake_case)]

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Default)]
pub struct Message {
    pub window: u64,
    pub message: u32,
    pub wide: u64,
    pub long: u64,
    pub time: u32,
    pub point: [i32; 2],
}

/// `WNDCLASSEXW`.
#[repr(C)]
pub struct Class {
    pub size: u32,
    pub style: u32,
    pub procedure: unsafe extern "system" fn(u64, u32, u64, u64) -> u64,
    pub extra: [i32; 2],
    pub module: u64,
    pub icon: u64,
    pub cursor: u64,
    pub brush: u64,
    pub menu: u64,
    pub name: *const u16,
    pub small_icon: u64,
}

/// `SHFILEINFOW`.
#[repr(C)]
pub struct FileInfo {
    pub icon: u64,
    pub index: i32,
    pub attributes: u32,
    pub name: [u16; 260],
    pub kind: [u16; 80],
}

/// A handle as memory stores it.
#[repr(C)]
pub struct Id(u32, u16, u16, [u8; 8]);

pub const fn id(number: u128) -> Id {
    let rest = (number as u64).to_be_bytes();
    Id(
        (number >> 96) as u32,
        (number >> 80) as u16,
        (number >> 64) as u16,
        rest,
    )
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn MiosUseDarkColors(uses: i32) -> i32;
    pub fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        id: u64,
        module: u64,
        data: u64,
    ) -> u64;
    pub fn DefWindowProcW(window: u64, message: u32, wide: u64, long: u64) -> u64;
    pub fn DispatchMessageW(message: *const Message) -> u64;
    pub fn EnableWindow(window: u64, enable: i32) -> i32;
    pub fn GetClientRect(window: u64, target: *mut Rect) -> i32;
    pub fn GetFocus() -> u64;
    pub fn GetMessageW(message: *mut Message, window: u64, first: u32, last: u32) -> i32;
    pub fn GetWindowTextW(window: u64, target: *mut u16, size: i32) -> i32;
    pub fn LoadCursorW(module: u64, id: u64) -> u64;
    pub fn MessageBoxW(window: u64, text: *const u16, title: *const u16, kind: u32) -> i32;
    pub fn MoveWindow(window: u64, x: i32, y: i32, width: i32, height: i32, draw: i32) -> i32;
    pub fn PostQuitMessage(code: i32);
    pub fn RegisterClassExW(class: *const Class) -> u16;
    pub fn SendMessageW(window: u64, message: u32, wide: u64, long: u64) -> u64;
    pub fn SetFocus(window: u64) -> u64;
    pub fn SetWindowTextW(window: u64, text: *const u16) -> i32;
    pub fn ShowWindow(window: u64, how: i32) -> i32;
    pub fn SystemParametersInfoW(what: u32, number: u32, target: *mut u8, how: u32) -> i32;
    pub fn TranslateMessage(message: *const Message) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CreateFontIndirectW(font: *const u8) -> u64;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetCommandLineW() -> *const u16;
    pub fn GetLogicalDrives() -> u32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CoCreateInstance(
        class: *const Id,
        outer: u64,
        context: u32,
        id: *const Id,
        target: *mut u64,
    ) -> i32;
    pub fn CoTaskMemFree(block: u64);
    pub fn OleInitialize(reserved: u64) -> i32;
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn ILFindLastID(list: u64) -> u64;
    pub fn SHGetFileInfoW(
        path: u64,
        attributes: u32,
        target: *mut FileInfo,
        size: u32,
        flags: u32,
    ) -> u64;
    pub fn SHGetNameFromIDList(list: u64, form: u32, target: *mut *mut u16) -> i32;
    pub fn SHParseDisplayName(
        name: *const u16,
        context: u64,
        target: *mut u64,
        wanted: u32,
        attributes: *mut u32,
    ) -> i32;
    pub fn ShellExecuteW(
        window: u64,
        verb: u64,
        file: *const u16,
        arguments: u64,
        folder: u64,
        show: i32,
    ) -> u64;
}

/// A function of an object, by its number.
pub unsafe fn method<F: Copy>(object: u64, index: usize) -> F {
    const { assert!(size_of::<F>() == 8) };
    // SAFETY: the caller guarantees it.
    unsafe {
        let table = *(object as *const *const u64);
        std::mem::transmute_copy(&*table.add(index))
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The text a function gives, without its null.
pub unsafe fn text(start: *const u16) -> String {
    if start.is_null() {
        return String::new();
    }
    // SAFETY: it ends in a null.
    unsafe {
        let length = (0..).take_while(|&at| *start.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(start, length))
    }
}
