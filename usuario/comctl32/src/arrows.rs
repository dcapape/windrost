//! Arrows to raise and lower a number, almost always attached to a text box.

use crate::base::{
    Control, Header, client, create, dispatch, notify_with, parent_of, redraw, send,
    set_window_text, shared, state, style_of, window_text,
};
use crate::draw::{Direction, chevron, fill, frame, paint, theme};
use crate::native::*;
use crate::subclass::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use alloc::vec::Vec;

const WIDTH: i32 = 18;
/// How far it goes into the buddy, to cover its border.
const OVERLAP: i32 = 2;

mod style {
    pub const WRAP: u32 = 0x1;
    pub const SET_NUMBER: u32 = 0x2;
    pub const RIGHT: u32 = 0x4;
    pub const LEFT: u32 = 0x8;
    pub const AUTO_BUDDY: u32 = 0x10;
    pub const ARROW_KEYS: u32 = 0x20;
    pub const HORIZONTAL: u32 = 0x40;
    pub const NO_THOUSANDS: u32 = 0x80;
}

pub mod udm {
    pub const SET_RANGE: u32 = 0x465;
    pub const GET_RANGE: u32 = 0x466;
    pub const SET_POSITION: u32 = 0x467;
    pub const GET_POSITION: u32 = 0x468;
    pub const SET_BUDDY: u32 = 0x469;
    pub const GET_BUDDY: u32 = 0x46A;
    pub const SET_SPEED: u32 = 0x46B;
    pub const GET_SPEED: u32 = 0x46C;
    pub const SET_BASE: u32 = 0x46D;
    pub const GET_BASE: u32 = 0x46E;
    pub const SET_RANGE_32: u32 = 0x46F;
    pub const GET_RANGE_32: u32 = 0x470;
    pub const SET_POSITION_32: u32 = 0x471;
    pub const GET_POSITION_32: u32 = 0x472;
}

/// `UDACCEL`: after how many seconds, in steps of how much.
type Speed = [u32; 2];

struct Arrows {
    lower: i32,
    upper: i32,
    position: i32,
    base: u32,
    buddy: u64,
    speeds: Vec<Speed>,
    /// The pressed arrow, whether it is the up one and since when.
    pressed: Option<(bool, u32)>,
    hot: Option<bool>,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Arrows>(window, message, w, l) }
}

/// `NMUPDOWN`.
#[repr(C)]
struct Change {
    header: Header,
    position: i32,
    delta: i32,
}

fn thousands_separator() -> Vec<u16> {
    const USER: u32 = 0x400;
    const THOUSANDS: u32 = 0xF;
    let mut text = [0u16; 8];
    // SAFETY: what is stated fits.
    let count = unsafe { GetLocaleInfoW(USER, THOUSANDS, text.as_mut_ptr(), 8) };
    text[..(count - 1).max(0) as usize].to_vec()
}

impl Arrows {
    fn text(&self, style: u32) -> Vec<u16> {
        let digits = match self.base {
            16 => {
                return alloc::format!("0x{:04X}", self.position)
                    .encode_utf16()
                    .collect();
            }
            _ => alloc::format!("{}", self.position.unsigned_abs()),
        };
        let mut text = Vec::new();
        if self.position < 0 {
            text.push(b'-' as u16);
        }
        let separator = match style & style::NO_THOUSANDS {
            0 => thousands_separator(),
            _ => Vec::new(),
        };
        for (at, digit) in digits.bytes().enumerate() {
            if at > 0 && (digits.len() - at) % 3 == 0 {
                text.extend(&separator);
            }
            text.push(digit as u16);
        }
        text
    }

    /// The number written in the buddy.
    fn read(&self, style: u32) -> Option<i32> {
        if self.buddy == 0 || style & style::SET_NUMBER == 0 {
            return Some(self.position);
        }
        let separator = thousands_separator();
        let mut text = window_text(self.buddy);
        text.retain(|unit| !separator.contains(unit));
        let text = alloc::string::String::from_utf16_lossy(&text);
        let text = text.trim();
        let number = match self.base {
            16 => {
                let digits = text.trim_start_matches("0x").trim_start_matches("0X");
                u32::from_str_radix(digits, 16)
                    .ok()
                    .map(|number| number as i32)
            }
            _ => text.parse().ok(),
        };
        let (low, high) = (self.lower.min(self.upper), self.lower.max(self.upper));
        number.filter(|number| (low..=high).contains(number))
    }

