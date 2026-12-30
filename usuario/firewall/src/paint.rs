//! Drawing texts, and what is only needed here of what the windows can do.

use crate::native::{Rect, Window};
use ordenes::registry::wide;

/// `PAINTSTRUCT`.
#[repr(C)]
#[derive(Default)]
struct Paint {
    context: usize,
    erase: i32,
    area: Rect,
    rest: [i32; 10],
}

/// `TRACKMOUSEEVENT`.
#[repr(C)]
struct Track {
    size: u32,
    flags: u32,
    window: usize,
    time: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn BeginPaint(window: usize, paint: *mut Paint) -> usize;
    fn EndPaint(window: usize, paint: *const Paint) -> i32;
    fn DrawTextW(context: usize, text: *const u16, size: i32, area: *mut Rect, flags: u32) -> i32;
    fn ShowWindow(window: usize, how: i32) -> i32;
    fn EnableWindow(window: usize, enable: i32) -> i32;
    fn TrackMouseEvent(track: *mut Track) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn SelectObject(context: usize, object: usize) -> usize;
    fn SetBkMode(context: usize, mode: i32) -> i32;
    fn SetTextColor(context: usize, color: u32) -> u32;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    fn ImageList_Draw(images: usize, index: i32, context: usize, x: i32, y: i32, style: u32)
    -> i32;
}

pub const WM_PAINT: u32 = 0x0F;
pub const WM_MOUSE_LEAVE: u32 = 0x2A3;

/// Colors, as `BBGGRR`.
pub const BLACK: u32 = 0;
pub const GRAY: u32 = 0x60_6060;
pub const BLUE: u32 = 0x9E_5A00;
pub const RED: u32 = 0x1D_3BC4;
pub const GREEN: u32 = 0x3A_7D1F;

pub const ONE_LINE: u32 = 0x8000 | 0x20 | 0x4 | 0x800;
pub const SEVERAL_LINES: u32 = 0x10 | 0x800;

pub struct Canvas(pub usize);

impl Canvas {
    /// Draws a text in an area and returns how high it is.
    pub fn text(&self, text: &str, mut area: Rect, font: usize, color: u32, how: u32) -> i32 {
        const TRANSPARENT: i32 = 1;
        let text = wide(text);
        // SAFETY: the text ends in a null, and the font is one of those of the program.
        unsafe {
            let old = SelectObject(self.0, font);
            SetBkMode(self.0, TRANSPARENT);
            SetTextColor(self.0, color);
            let height = DrawTextW(self.0, text.as_ptr(), -1, &mut area, how);
            SelectObject(self.0, old);
            height
        }
    }

    pub fn icon(&self, images: usize, index: i32, x: i32, y: i32) {
        const TRANSPARENT: u32 = 1;
        // SAFETY: it carries no pointers.
        unsafe { ImageList_Draw(images, index, self.0, x, y, TRANSPARENT) };
    }
}

/// Answers a `WM_PAINT`.
pub fn paint(window: Window, draw: impl FnOnce(&Canvas)) {
    let mut paint = Paint::default();
    // SAFETY: the structure is valid during the calls.
    unsafe {
        let context = BeginPaint(window.0, &mut paint);
        draw(&Canvas(context));
        EndPaint(window.0, &paint);
    }
}

pub fn set_visible(window: Window, visible: bool) {
    const HIDE: i32 = 0;
    const SHOW: i32 = 5;
    // SAFETY: it carries no pointers.
    unsafe { ShowWindow(window.0, if visible { SHOW } else { HIDE }) };
}

pub fn set_enabled(window: Window, enabled: bool) {
    // SAFETY: it carries no pointers.
    unsafe { EnableWindow(window.0, enabled.into()) };
}

/// Asks for a `WM_MOUSELEAVE`.
pub fn watch_leave(window: Window) {
    const LEAVE: u32 = 2;
    let mut track = Track {
        size: size_of::<Track>() as u32,
        flags: LEAVE,
        window: window.0,
        time: 0,
    };
    // SAFETY: it is the structure it asks for.
    unsafe { TrackMouseEvent(&mut track) };
}
