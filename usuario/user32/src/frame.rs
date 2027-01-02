//! Window frame: borders, title, buttons, and moving and resizing windows with the mouse.

use crate::graphics::{self, draw_text, fill};
use crate::message::{DispatchMessageW, GetMessageW, PostQuitMessage, send};
use crate::native::*;
use crate::notice::{ReleaseCapture, SetCapture};
use crate::paint::{GetWindowDC, ReleaseDC};
use crate::window::{self, SetWindowPos, ShowWindow, swp, with};
use crate::{Bool, FALSE, TRUE, glass, icon, menu, scroll, theme};

/// Border of the windows that can be resized.
pub const THICK: i32 = 8;
/// The part of that border that is not visible.
const HIDDEN: i32 = THICK - 1;
pub const CAPTION: i32 = 23;
pub const MENU: i32 = 20;
/// Size of the corners that change the width and the height at once.
const CORNER: i32 = 16;

pub const fn margin(style: u32) -> i32 {
    if style & ws::THICK_FRAME != 0 {
        HIDDEN
    } else {
        0
    }
}

/// Width of the border, without the sunken inner edge.
pub fn border(style: u32, ex_style: u32) -> i32 {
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

pub const fn has_caption(style: u32) -> bool {
    style & ws::CAPTION == ws::CAPTION
}

/// What the frame adds on the left, top, right and bottom.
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

/// The client area left inside the frame. Answer to `WM_NCCALCSIZE`.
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

/// Title buttons, relative to the corner of the window, and whether they can be used.
pub fn buttons(info: &WindowInfo) -> [Option<(i32, Rect, bool)>; 3] {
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

/// Which part of the window a screen point is over.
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
        // The buttons fit in the top border: it becomes narrower.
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

const CLOSE_PRESSED: u32 = 0x7A_70F1;
const WHITE: u32 = 0xFF_FFFF;

/// What a program has asked for the frame of a window, with `DwmSetWindowAttribute`.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Look {
    /// If it says nothing, like the rest of the program.
    pub is_dark: Option<bool>,
    pub border: Option<u32>,
    pub title: Option<u32>,
    pub text: Option<u32>,
}

/// The colors of a frame.
struct Colors {
    title: u32,
    border: u32,
    text: u32,
    pressed: u32,
}

impl Colors {
    fn of(window: u64, active: bool) -> Self {
        let look = with(window, |window| window.look).unwrap_or_default();
        let is_dark = look.is_dark.unwrap_or(crate::palette().is_dark);
        let mut colors = Self::usual(is_dark, active);
        if active && crate::appearance::has_colored_titles() {
            colors.title = theme::accent();
            colors.border = theme::accent();
        }
        if let Some(title) = look.title {
            colors.title = title;
        }
        if look.title.is_some() || colors.title == theme::accent() {
            let text = theme::text_on(colors.title);
            // What is not in use is seen less.
            let strength = if active { 100 } else { 60 };
            colors.text = theme::mix(text, colors.title, strength);
            colors.pressed = theme::mix(text, colors.title, 20);
        }
        colors.border = look.border.unwrap_or(colors.border);
        colors.text = look.text.unwrap_or(colors.text);
        colors
    }

    const fn usual(is_dark: bool, active: bool) -> Self {
        match (is_dark, active) {
            (false, true) => Self {
                title: WHITE,
                border: 0x70_7070,
                text: 0,
                pressed: 0xCC_CCCC,
            },
            (false, false) => Self {
                title: WHITE,
                border: 0xBB_BBBB,
                text: 0x99_9999,
                pressed: 0xCC_CCCC,
            },
            (true, true) => Self {
                title: 0x20_2020,
                border: 0x5A_5A5A,
                text: WHITE,
                pressed: 0x4A_4A4A,
            },
            (true, false) => Self {
                title: 0x2B_2B2B,
                border: 0x40_4040,
                text: 0x90_9090,
                pressed: 0x4A_4A4A,
            },
        }
    }
}

/// The attributes of `DwmSetWindowAttribute` that are about the frame. For `dwmapi`, which has
/// checked everything else.
#[unsafe(no_mangle)]
pub extern "system" fn MiosSetFrameLook(window: u64, attribute: u32, value: u32) -> Bool {
    /// The first Windows 10 that had it gave it another number.
    const OLD_DARK: u32 = 19;
    const DARK: u32 = 20;
    const BORDER: u32 = 34;
    const TITLE: u32 = 35;
    const TEXT: u32 = 36;
    /// `DWMWA_COLOR_DEFAULT`.
    const USUAL: u32 = u32::MAX;
    let color = (value != USUAL).then_some(value & 0xFF_FFFF);
    let changed = with(window, |window| {
        let look = &mut window.look;
        let old = *look;
        match attribute {
            OLD_DARK | DARK => look.is_dark = Some(value != 0),
            BORDER => look.border = color,
            TITLE => look.title = color,
            TEXT => look.text = color,
            _ => {}
        }
        *look != old
    });
    if changed == Some(true) {
        refresh(window);
        // Its program may not let the frame be painted.
        glass::update(window, 0);
    }
    changed.is_some() as Bool
}

fn draw_button(
    context: u64,
    button: (i32, Rect, bool),
    info: &WindowInfo,
    colors: &Colors,
    back: u32,
) {
    let (zone, area, enabled) = button;
    let color = match enabled {
        true => colors.text,
        false => theme::mix(colors.text, back, 40),
    };
    let maximized = info.style & ws::MAXIMIZED != 0;
    draw_symbol(context, zone, &area, maximized, color);
}

/// The drawing of a title button, without the background.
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

/// A title button on its own, for `DrawFrameControl`.
pub fn draw_loose_button(context: u64, area: &Rect, state: u32) {
    const KIND: u32 = 0xF;
    const INACTIVE: u32 = 0x100;
    const PRESSED: u32 = 0x200;
    const HOT: u32 = 0x1000;
    const HOT_CLOSE: u32 = 0x23_11E8;
    let (zone, maximized) = match state & KIND {
        0 => (hit::CLOSE, false),
        1 => (hit::MINIMIZE, false),
        2 => (hit::MAXIMIZE, false),
        3 => (hit::MAXIMIZE, true),
        // The help one.
        _ => (hit::CAPTION, false),
    };
    let is_close = zone == hit::CLOSE;
    let usual = |active| Colors::usual(crate::palette().is_dark, active);
    let text = usual(true).text;
    let (back, ink) = match () {
        _ if state & PRESSED != 0 && is_close => (CLOSE_PRESSED, WHITE),
        _ if state & PRESSED != 0 => (usual(true).pressed, text),
        _ if state & HOT != 0 && is_close => (HOT_CLOSE, WHITE),
        _ if state & HOT != 0 => (theme::line(), text),
        _ if state & INACTIVE != 0 => (theme::face(), usual(false).text),
        _ => (theme::face(), text),
    };
    fill(context, area, back);
    if zone != hit::CAPTION {
        draw_symbol(context, zone, area, maximized, ink);
        return;
    }
    // SAFETY: the context belongs to the program, and it is left as it was.
    unsafe {
        let old = SetTextColor(context, ink);
        let mode = SetBkMode(context, 1);
        const CENTERED: u32 = 0x25;
        draw_text(context, &[b'?' as u16], area, CENTERED);
        SetBkMode(context, mode);
        SetTextColor(context, old);
    }
}

/// Paints the frame. `pressed` is the button being pressed.
fn paint(window: u64, pressed: i32) {
    let Some(info) = info(window) else {
        return;
    };
    if info.style & style::MINIMIZED != 0 {
        return;
    }
    glass::update(window, pressed);
    if info.client == info.frame {
        return;
    }
    let active = with(window, |window| window.active).unwrap_or(false);
    if with(window, |window| window.flat) == Some(true) {
        paint_flat(window, &info);
        return;
    }
    let context = GetWindowDC(window);
    // The client area belongs to the program, even if it takes over the title part.
    let own = info.client.offset(-info.frame.left, -info.frame.top);
    // SAFETY: it only changes the clipping.
    unsafe { ExcludeClipRect(context, own.left, own.top, own.right, own.bottom) };
    let whole = Rect::sized(0, 0, info.frame.width(), info.frame.height());
    // With the scroll bars, which go inside the border.
    let client = scroll::with_bars(&info).offset(-info.frame.left, -info.frame.top);
    let border = border(info.style, info.ex_style);
    let bar = menu::bar_of(window);
    let is_child = info.parent != 0;
    // Those inside of others have the border as if they were in use, but not the title.
    let colors = Colors::of(window, active);
    // The frame, around the client area.
    let title = has_caption(info.style);
    let back = match title || info.style & ws::THICK_FRAME != 0 {
        true => colors.title,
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
            true => Colors::of(window, true).border,
            false => colors.border,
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
        graphics::frame(context, &edge, theme::menu_border());
        let inner = Rect::new(edge.left + 1, edge.top + 1, edge.right - 1, edge.bottom - 1);
        graphics::frame(context, &inner, theme::inner_edge());
    }
    // With `WM_NCCALCSIZE`, a program can remove the bar and draw there.
    if title && client.top > 0 {
        draw_title(context, window, &info, &colors, pressed);
    }
    if let Some(bar) = bar {
        let top = client.top - MENU - (info.ex_style & ws::EX_CLIENT_EDGE != 0) as i32 * 2;
        let area = Rect::new(client.left, top, client.right, top + MENU);
        menu::draw_bar(context, bar, &area, None);
    }
    scroll::draw_in_frame(window, &info, context);
    ReleaseDC(window, context);
}

/// The icon, the text and the buttons of the title.
fn draw_title(context: u64, window: u64, info: &WindowInfo, colors: &Colors, pressed: i32) {
    let border = border(info.style, info.ex_style);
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
    let buttons = buttons(info);
    let used = buttons.iter().flatten().map(|(_, area, _)| area.left).min();
    let right = used.unwrap_or(info.frame.width() - border);
    let area = Rect::new(left, top, right, bottom);
    let text = window::kernel_text(window, false).unwrap_or_default();
    unsafe {
        let font = SelectObject(context, GetStockObject(DEFAULT_GUI_FONT));
        SetBkMode(context, 1);
        SetTextColor(context, colors.text);
        const ONE_LINE: u32 = 0x4 | 0x20 | 0x800 | 0x8000;
        draw_text(context, &text, &area, ONE_LINE);
        SelectObject(context, font);
    }
    for button in buttons.into_iter().flatten() {
        let color = match button.0 {
            _ if button.0 != pressed => colors.title,
            hit::CLOSE => CLOSE_PRESSED,
            _ => colors.pressed,
        };
        if button.0 == pressed {
            fill(context, &button.1, color);
        }
        draw_button(context, button, info, colors, color);
    }
}

fn colors_of(window: u64) -> Colors {
    Colors::of(
        window,
        with(window, |window| window.active).unwrap_or(false),
    )
}

pub fn title_color(window: u64) -> u32 {
    colors_of(window).title
}

/// The top of the frame, for the windows whose program draws on top of it.
pub fn paint_strip(context: u64, window: u64, info: &WindowInfo, pressed: i32) {
    let colors = colors_of(window);
    let bottom = border(info.style, info.ex_style) + CAPTION;
    fill(
        context,
        &Rect::new(0, 0, info.frame.width(), bottom),
        colors.title,
    );
    draw_title(context, window, info, &colors, pressed);
}

/// The one of text boxes and lists: a line that tells whether it has the keyboard, whether the
/// mouse is over it and whether it can be used.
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
        let line = theme::border_of(!disabled, focused, hot);
        graphics::frame(context, &whole, line);
    }
    scroll::draw_in_frame(window, info, context);
    ReleaseDC(window, context);
}

