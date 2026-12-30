//! What the controls share: where they keep their state, how they notify the window that contains
//! them and how they pass texts.

use crate::native::*;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::sort::merge_sort;

/// A control with its state, which is created and deleted with the window.
///
/// Notifications call the program, and the program may send messages to the same control or destroy
/// it. That is why, after a notification, the state is requested again with `state`, or at least it
/// is checked that what was going to be used is still there. If the control is destroyed, its state
/// lasts until it finishes handling the messages it had halfway.
pub trait Control: Sized + 'static {
    fn new(window: u64, creation: &Creation) -> Self;

    /// Changes the style before the window fully exists.
    fn created(_window: u64) {}

    fn message(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
}

/// The state of a control and the messages it is handling.
#[repr(C)]
struct Held<T> {
    /// It goes first: the address of one is that of the other.
    state: T,
    running: u32,
    is_over: bool,
}

/// The window function of a control.
pub unsafe fn dispatch<T: Control>(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const NC_CREATE: u32 = 0x81;
    unsafe {
        match message {
            NC_CREATE => {
                let state = Box::new(Held {
                    state: T::new(window, &*(lparam as *const Creation)),
                    running: 0,
                    is_over: false,
                });
                SetWindowLongPtrW(window, 0, Box::into_raw(state) as i64);
                T::created(window);
                DefWindowProcW(window, message, wparam, lparam)
            }
            wm::NC_DESTROY => {
                let state = SetWindowLongPtrW(window, 0, 0) as *mut Held<T>;
                let result = DefWindowProcW(window, message, wparam, lparam);
                if !state.is_null() {
                    (*state).is_over = true;
                    if (*state).running == 0 {
                        drop(Box::from_raw(state));
                    }
                }
                result
            }
            _ => {
                let state = GetWindowLongPtrW(window, 0) as *mut Held<T>;
                if state.is_null() {
                    return DefWindowProcW(window, message, wparam, lparam);
                }
                (*state).running += 1;
                let result = T::message(window, message, wparam, lparam);
                (*state).running -= 1;
                if (*state).is_over && (*state).running == 0 {
                    drop(Box::from_raw(state));
                }
                result
            }
        }
    }
}

/// The state of a control. After calling the program it may have changed: see `Control`.
pub fn state<'a, T: Control>(window: u64) -> Option<&'a mut T> {
    // SAFETY: it was set by `dispatch`, which does not free it while a message is being handled. A
    // window belongs to a single thread.
    unsafe { (GetWindowLongPtrW(window, 0) as *mut T).as_mut() }
}

// Messages and notifications.

pub fn send(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    // SAFETY: the pointers it carries are the caller's, and the message is handled before
    // returning.
    unsafe { SendMessageW(window, message, wparam, lparam) }
}

/// `NMHDR`: all notifications start with this.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Header {
    pub window: u64,
    pub id: u64,
    pub code: i32,
}

/// Avisos comunes.
pub mod nm {
    pub const CLICK: i32 = -2;
    pub const DOUBLE_CLICK: i32 = -3;
    pub const RETURN: i32 = -4;
    pub const RIGHT_CLICK: i32 = -5;
    pub const RIGHT_DOUBLE: i32 = -6;
    pub const FOCUS: i32 = -7;
    pub const NO_FOCUS: i32 = -8;
    pub const CUSTOM_DRAW: i32 = -12;
    pub const RELEASED: i32 = -16;
    pub const LEFT_DOWN: i32 = -20;
}

pub fn id_of(window: u64) -> u64 {
    const ID: i32 = -12;
    // SAFETY: it only reads a number.
    unsafe { GetWindowLongPtrW(window, ID) as u64 }
}

pub fn parent_of(window: u64) -> u64 {
    // SAFETY: it only reads a number.
    unsafe { GetParent(window) }
}

/// Sends a notification, which must start with a `Header`, to a window.
pub fn notify_to<T>(target: u64, window: u64, code: i32, data: &mut T) -> u64 {
    // SAFETY: all the notification structures are `repr(C)` and start with the header.
    let header = unsafe { &mut *(&raw mut *data).cast::<Header>() };
    *header = Header {
        window,
        id: id_of(window),
        code,
    };
    let id = header.id;
    send(target, wm::NOTIFY, id, &raw mut *data as u64)
}

