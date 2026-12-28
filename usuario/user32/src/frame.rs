//! Marco de las ventanas: bordes, título, botones, y moverlas y cambiarlas de
//! tamaño con el ratón.

use crate::graphics::{self, draw_text, fill};
use crate::message::{DispatchMessageW, GetMessageW, PostQuitMessage, send};
use crate::native::*;
use crate::notice::{ReleaseCapture, SetCapture};
use crate::paint::{GetWindowDC, ReleaseDC};
use crate::window::{self, SetWindowPos, ShowWindow, swp, with};
use crate::{Bool, FALSE, TRUE, icon, menu, scroll};

/// Borde de las ventanas que se pueden cambiar de tamaño.
pub const THICK: i32 = 8;
/// De ese borde, lo que no se ve.
const HIDDEN: i32 = THICK - 1;
pub const CAPTION: i32 = 23;
pub const MENU: i32 = 20;
/// Cuánto miden las esquinas que cambian el ancho y el alto a la vez.
const CORNER: i32 = 16;

pub const fn margin(style: u32) -> i32 {
    if style & ws::THICK_FRAME != 0 {
        HIDDEN
    } else {
        0
    }
}

/// Ancho del borde, sin el hundido de dentro.
fn border(style: u32, ex_style: u32) -> i32 {
    let edges = ex_style & (ws::EX_STATIC_EDGE | ws::EX_DIALOG_FRAME);
    let mut width = if edges == ws::EX_STATIC_EDGE {
        1
    } else if edges != 0 || style & (ws::THICK_FRAME | ws::DIALOG_FRAME) != 0 {
        2
    } else {
        0
    };
    if style & ws::THICK_FRAME != 0 {
        width += THICK - 3;
    }
    if style & (ws::BORDER | ws::DIALOG_FRAME) != 0 || ex_style & ws::EX_DIALOG_FRAME != 0 {
        width += 1;
    }
    width
}

const fn has_caption(style: u32) -> bool {
    style & ws::CAPTION == ws::CAPTION
}

/// Lo que el marco añade por la izquierda, arriba, la derecha y abajo.
fn insets(style: u32, ex_style: u32, has_menu: bool) -> Rect {
    let border = border(style, ex_style);
    let edge = if ex_style & ws::EX_CLIENT_EDGE != 0 {
        2
    } else {
        0
    };
    let caption = if has_caption(style) { CAPTION } else { 0 };
    let menu = if has_menu { MENU } else { 0 };
    let side = border + edge;
    Rect::new(side, side + caption + menu, side, side)
}

