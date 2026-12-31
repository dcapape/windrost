//! IP addresses (`SysIPAddress32`): four text boxes, one per number, with dots in between.

use crate::base::{
    Control, Header, client, create, dispatch, is_enabled, is_pressed, notify_with, parent_of,
    place, read_text, redraw, send, set_window_text, shared, state, wide, window_text,
};
use crate::draw::{fill, font_or_default, format, frame, line_height, paint, text, theme};
use crate::native::*;
use crate::subclass::{DefSubclassProc, SetWindowSubclass};
use alloc::string::String;
use alloc::vec::Vec;

mod ipm {
    pub const CLEAR: u32 = 0x464;
    pub const SET: u32 = 0x465;
    pub const GET: u32 = 0x466;
    pub const SET_RANGE: u32 = 0x467;
    pub const SET_FOCUS: u32 = 0x468;
    pub const IS_BLANK: u32 = 0x469;
}

/// Text box messages.
const SET_SELECTION: u32 = 0xB1;
const GET_SELECTION: u32 = 0xB0;
const SET_LIMIT: u32 = 0xC5;
/// Its notifications, which are also given to the program's window.
const FOCUSED: u64 = 0x100;
const UNFOCUSED: u64 = 0x200;
const CHANGED: u64 = 0x300;

const DOT: u16 = b'.' as u16;

struct Address {
    fields: [u64; 4],
    /// Between which numbers each one can be.
    ranges: [(u8, u8); 4],
    font: u64,
    /// The control changes the text: it only notifies once, at the end.
    is_quiet: bool,
}

/// `NMIPADDRESS`.
#[repr(C)]
struct Change {
    header: Header,
    field: i32,
    value: i32,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Address>(window, message, w, l) }
}

fn value_of(field: u64) -> Option<u32> {
    String::from_utf16_lossy(&window_text(field)).parse().ok()
}

fn tell(window: u64, code: u64) {
    let id = crate::base::id_of(window) as u16 as u64;
    send(parent_of(window), wm::COMMAND, code << 16 | id, window);
}

/// The four boxes, laid out. Between one and the next there is room for the dot.
fn arrange(window: u64) {
    let Some(address) = state::<Address>(window) else {
        return;
    };
    let area = client(window);
    let height = line_height(address.font).min(area.height() - 2);
    let top = (area.height() - height) / 2;
    for (at, field) in (0..).zip(address.fields) {
        let place_of = |at: i32| 1 + (area.width() - 2) * at / 4;
        let area = Rect::new(place_of(at) + 2, top, place_of(at + 1) - 2, top + height);
        place(field, &area);
    }
}

fn set(window: u64, values: [Option<u8>; 4]) {
    let Some(address) = state::<Address>(window) else {
        return;
    };
    address.is_quiet = true;
    for (field, value) in address.fields.into_iter().zip(values) {
        let text = value.map(|value| alloc::format!("{value}"));
        set_window_text(field, &wide(&text.unwrap_or_default())[..]);
    }
    if let Some(address) = state::<Address>(window) {
        address.is_quiet = false;
    }
    tell(window, CHANGED);
}

fn go_to(field: u64, select: (u64, u64)) {
    // SAFETY: no lleva punteros.
    unsafe { SetFocus(field) };
    send(field, SET_SELECTION, select.0, select.1);
}

const ALL: (u64, u64) = (0, -1i64 as u64);
const START: (u64, u64) = (0, 0);
const END: (u64, u64) = (0x7FFF, 0x7FFF);

/// A field loses the focus: the number is brought within its limits and a notification is sent.
fn finish(window: u64, at: usize) {
    const FIELD_CHANGED: i32 = -860;
    let Some(address) = state::<Address>(window) else {
        return;
    };
    let (field, (low, high)) = (address.fields[at], address.ranges[at]);
    let old = value_of(field);
    let mut change = Change {
        header: Header::default(),
        field: at as i32,
        value: old.map_or(-1, |value| value.clamp(low.into(), high.into()) as i32),
    };
    notify_with(window, FIELD_CHANGED, &mut change);
    // The program can change it.
    let new = u32::try_from(change.value).ok();
    if new != old {
        let text = new.map(|value| alloc::format!("{value}"));
        set_window_text(field, &wide(&text.unwrap_or_default())[..]);
    }
}

