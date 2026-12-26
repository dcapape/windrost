//! Lo que se usa de las demás DLL, y las constantes de Windows.

pub use comun::window::{Message, Rect};

/// Función de una ventana.
pub type Procedure = unsafe extern "system" fn(u64, u32, u64, u64) -> u64;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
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

/// `SCROLLINFO`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ScrollInfo {
    pub size: u32,
    pub mask: u32,
    pub minimum: i32,
    pub maximum: i32,
    pub page: u32,
    pub position: i32,
    pub tracked: i32,
}

/// `TRACKMOUSEEVENT`.
#[repr(C)]
pub struct Track {
    pub size: u32,
    pub flags: u32,
    pub window: u64,
    pub hover_time: u32,
}

/// `CREATESTRUCTW`.
#[repr(C)]
pub struct Creation {
    pub parameter: u64,
    pub instance: u64,
    pub menu: u64,
    pub parent: u64,
    pub height: i32,
    pub width: i32,
    pub y: i32,
    pub x: i32,
    pub style: u32,
    pub title: *const u16,
    pub class: *const u16,
    pub ex_style: u32,
}

/// `WINDOWPOS`.
#[repr(C)]
pub struct Position {
    pub window: u64,
    pub after: u64,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub flags: u32,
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
#[derive(Clone, Copy)]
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
    pub precision: [u8; 4],
    pub name: [u16; 32],
}

/// Principio de `TEXTMETRICW`.
#[repr(C)]
#[derive(Default)]
pub struct TextMetrics {
    pub height: i32,
    pub ascent: i32,
    pub descent: i32,
    pub internal: i32,
    pub external: i32,
    pub average: i32,
    pub rest: [u32; 9],
}

/// `ICONINFO`.
#[repr(C)]
#[derive(Default)]
pub struct IconInfo {
    pub is_icon: i32,
    pub hot_x: u32,
    pub hot_y: u32,
    pub mask: u64,
    pub color: u64,
}

