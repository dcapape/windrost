//! Status bar, the one at the bottom of windows.

use crate::base::{
    Control, Mouse, client, contains, create, dispatch, give_text, length_in, nm, notify_with,
    parent_of, read_text, redraw, send, set_window_text, shared, state, style_of,
};
use crate::draw::{DEFAULT_COLOR, fill, format, line_height, paint, text, theme};
use crate::native::*;
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;

/// Space between two parts, and above them.
const GAP: i32 = 2;
const TOP: i32 = 2;
const GRIP: i32 = 16;

mod style {
    /// Position in the window that contains it.
    pub const NO_RESIZE: u32 = 4;
    pub const NO_ALIGN: u32 = 8;
    pub const TOP: u32 = 1;
    pub const PLACE: u32 = 3;
    pub const SIZE_GRIP: u32 = 0x100;
}

mod kind {
    pub const NO_BORDERS: u32 = 0x100;
    pub const OWNER_DRAWN: u32 = 0x1000;
    pub const NO_TABS: u32 = 0x800;
}

mod sb {
    pub const SET_TEXT_A: u32 = 0x401;
    pub const GET_TEXT_A: u32 = 0x402;
    pub const TEXT_LENGTH_A: u32 = 0x403;
    pub const SET_PARTS: u32 = 0x404;
    pub const GET_PARTS: u32 = 0x406;
    pub const GET_BORDERS: u32 = 0x407;
    pub const SET_HEIGHT: u32 = 0x408;
    pub const SIMPLE: u32 = 0x409;
    pub const GET_RECT: u32 = 0x40A;
    pub const SET_TEXT_W: u32 = 0x40B;
    pub const TEXT_LENGTH_W: u32 = 0x40C;
    pub const GET_TEXT_W: u32 = 0x40D;
    pub const IS_SIMPLE: u32 = 0x40E;
    pub const SET_ICON: u32 = 0x40F;
    pub const SET_TIP_A: u32 = 0x410;
    pub const SET_TIP_W: u32 = 0x411;
    pub const GET_TIP_A: u32 = 0x412;
    pub const GET_TIP_W: u32 = 0x413;
    pub const GET_ICON: u32 = 0x414;
}

#[derive(Clone, Default)]
struct Part {
    /// Where it ends; -1 if it reaches the end.
    end: i32,
    kind: u32,
    text: Vec<u16>,
    /// What the program gives in those it draws itself.
    data: u64,
    icon: u64,
    tip: Vec<u16>,
}

struct Status {
    parts: Vec<Part>,
    simple: Part,
    is_simple: bool,
    font: u64,
    minimum: i32,
    back: u32,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Status>(window, message, w, l) }
}

impl Status {
    fn height(&self) -> i32 {
        // The font does not change it.
        (line_height(0) + 8).max(self.minimum + GAP)
    }

    /// Position of a part.
    fn area(&self, window: u64, at: usize) -> Option<Rect> {
        let whole = client(window);
        let limit = match style_of(window) & style::SIZE_GRIP {
            0 => whole.right,
            _ => whole.right - GRIP,
        };
        if self.is_simple {
            return Some(Rect::new(0, TOP, limit, whole.bottom));
        }
        let end = match self.parts.get(at)?.end {
            -1 => limit,
            end => end,
        };
        let start = match at {
            0 => 0,
            at => self.parts[at - 1].end + GAP,
        };
        Some(Rect::new(start, TOP, end.max(start), whole.bottom))
    }

    /// The requested part, which is the only one if it is in simple mode.
    fn part(&mut self, at: u64) -> Option<&mut Part> {
        const SIMPLE: u64 = 255;
        if at == SIMPLE {
            return Some(&mut self.simple);
        }
        self.parts.get_mut(at as usize)
    }

    fn shown(&mut self, at: u64) -> Option<&mut Part> {
        match self.is_simple {
            true => Some(&mut self.simple),
            false => self.part(at),
        }
    }

