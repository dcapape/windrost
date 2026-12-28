//! `tooltips_class32`: tooltips that appear when the mouse is left still over something.
//!
//! Balloons appear as an ordinary tooltip with its title, without the tail.

use crate::base::{
    Control, Header as Notice, contains, create, dispatch, from_screen, give_text, read_text,
    redraw, send, set_style, shared, state, style_of, to_screen,
};
use crate::draw::{DEFAULT_COLOR, fill, format, frame, line_height, measuring, paint, text, theme};
use crate::native::*;
use crate::subclass::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use alloc::vec::Vec;

mod style {
    pub const ALWAYS: u32 = 0x1;
    pub const NO_PREFIX: u32 = 0x2;
    pub const BALLOON: u32 = 0x40;
}

mod flag {
    pub const ID_IS_WINDOW: u32 = 0x1;
    pub const CENTERED: u32 = 0x2;
    pub const SUBCLASS: u32 = 0x10;
    pub const TRACK: u32 = 0x20;
    pub const ABSOLUTE: u32 = 0x80;
    /// The text given by the program is valid forever.
    pub const KEEP: u32 = 0x8000;
}

mod ttm {
    pub const ACTIVATE: u32 = 0x401;
    pub const SET_DELAY: u32 = 0x403;
    pub const ADD_A: u32 = 0x404;
    pub const REMOVE_A: u32 = 0x405;
    pub const SET_AREA_A: u32 = 0x406;
    pub const RELAY: u32 = 0x407;
    pub const TOOL_A: u32 = 0x408;
    pub const SET_TOOL_A: u32 = 0x409;
    pub const HIT_TEST_A: u32 = 0x40A;
    pub const TEXT_A: u32 = 0x40B;
    pub const UPDATE_TEXT_A: u32 = 0x40C;
    pub const COUNT: u32 = 0x40D;
    pub const TOOL_AT_A: u32 = 0x40E;
    pub const CURRENT_A: u32 = 0x40F;
    pub const WINDOW_AT: u32 = 0x410;
    pub const TRACK: u32 = 0x411;
    pub const TRACK_POSITION: u32 = 0x412;
    pub const SET_BACK_COLOR: u32 = 0x413;
    pub const SET_TEXT_COLOR: u32 = 0x414;
    pub const DELAY: u32 = 0x415;
    pub const BACK_COLOR: u32 = 0x416;
    pub const TEXT_COLOR: u32 = 0x417;
    pub const SET_WIDTH: u32 = 0x418;
    pub const WIDTH: u32 = 0x419;
    pub const SET_MARGIN: u32 = 0x41A;
    pub const MARGIN: u32 = 0x41B;
    pub const POP: u32 = 0x41C;
    pub const UPDATE: u32 = 0x41D;
    pub const SIZE: u32 = 0x41E;
    pub const ADJUST: u32 = 0x41F;
    pub const SET_TITLE_A: u32 = 0x420;
    pub const SET_TITLE_W: u32 = 0x421;
    pub const POP_UP: u32 = 0x422;
    pub const ADD_W: u32 = 0x432;
    pub const REMOVE_W: u32 = 0x433;
    pub const SET_AREA_W: u32 = 0x434;
    pub const TOOL_W: u32 = 0x435;
    pub const SET_TOOL_W: u32 = 0x436;
    pub const HIT_TEST_W: u32 = 0x437;
    pub const TEXT_W: u32 = 0x438;
    pub const UPDATE_TEXT_W: u32 = 0x439;
    pub const TOOL_AT_W: u32 = 0x43A;
    pub const CURRENT_W: u32 = 0x43B;
}

pub mod ttn {
    pub const SHOW: i32 = -521;
    pub const POP: i32 = -522;
    pub const GET_INFO_A: i32 = -520;
    pub const GET_INFO_W: i32 = -530;
}

/// `TOOLINFO`. The last two fields are not in all versions.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Raw {
    size: u32,
    flags: u32,
    window: u64,
    id: u64,
    area: Rect,
    instance: u64,
    text: u64,
    data: u64,
}

enum Text {
    Own(Vec<u16>),
    Ask,
}

struct Tool {
    flags: u32,
    window: u64,
    id: u64,
    area: Rect,
    text: Text,
    data: u64,
}

