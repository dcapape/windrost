//! Column header, alone or on top of a list.

use crate::base::{
    Control, Given, Header as Notice, client, contains, dispatch, give_text, nm, notify,
    notify_with, parent_of, pointer_in, read_text, redraw, shared, state, style_of, wants_wide,
};
use crate::draw::{
    Custom, Direction, answer, ask, check_box, chevron, fill, format, item_state, line_height,
    measuring, paint, stage, text, theme,
};
use crate::images::{ImageList_Draw, size_of_images};
use crate::native::*;
use alloc::vec::Vec;

/// Height added to that of the font.
const PADDING: i32 = 4;
/// Distance to the line from which the width is changed.
const GRAB: i32 = 8;

pub mod style {
    pub const BUTTONS: u32 = 0x2;
    pub const HIDDEN: u32 = 0x8;
    pub const DRAG_DROP: u32 = 0x40;
    pub const FULL_DRAG: u32 = 0x80;
    pub const NO_SIZING: u32 = 0x800;
}

/// Format of a column.
pub mod fmt {
    pub const RIGHT: i32 = 1;
    pub const CENTER: i32 = 2;
    pub const ALIGN: i32 = 3;
    pub const CHECK_BOX: i32 = 0x40;
    pub const CHECKED: i32 = 0x80;
    pub const SORT_DOWN: i32 = 0x200;
    pub const SORT_UP: i32 = 0x400;
    pub const IMAGE: i32 = 0x800;
    pub const IMAGE_ON_RIGHT: i32 = 0x1000;
    pub const STRING: i32 = 0x4000;
    pub const OWNER_DRAW: i32 = 0x8000;
    pub const SPLIT: i32 = 0x100_0000;
}

/// Which fields an `HDITEM` carries.
pub mod mask {
    pub const WIDTH: u32 = 0x1;
    pub const TEXT: u32 = 0x2;
    pub const FORMAT: u32 = 0x4;
    pub const DATA: u32 = 0x8;
    pub const BITMAP: u32 = 0x10;
    pub const IMAGE: u32 = 0x20;
    pub const ORDER: u32 = 0x80;
    pub const STATE: u32 = 0x200;
}

pub mod hdm {
    pub const COUNT: u32 = 0x1200;
    pub const INSERT_A: u32 = 0x1201;
    pub const DELETE: u32 = 0x1202;
    pub const GET_A: u32 = 0x1203;
    pub const SET_A: u32 = 0x1204;
    pub const LAYOUT: u32 = 0x1205;
    pub const HIT_TEST: u32 = 0x1206;
    pub const RECT: u32 = 0x1207;
    pub const SET_IMAGES: u32 = 0x1208;
    pub const IMAGES: u32 = 0x1209;
    pub const INSERT_W: u32 = 0x120A;
    pub const GET_W: u32 = 0x120B;
    pub const SET_W: u32 = 0x120C;
    pub const FROM_ORDER: u32 = 0x120F;
    pub const DRAG_IMAGE: u32 = 0x1210;
    pub const ORDER: u32 = 0x1211;
    pub const SET_ORDER: u32 = 0x1212;
    pub const SET_HOT_DIVIDER: u32 = 0x1213;
    pub const SET_MARGIN: u32 = 0x1214;
    pub const MARGIN: u32 = 0x1215;
    pub const DROPDOWN_RECT: u32 = 0x1219;
    pub const FOCUSED: u32 = 0x121B;
    pub const SET_FOCUSED: u32 = 0x121C;
}

/// Notifications, in the form ending in `W`. Those ending in `A` are worth 20 more.
pub mod hdn {
    pub const CHANGING: i32 = -320;
    pub const CHANGED: i32 = -321;
    pub const CLICK: i32 = -322;
    pub const DOUBLE_CLICK: i32 = -323;
    pub const DIVIDER_DOUBLE: i32 = -325;
    pub const BEGIN_TRACK: i32 = -326;
    pub const END_TRACK: i32 = -327;
    pub const TRACK: i32 = -328;
    pub const BEGIN_DRAG: i32 = -310;
    pub const END_DRAG: i32 = -311;
    pub const CHECK_CLICK: i32 = -316;
    pub const DROPDOWN: i32 = -318;
}

