//! Botones, textos fijos y `MessageBox`.

use crate::class::{self, ClassEx};
use crate::default::DefWindowProcW;
use crate::graphics::{self, draw_text, fill, mark, measure, push_button};
use crate::icon;
use crate::message::{DispatchMessageW, GetMessageW, PostQuitMessage, TranslateMessage, send};
use crate::native::*;
use crate::notice::{ReleaseCapture, SetCapture, SetFocus, activate};
use crate::paint::{BeginPaint, EndPaint, GetDC, ReleaseDC, invalidate};
use crate::text::{units, wide};
use crate::window::{
    self, CreateWindowExW, DestroyWindow, EnableWindow, GetClientRect, ShowWindow, with,
};
use crate::{Bool, FALSE, Procedure, TRUE, scroll};
use alloc::vec::Vec;

const OK: u64 = 1;
const CANCEL: u64 = 2;

/// Las clases que siempre existen.
pub fn register() {
    // SAFETY: `inicio_user32` se ejecuta con el módulo ya cargado.
    let instance = unsafe { GetModuleHandleW(core::ptr::null()) };
    let add = |name: &str, procedure: Procedure, style: u32, background: u64| {
        let class = ClassEx {
            size: size_of::<ClassEx>() as u32,
            style,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 16,
            instance,
            icon: 0,
            cursor: icon::cursor(cursor::ARROW),
            background,
            menu: 0,
            name: 0,
            small_icon: 0,
        };
        class::add(&class, name.encode_utf16().collect(), false);
    };
    const REDRAW: u32 = class::style::HORIZONTAL_REDRAW | class::style::VERTICAL_REDRAW;
    const DOUBLE: u32 = class::style::DOUBLE_CLICKS;
    let face = graphics::BUTTON_FACE as u64 + 1;
    add("Button", button, REDRAW | class::style::GLOBAL, 0);
    add("Static", label, REDRAW | class::style::GLOBAL, 0);
    add("#32770", dialog, class::style::GLOBAL, face);
    add(
        "ScrollBar",
        scroll::procedure,
        REDRAW | DOUBLE | class::style::GLOBAL,
        0,
    );
    crate::menu::register(instance);
}

