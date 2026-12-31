//! The vertical scroll bar of a part of the window.

use crate::native::Window;
use std::cell::Cell;

/// `SCROLLINFO`.
#[repr(C)]
#[derive(Default)]
struct Info {
    size: u32,
    what: u32,
    minimum: i32,
    maximum: i32,
    page: u32,
    position: i32,
    track: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetScrollInfo(window: usize, which: i32, info: *const Info, repaint: i32) -> i32;
    fn GetScrollInfo(window: usize, which: i32, info: *mut Info) -> i32;
}

const VERTICAL: i32 = 1;
const RANGE_PAGE_AND_POSITION: u32 = 1 | 2 | 4;
const TRACK: u32 = 0x10;

pub const WM_VSCROLL: u32 = 0x115;
pub const WM_MOUSE_WHEEL: u32 = 0x20A;

#[derive(Default)]
pub struct Scroll {
    at: Cell<i32>,
    height: Cell<i32>,
    page: Cell<i32>,
}

impl Scroll {
    pub fn at(&self) -> i32 {
        self.at.get()
    }

    /// How much there is, and how much of it is seen.
    pub fn set(&self, window: Window, height: i32, page: i32) {
        self.height.set(height);
        self.page.set(page.max(1));
        self.go(window, self.at.get());
    }

    pub fn go(&self, window: Window, at: i32) {
        let last = (self.height.get() - self.page.get()).max(0);
        self.at.set(at.clamp(0, last));
        let info = Info {
            size: size_of::<Info>() as u32,
            what: RANGE_PAGE_AND_POSITION,
            maximum: self.height.get() - 1,
            page: self.page.get() as u32,
            position: self.at.get(),
            ..Info::default()
        };
        // SAFETY: the structure is valid during the call.
        unsafe { SetScrollInfo(window.0, VERTICAL, &info, 1) };
        window.repaint();
    }

    /// The least that makes it be seen.
    pub fn show(&self, window: Window, top: i32, bottom: i32) {
        let at = self.at.get().max(bottom - self.page.get()).min(top);
        self.go(window, at);
    }

    /// Answers `WM_VSCROLL`.
    pub fn moved(&self, window: Window, order: u16, line: i32) {
        let at = self.at.get();
        let page = (self.page.get() - line).max(line);
        let at = match order {
            0 => at - line,
            1 => at + line,
            2 => at - page,
            3 => at + page,
            4 | 5 => {
                let mut info = Info {
                    size: size_of::<Info>() as u32,
                    what: TRACK,
                    ..Info::default()
                };
                // SAFETY: the structure is valid during the call.
                unsafe { GetScrollInfo(window.0, VERTICAL, &mut info) };
                info.track
            }
            6 => 0,
            7 => i32::MAX / 2,
            _ => return,
        };
        self.go(window, at);
    }

    /// Answers `WM_MOUSEWHEEL`.
    pub fn wheel(&self, window: Window, w: usize) {
        const NOTCH: i32 = 120;
        const EACH: i32 = 90;
        let turned = (w >> 16) as i16 as i32;
        self.go(window, self.at.get() - turned * EACH / NOTCH);
    }

    pub fn page(&self) -> i32 {
        self.page.get()
    }
}