pub struct Tip {
    tools: Vec<Tool>,
    is_active: bool,
    font: u64,
    /// The wait before appearing, before moving to another and before going away.
    initial: u32,
    again: u32,
    stay: u32,
    width: i32,
    margin: Rect,
    back: u32,
    text_color: u32,
    title: Vec<u16>,
    icon: u64,
    /// The one under the mouse, and the one being shown.
    under: Option<usize>,
    shown: Option<usize>,
    text: Vec<u16>,
    /// Where the mouse was the last time, and when the last one was removed.
    at: Point,
    popped: u32,
    track: Point,
    /// A button has been pressed: it does not appear until the mouse moves elsewhere.
    is_quiet: bool,
}

mod timer {
    pub const SHOW: u64 = 1;
    pub const HIDE: u64 = 2;
    pub const WATCH: u64 = 3;
}

const PAD_X: i32 = 6;
const PAD_Y: i32 = 3;
const TITLE_GAP: i32 = 5;

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Tip>(window, message, w, l) }
}

fn tip<'a>(window: u64) -> Option<&'a mut Tip> {
    state::<Tip>(window)
}

// For the other controls.

/// The tooltips of a control.
pub fn create_for(owner: u64) -> u64 {
    let style = (0, ws::POPUP | style::ALWAYS | style::NO_PREFIX);
    create("tooltips_class32", &[], style, Rect::default(), owner, 0)
}

fn raw_for(window: u64, id: u64) -> Raw {
    Raw {
        size: size_of::<Raw>() as u32,
        window,
        id,
        text: u64::MAX,
        ..Raw::default()
    }
}

/// Adds an area that asks for its text.
pub fn add(tip: u64, window: u64, id: u64) {
    let raw = raw_for(window, id);
    send(tip, ttm::ADD_W, 0, &raw const raw as u64);
}

pub fn remove(tip: u64, window: u64, id: u64) {
    let raw = raw_for(window, id);
    send(tip, ttm::REMOVE_W, 0, &raw const raw as u64);
}

pub fn set_area(tip: u64, window: u64, id: u64, area: &Rect) {
    let raw = Raw {
        area: *area,
        ..raw_for(window, id)
    };
    send(tip, ttm::SET_AREA_W, 0, &raw const raw as u64);
}

/// Tells the tooltips what the mouse does.
pub fn relay(tip: u64, window: u64, message: u32, w: u64, l: u64) {
    if tip == 0 {
        return;
    }
    let at = to_screen(window, low(l), high(l));
    let message = Message {
        window,
        message,
        wparam: w,
        lparam: l,
        x: at.x,
        y: at.y,
        ..Message::default()
    };
    send(tip, ttm::RELAY, 0, &raw const message as u64);
}

// Textos.

fn notify(window: u64, at: usize, code: i32) -> u64 {
    let Some(tool) = tip(window).and_then(|tip| tip.tools.get(at)) else {
        return 0;
    };
    let (target, id) = (tool.window, tool.id);
    let mut header = Notice { window, id, code };
    send(target, wm::NOTIFY, id, &raw mut header as u64)
}

/// The text of an area. If the program gives it, it is asked.
fn text_of(window: u64, at: usize) -> Vec<u16> {
    // `NMTTDISPINFO`: the narrow form has half the space and shifts what goes after it.
    #[repr(C)]
    struct Info<T, const N: usize> {
        header: Notice,
        text: u64,
        own: [T; N],
        instance: u64,
        flags: u32,
        data: u64,
    }
    const ROOM: usize = 80;
    unsafe fn ask<T: Copy>(
        target: u64,
        code: i32,
        blank: T,
        tool: &Asked,
    ) -> (u64, u64, u32, Vec<u16>) {
        let mut info = Info {
            header: Notice {
                window: tool.tip,
                id: tool.id,
                code,
            },
            text: 0,
            own: [blank; ROOM],
            instance: 0,
            flags: tool.flags,
            data: tool.data,
        };
        info.text = info.own.as_ptr() as u64;
        send(target, wm::NOTIFY, tool.id, &raw mut info as u64);
        let is_narrow = code == ttn::GET_INFO_A;
        // SAFETY: the program leaves a text in what it is given or changes the pointer.
        let text = unsafe { read_given(info.text, info.instance, is_narrow) };
        (info.text, info.instance, info.flags, text)
    }
    struct Asked {
        tip: u64,
        id: u64,
        flags: u32,
        data: u64,
    }
    let Some(tool) = tip(window).and_then(|tip| tip.tools.get(at)) else {
        return Vec::new();
    };
    if let Text::Own(text) = &tool.text {
        return text.clone();
    }
    let asked = Asked {
        tip: window,
        id: tool.id,
        flags: tool.flags,
        data: tool.data,
    };
    let target = tool.window;
    let is_wide = crate::base::wants_wide(window, target);
    // SAFETY: each form is the one it has said it understands.
    let (_, _, flags, text) = unsafe {
        match is_wide {
            true => ask(target, ttn::GET_INFO_W, 0u16, &asked),
            false => ask(target, ttn::GET_INFO_A, 0u8, &asked),
        }
    };
    if flags & flag::KEEP != 0
        && let Some(tool) = tip(window).and_then(|tip| tip.tools.get_mut(at))
    {
        tool.text = Text::Own(text.clone());
    }
    text
}

