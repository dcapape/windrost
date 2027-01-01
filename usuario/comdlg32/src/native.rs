//! What is used from the other DLLs, and the Windows constants.

pub use comun::window::Rect;

/// Function of a window, and also that of a dialog.
pub type Procedure = unsafe extern "system" fn(u64, u32, u64, u64) -> u64;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// `WNDCLASSW`.
#[repr(C)]
pub struct Class {
    pub style: u32,
    pub procedure: Procedure,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: u64,
    pub icon: u64,
    pub cursor: u64,
    pub background: u64,
    pub menu: u64,
    pub name: *const u16,
}

/// `PAINTSTRUCT`.
#[repr(C)]
#[derive(Default)]
pub struct Paint {
    pub context: u64,
    pub erase: i32,
    pub area: Rect,
    pub reserved: [u32; 10],
}

/// `MONITORINFO`.
#[repr(C)]
#[derive(Default)]
pub struct Monitor {
    pub size: u32,
    pub whole: Rect,
    pub work: Rect,
    pub flags: u32,
}

/// `LOGFONTW`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LogFont {
    pub height: i32,
    pub width: i32,
    pub escapement: i32,
    pub orientation: i32,
    pub weight: i32,
    pub italic: u8,
    pub underline: u8,
    pub strike_out: u8,
    pub charset: u8,
    pub precision: [u8; 3],
    pub pitch: u8,
    pub face: [u16; 32],
}

/// `BITMAPINFOHEADER`.
#[repr(C)]
#[derive(Default)]
pub struct BitmapHeader {
    pub size: u32,
    pub width: i32,
    pub height: i32,
    pub planes: u16,
    pub depth: u16,
    pub rest: [u32; 6],
}

/// `FILETIME`, `SYSTEMTIME`.
pub type FileTime = u64;
pub type SystemTime = [u16; 8];

/// `WIN32_FIND_DATAW`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Found {
    pub attributes: u32,
    /// Creation, last use and last change, each in two halves.
    pub times: [[u32; 2]; 3],
    pub size_high: u32,
    pub size_low: u32,
    pub reserved: [u32; 2],
    pub name: [u16; 260],
    pub short_name: [u16; 14],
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