    fn at(&self, window: u64, x: i32, y: i32) -> i32 {
        const SIMPLE: i32 = 255;
        const NOTHING: i32 = -2;
        if self.is_simple {
            return SIMPLE;
        }
        (0..self.parts.len())
            .find(|&at| {
                self.area(window, at)
                    .is_some_and(|area| contains(&area, x, y))
            })
            .map_or(NOTHING, |at| at as i32)
    }
}

/// It is placed in the window that contains it.
fn dock(window: u64) {
    const KEEP: u32 = swp::NO_ORDER | swp::NO_ACTIVATE;
    let Some(bar) = state::<Status>(window) else {
        return;
    };
    let style = style_of(window);
    if style & style::NO_RESIZE != 0 {
        return;
    }
    let height = bar.height();
    let around = client(parent_of(window));
    let area = match style & (style::NO_ALIGN | style::PLACE) {
        kept if kept & style::NO_ALIGN != 0 => {
            let place = crate::base::place_in(window, parent_of(window));
            Rect::sized(place.left, place.top, place.width(), height)
        }
        style::TOP => Rect::sized(0, 0, around.right, height),
        _ => Rect::sized(0, around.bottom - height, around.right, height),
    };
    // SAFETY: no lleva punteros.
    unsafe {
        SetWindowPos(
            window,
            0,
            area.left,
            area.top,
            area.width(),
            area.height(),
            KEEP,
        )
    };
    redraw(window);
}

