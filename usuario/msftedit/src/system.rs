//! What is used from the other DLLs and is not used by the controls of `comctl32`, where
//! `native.rs` comes from.

#[link(name = "user32")]
unsafe extern "system" {
    pub fn CreateCaret(window: u64, bitmap: u64, width: i32, height: i32) -> i32;
    pub fn DestroyCaret() -> i32;
    pub fn SetCaretPos(x: i32, y: i32) -> i32;
    pub fn ShowCaret(window: u64) -> i32;
    pub fn MessageBeep(kind: u32) -> i32;
    pub fn GetSysColor(index: i32) -> u32;
    pub fn IsWindowVisible(window: u64) -> i32;
    pub fn GetDoubleClickTime() -> u32;
    pub fn CharLowerBuffW(text: *mut u16, count: u32) -> u32;
    pub fn CharUpperBuffW(text: *mut u16, count: u32) -> u32;
    pub fn OpenClipboard(window: u64) -> i32;
    pub fn CloseClipboard() -> i32;
    pub fn EmptyClipboard() -> i32;
    pub fn SetClipboardData(format: u32, block: u64) -> u64;
    pub fn GetClipboardData(format: u32) -> u64;
    pub fn IsClipboardFormatAvailable(format: u32) -> i32;
    pub fn RegisterClipboardFormatW(name: *const u16) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetCurrentProcessId() -> u32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn GetDeviceCaps(context: u64, index: i32) -> i32;
    pub fn TextOutW(context: u64, x: i32, y: i32, text: *const u16, count: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GlobalAlloc(flags: u32, size: usize) -> u64;
    pub fn GlobalFree(block: u64) -> u64;
    pub fn GlobalLock(block: u64) -> *mut u8;
    pub fn GlobalUnlock(block: u64) -> i32;
    pub fn GlobalSize(block: u64) -> usize;
    pub fn GetUserDefaultLangID() -> u16;
    pub fn GetStringTypeW(class: u32, text: *const u16, length: i32, target: *mut u16) -> i32;
    pub fn GetLastError() -> u32;
    pub fn CloseHandle(handle: u64) -> i32;
    pub fn GetFullPathNameW(path: *const u16, room: u32, target: *mut u16, name: u64) -> u32;
    pub fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        like: u64,
    ) -> u64;
    pub fn ReadFile(file: u64, target: *mut u8, room: u32, done: *mut u32, order: u64) -> i32;
    pub fn WriteFile(file: u64, source: *const u8, count: u32, done: *mut u32, order: u64) -> i32;
    pub fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        source: *const u8,
        length: i32,
        target: *mut u16,
        room: i32,
    ) -> i32;
    pub fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        source: *const u16,
        length: i32,
        target: *mut u8,
        room: i32,
        default: *const u8,
        used: *mut i32,
    ) -> i32;
}
