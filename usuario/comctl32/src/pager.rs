//! Pager (`SysPager`): shows a window that does not fit whole, with an arrow at each end to scroll.
//!
//! The arrows go in the frame, so the inside is only what is visible of the other window.

use crate::base::{
    Control, Header, client, contains, dispatch, from_screen, is_enabled, is_pressed, notify_with,
    parent_of, redraw, send, shared, state, style_of,
};
use crate::draw::{Direction, chevron, fill, theme};
use crate::native::*;

mod pgm {
    pub const SET_CHILD: u32 = 0x1401;
    pub const RECALCULATE: u32 = 0x1402;
    pub const FORWARD_MOUSE: u32 = 0x1403;
    pub const SET_COLOR: u32 = 0x1404;
    pub const GET_COLOR: u32 = 0x1405;
    pub const SET_BORDER: u32 = 0x1406;
    pub const GET_BORDER: u32 = 0x1407;
    pub const SET_POSITION: u32 = 0x1408;
    pub const GET_POSITION: u32 = 0x1409;
    pub const SET_BUTTON: u32 = 0x140A;
    pub const GET_BUTTON: u32 = 0x140B;
    pub const GET_STATE: u32 = 0x140C;
    pub const SET_SCROLL: u32 = 0x140D;
}

mod style {
    pub const HORIZONTAL: u32 = 1;
    pub const AUTO_SCROLL: u32 = 2;
}

/// The state of an arrow.
mod button {
    pub const INVISIBLE: u32 = 0;
    pub const NORMAL: u32 = 1;
    pub const GRAYED: u32 = 2;
    pub const PRESSED: u32 = 4;
    pub const HOT: u32 = 8;
}

/// The smallest size an arrow allows.
const SMALLEST: i32 = 12;
const REPEAT: u64 = 1;
const HOVER: u64 = 2;

struct Pager {
    child: u64,
    position: i32,
    /// The length of the window inside.
    length: i32,
    button: i32,
    border: i32,
    color: u32,
    /// Lines at a time, characters per line and how often.
    scroll: [u32; 3],
    forwards_mouse: bool,
    /// `false`, the one at the start; `true`, the one at the end.
    pressed: Option<bool>,
    hot: Option<bool>,
    /// The arrows that are visible.
    shown: [bool; 2],
}

/// `NMPGSCROLL`, which leaves no padding.
#[repr(C, packed)]
struct Scrolled {
    header: Header,
    keys: u16,
    area: Rect,
    direction: i32,
    x: i32,
    y: i32,
    amount: i32,
}

/// `NMPGCALCSIZE`.
#[repr(C)]
struct Measured {
    header: Header,
    which: u32,
    width: i32,
    height: i32,
}

/// `NMPGHOTITEM`.
#[repr(C)]
struct Hot {
    header: Header,
    old: i32,
    new: i32,
    flags: u32,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Pager>(window, message, w, l) }
}

fn is_horizontal(window: u64) -> bool {
    style_of(window) & style::HORIZONTAL != 0
}

/// The size of the window, with the frame.
fn whole(window: u64) -> Rect {
    let mut area = Rect::default();
    // SAFETY: the pointer is valid.
    unsafe { GetWindowRect(window, &mut area) };
    Rect::sized(0, 0, area.width(), area.height())
}

fn along(area: &Rect, is_horizontal: bool) -> i32 {
    match is_horizontal {
        true => area.width(),
        false => area.height(),
    }
}

/// Where an arrow goes, in the whole window.
fn place_of(pager: &Pager, window: u64, is_last: bool) -> Rect {
    let area = whole(window);
    match (is_horizontal(window), is_last) {
        (true, false) => Rect::new(0, 0, pager.button, area.bottom),
        (true, true) => Rect::new(area.right - pager.button, 0, area.right, area.bottom),
        (false, false) => Rect::new(0, 0, area.right, pager.button),
        (false, true) => Rect::new(0, area.bottom - pager.button, area.right, area.bottom),
    }
}

/// The arrow at a point on the screen.
fn button_at(window: u64, x: i32, y: i32) -> Option<bool> {
    let pager = state::<Pager>(window)?;
    let mut area = Rect::default();
    // SAFETY: the pointer is valid.
    unsafe { GetWindowRect(window, &mut area) };
    let (x, y) = (x - area.left, y - area.top);
    [false, true].into_iter().find(|&is_last| {
        pager.shown[is_last as usize] && contains(&place_of(pager, window, is_last), x, y)
    })
}