/// A text, or the number of one that is in a program.
unsafe fn read_given(given: u64, instance: u64, is_narrow: bool) -> Vec<u16> {
    const NUMBERS: u64 = 0x1_0000;
    if given != 0 && given < NUMBERS {
        let mut text = alloc::vec![0u16; 512];
        let room = text.len() as i32;
        let count = unsafe { LoadStringW(instance, given as u32, text.as_mut_ptr(), room) };
        text.truncate(count.max(0) as usize);
        return text;
    }
    unsafe { read_text(given, is_narrow) }
}

impl Text {
    unsafe fn read(raw: &Raw, is_narrow: bool) -> Self {
        match raw.text {
            u64::MAX => Self::Ask,
            text => Self::Own(unsafe { read_given(text, raw.instance, is_narrow) }),
        }
    }
}

impl Tip {
    fn find(&self, window: u64, id: u64) -> Option<usize> {
        self.tools
            .iter()
            .position(|tool| tool.window == window && tool.id == id)
    }

    /// The area at a point of a window.
    fn tool_at(&self, window: u64, at: Point) -> Option<usize> {
        self.tools.iter().position(|tool| {
            if tool.flags & flag::ID_IS_WINDOW != 0 {
                return tool.id == window;
            }
            tool.window == window && contains(&tool.area, at.x, at.y)
        })
    }
}

// Showing and removing.

/// The space the text takes up inside, with its title.
fn inner_size(found: &Tip, style: u32) -> Point {
    let prefix = match style & style::NO_PREFIX {
        0 => 0,
        _ => format::NO_PREFIX,
    };
    let mut size = Point::default();
    measuring(found.font, |context| {
        let mut area = Rect::default();
        let wrap = match found.width {
            width if width > 0 => {
                area.right = width;
                format::WRAP
            }
            _ => 0,
        };
        // Without a maximum width, line breaks do not count.
        let one = if found.width < 0 { format::ONE_LINE } else { 0 };
        const TABS: u32 = 0x40;
        // SAFETY: the length is that of the text.
        unsafe {
            DrawTextW(
                context,
                found.text.as_ptr(),
                found.text.len() as i32,
                &mut area,
                format::MEASURE | TABS | prefix | wrap | one,
            )
        };
        size = Point {
            x: area.width(),
            y: area.height(),
        };
    });
    if !found.title.is_empty() {
        const ICON: i32 = 16;
        let bold = crate::tree::bold_of(found.font);
        let icon = if found.icon != 0 { ICON + TITLE_GAP } else { 0 };
        let width = measuring(bold, |context| {
            crate::draw::measure(context, &found.title).x
        });
        // SAFETY: it has just been created.
        unsafe { DeleteObject(bold) };
        size.x = size.x.max(width + icon);
        size.y += line_height(found.font).max(if icon > 0 { ICON } else { 0 }) + TITLE_GAP;
    }
    size
}

/// Margins between the text and the window.
fn margins(found: &Tip, style: u32) -> Rect {
    let more = if style & style::BALLOON != 0 { 5 } else { 0 };
    Rect::new(
        PAD_X + more + found.margin.left,
        PAD_Y + more + found.margin.top,
        PAD_X + more + found.margin.right,
        PAD_Y + more + found.margin.bottom,
    )
}