/// La zona de dibujo que queda dentro del marco. Respuesta a `WM_NCCALCSIZE`.
pub fn inside(window: u64, frame: &Rect) -> Rect {
    let Some(info) = info(window) else {
        return *frame;
    };
    let insets = insets(info.style, info.ex_style, menu::bar_of(window).is_some());
    let area = Rect::new(
        frame.left + insets.left,
        frame.top + insets.top,
        frame.right - insets.right,
        frame.bottom - insets.bottom,
    );
    let (right, bottom) = scroll::insets(info.style, area.width(), area.height());
    Rect::new(
        area.left,
        area.top,
        area.right - right,
        area.bottom - bottom,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AdjustWindowRectEx(
    area: *mut Rect,
    style: u32,
    has_menu: Bool,
    ex_style: u32,
) -> Bool {
    let insets = insets(style, ex_style, has_menu != 0);
    let area = unsafe { &mut *area };
    *area = Rect::new(
        area.left - insets.left,
        area.top - insets.top,
        area.right + insets.right,
        area.bottom + insets.bottom,
    );
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AdjustWindowRect(
    area: *mut Rect,
    style: u32,
    has_menu: Bool,
) -> Bool {
    unsafe { AdjustWindowRectEx(area, style, has_menu, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AdjustWindowRectExForDpi(
    area: *mut Rect,
    style: u32,
    has_menu: Bool,
    ex_style: u32,
    _: u32,
) -> Bool {
    unsafe { AdjustWindowRectEx(area, style, has_menu, ex_style) }
}

/// Botones del título, respecto a la esquina de la ventana, y si se pueden usar.
fn buttons(info: &WindowInfo) -> [Option<(i32, Rect, bool)>; 3] {
    let style = info.style;
    if !has_caption(style) || style & ws::SYSTEM_MENU == 0 {
        return [None; 3];
    }
    let border = border(style, info.ex_style);
    let maximized = style & ws::MAXIMIZED != 0;
    let top = if maximized { border } else { 1 };
    let bottom = border + CAPTION;
    let (width, edge) = match style & ws::THICK_FRAME {
        0 => (32, 1),
        _ => (45, THICK),
    };
    let right = info.frame.width() - edge;
    let place = |at: i32| Rect::new(right - width * (at + 1), top, right - width * at, bottom);
    let (minimize, maximize) = (style & ws::MINIMIZE_BOX != 0, style & ws::MAXIMIZE_BOX != 0);
    let any = minimize || maximize;
    [
        Some((hit::CLOSE, place(0), true)),
        any.then_some((hit::MAXIMIZE, place(1), maximize)),
        any.then_some((hit::MINIMIZE, place(2), minimize)),
    ]
}

/// Sobre qué parte de la ventana está un punto de la pantalla.
pub fn hit_test(window: u64, x: i32, y: i32) -> i32 {
    let Some(info) = info(window) else {
        return hit::NOWHERE;
    };
    if info.client.contains(x, y) {
        return hit::CLIENT;
    }
    if !info.frame.contains(x, y) {
        return hit::NOWHERE;
    }
    let (x, y) = (x - info.frame.left, y - info.frame.top);
    let (width, height) = (info.frame.width(), info.frame.height());
    let border = border(info.style, info.ex_style);
    if info.style & ws::THICK_FRAME != 0 && info.style & ws::MAXIMIZED == 0 {
        // En el borde de arriba caben los botones: queda más estrecho.
        let top = if has_caption(info.style) { 5 } else { border };
        let near = |at: i32, size: i32, thick: i32, reach: i32| {
            (
                at < thick,
                at >= size - border,
                at < reach,
                at >= size - reach,
            )
        };
        let (left, right, near_left, near_right) = near(x, width, border, CORNER);
        let (above, below, near_top, near_bottom) = near(y, height, top, CORNER);
        if above || below || left || right {
            return match () {
                _ if above && near_left || left && near_top => hit::TOP_LEFT,
                _ if above && near_right || right && near_top => hit::TOP_RIGHT,
                _ if below && near_left || left && near_bottom => hit::BOTTOM_LEFT,
                _ if below && near_right || right && near_bottom => hit::BOTTOM_RIGHT,
                _ if above => hit::TOP,
                _ if below => hit::BOTTOM,
                _ if left => hit::LEFT,
                _ => hit::RIGHT,
            };
        }
    }
    if let Some(zone) = scroll::hit_test(&info, x + info.frame.left, y + info.frame.top) {
        return zone;
    }
    for (zone, area, _) in buttons(&info).into_iter().flatten() {
        if area.contains(x, y) {
            return zone;
        }
    }
    let caption = if has_caption(info.style) {
        border + CAPTION
    } else {
        border
    };
    if has_caption(info.style) && y < caption {
        return hit::CAPTION;
    }
    if menu::bar_of(window).is_some() && y < caption + MENU {
        return hit::MENU;
    }
    hit::BORDER
}

mod color {
    pub const TITLE: u32 = 0xFF_FFFF;
    pub const ACTIVE_BORDER: u32 = 0x70_7070;
    pub const INACTIVE_BORDER: u32 = 0xBB_BBBB;
    pub const TEXT: u32 = 0;
    pub const INACTIVE_TEXT: u32 = 0x99_9999;
    pub const PRESSED: u32 = 0xCC_CCCC;
    pub const CLOSE_PRESSED: u32 = 0x7A_70F1;
}

fn draw_button(context: u64, button: (i32, Rect, bool), info: &WindowInfo, active: bool) {
    let (zone, area, enabled) = button;
    let color = match active && enabled {
        true => color::TEXT,
        false => color::INACTIVE_TEXT,
    };
    let maximized = info.style & ws::MAXIMIZED != 0;
    draw_symbol(context, zone, &area, maximized, color);
}

/// El dibujo de un botón del título, sin el fondo.
fn draw_symbol(context: u64, zone: i32, area: &Rect, maximized: bool, color: u32) {
    let (x, y) = (
        (area.left + area.right) / 2 - 5,
        (area.top + area.bottom) / 2 - 5,
    );
    let frame = |left: i32, top: i32, size: i32| {
        for line in [
            Rect::sized(left, top, size, 1),
            Rect::sized(left, top + size - 1, size, 1),
            Rect::sized(left, top, 1, size),
            Rect::sized(left + size - 1, top, 1, size),
        ] {
            fill(context, &line, color);
        }
    };
    match zone {
        hit::MINIMIZE => fill(context, &Rect::sized(x, y + 5, 10, 1), color),
        hit::MAXIMIZE if maximized => {
            frame(x, y + 2, 8);
            fill(context, &Rect::sized(x + 2, y, 8, 1), color);
            fill(context, &Rect::sized(x + 9, y, 1, 8), color);
        }
        hit::MAXIMIZE => frame(x, y, 10),
        _ => {
            for at in 0..10 {
                fill(context, &Rect::sized(x + at, y + at, 1, 1), color);
                fill(context, &Rect::sized(x + 9 - at, y + at, 1, 1), color);
            }
        }
    }
}

/// Un botón del título suelto, para `DrawFrameControl`.
pub fn draw_loose_button(context: u64, area: &Rect, state: u32) {
    const KIND: u32 = 0xF;
    const INACTIVE: u32 = 0x100;
    const PRESSED: u32 = 0x200;
    const HOT: u32 = 0x1000;
    const HOT_BACK: u32 = 0xE5_E5E5;
    const HOT_CLOSE: u32 = 0x23_11E8;
    let (zone, maximized) = match state & KIND {
        0 => (hit::CLOSE, false),
        1 => (hit::MINIMIZE, false),
        2 => (hit::MAXIMIZE, false),
        3 => (hit::MAXIMIZE, true),
        // El de la ayuda.
        _ => (hit::CAPTION, false),
    };
    let is_close = zone == hit::CLOSE;
    let (back, ink) = match () {
        _ if state & PRESSED != 0 && is_close => (color::CLOSE_PRESSED, color::TITLE),
        _ if state & PRESSED != 0 => (color::PRESSED, color::TEXT),
        _ if state & HOT != 0 && is_close => (HOT_CLOSE, color::TITLE),
        _ if state & HOT != 0 => (HOT_BACK, color::TEXT),
        _ if state & INACTIVE != 0 => (
            graphics::GetSysColor(graphics::BUTTON_FACE),
            color::INACTIVE_TEXT,
        ),
        _ => (graphics::GetSysColor(graphics::BUTTON_FACE), color::TEXT),
    };
    fill(context, area, back);
    if zone != hit::CAPTION {
        draw_symbol(context, zone, area, maximized, ink);
        return;
    }
    // SAFETY: el contexto es del programa, y se deja como estaba.
    unsafe {
        let old = SetTextColor(context, ink);
        let mode = SetBkMode(context, 1);
        const CENTERED: u32 = 0x25;
        draw_text(context, &[b'?' as u16], area, CENTERED);
        SetBkMode(context, mode);
        SetTextColor(context, old);
    }
}

/// Pinta el marco. `pressed` es el botón que se está pulsando.
fn paint(window: u64, pressed: i32) {
    let Some(info) = info(window) else {
        return;
    };
    if info.style & style::MINIMIZED != 0 || info.client == info.frame {
        return;
    }
    let active = with(window, |window| window.active).unwrap_or(false);
    if with(window, |window| window.flat) == Some(true) {
        paint_flat(window, &info);
        return;
    }
    let context = GetWindowDC(window);
    // La zona de dibujo es del programa, aunque se quede con la parte del título.
    let own = info.client.offset(-info.frame.left, -info.frame.top);
    // SAFETY: solo cambia el recorte.
    unsafe { ExcludeClipRect(context, own.left, own.top, own.right, own.bottom) };
    let whole = Rect::sized(0, 0, info.frame.width(), info.frame.height());
    // Con las barras de desplazamiento, que van dentro del borde.
    let client = scroll::with_bars(&info).offset(-info.frame.left, -info.frame.top);
    let border = border(info.style, info.ex_style);
    let bar = menu::bar_of(window);
    let is_child = info.parent != 0;
    // El marco, alrededor de la zona de dibujo.
    let title = has_caption(info.style);
    let back = match title || info.style & ws::THICK_FRAME != 0 {
        true => color::TITLE,
        false => graphics::GetSysColor(graphics::BUTTON_FACE),
    };
    for side in [
        Rect::new(0, 0, whole.right, client.top),
        Rect::new(0, client.bottom, whole.right, whole.bottom),
        Rect::new(0, client.top, client.left, client.bottom),
        Rect::new(client.right, client.top, whole.right, client.bottom),
    ] {
        fill(context, &side, back);
    }
    if border > 0 {
        let line = match active || is_child {
            true => color::ACTIVE_BORDER,
            false => color::INACTIVE_BORDER,
        };
        let margin = margin(info.style);
        let edge = Rect::new(margin, 0, whole.right - margin, whole.bottom - margin);
        graphics::frame(context, &edge, line);
    }
    if info.ex_style & ws::EX_CLIENT_EDGE != 0 {
        let edge = Rect::new(
            client.left - 2,
            client.top - 2,
            client.right + 2,
            client.bottom + 2,
        );
        graphics::frame(context, &edge, 0xA0_A0A0);
        let inner = Rect::new(edge.left + 1, edge.top + 1, edge.right - 1, edge.bottom - 1);
        graphics::frame(context, &inner, 0x69_6969);
    }
    // Con `WM_NCCALCSIZE`, un programa puede quitar la barra y dibujar ahí.
    if title && client.top > 0 {
        let maximized = info.style & ws::MAXIMIZED != 0;
        let top = if maximized { border } else { 1 };
        let bottom = border + CAPTION;
        let mut left = border + 6;
        let small = icon::of_window(window, false);
        if small != 0 && info.ex_style & ws::EX_DIALOG_FRAME == 0 {
            let y = (top + bottom - 16) / 2;
            unsafe { icon::DrawIconEx(context, left, y, small, 16, 16, 0, 0, 3) };
            left += 22;
        }
        let buttons = buttons(&info);
        let used = buttons.iter().flatten().map(|(_, area, _)| area.left).min();
        let area = Rect::new(left, top, used.unwrap_or(whole.right - border), bottom);
        let text = window::kernel_text(window, false).unwrap_or_default();
        let text_color = if active {
            color::TEXT
        } else {
            color::INACTIVE_TEXT
        };
        unsafe {
            let font = SelectObject(context, GetStockObject(DEFAULT_GUI_FONT));
            SetBkMode(context, 1);
            SetTextColor(context, text_color);
            const ONE_LINE: u32 = 0x4 | 0x20 | 0x800 | 0x8000;
            draw_text(context, &text, &area, ONE_LINE);
            SelectObject(context, font);
        }
        for button in buttons.into_iter().flatten() {
            if button.0 == pressed {
                let color = match button.0 {
                    hit::CLOSE => color::CLOSE_PRESSED,
                    _ => color::PRESSED,
                };
                fill(context, &button.1, color);
            }
            draw_button(context, button, &info, active);
        }
    }
    if let Some(bar) = bar {
        let top = client.top - MENU - (info.ex_style & ws::EX_CLIENT_EDGE != 0) as i32 * 2;
        let area = Rect::new(client.left, top, client.right, top + MENU);
        menu::draw_bar(context, bar, &area, None);
    }
    scroll::draw_in_frame(window, &info, context);
    ReleaseDC(window, context);
}

/// El de los cuadros de texto y las listas: una línea que dice si tiene el teclado,
/// si está el ratón encima y si se puede usar.
fn paint_flat(window: u64, info: &WindowInfo) {
    let context = GetWindowDC(window);
    let whole = Rect::sized(0, 0, info.frame.width(), info.frame.height());
    let client = scroll::with_bars(info).offset(-info.frame.left, -info.frame.top);
    let disabled = info.style & style::DISABLED != 0;
    let back = match disabled {
        true => graphics::GetSysColor(graphics::BUTTON_FACE),
        false => graphics::GetSysColor(graphics::WINDOW),
    };
    for side in [
        Rect::new(0, 0, whole.right, client.top),
        Rect::new(0, client.bottom, whole.right, whole.bottom),
        Rect::new(0, client.top, client.left, client.bottom),
        Rect::new(client.right, client.top, whole.right, client.bottom),
    ] {
        fill(context, &side, back);
    }
    if client.top > 0 {
        let hot = with(window, |window| window.hot).unwrap_or(false);
        let focused = state().focus == window;
        let line = graphics::theme::border(!disabled, focused, hot);
        graphics::frame(context, &whole, line);
    }
    scroll::draw_in_frame(window, info, context);
    ReleaseDC(window, context);
}

/// El ratón pasa por una zona de la ventana.
pub fn hover(window: u64, zone: i32, x: i32, y: i32) {
    if with(window, |window| {
        window.flat && !core::mem::replace(&mut window.hot, true)
    }) == Some(true)
    {
        refresh(window);
        let _ = request(operation::TRACK, window, [1, 0, 0, 0]);
    }
    scroll::hover(window, zone, x, y);
}

/// El ratón se ha ido de la ventana. Devuelve si el programa quería saberlo.
pub fn leave(window: u64, keep: bool) -> bool {
    if with(window, |window| core::mem::take(&mut window.hot)) == Some(true) {
        refresh(window);
    }
    scroll::leave(window);
    with(window, |window| match keep {
        true => window.tracking,
        false => core::mem::take(&mut window.tracking),
    })
    .unwrap_or(false)
}

/// Dónde está la barra del menú en la pantalla.
pub fn bar_area(window: u64) -> Option<Rect> {
    menu::bar_of(window)?;
    let info = info(window)?;
    let edge = (info.ex_style & ws::EX_CLIENT_EDGE != 0) as i32 * 2;
    let top = info.client.top - MENU - edge;
    Some(Rect::new(
        info.client.left,
        top,
        scroll::with_bars(&info).right,
        top + MENU,
    ))
}

pub fn draw(window: u64) {
    paint(window, 0);
}

/// Vuelve a pintar el marco de una ventana visible.
pub fn refresh(window: u64) {
    if info(window).is_some_and(|info| info.visible != 0) {
        send(window, wm::NC_PAINT, 1, 0);
    }
}

/// Órdenes de `WM_SYSCOMMAND`.
pub mod command {
    pub const SIZE: u64 = 0xF000;
    pub const MOVE: u64 = 0xF010;
    pub const MINIMIZE: u64 = 0xF020;
    pub const MAXIMIZE: u64 = 0xF030;
    pub const CLOSE: u64 = 0xF060;
    pub const VERTICAL_SCROLL: u64 = 0xF070;
    pub const HORIZONTAL_SCROLL: u64 = 0xF080;
    pub const MOUSE_MENU: u64 = 0xF090;
    pub const KEY_MENU: u64 = 0xF100;
    pub const RESTORE: u64 = 0xF120;
}

/// Se ha pulsado el ratón en el marco.
pub fn mouse_down(window: u64, zone: i32, at: u64) {
    match zone {
        hit::CAPTION => {
            send(window, wm::SYSTEM_COMMAND, command::MOVE | 2, at);
        }
        hit::LEFT..=hit::BOTTOM_RIGHT => {
            let side = (zone - hit::LEFT + 1) as u64;
            send(window, wm::SYSTEM_COMMAND, command::SIZE | side, at);
        }
        hit::MENU => {
            let order = command::MOUSE_MENU | hit::MENU as u64;
            send(window, wm::SYSTEM_COMMAND, order, at);
        }
        hit::MINIMIZE | hit::MAXIMIZE | hit::CLOSE => press_button(window, zone, at),
        hit::HORIZONTAL_SCROLL => {
            let order = command::HORIZONTAL_SCROLL | zone as u64;
            send(window, wm::SYSTEM_COMMAND, order, at);
        }
        hit::VERTICAL_SCROLL => {
            let order = command::VERTICAL_SCROLL | zone as u64;
            send(window, wm::SYSTEM_COMMAND, order, at);
        }
        _ => {}
    }
}

pub fn double_click(window: u64, zone: i32, at: u64) {
    let Some(info) = info(window) else {
        return;
    };
    match zone {
        hit::CAPTION if info.style & ws::MAXIMIZE_BOX != 0 => {
            let order = match info.style & ws::MAXIMIZED {
                0 => command::MAXIMIZE,
                _ => command::RESTORE,
            };
            send(window, wm::SYSTEM_COMMAND, order, at);
        }
        _ => mouse_down(window, zone, at),
    }
}

/// Temporizador que atiende `drag`, con un número que no usará ningún programa.
pub const DRAG_TIMER: u64 = 0x6D69_6F73;

/// Recoge mensajes mientras se arrastra algo. `action` recibe los del ratón, los del
/// teclado y los de `DRAG_TIMER`, y dice si se sigue.
pub fn drag(window: u64, mut action: impl FnMut(&Message) -> bool) {
    SetCapture(window);
    loop {
        let mut message = Message::default();
        if unsafe { GetMessageW(&mut message, 0, 0, 0) } <= 0 {
            PostQuitMessage(message.wparam as i32);
            break;
        }
        if state().capture != window {
            unsafe { DispatchMessageW(&message) };
            break;
        }
        let is_input = (message::KEY_FIRST..=message::KEY_LAST).contains(&message.message)
            || (message::MOUSE_FIRST..=message::MOUSE_LAST).contains(&message.message);
        let is_timer = (message.message, message.wparam) == (wm::TIMER, DRAG_TIMER);
        if !is_input && !(is_timer && message.window == window) {
            unsafe { DispatchMessageW(&message) };
        } else if !action(&message) {
            break;
        }
    }
    if state().capture == window {
        ReleaseCapture();
    }
}

fn press_button(window: u64, zone: i32, at: u64) {
    let Some(info) = info(window) else {
        return;
    };
    let button = buttons(&info).into_iter().flatten().find(|b| b.0 == zone);
    let Some((_, area, true)) = button else {
        return;
    };
    let area = area.offset(info.frame.left, info.frame.top);
    paint(window, zone);
    let mut over = true;
    let mut released = false;
    drag(window, |message| {
        let now = area.contains(message.x, message.y);
        if now != over {
            over = now;
            paint(window, if over { zone } else { 0 });
        }
        released = message.message == wm::LEFT_UP;
        !released
    });
    paint(window, 0);
    if released && over {
        let order = match zone {
            hit::MINIMIZE => command::MINIMIZE,
            hit::CLOSE => command::CLOSE,
            _ if info.style & ws::MAXIMIZED != 0 => command::RESTORE,
            _ => command::MAXIMIZE,
        };
        send(window, wm::SYSTEM_COMMAND, order, at);
    }
}

/// Mueve la ventana, o el lado `side`, con el ratón o las flechas.
pub fn move_size(window: u64, side: u64, by_mouse: bool) {
    const ESCAPE: u64 = 0x1B;
    const RETURN: u64 = 0x0D;
    const STEP: i32 = 10;
    let Some(before) = info(window) else {
        return;
    };
    let mut original = window::relative_frame(&before);
    let start = state();
    let start = Point {
        x: start.x,
        y: start.y,
    };
    let limits = window::limits(window);
    let mut maximized = before.style & ws::MAXIMIZED != 0;
    if maximized && side != 0 {
        return;
    }
    send(window, wm::ENTER_SIZE_MOVE, 0, 0);
    let mut last = original;
    let mut offset = Point::default();
    drag(window, |message| {
        match message.message {
            wm::MOUSE_MOVE if by_mouse => {
                offset = Point {
                    x: message.x - start.x,
                    y: message.y - start.y,
                };
                if offset == Point::default() {
                    return true;
                }
            }
            wm::LEFT_UP if by_mouse => return false,
            wm::LEFT_DOWN => return false,
            wm::KEY_DOWN | wm::SYSTEM_KEY_DOWN => match message.wparam {
                ESCAPE => {
                    offset = Point::default();
                }
                RETURN => return false,
                0x25 => offset.x -= STEP,
                0x26 => offset.y -= STEP,
                0x27 => offset.x += STEP,
                0x28 => offset.y += STEP,
                _ => return true,
            },
            _ => return true,
        }
        if maximized {
            // Al arrastrarla recupera su tamaño, bajo el puntero.
            maximized = false;
            let normal = with(window, |window| window.normal).unwrap_or(original);
            let (from, width) = (original, normal.width());
            let part = (start.x - from.left) * width / from.width().max(1);
            original = Rect::sized(start.x - part, from.top + THICK, width, normal.height());
            with(window, |window| window.normal = original);
            ShowWindow(window, 9);
        }
        let mut area = original;
        // 1 izquierda, 2 derecha, 3 arriba y 6 abajo; las esquinas las suman.
        let (horizontal, vertical) = match side {
            0 => (0, 0),
            side => ([0, 1, 2][side as usize % 3], side as i32 / 3),
        };
        if side == 0 {
            area = original.offset(offset.x, offset.y);
        }
        let (minimum, maximum) = (limits.minimum, limits.maximum);
        let fit = |size: i32, minimum: i32, maximum: i32| size.min(maximum).max(minimum);
        let width = |change: i32| fit(original.width() + change, minimum.x, maximum.x);
        let height = |change: i32| fit(original.height() + change, minimum.y, maximum.y);
        match horizontal {
            1 => area.left = original.right - width(-offset.x),
            2 => area.right = original.left + width(offset.x),
            _ => {}
        }
        match vertical {
            1 => area.top = original.bottom - height(-offset.y),
            2 => area.bottom = original.top + height(offset.y),
            _ => {}
        }
        let kind = if side == 0 { wm::MOVING } else { wm::SIZING };
        send(window, kind, side, address(&mut area));
        if area != last {
            last = area;
            let flags = swp::NO_ORDER | swp::NO_ACTIVATE;
            let (width, height) = (area.width(), area.height());
            SetWindowPos(window, 0, area.left, area.top, width, height, flags);
            // Que se vea mientras se arrastra.
            crate::paint::UpdateWindow(window);
        }
        !(message.message == wm::KEY_DOWN && message.wparam == ESCAPE)
    });
    send(window, wm::EXIT_SIZE_MOVE, 0, 0);
}

#[unsafe(no_mangle)]
pub extern "system" fn DrawCaption(_: u64, _: u64, _: u64, _: u32) -> Bool {
    FALSE
}
