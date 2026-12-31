//! Date and time picker (`SysDateTimePick32`): it is typed by parts, changed with the arrows or
//! chosen in a calendar that opens below.

use crate::arrows::udm;
use crate::base::{
    Control, Given, Header, client, contains, create, dispatch, has_focus, is_enabled, notify_with,
    place, read_text, redraw, send, shared, state, style_of, window_text,
};
use crate::calendar::{LIMITED_ABOVE, LIMITED_BELOW, mcm, mcn, read_range};
use crate::dates::{
    self, FIRST_DAY, LAST_DAY, Piece, SystemTime, day_in, locale, month_length, pieces, with_day,
};
use crate::draw::{
    Direction, check_box, chevron, fill, format, frame, line_height, measure, measuring, paint,
    text, theme,
};
use crate::native::*;
use crate::subclass::{DefSubclassProc, SetWindowSubclass};
use alloc::vec::Vec;

mod dtm {
    pub const GET_TIME: u32 = 0x1001;
    pub const SET_TIME: u32 = 0x1002;
    pub const GET_RANGE: u32 = 0x1003;
    pub const SET_RANGE: u32 = 0x1004;
    pub const SET_FORMAT_NARROW: u32 = 0x1005;
    pub const SET_COLOR: u32 = 0x1006;
    pub const GET_COLOR: u32 = 0x1007;
    pub const GET_CALENDAR: u32 = 0x1008;
    pub const SET_CALENDAR_FONT: u32 = 0x1009;
    pub const GET_CALENDAR_FONT: u32 = 0x100A;
    pub const SET_CALENDAR_STYLE: u32 = 0x100B;
    pub const GET_CALENDAR_STYLE: u32 = 0x100C;
    pub const CLOSE_CALENDAR: u32 = 0x100D;
    pub const GET_INFO: u32 = 0x100E;
    pub const GET_IDEAL: u32 = 0x100F;
    pub const SET_FORMAT: u32 = 0x1032;
}

mod style {
    pub const ARROWS: u32 = 0x1;
    pub const CHECK: u32 = 0x2;
    pub const LONG: u32 = 0x4;
    /// The three formats other than the short one.
    pub const FORMATS: u32 = 0xC;
    pub const CENTURY: u32 = 0xC;
    pub const TIME: u32 = 0x9;
    pub const CAN_PARSE: u32 = 0x10;
    pub const RIGHT: u32 = 0x20;
}

/// Notifications. Those that carry text go in one form or the other depending on the program's
/// window.
mod dtn {
    pub const CLOSED: i32 = -753;
    pub const OPENED: i32 = -754;
    pub const CHANGED: i32 = -759;
    pub const MEASURE: (i32, i32) = (-742, -755);
    pub const FORMAT: (i32, i32) = (-743, -756);
    pub const KEY: (i32, i32) = (-744, -757);
    pub const WRITTEN: (i32, i32) = (-745, -758);
}

/// With or without a date.
const VALID: u32 = 0;
const NONE: u32 = 1;

const BUTTON: i32 = 32;
const ARROWS_WIDTH: i32 = 17;
const F2: u64 = 0x71;
const F4: u64 = 0x73;

struct Picker {
    time: SystemTime,
    /// With the check box cleared there is no date.
    has_time: bool,
    limits: [Option<SystemTime>; 2],
    /// The program's format, if it has set one.
    pattern: Option<Vec<u16>>,
    font: u64,
    calendar_font: u64,
    calendar_style: u32,
    colors: [Option<u32>; 6],
    /// The selected part. The check box is `CHECK`.
    part: usize,
    /// The digits being typed in it.
    typed: Vec<u8>,
    calendar: u64,
    arrows: u64,
    edit: u64,
    is_hot: bool,
    /// The calendar has to be closed.
    is_closing: bool,
}

const CHECK: usize = usize::MAX;

/// `NMDATETIMECHANGE`.
#[repr(C)]
struct Changed {
    header: Header,
    flags: u32,
    time: SystemTime,
}

/// `NMDATETIMEFORMAT`. The end is a text in one form or the other.
#[repr(C)]
struct Formatted {
    header: Header,
    pattern: u64,
    time: SystemTime,
    display: u64,
    room: [u16; 64],
}

/// `NMDATETIMEFORMATQUERY`.
#[repr(C)]
struct Queried {
    header: Header,
    pattern: u64,
    size: Point,
}

/// `NMDATETIMEWMKEYDOWN`.
#[repr(C)]
struct Pressed {
    header: Header,
    key: i32,
    pattern: u64,
    time: SystemTime,
}

/// `NMDATETIMESTRING`.
#[repr(C)]
struct Written {
    header: Header,
    text: u64,
    time: SystemTime,
    flags: u32,
}

/// `DATETIMEPICKERINFO`.
#[repr(C)]
struct Info {
    size: u32,
    check: Rect,
    check_state: u32,
    button: Rect,
    button_state: u32,
    edit: u64,
    arrows: u64,
    calendar: u64,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Picker>(window, message, w, l) }
}