    fn clamped(&self, position: i32) -> i32 {
        position.clamp(self.lower.min(self.upper), self.lower.max(self.upper))
    }
}

fn show_number(window: u64) {
    let style = style_of(window);
    if style & style::SET_NUMBER == 0 {
        return;
    }
    if let Some((buddy, text)) = state::<Arrows>(window).map(|a| (a.buddy, a.text(style)))
        && buddy != 0
        && window_text(buddy) != text
    {
        set_window_text(buddy, &text);
    }
}

/// Attaches itself to its buddy, which makes room for it.
fn attach(window: u64) {
    let Some(arrows) = state::<Arrows>(window) else {
        return;
    };
    let style = style_of(window);
    if arrows.buddy == 0 || style & (style::LEFT | style::RIGHT) == 0 {
        return;
    }
    let parent = parent_of(window);
    let place = crate::base::place_in(arrows.buddy, parent);
    let (buddy, own) = if style & style::RIGHT != 0 {
        let edge = place.right - WIDTH + OVERLAP;
        (
            Rect::new(place.left, place.top, edge, place.bottom),
            Rect::new(edge - OVERLAP, place.top, place.right, place.bottom),
        )
    } else {
        let edge = place.left + WIDTH - OVERLAP;
        (
            Rect::new(edge, place.top, place.right, place.bottom),
            Rect::new(place.left, place.top, edge + OVERLAP, place.bottom),
        )
    };
    crate::base::place(arrows.buddy, &buddy);
    let (width, height) = (own.width(), own.height());
    // SAFETY: it carries no pointers. In front of the buddy, whose border it covers.
    unsafe {
        SetWindowPos(
            window,
            0,
            own.left,
            own.top,
            width,
            height,
            swp::NO_ACTIVATE,
        )
    };
}

fn set_buddy(window: u64, buddy: u64) -> u64 {
    let Some(arrows) = state::<Arrows>(window) else {
        return 0;
    };
    let old = core::mem::replace(&mut arrows.buddy, buddy);
    // SAFETY: they are windows that exist, and the function is from here.
    unsafe {
        if old != 0 {
            RemoveWindowSubclass(old, Some(watch_keys), window);
        }
        if buddy != 0 && style_of(window) & style::ARROW_KEYS != 0 {
            SetWindowSubclass(buddy, Some(watch_keys), window, window);
        }
    }
    attach(window);
    old
}

