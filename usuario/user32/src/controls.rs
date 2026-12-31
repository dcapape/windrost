//! Buttons, static texts and what the controls share.

use crate::class::{self, ClassEx};
use crate::default::DefWindowProcW;
use crate::graphics::{self, draw_text, half_mark, mark, measure, push_button};
use crate::icon;
use crate::message::send;
use crate::native::*;
use crate::notice::{ReleaseCapture, SetCapture, SetFocus};
use crate::owner::{self, Drawn};
use crate::paint::{BeginPaint, EndPaint, GetDC, ReleaseDC, invalidate};
use crate::window::{self, GetClientRect, with};
use crate::{Procedure, combo, dialog, edit, listbox, narrow, scroll};
use alloc::vec::Vec;

/// Button messages.
pub const GET_CHECK: u32 = 0xF0;
pub const SET_CHECK: u32 = 0xF1;
pub const SET_STYLE: u32 = 0xF4;
pub const CLICK: u32 = 0xF5;

/// The classes that always exist.
pub fn register() {
    let module: Vec<u16> = "user32.dll\0".encode_utf16().collect();
    // SAFETY: `inicio_user32` runs with the module already loaded.
    let instance = unsafe { GetModuleHandleW(module.as_ptr()) };
    let add_with = |name: &str, procedure: Procedure, style: u32, extra: i32, shape: u32| {
        narrow::add_ours(procedure as usize as u64);
        let class = ClassEx {
            size: size_of::<ClassEx>() as u32,
            style,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: extra,
            instance,
            icon: 0,
            cursor: icon::cursor(shape),
            background: 0,
            menu: 0,
            name: 0,
            small_icon: 0,
        };
        class::add(&class, name.encode_utf16().collect(), false);
    };
    let add = |name: &str, procedure: Procedure, style: u32, extra: i32| {
        add_with(name, procedure, style, extra, cursor::ARROW);
    };
    const REDRAW: u32 = class::style::HORIZONTAL_REDRAW | class::style::VERTICAL_REDRAW;
    /// The two numbers that buttons store.
    const OWN: i32 = 16;
    const DOUBLE: u32 = class::style::DOUBLE_CLICKS;
    add("Button", button, REDRAW | class::style::GLOBAL, OWN);
    add("Static", label, REDRAW | class::style::GLOBAL, OWN);
    let style = class::style::DOUBLE_CLICKS | class::style::GLOBAL;
    add("#32770", dialog::procedure, style, dialog::EXTRA);
    add(
        "ScrollBar",
        scroll::procedure,
        REDRAW | DOUBLE | class::style::GLOBAL,
        OWN,
    );
    let style = DOUBLE | class::style::GLOBAL;
    add("ListBox", listbox::procedure, style, 0);
    add("ComboLBox", listbox::procedure, style, 0);
    add("ComboBox", combo::procedure, style, 0);
    add_with("Edit", edit::procedure, style, 0, cursor::TEXT);
    let client = crate::mdi::procedure;
    narrow::add_ours(client as Procedure as usize as u64);
    let class = ClassEx {
        size: size_of::<ClassEx>() as u32,
        style: class::style::GLOBAL,
        procedure: Some(client),
        class_extra: 0,
        window_extra: OWN,
        instance,
        icon: 0,
        cursor: icon::cursor(cursor::ARROW),
        background: 12 + 1, // COLOR_APPWORKSPACE
        menu: 0,
        name: 0,
        small_icon: 0,
    };
    class::add(&class, crate::mdi::CLASS.encode_utf16().collect(), false);
    crate::menu::register(instance);
}

/// State of a control: two numbers in what the class reserves for it.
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

/// The one that receives the notifications of a control: its parent, or its owner.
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

/// Screen point of a mouse message.
pub fn to_screen(window: u64, lparam: u64) -> Point {
    let mut at = Point {
        x: low(lparam),
        y: high(lparam),
    };
    unsafe { window::ClientToScreen(window, &mut at) };
    at
}

/// Lines requested by the wheel, upwards if they are positive.
pub fn wheel_lines(wparam: u64) -> i32 {
    const NOTCH: i32 = 120;
    high(wparam) * crate::mouse::lines() / NOTCH
}

/// Asks its parent which colors to draw with.
pub fn back_brush(window: u64, context: u64, message: u32) -> u64 {
    let parent = notified(window);
    let brush = send(parent, message, context, window);
    if brush == 0 {
        graphics::control_color(message, context)
    } else {
        brush
    }
}