/// `BITMAPINFOHEADER`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct BitmapHeader {
    pub size: u32,
    pub width: i32,
    pub height: i32,
    pub planes: u16,
    pub depth: u16,
    pub compression: u32,
    pub image_size: u32,
    pub resolution: [i32; 2],
    pub used: u32,
    pub important: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn RegisterClassW(class: *const Class) -> u16;
    pub fn LoadCursorW(module: u64, name: u64) -> u64;
    pub fn SetCursor(cursor: u64) -> u64;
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
    pub fn DestroyWindow(window: u64) -> i32;
    pub fn IsWindow(window: u64) -> i32;
    pub fn IsWindowUnicode(window: u64) -> i32;
    pub fn IsWindowVisible(window: u64) -> i32;
    pub fn IsWindowEnabled(window: u64) -> i32;
    pub fn EnableWindow(window: u64, enable: i32) -> i32;
    pub fn DefWindowProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn CallWindowProcW(procedure: u64, window: u64, message: u32, w: u64, l: u64) -> u64;
    pub fn SendMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn PostMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> i32;
    pub fn PeekMessageW(m: *mut Message, window: u64, first: u32, last: u32, how: u32) -> i32;
    pub fn GetMessageW(message: *mut Message, window: u64, first: u32, last: u32) -> i32;
    pub fn TranslateMessage(message: *const Message) -> i32;
    pub fn DispatchMessageW(message: *const Message) -> u64;
    pub fn IsDialogMessageW(dialog: u64, message: *const Message) -> i32;
    pub fn PostQuitMessage(code: i32);
    pub fn WaitMessage() -> i32;
    pub fn GetWindowLongPtrW(window: u64, at: i32) -> i64;
    pub fn SetWindowLongPtrW(window: u64, at: i32, value: i64) -> i64;
    pub fn SetWindowLongPtrA(window: u64, at: i32, value: i64) -> i64;
    pub fn CallWindowProcA(procedure: u64, window: u64, message: u32, w: u64, l: u64) -> u64;
    pub fn UpdateLayeredWindow(
        window: u64,
        screen: u64,
        position: *const Point,
        size: *const Point,
        source: u64,
        source_position: *const Point,
        key: u32,
        blend: *const [u8; 4],
        flags: u32,
    ) -> i32;
    pub fn GetPropW(window: u64, name: u64) -> u64;
    pub fn SetPropW(window: u64, name: *const u16, value: u64) -> i32;
    pub fn RemovePropW(window: u64, name: *const u16) -> u64;
    pub fn GetParent(window: u64) -> u64;
    pub fn SetParent(window: u64, parent: u64) -> u64;
    pub fn GetWindow(window: u64, which: u32) -> u64;
    pub fn GetAncestor(window: u64, which: u32) -> u64;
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
    pub fn MoveWindow(window: u64, x: i32, y: i32, width: i32, height: i32, redraw: i32) -> i32;
    pub fn ShowWindow(window: u64, how: i32) -> i32;
    pub fn UpdateWindow(window: u64) -> i32;
    pub fn GetWindowTextW(window: u64, text: *mut u16, size: i32) -> i32;
    pub fn GetWindowTextLengthW(window: u64) -> i32;
    pub fn SetWindowTextW(window: u64, text: *const u16) -> i32;
    pub fn GetFocus() -> u64;
    pub fn SetFocus(window: u64) -> u64;
    pub fn GetActiveWindow() -> u64;
    pub fn GetCapture() -> u64;
    pub fn SetCapture(window: u64) -> u64;
    pub fn ReleaseCapture() -> i32;
    pub fn GetKeyState(key: i32) -> i16;
    pub fn GetCursorPos(at: *mut Point) -> i32;
    pub fn WindowFromPoint(at: Point) -> u64;
    pub fn GetMessageTime() -> i32;
    pub fn GetMessagePos() -> u32;
    pub fn SetTimer(window: u64, id: u64, ms: u32, function: u64) -> u64;
    pub fn KillTimer(window: u64, id: u64) -> i32;
    pub fn TrackMouseEvent(track: *mut Track) -> i32;
    pub fn BeginPaint(window: u64, paint: *mut Paint) -> u64;
    pub fn EndPaint(window: u64, paint: *const Paint) -> i32;
    pub fn InvalidateRect(window: u64, area: *const Rect, erase: i32) -> i32;
    pub fn RedrawWindow(window: u64, area: *const Rect, region: u64, flags: u32) -> i32;
    pub fn GetDC(window: u64) -> u64;
    pub fn GetDCEx(window: u64, region: u64, flags: u32) -> u64;
    pub fn GetWindowDC(window: u64) -> u64;
    pub fn ReleaseDC(window: u64, context: u64) -> i32;
    pub fn SetScrollInfo(window: u64, bar: i32, info: *const ScrollInfo, redraw: i32) -> i32;
    pub fn GetScrollInfo(window: u64, bar: i32, info: *mut ScrollInfo) -> i32;
    pub fn SetScrollPos(window: u64, bar: i32, position: i32, redraw: i32) -> i32;
    pub fn GetScrollPos(window: u64, bar: i32) -> i32;
    pub fn SetScrollRange(window: u64, bar: i32, first: i32, last: i32, redraw: i32) -> i32;
    pub fn GetScrollRange(window: u64, bar: i32, first: *mut i32, last: *mut i32) -> i32;
    pub fn ShowScrollBar(window: u64, bar: i32, show: i32) -> i32;
    pub fn EnableScrollBar(window: u64, bar: u32, arrows: u32) -> i32;
    pub fn GetSysColor(index: i32) -> u32;
    pub fn GetSysColorBrush(index: i32) -> u64;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn FillRect(context: u64, area: *const Rect, brush: u64) -> i32;
    pub fn DrawFocusRect(context: u64, area: *const Rect) -> i32;
    pub fn DrawTextW(
        context: u64,
        text: *const u16,
        count: i32,
        area: *mut Rect,
        options: u32,
    ) -> i32;
    pub fn DrawIconEx(
        context: u64,
        x: i32,
        y: i32,
        icon: u64,
        width: i32,
        height: i32,
        step: u32,
        brush: u64,
        flags: u32,
    ) -> i32;
    pub fn DestroyIcon(icon: u64) -> i32;
    pub fn CreateIconIndirect(info: *const IconInfo) -> u64;
    pub fn GetIconInfo(icon: u64, info: *mut IconInfo) -> i32;
    pub fn LoadIconW(module: u64, name: u64) -> u64;
    pub fn LoadImageW(
        module: u64,
        name: u64,
        kind: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> u64;
    pub fn LoadStringW(module: u64, id: u32, target: *mut u16, size: i32) -> i32;
    pub fn GetClassNameW(window: u64, target: *mut u16, size: i32) -> i32;
    pub fn MonitorFromPoint(at: Point, how: u32) -> u64;
    pub fn GetMonitorInfoW(monitor: u64, info: *mut Monitor) -> i32;
    pub fn SystemParametersInfoW(action: u32, value: u32, data: u64, flags: u32) -> i32;
    pub fn AdjustWindowRectEx(area: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
    pub fn MapDialogRect(dialog: u64, area: *mut Rect) -> i32;
    pub fn CreateDialogIndirectParamW(
        instance: u64,
        template: *const u8,
        owner: u64,
        procedure: u64,
        parameter: u64,
    ) -> u64;
    pub fn GetNextDlgTabItem(dialog: u64, control: u64, previous: i32) -> u64;
    pub fn GetDlgItem(dialog: u64, id: i32) -> u64;
    pub fn GetDlgCtrlID(window: u64) -> i32;
    pub fn MessageBeep(kind: u32) -> i32;
    pub fn CharLowerW(text: u64) -> u64;
    pub fn GetMenuItemCount(menu: u64) -> i32;
    pub fn GetMenuItemID(menu: u64, at: i32) -> u32;
    pub fn GetMenuStringW(menu: u64, id: u32, target: *mut u16, size: i32, flags: u32) -> i32;
    pub fn CheckMenuItem(menu: u64, id: u32, flags: u32) -> u32;
    pub fn GetMenuState(menu: u64, id: u32, flags: u32) -> u32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    pub fn CreateSolidBrush(color: u32) -> u64;
    pub fn DeleteObject(object: u64) -> i32;
    pub fn SelectObject(context: u64, object: u64) -> u64;
    pub fn GetStockObject(index: i32) -> u64;
    pub fn GetObjectW(object: u64, size: i32, target: *mut u8) -> i32;
    pub fn CreateCompatibleDC(context: u64) -> u64;
    pub fn DeleteDC(context: u64) -> i32;
    pub fn CreateBitmap(w: i32, h: i32, planes: u32, depth: u32, bits: *const u8) -> u64;
    pub fn GetDIBits(
        context: u64,
        bitmap: u64,
        start: u32,
        count: u32,
        bits: *mut u32,
        info: *mut BitmapHeader,
        usage: u32,
    ) -> i32;
    pub fn PatBlt(context: u64, x: i32, y: i32, w: i32, h: i32, operation: u32) -> i32;
    pub fn BitBlt(
        context: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        operation: u32,
    ) -> i32;
    pub fn GdiAlphaBlend(
        context: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        source_width: i32,
        source_height: i32,
        function: u32,
    ) -> i32;
    pub fn SetTextColor(context: u64, color: u32) -> u32;
    pub fn SetBkColor(context: u64, color: u32) -> u32;
    pub fn SetBkMode(context: u64, mode: i32) -> i32;
    pub fn GetTextExtentPoint32W(
        context: u64,
        text: *const u16,
        count: i32,
        size: *mut Point,
    ) -> i32;
    pub fn GetTextMetricsW(context: u64, metrics: *mut TextMetrics) -> i32;
    pub fn CreateFontIndirectW(font: *const LogFont) -> u64;
    pub fn SaveDC(context: u64) -> i32;
    pub fn RestoreDC(context: u64, saved: i32) -> i32;
    pub fn IntersectClipRect(context: u64, l: i32, t: i32, r: i32, b: i32) -> i32;
    pub fn GetClipBox(context: u64, area: *mut Rect) -> i32;
    pub fn SetViewportOrgEx(context: u64, x: i32, y: i32, old: *mut Point) -> i32;
    pub fn SetPixelV(context: u64, x: i32, y: i32, color: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> u64;
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetTickCount() -> u32;
    pub fn SetLastError(error: u32);
    pub fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    pub fn LocalReAlloc(block: *mut u8, size: usize, flags: u32) -> *mut u8;
    pub fn LocalFree(block: *mut u8) -> u64;
    pub fn LocalSize(block: *mut u8) -> usize;
    pub fn GetLocaleInfoW(locale: u32, kind: u32, target: *mut u16, size: i32) -> i32;
    pub fn CompareStringW(
        locale: u32,
        flags: u32,
        first: *const u16,
        first_length: i32,
        second: *const u16,
        second_length: i32,
    ) -> i32;
    pub fn FindResourceW(module: u64, name: u64, kind: u64) -> u64;
    pub fn LoadResource(module: u64, resource: u64) -> u64;
    pub fn SizeofResource(module: u64, resource: u64) -> u32;
}

pub const SRCCOPY: u32 = 0x00CC_0020;
pub const PATCOPY: u32 = 0x00F0_0021;
pub const DEFAULT_GUI_FONT: i32 = 17;

pub mod class_style {
    pub const VERTICAL_REDRAW: u32 = 1;
    pub const HORIZONTAL_REDRAW: u32 = 2;
    pub const DOUBLE_CLICKS: u32 = 8;
    pub const GLOBAL: u32 = 0x4000;
}

pub mod ws {
    pub const POPUP: u32 = 0x8000_0000;
    pub const CHILD: u32 = 0x4000_0000;
    pub const VISIBLE: u32 = 0x1000_0000;
    pub const DISABLED: u32 = 0x0800_0000;
    pub const CLIP_SIBLINGS: u32 = 0x0400_0000;
    pub const CAPTION: u32 = 0x00C0_0000;
    pub const BORDER: u32 = 0x0080_0000;
    pub const SYSTEM_MENU: u32 = 0x0008_0000;
    pub const TAB_STOP: u32 = 0x0001_0000;
    pub const VERTICAL_SCROLL: u32 = 0x0020_0000;
    pub const HORIZONTAL_SCROLL: u32 = 0x0010_0000;

    pub const EX_TOPMOST: u32 = 0x8;
    pub const EX_TRANSPARENT: u32 = 0x20;
    pub const EX_TOOL: u32 = 0x80;
    pub const EX_CONTROL_PARENT: u32 = 0x1_0000;
    pub const EX_NO_ACTIVATE: u32 = 0x0800_0000;
}

/// Opciones de `SetWindowPos`.
pub mod swp {
    pub const NO_SIZE: u32 = 1;
    pub const NO_MOVE: u32 = 2;
    pub const NO_ORDER: u32 = 4;
    pub const NO_ACTIVATE: u32 = 0x10;
    pub const FRAME_CHANGED: u32 = 0x20;
    pub const SHOW: u32 = 0x40;
    pub const HIDE: u32 = 0x80;
}

pub mod wm {
    pub const CREATE: u32 = 0x0001;
    pub const DESTROY: u32 = 0x0002;
    pub const SIZE: u32 = 0x0005;
    pub const SET_FOCUS: u32 = 0x0007;
    pub const KILL_FOCUS: u32 = 0x0008;
    pub const ENABLE: u32 = 0x000A;
    pub const SET_REDRAW: u32 = 0x000B;
    pub const SET_TEXT: u32 = 0x000C;
    pub const GET_TEXT: u32 = 0x000D;
    pub const GET_TEXT_LENGTH: u32 = 0x000E;
    pub const PAINT: u32 = 0x000F;
    pub const CLOSE: u32 = 0x0010;
    pub const QUIT: u32 = 0x0012;
    pub const ERASE_BACKGROUND: u32 = 0x0014;
    pub const SHOW_WINDOW: u32 = 0x0018;
    pub const SET_CURSOR: u32 = 0x0020;
    pub const DRAW_ITEM: u32 = 0x002B;
    pub const MEASURE_ITEM: u32 = 0x002C;
    pub const DELETE_ITEM: u32 = 0x002D;
    pub const SET_FONT: u32 = 0x0030;
    pub const GET_FONT: u32 = 0x0031;
    pub const COMPARE_ITEM: u32 = 0x0039;
    pub const POS_CHANGING: u32 = 0x0046;
    pub const POS_CHANGED: u32 = 0x0047;
    pub const NOTIFY: u32 = 0x004E;
    pub const NOTIFY_FORMAT: u32 = 0x0055;
    pub const CONTEXT_MENU: u32 = 0x007B;
    pub const STYLE_CHANGING: u32 = 0x007C;
    pub const STYLE_CHANGED: u32 = 0x007D;
    pub const NC_DESTROY: u32 = 0x0082;
    pub const NC_CALC_SIZE: u32 = 0x0083;
    pub const NC_HIT_TEST: u32 = 0x0084;
    pub const NC_PAINT: u32 = 0x0085;
    pub const GET_DIALOG_CODE: u32 = 0x0087;
    pub const NC_LEFT_DOWN: u32 = 0x00A1;
    pub const KEY_DOWN: u32 = 0x0100;
    pub const KEY_UP: u32 = 0x0101;
    pub const CHAR: u32 = 0x0102;
    pub const SYSTEM_KEY_DOWN: u32 = 0x0104;
    pub const INIT_DIALOG: u32 = 0x0110;
    pub const COMMAND: u32 = 0x0111;
    pub const TIMER: u32 = 0x0113;
    pub const HORIZONTAL_SCROLL: u32 = 0x0114;
    pub const VERTICAL_SCROLL: u32 = 0x0115;
    pub const MENU_SELECT: u32 = 0x011F;
    pub const CONTROL_COLOR_EDIT: u32 = 0x0133;
    pub const CONTROL_COLOR_STATIC: u32 = 0x0138;
    pub const MOUSE_FIRST: u32 = 0x0200;
    pub const MOUSE_MOVE: u32 = 0x0200;
    pub const LEFT_DOWN: u32 = 0x0201;
    pub const LEFT_UP: u32 = 0x0202;
    pub const LEFT_DOUBLE: u32 = 0x0203;
    pub const RIGHT_DOWN: u32 = 0x0204;
    pub const RIGHT_UP: u32 = 0x0205;
    pub const RIGHT_DOUBLE: u32 = 0x0206;
    pub const MIDDLE_DOWN: u32 = 0x0207;
    pub const WHEEL: u32 = 0x020A;
    pub const MOUSE_LAST: u32 = 0x020E;
    pub const CAPTURE_CHANGED: u32 = 0x0215;
    pub const MOUSE_LEAVE: u32 = 0x02A3;
    pub const PRINT_CLIENT: u32 = 0x0318;
    pub const USER: u32 = 0x0400;
    /// Los que comparten todos los controles comunes.
    pub const SET_BACK_COLOR: u32 = 0x2001;
    pub const SET_UNICODE: u32 = 0x2005;
    pub const GET_UNICODE: u32 = 0x2006;
    pub const SET_VERSION: u32 = 0x2007;
    pub const GET_VERSION: u32 = 0x2008;
}

pub mod key {
    pub const BACK: u64 = 0x08;
    pub const TAB: u64 = 0x09;
    pub const RETURN: u64 = 0x0D;
    pub const SHIFT: i32 = 0x10;
    pub const CONTROL: i32 = 0x11;
    pub const ESCAPE: u64 = 0x1B;
    pub const SPACE: u64 = 0x20;
    pub const PAGE_UP: u64 = 0x21;
    pub const PAGE_DOWN: u64 = 0x22;
    pub const END: u64 = 0x23;
    pub const HOME: u64 = 0x24;
    pub const LEFT: u64 = 0x25;
    pub const UP: u64 = 0x26;
    pub const RIGHT: u64 = 0x27;
    pub const DOWN: u64 = 0x28;
    pub const MULTIPLY: u64 = 0x6A;
    pub const ADD: u64 = 0x6B;
    pub const SUBTRACT: u64 = 0x6D;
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