pub mod hit {
    pub const NOWHERE: u32 = 0x1;
    pub const HEADER: u32 = 0x2;
    pub const DIVIDER: u32 = 0x4;
    pub const DIVIDER_OPEN: u32 = 0x8;
    pub const CHECK: u32 = 0x1000;
    pub const DROPDOWN: u32 = 0x2000;
    pub const ABOVE: u32 = 0x100;
    pub const BELOW: u32 = 0x200;
    pub const RIGHT: u32 = 0x400;
    pub const LEFT: u32 = 0x800;
}

/// `HDITEM`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Raw {
    pub mask: u32,
    pub width: i32,
    pub text: u64,
    pub bitmap: u64,
    pub room: i32,
    pub format: i32,
    pub data: u64,
    pub image: i32,
    pub order: i32,
    pub kind: u32,
    pub filter: u64,
    pub state: u32,
}

/// `NMHEADER`.
#[repr(C)]
pub struct Notified {
    pub header: Notice,
    pub item: i32,
    pub button: i32,
    pub data: *mut Raw,
}

/// `HDHITTESTINFO`.
#[repr(C)]
struct HitTest {
    x: i32,
    y: i32,
    flags: u32,
    item: i32,
}

#[derive(Clone, Default)]
struct Column {
    width: i32,
    text: Vec<u16>,
    format: i32,
    data: u64,
    image: i32,
    bitmap: u64,
}

#[derive(Clone, Copy)]
enum Action {
    /// A column pressed, still without moving the mouse.
    Pressed { column: usize, x: i32 },
    /// Changing a width.
    Sizing { column: usize, x: i32, width: i32 },
    /// Taking a column to another place.
    Moving { column: usize, x: i32 },
}

struct Header {
    columns: Vec<Column>,
    /// Which column there is in each place.
    order: Vec<usize>,
    font: u64,
    images: u64,
    is_wide: bool,
    action: Option<Action>,
    hot: Option<usize>,
    /// Line that marks where a column will land.
    divider: Option<usize>,
    margin: i32,
    focused: i32,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Header>(window, message, w, l) }
}

/// Height of a header with a font.
pub fn height(font: u64) -> i32 {
    /// Also with small fonts.
    const LEAST: i32 = 24;
    (line_height(font) + PADDING).max(LEAST)
}

impl Header {
    fn areas(&self, height: i32) -> Vec<Rect> {
        let mut areas = alloc::vec![Rect::default(); self.columns.len()];
        let mut x = 0;
        for &at in &self.order {
            areas[at] = Rect::sized(x, 0, self.columns[at].width, height);
            x += self.columns[at].width;
        }
        areas
    }

    fn place_of(&self, column: usize) -> usize {
        let place = self.order.iter().position(|&at| at == column);
        place.unwrap_or(0)
    }

    fn move_to(&mut self, column: usize, place: usize) {
        self.order.retain(|&at| at != column);
        self.order.insert(place.min(self.order.len()), column);
    }

