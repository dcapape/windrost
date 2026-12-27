//! Lo que se usa de las demás DLL y no usan los controles de `comctl32`, de donde viene
//! `native.rs`.

#[link(name = "user32")]
unsafe extern "system" {
    pub fn CreateCaret(window: u64, bitmap: u64, width: i32, height: i32) -> i32;
    pub fn DestroyCaret() -> i32;
    pub fn SetCaretPos(x: i32, y: i32) -> i32;
    pub fn ShowCaret(window: u64) -> i32;
    pub fn GetSysColor(index: i32) -> u32;
    pub fn GetWindowDC(window: u64) -> u64;
    pub fn IsWindowVisible(window: u64) -> i32;
    pub fn GetDoubleClickTime() -> u32;
    pub fn CharUpperBuffW(text: *mut u16, count: u32) -> u32;
    pub fn OpenClipboard(window: u64) -> i32;
    pub fn CloseClipboard() -> i32;
    pub fn EmptyClipboard() -> i32;
    pub fn SetClipboardData(format: u32, block: u64) -> u64;
    pub fn GetClipboardData(format: u32) -> u64;
    pub fn IsClipboardFormatAvailable(format: u32) -> i32;
    pub fn RegisterClipboardFormatW(name: *const u16) -> u32;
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