impl Control for Status {
    fn new(_: u64, creation: &Creation) -> Self {
        // SAFETY: the title is a text or nothing.
        let text = unsafe { read_text(creation.title as u64, false) };
        Self {
            parts: alloc::vec![Part {
                end: -1,
                text,
                ..Part::default()
            }],
            simple: Part::default(),
            is_simple: false,
            font: 0,
            minimum: 0,
            back: DEFAULT_COLOR,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        let Some(bar) = state::<Self>(window) else {
            return 0;
        };
        // SAFETY: the pointers of each message are those its documentation says.
        unsafe {
            match message {
                wm::CREATE => {
                    dock(window);
                    0
                }
                wm::SIZE => {
                    dock(window);
                    0
                }
                wm::SET_FONT => {
                    bar.font = w;
                    dock(window);
                    0
                }
                wm::GET_FONT => bar.font,
                wm::SET_TEXT => {
                    if let Some(part) = bar.shown(0) {
                        part.text = read_text(l, false);
                    }
                    redraw(window);
                    DefWindowProcW(window, message, w, l)
                }
                sb::SET_TEXT_A | sb::SET_TEXT_W => {
                    let kind = w as u32 & 0xFF00;
                    let Some(part) = bar.part(w & 0xFF) else {
                        return 0;
                    };
                    part.kind = kind;
                    if kind & kind::OWNER_DRAWN != 0 {
                        (part.data, part.text) = (l, Vec::new());
                    } else {
                        part.text = read_text(l, message == sb::SET_TEXT_A);
                    }
                    let is_title = match bar.is_simple {
                        true => w & 0xFF == 255,
                        false => w & 0xFF == 0,
                    };
                    if is_title {
                        let text = bar.shown(0).map(|part| part.text.clone());
                        set_window_text(window, &text.unwrap_or_default());
                    }
                    redraw(window);
                    1
                }
                sb::GET_TEXT_A | sb::GET_TEXT_W => {
                    let Some(part) = bar.shown(w) else {
                        return 0;
                    };
                    if part.kind & kind::OWNER_DRAWN != 0 {
                        return part.data;
                    }
                    let is_narrow = message == sb::GET_TEXT_A;
                    let length = give_text(&part.text, l, i32::MAX, is_narrow);
                    pack(length as i32, part.kind as i32)
                }
                sb::TEXT_LENGTH_A | sb::TEXT_LENGTH_W => match bar.shown(w) {
                    Some(part) => {
                        let length = length_in(&part.text, message == sb::TEXT_LENGTH_A);
                        pack(length as i32, part.kind as i32)
                    }
                    None => 0,
                },
                sb::SET_PARTS => {
                    if w == 0 || w > 256 {
                        return 0;
                    }
                    let ends = core::slice::from_raw_parts(l as *const i32, w as usize);
                    bar.parts.resize(ends.len(), Part::default());
                    for (part, &end) in bar.parts.iter_mut().zip(ends) {
                        part.end = end;
                    }
                    redraw(window);
                    1
                }
                sb::GET_PARTS => {
                    if l != 0 {
                        let count = bar.parts.len().min(w as usize);
                        let target = core::slice::from_raw_parts_mut(l as *mut i32, count);
                        for (target, part) in target.iter_mut().zip(&bar.parts) {
                            *target = part.end;
                        }
                    }
                    bar.parts.len() as u64
                }
                sb::GET_BORDERS => {
                    *(l as *mut [i32; 3]) = [0, TOP, GAP];
                    1
                }
                sb::SET_HEIGHT => {
                    bar.minimum = w as i32;
                    0
                }
                sb::SIMPLE => {
                    let is_simple = w != 0;
                    if bar.is_simple != is_simple {
                        const CHANGED: i32 = -880;
                        bar.is_simple = is_simple;
                        redraw(window);
                        crate::base::notify(window, CHANGED);
                    }
                    0
                }
                sb::IS_SIMPLE => bar.is_simple as u64,
                sb::GET_RECT => match bar.area(window, w as usize) {
                    Some(area) => {
                        *(l as *mut Rect) = area;
                        1
                    }
                    None => 0,
                },
                sb::SET_ICON => {
                    let at = if w as i32 == -1 { 255 } else { w };
                    if let Some(part) = bar.part(at) {
                        part.icon = l;
                    }
                    redraw(window);
                    1
                }
                sb::GET_ICON => bar.part(w).map_or(0, |part| part.icon),
                sb::SET_TIP_A | sb::SET_TIP_W => {
                    if let Some(part) = bar.part(w) {
                        part.tip = read_text(l, message == sb::SET_TIP_A);
                    }
                    0
                }
                sb::GET_TIP_A | sb::GET_TIP_W => {
                    let is_narrow = message == sb::GET_TIP_A;
                    if let Some(part) = bar.part(w & 0xFFFF) {
                        give_text(&part.tip, l, high(w), is_narrow);
                    }
                    0
                }
                wm::SET_BACK_COLOR => {
                    redraw(window);
                    core::mem::replace(&mut bar.back, l as u32) as u64
                }
                wm::LEFT_UP | wm::LEFT_DOUBLE | wm::RIGHT_UP | wm::RIGHT_DOUBLE => {
                    let at = Point {
                        x: low(l),
                        y: high(l),
                    };
                    let code = match message {
                        wm::LEFT_UP => nm::CLICK,
                        wm::LEFT_DOUBLE => nm::DOUBLE_CLICK,
                        wm::RIGHT_UP => nm::RIGHT_CLICK,
                        _ => nm::RIGHT_DOUBLE,
                    };
                    let mut mouse = Mouse {
                        item: bar.at(window, at.x, at.y) as i64 as u64,
                        at,
                        ..Mouse::default()
                    };
                    if notify_with(window, code, &mut mouse) != 0 {
                        return 0;
                    }
                    DefWindowProcW(window, message, w, l)
                }
                wm::NC_HIT_TEST => {
                    let area = crate::base::place_in(window, 0);
                    let has_grip = has_grip(window);
                    if has_grip && low(l) >= area.right - GRIP && high(l) < area.bottom {
                        return BOTTOM_RIGHT;
                    }
                    DefWindowProcW(window, message, w, l)
                }
                // The grip belongs to the window that contains it.
                wm::NC_LEFT_DOWN if w == BOTTOM_RIGHT => {
                    PostMessageW(GetAncestor(window, 2), message, w, l);
                    0
                }
                wm::ERASE_BACKGROUND => 1,
                wm::PAINT | wm::PRINT_CLIENT => {
                    paint(window, w, bar.font, |context, area, _| {
                        draw(window, context, area)
                    });
                    0
                }
                _ => shared(window, message, w, l),
            }
        }
    }
}

const BOTTOM_RIGHT: u64 = 17;

/// A maximized window cannot be stretched.
fn has_grip(window: u64) -> bool {
    const MAXIMIZED: u32 = 0x0100_0000;
    // SAFETY: it only reads a number.
    let top = unsafe { GetAncestor(window, 2) };
    style_of(window) & style::SIZE_GRIP != 0 && style_of(top) & MAXIMIZED == 0
}

/// `DRAWITEMSTRUCT`.
#[repr(C)]
pub struct DrawItem {
    pub kind: u32,
    pub id: u32,
    pub item: u32,
    pub action: u32,
    pub state: u32,
    pub window: u64,
    pub context: u64,
    pub area: Rect,
    pub data: u64,
}

fn draw(window: u64, context: u64, whole: &Rect) {
    let Some(bar) = state::<Status>(window) else {
        return;
    };
    let back = match bar.back {
        DEFAULT_COLOR => theme::face(),
        back => back,
    };
    fill(context, whole, back);
    fill(
        context,
        &Rect::new(0, 0, whole.right, 1),
        theme::status_line(),
    );
    let count = if bar.is_simple { 1 } else { bar.parts.len() };
    for at in 0..count {
        let Some(bar) = state::<Status>(window) else {
            return;
        };
        let Some(area) = bar.area(window, at) else {
            break;
        };
        let Some(part) = bar.shown(at as u64).map(|part| part.clone()) else {
            break;
        };
        if at + 1 < count && part.kind & kind::NO_BORDERS == 0 {
            let line = Rect::new(area.right, area.top + 1, area.right + 1, area.bottom - 3);
            fill(context, &line, theme::status_line());
        }
        if part.kind & kind::OWNER_DRAWN != 0 {
            let id = crate::base::id_of(window);
            let mut item = DrawItem {
                kind: 0,
                id: id as u32,
                item: at as u32,
                action: 1,
                state: 0,
                window,
                context,
                area,
                data: part.data,
            };
            send(parent_of(window), wm::DRAW_ITEM, id, &raw mut item as u64);
            continue;
        }
        let mut inside = Rect::new(area.left + 4, area.top, area.right - 2, area.bottom);
        if part.icon != 0 {
            let y = (area.top + area.bottom - 16) / 2;
            const NORMAL: u32 = 3;
            // SAFETY: the icon was given by the program.
            unsafe { DrawIconEx(context, inside.left, y, part.icon, 16, 16, 0, 0, NORMAL) };
            inside.left += 20;
        }
        draw_text(context, &part.text, &inside, part.kind);
    }
    if has_grip(window) {
        for (x, y) in [(1, 3), (2, 2), (2, 3), (3, 1), (3, 2), (3, 3)] {
            let dot = Rect::sized(whole.right - 14 + 3 * x, whole.bottom - 14 + 3 * y, 2, 2);
            fill(context, &dot, theme::grip());
        }
    }
}

/// One tab centers what follows, and two take it to the right.
fn draw_text(context: u64, whole: &[u16], area: &Rect, kind: u32) {
    const TAB: u16 = 9;
    let options = format::ONE_LINE | format::MIDDLE | format::NO_PREFIX;
    if kind & kind::NO_TABS != 0 {
        text(context, whole, area, options, theme::text());
        return;
    }
    let places = [0, format::CENTER, format::RIGHT];
    for (part, place) in whole.splitn(3, |&unit| unit == TAB).zip(places) {
        text(context, part, area, options | place, theme::text());
    }
}

// Funciones sueltas.

unsafe fn create_status(style: u32, title: &[u16], parent: u64, id: u32) -> u64 {
    let area = Rect::default();
    create(
        "msctls_statusbar32",
        title,
        (0, style),
        area,
        parent,
        id as u64,
    )
}

unsafe extern "system" fn CreateStatusWindowW(style: i32, text: u64, parent: u64, id: u32) -> u64 {
    unsafe { create_status(style as u32, &read_text(text, false), parent, id) }
}

unsafe extern "system" fn CreateStatusWindowA(style: i32, text: u64, parent: u64, id: u32) -> u64 {
    unsafe { create_status(style as u32, &read_text(text, true), parent, id) }
}

unsafe extern "system" fn DrawStatusTextW(context: u64, area: *const Rect, text: u64, kind: u32) {
    const TRANSPARENT: i32 = 1;
    unsafe {
        let area = Rect::new(
            (*area).left + 4,
            (*area).top,
            (*area).right - 2,
            (*area).bottom,
        );
        let old = SetBkMode(context, TRANSPARENT);
        draw_text(context, &read_text(text, false), &area, kind);
        SetBkMode(context, old);
    }
}

unsafe extern "system" fn DrawStatusTextA(context: u64, area: *const Rect, text: u64, kind: u32) {
    unsafe {
        let mut text = read_text(text, true);
        text.push(0);
        DrawStatusTextW(context, area, text.as_ptr() as u64, kind);
    }
}

/// Shows in the status bar what each menu is for.
unsafe extern "system" fn MenuHelp(
    message: u32,
    w: u64,
    _: u64,
    _: u64,
    module: u64,
    status: u64,
    bases: *const u32,
) {
    const POPUP: u32 = 0x10;
    if message != wm::MENU_SELECT {
        return;
    }
    let (id, flags) = (w as u16 as u32, (w >> 16) as u16 as u32);
    let mut text = [0u16; 256];
    let is_closed = flags == 0xFFFF;
    if !is_closed && flags & POPUP == 0 {
        unsafe { LoadStringW(module, *bases + id, text.as_mut_ptr(), text.len() as i32) };
    }
    send(status, sb::SET_TEXT_W, 255 | 0x100, text.as_ptr() as u64);
    send(status, sb::SIMPLE, !is_closed as u64, 0);
}

/// Shows or hides a control according to a menu command, and sets or clears its check mark.
unsafe extern "system" fn ShowHideMenuCtl(window: u64, id: u64, list: *const [i32; 2]) -> Bool {
    const CHECKED: u32 = 8;
    unsafe {
        // The first pair has the menu in second place.
        let menu = (*list)[1] as u64;
        let mut at = 1;
        while (*list.add(at))[0] != 0 {
            let [command, control] = *list.add(at);
            if command as u64 == id {
                let show = GetMenuState(menu, id as u32, 0) & CHECKED == 0;
                CheckMenuItem(menu, id as u32, if show { CHECKED } else { 0 });
                ShowWindow(GetDlgItem(window, control), if show { 5 } else { 0 });
                return TRUE;
            }
            at += 1;
        }
    }
    FALSE
}

/// What is left free in a window without its bars.
unsafe extern "system" fn GetEffectiveClientRect(window: u64, area: *mut Rect, bars: *const i32) {
    unsafe {
        let mut free = client(window);
        // The first two numbers belong to the menu.
        let mut at = 2;
        while *bars.add(at) != 0 {
            let bar = GetDlgItem(window, *bars.add(at + 1));
            if bar != 0 && style_of(bar) & ws::VISIBLE != 0 {
                let place = crate::base::place_in(bar, window);
                if place.top <= free.top && place.bottom > free.top {
                    free.top = place.bottom;
                } else if place.bottom >= free.bottom && place.top < free.bottom {
                    free.bottom = place.top;
                }
            }
            at += 2;
        }
        *area = free;
    }
}

comun::numbered! {
    MenuHelp: MenuHelp = 2;
    ShowHideMenuCtl: ShowHideMenuCtl = 3;
    GetEffectiveClientRect: GetEffectiveClientRect = 4;
    DrawStatusTextA: DrawStatusTextA = 5;
    CreateStatusWindowA: CreateStatusWindowA = 6;
    CreateStatusWindow: CreateStatusWindowA = 23;
    CreateStatusWindowW: CreateStatusWindowW = 24;
    DrawStatusText: DrawStatusTextA = 30;
    DrawStatusTextW: DrawStatusTextW = 31;
}