    /// What there is at a point.
    fn at(&self, area: &Rect, x: i32, y: i32) -> (i32, u32) {
        let mut outside = 0;
        for (is_out, flag) in [
            (x < 0, hit::LEFT),
            (x >= area.right, hit::RIGHT),
            (y < 0, hit::ABOVE),
            (y >= area.bottom, hit::BELOW),
        ] {
            if is_out {
                outside |= flag;
            }
        }
        if outside != 0 {
            return (-1, outside);
        }
        let areas = self.areas(area.bottom);
        for (place, &column) in self.order.iter().enumerate() {
            let own = areas[column];
            // In narrow ones there is room left to click in the middle.
            let grab = GRAB.min(own.width() / 4);
            if x >= own.left && x < own.left + grab && place > 0 {
                let before = self.order[place - 1];
                return match self.columns[before].width {
                    0 => (before as i32, hit::DIVIDER_OPEN),
                    _ => (before as i32, hit::DIVIDER),
                };
            }
            if x >= own.right - grab && x < own.right {
                return (column as i32, hit::DIVIDER);
            }
            if x >= own.left && x < own.right {
                if self.columns[column].format & fmt::CHECK_BOX != 0 && x < own.left + 20 {
                    return (column as i32, hit::HEADER | hit::CHECK);
                }
                if self.columns[column].format & fmt::SPLIT != 0 && x >= own.right - 18 {
                    return (column as i32, hit::DROPDOWN);
                }
                return (column as i32, hit::HEADER);
            }
        }
        match self.order.last() {
            Some(&last) if x >= areas[last].right && x < areas[last].right + GRAB => {
                (last as i32, hit::DIVIDER)
            }
            _ => (-1, hit::NOWHERE),
        }
    }
}

/// Notifies something about a column. Returns whether the program refuses.
fn tell(window: u64, code: i32, column: usize, item: Option<Raw>) -> bool {
    let Some(header) = state::<Header>(window) else {
        return true;
    };
    let is_wide = header.is_wide;
    let mut item = item;
    let given = item
        .as_ref()
        .filter(|item| item.mask & mask::TEXT != 0)
        .and_then(|_| header.columns.get(column))
        .map(|column| Given::new(&column.text, !is_wide));
    if let (Some(item), Some(given)) = (&mut item, &given) {
        item.text = given.address();
    }
    let mut notice = Notified {
        header: Notice::default(),
        item: column as i32,
        button: 0,
        data: item.as_mut().map_or(core::ptr::null_mut(), |item| item),
    };
    let has_two_forms = code <= hdn::CHANGING;
    let code = if has_two_forms && !is_wide {
        code + 20
    } else {
        code
    };
    notify_with(window, code, &mut notice) != 0
}

fn width_change(width: i32) -> Option<Raw> {
    Some(Raw {
        mask: mask::WIDTH,
        width,
        ..Raw::default()
    })
}

/// Changes a width if the program does not prevent it.
fn set_width(window: u64, column: usize, width: i32) {
    let width = width.max(0);
    if tell(window, hdn::CHANGING, column, width_change(width)) {
        return;
    }
    if let Some(column) = state::<Header>(window).and_then(|h| h.columns.get_mut(column)) {
        column.width = width;
    }
    redraw(window);
    tell(window, hdn::CHANGED, column, width_change(width));
}

fn insert(window: u64, at: i32, raw: &Raw, is_narrow: bool) -> i32 {
    let Some(header) = state::<Header>(window) else {
        return -1;
    };
    if raw.mask == 0 || at < 0 {
        return -1;
    }
    let at = (at as usize).min(header.columns.len());
    let mut column = Column::default();
    // SAFETY: `mask` says which fields are valid.
    unsafe { column.read(raw, is_narrow) };
    header.columns.insert(at, column);
    for other in &mut header.order {
        if *other >= at {
            *other += 1;
        }
    }
    let place = match raw.mask & mask::ORDER {
        0 => at,
        _ => raw.order.max(0) as usize,
    };
    header.order.insert(place.min(header.order.len()), at);
    redraw(window);
    at as i32
}

impl Column {
    unsafe fn read(&mut self, raw: &Raw, is_narrow: bool) {
        const ASK: u64 = u64::MAX;
        if raw.mask & mask::WIDTH != 0 {
            self.width = raw.width.max(0);
        }
        if raw.mask & mask::TEXT != 0 && raw.text != ASK {
            self.text = unsafe { read_text(raw.text, is_narrow) };
        }
        if raw.mask & mask::FORMAT != 0 {
            self.format = raw.format;
        }
        if raw.mask & mask::TEXT != 0 {
            self.format |= fmt::STRING;
        }
        if raw.mask & mask::DATA != 0 {
            self.data = raw.data;
        }
        if raw.mask & mask::IMAGE != 0 {
            self.image = raw.image;
        }
        if raw.mask & mask::BITMAP != 0 {
            self.bitmap = raw.bitmap;
        }
    }
}

