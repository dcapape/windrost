//! Colores del sistema, rellenos, bordes y texto con formato.

use crate::native::*;
use crate::text::wide;
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;
use comun::user::Lock;

pub const WINDOW: i32 = 5;
pub const WINDOW_TEXT: i32 = 8;
pub const BUTTON_FACE: i32 = 15;
pub const GRAY_TEXT: i32 = 17;

/// Los de Windows 11, del 0 al 30.
const COLORS: [u32; 31] = [
    0xC8_C8C8, 0x00_0000, 0xD1_B499, 0xDB_CDBF, 0xF0_F0F0, 0xFF_FFFF, 0x64_6464, 0x00_0000,
    0x00_0000, 0x00_0000, 0xB4_B4B4, 0xFC_F7F4, 0xAB_ABAB, 0xD7_7800, 0xFF_FFFF, 0xF0_F0F0,
    0xA0_A0A0, 0x6D_6D6D, 0x00_0000, 0x00_0000, 0xFF_FFFF, 0x69_6969, 0xE3_E3E3, 0x00_0000,
    0xE1_FFFF, 0x00_0000, 0xCC_6600, 0xEA_D1B9, 0xF2_E4D7, 0xD7_7800, 0xF0_F0F0,
];

#[unsafe(no_mangle)]
pub extern "system" fn GetSysColor(index: i32) -> u32 {
    COLORS.get(index as usize).copied().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetSysColors(_: i32, _: u64, _: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSysColorBrush(index: i32) -> u64 {
    static BRUSHES: Lock<[u64; COLORS.len()]> = Lock::new([0; COLORS.len()]);
    let mut brushes = BRUSHES.lock();
    let Some(brush) = brushes.get_mut(index as usize) else {
        return 0;
    };
    if *brush == 0 {
        *brush = unsafe { CreateSolidBrush(COLORS[index as usize]) };
    }
    *brush
}

/// Un pincel, o un color del sistema más uno.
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
            // Da igual en qué orden vengan las esquinas.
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

/// Rellena con un color liso.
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

/// Borde de un píxel.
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

/// Un punto sí y otro no, invertidos: dibujado dos veces, desaparece.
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
    let (light, dark) = (0xFF_FFFF, 0xA0_A0A0);
    let raised = edge & RAISED != 0;
    let mut inner = *area;
    // Las dos rayas: por fuera y por dentro, si están pedidas.
    for wanted in [edge & 3, edge & 0xC] {
        if wanted == 0 {
            continue;
        }
        let (upper, lower) = if raised { (light, dark) } else { (dark, light) };
        let sides = edges(&inner);
        // BF_LEFT, BF_TOP, BF_RIGHT y BF_BOTTOM.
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

/// Botones, casillas y demás piezas.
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
    let back = if pressed { 0xF7_E4CC } else { 0xE1_E1E1 };
    let border = if pressed || highlighted {
        0xD7_7800
    } else {
        0xAD_ADAD
    };
    fill(context, area, back);
    frame(context, area, border);
}

/// Botón redondo, con los bordes suavizados sobre lo que haya debajo.
fn round_mark(context: u64, area: &Rect, checked: bool) {
    const BACK: u32 = 0xFF_FFFF;
    const INK: u32 = 0x33_3333;
    /// En cada píxel se miran 4 × 4 puntos. Las distancias van en octavos de píxel, así
    /// que cada punto cae en un número impar.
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
            // Fuera de lo que se puede dibujar.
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
                INK
            } else {
                BACK
            };
            for (at, part) in total.iter_mut().enumerate() {
                *part += color >> (8 * at) & 0xFF;
            }
        }
        let [red, green, blue] = total.map(|part| part / (POINTS * POINTS) as u32);
        unsafe { SetPixelV(context, left + x, top + y, blue << 16 | green << 8 | red) };
    }
}

/// Casilla o botón redondo.
pub fn mark(context: u64, area: &Rect, round: bool, checked: bool) {
    if round {
        return round_mark(context, area, checked);
    }
    fill(context, area, 0xFF_FFFF);
    frame(context, area, 0x33_3333);
    if checked {
        let size = area.width().min(area.height());
        for at in 0..size - 4 {
            // Baja un tercio y luego sube.
            let turn = (size - 4) / 3;
            let y = match at < turn {
                true => size / 2 + at,
                false => size / 2 + turn - (at - turn),
            };
            let point = Rect::sized(area.left + 2 + at, area.top + y - 1, 1, 2);
            fill(context, &point, 0x33_3333);
        }
    }
}

/// Hacia dónde apunta una flecha.
#[derive(Clone, Copy)]
pub enum Direction {
    Left,
    Up,
    Right,
    Down,
}

/// Flecha fina en ángulo, en medio de `area`.
pub fn chevron(context: u64, area: &Rect, direction: Direction, color: u32) {
    const REACH: i32 = 3;
    let (x, y) = (
        (area.left + area.right - 1) / 2,
        (area.top + area.bottom - 1) / 2,
    );
    for at in -REACH..=REACH {
        // Lo que se aparta de la punta, a lo largo de la flecha.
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

/// Colores comunes de los controles.
pub mod theme {
    pub const ACCENT: u32 = 0xD7_7800;
    pub const BORDER: u32 = 0x7A_7A7A;
    pub const BORDER_HOT: u32 = 0x17_1717;
    pub const BORDER_DISABLED: u32 = 0xCC_CCCC;
    pub const TRACK: u32 = 0xF0_F0F0;
    pub const THUMB: u32 = 0xCD_CDCD;
    pub const THUMB_HOT: u32 = 0xA6_A6A6;
    pub const THUMB_PRESSED: u32 = 0x60_6060;
    pub const ARROW: u32 = 0x60_6060;
    pub const ARROW_HOT: u32 = 0xDA_DADA;
    pub const ARROW_DISABLED: u32 = 0xBF_BFBF;
    pub const BUTTON_HOT: u32 = 0xFB_F1E5;
    pub const BUTTON_DISABLED: u32 = 0xCC_CCCC;

    /// Borde de un cuadro de texto o de una lista.
    pub const fn border(enabled: bool, focused: bool, hot: bool) -> u32 {
        match (enabled, focused, hot) {
            (false, ..) => BORDER_DISABLED,
            (_, true, _) => ACCENT,
            (.., true) => BORDER_HOT,
            _ => BORDER,
        }
    }
}

/// Colores de los controles, cuando el programa no los elige.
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

/// Quita los `&` que subrayan la letra siguiente. Devuelve también cuál es.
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

/// Acorta un texto con puntos suspensivos para que quepa.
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

/// Reparte un párrafo en líneas que caben en `width`.
fn wrap<'a>(context: u64, text: &'a [u16], width: i32, lines: &mut Vec<&'a [u16]>) {
    const SPACE: u16 = b' ' as u16;
    let mut rest = text;
    loop {
        let mut end = 0;
        let mut at = 0;
        // Palabra a palabra, hasta que no quepa.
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

/// `DrawText`: devuelve lo que ocupa el texto.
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
        // El salto del final no abre otra línea.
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
            // Los renglones son trozos del texto: se mira en cuál cae la letra.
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