/// Asks the program for the size of what is inside.
fn measure(window: u64) {
    const CALCULATE: i32 = -902;
    let Some(child) = state::<Pager>(window).map(|pager| pager.child) else {
        return;
    };
    if child == 0 {
        return;
    }
    let mut area = whole(child);
    if area.is_empty() {
        area = client(window);
    }
    let is_horizontal = is_horizontal(window);
    let mut measured = Measured {
        header: Header::default(),
        which: if is_horizontal { 1 } else { 2 },
        width: area.width(),
        height: area.height(),
    };
    notify_with(window, CALCULATE, &mut measured);
    if let Some(pager) = state::<Pager>(window) {
        pager.length = match is_horizontal {
            true => measured.width,
            false => measured.height,
        };
    }
}

/// Places what is inside and puts the arrows that are needed.
fn arrange(window: u64) {
    /// Asks again how much the frame takes up.
    const FRAME: u32 = 0x20;
    let is_horizontal = is_horizontal(window);
    let Some(pager) = state::<Pager>(window) else {
        return;
    };
    let size = along(&whole(window), is_horizontal);
    let room = size - 2 * pager.border;
    let last = (pager.length - room).max(0);
    pager.position = pager.position.clamp(0, last);
    let shown = [pager.position > 0, pager.position < last];
    let is_changed = core::mem::replace(&mut pager.shown, shown) != shown;
    if is_changed {
        const FLAGS: u32 = FRAME | swp::NO_MOVE | swp::NO_SIZE | swp::NO_ORDER | swp::NO_ACTIVATE;
        // SAFETY: no lleva punteros.
        unsafe { SetWindowPos(window, 0, 0, 0, 0, 0, FLAGS) };
    }
    let Some(pager) = state::<Pager>(window) else {
        return;
    };
    if pager.child != 0 {
        // The arrow at the start covers its own part: what is inside does not move when it appears.
        let start = pager.border - pager.position - if shown[0] { pager.button } else { 0 };
        let area = client(window);
        let place = match is_horizontal {
            true => Rect::sized(
                start,
                pager.border,
                pager.length,
                area.height() - 2 * pager.border,
            ),
            false => Rect::sized(
                pager.border,
                start,
                area.width() - 2 * pager.border,
                pager.length,
            ),
        };
        crate::base::place(pager.child, &place);
    }
    draw_buttons(window);
}

/// Advances as much as the program says.
fn scroll(window: u64, is_last: bool) {
    const SCROLL: i32 = -901;
    let is_horizontal = is_horizontal(window);
    let area = client(window);
    let Some(pager) = state::<Pager>(window) else {
        return;
    };
    let keys = (is_pressed(key::SHIFT) as u16)
        | (is_pressed(key::CONTROL) as u16) << 1
        | (is_pressed(0x12) as u16) << 2;
    let position = pager.position;
    let mut scrolled = Scrolled {
        header: Header::default(),
        keys,
        area,
        direction: match (is_horizontal, is_last) {
            (false, false) => 1,
            (false, true) => 2,
            (true, false) => 4,
            (true, true) => 8,
        },
        x: if is_horizontal { position } else { 0 },
        y: if is_horizontal { 0 } else { position },
        amount: along(&area, is_horizontal).max(1),
    };
    notify_with(window, SCROLL, &mut scrolled);
    let amount = scrolled.amount;
    if let Some(pager) = state::<Pager>(window) {
        pager.position = match is_last {
            true => position.saturating_add(amount),
            false => position.saturating_sub(amount),
        };
        arrange(window);
        redraw(window);
    }
}

fn set_hot(window: u64, hot: Option<bool>) {
    const HOT_CHANGED: i32 = -903;
    const ENTERING: u32 = 0x10;
    const LEAVING: u32 = 0x20;
    let Some(pager) = state::<Pager>(window) else {
        return;
    };
    let old = core::mem::replace(&mut pager.hot, hot);
    if old == hot {
        return;
    }
    let number = |button: Option<bool>| button.map_or(-1, |is_last| is_last as i32);
    let mut change = Hot {
        header: Header::default(),
        old: number(old),
        new: number(hot),
        flags: match (old, hot) {
            (None, _) => ENTERING,
            (_, None) => LEAVING,
            _ => 0,
        },
    };
    notify_with(window, HOT_CHANGED, &mut change);
    draw_buttons(window);
}

