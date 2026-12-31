//! System colors, fills, borders and formatted text.

use crate::native::*;
use crate::text::wide;
pub(crate) use crate::theme;
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;
use comun::user::Lock;

pub const WINDOW: i32 = 5;
pub const WINDOW_TEXT: i32 = 8;
pub const BUTTON_FACE: i32 = 15;
pub const GRAY_TEXT: i32 = 17;

const COUNT: usize = 31;

/// Those of Windows 11.
const COLORS: [u32; COUNT] = [
    0xC8_C8C8, 0x00_0000, 0xD1_B499, 0xDB_CDBF, 0xF0_F0F0, 0xFF_FFFF, 0x64_6464, 0x00_0000,
    0x00_0000, 0x00_0000, 0xB4_B4B4, 0xFC_F7F4, 0xAB_ABAB, 0xD7_7800, 0xFF_FFFF, 0xF0_F0F0,
    0xA0_A0A0, 0x6D_6D6D, 0x00_0000, 0x00_0000, 0xFF_FFFF, 0x69_6969, 0xE3_E3E3, 0x00_0000,
    0xE1_FFFF, 0x00_0000, 0xCC_6600, 0xEA_D1B9, 0xF2_E4D7, 0xD7_7800, 0xF0_F0F0,
];

/// For the programs that ask for them with `MiosUseDarkColors`.
const DARK_COLORS: [u32; COUNT] = [
    0x4D_4D4D, 0x00_0000, 0x3A_3A3A, 0x2B_2B2B, 0x2B_2B2B, 0x20_2020, 0x9A_9A9A, 0xF0_F0F0,
    0xF0_F0F0, 0xF0_F0F0, 0x50_5050, 0x3A_3A3A, 0x18_1818, 0xD7_7800, 0xFF_FFFF, 0x2B_2B2B,
    0x50_5050, 0x9A_9A9A, 0xF0_F0F0, 0x9A_9A9A, 0x4A_4A4A, 0x10_1010, 0x3D_3D3D, 0xF0_F0F0,
    0x2B_2B2B, 0x00_0000, 0xFF_C24C, 0x4A_4A4A, 0x3A_3A3A, 0xD7_7800, 0x2B_2B2B,
];

