//! What is used from the other DLLs and from the kernel, and the Windows constants.

use alloc::vec::Vec;
use comun::nt::Status;
pub use comun::window::*;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtUserWindowControl(operation: u32, window: u64, a: u64, b: u64, c: u64, d: u64) -> Status;
    pub fn RtlNtStatusToDosError(status: Status) -> u32;
    pub fn NtWaitForMultipleObjects(
        count: u32,
        handles: *const u64,
        any: u32,
        alertable: u8,
        timeout: *const i64,
    ) -> Status;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetLastError() -> u32;
    pub fn LoadLibraryW(name: *const u16) -> u64;
    pub fn MiosAsksForNewControls() -> i32;
    pub fn MiosLockSession(is_disconnected: i32) -> i32;
    pub fn SetLastError(error: u32);
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetModuleHandleW(name: *const u16) -> u64;
    pub fn GetTickCount() -> u32;
    pub fn LocalAlloc(flags: u32, size: usize) -> u64;
    pub fn LocalFree(block: u64) -> u64;
    pub fn LocalSize(block: u64) -> usize;
    pub fn CompareStringW(
        locale: u32,
        flags: u32,
        first: *const u16,
        first_length: i32,
        second: *const u16,
        second_length: i32,
    ) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn MiosCreateWindowDC(
        window: u64,
        bitmap: u64,
        area: *const Rect,
        limit: *const Rect,
        immediate: i32,
    ) -> u64;
    pub fn MiosUpdateWindowDC(context: u64, bitmap: u64, area: *const Rect);
    pub fn MiosPresent(context: u64);
    pub fn MiosBackgroundDrawn(context: u64);
    pub fn MiosCreateScreenDC(width: i32, height: i32) -> u64;
    pub fn MiosWindowOf(context: u64) -> u64;
    pub fn GdiFlush() -> i32;
    pub fn CreateCompatibleDC(context: u64) -> u64;
    pub fn DeleteDC(context: u64) -> i32;
    pub fn SelectObject(context: u64, object: u64) -> u64;
    pub fn DeleteObject(object: u64) -> i32;
    pub fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> u64;
    pub fn ExtCreateRegion(change: *const [f32; 6], size: u32, data: *const u32) -> u64;
    pub fn GetRegionData(region: u64, size: u32, data: *mut u32) -> u32;
    pub fn CombineRgn(target: u64, first: u64, second: u64, mode: i32) -> i32;
    pub fn GetRgnBox(region: u64, area: *mut Rect) -> i32;
    pub fn GetStockObject(index: i32) -> u64;
    pub fn CreateSolidBrush(color: u32) -> u64;
    pub fn PatBlt(context: u64, x: i32, y: i32, width: i32, height: i32, rop: u32) -> i32;
    pub fn BitBlt(
        context: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        rop: u32,
    ) -> i32;
    pub fn GetPixel(context: u64, x: i32, y: i32) -> u32;
    pub fn SetPixelV(context: u64, x: i32, y: i32, color: u32) -> i32;
    pub fn SetTextColor(context: u64, color: u32) -> u32;
    pub fn SetBkColor(context: u64, color: u32) -> u32;
    pub fn SetBkMode(context: u64, mode: i32) -> i32;
    pub fn ExcludeClipRect(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    pub fn SetTextAlign(context: u64, align: u32) -> u32;
    pub fn TextOutW(context: u64, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    pub fn ExtTextOutW(
        context: u64,
        x: i32,
        y: i32,
        options: u32,
        area: *const Rect,
        text: *const u16,
        count: u32,
        spacing: *const i32,
    ) -> i32;
    pub fn GetTextExtentPoint32W(
        context: u64,
        text: *const u16,
        count: i32,
        size: *mut Point,
    ) -> i32;
    pub fn SaveDC(context: u64) -> i32;
    pub fn RestoreDC(context: u64, saved: i32) -> i32;
    pub fn IntersectClipRect(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    pub fn GetClipBox(context: u64, area: *mut Rect) -> i32;
    pub fn CreateFontW(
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
    ) -> u64;
}

/// What `GetPixel` gives where drawing is not possible.
pub const INVALID_COLOR: u32 = u32::MAX;
pub const SRCCOPY: u32 = 0x00CC_0020;
pub const PATCOPY: u32 = 0x00F0_0021;
pub const PATINVERT: u32 = 0x005A_0049;
pub const WHITE_BRUSH: i32 = 0;
pub const DSTINVERT: u32 = 0x0055_0009;
pub const DEFAULT_GUI_FONT: i32 = 17;

pub mod error {
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const INVALID_HANDLE: u32 = 6;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const INSUFFICIENT_BUFFER: u32 = 122;
    pub const INVALID_WINDOW: u32 = 1400;
    pub const INVALID_MENU: u32 = 1401;
    pub const CLASS_NOT_FOUND: u32 = 1407;
    pub const INVALID_INDEX: u32 = 1413;
    pub const CLASS_EXISTS: u32 = 1410;
    pub const CLASS_IN_USE: u32 = 1412;
    pub const CLIPBOARD_NOT_OPEN: u32 = 1418;
    pub const NO_SCROLL_BARS: u32 = 1447;
    pub const MENU_ITEM_NOT_FOUND: u32 = 1456;
    pub const TIMEOUT: u32 = 1460;
}

pub mod ws {
    pub const POPUP: u32 = 0x8000_0000;
    pub const CLIP_SIBLINGS: u32 = 0x0400_0000;
    pub const VERTICAL_SCROLL: u32 = 0x0020_0000;
    pub const HORIZONTAL_SCROLL: u32 = 0x0010_0000;
    pub const MAXIMIZED: u32 = 0x0100_0000;
    pub const CAPTION: u32 = 0x00C0_0000;
    pub const BORDER: u32 = 0x0080_0000;
    pub const DIALOG_FRAME: u32 = 0x0040_0000;
    pub const SYSTEM_MENU: u32 = 0x0008_0000;
    pub const THICK_FRAME: u32 = 0x0004_0000;
    pub const MINIMIZE_BOX: u32 = 0x0002_0000;
    pub const MAXIMIZE_BOX: u32 = 0x0001_0000;
    pub const TAB_STOP: u32 = 0x0001_0000;
    pub const GROUP: u32 = 0x0002_0000;

    pub const EX_DIALOG_FRAME: u32 = 0x0001;
    pub const EX_NO_PARENT_NOTIFY: u32 = 0x0004;
    pub const EX_WINDOW_EDGE: u32 = 0x0100;
    pub const EX_CLIENT_EDGE: u32 = 0x0200;
    pub const EX_CONTROL_PARENT: u32 = 0x0001_0000;
    pub const EX_STATIC_EDGE: u32 = 0x0002_0000;
}

pub mod wm {
    pub const CREATE: u32 = 0x0001;
    pub const DESTROY: u32 = 0x0002;
    pub const MOVE: u32 = 0x0003;
    pub const SIZE: u32 = 0x0005;
    pub const ACTIVATE: u32 = 0x0006;
    pub const SET_FOCUS: u32 = 0x0007;
    pub const KILL_FOCUS: u32 = 0x0008;
    pub const ENABLE: u32 = 0x000A;
    pub const SET_TEXT: u32 = 0x000C;
    pub const GET_TEXT: u32 = 0x000D;
    pub const GET_TEXT_LENGTH: u32 = 0x000E;
    pub const PAINT: u32 = 0x000F;
    pub const CLOSE: u32 = 0x0010;
    pub const QUERY_END_SESSION: u32 = 0x0011;
    pub const QUIT: u32 = 0x0012;
    pub const QUERY_OPEN: u32 = 0x0013;
    pub const ERASE_BACKGROUND: u32 = 0x0014;
    pub const SHOW_WINDOW: u32 = 0x0018;
    pub const SYSTEM_COLOR_CHANGE: u32 = 0x0015;
    pub const SETTING_CHANGE: u32 = 0x001A;
    pub const INPUT_LANGUAGE_REQUEST: u32 = 0x0050;
    pub const INPUT_LANGUAGE_CHANGE: u32 = 0x0051;
    pub const DISPLAY_CHANGE: u32 = 0x007E;
    pub const ACTIVATE_APP: u32 = 0x001C;
    pub const SET_CURSOR: u32 = 0x0020;
    pub const MOUSE_ACTIVATE: u32 = 0x0021;
    pub const GET_MIN_MAX_INFO: u32 = 0x0024;
    pub const KEY_TO_ITEM: u32 = 0x002E;
    pub const CHAR_TO_ITEM: u32 = 0x002F;
    pub const SET_FONT: u32 = 0x0030;
    pub const GET_FONT: u32 = 0x0031;
    pub const QUERY_DRAG_ICON: u32 = 0x0037;
    pub const COMPARE_ITEM: u32 = 0x0039;
    pub const POS_CHANGING: u32 = 0x0046;
    pub const POS_CHANGED: u32 = 0x0047;
    pub const CONTEXT_MENU: u32 = 0x007B;
    pub const STYLE_CHANGING: u32 = 0x007C;
    pub const STYLE_CHANGED: u32 = 0x007D;
    pub const GET_ICON: u32 = 0x007F;
    pub const SET_ICON: u32 = 0x0080;
    pub const NC_CREATE: u32 = 0x0081;
    pub const NC_DESTROY: u32 = 0x0082;
    pub const NC_CALC_SIZE: u32 = 0x0083;
    pub const NC_HIT_TEST: u32 = 0x0084;
    pub const NC_PAINT: u32 = 0x0085;
    pub const NC_ACTIVATE: u32 = 0x0086;
    pub const GET_DIALOG_CODE: u32 = 0x0087;
    pub const NC_MOUSE_MOVE: u32 = 0x00A0;
    pub const NC_LEFT_DOWN: u32 = 0x00A1;
    pub const NC_LEFT_DOUBLE: u32 = 0x00A3;
    pub const NC_RIGHT_UP: u32 = 0x00A5;
    pub const KEY_DOWN: u32 = 0x0100;
    pub const KEY_UP: u32 = 0x0101;
    pub const CHAR: u32 = 0x0102;
    pub const SYSTEM_KEY_DOWN: u32 = 0x0104;
    pub const SYSTEM_KEY_UP: u32 = 0x0105;
    pub const SYSTEM_CHAR: u32 = 0x0106;
    pub const COMMAND: u32 = 0x0111;
    pub const SYSTEM_COMMAND: u32 = 0x0112;
    pub const TIMER: u32 = 0x0113;
    pub const HORIZONTAL_SCROLL: u32 = 0x0114;
    pub const VERTICAL_SCROLL: u32 = 0x0115;
    pub const INIT_MENU: u32 = 0x0116;
    pub const INIT_MENU_POPUP: u32 = 0x0117;
    pub const ENTER_IDLE: u32 = 0x0121;
    pub const CONTROL_COLOR_FIRST: u32 = 0x0132;
    pub const CONTROL_COLOR_LIST: u32 = 0x0134;
    pub const CONTROL_COLOR_BUTTON: u32 = 0x0135;
    pub const CONTROL_COLOR_DIALOG: u32 = 0x0136;
    pub const CONTROL_COLOR_SCROLL_BAR: u32 = 0x0137;
    pub const CONTROL_COLOR_STATIC: u32 = 0x0138;
    pub const MOUSE_MOVE: u32 = 0x0200;
    pub const LEFT_DOWN: u32 = 0x0201;
    pub const LEFT_UP: u32 = 0x0202;
    pub const LEFT_DOUBLE: u32 = 0x0203;
    pub const RIGHT_DOWN: u32 = 0x0204;
    pub const RIGHT_UP: u32 = 0x0205;
    pub const MIDDLE_DOWN: u32 = 0x0207;
    pub const WHEEL: u32 = 0x020A;
    pub const PARENT_NOTIFY: u32 = 0x0210;
    pub const ENTER_MENU_LOOP: u32 = 0x0211;
    pub const EXIT_MENU_LOOP: u32 = 0x0212;
    pub const SIZING: u32 = 0x0214;
    pub const CAPTURE_CHANGED: u32 = 0x0215;
    pub const CANCEL_MODE: u32 = 0x001F;
    pub const MOVING: u32 = 0x0216;
    pub const ENTER_SIZE_MOVE: u32 = 0x0231;
    pub const EXIT_SIZE_MOVE: u32 = 0x0232;
    pub const DRAW_CLIPBOARD: u32 = 0x0308;
    pub const CHANGE_CLIPBOARD_CHAIN: u32 = 0x030D;
    pub const PRINT_CLIENT: u32 = 0x0318;
}

/// Keys handled by the controls.
pub mod key {
    pub const TAB: u64 = 0x09;
    pub const RETURN: u64 = 0x0D;
    pub const SHIFT: u64 = 0x10;
    pub const CONTROL: u64 = 0x11;
    pub const ESCAPE: u64 = 0x1B;
    pub const SPACE: u64 = 0x20;
    pub const INSERT: u64 = 0x2D;
    pub const DELETE: u64 = 0x2E;
    pub const PAGE_UP: u64 = 0x21;
    pub const PAGE_DOWN: u64 = 0x22;
    pub const END: u64 = 0x23;
    pub const HOME: u64 = 0x24;
    pub const LEFT: u64 = 0x25;
    pub const UP: u64 = 0x26;
    pub const RIGHT: u64 = 0x27;
    pub const DOWN: u64 = 0x28;
}

/// Areas of a window, the answers to `WM_NCHITTEST`.
pub mod hit {
    pub const TRANSPARENT: i32 = -1;
    pub const NOWHERE: i32 = 0;
    pub const CLIENT: i32 = 1;
    pub const CAPTION: i32 = 2;
    pub const SIZE_CORNER: i32 = 4;
    pub const MENU: i32 = 5;
    pub const HORIZONTAL_SCROLL: i32 = 6;
    pub const VERTICAL_SCROLL: i32 = 7;
    pub const MINIMIZE: i32 = 8;
    pub const MAXIMIZE: i32 = 9;
    pub const LEFT: i32 = 10;
    pub const RIGHT: i32 = 11;
    pub const TOP: i32 = 12;
    pub const TOP_LEFT: i32 = 13;
    pub const TOP_RIGHT: i32 = 14;
    pub const BOTTOM: i32 = 15;
    pub const BOTTOM_LEFT: i32 = 16;
    pub const BOTTOM_RIGHT: i32 = 17;
    pub const BORDER: i32 = 18;
    pub const CLOSE: i32 = 20;
}

/// Requests something from the kernel. If it fails, leaves the error for `GetLastError`.
pub fn request(number: u32, window: u64, [a, b, c, d]: [u64; 4]) -> Result<(), Status> {
    // SAFETY: the kernel checks the pointers.
    let status = unsafe { NtUserWindowControl(number, window, a, b, c, d) };
    if status.is_success() {
        return Ok(());
    }
    // SAFETY: it only translates and stores a number.
    unsafe {
        SetLastError(match status {
            Status::INVALID_HANDLE => error::INVALID_WINDOW,
            _ => RtlNtStatusToDosError(status),
        })
    };
    Err(status)
}

pub fn address<T>(value: &mut T) -> u64 {
    &raw mut *value as u64
}

/// Data of a window, of any process.
pub fn info(window: u64) -> Option<WindowInfo> {
    let mut info = WindowInfo::default();
    request(operation::INFO, window, [address(&mut info), 0, 0, 0]).ok()?;
    Some(info)
}

pub fn state() -> InputState {
    let mut state = InputState::default();
    let _ = request(operation::STATE, 0, [address(&mut state), 0, 0, 0]);
    state
}

/// Windows contained in another, or the top-level ones, from top to bottom.
pub fn children(window: u64) -> Vec<u64> {
    let mut found = alloc::vec![0; 64];
    loop {
        let mut count = 0u32;
        let target = found.as_mut_ptr() as u64;
        let capacity = found.len() as u64;
        let asked = [target, capacity, address(&mut count), 0];
        if request(operation::CHILDREN, window, asked).is_err() {
            return Vec::new();
        }
        let complete = count as usize <= found.len();
        found.resize(count as usize, 0);
        if complete {
            return found;
        }
    }
}

pub fn set_error(error: u32) {
    // SAFETY: it only stores a number.
    unsafe { SetLastError(error) };
}

pub fn thread_id() -> u32 {
    // SAFETY: it only reads the TEB.
    unsafe { GetCurrentThreadId() }
}

pub const fn pack(x: i32, y: i32) -> u64 {
    (y as u16 as u64) << 16 | x as u16 as u64
}

pub const fn low(value: u64) -> i32 {
    value as i16 as i32
}

pub const fn high(value: u64) -> i32 {
    (value >> 16) as i16 as i32
}