fn is_narrow(window: u64) -> bool {
    !crate::base::wants_wide(window, crate::base::parent_of(window))
}

fn either(codes: (i32, i32), narrow: bool) -> i32 {
    if narrow { codes.1 } else { codes.0 }
}

impl Picker {
    fn pattern(&self, style: u32) -> Vec<u16> {
        if let Some(pattern) = &self.pattern {
            return pattern.clone();
        }
        if style & style::TIME == style::TIME && style & style::FORMATS != style::CENTURY {
            return dates::info(locale::TIME);
        }
        match style & style::FORMATS {
            style::LONG => dates::info(locale::LONG_DATE),
            style::CENTURY => {
                // With the four digits of the year.
                let mut pattern = Vec::new();
                for piece in pieces(&dates::info(locale::SHORT_DATE)) {
                    match piece {
                        Piece::Text(text) => pattern.extend(text),
                        Piece::Field(b'y', _) => pattern.extend([b'y' as u16; 4]),
                        Piece::Field(letter, count) => {
                            pattern.extend(core::iter::repeat_n(letter as u16, count));
                        }
                    }
                }
                pattern
            }
            _ => dates::info(locale::SHORT_DATE),
        }
    }

    fn is_allowed(&self, time: &SystemTime) -> bool {
        // Without the day of the week, dates compare like lists.
        let key = |time: &SystemTime| {
            let [year, month, _, day, rest @ ..] = *time;
            (year, month, day, rest)
        };
        let above = self.limits[0].is_none_or(|limit| key(time) >= key(&limit));
        above && self.limits[1].is_none_or(|limit| key(time) <= key(&limit))
    }
}

/// What is seen in each piece of the format, and where. The `X` ones are written by the program.
struct Part {
    piece: Piece,
    text: Vec<u16>,
    area: Rect,
}

impl Part {
    fn is_editable(&self) -> bool {
        matches!(self.piece, Piece::Field(..))
    }
}

fn check_place(window: u64, area: &Rect) -> Rect {
    const SIZE: i32 = 13;
    match style_of(window) & style::CHECK {
        0 => Rect::default(),
        _ => Rect::sized(4, (area.height() - SIZE) / 2, SIZE, SIZE),
    }
}

fn button_place(window: u64, area: &Rect) -> Rect {
    match style_of(window) & style::ARROWS {
        0 => Rect::new(area.right - BUTTON, 1, area.right - 1, area.bottom - 1),
        _ => Rect::default(),
    }
}

/// What the program says for an `XXX` piece of the format.
fn ask_text(window: u64, count: usize) -> (Vec<u16>, i32) {
    let Some(time) = state::<Picker>(window).map(|picker| picker.time) else {
        return (Vec::new(), 0);
    };
    let narrow = is_narrow(window);
    let pattern = Given::new(&alloc::vec![b'X' as u16; count], narrow);
    let mut query = Queried {
        header: Header::default(),
        pattern: pattern.address(),
        size: Point::default(),
    };
    notify_with(window, either(dtn::MEASURE, narrow), &mut query);
    let mut formatted = Formatted {
        header: Header::default(),
        pattern: pattern.address(),
        time,
        display: 0,
        room: [0; 64],
    };
    formatted.display = &raw const formatted.room as u64;
    notify_with(window, either(dtn::FORMAT, narrow), &mut formatted);
    // SAFETY: it is what the program gives, or the space from here.
    let text = unsafe { read_text(formatted.display, narrow) };
    (text, query.size.x)
}

fn parts(window: u64) -> Vec<Part> {
    let Some(picker) = state::<Picker>(window) else {
        return Vec::new();
    };
    let (font, time) = (picker.font, picker.time);
    let (style, area) = (style_of(window), client(window));
    let start = match style & style::CHECK {
        0 => 4,
        _ => check_place(window, &area).right + 5,
    };
    let pattern = picker.pattern(style);
    let typed = (!picker.typed.is_empty()).then(|| (picker.part, picker.typed.clone()));
    let mut left = start;
    let mut found = Vec::new();
    for (at, piece) in pieces(&pattern).into_iter().enumerate() {
        let (text, least) = match &piece {
            Piece::Text(text) => (text.clone(), 0),
            Piece::Field(b'X', count) => ask_text(window, *count),
            Piece::Field(letter, count) => {
                // While typing, what has been typed.
                let text = match &typed {
                    Some((part, digits)) if *part == at => {
                        digits.iter().map(|&digit| digit as u16).collect()
                    }
                    _ => dates::field(&time, *letter, *count),
                };
                (text, 0)
            }
        };
        let width = measuring(font, |context| measure(context, &text).x).max(least);
        found.push(Part {
            piece,
            text,
            area: Rect::new(left, 1, left + width, area.bottom - 1),
        });
        left += width;
    }
    found
}

fn tell_change(window: u64) {
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    let mut change = Changed {
        header: Header::default(),
        flags: if picker.has_time { VALID } else { NONE },
        time: if picker.has_time { picker.time } else { [0; 8] },
    };
    notify_with(window, dtn::CHANGED, &mut change);
}

