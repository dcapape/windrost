//! Drawing of the controls, flat as in Windows 10.

use crate::base::{client, send};
use crate::native::*;

/// Colors, with blue in the high bits.
pub mod theme {
    pub const ACCENT: u32 = 0xD7_7800;
    pub const WINDOW: u32 = 0xFF_FFFF;
    pub const FACE: u32 = 0xF0_F0F0;
    pub const TEXT: u32 = 0x00_0000;
    pub const TEXT_DISABLED: u32 = 0x6D_6D6D;
    pub const TEXT_FAINT: u32 = 0xA0_A0A0;
    /// Selected without the keyboard, and under the mouse.
    pub const SELECTED_AWAY: u32 = 0xD9_D9D9;
    /// The whole row of a tree, with its icon and its button, which stay as they are.
    pub const SELECTED_ROW: u32 = 0xFF_E8CC;
    pub const HOT: u32 = 0xFB_F1E5;
    pub const HOT_BORDER: u32 = 0xF0_B400;
    pub const PRESSED: u32 = 0xF7_E4CC;
    /// Separator lines.
    pub const LINE: u32 = 0xE5_E5E5;
    pub const EDGE: u32 = 0xD9_D9D9;
    pub const BORDER: u32 = 0xAC_ACAC;
    pub const BUTTON: u32 = 0xE1_E1E1;
    pub const BUTTON_BORDER: u32 = 0xAD_ADAD;
    pub const MARK: u32 = 0x33_3333;
    /// The one that acts as transparent in old drawings.
    pub const GRAY: u32 = 0xC0_C0C0;
    pub const ARROW: u32 = 0x60_6060;
    pub const TIP_TEXT: u32 = 0x57_5757;
    pub const TIP_BORDER: u32 = 0x76_7676;
}

/// No color: `CLR_NONE` and `CLR_DEFAULT`.
pub const NO_COLOR: u32 = 0xFFFF_FFFF;
pub const DEFAULT_COLOR: u32 = 0xFF00_0000;

/// Options of `DrawText`.
pub mod format {
    pub const CENTER: u32 = 0x1;
    pub const RIGHT: u32 = 0x2;
    pub const MIDDLE: u32 = 0x4;
    pub const WRAP: u32 = 0x10;
    pub const ONE_LINE: u32 = 0x20;
    pub const MEASURE: u32 = 0x400;
    pub const NO_PREFIX: u32 = 0x800;
    pub const END_ELLIPSIS: u32 = 0x8000;
    /// Without underlining the letter that follows `&`.
    pub const HIDE_PREFIX: u32 = 0x10_0000;
    /// A vertically centered line, with an ellipsis if it does not fit.
    pub const LINE: u32 = ONE_LINE | MIDDLE | NO_PREFIX | END_ELLIPSIS;
}

pub fn fill(context: u64, area: &Rect, color: u32) {
    if area.is_empty() {
        return;
    }
    // SAFETY: the brush is created and deleted here.
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(context, area, brush);
        DeleteObject(brush);
    }
}

/// One-pixel border.
pub fn frame(context: u64, area: &Rect, color: u32) {
    for edge in [
        Rect::new(area.left, area.top, area.right, area.top + 1),
        Rect::new(area.left, area.bottom - 1, area.right, area.bottom),
        Rect::new(area.left, area.top, area.left + 1, area.bottom),
        Rect::new(area.right - 1, area.top, area.right, area.bottom),
    ] {
        fill(context, &edge, color);
    }
}

pub fn focus(context: u64, area: &Rect) {
    // SAFETY: the pointer is valid.
    unsafe {
        let old = SetTextColor(context, theme::TEXT);
        DrawFocusRect(context, area);
        SetTextColor(context, old);
    }
}

pub fn text(context: u64, text: &[u16], area: &Rect, options: u32, color: u32) {
    let mut area = *area;
    // SAFETY: the length is that of the text.
    unsafe {
        SetTextColor(context, color);
        DrawTextW(
            context,
            text.as_ptr(),
            text.len() as i32,
            &mut area,
            options,
        );
    }
}

pub fn measure(context: u64, text: &[u16]) -> Point {
    let mut size = Point::default();
    // SAFETY: the length is that of the text.
    unsafe { GetTextExtentPoint32W(context, text.as_ptr(), text.len() as i32, &mut size) };
    size
}

/// Without the `&` that underline a letter.
pub fn without_prefix(text: &[u16]) -> alloc::vec::Vec<u16> {
    const MARK: u16 = b'&' as u16;
    let mut clean = alloc::vec::Vec::with_capacity(text.len());
    let mut units = text.iter();
    while let Some(&unit) = units.next() {
        match unit {
            MARK => clean.extend(units.next()),
            _ => clean.push(unit),
        }
    }
    clean
}

/// The underlined letter, in lowercase.
pub fn prefix_of(text: &[u16]) -> Option<u16> {
    const MARK: u16 = b'&' as u16;
    let mut units = text.iter();
    let mut found = None;
    while let Some(&unit) = units.next() {
        if unit == MARK {
            found = units.next().copied().filter(|&next| next != MARK).or(found);
        }
    }
    found.and_then(|unit| crate::base::lower(&[unit]).first().copied())
}