pub fn notify_with<T>(window: u64, code: i32, data: &mut T) -> u64 {
    notify_to(parent_of(window), window, code, data)
}

pub fn notify(window: u64, code: i32) -> u64 {
    notify_with(window, code, &mut Header::default())
}

/// `NMMOUSE`, the one for clicks on the bars.
#[repr(C)]
#[derive(Default)]
pub struct Mouse {
    pub header: Header,
    pub item: u64,
    pub data: u64,
    pub at: Point,
    pub hit: u64,
}

/// Whether the window that contains a control expects the texts of the functions ending in `W`.
pub fn wants_wide(window: u64, parent: u64) -> bool {
    const QUERY: u64 = 3;
    const NARROW: u64 = 1;
    const WIDE: u64 = 2;
    match send(parent, wm::NOTIFY_FORMAT, window, QUERY) {
        NARROW => false,
        WIDE => true,
        // SAFETY: it only reads a piece of data from the window.
        _ => unsafe { parent == 0 || IsWindowUnicode(parent) != 0 },
    }
}

// Styles and measurements.

pub fn style_of(window: u64) -> u32 {
    const STYLE: i32 = -16;
    // SAFETY: it only reads a number.
    unsafe { GetWindowLongPtrW(window, STYLE) as u32 }
}

pub fn set_style(window: u64, style: u32) {
    const STYLE: i32 = -16;
    // SAFETY: it only stores a number.
    unsafe { SetWindowLongPtrW(window, STYLE, style as i64) };
}

pub fn client(window: u64) -> Rect {
    let mut area = Rect::default();
    // SAFETY: the pointer is valid.
    unsafe { GetClientRect(window, &mut area) };
    area
}

/// Place of a window in another, or on the screen.
pub fn place_in(window: u64, other: u64) -> Rect {
    let mut area = Rect::default();
    // SAFETY: the pointers are valid; a `RECT` is two points.
    unsafe {
        GetWindowRect(window, &mut area);
        MapWindowPoints(0, other, (&raw mut area).cast(), 2);
    }
    area
}

pub fn to_screen(window: u64, x: i32, y: i32) -> Point {
    let mut at = Point { x, y };
    // SAFETY: the pointer is valid.
    unsafe { MapWindowPoints(window, 0, &mut at, 1) };
    at
}

pub fn from_screen(window: u64, x: i32, y: i32) -> Point {
    let mut at = Point { x, y };
    // SAFETY: the pointer is valid.
    unsafe { MapWindowPoints(0, window, &mut at, 1) };
    at
}

/// Where the pointer is within a window.
pub fn pointer_in(window: u64) -> Point {
    let mut at = Point::default();
    // SAFETY: the pointer is valid.
    unsafe { GetCursorPos(&mut at) };
    from_screen(window, at.x, at.y)
}

pub fn redraw(window: u64) {
    // SAFETY: without a rectangle, it is the whole window.
    unsafe { InvalidateRect(window, core::ptr::null(), 1) };
}

pub fn redraw_part(window: u64, area: &Rect) {
    // SAFETY: the pointer is valid.
    unsafe { InvalidateRect(window, area, 1) };
}

pub fn is_pressed(key: i32) -> bool {
    // SAFETY: it only reads a number.
    unsafe { GetKeyState(key) < 0 }
}

pub fn has_focus(window: u64) -> bool {
    // SAFETY: it only reads a number.
    unsafe { GetFocus() == window }
}

pub fn is_enabled(window: u64) -> bool {
    style_of(window) & ws::DISABLED == 0
}

/// Asks to be notified when the mouse leaves.
pub fn watch_leave(window: u64) {
    const LEAVE: u32 = 2;
    let mut track = Track {
        size: size_of::<Track>() as u32,
        flags: LEAVE,
        window,
        hover_time: 0,
    };
    // SAFETY: the pointer is valid.
    unsafe { TrackMouseEvent(&mut track) };
}