/// The screen a point is on, without the taskbar.
fn screen_at(at: Point) -> Rect {
    const NEAREST: u32 = 2;
    let mut monitor = Monitor {
        size: size_of::<Monitor>() as u32,
        ..Monitor::default()
    };
    // SAFETY: the pointer is valid.
    unsafe { GetMonitorInfoW(MonitorFromPoint(at, NEAREST), &mut monitor) };
    monitor.whole
}

fn show(window: u64, at: usize) {
    const BELOW_POINTER: i32 = 20;
    const TOPMOST: u64 = u64::MAX;
    let text = text_of(window, at);
    if text.is_empty() {
        pop(window);
        return;
    }
    let style = style_of(window);
    let Some(found) = tip(window) else {
        return;
    };
    if at >= found.tools.len() {
        return;
    }
    found.text = text;
    found.shown = Some(at);
    let (inner, edges) = (inner_size(found, style), margins(found, style));
    let size = Point {
        x: inner.x + edges.left + edges.right,
        y: inner.y + edges.top + edges.bottom,
    };
    let tool = &found.tools[at];
    let is_tracked = tool.flags & flag::TRACK != 0;
    let mut pointer = Point::default();
    // SAFETY: the pointer is valid.
    unsafe { GetCursorPos(&mut pointer) };
    let mut target = if is_tracked {
        found.track
    } else {
        Point {
            x: pointer.x,
            y: pointer.y + BELOW_POINTER,
        }
    };
    if tool.flags & flag::CENTERED != 0 && !is_tracked {
        let area = match tool.flags & flag::ID_IS_WINDOW {
            0 => {
                let corner = to_screen(tool.window, tool.area.left, tool.area.top);
                Rect::sized(corner.x, corner.y, tool.area.width(), tool.area.height())
            }
            _ => crate::base::place_in(tool.id, 0),
        };
        target = Point {
            x: (area.left + area.right - size.x) / 2,
            y: area.bottom + 1,
        };
    } else if style & style::BALLOON != 0 && tool.flags & flag::ABSOLUTE == 0 {
        let from = if is_tracked { found.track } else { pointer };
        target = Point {
            x: from.x - size.x / 8,
            y: from.y - size.y - 4,
        };
    }
    if tool.flags & flag::ABSOLUTE == 0 {
        let screen = screen_at(pointer);
        target.x = target.x.min(screen.right - size.x).max(screen.left);
        if target.y + size.y > screen.bottom {
            target.y = (pointer.y - size.y - 2).max(screen.top);
        }
        target.y = target.y.max(screen.top);
    }
    let stay = found.stay;
    // SAFETY: it is a window from here.
    unsafe {
        const PLACE: u32 = swp::NO_ACTIVATE;
        SetWindowPos(window, TOPMOST, target.x, target.y, size.x, size.y, PLACE);
        // The program may have put it somewhere else.
        let is_placed = notify(window, at, ttn::SHOW) != 0;
        let keep = if is_placed { swp::NO_MOVE } else { 0 };
        let flags = swp::NO_ACTIVATE | swp::SHOW | swp::NO_SIZE | keep;
        SetWindowPos(window, TOPMOST, target.x, target.y, 0, 0, flags);
        redraw(window);
        KillTimer(window, timer::SHOW);
        if !is_tracked {
            SetTimer(window, timer::HIDE, stay, 0);
        }
    }
}

fn pop(window: u64) {
    let Some(found) = tip(window) else {
        return;
    };
    // SAFETY: it is a window from here.
    unsafe {
        KillTimer(window, timer::SHOW);
        KillTimer(window, timer::HIDE);
    }
    let Some(at) = found.shown.take() else {
        return;
    };
    // SAFETY: it only reads a number and hides one of our windows.
    unsafe {
        found.popped = GetTickCount();
        ShowWindow(window, 0);
    }
    notify(window, at, ttn::POP);
}