/// The font of a control, or the normal one if it has not been given any.
pub fn font_or_default(font: u64) -> u64 {
    match font {
        // SAFETY: it only gives an object that always exists.
        0 => unsafe { GetStockObject(DEFAULT_GUI_FONT) },
        font => font,
    }
}

/// Measures with a font, without any window.
pub fn measuring<T>(font: u64, action: impl FnOnce(u64) -> T) -> T {
    // SAFETY: the context is given back here.
    unsafe {
        let context = GetDC(0);
        let old = SelectObject(context, font_or_default(font));
        let result = action(context);
        SelectObject(context, old);
        ReleaseDC(0, context);
        result
    }
}

pub fn line_height(font: u64) -> i32 {
    measuring(font, |context| measure(context, &[b'X' as u16]).y)
}

/// Average width of the letters.
pub fn average_width(font: u64) -> i32 {
    let mut metrics = TextMetrics::default();
    // SAFETY: the pointer is valid.
    measuring(font, |context| unsafe {
        GetTextMetricsW(context, &mut metrics)
    });
    metrics.average
}

/// Draws a control within `WM_PAINT`, or in the context that the message brings.
pub fn paint(window: u64, given: u64, font: u64, draw: impl FnOnce(u64, &Rect, &Rect)) {
    const TRANSPARENT: i32 = 1;
    let area = client(window);
    let mut paint = Paint::default();
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let context = match given {
            0 => BeginPaint(window, &mut paint),
            given => given,
        };
        let update = if given == 0 { paint.area } else { area };
        let saved = SaveDC(context);
        SelectObject(context, font_or_default(font));
        SetBkMode(context, TRANSPARENT);
        draw(context, &area, &update);
        RestoreDC(context, saved);
        if given == 0 {
            EndPaint(window, &paint);
        }
    }
}

/// Draws without going outside a place.
pub fn clipped(context: u64, area: &Rect, action: impl FnOnce()) {
    // SAFETY: what is saved is restored here.
    unsafe {
        let saved = SaveDC(context);
        IntersectClipRect(context, area.left, area.top, area.right, area.bottom);
        action();
        RestoreDC(context, saved);
    }
}

/// The background set by the window that contains the control.
pub fn parent_back(window: u64, context: u64, area: &Rect) {
    let parent = crate::base::parent_of(window);
    let brush = send(parent, wm::CONTROL_COLOR_STATIC, context, window);
    // SAFETY: an invalid brush draws nothing.
    unsafe {
        let brush = if brush == 0 {
            GetSysColorBrush(15)
        } else {
            brush
        };
        FillRect(context, area, brush);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Direction {
    Left,
    Up,
    Right,
    Down,
}

/// Thin angled arrow, in the middle of a place. `reach` is what half a side measures.
pub fn chevron(context: u64, area: &Rect, direction: Direction, reach: i32, color: u32) {
    let (x, y) = (
        (area.left + area.right - 1) / 2,
        (area.top + area.bottom - 1) / 2,
    );
    for at in -reach..=reach {
        // How far it is from the tip, along the arrow.
        let back = at.abs() - reach / 2;
        let point = match direction {
            Direction::Up => Rect::sized(x + at, y + back - 1, 1, 2),
            Direction::Down => Rect::sized(x + at, y - back, 1, 2),
            Direction::Left => Rect::sized(x + back - 1, y + at, 2, 1),
            Direction::Right => Rect::sized(x - back, y + at, 2, 1),
        };
        fill(context, &point, color);
    }
}

/// Checkbox, empty, checked or halfway.
pub fn check_box(context: u64, area: &Rect, checked: bool, hot: bool) {
    fill(context, area, theme::WINDOW);
    let color = if hot { theme::ACCENT } else { theme::MARK };
    frame(context, area, color);
    if !checked {
        return;
    }
    let size = area.width().min(area.height());
    for at in 0..size - 4 {
        // Goes down a third and then up.
        let turn = (size - 4) / 3;
        let y = match at < turn {
            true => size / 2 + at,
            false => size / 2 + turn - (at - turn),
        };
        let point = Rect::sized(area.left + 2 + at, area.top + y - 1, 1, 2);
        fill(context, &point, color);
    }
}

/// `NMCUSTOMDRAW`: lets the program intervene at each step of the drawing.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Custom {
    pub header: crate::base::Header,
    pub stage: u32,
    pub context: u64,
    pub area: Rect,
    pub item: u64,
    pub state: u32,
    pub data: u64,
}

/// Steps of the drawing.
pub mod stage {
    pub const BEFORE: u32 = 1;
    pub const AFTER: u32 = 2;
    pub const ITEM: u32 = 0x1_0000;
    pub const SUBITEM: u32 = 0x2_0000;
}

/// What the program answers to each step.
pub mod answer {
    pub const SKIP: u64 = 4;
    pub const AFTER: u64 = 0x10;
    pub const EACH_ITEM: u64 = 0x20;
}

/// State of what is being drawn.
pub mod item_state {
    pub const SELECTED: u32 = 1;
    pub const DISABLED: u32 = 4;
    pub const CHECKED: u32 = 8;
    pub const FOCUSED: u32 = 0x10;
    pub const HOT: u32 = 0x40;
}

/// Asks at a step. `T` starts with a `Custom`.
pub fn ask<T>(window: u64, data: &mut T) -> u64 {
    crate::base::notify_with(window, crate::base::nm::CUSTOM_DRAW, data)
}