/// What is typed in each field: the dot and the arrows move from one to another.
unsafe extern "system" fn watch(
    field: u64,
    message: u32,
    w: u64,
    l: u64,
    at: u64,
    window: u64,
) -> u64 {
    let Some(address) = state::<Address>(window) else {
        return unsafe { DefSubclassProc(field, message, w, l) };
    };
    // The others are not needed, and asking for the selection sends another message.
    if !matches!(message, wm::CHAR | wm::KEY_DOWN | wm::GET_DIALOG_CODE) {
        return unsafe { DefSubclassProc(field, message, w, l) };
    }
    let at = at as usize;
    let next = address.fields.get(at + 1).copied();
    let previous = at.checked_sub(1).map(|at| address.fields[at]);
    let length = window_text(field).len() as i32;
    let selection = send(field, GET_SELECTION, 0, 0);
    let (start, end) = (low(selection), high(selection));
    match message {
        wm::CHAR => {
            const BACK: u64 = 8;
            match w {
                BACK => {
                    if let Some(previous) = previous.filter(|_| start == 0 && end == 0) {
                        go_to(previous, END);
                        return send(previous, wm::CHAR, w, l);
                    }
                }
                _ if w == DOT as u64 || w == key::SPACE => {
                    if let Some(next) = next.filter(|_| length > 0 && start == end) {
                        go_to(next, ALL);
                    }
                    return 0;
                }
                // `^C`, `^V` and so on.
                0..0x20 => {}
                _ if !(b'0' as u64..=b'9' as u64).contains(&w) => return 0,
                _ => {
                    let result = unsafe { DefSubclassProc(field, message, w, l) };
                    if window_text(field).len() == 3
                        && send(field, GET_SELECTION, 0, 0) == pack(3, 3)
                        && let Some(next) = next
                    {
                        go_to(next, ALL);
                    }
                    return result;
                }
            }
        }
        wm::KEY_DOWN if !is_pressed(key::SHIFT) => match w {
            key::RIGHT | key::DOWN if end == length => {
                if let Some(next) = next {
                    go_to(next, START);
                    return 0;
                }
            }
            key::LEFT | key::UP if start == 0 => {
                if let Some(previous) = previous {
                    go_to(previous, END);
                    return 0;
                }
            }
            key::HOME => {
                go_to(address.fields[0], START);
                return 0;
            }
            key::END => {
                go_to(address.fields[3], END);
                return 0;
            }
            _ => {}
        },
        // The control is in a dialog that asks which keys the one with the focus wants.
        wm::GET_DIALOG_CODE => return send(window, message, w, l),
        _ => {}
    }
    unsafe { DefSubclassProc(field, message, w, l) }
}

/// Reads `1.2.3.4`. Whatever is not a number is left blank.
fn parse(text: &[u16]) -> [Option<u8>; 4] {
    let mut parts = text.split(|&unit| unit == DOT);
    [(); 4].map(|()| String::from_utf16_lossy(parts.next()?).trim().parse().ok())
}

fn written(address: &Address) -> Vec<u16> {
    let values = address.fields.map(|field| value_of(field).unwrap_or(0));
    let [a, b, c, d] = values;
    alloc::format!("{a}.{b}.{c}.{d}").encode_utf16().collect()
}

