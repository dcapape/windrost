//! Dibujo de los controles, plano como en Windows 10.

use crate::base::{client, send};
use crate::native::*;

/// Colores, con el azul en los bits altos.
pub mod theme {
    pub const ACCENT: u32 = 0xD7_7800;
    pub const WINDOW: u32 = 0xFF_FFFF;
    pub const FACE: u32 = 0xF0_F0F0;
    pub const TEXT: u32 = 0x00_0000;
    pub const TEXT_DISABLED: u32 = 0x6D_6D6D;
    pub const TEXT_FAINT: u32 = 0xA0_A0A0;
    /// Elegido sin el teclado, y bajo el ratón.
    pub const SELECTED_AWAY: u32 = 0xD9_D9D9;
    pub const HOT: u32 = 0xFB_F1E5;
    pub const HOT_BORDER: u32 = 0xF0_B400;
    pub const PRESSED: u32 = 0xF7_E4CC;
    /// Rayas que separan.
    pub const LINE: u32 = 0xE5_E5E5;
    pub const EDGE: u32 = 0xD9_D9D9;
    pub const BORDER: u32 = 0xAC_ACAC;
    pub const BUTTON: u32 = 0xE1_E1E1;
    pub const BUTTON_BORDER: u32 = 0xAD_ADAD;
    pub const MARK: u32 = 0x33_3333;
    /// El que hace de transparente en los dibujos antiguos.
    pub const GRAY: u32 = 0xC0_C0C0;
    pub const ARROW: u32 = 0x60_6060;
    pub const TIP_TEXT: u32 = 0x57_5757;
    pub const TIP_BORDER: u32 = 0x76_7676;
}

/// Sin color: `CLR_NONE` y `CLR_DEFAULT`.
pub const NO_COLOR: u32 = 0xFFFF_FFFF;
pub const DEFAULT_COLOR: u32 = 0xFF00_0000;

/// Opciones de `DrawText`.
pub mod format {
    pub const CENTER: u32 = 0x1;
    pub const RIGHT: u32 = 0x2;
    pub const MIDDLE: u32 = 0x4;
    pub const WRAP: u32 = 0x10;
    pub const ONE_LINE: u32 = 0x20;
    pub const MEASURE: u32 = 0x400;
    pub const NO_PREFIX: u32 = 0x800;
    pub const END_ELLIPSIS: u32 = 0x8000;
    /// Sin subrayar la letra que va detrás de `&`.
    pub const HIDE_PREFIX: u32 = 0x10_0000;
    /// Una línea centrada en alto, con puntos si no cabe.
    pub const LINE: u32 = ONE_LINE | MIDDLE | NO_PREFIX | END_ELLIPSIS;
}

pub fn fill(context: u64, area: &Rect, color: u32) {
    if area.is_empty() {
        return;
    }
    // SAFETY: el pincel se crea y se borra aquí.
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(context, area, brush);
        DeleteObject(brush);
    }
}

/// Borde de un píxel.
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
    // SAFETY: el puntero es válido.
    unsafe {
        let old = SetTextColor(context, theme::TEXT);
        DrawFocusRect(context, area);
        SetTextColor(context, old);
    }
}

pub fn text(context: u64, text: &[u16], area: &Rect, options: u32, color: u32) {
    let mut area = *area;
    // SAFETY: la longitud es la del texto.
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
    // SAFETY: la longitud es la del texto.
    unsafe { GetTextExtentPoint32W(context, text.as_ptr(), text.len() as i32, &mut size) };
    size
}

/// Sin los `&` que subrayan una letra.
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

/// La letra subrayada, en minúscula.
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

/// La letra de un control, o la normal si no le han dado ninguna.
pub fn font_or_default(font: u64) -> u64 {
    match font {
        // SAFETY: solo da un objeto que siempre existe.
        0 => unsafe { GetStockObject(DEFAULT_GUI_FONT) },
        font => font,
    }
}