/// The buddy's keys and wheel move the arrows.
unsafe extern "system" fn watch_keys(
    window: u64,
    message: u32,
    w: u64,
    l: u64,
    _: u64,
    arrows: u64,
) -> u64 {
    match message {
        wm::KEY_DOWN if w == key::UP || w == key::DOWN => {
            step(arrows, w == key::UP, 1);
            return 0;
        }
        wm::WHEEL => {
            step(arrows, high(w) > 0, 1);
            return 0;
        }
        _ => {}
    }
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// Notifies the scrolling, with the position if it fits.
fn scroll(window: u64, what: i32) {
    let Some(arrows) = state::<Arrows>(window) else {
        return;
    };
    let message = match style_of(window) & style::HORIZONTAL {
        0 => wm::VERTICAL_SCROLL,
        _ => wm::HORIZONTAL_SCROLL,
    };
    let wparam = pack(what, arrows.position);
    send(parent_of(window), message, wparam, window);
}

fn step(window: u64, up: bool, amount: i32) {
    const CHANGING: i32 = -722;
    const THUMB: i32 = 4;
    let Some(arrows) = state::<Arrows>(window) else {
        return;
    };
    let style = style_of(window);
    if style & ws::DISABLED != 0 {
        return;
    }
    let position = arrows.read(style).unwrap_or(arrows.position);
    let Some(arrows) = state::<Arrows>(window) else {
        return;
    };
    arrows.position = position;
    // With the limits reversed, going up is subtracting.
    let is_reversed = arrows.upper < arrows.lower;
    let mut change = Change {
        header: Header::default(),
        position,
        delta: if up != is_reversed { amount } else { -amount },
    };
    if notify_with(window, CHANGING, &mut change) != 0 {
        return;
    }
    let Some(arrows) = state::<Arrows>(window) else {
        return;
    };
    let wanted = position.saturating_add(change.delta);
    let mut new = arrows.clamped(wanted);
    if style & style::WRAP != 0 && new != wanted {
        new = if up { arrows.lower } else { arrows.upper };
    }
    arrows.position = new;
    show_number(window);
    scroll(window, THUMB);
}

/// The arrow at a point: `true`, the up one.
fn part_at(window: u64, x: i32, y: i32) -> bool {
    let area = client(window);
    match style_of(window) & style::HORIZONTAL {
        0 => y < area.height() / 2,
        _ => x >= area.width() / 2,
    }
}

const REPEAT: u64 = 1;

impl Control for Arrows {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            lower: 100,
            upper: 0,
            position: 0,
            base: 10,
            buddy: 0,
            speeds: alloc::vec![[0, 1], [2, 5], [5, 20]],
            pressed: None,
            hot: None,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        let Some(arrows) = state::<Self>(window) else {
            return 0;
        };
        match message {
            wm::CREATE => {
                const PREVIOUS: u32 = 3;
                if style_of(window) & style::AUTO_BUDDY != 0 {
                    // SAFETY: it only queries the window.
                    let buddy = unsafe { GetWindow(window, PREVIOUS) };
                    set_buddy(window, buddy);
                }
                0
            }
            wm::DESTROY => {
                set_buddy(window, 0);
                0
            }
            udm::SET_RANGE | udm::SET_RANGE_32 => {
                (arrows.lower, arrows.upper) = match message {
                    udm::SET_RANGE => (high(l), low(l)),
                    _ => (w as i32, l as i32),
                };
                0
            }
            udm::GET_RANGE => pack(arrows.upper, arrows.lower),
            udm::GET_RANGE_32 => {
                // SAFETY: they are two numbers, or nothing.
                unsafe {
                    if let Some(lower) = (w as *mut i32).as_mut() {
                        *lower = arrows.lower;
                    }
                    if let Some(upper) = (l as *mut i32).as_mut() {
                        *upper = arrows.upper;
                    }
                }
                0
            }
            udm::SET_POSITION | udm::SET_POSITION_32 => {
                let style = style_of(window);
                let old = arrows.read(style).unwrap_or(arrows.position);
                let new = match message {
                    udm::SET_POSITION => low(l),
                    _ => l as i32,
                };
                arrows.position = arrows.clamped(new);
                show_number(window);
                match message {
                    udm::SET_POSITION => old as u16 as u64,
                    _ => old as u64,
                }
            }
            udm::GET_POSITION | udm::GET_POSITION_32 => {
                let read = arrows.read(style_of(window));
                if let Some(read) = read {
                    arrows.position = read;
                }
                if message == udm::GET_POSITION {
                    return pack(arrows.position, read.is_none() as i32);
                }
                // SAFETY: it is a number, or nothing.
                if let Some(failed) = unsafe { (l as *mut i32).as_mut() } {
                    *failed = read.is_none() as i32;
                }
                arrows.position as u64
            }
            udm::SET_BUDDY => set_buddy(window, w),
            udm::GET_BUDDY => arrows.buddy,
            udm::SET_BASE => {
                if w != 10 && w != 16 {
                    return 0;
                }
                let old = core::mem::replace(&mut arrows.base, w as u32);
                show_number(window);
                old as u64
            }
            udm::GET_BASE => arrows.base as u64,
            udm::SET_SPEED => {
                if w == 0 || l == 0 {
                    return 0;
                }
                // SAFETY: there are as many as stated.
                let speeds = unsafe { core::slice::from_raw_parts(l as *const Speed, w as usize) };
                arrows.speeds = speeds.to_vec();
                1
            }
            udm::GET_SPEED => {
                let count = arrows.speeds.len().min(w as usize);
                if l != 0 {
                    let target = l as *mut Speed;
                    // SAFETY: as many as stated fit.
                    unsafe { target.copy_from_nonoverlapping(arrows.speeds.as_ptr(), count) };
                }
                arrows.speeds.len() as u64
            }
            wm::LEFT_DOWN => {
                const FIRST_MS: u32 = 500;
                let up = part_at(window, low(l), high(l));
                // SAFETY: they are windows that exist, and it only reads or requests notifications.
                unsafe {
                    arrows.pressed = Some((up, GetTickCount()));
                    let buddy = arrows.buddy;
                    if buddy != 0 {
                        SetFocus(buddy);
                    }
                    SetCapture(window);
                    SetTimer(window, REPEAT, FIRST_MS, 0);
                }
                redraw(window);
                step(window, up, 1);
                0
            }
            wm::TIMER => {
                const NEXT_MS: u32 = 50;
                let Some((up, since)) = arrows.pressed else {
                    return 0;
                };
                // SAFETY: they only request notifications and read a number.
                let seconds = unsafe {
                    SetTimer(window, REPEAT, NEXT_MS, 0);
                    GetTickCount().wrapping_sub(since) / 1000
                };
                let speed = arrows.speeds.iter().rev().find(|speed| speed[0] <= seconds);
                let amount = speed.map_or(1, |speed| speed[1] as i32);
                let at = crate::base::pointer_in(window);
                if crate::base::contains(&client(window), at.x, at.y) {
                    step(window, up, amount);
                }
                0
            }
            wm::LEFT_UP => {
                const END: i32 = 8;
                if arrows.pressed.take().is_none() {
                    return 0;
                }
                // SAFETY: no llevan punteros.
                unsafe {
                    KillTimer(window, REPEAT);
                    ReleaseCapture();
                }
                redraw(window);
                scroll(window, END);
                0
            }
            wm::CAPTURE_CHANGED => {
                if arrows.pressed.take().is_some() {
                    // SAFETY: no lleva punteros.
                    unsafe { KillTimer(window, REPEAT) };
                    redraw(window);
                }
                0
            }
            wm::MOUSE_MOVE => {
                let hot = Some(part_at(window, low(l), high(l)));
                if arrows.hot != hot {
                    arrows.hot = hot;
                    crate::base::watch_leave(window);
                    redraw(window);
                }
                0
            }
            wm::MOUSE_LEAVE => {
                arrows.hot = None;
                redraw(window);
                0
            }
            wm::WHEEL => {
                step(window, high(w) > 0, 1);
                0
            }
            wm::KEY_DOWN if style_of(window) & style::ARROW_KEYS != 0 => {
                match w {
                    key::UP | key::RIGHT => step(window, true, 1),
                    key::DOWN | key::LEFT => step(window, false, 1),
                    _ => {}
                }
                0
            }
            wm::ENABLE => {
                redraw(window);
                0
            }
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                paint(window, w, 0, |context, area, _| draw(window, context, area));
                0
            }
            _ => shared(window, message, w, l),
        }
    }
}