/// `NMHDR`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Notice {
    pub window: u64,
    pub id: u64,
    pub code: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn RegisterClassW(class: *const Class) -> u16;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn LoadCursorW(module: u64, name: u64) -> u64;
    pub fn CreateWindowExW(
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
    pub fn CreateDialogIndirectParamW(
        instance: u64,
        template: *const u16,
        owner: u64,
        procedure: Option<Procedure>,
        parameter: u64,
    ) -> u64;
    pub fn CreateDialogParamW(
        instance: u64,
        name: u64,
        owner: u64,
        procedure: Option<Procedure>,
        parameter: u64,
    ) -> u64;
    pub fn CreateDialogParamA(
        instance: u64,
        name: u64,
        owner: u64,
        procedure: Option<Procedure>,
        parameter: u64,
    ) -> u64;
    pub fn DialogBoxIndirectParamW(
        instance: u64,
        template: *const u16,
        owner: u64,
        procedure: Option<Procedure>,
        parameter: u64,
    ) -> i64;
    pub fn DialogBoxParamW(
        instance: u64,
        name: u64,
        owner: u64,
        procedure: Option<Procedure>,
        parameter: u64,
    ) -> i64;
    pub fn EndDialog(dialog: u64, result: i64) -> i32;
    pub fn DestroyWindow(window: u64) -> i32;
    pub fn IsWindow(window: u64) -> i32;
    pub fn EnableWindow(window: u64, enable: i32) -> i32;
    pub fn DefWindowProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn SendMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn PostMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> i32;
    pub fn GetWindowLongPtrW(window: u64, at: i32) -> i64;
    pub fn SetWindowLongPtrW(window: u64, at: i32, value: i64) -> i64;
    pub fn GetPropW(window: u64, name: *const u16) -> u64;
    pub fn SetPropW(window: u64, name: *const u16, value: u64) -> i32;
    pub fn RemovePropW(window: u64, name: *const u16) -> u64;
    pub fn GetParent(window: u64) -> u64;
    pub fn GetWindow(window: u64, which: u32) -> u64;
    pub fn GetDlgItem(dialog: u64, id: i32) -> u64;
    pub fn GetDlgCtrlID(window: u64) -> i32;
    pub fn GetClientRect(window: u64, area: *mut Rect) -> i32;
    pub fn GetWindowRect(window: u64, area: *mut Rect) -> i32;
    pub fn MapWindowPoints(from: u64, to: u64, points: *mut Point, count: u32) -> i32;
    pub fn SetWindowPos(
        window: u64,
        after: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    pub fn ShowWindow(window: u64, how: i32) -> i32;
    pub fn GetWindowTextW(window: u64, text: *mut u16, size: i32) -> i32;
    pub fn GetWindowTextLengthW(window: u64) -> i32;
    pub fn SetWindowTextW(window: u64, text: *const u16) -> i32;
    pub fn GetFocus() -> u64;
    pub fn SetFocus(window: u64) -> u64;
    pub fn SetCapture(window: u64) -> u64;
    pub fn ReleaseCapture() -> i32;
    pub fn GetCapture() -> u64;
    pub fn BeginPaint(window: u64, paint: *mut Paint) -> u64;
    pub fn EndPaint(window: u64, paint: *const Paint) -> i32;
    pub fn MiosPalette() -> u64;
    pub fn InvalidateRect(window: u64, area: *const Rect, erase: i32) -> i32;
    pub fn GetDC(window: u64) -> u64;
    pub fn ReleaseDC(window: u64, context: u64) -> i32;
    pub fn CreatePopupMenu() -> u64;
    pub fn DestroyMenu(menu: u64) -> i32;
    pub fn AppendMenuW(menu: u64, flags: u32, id: u64, text: *const u16) -> i32;
    pub fn TrackPopupMenu(
        menu: u64,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        window: u64,
        area: *const Rect,
    ) -> i32;
    pub fn GetSysColorBrush(index: i32) -> u64;
    pub fn FillRect(context: u64, area: *const Rect, brush: u64) -> i32;
    pub fn DestroyIcon(icon: u64) -> i32;
    pub fn MonitorFromPoint(at: Point, how: u32) -> u64;
    pub fn GetMonitorInfoW(monitor: u64, info: *mut Monitor) -> i32;
    pub fn AdjustWindowRectEx(area: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
    pub fn MessageBoxW(owner: u64, text: *const u16, title: *const u16, kind: u32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn CreateSolidBrush(color: u32) -> u64;
    pub fn SelectObject(context: u64, object: u64) -> u64;
    pub fn GetTextExtentPoint32W(c: u64, text: *const u16, count: i32, size: *mut Point) -> i32;
    pub fn DeleteObject(object: u64) -> i32;
    pub fn CreateFontIndirectW(font: *const LogFont) -> u64;
    pub fn SetTextColor(context: u64, color: u32) -> u32;
    pub fn SetBkMode(context: u64, mode: i32) -> i32;
    pub fn SetDIBitsToDevice(
        context: u64,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        source_x: i32,
        source_y: i32,
        start: u32,
        lines: u32,
        bits: *const u32,
        info: *const BitmapHeader,
        usage: u32,
    ) -> i32;
    pub fn CreateDCW(driver: *const u8, device: *const u8, port: u64, mode: *const u8) -> u64;
    pub fn CreateDCA(driver: *const u8, device: *const u8, port: u64, mode: *const u8) -> u64;
    // In Windows they are from `winspool.drv`, which here is the same DLL.
    pub fn GetDefaultPrinterA(name: *mut u8, size: *mut u32) -> i32;
    pub fn DocumentPropertiesW(
        window: u64,
        printer: u64,
        name: *const u16,
        target: *mut u8,
        source: *const u8,
        mode: u32,
    ) -> i32;
    pub fn DocumentPropertiesA(
        window: u64,
        printer: u64,
        name: *const u8,
        target: *mut u8,
        source: *const u8,
        mode: u32,
    ) -> i32;
    pub fn DeviceCapabilitiesW(
        name: *const u16,
        port: u64,
        what: u16,
        target: *mut u8,
        mode: u64,
    ) -> i32;
    pub fn EnumFontFamiliesExW(
        context: u64,
        wanted: *const LogFont,
        told: unsafe extern "system" fn(*const LogFont, u64, u32, u64) -> i32,
        data: u64,
        flags: u32,
    ) -> i32;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    pub fn InitCommonControlsEx(asked: *const [u32; 2]) -> i32;
    pub fn ImageList_Create(width: i32, height: i32, flags: u32, count: i32, grow: i32) -> u64;
    pub fn ImageList_Destroy(list: u64) -> i32;
    pub fn ImageList_ReplaceIcon(list: u64, at: i32, icon: u64) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub fn SHGetFileInfoW(
        path: *const u16,
        attributes: u32,
        target: *mut FileInfo,
        size: u32,
        flags: u32,
    ) -> u64;
    pub fn SHGetFolderPathW(owner: u64, which: i32, token: u64, how: u32, target: *mut u16) -> i32;
    pub fn SHSimpleIDListFromPath(path: *const u16) -> *mut u8;
    pub fn SHCreateItemFromIDList(list: *const u8, id: *const u8, item: *mut u64) -> i32;
    pub fn SHCreateShellItemArrayFromIDLists(n: u32, lists: *const *mut u8, array: *mut u64)
    -> i32;
    pub fn SHParseDisplayName(
        name: *const u16,
        context: u64,
        target: *mut *mut u8,
        wanted: u32,
        attributes: *mut u32,
    ) -> i32;
    // In Windows they are from `shlwapi.dll`, which here is the same DLL.
    pub fn PathMatchSpecW(name: *const u16, patterns: *const u16) -> i32;
    pub fn StrCmpLogicalW(first: *const u16, second: *const u16) -> i32;
}

#[link(name = "combase")]
unsafe extern "system" {
    pub fn CoTaskMemAlloc(size: usize) -> *mut u8;
    pub fn CoTaskMemFree(block: *mut u8);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetCurrentThreadId() -> u32;
    pub fn GlobalLock(block: u64) -> u64;
    pub fn GlobalAlloc(flags: u32, size: usize) -> u64;
    pub fn GlobalSize(block: u64) -> usize;
    pub fn GlobalFree(block: u64) -> u64;
    pub fn GetLocaleInfoW(locale: u32, what: u32, target: *mut u16, size: i32) -> i32;
    pub fn GlobalUnlock(block: u64) -> i32;
    pub fn FindFirstFileW(pattern: *const u16, found: *mut Found) -> u64;
    pub fn FindNextFileW(search: u64, found: *mut Found) -> i32;
    pub fn FindClose(search: u64) -> i32;
    pub fn GetFileAttributesW(path: *const u16) -> u32;
    pub fn GetLogicalDrives() -> u32;
    pub fn GetFullPathNameW(p: *const u16, size: u32, target: *mut u16, name: u64) -> u32;
    pub fn GetCurrentDirectoryW(size: u32, target: *mut u16) -> u32;
    pub fn SetCurrentDirectoryW(path: *const u16) -> i32;
    pub fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    pub fn MoveFileW(from: *const u16, to: *const u16) -> i32;
    pub fn FileTimeToLocalFileTime(time: *const FileTime, local: *mut FileTime) -> i32;
    pub fn FileTimeToSystemTime(time: *const FileTime, parts: *mut SystemTime) -> i32;
}

pub mod ws {
    pub const POPUP: u32 = 0x8000_0000;
    pub const CHILD: u32 = 0x4000_0000;
    pub const VISIBLE: u32 = 0x1000_0000;
    pub const CLIP_SIBLINGS: u32 = 0x0400_0000;
    pub const CLIP_CHILDREN: u32 = 0x0200_0000;
    pub const CAPTION: u32 = 0x00C0_0000;
    pub const VERTICAL_SCROLL: u32 = 0x0020_0000;
    pub const SYSTEM_MENU: u32 = 0x0008_0000;
    pub const SIZE_FRAME: u32 = 0x0004_0000;
    pub const GROUP: u32 = 0x0002_0000;
    pub const TAB_STOP: u32 = 0x0001_0000;

    pub const EX_DIALOG_FRAME: u32 = 0x1;
    pub const EX_SUNKEN: u32 = 0x200;
    pub const EX_CONTROL_PARENT: u32 = 0x1_0000;
}

/// Options of `SetWindowPos`.
pub mod swp {
    pub const NO_ORDER: u32 = 4;
    pub const NO_ACTIVATE: u32 = 0x10;
}

pub mod wm {
    pub const DESTROY: u32 = 0x0002;
    pub const SIZE: u32 = 0x0005;
    pub const SET_FOCUS: u32 = 0x0007;
    pub const KILL_FOCUS: u32 = 0x0008;
    pub const PAINT: u32 = 0x000F;
    pub const CLOSE: u32 = 0x0010;
    pub const GET_LIMITS: u32 = 0x0024;
    pub const SET_FONT: u32 = 0x0030;
    pub const GET_FONT: u32 = 0x0031;
    pub const NOTIFY: u32 = 0x004E;
    pub const NC_DESTROY: u32 = 0x0082;
    pub const GET_DIALOG_CODE: u32 = 0x0087;
    pub const KEY_DOWN: u32 = 0x0100;
    pub const INIT_DIALOG: u32 = 0x0110;
    pub const COMMAND: u32 = 0x0111;
    pub const CONTROL_COLOR_STATIC: u32 = 0x0138;
    pub const MOUSE_MOVE: u32 = 0x0200;
    pub const LEFT_DOWN: u32 = 0x0201;
    pub const LEFT_UP: u32 = 0x0202;
    pub const LEFT_DOUBLE: u32 = 0x0203;
    pub const APP: u32 = 0x8000;
}

pub mod key {
    pub const BACK: u32 = 0x08;
    pub const SPACE: u64 = 0x20;
    pub const LEFT: u64 = 0x25;
    pub const UP: u64 = 0x26;
    pub const RIGHT: u64 = 0x27;
    pub const DOWN: u64 = 0x28;
    pub const F2: u32 = 0x71;
    pub const F5: u32 = 0x74;
}

pub const fn low(value: u64) -> i32 {
    value as i16 as i32
}

pub const fn high(value: u64) -> i32 {
    (value >> 16) as i16 as i32
}