/// Like `back_brush`, but nothing if the program has not chosen the color.
pub fn control_brush(window: u64, context: u64, message: u32) -> Option<u64> {
    let brush = send(notified(window), message, context, window);
    let usual = graphics::control_color(message, 0);
    (brush != 0 && brush != usual).then_some(brush)
}

/// Font of a control, or the normal one if it has not been given any.
pub fn font_of(window: u64) -> u64 {
    match with(window, |window| window.font).unwrap_or(0) {
        0 => unsafe { GetStockObject(DEFAULT_GUI_FONT) },
        font => font,
    }
}

/// Draws a control with its font, inside `WM_PAINT`. If the message carries a context, it is drawn
/// in it.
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

/// Measures texts with the font of a control.
pub fn measuring<T>(window: u64, action: impl FnOnce(u64) -> T) -> T {
    let context = GetDC(0);
    let result = unsafe {
        let old = SelectObject(context, font_of(window));
        let result = action(context);
        SelectObject(context, old);
        result
    };
    ReleaseDC(0, context);
    result
}

/// What the controls have in common.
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
    pub const OWNER_DRAWN: u32 = 11;
}

const CHECKED: usize = 0;
const PRESSED: usize = 1;
/// Whether it has the shield of what asks for the rights of an administrator.
const SHIELD: usize = 2;

/// Notifies the window that contains a control.
pub fn notify(window: u64, code: u64) {
    let id = with(window, |window| window.id).unwrap_or(0) & 0xFFFF;
    send(notified(window), wm::COMMAND, code << 16 | id, window);
}

/// Checks or unchecks. The Tab key goes to the radio button that is checked.
fn check(window: u64, checked: u32) {
    use button_kind::*;
    let Some(info) = info(window) else {
        return;
    };
    let checked = match info.style & 0xF {
        0 | DEFAULT | GROUP => return,
        THREE_STATES | AUTO_THREE_STATES => checked.min(2),
        _ => (checked != 0) as u32,
    };
    if matches!(info.style & 0xF, RADIO | AUTO_RADIO) {
        let style = match checked {
            0 => info.style & !ws::TAB_STOP,
            _ => info.style | ws::TAB_STOP,
        };
        window::set_styles(window, style, info.ex_style);
    }
    set(window, CHECKED, checked);
    invalidate(window, None, true);
}

fn click(window: u64) {
    use button_kind::*;
    let style = info(window).map_or(0, |info| info.style);
    let checked = get(window, CHECKED);
    match style & 0xF {
        AUTO_CHECK => set(window, CHECKED, (checked == 0) as u32),
        AUTO_THREE_STATES => set(window, CHECKED, (checked + 1) % 3),
        AUTO_RADIO => {
            // The others in its group are unchecked.
            for (other, info) in dialog::group(window) {
                if other != window && info.style & 0xF == AUTO_RADIO && is_button(other) {
                    send(other, SET_CHECK, 0, 0);
                }
            }
            send(window, SET_CHECK, 1, 0);
        }
        _ => {}
    }
    invalidate(window, None, true);
    const CLICKED: u64 = 0;
    notify(window, CLICKED);
}

pub fn is_button(window: u64) -> bool {
    let name = with(window, |window| window.class.name.clone());
    name.is_some_and(|name| {
        crate::text::lower(&name)
            .iter()
            .copied()
            .eq("button".encode_utf16())
    })
}

/// Color that is not seen in the controls that let what is behind them show through.
const SEE_THROUGH: u32 = 0xFE_01FE;

fn set_see_through(window: u64, see_through: bool) {
    // The color is the same forwards and backwards.
    let layer = if see_through { operation::LAYER_KEY } else { 0 };
    let asked = [255, SEE_THROUGH as u64, layer as u64, 0];
    let _ = request(operation::SET_LAYER, window, asked);
}

/// A group box lets what it has inside show through, which usually comes after it.
fn set_group(window: u64) {
    let is_group = info(window).is_some_and(|info| info.style & 0xF == button_kind::GROUP);
    set_see_through(window, is_group);
}

/// What is covered, inside a control, by the siblings that are behind it and fit entirely in it. In
/// Windows they are visible because they are painted later, unless they have `WS_CLIPSIBLINGS`:
/// some programs use an empty text this way as the frame of another control.
fn covered(window: u64) -> Vec<Rect> {
    const NEXT: u32 = 2;
    let Some(own) = info(window) else {
        return Vec::new();
    };
    let next = |&other: &u64| Some(window::GetWindow(other, NEXT));
    let behind = core::iter::successors(next(&window), next).take_while(|&other| other != 0);
    behind
        .filter_map(info)
        .filter(|other| other.visible != 0 && other.style & ws::CLIP_SIBLINGS == 0)
        .map(|other| other.frame)
        .filter(|area| !area.is_empty() && area.intersect(&own.frame) == *area)
        .map(|area| area.offset(-own.client.left, -own.client.top))
        .collect()
}

