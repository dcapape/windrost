//! Lo que usa la vista de `user32` y de los controles comunes.

use crate::lazy::lazy;

lazy! { c"user32.dll":
    fn AppendMenuW(menu: u64, flags: u32, id: u64, text: *const u16) -> i32;
    fn ClientToScreen(window: u64, at: *mut Point) -> i32;
    fn CreatePopupMenu() -> u64;
    fn CreateWindowExW(extended: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: u64, menu: u64, module: u64, extra: u64) -> u64;
    fn DefWindowProcW(window: u64, message: u32, w: u64, l: u64) -> u64;
    fn DestroyMenu(menu: u64) -> i32;
    fn DestroyWindow(window: u64) -> i32;
    fn GetClientRect(window: u64, area: *mut Rect) -> i32;
    fn GetFocus() -> u64;
    fn GetKeyState(key: i32) -> i16;
    fn GetMenuItemCount(menu: u64) -> i32;
    fn GetWindowLongPtrW(window: u64, index: i32) -> u64;
    fn InsertMenuW(menu: u64, before: u32, flags: u32, id: u64, text: *const u16) -> i32;
    fn InvalidateRect(window: u64, area: *const Rect, erase: i32) -> i32;
    fn IsChild(parent: u64, window: u64) -> i32;
    fn KillTimer(window: u64, id: u64) -> i32;
    fn LoadCursorW(module: u64, name: u64) -> u64;
    fn MessageBeep(kind: u32) -> i32;
    fn MoveWindow(window: u64, x: i32, y: i32, width: i32, height: i32, repaint: i32) -> i32;
    fn PostMessageW(window: u64, message: u32, w: u64, l: u64) -> i32;
    fn RegisterClassExW(class: *const Class) -> u16;
    fn ScreenToClient(window: u64, at: *mut Point) -> i32;
    fn SendMessageW(window: u64, message: u32, w: u64, l: u64) -> u64;
    fn SetFocus(window: u64) -> u64;
    fn SetMenuDefaultItem(menu: u64, item: u32, by_position: u32) -> i32;
    fn SetTimer(window: u64, id: u64, ms: u32, routine: u64) -> u64;
    fn SetWindowLongPtrW(window: u64, index: i32, value: u64) -> u64;
    fn TrackPopupMenu(menu: u64, flags: u32, x: i32, y: i32, reserved: i32, window: u64, area: u64) -> i32;
}

lazy! { c"comctl32.dll":
    fn InitCommonControlsEx(classes: *const [u32; 2]) -> i32;
}

lazy! { c"ole32.dll":
    fn OleGetClipboard(target: *mut u64) -> i32;
    fn OleSetClipboard(data: u64) -> i32;
    fn RegisterDragDrop(window: u64, target: u64) -> i32;
    fn RevokeDragDrop(window: u64) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// `WNDCLASSEXW`.
#[repr(C)]
#[derive(Default)]
pub struct Class {
    pub size: u32,
    pub style: u32,
    pub procedure: Option<unsafe extern "system" fn(u64, u32, u64, u64) -> u64>,
    pub extra: [i32; 2],
    pub module: u64,
    pub icon: u64,
    pub cursor: u64,
    pub back: u64,
    pub menu: u64,
    pub name: u64,
    pub small_icon: u64,
}

pub mod wm {
    pub const SIZE: u32 = 0x5;
    pub const SET_FOCUS: u32 = 0x7;
    pub const ERASE: u32 = 0x14;
    pub const MEASURE_ITEM: u32 = 0x2C;
    pub const DRAW_ITEM: u32 = 0x2B;
    pub const NOTIFY: u32 = 0x4E;
    pub const CONTEXT_MENU: u32 = 0x7B;
    pub const NC_CREATE: u32 = 0x81;
    pub const NC_DESTROY: u32 = 0x82;
    pub const KEY_DOWN: u32 = 0x100;
    pub const SYSTEM_KEY_DOWN: u32 = 0x104;
    pub const TIMER: u32 = 0x113;
    pub const OPEN_MENU: u32 = 0x117;
    pub const APP: u32 = 0x8000;
}

/// Mensajes de la lista.
pub mod list {
    pub const SET_IMAGES: u32 = 0x1003;
    pub const SET_CALLBACK: u32 = 0x100B;
    pub const NEXT: u32 = 0x100C;
    pub const RECT: u32 = 0x100E;
    pub const POSITION: u32 = 0x1010;
    pub const HIT_TEST: u32 = 0x1012;
    pub const WIDTH: u32 = 0x101D;
    pub const SET_WIDTH: u32 = 0x101E;
    pub const SHOW: u32 = 0x1013;
    pub const EDIT_CONTROL: u32 = 0x1018;
    pub const HEADER: u32 = 0x101F;
    pub const SET_STATE: u32 = 0x102B;
    pub const STATE: u32 = 0x102C;
    pub const SET_COUNT: u32 = 0x102F;
    pub const SELECTED_COUNT: u32 = 0x1032;
    pub const SPACING: u32 = 0x1033;
    pub const SET_EXTENDED: u32 = 0x1036;
    pub const SET_ORDER: u32 = 0x103A;
    pub const ORDER: u32 = 0x103B;
    pub const MARK: u32 = 0x1042;
    pub const SET_MARK: u32 = 0x1043;
    pub const INSERT_COLUMN: u32 = 0x1061;
    pub const EDIT: u32 = 0x1076;
    pub const SET_VIEW: u32 = 0x108E;
    pub const INSERT_GROUP: u32 = 0x1091;
    pub const USE_GROUPS: u32 = 0x109D;
    pub const REMOVE_GROUPS: u32 = 0x10A0;
    pub const HEADER_SET: u32 = 0x120C;
}

/// Avisos de la lista.
pub mod told {
    pub const DOUBLE_CLICK: i32 = -3;
    pub const RETURN: i32 = -4;
    pub const FOCUS: i32 = -7;
    pub const NO_FOCUS: i32 = -8;
    pub const CHANGED: i32 = -101;
    pub const COLUMN: i32 = -108;
    pub const DRAG: i32 = -109;
    pub const RIGHT_DRAG: i32 = -111;
    pub const RANGE_CHANGED: i32 = -115;
    pub const KEY: i32 = -155;
    pub const BEGIN_EDIT: i32 = -175;
    pub const END_EDIT: i32 = -176;
    pub const GET_INFO: i32 = -177;
    pub const FIND: i32 = -179;
}

/// Estado de un elemento.
pub mod state {
    pub const FOCUSED: u32 = 1;
    pub const SELECTED: u32 = 2;
    pub const CUT: u32 = 4;
    pub const DROP_HERE: u32 = 8;
}

/// `NMHDR`.
#[repr(C)]
pub struct Notice {
    pub window: u64,
    pub id: u64,
    pub code: i32,
}

/// `LVITEMW`.
#[repr(C)]
#[derive(Default)]
pub struct Row {
    pub mask: u32,
    pub row: i32,
    pub column: i32,
    pub state: u32,
    pub state_mask: u32,
    pub text: u64,
    pub size: i32,
    pub image: i32,
    pub data: u64,
    pub rest: [u64; 4],
}