impl Control for Address {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            fields: [0; 4],
            ranges: [(0, 255); 4],
            font: 0,
            is_quiet: false,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        const GET_TEXT: u32 = 0xD;
        const GET_TEXT_LENGTH: u32 = 0xE;
        const CONTROL_COLOR_EDIT: u32 = 0x133;
        let Some(address) = state::<Self>(window) else {
            return 0;
        };
        match message {
            wm::CREATE => {
                /// `ES_CENTER`.
                const CENTER: u32 = 1;
                const STYLE: u32 = ws::CHILD | ws::VISIBLE | CENTER;
                for at in 0..4 {
                    let field = create("Edit", &[], (0, STYLE), Rect::default(), window, at);
                    send(field, SET_LIMIT, 3, 0);
                    // SAFETY: the function is from here, and the control outlives its fields.
                    unsafe { SetWindowSubclass(field, Some(watch), at, window) };
                    if let Some(address) = state::<Self>(window) {
                        address.fields[at as usize] = field;
                        // SAFETY: it only gives an object that always exists.
                        send(field, wm::SET_FONT, font_or_default(address.font), 0);
                    }
                }
                arrange(window);
                // SAFETY: it is a `CREATESTRUCTW`.
                let title = unsafe { read_text((*(l as *const Creation)).title as u64, false) };
                if !title.is_empty() {
                    set(window, parse(&title));
                }
                0
            }
            wm::SIZE => {
                arrange(window);
                redraw(window);
                0
            }
            ipm::CLEAR => {
                set(window, [None; 4]);
                0
            }
            ipm::SET => {
                set(window, (l as u32).to_be_bytes().map(Some));
                1
            }
            ipm::GET => {
                let values = address.fields.map(value_of);
                let bytes = values.map(|value| value.unwrap_or(0) as u8);
                // SAFETY: it is a number, or nothing.
                if let Some(target) = unsafe { (l as *mut u32).as_mut() } {
                    *target = u32::from_be_bytes(bytes);
                }
                values.iter().flatten().count() as u64
            }
            ipm::SET_RANGE => {
                let [low, high] = (l as u16).to_le_bytes();
                match address.ranges.get_mut(w as usize) {
                    Some(range) if low <= high => {
                        *range = (low, high);
                        1
                    }
                    _ => 0,
                }
            }
            ipm::SET_FOCUS => {
                let fields = address.fields;
                let is_blank = |field: &u64| window_text(*field).is_empty();
                // With a number that does not exist, the first empty one.
                let field = match fields.get(w as usize) {
                    Some(&field) => field,
                    None => fields.into_iter().find(is_blank).unwrap_or(fields[0]),
                };
                go_to(field, ALL);
                0
            }
            ipm::IS_BLANK => {
                let fields = address.fields;
                fields.iter().all(|&field| window_text(field).is_empty()) as u64
            }
            wm::COMMAND => {
                let Some(at) = address.fields.iter().position(|&field| field == l) else {
                    return 0;
                };
                let (fields, is_quiet) = (address.fields, address.is_quiet);
                // SAFETY: it only reads a number.
                let is_inside = fields.contains(&unsafe { GetFocus() });
                match w >> 16 & 0xFFFF {
                    FOCUSED => {
                        redraw(window);
                        tell(window, FOCUSED);
                    }
                    UNFOCUSED => {
                        finish(window, at);
                        if !is_inside {
                            redraw(window);
                            tell(window, UNFOCUSED);
                        }
                    }
                    CHANGED if !is_quiet => tell(window, CHANGED),
                    _ => {}
                }
                0
            }
            wm::SET_FOCUS => {
                go_to(address.fields[0], ALL);
                0
            }
            wm::SET_FONT => {
                address.font = w;
                for field in address.fields {
                    send(field, message, font_or_default(w), l);
                }
                arrange(window);
                0
            }
            wm::GET_FONT => address.font,
            wm::ENABLE => {
                for field in address.fields {
                    // SAFETY: they are windows from here.
                    unsafe { EnableWindow(field, w as i32) };
                }
                redraw(window);
                0
            }
            wm::SET_TEXT => {
                // SAFETY: it is a text, or nothing.
                let text = unsafe { read_text(l, false) };
                set(window, parse(&text));
                1
            }
            GET_TEXT_LENGTH => written(address).len() as u64,
            GET_TEXT => {
                // SAFETY: what is stated fits.
                unsafe { crate::base::give_text(&written(address), l, w as i32, false) as u64 }
            }
            // SAFETY: they are the data that have arrived: the colors of the fields, the ordinary
            // ones.
            CONTROL_COLOR_EDIT => unsafe { DefWindowProcW(window, message, w, l) },
            // The arrows and the letters.
            wm::GET_DIALOG_CODE => 0x81,
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                let font = address.font;
                paint(window, w, font, |context, area, _| {
                    draw(window, context, area)
                });
                0
            }
            _ => shared(window, message, w, l),
        }
    }
}

fn draw(window: u64, context: u64, area: &Rect) {
    let Some(address) = state::<Address>(window) else {
        return;
    };
    // SAFETY: it only reads a number.
    let has_focus = address.fields.contains(&unsafe { GetFocus() });
    let (back, border, color) = match is_enabled(window) {
        true if has_focus => (theme::window(), theme::accent(), theme::text()),
        true => (theme::window(), theme::tip_border(), theme::text()),
        false => (theme::face(), theme::edge(), theme::text_disabled()),
    };
    fill(context, area, back);
    frame(context, area, border);
    for at in 1..4 {
        let x = 1 + (area.width() - 2) * at / 4;
        let place = Rect::new(x - 3, area.top, x + 3, area.bottom);
        const OPTIONS: u32 = format::CENTER | format::MIDDLE | format::ONE_LINE;
        text(context, &[DOT], &place, OPTIONS, color);
    }
}