/// Asks the window that contains a button whether it draws it, with `NM_CUSTOMDRAW`, as the buttons
/// of the current common controls do. What it changes in the context does not stay.
fn is_drawn_by_parent(
    window: u64,
    context: u64,
    area: &Rect,
    enabled: bool,
    focused: bool,
) -> bool {
    /// `NMHDR`. It goes apart because it ends with a gap.
    #[repr(C)]
    struct Header {
        window: u64,
        id: u64,
        code: i32,
    }
    /// `NMCUSTOMDRAW`.
    #[repr(C)]
    struct Custom {
        header: Header,
        stage: u32,
        context: u64,
        area: Rect,
        item: u64,
        state: u32,
        data: u64,
    }
    const _: () = assert!(size_of::<Custom>() == 80);
    const NOTIFY: u32 = 0x4E;
    const CUSTOM_DRAW: i32 = -12;
    const BEFORE: u32 = 1;
    const SKIP: u64 = 4;
    let states = [
        (get(window, PRESSED) != 0, 0x1),
        (!enabled, 0x4),
        (focused, 0x10),
    ];
    let states = states.iter().filter(|(is_so, _)| *is_so);
    let id = with(window, |window| window.id).unwrap_or(0) & 0xFFFF;
    let mut custom = Custom {
        header: Header {
            window,
            id,
            code: CUSTOM_DRAW,
        },
        stage: BEFORE,
        context,
        area: *area,
        item: 0,
        state: states.fold(0, |all, (_, bit)| all | bit),
        data: 0,
    };
    unsafe {
        let saved = SaveDC(context);
        let pointer = address(&mut custom);
        let answer = send(notified(window), NOTIFY, id, pointer);
        RestoreDC(context, saved);
        answer & SKIP != 0
    }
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
            0 | DEFAULT | OWNER_DRAWN => wm::CONTROL_COLOR_BUTTON,
            _ => wm::CONTROL_COLOR_STATIC,
        },
    );
    if style & 0xF == OWNER_DRAWN {
        let states = [
            (get(window, PRESSED) != 0, owner::state::SELECTED),
            (!enabled, owner::state::DISABLED),
            (focused, owner::state::FOCUS),
        ];
        let states = states.iter().filter(|(is_so, _)| *is_so);
        let drawn = Drawn {
            kind: owner::BUTTON,
            parent: notified(window),
            id: with(window, |window| window.id).unwrap_or(0) as u32,
            window,
        };
        drawn.draw(
            context,
            0,
            0,
            area,
            states.fold(0, |all, (_, bit)| all | bit),
        );
        return;
    }
    if style & 0xF == GROUP {
        graphics::fill(context, area, SEE_THROUGH);
    } else {
        unsafe { graphics::FillRect(context, area, brush) };
        if is_drawn_by_parent(window, context, area, enabled, focused) {
            return;
        }
    }
    if !enabled {
        unsafe { SetTextColor(context, graphics::GetSysColor(graphics::GRAY_TEXT)) };
    }
    const ONE_LINE: u32 = 0x24;
    const CENTER: u32 = 1;
    /// `BS_MULTILINE`.
    const MULTIPLE_LINES: u32 = 0x2000;
    match style & 0xF {
        CHECK | AUTO_CHECK | RADIO | THREE_STATES | AUTO_THREE_STATES | AUTO_RADIO => {
            const SIZE: i32 = 13;
            let top = area.top + (area.height() - SIZE) / 2;
            let round = matches!(style & 0xF, RADIO | AUTO_RADIO);
            let place = Rect::sized(area.left, top, SIZE, SIZE);
            const HALF: u32 = 2;
            match get(window, CHECKED) {
                HALF => half_mark(context, &place),
                checked => mark(context, &place, round, checked != 0),
            }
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
            graphics::frame(context, &line, graphics::theme::group());
            if !text.is_empty() {
                let label = Rect::sized(area.left + 9, area.top, size.x + 4, size.y);
                unsafe { graphics::FillRect(context, &label, brush) };
                draw_text(context, &text, &label, ONE_LINE | CENTER);
            }
        }
        kind => {
            let pressed = get(window, PRESSED) != 0;
            push_button(context, area, pressed, focused || kind == DEFAULT);
            if style & MULTIPLE_LINES != 0 {
                const WRAP: u32 = 0x10;
                const MEASURE: u32 = 0x400;
                let mut label = Rect::new(area.left + 4, area.top, area.right - 4, area.bottom);
                let height = draw_text(context, &text, &label, WRAP | MEASURE).y;
                label.top += ((area.height() - height) / 2).max(0);
                draw_text(context, &text, &label, WRAP | CENTER);
            } else if get(window, SHIELD) != 0 {
                const SIZE: i32 = 16;
                const GAP: i32 = 4;
                const NAME: u64 = 32518;
                let width = measure(context, &graphics::without_prefix(&text).0).x;
                let left = area.left + (area.width() - width - SIZE - GAP) / 2;
                let left = left.max(area.left + GAP);
                let top = area.top + (area.height() - SIZE) / 2;
                // SAFETY: the shield is one of the icons of the system.
                unsafe {
                    let shield = icon::LoadIconW(0, NAME);
                    icon::DrawIconEx(context, left, top, shield, SIZE, SIZE, 0, 0, 3);
                }
                let label = Rect::new(left + SIZE + GAP, area.top, area.right, area.bottom);
                draw_text(context, &text, &label, ONE_LINE);
            } else {
                draw_text(context, &text, area, ONE_LINE | CENTER);
            }
            if focused {
                let inner = Rect::new(area.left + 3, area.top + 3, area.right - 3, area.bottom - 3);
                unsafe { graphics::DrawFocusRect(context, &inner) };
            }
        }
    }
}