/// Sets a date from the user, if it is valid, and reports it.
fn change(window: u64, time: SystemTime) -> bool {
    let Some(picker) = state::<Picker>(window) else {
        return false;
    };
    if !dates::is_valid(&time)
        || !(FIRST_DAY..=LAST_DAY).contains(&day_in(&time))
        || !picker.is_allowed(&time)
    {
        return false;
    }
    let time = with_day(&time, day_in(&time));
    if picker.time != time || !picker.has_time {
        (picker.time, picker.has_time) = (time, true);
        redraw(window);
        tell_change(window);
    }
    true
}

fn chosen_part(window: u64) -> Option<(u8, usize)> {
    let part = state::<Picker>(window)?.part;
    match parts(window).get(part)?.piece {
        Piece::Field(letter, count) => Some((letter, count)),
        Piece::Text(_) => None,
    }
}

/// The limits of a part and its value.
fn bounds(time: &SystemTime, letter: u8) -> Option<(usize, i32, i32)> {
    let last_day = month_length(time[0].into(), time[1].into());
    Some(match letter {
        b'y' => (0, 1752, 9999),
        b'M' => (1, 1, 12),
        b'd' => (3, 1, last_day),
        b'h' | b'H' => (4, 0, 23),
        b'm' => (5, 0, 59),
        b's' => (6, 0, 59),
        _ => return None,
    })
}

/// With the day kept within the length of the month.
fn fitted(mut time: SystemTime) -> SystemTime {
    let last = month_length(time[0].into(), time[1].into());
    time[3] = time[3].min(last as u16);
    time
}

/// Raises or lowers the selected part. On reaching the end it goes back to the start, without
/// touching the others.
fn step(window: u64, up: bool) {
    let Some((letter, _)) = chosen_part(window) else {
        return;
    };
    forget_typed(window);
    let Some(mut time) = state::<Picker>(window).map(|picker| picker.time) else {
        return;
    };
    if letter == b't' {
        time[4] = (time[4] + 12) % 24;
        change(window, time);
        return;
    }
    let Some((at, low, high)) = bounds(&time, letter) else {
        return;
    };
    // Skips what the program's limits do not allow.
    for _ in low..=high {
        let value = time[at] as i32 + if up { 1 } else { -1 };
        time[at] = match value {
            _ if value > high => low,
            _ if value < low => high,
            _ => value,
        } as u16;
        if change(window, fitted(time)) {
            break;
        }
    }
}

fn set_edge(window: u64, last: bool) {
    if let Some((letter, _)) = chosen_part(window)
        && let Some(mut time) = state::<Picker>(window).map(|picker| picker.time)
        && let Some((at, low, high)) = bounds(&time, letter)
    {
        forget_typed(window);
        time[at] = if last { high } else { low } as u16;
        change(window, fitted(time));
    }
}

fn forget_typed(window: u64) {
    if let Some(picker) = state::<Picker>(window)
        && !picker.typed.is_empty()
    {
        picker.typed.clear();
        redraw(window);
    }
}

/// What was typed becomes the value of the part, if it is valid.
fn accept_typed(window: u64) {
    let Some((letter, _)) = chosen_part(window) else {
        return;
    };
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    let digits = core::mem::take(&mut picker.typed);
    if digits.is_empty() {
        return;
    }
    redraw(window);
    let value = digits
        .iter()
        .fold(0, |value, digit| value * 10 + (digit - b'0') as i32);
    let mut time = picker.time;
    let value = match letter {
        // With two digits, of the corresponding century.
        b'y' if digits.len() <= 2 => value + if value < 50 { 2000 } else { 1900 },
        // Twelve is zero, and the morning or afternoon stays.
        b'h' if value <= 12 => value % 12 + if time[4] >= 12 { 12 } else { 0 },
        _ => value,
    };
    if let Some((at, low, high)) = bounds(&time, letter)
        && (low..=high).contains(&value)
    {
        time[at] = value as u16;
        change(window, fitted(time));
    }
}

/// Moves to another of the parts that can be changed. With the check box, to it as well.
fn move_part(window: u64, forward: bool) {
    accept_typed(window);
    let has_check = style_of(window) & style::CHECK != 0;
    let mut stops: Vec<usize> = if has_check {
        alloc::vec![CHECK]
    } else {
        Vec::new()
    };
    let parts = parts(window);
    stops.extend((0..parts.len()).filter(|&at| parts[at].is_editable()));
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    if stops.is_empty() {
        return;
    }
    let count = stops.len();
    let now = stops.iter().position(|&stop| stop == picker.part);
    let next = match (now, forward) {
        (None, _) => 0,
        (Some(at), true) => (at + 1) % count,
        (Some(at), false) => (at + count - 1) % count,
    };
    picker.part = stops[next];
    redraw(window);
}