fn draw_buttons(window: u64) {
    let Some(pager) = state::<Pager>(window) else {
        return;
    };
    if pager.shown == [false; 2] {
        return;
    }
    // SAFETY: the context is given back here.
    let context = unsafe { GetWindowDC(window) };
    for is_last in [false, true] {
        if !pager.shown[is_last as usize] {
            continue;
        }
        let area = place_of(pager, window, is_last);
        let back = match (pager.pressed == Some(is_last), pager.hot == Some(is_last)) {
            (true, _) => theme::pressed(),
            (_, true) => theme::hot(),
            _ => pager.color,
        };
        fill(context, &area, back);
        let direction = match (is_horizontal(window), is_last) {
            (true, false) => Direction::Left,
            (true, true) => Direction::Right,
            (false, false) => Direction::Up,
            (false, true) => Direction::Down,
        };
        let color = match is_enabled(window) {
            true => theme::arrow(),
            false => theme::text_faint(),
        };
        chevron(context, &area, direction, 3, color);
    }
    // SAFETY: it is the one above.
    unsafe { ReleaseDC(window, context) };
}

fn release(window: u64) {
    if let Some(pager) = state::<Pager>(window)
        && pager.pressed.take().is_some()
    {
        // SAFETY: no llevan punteros.
        unsafe {
            KillTimer(window, REPEAT);
            ReleaseCapture();
        }
        draw_buttons(window);
    }
}