/// Estado de un control: dos números en lo que la clase le reserva.
fn get(window: u64, at: usize) -> u32 {
    with(window, |window| {
        let bytes = window.extra.get(at * 4..at * 4 + 4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    })
    .flatten()
    .unwrap_or(0)
}

fn set(window: u64, at: usize, value: u32) {
    with(window, |window| {
        if let Some(bytes) = window.extra.get_mut(at * 4..at * 4 + 4) {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
    });
}

/// La que recibe los avisos de un control: la que lo contiene, o la dueña.
pub fn notified(window: u64) -> u64 {
    info(window).map_or(0, |info| match info.parent {
        0 => info.owner,
        parent => parent,
    })
}

pub fn client(window: u64) -> Rect {
    let mut area = Rect::default();
    unsafe { GetClientRect(window, &mut area) };
    area
}

pub fn is_enabled(window: u64) -> bool {
    info(window).is_some_and(|info| info.style & style::DISABLED == 0)
}

/// Punto de la pantalla de un mensaje del ratón.
pub fn to_screen(window: u64, lparam: u64) -> Point {
    let mut at = Point {
        x: low(lparam),
        y: high(lparam),
    };
    unsafe { window::ClientToScreen(window, &mut at) };
    at
}

/// Líneas que pide la rueda, hacia arriba si son positivas.
pub fn wheel_lines(wparam: u64) -> i32 {
    const NOTCH: i32 = 120;
    const LINES: i32 = 3;
    high(wparam) * LINES / NOTCH
}

/// Pregunta a la que lo contiene con qué colores dibujar.
pub fn back_brush(window: u64, context: u64, message: u32) -> u64 {
    let parent = notified(window);
    let brush = send(parent, message, context, window);
    if brush == 0 {
        graphics::control_color(message, context)
    } else {
        brush
    }
}

/// Fuente de un control, o la normal si no le han dado ninguna.
pub fn font_of(window: u64) -> u64 {
    match with(window, |window| window.font).unwrap_or(0) {
        0 => unsafe { GetStockObject(DEFAULT_GUI_FONT) },
        font => font,
    }
}

/// Dibuja un control con su fuente, dentro de `WM_PAINT`. Si el mensaje trae un
/// contexto, se dibuja en él.
pub fn paint(window: u64, given: u64, draw: impl FnOnce(u64, &Rect)) {
    let mut paint = core::mem::MaybeUninit::uninit();
    let area = client(window);
    let font = font_of(window);
    unsafe {
        let context = match given {
            0 => BeginPaint(window, paint.as_mut_ptr()),
            given => given,
        };
        let old = SelectObject(context, font);
        SetBkMode(context, 1);
        draw(context, &area);
        SelectObject(context, old);
        if given == 0 {
            EndPaint(window, paint.as_ptr());
        }
    }
}

/// Lo que tienen en común los controles.
pub fn common(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    match message {
        wm::SET_FONT => {
            with(window, |window| window.font = wparam);
            if lparam != 0 {
                invalidate(window, None, true);
            }
            0
        }
        wm::GET_FONT => with(window, |window| window.font).unwrap_or(0),
        wm::SET_TEXT => {
            let result = DefWindowProcW(window, message, wparam, lparam);
            invalidate(window, None, true);
            result
        }
        wm::ENABLE => {
            invalidate(window, None, true);
            0
        }
        wm::ERASE_BACKGROUND => 1,
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}

mod button_kind {
    pub const DEFAULT: u32 = 1;
    pub const CHECK: u32 = 2;
    pub const AUTO_CHECK: u32 = 3;
    pub const RADIO: u32 = 4;
    pub const THREE_STATES: u32 = 5;
    pub const AUTO_THREE_STATES: u32 = 6;
    pub const GROUP: u32 = 7;
    pub const AUTO_RADIO: u32 = 9;
}

const CHECKED: usize = 0;
const PRESSED: usize = 1;

/// Avisa a la ventana que contiene un control.
pub fn notify(window: u64, code: u64) {
    let id = with(window, |window| window.id).unwrap_or(0) & 0xFFFF;
    send(notified(window), wm::COMMAND, code << 16 | id, window);
}

fn click(window: u64) {
    use button_kind::*;
    let style = info(window).map_or(0, |info| info.style);
    let checked = get(window, CHECKED);
    match style & 0xF {
        AUTO_CHECK => set(window, CHECKED, (checked == 0) as u32),
        AUTO_THREE_STATES => set(window, CHECKED, (checked + 1) % 3),
        AUTO_RADIO => {
            // Los demás de su grupo se desmarcan.
            let parent = info(window).map_or(0, |info| info.parent);
            for other in children(parent) {
                let kind = info(other).map_or(0, |info| info.style & 0xF);
                if other != window && kind == AUTO_RADIO && is_button(other) {
                    set(other, CHECKED, 0);
                    invalidate(other, None, true);
                }
            }
            set(window, CHECKED, 1);
        }
        _ => {}
    }
    invalidate(window, None, true);
    const CLICKED: u64 = 0;
    notify(window, CLICKED);
}

fn is_button(window: u64) -> bool {
    let name = with(window, |window| window.class.name.clone());
    name.is_some_and(|name| {
        crate::text::lower(&name)
            .iter()
            .copied()
            .eq("button".encode_utf16())
    })
}

fn draw_button(window: u64, context: u64, area: &Rect) {
    use button_kind::*;
    let style = info(window).map_or(0, |info| info.style);
    let enabled = style & style::DISABLED == 0;
    let text = window::kernel_text(window, false).unwrap_or_default();
    let focused = state().focus == window;
    let brush = back_brush(
        window,
        context,
        match style & 0xF {
            0 | DEFAULT => wm::CONTROL_COLOR_BUTTON,
            _ => wm::CONTROL_COLOR_STATIC,
        },
    );
    unsafe { graphics::FillRect(context, area, brush) };
    if !enabled {
        unsafe { SetTextColor(context, graphics::GetSysColor(graphics::GRAY_TEXT)) };
    }
    const ONE_LINE: u32 = 0x24;
    const CENTER: u32 = 1;
    match style & 0xF {
        CHECK | AUTO_CHECK | RADIO | THREE_STATES | AUTO_THREE_STATES | AUTO_RADIO => {
            const SIZE: i32 = 13;
            let top = area.top + (area.height() - SIZE) / 2;
            let round = matches!(style & 0xF, RADIO | AUTO_RADIO);
            let place = Rect::sized(area.left, top, SIZE, SIZE);
            mark(context, &place, round, get(window, CHECKED) != 0);
            let label = Rect::new(area.left + SIZE + 5, area.top, area.right, area.bottom);
            draw_text(context, &text, &label, ONE_LINE);
            if focused {
                let size = measure(context, &graphics::without_prefix(&text).0);
                let top = area.top + (area.height() - size.y) / 2;
                let around = Rect::sized(label.left - 1, top, size.x + 2, size.y);
                unsafe { graphics::DrawFocusRect(context, &around) };
            }
        }
        GROUP => {
            let size = measure(context, &graphics::without_prefix(&text).0);
            let line = Rect::new(area.left, area.top + size.y / 2, area.right, area.bottom);
            graphics::frame(context, &line, 0xDC_DCDC);
            if !text.is_empty() {
                let label = Rect::sized(area.left + 9, area.top, size.x + 4, size.y);
                unsafe { graphics::FillRect(context, &label, brush) };
                draw_text(context, &text, &label, ONE_LINE | CENTER);
            }
        }
        kind => {
            let pressed = get(window, PRESSED) != 0;
            push_button(context, area, pressed, focused || kind == DEFAULT);
            draw_text(context, &text, area, ONE_LINE | CENTER);
            if focused {
                let inner = Rect::new(area.left + 3, area.top + 3, area.right - 3, area.bottom - 3);
                unsafe { graphics::DrawFocusRect(context, &inner) };
            }
        }
    }
}

unsafe extern "system" fn button(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const GET_CHECK: u32 = 0xF0;
    const SET_CHECK: u32 = 0xF1;
    const GET_STATE: u32 = 0xF2;
    const SET_STATE: u32 = 0xF3;
    const SET_STYLE: u32 = 0xF4;
    const CLICK: u32 = 0xF5;
    const SPACE: u64 = 0x20;
    let press = |pressed: bool| {
        set(window, PRESSED, pressed as u32);
        invalidate(window, None, true);
    };
    match message {
        wm::PAINT => {
            paint(window, wparam, |context, area| {
                draw_button(window, context, area);
            });
            0
        }
        wm::NC_HIT_TEST => {
            let kind = info(window).map_or(0, |info| info.style & 0xF);
            match kind {
                button_kind::GROUP => hit::TRANSPARENT as i64 as u64,
                _ => DefWindowProcW(window, message, wparam, lparam),
            }
        }
        wm::LEFT_DOWN | wm::LEFT_DOUBLE => {
            SetFocus(window);
            SetCapture(window);
            press(true);
            0
        }
        wm::MOUSE_MOVE if state().capture == window => {
            let mut area = Rect::default();
            unsafe { GetClientRect(window, &mut area) };
            let over = area.contains(low(lparam), high(lparam));
            if over != (get(window, PRESSED) != 0) {
                press(over);
            }
            0
        }
        wm::LEFT_UP => {
            let was_pressed = get(window, PRESSED) != 0;
            press(false);
            if state().capture == window {
                ReleaseCapture();
                if was_pressed {
                    click(window);
                }
            }
            0
        }
        wm::KEY_DOWN if wparam == SPACE => {
            press(true);
            0
        }
        wm::KEY_UP if wparam == SPACE => {
            if get(window, PRESSED) != 0 {
                press(false);
                click(window);
            }
            0
        }
        wm::SET_FOCUS | wm::KILL_FOCUS => {
            press(false);
            0
        }
        wm::GET_DIALOG_CODE => {
            let kind = info(window).map_or(0, |info| info.style & 0xF);
            match kind {
                0 => 0x2020, // DLGC_BUTTON | DLGC_UNDEFPUSHBUTTON
                button_kind::DEFAULT => 0x2010,
                _ => 0x2000,
            }
        }
        GET_CHECK => get(window, CHECKED) as u64,
        SET_CHECK => {
            set(window, CHECKED, wparam as u32);
            invalidate(window, None, true);
            0
        }
        GET_STATE => {
            let focus = (state().focus == window) as u64;
            get(window, CHECKED) as u64 | (get(window, PRESSED) as u64) << 2 | focus << 3
        }
        SET_STATE => {
            press(wparam != 0);
            0
        }
        SET_STYLE => {
            if let Some(info) = info(window) {
                let style = info.style & !0xFFFF | wparam as u32 & 0xFFFF;
                window::SetWindowLongW(window, -16, style as i32);
            }
            invalidate(window, None, true);
            0
        }
        CLICK => {
            click(window);
            0
        }
        _ => common(window, message, wparam, lparam),
    }
}

/// Texto fijo o icono.
unsafe extern "system" fn label(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const KIND: u32 = 0x1F;
    const CENTER: u32 = 1;
    const RIGHT: u32 = 2;
    const ICON: u32 = 3;
    const SIMPLE: u32 = 11;
    const LEFT_NO_WRAP: u32 = 12;
    const NO_PREFIX: u32 = 0x80;
    const NOTIFY: u32 = 0x100;
    const CENTER_IMAGE: u32 = 0x200;
    const SET_ICON: u32 = 0x170;
    const GET_ICON: u32 = 0x171;
    const SET_IMAGE: u32 = 0x172;
    const GET_IMAGE: u32 = 0x173;
    let icon = || with(window, |window| window.user_data).unwrap_or(0);
    match message {
        wm::PAINT => {
            let style = info(window).map_or(0, |info| info.style);
            paint(window, wparam, |context, area| {
                let brush = back_brush(window, context, wm::CONTROL_COLOR_STATIC);
                unsafe { graphics::FillRect(context, area, brush) };
                if style & KIND == ICON {
                    unsafe { icon::DrawIconEx(context, 0, 0, icon(), 32, 32, 0, 0, 3) };
                    return;
                }
                if style & style::DISABLED != 0 {
                    let gray = graphics::GetSysColor(graphics::GRAY_TEXT);
                    unsafe { SetTextColor(context, gray) };
                }
                let text = window::kernel_text(window, false).unwrap_or_default();
                let mut options = match style & KIND {
                    CENTER => 0x11,
                    RIGHT => 0x12,
                    SIMPLE => 0x20,
                    LEFT_NO_WRAP => 0,
                    _ => 0x10,
                };
                if style & NO_PREFIX != 0 {
                    options |= 0x800;
                }
                if style & CENTER_IMAGE != 0 {
                    options = options & !0x10 | 0x24;
                }
                draw_text(context, &text, area, options);
            });
            0
        }
        wm::NC_HIT_TEST => {
            let notifies = info(window).is_some_and(|info| info.style & NOTIFY != 0);
            if notifies {
                hit::CLIENT as u64
            } else {
                hit::TRANSPARENT as i64 as u64
            }
        }
        wm::LEFT_DOWN => {
            notify(window, 0);
            0
        }
        GET_ICON | GET_IMAGE => icon(),
        SET_ICON | SET_IMAGE => {
            let new = if message == SET_ICON { wparam } else { lparam };
            let old = with(window, |window| {
                core::mem::replace(&mut window.user_data, new)
            });
            invalidate(window, None, true);
            old.unwrap_or(0)
        }
        wm::GET_DIALOG_CODE => 0x100, // DLGC_STATIC
        _ => common(window, message, wparam, lparam),
    }
}

/// Controles por los que pasa el tabulador.
fn stops(window: u64) -> Vec<u64> {
    let usable = |&child: &u64| {
        info(child).is_some_and(|info| {
            info.style & ws::TAB_STOP != 0
                && info.style & style::DISABLED == 0
                && info.style & style::VISIBLE != 0
        })
    };
    children(window).into_iter().filter(usable).collect()
}

/// Teclas de los diálogos: tabulador, flechas, Intro y Escape.
fn dialog_key(dialog: u64, message: &Message) -> bool {
    const TAB: u64 = 0x09;
    const RETURN: u64 = 0x0D;
    const ESCAPE: u64 = 0x1B;
    const WANTS_ARROWS: u64 = 1;
    const WANTS_TAB: u64 = 2;
    const WANTS_ALL: u64 = 4;
    if message.message != wm::KEY_DOWN {
        return false;
    }
    let wanted = send(message.window, wm::GET_DIALOG_CODE, message.wparam, 0);
    if wanted & WANTS_ALL != 0 {
        return false;
    }
    let backwards = match message.wparam {
        TAB if wanted & WANTS_TAB == 0 => crate::input::GetKeyState(0x10) < 0,
        0x25 | 0x26 if wanted & WANTS_ARROWS == 0 => true,
        0x27 | 0x28 if wanted & WANTS_ARROWS == 0 => false,
        RETURN => {
            let focus = state().focus;
            let target = Some(focus).filter(|&focus| is_button(focus));
            let id = target.map_or(OK, |button| with(button, |b| b.id).unwrap_or(OK));
            send(dialog, wm::COMMAND, id & 0xFFFF, target.unwrap_or(0));
            return true;
        }
        ESCAPE => {
            send(dialog, wm::COMMAND, CANCEL, 0);
            return true;
        }
        _ => return false,
    };
    let stops = stops(dialog);
    if !stops.is_empty() {
        let at = stops.iter().position(|&stop| stop == state().focus);
        let next = match (at, backwards) {
            (Some(at), false) => (at + 1) % stops.len(),
            (Some(at), true) => (at + stops.len() - 1) % stops.len(),
            (None, _) => 0,
        };
        SetFocus(stops[next]);
    }
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsDialogMessageW(dialog: u64, message: *const Message) -> Bool {
    let message = unsafe { &*message };
    if message.window != dialog && window::IsChild(dialog, message.window) == 0 {
        return FALSE;
    }
    if !dialog_key(dialog, message) {
        unsafe {
            TranslateMessage(message);
            DispatchMessageW(message);
        }
    }
    TRUE
}

/// Función de las ventanas de `MessageBox`. El primer número es la respuesta.
unsafe extern "system" fn dialog(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    match message {
        wm::COMMAND => {
            let id = wparam & 0xFFFF;
            // Escape solo vale si se puede cancelar, o si no hay otra cosa.
            let offered = window::GetDlgItem(window, id as i32) != 0;
            let only_ok = window::GetDlgItem(window, OK as i32) != 0 && stops(window).len() == 1;
            if offered || only_ok {
                set(window, 0, if offered { id } else { OK } as u32);
            }
            0
        }
        wm::CLOSE => {
            send(window, wm::COMMAND, CANCEL, 0);
            0
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}

/// Símbolo de un mensaje: un círculo o un triángulo con un signo.
fn draw_symbol(context: u64, at: Point, kind: u32) {
    let (color, sign) = match kind {
        0x10 => (0x23_11E8, 'x'),
        0x20 => (0xD7_7800, '?'),
        0x30 => (0x00_B9FF, '!'),
        _ => (0xD7_7800, 'i'),
    };
    for row in 0..32 {
        let half = match kind {
            0x30 => row / 2,
            // Del círculo, la mitad de la cuerda de esa fila.
            _ => ((16 * 16 * 4 - (2 * row - 31) * (2 * row - 31)).max(0) as u32).isqrt() as i32 / 2,
        };
        fill(
            context,
            &Rect::sized(at.x + 16 - half, at.y + row, 2 * half, 1),
            color,
        );
    }
    unsafe {
        SetTextColor(context, if kind == 0x30 { 0 } else { 0xFF_FFFF });
        let area = Rect::sized(at.x, at.y + if kind == 0x30 { 5 } else { 0 }, 32, 32);
        draw_text(context, &[sign as u16], &area, 0x25);
        SetTextColor(context, 0);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxW(
    owner: u64,
    text: *const u16,
    title: *const u16,
    kind: u32,
) -> i32 {
    const BUTTON_WIDTH: i32 = 88;
    const BUTTON_HEIGHT: i32 = 26;
    const MARGIN: i32 = 12;
    const FOOTER: i32 = BUTTON_HEIGHT + 2 * MARGIN;
    let buttons: &[(u64, &str)] = match kind & 0xF {
        1 => &[(OK, "Aceptar"), (CANCEL, "Cancelar")],
        2 => &[(3, "&Anular"), (4, "&Reintentar"), (5, "&Omitir")],
        3 => &[(6, "&Sí"), (7, "&No"), (CANCEL, "Cancelar")],
        4 => &[(6, "&Sí"), (7, "&No")],
        5 => &[(4, "&Reintentar"), (CANCEL, "Cancelar")],
        6 => &[
            (CANCEL, "Cancelar"),
            (10, "&Reintentar"),
            (11, "Con&tinuar"),
        ],
        _ => &[(OK, "Aceptar")],
    };
    let text = unsafe { units(text) };
    let title: Vec<u16> = match unsafe { units(title) } {
        [] if title.is_null() => "Error".encode_utf16().chain([0]).collect(),
        title => title.iter().copied().chain([0]).collect(),
    };
    let symbol = kind & 0xF0;
    let screen = window::screen();
    // El texto manda en el tamaño.
    const WRAPPED: u32 = 0x10 | 0x800;
    let limit = Rect::new(0, 0, (screen.right * 5 / 8).max(320), 0);
    let context = GetDC(0);
    let size = unsafe {
        let old = SelectObject(context, GetStockObject(DEFAULT_GUI_FONT));
        let size = draw_text(context, text, &limit, WRAPPED | 0x400);
        SelectObject(context, old);
        size
    };
    ReleaseDC(0, context);
    let left = MARGIN + if symbol != 0 { 32 + MARGIN } else { 0 };
    let footer = buttons.len() as i32 * (BUTTON_WIDTH + 8) - 8 + 2 * MARGIN;
    let width = (left + size.x + 2 * MARGIN).max(footer).max(160);
    let body = size.y.max(if symbol != 0 { 32 } else { 0 }) + 4 * MARGIN;
    let style = ws::POPUP | ws::CAPTION | ws::SYSTEM_MENU;
    let mut frame = Rect::new(0, 0, width, body + FOOTER);
    unsafe { crate::frame::AdjustWindowRectEx(&mut frame, style, FALSE, ws::EX_DIALOG_FRAME) };
    let (outer_width, outer_height) = (frame.width(), frame.height());
    let owner = if owner == window::DESKTOP { 0 } else { owner };
    let class: Vec<u16> = "#32770\0".encode_utf16().collect();
    let button_class: Vec<u16> = "Button\0".encode_utf16().collect();
    let dialog = unsafe {
        CreateWindowExW(
            ws::EX_DIALOG_FRAME,
            class.as_ptr() as u64,
            title.as_ptr(),
            style,
            (screen.right - outer_width) / 2,
            (screen.bottom - outer_height) / 2,
            outer_width,
            outer_height,
            owner,
            0,
            0,
            0,
        )
    };
    if dialog == 0 {
        return 0;
    }
    let default = (kind >> 8 & 0xF) as usize;
    let mut focused = 0;
    for (at, (id, label)) in buttons.iter().enumerate() {
        let label: Vec<u16> = label.encode_utf16().chain([0]).collect();
        let from_right = (buttons.len() - at) as i32 * (BUTTON_WIDTH + 8) - 8;
        let button = unsafe {
            CreateWindowExW(
                0,
                button_class.as_ptr() as u64,
                label.as_ptr(),
                style::CHILD | style::VISIBLE | ws::TAB_STOP | (at == default) as u32,
                width - MARGIN - from_right,
                body + MARGIN,
                BUTTON_WIDTH,
                BUTTON_HEIGHT,
                dialog,
                *id,
                0,
                0,
            )
        };
        if at == default || focused == 0 {
            focused = button;
        }
    }
    let blocked = owner != 0 && EnableWindow(owner, FALSE) == 0;
    ShowWindow(dialog, 5);
    SetFocus(focused);
    let draw = || {
        let context = GetDC(dialog);
        unsafe {
            let old = SelectObject(context, GetStockObject(DEFAULT_GUI_FONT));
            fill(context, &Rect::new(0, 0, width, body), 0xFF_FFFF);
            SetBkMode(context, 1);
            let middle = |height: i32| (body - height) / 2;
            if symbol != 0 {
                let at = Point {
                    x: MARGIN,
                    y: middle(32),
                };
                draw_symbol(context, at, symbol);
            }
            let area = Rect::sized(left, middle(size.y), limit.right, size.y);
            draw_text(context, text, &area, WRAPPED);
            SelectObject(context, old);
        }
        ReleaseDC(dialog, context);
    };
    let mut answer = 0;
    while answer == 0 {
        let mut message = Message::default();
        if unsafe { GetMessageW(&mut message, 0, 0, 0) } <= 0 {
            PostQuitMessage(message.wparam as i32);
            answer = CANCEL as u32;
            break;
        }
        let repaint = message.window == dialog && message.message == wm::PAINT;
        unsafe {
            // También si el aviso es para otra ventana del programa.
            if window::IsChild(dialog, message.window) == 0 && message.window != dialog {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            } else {
                IsDialogMessageW(dialog, &message);
            }
        }
        if repaint {
            draw();
        }
        answer = get(dialog, 0);
    }
    if blocked {
        EnableWindow(owner, TRUE);
        activate(window::root(owner), false);
    }
    DestroyWindow(dialog);
    answer as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxA(
    owner: u64,
    text: *const u8,
    title: *const u8,
    kind: u32,
) -> i32 {
    let (text, wide_title) = unsafe { (wide(text), wide(title)) };
    let title = match title.is_null() {
        true => core::ptr::null(),
        false => wide_title.as_ptr(),
    };
    let text = if text.is_empty() {
        core::ptr::null()
    } else {
        text.as_ptr()
    };
    unsafe { MessageBoxW(owner, text, title, kind) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxExW(
    owner: u64,
    text: *const u16,
    title: *const u16,
    kind: u32,
    _: u16,
) -> i32 {
    unsafe { MessageBoxW(owner, text, title, kind) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CheckDlgButton(dialog: u64, id: i32, checked: u32) -> Bool {
    const SET_CHECK: u32 = 0xF1;
    send(window::GetDlgItem(dialog, id), SET_CHECK, checked as u64, 0);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsDlgButtonChecked(dialog: u64, id: i32) -> u32 {
    const GET_CHECK: u32 = 0xF0;
    send(window::GetDlgItem(dialog, id), GET_CHECK, 0, 0) as u32
}