/// What the mouse does in the windows with areas.
fn relayed(window: u64, message: &Message) {
    let Some(found) = tip(window) else {
        return;
    };
    match message.message {
        wm::MOUSE_MOVE => {
            let at = Point {
                x: low(message.lparam),
                y: high(message.lparam),
            };
            let under = found.tool_at(message.window, at);
            let place = to_screen(message.window, at.x, at.y);
            let has_moved = place != found.at;
            found.at = place;
            let is_tracked = |at: Option<usize>| {
                at.and_then(|at| found.tools.get(at))
                    .is_some_and(|tool| tool.flags & flag::TRACK != 0)
            };
            if is_tracked(found.shown) {
                return;
            }
            if under != found.under {
                found.under = under;
                found.is_quiet = false;
                let recent = {
                    const RECENT_MS: u32 = 300;
                    // SAFETY: it only reads a number.
                    let now = unsafe { GetTickCount() };
                    found.shown.is_some() || now.wrapping_sub(found.popped) < RECENT_MS
                };
                let wait = if recent { found.again } else { found.initial };
                let is_tracked = is_tracked(under);
                pop(window);
                if under.is_some() && !is_tracked {
                    start(window, wait);
                }
            } else if has_moved && under.is_some() && found.shown.is_none() && !found.is_quiet {
                start(window, found.initial);
            }
        }
        wm::LEFT_DOWN | wm::LEFT_DOUBLE | wm::RIGHT_DOWN | wm::MIDDLE_DOWN | wm::KEY_DOWN => {
            found.is_quiet = true;
            let tracks = found
                .shown
                .and_then(|at| found.tools.get(at))
                .is_some_and(|tool| tool.flags & flag::TRACK != 0);
            if !tracks {
                pop(window);
            }
        }
        _ => {}
    }
}

fn start(window: u64, wait: u32) {
    const WATCH_MS: u32 = 100;
    // SAFETY: the timers belong to this window.
    unsafe {
        SetTimer(window, timer::SHOW, wait, 0);
        SetTimer(window, timer::WATCH, WATCH_MS, 0);
    }
}

fn on_timer(window: u64, id: u64) {
    let Some(found) = tip(window) else {
        return;
    };
    // SAFETY: it is a timer of this window.
    let stop = |id| unsafe { KillTimer(window, id) };
    match id {
        timer::SHOW => {
            stop(id);
            let can_show = found.is_active && !found.is_quiet && found.shown.is_none();
            // SAFETY: it only reads a number.
            let has_program = unsafe { GetActiveWindow() } != 0;
            let is_allowed = has_program || style_of(window) & style::ALWAYS != 0;
            if let (Some(at), true) = (found.under, can_show && is_allowed) {
                show(window, at);
            }
        }
        timer::HIDE => {
            found.is_quiet = true;
            pop(window);
        }
        timer::WATCH => {
            // The mouse may have gone to another window without saying anything.
            let Some(tool) = found.under.and_then(|at| found.tools.get(at)) else {
                stop(id);
                return;
            };
            let mut pointer = Point::default();
            // SAFETY: the pointer is valid.
            let over = unsafe {
                GetCursorPos(&mut pointer);
                WindowFromPoint(pointer)
            };
            let is_inside = match tool.flags & flag::ID_IS_WINDOW {
                0 => {
                    let at = from_screen(tool.window, pointer.x, pointer.y);
                    contains(&tool.area, at.x, at.y) && (over == tool.window || over == window)
                }
                _ => over == tool.id || over == window,
            };
            if !is_inside {
                found.under = None;
                stop(id);
                pop(window);
            }
        }
        _ => {}
    }
}

/// Listens to the messages of a window so as not to ask the program for them.
unsafe extern "system" fn listen(
    window: u64,
    message: u32,
    w: u64,
    l: u64,
    tip: u64,
    _: u64,
) -> u64 {
    match message {
        wm::MOUSE_FIRST..=wm::MIDDLE_DOWN => relay(tip, window, message, w, l),
        wm::KEY_DOWN => relay(tip, window, message, w, 0),
        wm::NC_DESTROY => unsafe {
            RemoveWindowSubclass(window, Some(listen), tip);
        },
        _ => {}
    }
    unsafe { DefSubclassProc(window, message, w, l) }
}

unsafe fn insert(window: u64, raw: &Raw, is_narrow: bool) -> bool {
    let Some(found) = tip(window) else {
        return false;
    };
    let tool = Tool {
        flags: raw.flags,
        window: raw.window,
        id: raw.id,
        area: raw.area,
        text: unsafe { Text::read(raw, is_narrow) },
        data: if raw.size as usize >= size_of::<Raw>() {
            raw.data
        } else {
            0
        },
    };
    if raw.flags & flag::SUBCLASS != 0 {
        let target = match raw.flags & flag::ID_IS_WINDOW {
            0 => raw.window,
            _ => raw.id,
        };
        unsafe { SetWindowSubclass(target, Some(listen), window, 0) };
    }
    found.tools.push(tool);
    true
}