fn set(window: u64, at: usize, raw: &Raw, is_narrow: bool) -> bool {
    let Some(header) = state::<Header>(window) else {
        return false;
    };
    if at >= header.columns.len() {
        return false;
    }
    let told = Raw { ..*raw };
    if tell(window, hdn::CHANGING, at, Some(told)) {
        return false;
    }
    let Some(header) = state::<Header>(window) else {
        return false;
    };
    if let Some(column) = header.columns.get_mut(at) {
        // SAFETY: `mask` says which fields are valid.
        unsafe { column.read(raw, is_narrow) };
        if raw.mask & mask::ORDER != 0 {
            header.move_to(at, raw.order.max(0) as usize);
        }
    }
    redraw(window);
    tell(window, hdn::CHANGED, at, Some(told));
    true
}

unsafe fn get(header: &Header, at: usize, raw: &mut Raw, is_narrow: bool) -> bool {
    let Some(column) = header.columns.get(at) else {
        return false;
    };
    if raw.mask & mask::WIDTH != 0 {
        raw.width = column.width;
    }
    if raw.mask & mask::TEXT != 0 {
        unsafe { give_text(&column.text, raw.text, raw.room, is_narrow) };
    }
    if raw.mask & mask::FORMAT != 0 {
        raw.format = column.format;
    }
    if raw.mask & mask::DATA != 0 {
        raw.data = column.data;
    }
    if raw.mask & mask::IMAGE != 0 {
        raw.image = column.image;
    }
    if raw.mask & mask::BITMAP != 0 {
        raw.bitmap = column.bitmap;
    }
    if raw.mask & mask::ORDER != 0 {
        raw.order = header.place_of(at) as i32;
    }
    if raw.mask & mask::STATE != 0 {
        raw.state = 0;
    }
    true
}

/// Mouse.
fn pressed(window: u64, x: i32, y: i32) {
    let Some(header) = state::<Header>(window) else {
        return;
    };
    let style = style_of(window);
    let (column, flags) = header.at(&client(window), x, y);
    if column < 0 {
        return;
    }
    let column = column as usize;
    let action = if flags & (hit::DIVIDER | hit::DIVIDER_OPEN) != 0 {
        if style & style::NO_SIZING != 0 {
            return;
        }
        let width = header.columns[column].width;
        if tell(window, hdn::BEGIN_TRACK, column, width_change(width)) {
            return;
        }
        Action::Sizing { column, x, width }
    } else if flags & hit::DROPDOWN != 0 {
        tell(window, hdn::DROPDOWN, column, None);
        return;
    } else {
        Action::Pressed { column, x }
    };
    if let Some(header) = state::<Header>(window) {
        header.action = Some(action);
        // SAFETY: no lleva punteros.
        unsafe { SetCapture(window) };
        redraw(window);
    }
}