unsafe extern "system" fn button(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const GET_STATE: u32 = 0xF2;
    const SET_STATE: u32 = 0xF3;
    /// `BCM_SETSHIELD`.
    const SET_SHIELD: u32 = 0x160C;
    let press = |pressed: bool| {
        set(window, PRESSED, pressed as u32);
        invalidate(window, None, true);
    };
    match message {
        wm::CREATE => {
            if info(window).is_some_and(|info| info.style & 0xF == button_kind::GROUP) {
                set_group(window);
            }
            0
        }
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
            press(true);
            SetFocus(window);
            SetCapture(window);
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
        wm::KEY_DOWN if wparam == key::SPACE => {
            press(true);
            0
        }
        wm::KEY_UP if wparam == key::SPACE => {
            if get(window, PRESSED) != 0 {
                press(false);
                click(window);
            }
            0
        }
        wm::SET_FOCUS => {
            invalidate(window, None, true);
            // With the keyboard, reaching a radio button means selecting it.
            let kind = info(window).map_or(0, |info| info.style & 0xF);
            let is_radio = matches!(kind, button_kind::RADIO | button_kind::AUTO_RADIO);
            if is_radio && get(window, PRESSED) == 0 && get(window, CHECKED) == 0 {
                click(window);
            }
            0
        }
        wm::KILL_FOCUS => {
            press(false);
            0
        }
        wm::GET_DIALOG_CODE => {
            let kind = info(window).map_or(0, |info| info.style & 0xF);
            match kind {
                0 => 0x2020, // DLGC_BUTTON | DLGC_UNDEFPUSHBUTTON
                button_kind::DEFAULT => 0x2010,
                button_kind::RADIO | button_kind::AUTO_RADIO => 0x2040,
                button_kind::GROUP => 0x100, // DLGC_STATIC
                _ => 0x2000,
            }
        }
        GET_CHECK => get(window, CHECKED) as u64,
        SET_CHECK => {
            check(window, wparam as u32);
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
        SET_SHIELD => {
            set(window, SHIELD, (lparam != 0) as u32);
            invalidate(window, None, true);
            1
        }
        SET_STYLE => {
            if let Some(info) = info(window) {
                let style = info.style & !0xFFFF | wparam as u32 & 0xFFFF;
                window::SetWindowLongW(window, -16, style as i32);
                set_group(window);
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
    /// Whether it lets something behind it show through.
    const SEES_THROUGH: usize = 0;
    let icon = || with(window, |window| window.user_data).unwrap_or(0);
    match message {
        wm::PAINT => {
            let style = info(window).map_or(0, |info| info.style);
            let covered = covered(window);
            let sees_through = !covered.is_empty();
            if sees_through != (get(window, SEES_THROUGH) != 0) {
                set(window, SEES_THROUGH, sees_through as u32);
                set_see_through(window, sees_through);
            }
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
                for hole in &covered {
                    graphics::fill(context, hole, SEE_THROUGH);
                }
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