#[unsafe(no_mangle)]
pub extern "system" fn GetSysColor(index: i32) -> u32 {
    const BACKGROUND: i32 = 1;
    const HIGHLIGHT: i32 = 13;
    const HIGHLIGHT_TEXT: i32 = 14;
    const MENU_HIGHLIGHT: i32 = 29;
    let colors = match crate::palette().is_dark {
        true => &DARK_COLORS,
        false => &COLORS,
    };
    match index {
        BACKGROUND => crate::appearance::background(),
        HIGHLIGHT | MENU_HIGHLIGHT => theme::accent(),
        HIGHLIGHT_TEXT => theme::accent_text(),
        _ => colors.get(index as usize).copied().unwrap_or(0),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetSysColors(_: i32, _: u64, _: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSysColorBrush(index: i32) -> u64 {
    /// The brush of each one and its color. When it changes there is another brush: the old one is
    /// not deleted, because a program may be keeping it.
    static BRUSHES: Lock<[(u64, u32); COUNT]> = Lock::new([(0, 0); COUNT]);
    let color = GetSysColor(index);
    let mut brushes = BRUSHES.lock();
    let Some((brush, painted)) = brushes.get_mut(index as usize) else {
        return 0;
    };
    if *brush == 0 || *painted != color {
        *brush = unsafe { CreateSolidBrush(color) };
        *painted = color;
    }
    *brush
}

/// A brush, or a system color plus one.
fn real_brush(brush: u64) -> u64 {
    match brush {
        1..=31 => GetSysColorBrush(brush as i32 - 1),
        _ => brush,
    }
}

unsafe fn paint(context: u64, areas: &[Rect], brush: u64) {
    unsafe {
        let old = SelectObject(context, real_brush(brush));
        for area in areas {
            // The order in which the corners come does not matter.
            let area = Rect::new(
                area.left.min(area.right),
                area.top.min(area.bottom),
                area.left.max(area.right),
                area.top.max(area.bottom),
            );
            let (width, height) = (area.width(), area.height());
            PatBlt(context, area.left, area.top, width, height, PATCOPY);
        }
        SelectObject(context, old);
    }
}

/// Fills with a solid color.
pub fn fill(context: u64, area: &Rect, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        paint(context, &[*area], brush);
        DeleteObject(brush);
    }
}

fn edges(area: &Rect) -> [Rect; 4] {
    [
        Rect::new(area.left, area.top, area.right, area.top + 1),
        Rect::new(area.left, area.bottom - 1, area.right, area.bottom),
        Rect::new(area.left, area.top + 1, area.left + 1, area.bottom - 1),
        Rect::new(area.right - 1, area.top + 1, area.right, area.bottom - 1),
    ]
}

/// One-pixel border.
pub fn frame(context: u64, area: &Rect, color: u32) {
    edges(area)
        .iter()
        .for_each(|edge| fill(context, edge, color));
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FillRect(context: u64, area: *const Rect, brush: u64) -> i32 {
    unsafe { paint(context, &[*area], brush) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FrameRect(context: u64, area: *const Rect, brush: u64) -> i32 {
    unsafe { paint(context, &edges(&*area), brush) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InvertRect(context: u64, area: *const Rect) -> Bool {
    let area = unsafe { &*area };
    let (width, height) = (area.width(), area.height());
    unsafe { PatBlt(context, area.left, area.top, width, height, DSTINVERT) }
}

/// Every other pixel, inverted: drawn twice, it disappears.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawFocusRect(context: u64, area: *const Rect) -> Bool {
    let area = unsafe { &*area };
    let old = unsafe { SelectObject(context, GetStockObject(WHITE_BRUSH)) };
    for edge in edges(area) {
        for y in edge.top..edge.bottom {
            for x in edge.left..edge.right {
                if (x + y) % 2 != 0 {
                    unsafe { PatBlt(context, x, y, 1, 1, PATINVERT) };
                }
            }
        }
    }
    unsafe { SelectObject(context, old) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawEdge(
    context: u64,
    area: *mut Rect,
    edge: u32,
    flags: u32,
) -> Bool {
    const RAISED: u32 = 5;
    const MIDDLE: u32 = 0x800;
    const ADJUST: u32 = 0x2000;
    let area = unsafe { &mut *area };
    let (light, dark) = (theme::light_edge(), theme::dark_edge());
    let raised = edge & RAISED != 0;
    let mut inner = *area;
    // The two lines: outer and inner, if requested.
    for wanted in [edge & 3, edge & 0xC] {
        if wanted == 0 {
            continue;
        }
        let (upper, lower) = if raised { (light, dark) } else { (dark, light) };
        let sides = edges(&inner);
        // BF_LEFT, BF_TOP, BF_RIGHT and BF_BOTTOM.
        for (flag, side, color) in [
            (2, sides[0], upper),
            (8, sides[1], lower),
            (1, sides[2], upper),
            (4, sides[3], lower),
        ] {
            if flags & flag != 0 {
                fill(context, &side, color);
            }
        }
        inner = Rect::new(
            inner.left + (flags & 1 != 0) as i32,
            inner.top + (flags & 2 != 0) as i32,
            inner.right - (flags & 4 != 0) as i32,
            inner.bottom - (flags & 8 != 0) as i32,
        );
    }
    if flags & MIDDLE != 0 {
        fill(context, &inner, GetSysColor(BUTTON_FACE));
    }
    if flags & ADJUST != 0 {
        *area = inner;
    }
    TRUE
}

/// Buttons, check boxes and other pieces.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawFrameControl(
    context: u64,
    area: *const Rect,
    kind: u32,
    state: u32,
) -> Bool {
    const CAPTION: u32 = 1;
    const BUTTON: u32 = 4;
    const PUSH: u32 = 0x10;
    const RADIO: u32 = 4;
    const PRESSED: u32 = 0x200;
    const CHECKED: u32 = 0x400;
    let area = unsafe { &*area };
    if kind == CAPTION {
        crate::frame::draw_loose_button(context, area, state);
        return TRUE;
    }
    if kind == BUTTON && state & PUSH == 0 {
        mark(context, area, state & RADIO != 0, state & CHECKED != 0);
        return TRUE;
    }
    push_button(context, area, state & PRESSED != 0, false);
    TRUE
}

pub fn push_button(context: u64, area: &Rect, pressed: bool, highlighted: bool) {
    let back = match pressed {
        true => theme::pressed(),
        false => theme::button(),
    };
    let border = match pressed || highlighted {
        true => theme::accent(),
        false => theme::button_border(),
    };
    fill(context, area, back);
    frame(context, area, border);
}

/// Radio button, with its edges smoothed over whatever is underneath.
fn round_mark(context: u64, area: &Rect, checked: bool) {
    let (back, ink) = (theme::window(), theme::mark());
    /// In each pixel 4 × 4 points are examined. Distances are in eighths of a pixel, so each point
    /// falls on an odd number.
    const POINTS: i32 = 4;
    const PIXEL: i32 = 2 * POINTS;
    let size = area.width().min(area.height());
    let radius = size * PIXEL / 2;
    let line = radius - PIXEL;
    let dot = (radius - 7 * PIXEL / 2).max(0);
    let left = area.left + (area.width() - size) / 2;
    let top = area.top + (area.height() - size) / 2;
    for (x, y) in (0..size).flat_map(|y| (0..size).map(move |x| (x, y))) {
        let under = unsafe { GetPixel(context, left + x, top + y) };
        if under == INVALID_COLOR {
            // Outside what can be drawn.
            continue;
        }
        let mut total = [0; 3];
        for (i, j) in (0..POINTS).flat_map(|j| (0..POINTS).map(move |i| (i, j))) {
            let across = x * PIXEL + 2 * i + 1 - radius;
            let down = y * PIXEL + 2 * j + 1 - radius;
            let far = across * across + down * down;
            let color = if far > radius * radius {
                under
            } else if far > line * line || checked && far < dot * dot {
                ink
            } else {
                back
            };
            for (at, part) in total.iter_mut().enumerate() {
                *part += color >> (8 * at) & 0xFF;
            }
        }
        let [red, green, blue] = total.map(|part| part / (POINTS * POINTS) as u32);
        unsafe { SetPixelV(context, left + x, top + y, blue << 16 | green << 8 | red) };
    }
}

/// Check box or radio button.
pub fn mark(context: u64, area: &Rect, round: bool, checked: bool) {
    if round {
        return round_mark(context, area, checked);
    }
    fill(context, area, theme::window());
    frame(context, area, theme::mark());
    if checked {
        let size = area.width().min(area.height());
        for at in 0..size - 4 {
            // Goes down a third and then up.
            let turn = (size - 4) / 3;
            let y = match at < turn {
                true => size / 2 + at,
                false => size / 2 + turn - (at - turn),
            };
            let point = Rect::sized(area.left + 2 + at, area.top + y - 1, 1, 2);
            fill(context, &point, theme::mark());
        }
    }
}

/// The square of a box that is neither checked nor unchecked.
pub fn half_mark(context: u64, area: &Rect) {
    mark(context, area, false, false);
    const EDGE: i32 = 3;
    let (width, height) = (area.width() - 2 * EDGE, area.height() - 2 * EDGE);
    let inside = Rect::sized(area.left + EDGE, area.top + EDGE, width, height);
    fill(context, &inside, theme::mark());
}

/// Where an arrow points.
#[derive(Clone, Copy)]
pub enum Direction {
    Left,
    Up,
    Right,
    Down,
}

/// Thin angled arrow, in the middle of `area`.
pub fn chevron(context: u64, area: &Rect, direction: Direction, color: u32) {
    const REACH: i32 = 3;
    let (x, y) = (
        (area.left + area.right - 1) / 2,
        (area.top + area.bottom - 1) / 2,
    );
    for at in -REACH..=REACH {
        // How far it is from the tip, along the arrow.
        let back = at.abs() - REACH / 2;
        let point = match direction {
            Direction::Up => Rect::sized(x + at, y + back - 1, 1, 2),
            Direction::Down => Rect::sized(x + at, y - back, 1, 2),
            Direction::Left => Rect::sized(x + back - 1, y + at, 2, 1),
            Direction::Right => Rect::sized(x - back, y + at, 2, 1),
        };
        fill(context, &point, color);
    }
}

/// Colors of the controls, when the program does not choose them.
pub fn control_color(message: u32, context: u64) -> u64 {
    let back = match message {
        wm::CONTROL_COLOR_BUTTON..=wm::CONTROL_COLOR_STATIC => BUTTON_FACE,
        _ => WINDOW,
    };
    unsafe {
        SetTextColor(context, GetSysColor(WINDOW_TEXT));
        SetBkColor(context, GetSysColor(back));
    }
    GetSysColorBrush(back)
}

mod format {
    pub const CENTER: u32 = 0x1;
    pub const RIGHT: u32 = 0x2;
    pub const MIDDLE: u32 = 0x4;
    pub const BOTTOM: u32 = 0x8;
    pub const WRAP: u32 = 0x10;
    pub const ONE_LINE: u32 = 0x20;
    pub const NO_CLIP: u32 = 0x100;
    pub const MEASURE: u32 = 0x400;
    pub const NO_PREFIX: u32 = 0x800;
    pub const PATH_ELLIPSIS: u32 = 0x4000;
    pub const END_ELLIPSIS: u32 = 0x8000;
    pub const WORD_ELLIPSIS: u32 = 0x4_0000;
    pub const HIDE_PREFIX: u32 = 0x10_0000;
}

pub fn measure(context: u64, text: &[u16]) -> Point {
    let mut size = Point::default();
    unsafe { GetTextExtentPoint32W(context, text.as_ptr(), text.len() as i32, &mut size) };
    size
}

/// Removes the `&` that underline the next letter. Also returns which one it is.
pub fn without_prefix(text: &[u16]) -> (Vec<u16>, Option<usize>) {
    const MARK: u16 = b'&' as u16;
    let (mut clean, mut underlined) = (Vec::with_capacity(text.len()), None);
    let mut units = text.iter().copied();
    while let Some(unit) = units.next() {
        if unit != MARK {
            clean.push(unit);
            continue;
        }
        if let Some(next) = units.next() {
            if next != MARK {
                underlined = Some(clean.len());
            }
            clean.push(next);
        }
    }
    (clean, underlined)
}

/// Shortens a text with an ellipsis so that it fits.
fn shorten(context: u64, text: &[u16], width: i32) -> Vec<u16> {
    let dots = [b'.' as u16; 3];
    if measure(context, text).x <= width {
        return text.to_vec();
    }
    let room = width - measure(context, &dots).x;
    let (mut fits, mut too_long) = (0, text.len());
    while fits + 1 < too_long {
        let middle = (fits + too_long) / 2;
        match measure(context, &text[..middle]).x <= room {
            true => fits = middle,
            false => too_long = middle,
        }
    }
    [&text[..fits], &dots].concat()
}

/// Splits a paragraph into lines that fit in `width`.
fn wrap<'a>(context: u64, text: &'a [u16], width: i32, lines: &mut Vec<&'a [u16]>) {
    const SPACE: u16 = b' ' as u16;
    let mut rest = text;
    loop {
        let mut end = 0;
        let mut at = 0;
        // Word by word, until it no longer fits.
        while at < rest.len() {
            let word = rest[at..].iter().take_while(|&&unit| unit != SPACE).count();
            let next = at + word;
            if measure(context, &rest[..next]).x > width && end > 0 {
                break;
            }
            end = next;
            at = next
                + rest[next..]
                    .iter()
                    .take_while(|&&unit| unit == SPACE)
                    .count();
        }
        if at >= rest.len() {
            lines.push(rest);
            return;
        }
        lines.push(&rest[..end]);
        rest = &rest[at..];
    }
}

/// `DrawText`: returns what the text takes up.
pub fn draw_text(context: u64, text: &[u16], area: &Rect, options: u32) -> Point {
    use format::*;
    let (clean, underlined) = match options & NO_PREFIX {
        0 => without_prefix(text),
        _ => (text.to_vec(), None),
    };
    let width = area.width();
    let line_height = measure(context, &[b'X' as u16]).y;
    let mut lines: Vec<&[u16]> = Vec::new();
    if options & ONE_LINE != 0 {
        lines.push(&clean);
    } else {
        for paragraph in clean.split(|&unit| unit == b'\n' as u16) {
            let paragraph = paragraph.strip_suffix(&[b'\r' as u16]).unwrap_or(paragraph);
            match options & WRAP {
                0 => lines.push(paragraph),
                _ => wrap(context, paragraph, width, &mut lines),
            }
        }
        // The final line break does not open another line.
        if lines.len() > 1 && lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
    }
    let widest = lines.iter().map(|line| measure(context, line).x).max();
    let size = Point {
        x: widest.unwrap_or(0),
        y: line_height * lines.len() as i32,
    };
    if options & MEASURE != 0 || clean.is_empty() {
        return size;
    }
    let mut y = area.top;
    if options & ONE_LINE != 0 {
        if options & MIDDLE != 0 {
            y = area.top + (area.height() - size.y) / 2;
        } else if options & BOTTOM != 0 {
            y = area.bottom - size.y;
        }
    }
    let shortened = options & (END_ELLIPSIS | PATH_ELLIPSIS | WORD_ELLIPSIS) != 0;
    unsafe {
        let saved = SaveDC(context);
        if options & NO_CLIP == 0 {
            IntersectClipRect(context, area.left, area.top, area.right, area.bottom);
        }
        SetTextAlign(context, 0);
        for line in lines {
            if options & NO_CLIP == 0 && y >= area.bottom {
                break;
            }
            let shown = match shortened {
                true => shorten(context, line, width),
                false => line.to_vec(),
            };
            let line_width = measure(context, &shown).x;
            let x = if options & CENTER != 0 {
                area.left + (width - line_width) / 2
            } else if options & RIGHT != 0 {
                area.right - line_width
            } else {
                area.left
            };
            let (none, spacing) = (core::ptr::null(), core::ptr::null());
            let (units, count) = (shown.as_ptr(), shown.len() as u32);
            ExtTextOutW(context, x, y, 0, none, units, count, spacing);
            // The lines are pieces of the text: find which one the letter falls in.
            let start = (line.as_ptr() as usize - clean.as_ptr() as usize) / size_of::<u16>();
            if let Some(at) = underlined.and_then(|at| at.checked_sub(start))
                && options & HIDE_PREFIX == 0
                && at < line.len()
                && at < shown.len()
            {
                let start = x + measure(context, &shown[..at]).x;
                let end = x + measure(context, &shown[..=at]).x;
                let bottom = y + line_height - 1;
                let color = SetTextColor(context, 0);
                SetTextColor(context, color);
                fill(
                    context,
                    &Rect::new(start, bottom, end - 1, bottom + 1),
                    color,
                );
            }
            y += line_height;
        }
        RestoreDC(context, saved);
    }
    size
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawTextW(
    context: u64,
    text: *const u16,
    count: i32,
    area: *mut Rect,
    options: u32,
) -> i32 {
    let text = match count {
        ..0 => unsafe { crate::text::units(text) },
        0 => &[],
        _ => unsafe { core::slice::from_raw_parts(text, count as usize) },
    };
    let area = unsafe { &mut *area };
    let size = draw_text(context, text, area, options);
    let mut height = size.y;
    if options & format::ONE_LINE != 0 {
        if options & format::MIDDLE != 0 {
            height = (area.height() + size.y) / 2;
        } else if options & format::BOTTOM != 0 {
            height = area.height();
        }
    }
    if options & format::MEASURE != 0 {
        area.right = area.left + size.x;
        area.bottom = area.top + size.y;
        height = size.y;
    }
    height
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawTextA(
    context: u64,
    text: *const u8,
    count: i32,
    area: *mut Rect,
    options: u32,
) -> i32 {
    let units = match count {
        ..0 => {
            let mut units = unsafe { wide(text) };
            units.pop();
            units
        }
        _ => {
            let bytes = unsafe { core::slice::from_raw_parts(text, count as usize) };
            alloc::string::String::from_utf8_lossy(bytes)
                .encode_utf16()
                .collect()
        }
    };
    let count = units.len() as i32;
    unsafe { DrawTextW(context, units.as_ptr(), count, area, options) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawTextExW(
    context: u64,
    text: *const u16,
    count: i32,
    area: *mut Rect,
    options: u32,
    _: u64,
) -> i32 {
    unsafe { DrawTextW(context, text, count, area, options) }
}