fn moved(window: u64, x: i32, y: i32) {
    const SLACK: i32 = 4;
    let style = style_of(window);
    let area = client(window);
    let Some(header) = state::<Header>(window) else {
        return;
    };
    match header.action {
        None => {
            let (column, flags) = header.at(&area, x, y);
            let hot = (flags & hit::HEADER != 0).then_some(column as usize);
            if hot != header.hot {
                header.hot = hot;
                crate::base::watch_leave(window);
                redraw(window);
            }
        }
        Some(Action::Sizing {
            column,
            x: from,
            width,
        }) => {
            let new = (width + x - from).max(0);
            if style & style::FULL_DRAG != 0 {
                if header.columns.get(column).is_some_and(|c| c.width != new) {
                    set_width(window, column, new);
                }
            } else if !tell(window, hdn::TRACK, column, width_change(new)) {
                redraw(window);
            }
        }
        Some(Action::Pressed { column, x: from }) => {
            if style & style::DRAG_DROP == 0 || (x - from).abs() <= SLACK {
                return;
            }
            let order = Raw {
                mask: mask::ORDER,
                order: header.place_of(column) as i32,
                ..Raw::default()
            };
            if !tell(window, hdn::BEGIN_DRAG, column, Some(order))
                && let Some(header) = state::<Header>(window)
            {
                header.action = Some(Action::Moving { column, x: from });
            }
        }
        Some(Action::Moving { .. }) => {
            // It lands behind the columns whose middle is to the left.
            let areas = header.areas(area.bottom);
            let place = header
                .order
                .iter()
                .filter(|&&at| areas[at].left + areas[at].width() / 2 < x)
                .count();
            header.divider = Some(place);
            redraw(window);
        }
    }
}

fn released(window: u64, x: i32, y: i32) {
    let Some(header) = state::<Header>(window) else {
        return;
    };
    let Some(action) = header.action.take() else {
        return;
    };
    let divider = header.divider.take();
    match action {
        Action::Sizing {
            column,
            x: from,
            width,
        } => {
            let new = (width + x - from).max(0);
            if !tell(window, hdn::END_TRACK, column, width_change(new)) {
                set_width(window, column, new);
            }
        }
        Action::Pressed { column, .. } => {
            let (at, flags) = header.at(&client(window), x, y);
            if at == column as i32 && flags & hit::CHECK != 0 {
                tell(window, hdn::CHECK_CLICK, column, Some(Raw::default()));
            } else if at == column as i32 && style_of(window) & style::BUTTONS != 0 {
                tell(window, hdn::CLICK, column, None);
            }
        }
        Action::Moving { column, x: from } => {
            let place = divider.unwrap_or(header.place_of(column));
            // Removing the column from its place moves the following ones forward.
            let place = place - (header.place_of(column) < place) as usize;
            let order = Raw {
                mask: mask::ORDER,
                order: place as i32,
                ..Raw::default()
            };
            let is_same = place == header.place_of(column) || from == x;
            if !tell(window, hdn::END_DRAG, column, Some(order)) && !is_same {
                set(window, column, &order, false);
            }
        }
    }
    // SAFETY: no lleva punteros.
    unsafe { ReleaseCapture() };
    notify(window, nm::RELEASED);
    redraw(window);
}

