//! The frame that goes into the client area (`DwmExtendFrameIntoClientArea`), and the client areas
//! that let see what is under them (`DwmEnableBlurBehindWindow`). The kernel puts one on top of the
//! other; here is what it has to put behind: the frame, with its title and its buttons when the
//! program has taken over their place.

use crate::frame::{self, CAPTION};
use crate::native::*;
use crate::window::with;
use crate::{Bool, FALSE, TRUE, icon};

/// What a program has asked for a window.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Behind {
    /// Left, right, top and bottom.
    pub margins: [i32; 4],
    pub is_clear: bool,
}

/// The title and the buttons, if the client area covers them and the frame reaches there.
fn strip(window: u64, info: &WindowInfo, behind: &Behind, pressed: i32) -> Option<icon::Canvas> {
    let [.., top, _] = behind.margins;
    let is_covered = info.client.top == info.frame.top && frame::has_caption(info.style);
    let is_whole = behind.margins.iter().any(|&margin| margin < 0);
    let tallest = frame::border(info.style, info.ex_style) + CAPTION;
    let height = if is_whole { tallest } else { tallest.min(top) };
    if !is_covered || height <= 0 || info.frame.width() <= 0 {
        return None;
    }
    let canvas = icon::Canvas::new(info.frame.width(), height)?;
    frame::paint_strip(canvas.context, window, info, pressed);
    Some(canvas)
}

/// Tells the kernel what goes behind. To be called each time that the frame changes.
pub fn update(window: u64, pressed: i32) {
    let Some(behind) = with(window, |window| window.behind) else {
        return;
    };
    if behind == Behind::default() {
        return;
    }
    let Some(info) = info(window) else {
        return;
    };
    let strip = strip(window, &info, &behind, pressed);
    let [red, green, blue, _] = frame::title_color(window).to_le_bytes();
    let (pixels, width, height) = match &strip {
        Some(strip) => {
            // SAFETY: what has been drawn has to be there before the kernel reads it.
            unsafe { GdiFlush() };
            (strip.pixels.cast_const(), strip.width, strip.height)
        }
        None => (core::ptr::null(), 0, 0),
    };
    let glass = Glass {
        margins: behind.margins,
        // The kernel has the colors in screen order.
        color: u32::from_be_bytes([0, red, green, blue]),
        is_clear: behind.is_clear as u32,
        strip: pixels,
        strip_width: width as u32,
        strip_height: height as u32,
    };
    let _ = request(
        operation::SET_GLASS,
        window,
        [&raw const glass as u64, 0, 0, 0],
    );
}

fn change(window: u64, change: impl FnOnce(&mut Behind)) -> Bool {
    let changed = with(window, |window| {
        let old = window.behind;
        change(&mut window.behind);
        (window.behind != old, window.behind)
    });
    match changed {
        None => return FALSE,
        Some((true, behind)) if behind == Behind::default() => {
            let _ = request(operation::SET_GLASS, window, [0; 4]);
        }
        Some((true, _)) => update(window, 0),
        Some(_) => {}
    }
    TRUE
}

/// For `dwmapi`, which has checked everything else: how much of the frame goes into each side.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosExtendFrame(window: u64, margins: *const [i32; 4]) -> Bool {
    // SAFETY: the caller guarantees it.
    let margins = unsafe { margins.read_unaligned() };
    change(window, |behind| behind.margins = margins)
}

/// The same, for whether the opacity of each pixel counts.
#[unsafe(no_mangle)]
pub extern "system" fn MiosSetClear(window: u64, is_clear: Bool) -> Bool {
    change(window, |behind| behind.is_clear = is_clear != 0)
}

/// The title button at a point of the screen, of those that are seen behind the client area. Zero if
/// there is none.
#[unsafe(no_mangle)]
pub extern "system" fn MiosHitGlass(window: u64, x: i32, y: i32) -> i32 {
    let (Some(behind), Some(info)) = (with(window, |window| window.behind), info(window)) else {
        return 0;
    };
    let [.., top, _] = behind.margins;
    let is_whole = behind.margins.iter().any(|&margin| margin < 0);
    let (x, y) = (x - info.frame.left, y - info.frame.top);
    if info.client.top != info.frame.top || !is_whole && y >= top {
        return 0;
    }
    let found = frame::buttons(&info).into_iter().flatten();
    found
        .filter(|(_, area, _)| area.contains(x, y))
        .map(|(zone, ..)| zone)
        .next()
        .unwrap_or(0)
}

/// Where the title buttons are, relative to the corner of the window. Empty without them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosButtonArea(window: u64, area: *mut Rect) -> Bool {
    let Some(info) = info(window) else {
        return FALSE;
    };
    let all = frame::buttons(&info).into_iter().flatten();
    let all = all.fold(Rect::default(), |all, (_, area, _)| all.union(&area));
    // SAFETY: the caller guarantees it.
    unsafe { area.write_unaligned(all) };
    TRUE
}

/// What is seen of a window: without the part of the border that is only for taking hold of it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosSeenFrame(window: u64, area: *mut Rect) -> Bool {
    let Some(info) = info(window) else {
        return FALSE;
    };
    let (margin, frame) = (frame::margin(info.style), info.frame);
    let (right, bottom) = (frame.right - margin, frame.bottom - margin);
    // SAFETY: the caller guarantees it.
    unsafe { area.write_unaligned(Rect::new(frame.left + margin, frame.top, right, bottom)) };
    TRUE
}