fn remove_tool(window: u64, raw: &Raw) {
    let Some(found) = tip(window) else {
        return;
    };
    let Some(at) = found.find(raw.window, raw.id) else {
        return;
    };
    if found.shown == Some(at) {
        pop(window);
    }
    // The program may have changed the areas on being notified.
    let Some(found) = tip(window) else {
        return;
    };
    let Some(at) = found.find(raw.window, raw.id) else {
        return;
    };
    let tool = found.tools.remove(at);
    for index in [&mut found.under, &mut found.shown] {
        *index = index
            .filter(|&index| index != at)
            .map(|index| index - (index > at) as usize);
    }
    let target = match tool.flags & flag::ID_IS_WINDOW {
        0 => tool.window,
        _ => tool.id,
    };
    let is_used = found
        .tools
        .iter()
        .any(|other| match other.flags & flag::ID_IS_WINDOW {
            0 => other.window == target,
            _ => other.id == target,
        });
    if tool.flags & flag::SUBCLASS != 0 && !is_used {
        // SAFETY: it is the function that was set when adding it.
        unsafe { RemoveWindowSubclass(target, Some(listen), window) };
    }
}

unsafe fn give(window: u64, at: Option<usize>, raw: *mut Raw, is_narrow: bool) -> bool {
    let Some(tool) = at.and_then(|at| tip(window)?.tools.get(at)) else {
        return false;
    };
    if raw.is_null() {
        return true;
    }
    unsafe {
        let target = &mut *raw;
        target.flags = tool.flags;
        (target.window, target.id) = (tool.window, tool.id);
        target.area = tool.area;
        if target.size as usize >= size_of::<Raw>() {
            target.data = tool.data;
        }
        match &tool.text {
            Text::Ask => target.text = u64::MAX,
            Text::Own(text) if target.text != 0 && target.text != u64::MAX => {
                // It does not say how much fits: what the documentation prescribes is 80.
                give_text(text, target.text, 80, is_narrow);
            }
            Text::Own(_) => {}
        }
    }
    true
}

impl Control for Tip {
    fn new(_: u64, _: &Creation) -> Self {
        const INITIAL_MS: u32 = 500;
        Self {
            tools: Vec::new(),
            is_active: true,
            font: 0,
            initial: INITIAL_MS,
            again: INITIAL_MS / 5,
            stay: INITIAL_MS * 10,
            width: -1,
            margin: Rect::default(),
            back: DEFAULT_COLOR,
            text_color: DEFAULT_COLOR,
            title: Vec::new(),
            icon: 0,
            under: None,
            shown: None,
            text: Vec::new(),
            at: Point::default(),
            popped: 0,
            track: Point::default(),
            is_quiet: false,
        }
    }

    fn created(window: u64) {
        const EX_STYLE: i32 = -20;
        let style = style_of(window) & !(ws::CHILD | ws::BORDER | ws::VISIBLE);
        set_style(window, style | ws::POPUP | ws::CLIP_SIBLINGS);
        let ex_style = ws::EX_TOPMOST | ws::EX_TOOL | ws::EX_TRANSPARENT | ws::EX_NO_ACTIVATE;
        // SAFETY: it only stores a number.
        unsafe { SetWindowLongPtrW(window, EX_STYLE, ex_style as i64) };
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        // SAFETY: the pointers of each message are those its documentation says.
        unsafe { handle(window, message, w, l) }
    }
}