impl Control for Header {
    fn new(window: u64, creation: &Creation) -> Self {
        Self {
            columns: Vec::new(),
            order: Vec::new(),
            font: 0,
            images: 0,
            is_wide: wants_wide(window, creation.parent),
            action: None,
            hot: None,
            divider: None,
            margin: 6,
            focused: 0,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        let Some(header) = state::<Self>(window) else {
            return 0;
        };
        // SAFETY: the pointers of each message are those its documentation says.
        unsafe {
            match message {
                hdm::COUNT => header.columns.len() as u64,
                hdm::INSERT_A | hdm::INSERT_W => {
                    let raw = &*(l as *const Raw);
                    insert(window, w as i32, raw, message == hdm::INSERT_A) as i64 as u64
                }
                hdm::DELETE => {
                    let at = w as usize;
                    if at >= header.columns.len() {
                        return 0;
                    }
                    header.columns.remove(at);
                    header.order.retain(|&other| other != at);
                    for other in &mut header.order {
                        if *other > at {
                            *other -= 1;
                        }
                    }
                    header.hot = None;
                    redraw(window);
                    1
                }
                hdm::GET_A | hdm::GET_W => {
                    let raw = &mut *(l as *mut Raw);
                    get(header, w as usize, raw, message == hdm::GET_A) as u64
                }
                hdm::SET_A | hdm::SET_W => {
                    let raw = &*(l as *const Raw);
                    set(window, w as usize, raw, message == hdm::SET_A) as u64
                }
                hdm::LAYOUT => {
                    let [area, position] = *(l as *const [u64; 2]);
                    let (area, position) =
                        (&mut *(area as *mut Rect), &mut *(position as *mut Position));
                    let height = match style_of(window) & style::HIDDEN {
                        0 => height(header.font),
                        _ => 0,
                    };
                    (position.x, position.y) = (area.left, area.top);
                    (position.width, position.height) = (area.width(), height);
                    position.after = 0;
                    position.flags = swp::NO_ORDER | swp::NO_ACTIVATE;
                    area.top += height;
                    1
                }
                hdm::HIT_TEST => {
                    let test = &mut *(l as *mut HitTest);
                    (test.item, test.flags) = header.at(&client(window), test.x, test.y);
                    test.item as i64 as u64
                }
                hdm::RECT => {
                    let areas = header.areas(client(window).bottom);
                    match areas.get(w as usize) {
                        Some(area) => {
                            *(l as *mut Rect) = *area;
                            1
                        }
                        None => 0,
                    }
                }
                hdm::DROPDOWN_RECT => {
                    let areas = header.areas(client(window).bottom);
                    match areas.get(w as usize) {
                        Some(area) => {
                            *(l as *mut Rect) = Rect {
                                left: area.right - 18,
                                ..*area
                            };
                            1
                        }
                        None => 0,
                    }
                }
                hdm::SET_IMAGES => {
                    redraw(window);
                    core::mem::replace(&mut header.images, l)
                }
                hdm::IMAGES => header.images,
                hdm::FROM_ORDER => header.order.get(w as usize).map_or(w, |&at| at as u64),
                hdm::ORDER => {
                    let count = header.order.len().min(w as usize);
                    let target = core::slice::from_raw_parts_mut(l as *mut i32, count);
                    for (target, &at) in target.iter_mut().zip(&header.order) {
                        *target = at as i32;
                    }
                    1
                }
                hdm::SET_ORDER => {
                    if w as usize != header.columns.len() {
                        return 0;
                    }
                    let order = core::slice::from_raw_parts(l as *const i32, w as usize);
                    let mut sorted: Vec<i32> = order.to_vec();
                    sorted.sort_unstable();
                    if !sorted.iter().copied().eq(0..w as i32) {
                        return 0;
                    }
                    header.order = order.iter().map(|&at| at as usize).collect();
                    redraw(window);
                    1
                }
                hdm::SET_HOT_DIVIDER => {
                    if w != 0 {
                        let place = (0..header.order.len())
                            .filter(|&at| header.areas(1)[header.order[at]].left < low(l))
                            .count();
                        header.divider = Some(place);
                    } else {
                        header.divider = usize::try_from(l as i32).ok();
                    }
                    redraw(window);
                    header.divider.map_or(u64::MAX, |place| place as u64)
                }
                hdm::DRAG_IMAGE => 0,
                hdm::SET_MARGIN => core::mem::replace(&mut header.margin, w as i32) as u64,
                hdm::MARGIN => header.margin as u64,
                hdm::FOCUSED => header.focused as u64,
                hdm::SET_FOCUSED => {
                    header.focused = l as i32;
                    1
                }
                wm::SET_UNICODE => {
                    let old = header.is_wide;
                    header.is_wide = w != 0;
                    old as u64
                }
                wm::GET_UNICODE => header.is_wide as u64,
                wm::SET_FONT => {
                    header.font = w;
                    redraw(window);
                    0
                }
                wm::GET_FONT => header.font,
                wm::LEFT_DOWN => {
                    pressed(window, low(l), high(l));
                    0
                }
                wm::LEFT_DOUBLE => {
                    let (column, flags) = header.at(&client(window), low(l), high(l));
                    if column >= 0 {
                        let code = match flags & (hit::DIVIDER | hit::DIVIDER_OPEN) {
                            0 => hdn::DOUBLE_CLICK,
                            _ => hdn::DIVIDER_DOUBLE,
                        };
                        tell(window, code, column as usize, None);
                    }
                    0
                }
                wm::MOUSE_MOVE => {
                    moved(window, low(l), high(l));
                    0
                }
                wm::MOUSE_LEAVE => {
                    header.hot = None;
                    redraw(window);
                    0
                }
                wm::LEFT_UP => {
                    released(window, low(l), high(l));
                    0
                }
                wm::RIGHT_UP => {
                    notify(window, nm::RIGHT_CLICK);
                    DefWindowProcW(window, message, w, l)
                }
                wm::CAPTURE_CHANGED => {
                    if l != window {
                        (header.action, header.divider) = (None, None);
                        redraw(window);
                    }
                    0
                }
                wm::SET_CURSOR => {
                    const SIZE: u64 = 32644;
                    let at = pointer_in(window);
                    let (_, flags) = header.at(&client(window), at.x, at.y);
                    let is_sizing = flags & (hit::DIVIDER | hit::DIVIDER_OPEN) != 0;
                    if is_sizing && style_of(window) & style::NO_SIZING == 0 {
                        SetCursor(LoadCursorW(0, SIZE));
                        return 1;
                    }
                    DefWindowProcW(window, message, w, l)
                }
                wm::SIZE => {
                    redraw(window);
                    0
                }
                wm::ERASE_BACKGROUND => 1,
                wm::PAINT | wm::PRINT_CLIENT => {
                    paint(window, w, header.font, |context, area, _| {
                        draw(window, context, area)
                    });
                    0
                }
                _ => shared(window, message, w, l),
            }
        }
    }
}

fn draw(window: u64, context: u64, whole: &Rect) {
    fill(context, whole, theme::window());
    let bottom = Rect::new(0, whole.bottom - 1, whole.right, whole.bottom);
    fill(context, &bottom, theme::line());
    let mut custom = Custom {
        stage: stage::BEFORE,
        context,
        area: *whole,
        ..Custom::default()
    };
    let asked = ask(window, &mut custom);
    if asked & answer::SKIP != 0 {
        return;
    }
    let Some(header) = state::<Header>(window) else {
        return;
    };
    let areas = header.areas(whole.bottom);
    for (at, area) in areas.iter().enumerate() {
        let Some(header) = state::<Header>(window) else {
            return;
        };
        let Some(column) = header.columns.get(at).cloned() else {
            return;
        };
        let is_pressed = matches!(header.action,
            Some(Action::Pressed { column, .. }) if column == at);
        let (images, is_hot) = (header.images, header.hot == Some(at));
        let mut custom = Custom {
            stage: stage::ITEM | stage::BEFORE,
            context,
            area: *area,
            item: at as u64,
            state: if is_pressed { item_state::SELECTED } else { 0 },
            data: column.data,
            ..Custom::default()
        };
        // SAFETY: what is saved is restored when the column is finished.
        let saved = unsafe { SaveDC(context) };
        let answer = match asked & answer::EACH_ITEM {
            0 => 0,
            _ => ask(window, &mut custom),
        };
        if answer & answer::SKIP == 0 {
            // SAFETY: the context is that of this drawing.
            let color = unsafe { SetTextColor(context, 0) };
            // If the program has set a color, its own is used.
            let color = if color == 0 {
                theme::header_text()
            } else {
                color
            };
            column.draw(
                window,
                context,
                (at, area),
                (is_pressed, is_hot),
                images,
                color,
            );
        }
        // SAFETY: it is what has just been saved.
        unsafe { RestoreDC(context, saved) };
        if answer & answer::AFTER != 0 {
            custom.stage = stage::ITEM | stage::AFTER;
            ask(window, &mut custom);
        }
    }
    let Some(header) = state::<Header>(window) else {
        return;
    };
    if let Some(place) = header.divider {
        let x = match header.order.get(place) {
            Some(&at) => areas.get(at).map_or(0, |area| area.left),
            None => areas.iter().map(|area| area.right).max().unwrap_or(0),
        };
        fill(
            context,
            &Rect::sized(x - 1, 0, 2, whole.bottom),
            theme::accent(),
        );
    }
    if asked & answer::AFTER != 0 {
        custom.stage = stage::AFTER;
        ask(window, &mut custom);
    }
}

impl Column {
    fn draw(
        &self,
        window: u64,
        context: u64,
        (at, area): (usize, &Rect),
        (is_pressed, is_hot): (bool, bool),
        images: u64,
        color: u32,
    ) {
        let inside = Rect::new(area.left, area.top, area.right - 1, area.bottom - 1);
        if is_pressed || is_hot {
            let back = match is_pressed {
                true => theme::header_pressed(),
                false => theme::header_hot(),
            };
            fill(context, &inside, back);
        }
        let line = Rect::new(area.right - 1, area.top, area.right, area.bottom);
        fill(context, &line, theme::line());
        if self.format & fmt::OWNER_DRAW != 0 {
            let id = crate::base::id_of(window);
            let mut item = crate::status::DrawItem {
                kind: 100,
                id: id as u32,
                item: at as u32,
                action: 1,
                state: is_pressed as u32,
                window,
                context,
                area: *area,
                data: self.data,
            };
            let data = &raw mut item as u64;
            crate::base::send(parent_of(window), wm::DRAW_ITEM, id, data);
            return;
        }
        let mut space = Rect::new(area.left + 6, area.top, area.right - 6, area.bottom - 1);
        if self.format & fmt::CHECK_BOX != 0 {
            let y = (area.top + area.bottom - 13) / 2;
            let place = Rect::sized(space.left, y, 13, 13);
            check_box(context, &place, self.format & fmt::CHECKED != 0, false);
            space.left += 18;
        }
        if self.format & fmt::SPLIT != 0 && is_hot {
            let place = Rect::new(area.right - 18, area.top, area.right, area.bottom);
            chevron(context, &place, Direction::Down, 3, theme::arrow());
            space.right -= 14;
        }
        if self.format & fmt::IMAGE != 0
            && let Some((width, height)) = size_of_images(images)
        {
            let y = (area.top + area.bottom - height) / 2;
            let x = match self.format & fmt::IMAGE_ON_RIGHT {
                0 => {
                    space.left += width + 4;
                    space.left - width - 4
                }
                _ => {
                    space.right -= width + 4;
                    space.right + 4
                }
            };
            ImageList_Draw(images, self.image, context, x, y, 1);
        }
        if self.format & (fmt::SORT_UP | fmt::SORT_DOWN) != 0 {
            let direction = match self.format & fmt::SORT_UP {
                0 => Direction::Down,
                _ => Direction::Up,
            };
            let place = Rect::sized(area.left, area.top, area.width(), 7);
            chevron(context, &place, direction, 3, theme::arrow());
        }
        let align = match self.format & fmt::ALIGN {
            fmt::RIGHT => format::RIGHT,
            fmt::CENTER => format::CENTER,
            _ => 0,
        };
        if contains(&space, space.left, space.top) {
            text(context, &self.text, &space, format::LINE | align, color);
        }
    }
}

/// Width needed by the title of a column.
pub fn title_width(font: u64, title: &[u16]) -> i32 {
    measuring(font, |context| crate::draw::measure(context, title).x) + 12
}

/// Place and format of each column, for the list below it.
pub fn columns(window: u64) -> Vec<(Rect, i32)> {
    let Some(header) = state::<Header>(window) else {
        return Vec::new();
    };
    let formats = header.columns.iter().map(|column| column.format);
    header.areas(1).into_iter().zip(formats).collect()
}

pub fn title(window: u64, at: usize) -> Vec<u16> {
    let header = state::<Header>(window);
    let column = header.and_then(|header| header.columns.get(at));
    column.map_or(Vec::new(), |column| column.text.clone())
}