impl Control for Pager {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            child: 0,
            position: 0,
            length: 0,
            button: SMALLEST,
            border: 0,
            color: theme::face(),
            scroll: [0; 3],
            forwards_mouse: false,
            pressed: None,
            hot: None,
            shown: [false; 2],
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        const NC_PAINT: u32 = 0x85;
        const NC_MOUSE_MOVE: u32 = 0xA0;
        const NC_LEFT_DOUBLE: u32 = 0xA3;
        /// `HTOBJECT`: neither what is inside nor a border.
        const OBJECT: u64 = 19;
        const TRANSPARENT: u64 = -1i64 as u64;
        let Some(pager) = state::<Self>(window) else {
            return 0;
        };
        match message {
            pgm::SET_CHILD => {
                pager.child = l;
                pager.position = 0;
                // SAFETY: it is the window given by the program.
                unsafe {
                    if l != 0 && GetParent(l) != window {
                        SetParent(l, window);
                    }
                }
                measure(window);
                arrange(window);
                redraw(window);
                0
            }
            pgm::RECALCULATE | wm::SIZE => {
                measure(window);
                arrange(window);
                redraw(window);
                0
            }
            pgm::FORWARD_MOUSE => {
                pager.forwards_mouse = w != 0;
                0
            }
            pgm::SET_COLOR => {
                let old = core::mem::replace(&mut pager.color, l as u32);
                redraw(window);
                draw_buttons(window);
                old as u64
            }
            pgm::GET_COLOR => pager.color as u64,
            pgm::SET_BORDER => {
                // Both things at once do not fit in the arrow.
                let old = core::mem::replace(&mut pager.border, (l as i32).clamp(0, pager.button));
                arrange(window);
                old as u64
            }
            pgm::GET_BORDER => pager.border as u64,
            pgm::SET_POSITION => {
                pager.position = l as i32;
                arrange(window);
                redraw(window);
                0
            }
            pgm::GET_POSITION => pager.position as u64,
            pgm::SET_BUTTON => {
                let old = core::mem::replace(&mut pager.button, (l as i32).max(SMALLEST));
                // Those already visible change size.
                pager.shown = [false; 2];
                arrange(window);
                old as u64
            }
            pgm::GET_BUTTON => pager.button as u64,
            pgm::GET_STATE => {
                let is_last = l != 0;
                let shown = pager.shown;
                let state = if !shown[is_last as usize] {
                    match shown[!is_last as usize] {
                        true => button::GRAYED,
                        false => button::INVISIBLE,
                    }
                } else if pager.pressed == Some(is_last) {
                    button::PRESSED
                } else if pager.hot == Some(is_last) {
                    button::HOT
                } else {
                    button::NORMAL
                };
                state as u64
            }
            pgm::SET_SCROLL => {
                pager.scroll = [l as u32 & 0xFFFF, (l >> 16) as u32 & 0xFFFF, w as u32];
                0
            }
            wm::NC_CALC_SIZE => {
                // SAFETY: it starts with the position of the window, and the inner one is left in
                // it.
                let area = unsafe { &mut *(l as *mut Rect) };
                let [first, last] = pager.shown.map(|is_shown| is_shown as i32 * pager.button);
                match is_horizontal(window) {
                    true => {
                        area.left += first;
                        area.right = (area.right - last).max(area.left);
                    }
                    false => {
                        area.top += first;
                        area.bottom = (area.bottom - last).max(area.top);
                    }
                }
                0
            }
            NC_PAINT => {
                draw_buttons(window);
                0
            }
            wm::NC_HIT_TEST => {
                if button_at(window, low(l), high(l)).is_some() {
                    return OBJECT;
                }
                // SAFETY: it is the data that has arrived.
                match unsafe { DefWindowProcW(window, message, w, l) } {
                    TRANSPARENT => TRANSPARENT,
                    _ => 1,
                }
            }
            wm::NC_LEFT_DOWN | NC_LEFT_DOUBLE => {
                const FIRST_MS: u32 = 400;
                let Some(is_last) = button_at(window, low(l), high(l)) else {
                    return 0;
                };
                pager.pressed = Some(is_last);
                // SAFETY: no llevan punteros.
                unsafe {
                    SetCapture(window);
                    SetTimer(window, REPEAT, FIRST_MS, 0);
                }
                draw_buttons(window);
                scroll(window, is_last);
                0
            }
            NC_MOUSE_MOVE => {
                const CHECK_MS: u32 = 200;
                let hot = button_at(window, low(l), high(l));
                set_hot(window, hot);
                // SAFETY: it has no pointers. There is no notification for the frame when leaving.
                unsafe { SetTimer(window, HOVER, CHECK_MS, 0) };
                0
            }
            wm::MOUSE_MOVE => {
                if pager.pressed.is_none() {
                    set_hot(window, None);
                }
                if let Some(pager) = state::<Self>(window)
                    && pager.forwards_mouse
                    && pager.child != 0
                {
                    let at = crate::base::to_screen(window, low(l), high(l));
                    let at = from_screen(pager.child, at.x, at.y);
                    send(pager.child, message, w, pack(at.x, at.y));
                }
                0
            }
            wm::TIMER => {
                let mut at = Point::default();
                // SAFETY: the pointer is valid.
                unsafe { GetCursorPos(&mut at) };
                let under = button_at(window, at.x, at.y);
                match w {
                    HOVER => {
                        if under.is_none() {
                            // SAFETY: no lleva punteros.
                            unsafe { KillTimer(window, HOVER) };
                        }
                        set_hot(window, under);
                        // With the mouse over it, it advances without pressing.
                        if let Some(is_last) = under
                            && style_of(window) & style::AUTO_SCROLL != 0
                        {
                            scroll(window, is_last);
                        }
                    }
                    REPEAT => {
                        const NEXT_MS: u32 = 100;
                        let every = match pager.scroll[2] {
                            0 => NEXT_MS,
                            every => every,
                        };
                        // SAFETY: no lleva punteros.
                        unsafe { SetTimer(window, REPEAT, every, 0) };
                        if let Some(is_last) = pager.pressed
                            && under == Some(is_last)
                        {
                            scroll(window, is_last);
                        }
                    }
                    _ => {}
                }
                0
            }
            wm::LEFT_UP | wm::CAPTURE_CHANGED => {
                release(window);
                0
            }
            wm::WHEEL => {
                scroll(window, high(w) < 0);
                0
            }
            // What the window inside says is for the program's window.
            wm::NOTIFY | wm::COMMAND => send(parent_of(window), message, w, l),
            wm::ERASE_BACKGROUND => {
                fill(w, &client(window), pager.color);
                1
            }
            _ => shared(window, message, w, l),
        }
    }
}