/// The mouse passes over an area of the window.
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

/// The mouse has left the window. Returns whether the program wanted to know.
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

/// Where the menu bar is on the screen.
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

/// Repaints the frame of a visible window.
pub fn refresh(window: u64) {
    if info(window).is_some_and(|info| info.visible != 0) {
        send(window, wm::NC_PAINT, 1, 0);
    }
}

/// `WM_SYSCOMMAND` commands.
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

/// The mouse has been pressed on the frame.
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

/// Timer that serves `drag`, with a number that no program will use.
pub const DRAG_TIMER: u64 = 0x6D69_6F73;

/// Retrieves messages while something is being dragged. `action` receives those of the mouse, those
/// of the keyboard and those of `DRAG_TIMER`, and says whether to go on.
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

/// Moves the window, or its side `side`, with the mouse or the arrow keys.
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
            // When dragged it recovers its size, under the pointer.
            maximized = false;
            let normal = with(window, |window| window.normal).unwrap_or(original);
            let (from, width) = (original, normal.width());
            let part = (start.x - from.left) * width / from.width().max(1);
            original = Rect::sized(start.x - part, from.top + THICK, width, normal.height());
            with(window, |window| window.normal = original);
            ShowWindow(window, 9);
        }
        let mut area = original;
        // 1 left, 2 right, 3 top and 6 bottom; the corners add them up.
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
            // So that it is seen while dragging.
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