unsafe fn handle(window: u64, message: u32, w: u64, l: u64) -> u64 {
    let Some(found) = tip(window) else {
        return 0;
    };
    let raw = l as *mut Raw;
    unsafe {
        match message {
            wm::DESTROY => {
                while let Some(tool) = tip(window).and_then(|tip| tip.tools.last()) {
                    let raw = raw_for(tool.window, tool.id);
                    remove_tool(window, &raw);
                }
                0
            }
            wm::NC_HIT_TEST => -1i64 as u64,
            wm::TIMER => {
                on_timer(window, w);
                0
            }
            wm::SET_FONT => {
                found.font = w;
                redraw(window);
                0
            }
            wm::GET_FONT => found.font,
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                paint(window, w, found.font, |context, area, _| {
                    draw(window, context, area)
                });
                0
            }

            ttm::ACTIVATE => {
                found.is_active = w != 0;
                if w == 0 {
                    pop(window);
                }
                0
            }
            ttm::SET_DELAY => {
                let (value, given) = (l as u16 as u32, l as i16);
                let normal = 500;
                match w {
                    0 => {
                        let value = if given < 0 { normal } else { value };
                        found.initial = value;
                        found.again = value / 5;
                        found.stay = value * 10;
                    }
                    1 => found.again = if given < 0 { normal / 5 } else { value },
                    2 => found.stay = if given < 0 { normal * 10 } else { value },
                    3 => found.initial = if given < 0 { normal } else { value },
                    _ => {}
                }
                0
            }
            ttm::DELAY => match w {
                1 => found.again as u64,
                2 => found.stay as u64,
                0 | 3 => found.initial as u64,
                _ => u64::MAX,
            },
            ttm::ADD_A | ttm::ADD_W => insert(window, &*raw, message == ttm::ADD_A) as u64,
            ttm::REMOVE_A | ttm::REMOVE_W => {
                remove_tool(window, &*raw);
                0
            }
            ttm::SET_AREA_A | ttm::SET_AREA_W => {
                if let Some(at) = found.find((*raw).window, (*raw).id) {
                    found.tools[at].area = (*raw).area;
                }
                0
            }
            ttm::RELAY => {
                relayed(window, &*(l as *const Message));
                0
            }
            ttm::TOOL_A | ttm::TOOL_W => {
                if raw.is_null() {
                    return (found.shown.is_some()) as u64;
                }
                let at = found.find((*raw).window, (*raw).id);
                give(window, at, raw, message == ttm::TOOL_A) as u64
            }
            ttm::TOOL_AT_A | ttm::TOOL_AT_W => {
                give(window, Some(w as usize), raw, message == ttm::TOOL_AT_A) as u64
            }
            ttm::CURRENT_A | ttm::CURRENT_W => {
                let at = found.shown;
                give(window, at, raw, message == ttm::CURRENT_A) as u64
            }
            ttm::SET_TOOL_A | ttm::SET_TOOL_W => {
                let given = &*raw;
                if let Some(at) = found.find(given.window, given.id) {
                    let tool = &mut found.tools[at];
                    (tool.flags, tool.area) = (given.flags, given.area);
                    tool.text = Text::read(given, message == ttm::SET_TOOL_A);
                    if given.size as usize >= size_of::<Raw>() {
                        tool.data = given.data;
                    }
                }
                0
            }
            ttm::UPDATE_TEXT_A | ttm::UPDATE_TEXT_W => {
                let given = &*raw;
                if let Some(at) = found.find(given.window, given.id) {
                    found.tools[at].text = Text::read(given, message == ttm::UPDATE_TEXT_A);
                    if found.shown == Some(at) {
                        show(window, at);
                    }
                }
                0
            }
            ttm::TEXT_A | ttm::TEXT_W => {
                let Some(at) = found.find((*raw).window, (*raw).id) else {
                    return 0;
                };
                let text = text_of(window, at);
                let room = if w == 0 { 80 } else { w as i32 };
                give_text(&text, (*raw).text, room, message == ttm::TEXT_A);
                0
            }
            ttm::HIT_TEST_A | ttm::HIT_TEST_W => {
                // `TTHITTESTINFO`.
                #[repr(C)]
                struct HitTest {
                    window: u64,
                    at: Point,
                    tool: Raw,
                }
                let test = &mut *(l as *mut HitTest);
                let at = found.tool_at(test.window, test.at);
                give(window, at, &mut test.tool, message == ttm::HIT_TEST_A) as u64
            }
            ttm::COUNT => found.tools.len() as u64,
            ttm::WINDOW_AT => WindowFromPoint(*(l as *const Point)),
            ttm::TRACK => {
                if w == 0 {
                    pop(window);
                } else if let Some(at) = found.find((*raw).window, (*raw).id) {
                    show(window, at);
                }
                0
            }
            ttm::TRACK_POSITION => {
                found.track = Point {
                    x: low(l),
                    y: high(l),
                };
                if let Some(at) = found.shown {
                    show(window, at);
                }
                0
            }
            ttm::POP => {
                pop(window);
                0
            }
            ttm::POP_UP => {
                if let Some(at) = found.under {
                    show(window, at);
                }
                0
            }
            ttm::UPDATE => {
                if let Some(at) = found.shown {
                    show(window, at);
                }
                0
            }
            ttm::SIZE => {
                let Some(at) = found.find((*raw).window, (*raw).id) else {
                    return 0;
                };
                let text = text_of(window, at);
                let Some(found) = tip(window) else {
                    return 0;
                };
                let old = core::mem::replace(&mut found.text, text);
                let style = style_of(window);
                let (size, edges) = (inner_size(found, style), margins(found, style));
                found.text = old;
                pack(
                    size.x + edges.left + edges.right,
                    size.y + edges.top + edges.bottom,
                )
            }
            ttm::ADJUST => {
                let area = &mut *(l as *mut Rect);
                let edges = margins(found, style_of(window));
                let sign = if w != 0 { 1 } else { -1 };
                area.left -= edges.left * sign;
                area.top -= edges.top * sign;
                area.right += edges.right * sign;
                area.bottom += edges.bottom * sign;
                1
            }
            ttm::SET_WIDTH => {
                let new = (l as i32).max(-1);
                core::mem::replace(&mut found.width, new) as i64 as u64
            }
            ttm::WIDTH => found.width as i64 as u64,
            ttm::SET_MARGIN => {
                found.margin = *(l as *const Rect);
                0
            }
            ttm::MARGIN => {
                *(l as *mut Rect) = found.margin;
                0
            }
            ttm::SET_BACK_COLOR | ttm::SET_TEXT_COLOR => {
                match message {
                    ttm::SET_BACK_COLOR => found.back = w as u32,
                    _ => found.text_color = w as u32,
                }
                redraw(window);
                0
            }
            ttm::BACK_COLOR => color_or(found.back, theme::WINDOW) as u64,
            ttm::TEXT_COLOR => color_or(found.text_color, theme::TIP_TEXT) as u64,
            ttm::SET_TITLE_A | ttm::SET_TITLE_W => {
                /// Information, warning and error, and the same ones in large.
                const ICONS: [u64; 3] = [32516, 32515, 32513];
                found.title = read_text(l, message == ttm::SET_TITLE_A);
                found.icon = match w {
                    0 => 0,
                    1..=6 => LoadIconW(0, ICONS[(w as usize - 1) % 3]),
                    icon => icon,
                };
                if let Some(at) = found.shown {
                    show(window, at);
                }
                1
            }
            _ => shared(window, message, w, l),
        }
    }
}