fn type_digit(window: u64, digit: u8) {
    let Some((letter, count)) = chosen_part(window) else {
        return;
    };
    if letter == b't' || letter == b'X' {
        return;
    }
    let most = match letter {
        b'y' if count > 2 => 4,
        _ => 2,
    };
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    if !picker.has_time {
        return;
    }
    picker.typed.push(digit);
    let is_full = picker.typed.len() >= most;
    redraw(window);
    if is_full {
        accept_typed(window);
    }
}

fn toggle_check(window: u64) {
    if let Some(picker) = state::<Picker>(window) {
        picker.has_time = !picker.has_time;
        redraw(window);
        tell_change(window);
    }
}

// The calendar.

/// Opens it and waits for a day to be chosen or for a press elsewhere.
fn open(window: u64) {
    const REMOVE: u32 = 1;
    const EX_STYLE: u32 = ws::EX_TOPMOST | ws::EX_TOOL | ws::EX_NO_ACTIVATE;
    accept_typed(window);
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    if picker.calendar != 0 || style_of(window) & style::ARROWS != 0 {
        return;
    }
    picker.is_closing = false;
    let style = ws::POPUP | ws::BORDER | picker.calendar_style;
    let calendar = create(
        "SysMonthCal32",
        &[],
        (EX_STYLE, style),
        Rect::default(),
        window,
        0,
    );
    if calendar == 0 {
        return;
    }
    crate::calendar::set_target(calendar, window);
    picker.calendar = calendar;
    let font = match picker.calendar_font {
        0 => picker.font,
        font => font,
    };
    send(calendar, wm::SET_FONT, font, 0);
    for (at, color) in picker.colors.iter().enumerate() {
        if let Some(color) = color {
            send(calendar, mcm::SET_COLOR, at as u64, *color as u64);
        }
    }
    set_calendar_limits(window);
    if let Some(picker) = state::<Picker>(window) {
        let time = picker.time;
        send(calendar, mcm::SET_CURRENT, 0, &raw const time as u64);
    }
    let mut size = Rect::default();
    send(calendar, mcm::GET_MINIMUM, 0, &raw mut size as u64);
    let today = send(calendar, mcm::GET_TODAY_WIDTH, 0, 0) as i32 + 10;
    size.right = size.right.max(today);
    put_calendar(window, calendar, &size);
    redraw(window);
    notify_with(window, dtn::OPENED, &mut Header::default());

    // As in a menu: the keys belong to the calendar and pressing outside closes it.
    let old = state::<Picker>(window).map(|picker| (picker.time, picker.has_time));
    let mut message = Message::default();
    let is_open = || {
        // SAFETY: it only queries the window.
        let exists = unsafe { IsWindow(calendar) != 0 && IsWindow(window) != 0 };
        exists && has_focus(window) && state::<Picker>(window).is_some_and(|own| !own.is_closing)
    };
    while is_open() {
        // SAFETY: the pointers are valid during each call.
        unsafe {
            if PeekMessageW(&mut message, 0, 0, 0, REMOVE) == 0 {
                WaitMessage();
                continue;
            }
            match message.message {
                wm::QUIT => {
                    PostQuitMessage(message.wparam as i32);
                    break;
                }
                wm::KEY_DOWN | SYSTEM_KEY_DOWN if message.window == window => {
                    match message.wparam {
                        key::ESCAPE => {
                            if let Some((time, _)) = old {
                                change(window, time);
                            }
                            break;
                        }
                        F4 | key::RETURN => break,
                        key::UP | key::DOWN if message.message == SYSTEM_KEY_DOWN => break,
                        _ => {
                            send(calendar, wm::KEY_DOWN, message.wparam, message.lparam);
                        }
                    }
                    continue;
                }
                wm::LEFT_DOWN | wm::RIGHT_DOWN | wm::LEFT_DOUBLE | wm::NC_LEFT_DOWN
                    if message.window != calendar =>
                {
                    let is_own = message.window == window;
                    let (x, y) = (low(message.lparam), high(message.lparam));
                    let on_button = contains(&button_place(window, &client(window)), x, y);
                    // The same arrow closes it, and does not open it again.
                    if !(is_own && on_button) {
                        close(window);
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                    break;
                }
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
    close(window);
}

const SYSTEM_KEY_DOWN: u32 = 0x104;

/// Below the picker or, if it does not fit, above.
fn put_calendar(window: u64, calendar: u64, size: &Rect) {
    const NEAREST: u32 = 2;
    let own = crate::base::place_in(window, 0);
    let mut monitor = Monitor {
        size: size_of::<Monitor>() as u32,
        ..Monitor::default()
    };
    let corner = Point {
        x: own.left,
        y: own.bottom,
    };
    // SAFETY: the pointers are valid.
    unsafe { GetMonitorInfoW(MonitorFromPoint(corner, NEAREST), &mut monitor) };
    let work = monitor.work;
    let left = match style_of(window) & style::RIGHT {
        0 => own.left,
        _ => own.right - size.width(),
    };
    let left = left.min(work.right - size.width()).max(work.left);
    let top = match own.bottom + size.height() <= work.bottom {
        true => own.bottom,
        false => own.top - size.height(),
    };
    // SAFETY: no lleva punteros.
    unsafe {
        SetWindowPos(
            calendar,
            0,
            left,
            top,
            size.width(),
            size.height(),
            swp::NO_ORDER | swp::NO_ACTIVATE | swp::SHOW,
        );
    }
}

fn close(window: u64) {
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    picker.is_closing = true;
    let calendar = core::mem::take(&mut picker.calendar);
    if calendar == 0 {
        return;
    }
    // SAFETY: it is from here.
    unsafe { DestroyWindow(calendar) };
    redraw(window);
    notify_with(window, dtn::CLOSED, &mut Header::default());
}

fn set_calendar_limits(window: u64) {
    let Some(picker) = state::<Picker>(window).filter(|picker| picker.calendar != 0) else {
        return;
    };
    let limits = picker.limits.map(|limit| limit.unwrap_or([0; 8]));
    let which = which_limits(picker) as u64;
    send(
        picker.calendar,
        mcm::SET_RANGE,
        which,
        &raw const limits as u64,
    );
}

fn which_limits(picker: &Picker) -> u32 {
    let below = picker.limits[0].map_or(0, |_| LIMITED_BELOW);
    below | picker.limits[1].map_or(0, |_| LIMITED_ABOVE)
}

/// A notification from the calendar: the chosen day, with the time there was.
fn calendar_told(window: u64, code: i32) {
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    let (calendar, time) = (picker.calendar, picker.time);
    if matches!(code, mcn::CHANGED | mcn::SELECT) {
        let mut day = [0; 8];
        send(calendar, mcm::GET_CURRENT, 0, &raw mut day as u64);
        change(window, with_day(&time, day_in(&day)));
    }
    if code == mcn::SELECT
        && let Some(picker) = state::<Picker>(window)
    {
        picker.is_closing = true;
        // SAFETY: it has no pointers. It wakes whoever is waiting in `open`.
        unsafe { PostMessageW(window, 0, 0, 0) };
    }
}

// Typing the whole date, if the program knows how to read it.

fn start_edit(window: u64) {
    /// `ES_AUTOHSCROLL`.
    const STYLE: u32 = ws::CHILD | ws::VISIBLE | 0x80;
    const SELECT: u32 = 0xB1;
    accept_typed(window);
    let written: Vec<u16> = parts(window)
        .into_iter()
        .flat_map(|part| part.text)
        .collect();
    let area = client(window);
    let Some(picker) = state::<Picker>(window).filter(|picker| picker.edit == 0) else {
        return;
    };
    let height = line_height(picker.font).min(area.height() - 2);
    let top = (area.height() - height) / 2;
    let right = match button_place(window, &area) {
        button if button.is_empty() => area.right - ARROWS_WIDTH - 2,
        button => button.left - 1,
    };
    let left = check_place(window, &area).right + 4;
    let place = Rect::new(left, top, right, top + height);
    let edit = create("Edit", &written, (0, STYLE), place, window, 0);
    picker.edit = edit;
    send(edit, wm::SET_FONT, picker.font, 0);
    // SAFETY: the function is ours, and the picker outlives the box.
    unsafe {
        SetWindowSubclass(edit, Some(watch_edit), 0, window);
        SetFocus(edit);
    }
    send(edit, SELECT, 0, -1i64 as u64);
}

fn end_edit(window: u64, accept: bool) {
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    let edit = core::mem::take(&mut picker.edit);
    if edit == 0 {
        return;
    }
    let text = window_text(edit);
    let (time, has_time) = (picker.time, picker.has_time);
    // SAFETY: it is from here.
    unsafe { DestroyWindow(edit) };
    if accept {
        let narrow = is_narrow(window);
        let given = Given::new(&text, narrow);
        let mut written = Written {
            header: Header::default(),
            text: given.address(),
            time,
            flags: if has_time { VALID } else { NONE },
        };
        notify_with(window, either(dtn::WRITTEN, narrow), &mut written);
        if written.flags == VALID {
            change(window, written.time);
        }
    }
    redraw(window);
}

unsafe extern "system" fn watch_edit(
    edit: u64,
    message: u32,
    w: u64,
    l: u64,
    _: u64,
    window: u64,
) -> u64 {
    match message {
        wm::KEY_DOWN if w == key::RETURN || w == key::ESCAPE => {
            end_edit(window, w == key::RETURN);
            // SAFETY: no lleva punteros.
            unsafe { SetFocus(window) };
            0
        }
        wm::CHAR if w == key::RETURN || w == key::ESCAPE => 0,
        wm::KILL_FOCUS => {
            let result = unsafe { DefSubclassProc(edit, message, w, l) };
            end_edit(window, true);
            result
        }
        // All the keys.
        wm::GET_DIALOG_CODE => 0x85,
        _ => unsafe { DefSubclassProc(edit, message, w, l) },
    }
}

/// A key in a piece of the program's.
fn tell_key(window: u64, key: u64, count: usize) {
    let Some(time) = state::<Picker>(window).map(|picker| picker.time) else {
        return;
    };
    let narrow = is_narrow(window);
    let pattern = Given::new(&alloc::vec![b'X' as u16; count], narrow);
    let mut pressed = Pressed {
        header: Header::default(),
        key: key as i32,
        pattern: pattern.address(),
        time,
    };
    notify_with(window, either(dtn::KEY, narrow), &mut pressed);
    change(window, pressed.time);
}

fn press_key(window: u64, key: u64) {
    if key == F4 {
        return open(window);
    }
    if key == F2 && style_of(window) & style::CAN_PARSE != 0 {
        return start_edit(window);
    }
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    if matches!(key, key::LEFT | key::RIGHT) {
        return move_part(window, key == key::RIGHT);
    }
    if !picker.has_time || picker.part == CHECK {
        return;
    }
    if let Some((b'X', count)) = chosen_part(window) {
        return tell_key(window, key, count);
    }
    match key {
        key::UP | key::ADD => step(window, true),
        key::DOWN | key::SUBTRACT => step(window, false),
        key::HOME => set_edge(window, false),
        key::END => set_edge(window, true),
        _ => {}
    }
}

fn press_char(window: u64, unit: u64) {
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    match unit {
        key::SPACE if picker.part == CHECK => toggle_check(window),
        0x30..=0x39 => type_digit(window, unit as u8),
        _ => {
            // The letter for morning or the one for afternoon.
            let Some((b't', _)) = chosen_part(window) else {
                return;
            };
            let same = |kind: u32| {
                let first = dates::info(kind).first().copied();
                crate::base::lower(&[unit as u16]) == crate::base::lower(first.as_slice())
            };
            let (morning, afternoon) = (same(locale::MORNING), same(locale::AFTERNOON));
            if morning != afternoon
                && let Some(mut time) = state::<Picker>(window).map(|picker| picker.time)
            {
                time[4] = time[4] % 12 + if afternoon { 12 } else { 0 };
                change(window, time);
            }
        }
    }
}

fn press(window: u64, x: i32, y: i32) {
    let area = client(window);
    // SAFETY: no lleva punteros.
    unsafe { SetFocus(window) };
    accept_typed(window);
    if contains(&check_place(window, &area), x, y) {
        if let Some(picker) = state::<Picker>(window) {
            picker.part = CHECK;
        }
        return toggle_check(window);
    }
    if contains(&button_place(window, &area), x, y) {
        return open(window);
    }
    let parts = parts(window);
    // Between two parts, the nearest.
    let distance = |part: &Part| (part.area.left - x).max(x - part.area.right).max(0);
    let near = (0..parts.len())
        .filter(|&at| parts[at].is_editable())
        .min_by_key(|&at| distance(&parts[at]));
    if let Some(picker) = state::<Picker>(window)
        && let Some(near) = near
        && picker.has_time
    {
        picker.part = near;
        redraw(window);
    }
}

fn ideal(window: u64) -> Point {
    let font = state::<Picker>(window).map_or(0, |picker| picker.font);
    let right = parts(window).last().map_or(0, |part| part.area.right);
    let button = match style_of(window) & style::ARROWS {
        0 => BUTTON,
        _ => ARROWS_WIDTH,
    };
    Point {
        x: right + 8 + button,
        y: line_height(font) + 7,
    }
}

fn arrange(window: u64) {
    if let Some(arrows) = state::<Picker>(window).map(|picker| picker.arrows)
        && arrows != 0
    {
        let area = client(window);
        let left = area.right - ARROWS_WIDTH - 1;
        place(arrows, &Rect::new(left, 1, area.right - 1, area.bottom - 1));
    }
}

impl Control for Picker {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            time: dates::now(),
            has_time: true,
            limits: [None; 2],
            pattern: None,
            font: 0,
            calendar_font: 0,
            calendar_style: 0,
            colors: [None; 6],
            part: 0,
            typed: Vec::new(),
            calendar: 0,
            arrows: 0,
            edit: 0,
            is_hot: false,
            is_closing: false,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        const SYSTEM_CHAR: u32 = 0x106;
        let Some(picker) = state::<Self>(window) else {
            return 0;
        };
        match message {
            wm::CREATE => {
                if style_of(window) & style::ARROWS != 0 {
                    const STYLE: u32 = ws::CHILD | ws::VISIBLE;
                    let area = Rect::default();
                    let arrows = create("msctls_updown32", &[], (0, STYLE), area, window, 1);
                    // It stays in the middle, to always be able to go both ways.
                    send(arrows, udm::SET_RANGE_32, 0, 100);
                    send(arrows, udm::SET_POSITION_32, 0, 50);
                    picker.arrows = arrows;
                    arrange(window);
                }
                select_first(window);
                0
            }
            wm::DESTROY => {
                close(window);
                0
            }
            dtm::GET_TIME => {
                // SAFETY: it is a date, or nothing.
                if let Some(target) = unsafe { (l as *mut SystemTime).as_mut() }
                    && picker.has_time
                {
                    *target = picker.time;
                }
                if picker.has_time {
                    VALID as u64
                } else {
                    NONE as u64
                }
            }
            dtm::SET_TIME => {
                if w as u32 == NONE {
                    // Without a check box, there is always a date.
                    if style_of(window) & style::CHECK == 0 {
                        return 0;
                    }
                    picker.has_time = false;
                    redraw(window);
                    return 1;
                }
                // SAFETY: it is a date, or nothing.
                let Some(time) = (unsafe { (l as *const SystemTime).as_ref() }).copied() else {
                    return 0;
                };
                if !dates::is_valid(&time)
                    || !(FIRST_DAY..=LAST_DAY).contains(&day_in(&time))
                    || !picker.is_allowed(&time)
                {
                    return 0;
                }
                picker.time = with_day(&time, day_in(&time));
                picker.has_time = true;
                picker.typed.clear();
                redraw(window);
                1
            }
            dtm::GET_RANGE => {
                // SAFETY: they are two dates, or nothing.
                if let Some(target) = unsafe { (l as *mut [SystemTime; 2]).as_mut() } {
                    *target = picker.limits.map(|limit| limit.unwrap_or([0; 8]));
                }
                which_limits(picker) as u64
            }
            dtm::SET_RANGE => {
                // SAFETY: they are two dates.
                let Some(limits) = (unsafe { read_range(w as u32, l) }) else {
                    return 0;
                };
                picker.limits = limits;
                if !picker.is_allowed(&picker.time) {
                    let [below, above] = limits;
                    let time = &picker.time;
                    let is_early = below.is_some_and(|low| day_in(time) <= day_in(&low));
                    if let Some(limit) = if is_early { below } else { above } {
                        picker.time = with_day(&limit, day_in(&limit));
                    }
                }
                set_calendar_limits(window);
                redraw(window);
                1
            }
            dtm::SET_FORMAT | dtm::SET_FORMAT_NARROW => {
                let narrow = message == dtm::SET_FORMAT_NARROW;
                // SAFETY: it is a text, or nothing for that of the style.
                let pattern = unsafe { read_text(l, narrow) };
                picker.pattern = (!pattern.is_empty()).then_some(pattern);
                picker.typed.clear();
                select_first(window);
                redraw(window);
                1
            }
            dtm::SET_COLOR | dtm::GET_COLOR => {
                let calendar = picker.calendar;
                let Some(color) = picker.colors.get_mut(w as usize) else {
                    return -1i64 as u64;
                };
                let usual = [
                    theme::window(),
                    theme::text(),
                    theme::window(),
                    theme::text(),
                    theme::window(),
                    theme::text_faint(),
                ];
                let old = color.unwrap_or(usual[w as usize]);
                if message == dtm::SET_COLOR {
                    *color = Some(l as u32);
                    if calendar != 0 {
                        send(calendar, mcm::SET_COLOR, w, l);
                    }
                }
                old as u64
            }
            dtm::GET_CALENDAR => picker.calendar,
            dtm::SET_CALENDAR_FONT => {
                picker.calendar_font = w;
                if picker.calendar != 0 {
                    send(picker.calendar, wm::SET_FONT, w, l);
                }
                0
            }
            dtm::GET_CALENDAR_FONT => picker.calendar_font,
            dtm::SET_CALENDAR_STYLE => {
                core::mem::replace(&mut picker.calendar_style, l as u32) as u64
            }
            dtm::GET_CALENDAR_STYLE => picker.calendar_style as u64,
            dtm::CLOSE_CALENDAR => {
                close(window);
                0
            }
            dtm::GET_INFO => {
                const CHECKED: u32 = 0x10;
                const PRESSED: u32 = 8;
                const INVISIBLE: u32 = 0x8000;
                let area = client(window);
                // SAFETY: it is a `DATETIMEPICKERINFO`, or nothing.
                let info = unsafe { (l as *mut Info).as_mut() };
                let Some(info) = info.filter(|info| info.size == size_of::<Info>() as u32) else {
                    return 0;
                };
                let has_check = style_of(window) & style::CHECK != 0;
                let has_button = style_of(window) & style::ARROWS == 0;
                *info = Info {
                    size: info.size,
                    check: check_place(window, &area),
                    check_state: match (has_check, picker.has_time) {
                        (false, _) => INVISIBLE,
                        (true, true) => CHECKED,
                        (true, false) => 0,
                    },
                    button: button_place(window, &area),
                    button_state: match (has_button, picker.calendar != 0) {
                        (false, _) => INVISIBLE,
                        (true, true) => PRESSED,
                        (true, false) => 0,
                    },
                    edit: picker.edit,
                    arrows: picker.arrows,
                    calendar: picker.calendar,
                };
                0
            }
            dtm::GET_IDEAL => {
                // SAFETY: it is a size, or nothing.
                match unsafe { (l as *mut Point).as_mut() } {
                    Some(target) => {
                        *target = ideal(window);
                        1
                    }
                    None => 0,
                }
            }
            wm::NOTIFY => {
                const STEPPED: i32 = -722;
                // SAFETY: all notifications start with the header.
                let header = unsafe { *(l as *const Header) };
                if header.window == picker.arrows && header.code == STEPPED {
                    // SAFETY: it is an `NMUPDOWN`: after the header, where it is and how much.
                    let delta = unsafe { *((l as usize + size_of::<Header>() + 4) as *const i32) };
                    // SAFETY: no lleva punteros.
                    unsafe { SetFocus(window) };
                    step(window, delta > 0);
                    return 1;
                }
                if header.window == picker.calendar {
                    calendar_told(window, header.code);
                }
                0
            }
            wm::KEY_DOWN => {
                press_key(window, w);
                0
            }
            SYSTEM_KEY_DOWN if w == key::DOWN => {
                open(window);
                0
            }
            wm::CHAR => {
                press_char(window, w);
                0
            }
            SYSTEM_CHAR => 0,
            wm::LEFT_DOWN => {
                press(window, low(l), high(l));
                0
            }
            wm::WHEEL => {
                if has_focus(window) && picker.has_time && picker.part != CHECK {
                    step(window, high(w) > 0);
                }
                0
            }
            wm::MOUSE_MOVE => {
                if !picker.is_hot {
                    picker.is_hot = true;
                    crate::base::watch_leave(window);
                    redraw(window);
                }
                0
            }
            wm::MOUSE_LEAVE => {
                picker.is_hot = false;
                redraw(window);
                0
            }
            wm::SET_FOCUS => {
                redraw(window);
                notify_with(window, crate::base::nm::FOCUS, &mut Header::default());
                0
            }
            wm::KILL_FOCUS => {
                accept_typed(window);
                redraw(window);
                notify_with(window, crate::base::nm::NO_FOCUS, &mut Header::default());
                0
            }
            wm::SET_FONT => {
                picker.font = w;
                redraw(window);
                0
            }
            wm::GET_FONT => picker.font,
            wm::SIZE => {
                arrange(window);
                redraw(window);
                0
            }
            wm::ENABLE => {
                if picker.arrows != 0 {
                    // SAFETY: it is from here.
                    unsafe { EnableWindow(picker.arrows, w as i32) };
                }
                redraw(window);
                0
            }
            // The arrows and the letters.
            wm::GET_DIALOG_CODE => 0x81,
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                let font = picker.font;
                // Asks the program, which must not find the drawing half done.
                let parts = parts(window);
                paint(window, w, font, |context, area, _| {
                    draw(window, context, area, &parts);
                });
                0
            }
            _ => shared(window, message, w, l),
        }
    }
}

/// Starts at the first part that can be changed.
fn select_first(window: u64) {
    let first = parts(window).iter().position(Part::is_editable);
    if let Some(picker) = state::<Picker>(window) {
        picker.part = first.unwrap_or(0);
    }
}

fn draw(window: u64, context: u64, area: &Rect, parts: &[Part]) {
    let Some(picker) = state::<Picker>(window) else {
        return;
    };
    let (enabled, focused) = (is_enabled(window), has_focus(window));
    let is_open = picker.calendar != 0;
    let (back, border) = match enabled {
        true if focused || is_open => (theme::window(), theme::accent()),
        true if picker.is_hot => (theme::window(), theme::text()),
        true => (theme::window(), theme::tip_border()),
        false => (theme::face(), theme::edge()),
    };
    fill(context, area, back);
    frame(context, area, border);
    let button = button_place(window, area);
    let check = check_place(window, area);
    if !check.is_empty() {
        check_box(
            context,
            &check,
            picker.has_time,
            focused && picker.part == CHECK,
        );
    }
    let plain = match enabled && picker.has_time {
        true => theme::text(),
        false => theme::text_faint(),
    };
    let right = match button.is_empty() {
        true => area.right - ARROWS_WIDTH - 1,
        false => button.left,
    };
    let inside = Rect::new(1, 1, right, area.bottom - 1);
    crate::draw::clipped(context, &inside, || {
        const OPTIONS: u32 = format::MIDDLE | format::ONE_LINE | format::NO_PREFIX;
        for (at, part) in parts.iter().enumerate() {
            let is_chosen = focused && picker.has_time && picker.part == at && !is_open;
            let mut color = plain;
            if is_chosen {
                let height = line_height(picker.font);
                let top = (area.height() - height) / 2;
                let mark = Rect::new(part.area.left, top, part.area.right, top + height);
                fill(context, &mark, theme::accent());
                color = theme::accent_text();
            }
            text(context, &part.text, &part.area, OPTIONS, color);
        }
    });
    if !button.is_empty() {
        if is_open {
            fill(context, &button, theme::pressed());
        }
        let color = match enabled {
            true => theme::arrow(),
            false => theme::text_faint(),
        };
        chevron(context, &button, Direction::Down, 4, color);
    }
}