/// Lines requested by the wheel, upwards if they are positive.
pub fn wheel_lines(wparam: u64) -> i32 {
    const NOTCH: i32 = 120;
    const GET_LINES: u32 = 0x68;
    /// A whole page is the highest number there is.
    const MANY: u32 = 20;
    let mut lines = 3u32;
    // SAFETY: there is room for a number.
    unsafe { SystemParametersInfoW(GET_LINES, 0, (&raw mut lines).cast(), 0) };
    high(wparam) * lines.min(MANY) as i32 / NOTCH
}

// Textos.

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A text that may be missing, or come in the form of the functions ending in `A`.
pub unsafe fn read_text(text: u64, narrow: bool) -> Vec<u16> {
    if text == 0 {
        return Vec::new();
    }
    unsafe {
        if narrow {
            let text = core::ffi::CStr::from_ptr(text as *const _);
            return String::from_utf8_lossy(text.to_bytes())
                .encode_utf16()
                .collect();
        }
        let text = text as *const u16;
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        core::slice::from_raw_parts(text, length).to_vec()
    }
}

/// What a text takes up in the requested form, without its null.
pub fn length_in(text: &[u16], narrow: bool) -> usize {
    match narrow {
        true => String::from_utf16_lossy(text).len(),
        false => text.len(),
    }
}

/// Copies a text with its null into whatever fits. Returns how much it takes, without it.
pub unsafe fn give_text(text: &[u16], target: u64, room: i32, narrow: bool) -> usize {
    if target == 0 || room <= 0 {
        return 0;
    }
    let most = room as usize - 1;
    unsafe {
        if narrow {
            let text = String::from_utf16_lossy(text);
            let mut count = text.len().min(most);
            while !text.is_char_boundary(count) {
                count -= 1;
            }
            let target = target as *mut u8;
            target.copy_from_nonoverlapping(text.as_ptr(), count);
            *target.add(count) = 0;
            return count;
        }
        let count = text.len().min(most);
        let target = target as *mut u16;
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count) = 0;
        count
    }
}

/// The text in the requested form, with its null, for a notification.
pub enum Given {
    Wide(Vec<u16>),
    Narrow(Vec<u8>),
}

impl Given {
    pub fn new(text: &[u16], narrow: bool) -> Self {
        match narrow {
            true => {
                let mut bytes = String::from_utf16_lossy(text).into_bytes();
                bytes.push(0);
                Self::Narrow(bytes)
            }
            false => Self::Wide(text.iter().copied().chain([0]).collect()),
        }
    }

    pub fn address(&self) -> u64 {
        match self {
            Self::Wide(text) => text.as_ptr() as u64,
            Self::Narrow(text) => text.as_ptr() as u64,
        }
    }
}

pub fn window_text(window: u64) -> Vec<u16> {
    // SAFETY: what is stated fits.
    unsafe {
        let mut text = alloc::vec![0; GetWindowTextLengthW(window) as usize + 1];
        let count = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32);
        text.truncate(count as usize);
        text
    }
}

pub fn set_window_text(window: u64, text: &[u16]) {
    let text: Vec<u16> = text.iter().copied().chain([0]).collect();
    // SAFETY: the text is valid during the call.
    unsafe { SetWindowTextW(window, text.as_ptr()) };
}

/// Alphabetical order, case-insensitive.
pub fn compare(first: &[u16], second: &[u16]) -> core::cmp::Ordering {
    const USER: u32 = 0x400;
    const IGNORE_CASE: u32 = 1;
    let (one, two) = (first.as_ptr(), second.as_ptr());
    let (one_length, two_length) = (first.len() as i32, second.len() as i32);
    // SAFETY: the lengths are those of the texts.
    let order = unsafe { CompareStringW(USER, IGNORE_CASE, one, one_length, two, two_length) };
    order.cmp(&2)
}

/// The indices sorted by a function of the program.
pub fn sorted(count: usize, mut compare: impl FnMut(usize, usize) -> i32) -> Vec<usize> {
    let mut order = alloc::vec![0; count];
    merge_sort(&mut order, &mut alloc::vec![0; count], &mut compare);
    order
}