fn draw(window: u64, context: u64, area: &Rect) {
    let Some(arrows) = state::<Arrows>(window) else {
        return;
    };
    let style = style_of(window);
    let is_horizontal = style & style::HORIZONTAL != 0;
    let (middle_x, middle_y) = (area.right / 2, area.bottom / 2);
    let parts = match is_horizontal {
        true => [
            (true, Rect::new(middle_x, 0, area.right, area.bottom)),
            (false, Rect::new(0, 0, middle_x, area.bottom)),
        ],
        false => [
            (true, Rect::new(0, 0, area.right, middle_y)),
            (false, Rect::new(0, middle_y, area.right, area.bottom)),
        ],
    };
    fill(context, area, theme::window());
    for (up, part) in parts {
        let is_pressed = arrows.pressed.is_some_and(|(pressed, _)| pressed == up);
        let is_hot = arrows.hot == Some(up);
        let (back, border) = match (is_pressed, is_hot) {
            (true, _) => (theme::pressed(), theme::accent()),
            (_, true) => (theme::hot(), theme::accent()),
            _ => (theme::face(), theme::border()),
        };
        fill(context, &part, back);
        frame(context, &part, border);
        let color = match style & ws::DISABLED {
            0 => theme::arrow(),
            _ => theme::text_faint(),
        };
        let direction = match (is_horizontal, up) {
            (true, true) => Direction::Right,
            (true, false) => Direction::Left,
            (false, true) => Direction::Up,
            (false, false) => Direction::Down,
        };
        let reach = (part.width().min(part.height()) / 4).clamp(2, 4);
        chevron(context, &part, direction, reach, color);
    }
}

extern "system" fn CreateUpDownControl(
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: u64,
    id: i32,
    _: u64,
    buddy: u64,
    upper: i32,
    lower: i32,
    position: i32,
) -> u64 {
    let area = Rect::sized(x, y, width, height);
    let window = create("msctls_updown32", &[], (0, style), area, parent, id as u64);
    if window != 0 {
        send(window, udm::SET_BUDDY, buddy, 0);
        send(window, udm::SET_RANGE_32, lower as u64, upper as u64);
        send(window, udm::SET_POSITION_32, 0, position as u64);
    }
    window
}

comun::numbered! {
    CreateUpDownControl: CreateUpDownControl = 16;
}