fn color_or(color: u32, normal: u32) -> u32 {
    match color {
        DEFAULT_COLOR => normal,
        color => color,
    }
}

fn draw(window: u64, context: u64, area: &Rect) {
    const ICON: i32 = 16;
    let style = style_of(window);
    let Some(found) = tip(window) else {
        return;
    };
    let color = color_or(found.text_color, theme::TIP_TEXT);
    fill(context, area, color_or(found.back, theme::WINDOW));
    frame(context, area, theme::TIP_BORDER);
    let edges = margins(found, style);
    let mut inside = Rect::new(
        area.left + edges.left,
        area.top + edges.top,
        area.right - edges.right,
        area.bottom - edges.bottom,
    );
    if !found.title.is_empty() {
        let line = line_height(found.font);
        let mut x = inside.left;
        let mut height = line;
        if found.icon != 0 {
            // SAFETY: it is an icon that exists or it draws nothing.
            unsafe { DrawIconEx(context, x, inside.top, found.icon, ICON, ICON, 0, 0, 3) };
            x += ICON + TITLE_GAP;
            height = line.max(ICON);
        }
        let bold = crate::tree::bold_of(found.font);
        let space = Rect::new(x, inside.top, inside.right, inside.top + height);
        // SAFETY: the font is created and deleted here.
        unsafe {
            let old = SelectObject(context, bold);
            const BLUE: u32 = 0x99_3300;
            text(context, &found.title, &space, format::LINE, BLUE);
            SelectObject(context, old);
            DeleteObject(bold);
        }
        inside.top += height + TITLE_GAP;
    }
    const TABS: u32 = 0x40;
    let prefix = match style & style::NO_PREFIX {
        0 => 0,
        _ => format::NO_PREFIX,
    };
    let lines = match found.width {
        width if width < 0 => format::ONE_LINE,
        0 => 0,
        _ => format::WRAP,
    };
    text(context, &found.text, &inside, TABS | prefix | lines, color);
}