pub fn lower(text: &[u16]) -> Vec<u16> {
    char::decode_utf16(text.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .encode_utf16()
        .collect()
}

/// Searches by typing: joins the letters that arrive in quick succession.
#[derive(Default)]
pub struct Typed {
    text: Vec<u16>,
    at: u32,
}

impl Typed {
    /// Adds a letter. Says what to look for and whether to start from the next one.
    pub fn add(&mut self, unit: u16) -> (Vec<u16>, bool) {
        const PAUSE_MS: u32 = 1000;
        // SAFETY: it only reads a number.
        let now = unsafe { GetTickCount() };
        if now.wrapping_sub(self.at) > PAUSE_MS {
            self.text.clear();
        }
        self.at = now;
        let is_new = self.text.is_empty();
        self.text.push(unit);
        // The same letter repeated moves from one to another.
        if self.text.len() > 1 && self.text.iter().all(|&other| other == unit) {
            return (alloc::vec![unit], true);
        }
        (self.text.clone(), is_new)
    }

    pub fn is_empty(&self) -> bool {
        const PAUSE_MS: u32 = 1000;
        // SAFETY: it only reads a number.
        self.text.is_empty() || unsafe { GetTickCount() }.wrapping_sub(self.at) > PAUSE_MS
    }
}

/// Waits with the button pressed. Says whether the mouse has moved enough to drag, or whether it
/// has been released without moving it.
pub fn drags(window: u64, x: i32, y: i32) -> bool {
    const REMOVE: u32 = 1;
    const SLACK: i32 = 4;
    let start = to_screen(window, x, y);
    // SAFETY: the pointers are valid during each call.
    unsafe {
        SetCapture(window);
        let mut message = Message::default();
        loop {
            if GetCapture() != window {
                return false;
            }
            if PeekMessageW(&mut message, 0, 0, 0, REMOVE) == 0 {
                WaitMessage();
                continue;
            }
            match message.message {
                wm::LEFT_UP | wm::RIGHT_UP => {
                    ReleaseCapture();
                    return false;
                }
                wm::MOUSE_MOVE => {
                    let far = (message.x - start.x).abs().max((message.y - start.y).abs());
                    if far > SLACK {
                        ReleaseCapture();
                        return true;
                    }
                }
                wm::QUIT => {
                    PostQuitMessage(message.wparam as i32);
                    ReleaseCapture();
                    return false;
                }
                wm::KEY_DOWN if message.wparam == key::ESCAPE => {
                    ReleaseCapture();
                    return false;
                }
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

/// What all common controls answer alike.
pub fn shared(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const VERSION: u64 = 6;
    match message {
        wm::SET_UNICODE | wm::GET_UNICODE => 1,
        wm::SET_VERSION | wm::GET_VERSION => VERSION,
        // SAFETY: it is the data that has arrived.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// Creates a window of a class.
pub fn create(
    class: &str,
    title: &[u16],
    (ex_style, style): (u32, u32),
    area: Rect,
    parent: u64,
    id: u64,
) -> u64 {
    let class = wide(class);
    let title: Vec<u16> = title.iter().copied().chain([0]).collect();
    // SAFETY: the texts are valid during the call.
    unsafe {
        CreateWindowExW(
            ex_style,
            class.as_ptr(),
            title.as_ptr(),
            style,
            area.left,
            area.top,
            area.width(),
            area.height(),
            parent,
            id,
            GetModuleHandleW(core::ptr::null()),
            0,
        )
    }
}

/// Changes the place of a window in the one that contains it, without activating it.
pub fn place(window: u64, area: &Rect) {
    const KEEP: u32 = swp::NO_ORDER | swp::NO_ACTIVATE;
    let (width, height) = (area.width(), area.height());
    // SAFETY: no lleva punteros.
    unsafe { SetWindowPos(window, 0, area.left, area.top, width, height, KEEP) };
}

/// Whether a piece of the window contains a point of the mouse.
pub const fn contains(area: &Rect, x: i32, y: i32) -> bool {
    x >= area.left && x < area.right && y >= area.top && y < area.bottom
}