/// Mide con una letra, sin ninguna ventana.
pub fn measuring<T>(font: u64, action: impl FnOnce(u64) -> T) -> T {
    // SAFETY: el contexto se devuelve aquí.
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

/// Ancho medio de las letras.
pub fn average_width(font: u64) -> i32 {
    let mut metrics = TextMetrics::default();
    // SAFETY: el puntero es válido.
    measuring(font, |context| unsafe {
        GetTextMetricsW(context, &mut metrics)
    });
    metrics.average
}

/// Dibuja un control dentro de `WM_PAINT`, o en el contexto que traiga el mensaje.
pub fn paint(window: u64, given: u64, font: u64, draw: impl FnOnce(u64, &Rect, &Rect)) {
    const TRANSPARENT: i32 = 1;
    let area = client(window);
    let mut paint = Paint::default();
    // SAFETY: los punteros son válidos durante cada llamada.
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

/// Dibuja sin salirse de un sitio.
pub fn clipped(context: u64, area: &Rect, action: impl FnOnce()) {
    // SAFETY: lo guardado se recupera aquí.
    unsafe {
        let saved = SaveDC(context);
        IntersectClipRect(context, area.left, area.top, area.right, area.bottom);
        action();
        RestoreDC(context, saved);
    }
}

/// El fondo que pone la ventana que contiene al control.
pub fn parent_back(window: u64, context: u64, area: &Rect) {
    let parent = crate::base::parent_of(window);
    let brush = send(parent, wm::CONTROL_COLOR_STATIC, context, window);
    // SAFETY: un pincel que no vale no dibuja nada.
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

/// Flecha fina en ángulo, en medio de un sitio. `reach` es lo que mide medio lado.
pub fn chevron(context: u64, area: &Rect, direction: Direction, reach: i32, color: u32) {
    let (x, y) = (
        (area.left + area.right - 1) / 2,
        (area.top + area.bottom - 1) / 2,
    );
    for at in -reach..=reach {
        // Lo que se aparta de la punta, a lo largo de la flecha.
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

/// Triángulo lleno.
pub fn triangle(context: u64, area: &Rect, direction: Direction, size: i32, color: u32) {
    let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
    for row in 0..size {
        let half = size - 1 - row;
        let line = match direction {
            Direction::Down => Rect::sized(x - half - 1, y - size / 2 + row, 2 * half + 1, 1),
            Direction::Up => Rect::sized(x - half - 1, y + size / 2 - row, 2 * half + 1, 1),
            Direction::Right => Rect::sized(x - size / 2 + row, y - half - 1, 1, 2 * half + 1),
            Direction::Left => Rect::sized(x + size / 2 - row, y - half - 1, 1, 2 * half + 1),
        };
        fill(context, &line, color);
    }
}

/// Casilla, vacía, marcada o a medias.
pub fn check_box(context: u64, area: &Rect, checked: bool, hot: bool) {
    fill(context, area, theme::WINDOW);
    let color = if hot { theme::ACCENT } else { theme::MARK };
    frame(context, area, color);
    if !checked {
        return;
    }
    let size = area.width().min(area.height());
    for at in 0..size - 4 {
        // Baja un tercio y luego sube.
        let turn = (size - 4) / 3;
        let y = match at < turn {
            true => size / 2 + at,
            false => size / 2 + turn - (at - turn),
        };
        let point = Rect::sized(area.left + 2 + at, area.top + y - 1, 1, 2);
        fill(context, &point, color);
    }
}

/// Mezcla dos colores, por mitades.
pub fn halfway(first: u32, second: u32) -> u32 {
    ((first ^ second) & 0xFE_FEFE) / 2 + (first & second)
}

/// `NMCUSTOMDRAW`: deja que el programa intervenga en cada paso del dibujo.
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

/// Pasos del dibujo.
pub mod stage {
    pub const BEFORE: u32 = 1;
    pub const AFTER: u32 = 2;
    pub const ITEM: u32 = 0x1_0000;
    pub const SUBITEM: u32 = 0x2_0000;
}

/// Lo que contesta el programa a cada paso.
pub mod answer {
    pub const SKIP: u64 = 4;
    pub const AFTER: u64 = 0x10;
    pub const EACH_ITEM: u64 = 0x20;
}

/// Estado de lo que se dibuja.
pub mod item_state {
    pub const SELECTED: u32 = 1;
    pub const DISABLED: u32 = 4;
    pub const CHECKED: u32 = 8;
    pub const FOCUSED: u32 = 0x10;
    pub const HOT: u32 = 0x40;
}

/// Pregunta en un paso. `T` empieza por un `Custom`.
pub fn ask<T>(window: u64, data: &mut T) -> u64 {
    crate::base::notify_with(window, crate::base::nm::CUSTOM_DRAW, data)
}
