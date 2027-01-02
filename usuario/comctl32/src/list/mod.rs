//! `SysListView32`: a list with icons, in several columns or with details.
//!
//! `mod.rs` keeps the items and handles the messages, `place.rs` says where each thing goes,
//! `input.rs` takes care of the mouse and the keyboard, `groups.rs` of the groups, and `draw.rs`
//! draws it.

mod draw;
mod groups;
mod input;
mod messages;
mod place;

use crate::base::{
    Control, Given, Header as Notice, Typed, client, create, dispatch, give_text, notify_with,
    parent_of, read_text, redraw, redraw_part, send, sorted, state, style_of, wants_wide,
};
use crate::draw::{DEFAULT_COLOR, NO_COLOR, theme};
use crate::header::{self, hdm};
use crate::native::*;
use alloc::vec::Vec;

use groups::{Groups, Layout, NO_GROUP};
use place::Place;

/// Estilos.
pub mod style {
    pub const VIEW: u32 = 0x3;
    pub const SINGLE: u32 = 0x4;
    pub const SHOW_SELECTION: u32 = 0x8;
    pub const SORT_ASCENDING: u32 = 0x10;
    pub const SORT_DESCENDING: u32 = 0x20;
    pub const SHARE_IMAGES: u32 = 0x40;
    pub const NO_WRAP: u32 = 0x80;
    pub const AUTO_ARRANGE: u32 = 0x100;
    pub const EDIT_LABELS: u32 = 0x200;
    pub const OWNER_DRAWN: u32 = 0x400;
    pub const OWNER_DATA: u32 = 0x1000;
    pub const NO_SCROLL: u32 = 0x2000;
    pub const NO_HEADER: u32 = 0x4000;
    pub const NO_SORT_HEADER: u32 = 0x8000;
}

/// Extended styles specific to the list.
pub mod extended {
    pub const GRID: u32 = 0x1;
    pub const SUBITEM_IMAGES: u32 = 0x2;
    pub const CHECK_BOXES: u32 = 0x4;
    pub const HEADER_DRAG: u32 = 0x10;
    pub const FULL_ROW: u32 = 0x20;
    pub const ONE_CLICK: u32 = 0x40;
    /// Without names below the icons.
    pub const HIDE_LABELS: u32 = 0x2_0000;
}

/// State of an item.
pub mod is {
    pub const FOCUSED: u32 = 1;
    pub const SELECTED: u32 = 2;
    pub const CUT: u32 = 4;
    pub const DROP_TARGET: u32 = 8;
    pub const OVERLAY: u32 = 0xF00;
    pub const IMAGE: u32 = 0xF000;
}

pub mod mask {
    pub const TEXT: u32 = 0x1;
    pub const IMAGE: u32 = 0x2;
    pub const DATA: u32 = 0x4;
    pub const STATE: u32 = 0x8;
    pub const INDENT: u32 = 0x10;
    pub const GROUP: u32 = 0x100;
    pub const DO_NOT_ASK: u32 = 0x800;
}

pub mod view {
    pub const ICONS: u32 = 0;
    pub const REPORT: u32 = 1;
    pub const SMALL: u32 = 2;
    pub const LIST: u32 = 3;
    pub const TILES: u32 = 4;
}

/// Avisos.
pub mod lvn {
    pub const CHANGING: i32 = -100;
    pub const CHANGED: i32 = -101;
    pub const INSERTED: i32 = -102;
    pub const DELETED: i32 = -103;
    pub const DELETE_ALL: i32 = -104;
    pub const COLUMN_CLICK: i32 = -108;
    pub const BEGIN_DRAG: i32 = -109;
    pub const BEGIN_RIGHT_DRAG: i32 = -111;
    pub const CACHE_HINT: i32 = -113;
    pub const ACTIVATE: i32 = -114;
    pub const RANGE_CHANGED: i32 = -115;
    pub const KEY_DOWN: i32 = -155;
    pub const MARQUEE: i32 = -156;
    pub const BEGIN_SCROLL: i32 = -180;
    pub const END_SCROLL: i32 = -181;
    pub const GROUP_INFO: i32 = -188;
    /// Those that carry text: the form ending in `A` and the one ending in `W`.
    pub const BEGIN_EDIT: [i32; 2] = [-105, -175];
    pub const END_EDIT: [i32; 2] = [-106, -176];
    pub const GET_INFO: [i32; 2] = [-150, -177];
    pub const FIND: [i32; 2] = [-152, -179];
    pub const SEARCH: [i32; 2] = [-162, -163];
}

/// Image requested when drawing, and no image.
const ASK_IMAGE: i32 = -1;

/// `LVITEM`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Raw {
    pub mask: u32,
    pub item: i32,
    pub column: i32,
    pub state: u32,
    pub state_mask: u32,
    pub text: u64,
    pub room: i32,
    pub image: i32,
    pub data: u64,
    pub indent: i32,
    pub group: i32,
    pub columns: u32,
    pub column_list: u64,
    pub formats: u64,
    pub group_index: i32,
}

/// `NMLISTVIEW`.
#[repr(C)]
#[derive(Default)]
struct Change {
    header: Notice,
    item: i32,
    column: i32,
    new: u32,
    old: u32,
    changed: u32,
    at: Point,
    data: u64,
}

/// `NMLVDISPINFO`.
#[repr(C)]
struct Info {
    header: Notice,
    item: Raw,
}

/// A text that is set, or that the program gives each time.
#[derive(Clone)]
pub enum Text {
    Own(Vec<u16>),
    Ask,
}

impl Default for Text {
    fn default() -> Self {
        Self::Own(Vec::new())
    }
}

impl Text {
    pub unsafe fn read(text: u64, is_narrow: bool) -> Self {
        match text {
            u64::MAX => Self::Ask,
            text => Self::Own(unsafe { read_text(text, is_narrow) }),
        }
    }
}

#[derive(Clone, Default)]
struct Cell {
    text: Text,
    image: i32,
}

impl Cell {
    /// One other than the first that the program has not set: it gives its text each time.
    /// 7-Zip never sets them.
    const fn unset() -> Self {
        Self {
            text: Text::Ask,
            image: -2,
        }
    }
}

#[derive(Clone, Default)]
struct Item {
    /// One per column; the missing ones are like `Cell::unset`.
    cells: Vec<Cell>,
    state: u32,
    data: u64,
    indent: i32,
    /// The number of its group.
    group: i32,
    /// Where the program has put it in the icon view.
    place: Option<Point>,
}

/// A column, with its position already calculated.
#[derive(Clone, Copy)]
struct Column {
    left: i32,
    width: i32,
    format: i32,
    subitem: i32,
}

pub struct List {
    items: Vec<Item>,
    /// State of each item in the lists kept by the program.
    states: Vec<u16>,
    columns: Vec<Column>,
    header: u64,
    view: u32,
    extended: u32,
    font: u64,
    is_wide: bool,
    /// Normal, small and state ones.
    images: [u64; 3],
    focus: i32,
    mark: i32,
    /// How far it has scrolled, in pixels.
    scroll: Point,
    /// The interior without the bars, and everything else that depends on the size.
    place: Place,
    /// Row height requested by the program that draws its own.
    asked_height: Option<i32>,
    spacing: Option<Point>,
    back: u32,
    text_color: u32,
    text_back: u32,
    callback_mask: u32,
    hot: i32,
    typed: Typed,
    editing: Option<(i32, u64)>,
    band: Option<Rect>,
    has_focus: bool,
    hover_time: u32,
    tips: u64,
    /// Item whose name will be edited if no double click arrives.
    waiting: i32,
    groups: Groups,
    /// With the groups in view, where each item goes.
    layout: Option<Layout>,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<List>(window, message, w, l) }
}

fn list<'a>(window: u64) -> Option<&'a mut List> {
    state::<List>(window)
}

impl List {
    fn count(&self) -> i32 {
        self.items.len().max(self.states.len()) as i32
    }

    fn has(&self, at: i32) -> bool {
        at >= 0 && at < self.count()
    }

    /// Is it one of the columns after the first?
    fn has_column(&self, column: i32) -> bool {
        column > 0 && (column as usize) < self.columns.len()
    }

    fn own_state(&self, at: i32) -> u32 {
        let at = at as usize;
        match self.items.get(at) {
            Some(item) => item.state,
            None => self.states.get(at).copied().unwrap_or(0) as u32,
        }
    }

    fn state_of(&self, at: i32) -> u32 {
        self.own_state(at) & !is::FOCUSED | (self.focus == at && at >= 0) as u32
    }

    fn put_state(&mut self, at: i32, value: u32, mask: u32) {
        let state = self.own_state(at) & !mask | value & mask;
        let index = at as usize;
        if let Some(item) = self.items.get_mut(index) {
            item.state = state;
        } else if let Some(old) = self.states.get_mut(index) {
            *old = state as u16;
        }
        if mask & is::FOCUSED != 0 {
            if value & is::FOCUSED != 0 {
                self.focus = at;
                if self.mark == -1 {
                    self.mark = at;
                }
            } else if self.focus == at {
                self.focus = -1;
            }
        }
    }

    fn is_selected(&self, at: i32) -> bool {
        self.own_state(at) & is::SELECTED != 0
    }

    fn selected(&self) -> impl Iterator<Item = i32> + '_ {
        (0..self.count()).filter(|&at| self.is_selected(at))
    }

    fn data_of(&self, at: i32) -> u64 {
        self.items.get(at as usize).map_or(0, |item| item.data)
    }

    fn has_extended(&self, flag: u32) -> bool {
        self.extended & flag != 0
    }
}

fn is_virtual(window: u64) -> bool {
    style_of(window) & style::OWNER_DATA != 0
}

// Avisos.

fn tell(window: u64, code: i32, at: i32, new: u32, old: u32) -> u64 {
    let mut change = Change {
        item: at,
        new,
        old,
        changed: mask::STATE,
        data: list(window).map_or(0, |list| list.data_of(at)),
        ..Change::default()
    };
    notify_with(window, code, &mut change)
}

/// Notifies that the text of an item has changed.
fn tell_text(window: u64, at: i32) {
    for code in [lvn::CHANGING, lvn::CHANGED] {
        let mut change = Change {
            item: at,
            changed: mask::TEXT,
            data: list(window).map_or(0, |list| list.data_of(at)),
            ..Change::default()
        };
        notify_with(window, code, &mut change);
    }
}

/// Notifies something about an item, without a state change.
fn tell_item(window: u64, code: i32, at: i32, column: i32, point: Point, data: u64) -> u64 {
    let mut change = Change {
        item: at,
        column,
        at: point,
        data,
        ..Change::default()
    };
    notify_with(window, code, &mut change)
}

fn is_wide(window: u64) -> bool {
    list(window).is_none_or(|list| list.is_wide)
}

/// The code of a notification with text, depending on what the program understands.
fn form(window: u64, codes: [i32; 2]) -> i32 {
    codes[is_wide(window) as usize]
}

/// Asks the program for the text and the image of a cell.
fn ask(window: u64, at: i32, column: i32, wanted: u32) -> Found {
    const ROOM: usize = 1024;
    let mut buffer = alloc::vec![0u16; ROOM];
    let is_wide = is_wide(window);
    let mut info = Info {
        header: Notice::default(),
        item: Raw {
            mask: wanted,
            item: at,
            column,
            text: match wanted & mask::TEXT {
                0 => 0,
                _ => buffer.as_mut_ptr() as u64,
            },
            room: ROOM as i32,
            data: list(window).map_or(0, |list| list.data_of(at)),
            ..Raw::default()
        },
    };
    notify_with(window, form(window, lvn::GET_INFO), &mut info);
    let text = match (wanted & mask::TEXT, info.item.text) {
        (0, _) | (_, u64::MAX) => Vec::new(),
        // SAFETY: the program leaves a text in what it is given or changes the pointer.
        (_, text) => unsafe { read_text(text, !is_wide) },
    };
    Found {
        text,
        image: info.item.image,
        state: info.item.state,
        indent: info.item.indent,
        group: info.item.group,
    }
}

/// What the program answers about a cell.
#[derive(Default)]
struct Found {
    text: Vec<u16>,
    image: i32,
    state: u32,
    indent: i32,
    group: i32,
}

/// Text of a cell, its own or requested.
fn text_of(window: u64, at: i32, column: i32) -> Vec<u16> {
    let Some(list) = list(window).filter(|list| list.has(at)) else {
        return Vec::new();
    };
    match list.items.get(at as usize) {
        Some(item) => match item.cells.get(column as usize).map(|cell| &cell.text) {
            Some(Text::Own(text)) => text.clone(),
            Some(Text::Ask) => ask(window, at, column, mask::TEXT).text,
            None if list.has_column(column) => ask(window, at, column, mask::TEXT).text,
            None => Vec::new(),
        },
        None => ask(window, at, column, mask::TEXT).text,
    }
}

/// Text, image and indent of a cell to draw it, with a single query.
fn contents(window: u64, at: i32, column: i32) -> Found {
    let Some(list) = list(window).filter(|list| list.has(at)) else {
        return Found::default();
    };
    let Some(item) = list.items.get(at as usize) else {
        let wanted = match column {
            0 => mask::TEXT | mask::IMAGE | mask::INDENT,
            _ if list.has_extended(extended::SUBITEM_IMAGES) => mask::TEXT | mask::IMAGE,
            _ => mask::TEXT,
        };
        return ask(window, at, column, wanted);
    };
    let cell = match item.cells.get(column as usize) {
        Some(cell) => cell.clone(),
        None if list.has_column(column) => Cell::unset(),
        None => {
            return Found {
                image: -2,
                ..Found::default()
            };
        }
    };
    let indent = if column == 0 { item.indent } else { 0 };
    let mut wanted = 0;
    if matches!(cell.text, Text::Ask) {
        wanted |= mask::TEXT;
    }
    if cell.image == ASK_IMAGE && (column == 0 || list.has_extended(extended::SUBITEM_IMAGES)) {
        wanted |= mask::IMAGE;
    }
    let mut found = match wanted {
        0 => Found::default(),
        _ => ask(window, at, column, wanted),
    };
    if let Text::Own(text) = cell.text {
        found.text = text;
    }
    if wanted & mask::IMAGE == 0 {
        found.image = cell.image;
    }
    found.indent = indent;
    found
}

// Estado.

/// Changes part of the state of an item, or of all with -1, with its notifications.
fn change_state(window: u64, at: i32, value: u32, mask: u32) -> bool {
    let style = style_of(window);
    let is_virtual = is_virtual(window);
    let Some(found) = list(window) else {
        return false;
    };
    if at < 0 {
        change_all(window, value, mask);
        return true;
    }
    if !found.has(at) {
        return false;
    }
    let mask = mask & (0xFFFF);
    let (old, new) = (found.state_of(at) & mask, value & mask);
    if style & style::SINGLE != 0 && new & !old & is::SELECTED != 0 {
        let others: Vec<i32> = found.selected().filter(|&other| other != at).collect();
        for other in others {
            change_state(window, other, 0, is::SELECTED);
        }
    }
    if !is_virtual && tell(window, lvn::CHANGING, at, new, old) != 0 {
        return false;
    }
    if new == old {
        return true;
    }
    if new & !old & is::FOCUSED != 0 {
        unfocus(window);
    }
    let Some(found) = list(window).filter(|list| list.has(at)) else {
        return false;
    };
    found.put_state(at, new, mask);
    redraw_item(window, at);
    tell(window, lvn::CHANGED, at, new, old);
    true
}

fn change_all(window: u64, value: u32, mask: u32) {
    let is_virtual = is_virtual(window);
    let Some(found) = list(window) else {
        return;
    };
    // The keyboard can only be on one.
    let mask = mask & !(is::FOCUSED & value);
    if mask == 0 {
        return;
    }
    if is_virtual {
        for at in 0..found.count() {
            found.put_state(at, value, mask);
        }
        redraw(window);
        tell(window, lvn::CHANGED, -1, value & mask, !value & mask);
        return;
    }
    for at in 0..found.count() {
        if list(window).is_some_and(|list| list.has(at) && list.state_of(at) & mask != value & mask)
        {
            change_state(window, at, value, mask);
        }
    }
}

fn unfocus(window: u64) {
    if let Some(focus) = list(window).map(|list| list.focus)
        && focus >= 0
    {
        change_state(window, focus, 0, is::FOCUSED);
    }
}

fn deselect_all(window: u64) {
    if list(window).is_some_and(|list| list.selected().next().is_some()) {
        change_state(window, -1, 0, is::SELECTED);
    }
}

/// Leaves only one item selected, with the keyboard on it.
fn select_only(window: u64, at: i32) {
    if style_of(window) & style::SINGLE == 0 {
        deselect_all(window);
    }
    if list(window).is_some_and(|list| list.focus != at) {
        unfocus(window);
    }
    change_state(window, at, is::SELECTED | is::FOCUSED, 3);
}

/// Selects from the mark to an item, and deselects the others.
fn select_range(window: u64, at: i32) {
    let is_virtual = is_virtual(window);
    let Some(found) = list(window) else {
        return;
    };
    let mark = if found.has(found.mark) {
        found.mark
    } else {
        at
    };
    if !is_virtual && found.layout.is_some() {
        select_shown_range(window, mark, at);
        return;
    }
    let (first, last) = (mark.min(at), mark.max(at));
    let outside: Vec<i32> = found
        .selected()
        .filter(|&other| other < first || other > last)
        .collect();
    if is_virtual {
        if !outside.is_empty() {
            deselect_all(window);
        }
        if let Some(found) = list(window) {
            for other in first..=last {
                found.put_state(other, is::SELECTED, is::SELECTED);
            }
        }
        // `NMLVODSTATECHANGE`.
        #[repr(C)]
        struct Range {
            header: Notice,
            numbers: [i32; 4],
        }
        let mut range = Range {
            header: Notice::default(),
            numbers: [first, last, is::SELECTED as i32, 0],
        };
        notify_with(window, lvn::RANGE_CHANGED, &mut range);
        redraw(window);
    } else {
        for other in outside {
            change_state(window, other, 0, is::SELECTED);
        }
        for other in first..=last {
            change_state(window, other, is::SELECTED, is::SELECTED);
        }
    }
    if list(window).is_some_and(|list| list.focus != at) {
        unfocus(window);
    }
    change_state(window, at, is::SELECTED | is::FOCUSED, 3);
}

/// The same with groups: what counts is the order in which they are seen.
fn select_shown_range(window: u64, mark: i32, at: i32) {
    let Some(found) = list(window) else {
        return;
    };
    let (mark, to) = (found.position(mark), found.position(at));
    let range = mark.min(to)..=mark.max(to);
    let wanted: Vec<(i32, bool)> = (0..found.count())
        .map(|other| (other, range.contains(&found.position(other))))
        .collect();
    for (other, is_in) in wanted {
        let value = if is_in { is::SELECTED } else { 0 };
        change_state(window, other, value, is::SELECTED);
    }
    if list(window).is_some_and(|list| list.focus != at) {
        unfocus(window);
    }
    change_state(window, at, is::SELECTED | is::FOCUSED, 3);
}

/// Moves the check box of an item to the next image.
fn toggle_check(window: u64, at: i32) {
    let Some(found) = list(window).filter(|list| list.has(at)) else {
        return;
    };
    let count = match found.images[2] {
        0 => 2,
        images => crate::images::ImageList_GetImageCount(images) as u32,
    };
    let now = found.own_state(at) >> 12 & 0xF;
    let next = now % count.max(1) + 1;
    change_state(window, at, next << 12, is::IMAGE);
}

fn redraw_item(window: u64, at: i32) {
    if let Some(area) = list(window).and_then(|list| list.bounds(window, at)) {
        redraw_part(window, &area);
    }
}

// Elementos.

fn insert(window: u64, raw: &Raw, is_narrow: bool) -> i32 {
    let style = style_of(window);
    let Some(found) = list(window) else {
        return -1;
    };
    if raw.item < 0 || raw.column != 0 {
        return -1;
    }
    if style & style::OWNER_DATA != 0 {
        return 0;
    }
    // SAFETY: `mask` says which fields are valid.
    let text = match raw.mask & mask::TEXT {
        0 => Text::default(),
        _ => unsafe { Text::read(raw.text, is_narrow) },
    };
    let mut at = raw.item.min(found.count());
    if style & (style::SORT_ASCENDING | style::SORT_DESCENDING) != 0
        && let Text::Own(own) = &text
    {
        let is_ascending = style & style::SORT_ASCENDING != 0;
        at = found.items.partition_point(|item| {
            let Some(Text::Own(other)) = item.cells.first().map(|cell| &cell.text) else {
                return true;
            };
            let order = crate::base::compare(other, own);
            if is_ascending {
                order.is_le()
            } else {
                order.is_ge()
            }
        }) as i32;
    }
    let item = Item {
        cells: alloc::vec![Cell {
            text,
            image: if raw.mask & mask::IMAGE != 0 {
                raw.image
            } else {
                0
            },
        }],
        state: 0,
        data: if raw.mask & mask::DATA != 0 {
            raw.data
        } else {
            0
        },
        indent: if raw.mask & mask::INDENT != 0 {
            raw.indent
        } else {
            0
        },
        group: match raw.mask & mask::GROUP {
            0 => NO_GROUP,
            _ => raw.group,
        },
        place: None,
    };
    found.items.insert(at as usize, item);
    for index in [&mut found.focus, &mut found.mark] {
        if *index >= at {
            *index += 1;
        }
    }
    found.arrange(window);
    if found.view == view::REPORT && found.layout.is_none() {
        // Only what is left from here down changes.
        if let Some(area) = found.bounds(window, at) {
            let whole = client(window);
            redraw_part(window, &Rect::new(0, area.top, whole.right, whole.bottom));
        }
    } else {
        redraw(window);
    }
    if found.has_extended(extended::CHECK_BOXES) {
        change_state(window, at, 0x1000, is::IMAGE);
    }
    if raw.mask & mask::GROUP != 0 && raw.group == groups::ASK_GROUP {
        let asked = ask(window, at, 0, mask::GROUP).group;
        if let Some(found) = list(window)
            && let Some(item) = found.items.get_mut(at as usize)
        {
            item.group = asked;
            found.arrange(window);
            redraw(window);
        }
    }
    tell_item(window, lvn::INSERTED, at, 0, Point::default(), 0);
    if raw.mask & mask::STATE != 0 && raw.state & raw.state_mask != 0 {
        change_state(window, at, raw.state, raw.state_mask);
    }
    at
}

fn delete(window: u64, at: i32) -> bool {
    if list(window).is_none_or(|list| !list.has(at)) {
        return false;
    }
    end_edit(window);
    if is_virtual(window) {
        // When the name edit ends, the program may have removed items.
        let Some(found) = list(window).filter(|list| list.has(at)) else {
            return false;
        };
        found.states.remove(at as usize);
        for index in [&mut found.focus, &mut found.mark] {
            if *index > at || *index >= found.states.len() as i32 {
                *index -= 1;
            }
        }
        found.arrange(window);
        redraw(window);
        return true;
    }
    change_state(window, at, 0, is::SELECTED);
    let Some(found) = list(window).filter(|list| list.has(at)) else {
        return false;
    };
    if found.focus == at {
        match at {
            at if at + 1 < found.count() => change_state(window, at + 1, is::FOCUSED, is::FOCUSED),
            0 => {
                found.focus = -1;
                true
            }
            at => change_state(window, at - 1, is::FOCUSED, is::FOCUSED),
        };
    }
    let data = list(window).map_or(0, |list| list.data_of(at));
    tell_item(window, lvn::DELETED, at, 0, Point::default(), data);
    let Some(found) = list(window).filter(|list| list.has(at)) else {
        return true;
    };
    found.items.remove(at as usize);
    for index in [&mut found.focus, &mut found.mark] {
        if *index > at {
            *index -= 1;
        }
    }
    if found.mark >= found.count() {
        found.mark = -1;
    }
    found.arrange(window);
    redraw(window);
    true
}

fn delete_all(window: u64) {
    end_edit(window);
    if is_virtual(window) {
        if let Some(found) = list(window) {
            found.states.clear();
        }
    } else {
        // Answers whether it does not want to be notified of each one.
        let is_quiet = tell_item(window, lvn::DELETE_ALL, -1, 0, Point::default(), 0) != 0;
        loop {
            let Some(found) = list(window) else {
                return;
            };
            let at = found.count() - 1;
            if at < 0 {
                break;
            }
            let data = found.data_of(at);
            if !is_quiet {
                tell_item(window, lvn::DELETED, at, 0, Point::default(), data);
            }
            if let Some(found) = list(window) {
                found.items.truncate(at as usize);
            }
        }
    }
    if let Some(found) = list(window) {
        (found.focus, found.mark) = (-1, -1);
        found.scroll = Point::default();
        found.arrange(window);
    }
    redraw(window);
}

/// Changes an item or one of its cells.
fn set_item(window: u64, raw: &Raw, is_narrow: bool) -> bool {
    let Some(found) = list(window).filter(|list| list.has(raw.item)) else {
        return false;
    };
    if raw.column < 0 || raw.column > 0 && raw.column as usize >= found.columns.len() {
        return false;
    }
    if let Some(item) = found.items.get_mut(raw.item as usize) {
        let column = raw.column as usize;
        if item.cells.len() <= column {
            item.cells.resize(column + 1, Cell::unset());
        }
        if raw.mask & mask::TEXT != 0 {
            // SAFETY: `mask` says so.
            item.cells[column].text = unsafe { Text::read(raw.text, is_narrow) };
        }
        if raw.mask & mask::IMAGE != 0 {
            item.cells[column].image = raw.image;
        }
        if raw.mask & mask::DATA != 0 && column == 0 {
            item.data = raw.data;
        }
        if raw.mask & mask::INDENT != 0 {
            item.indent = raw.indent;
        }
        if raw.mask & mask::GROUP != 0 && column == 0 {
            item.group = raw.group;
            found.arrange(window);
            redraw(window);
        }
        if raw.mask & (mask::TEXT | mask::IMAGE | mask::INDENT) != 0 {
            redraw_item(window, raw.item);
        }
    } else if raw.mask & mask::TEXT != 0 {
        return false;
    }
    if raw.mask & mask::STATE != 0 && raw.column == 0 {
        change_state(window, raw.item, raw.state, raw.state_mask);
    }
    true
}

unsafe fn get_item(window: u64, raw: &mut Raw, is_narrow: bool) -> bool {
    let Some(found) = list(window).filter(|list| list.has(raw.item)) else {
        return false;
    };
    if raw.mask & mask::STATE != 0 {
        raw.state = found.state_of(raw.item) & raw.state_mask;
    }
    if raw.mask & mask::DATA != 0 {
        raw.data = found.data_of(raw.item);
    }
    let cell = found.items.get(raw.item as usize);
    let cell = cell.and_then(|item| item.cells.get(raw.column.max(0) as usize));
    if raw.mask & mask::INDENT != 0 {
        raw.indent = found
            .items
            .get(raw.item as usize)
            .map_or(0, |item| item.indent);
    }
    if raw.mask & mask::GROUP != 0 {
        let item = found.items.get(raw.item as usize);
        raw.group = item.map_or(NO_GROUP, |item| item.group);
    }
    let image = cell.map(|cell| cell.image);
    if raw.mask & mask::IMAGE != 0 {
        raw.image = match image {
            Some(ASK_IMAGE) if raw.mask & mask::DO_NOT_ASK == 0 => {
                ask(window, raw.item, raw.column, mask::IMAGE).image
            }
            Some(image) => image,
            None if is_virtual(window) => ask(window, raw.item, raw.column, mask::IMAGE).image,
            None => 0,
        };
    }
    if raw.mask & mask::TEXT != 0 {
        let text = text_of(window, raw.item, raw.column);
        unsafe { give_text(&text, raw.text, raw.room, is_narrow) };
    }
    true
}

// Columnas.

fn refresh_columns(window: u64) {
    let Some(found) = list(window) else {
        return;
    };
    let old: Vec<i32> = found.columns.iter().map(|column| column.subitem).collect();
    found.columns = header::columns(found.header)
        .iter()
        .enumerate()
        .map(|(at, (area, format))| Column {
            left: area.left,
            width: area.width(),
            format: *format,
            subitem: old.get(at).copied().unwrap_or(at as i32),
        })
        .collect();
    found.arrange(window);
    redraw(window);
}

/// `LVCOLUMN`.
#[repr(C)]
struct RawColumn {
    mask: u32,
    format: i32,
    width: i32,
    text: u64,
    room: i32,
    subitem: i32,
    image: i32,
    order: i32,
    minimum: i32,
    default: i32,
    ideal: i32,
}

mod column_mask {
    pub const FORMAT: u32 = 0x1;
    pub const WIDTH: u32 = 0x2;
    pub const TEXT: u32 = 0x4;
    pub const SUBITEM: u32 = 0x8;
    pub const IMAGE: u32 = 0x10;
    pub const ORDER: u32 = 0x20;
}

/// Passes the fields of a column to those of the header. `now` is the format it has.
fn for_header(raw: &RawColumn, at: i32, now: i32) -> header::Raw {
    const ALIGN: i32 = 3;
    const IMAGE_BITS: i32 = 0x1800;
    let mut out = header::Raw::default();
    for (from, to) in [
        (column_mask::FORMAT, header::mask::FORMAT),
        (column_mask::WIDTH, header::mask::WIDTH),
        (column_mask::TEXT, header::mask::TEXT),
        (column_mask::IMAGE, header::mask::IMAGE),
        (column_mask::ORDER, header::mask::ORDER),
    ] {
        if raw.mask & from != 0 {
            out.mask |= to;
        }
    }
    // The first is always left-aligned.
    let align = if at == 0 { 0 } else { raw.format & ALIGN };
    out.format = match raw.mask & column_mask::FORMAT {
        0 => now | header::fmt::STRING,
        _ => align | raw.format & IMAGE_BITS | header::fmt::STRING,
    };
    if raw.mask & column_mask::IMAGE != 0 {
        out.format |= header::fmt::IMAGE;
        out.mask |= header::mask::FORMAT;
    }
    out.width = raw.width;
    out.text = raw.text;
    out.room = raw.room;
    out.image = raw.image;
    out.order = raw.order;
    out
}

fn insert_column(window: u64, at: i32, raw: &RawColumn, is_narrow: bool) -> i32 {
    let Some(found) = list(window) else {
        return -1;
    };
    if at < 0 {
        return -1;
    }
    let at = at.min(found.columns.len() as i32);
    let mut new = for_header(raw, at, 0);
    if raw.mask & column_mask::WIDTH == 0 {
        (new.mask, new.width) = (new.mask | header::mask::WIDTH, 10);
    }
    new.mask |= header::mask::FORMAT;
    let message = if is_narrow {
        hdm::INSERT_A
    } else {
        hdm::INSERT_W
    };
    let count = found.columns.len();
    let subitem = match raw.mask & column_mask::SUBITEM {
        0 => 0,
        _ => raw.subitem,
    };
    let header = found.header;
    let added = send(header, message, at as u64, &raw const new as u64) as i32;
    let Some(found) = list(window) else {
        return -1;
    };
    let column = Column {
        left: 0,
        width: 0,
        format: 0,
        subitem,
    };
    found.columns.insert(added.max(0) as usize, column);
    if (at as usize) < count {
        for item in &mut found.items {
            if item.cells.len() > at as usize {
                item.cells.insert(at as usize, Cell::unset());
            }
        }
    }
    refresh_columns(window);
    added
}

fn delete_column(window: u64, at: usize) -> bool {
    let Some(found) = list(window).filter(|list| at < list.columns.len()) else {
        return false;
    };
    found.columns.remove(at);
    for item in &mut found.items {
        if at < item.cells.len() && item.cells.len() > 1 {
            item.cells.remove(at);
        }
    }
    let header = found.header;
    send(header, hdm::DELETE, at as u64, 0);
    refresh_columns(window);
    true
}

fn set_column(window: u64, at: usize, raw: &RawColumn, is_narrow: bool) -> bool {
    let Some(found) = list(window).filter(|list| at < list.columns.len()) else {
        return false;
    };
    if raw.mask & column_mask::SUBITEM != 0 {
        found.columns[at].subitem = raw.subitem;
    }
    let new = for_header(raw, at as i32, found.columns[at].format);
    let message = if is_narrow { hdm::SET_A } else { hdm::SET_W };
    let header = found.header;
    send(header, message, at as u64, &raw const new as u64);
    refresh_columns(window);
    true
}

unsafe fn get_column(window: u64, at: i32, raw: &mut RawColumn, is_narrow: bool) -> bool {
    const SEEN: i32 = 0x5E03;
    let Some(found) = list(window) else {
        return false;
    };
    let Some(column) = found.columns.get(at as usize).copied() else {
        return false;
    };
    if raw.mask & column_mask::FORMAT != 0 {
        raw.format = column.format & SEEN;
    }
    if raw.mask & column_mask::WIDTH != 0 {
        raw.width = column.width;
    }
    if raw.mask & column_mask::SUBITEM != 0 {
        raw.subitem = column.subitem;
    }
    if raw.mask & column_mask::TEXT != 0 {
        let title = header::title(found.header, at as usize);
        unsafe { give_text(&title, raw.text, raw.room, is_narrow) };
    }
    if raw.mask & (column_mask::ORDER | column_mask::IMAGE) != 0 {
        let mut item = header::Raw {
            mask: header::mask::ORDER | header::mask::IMAGE,
            ..header::Raw::default()
        };
        let header = found.header;
        send(header, hdm::GET_W, at as u64, &raw mut item as u64);
        if raw.mask & column_mask::ORDER != 0 {
            raw.order = item.order;
        }
        if raw.mask & column_mask::IMAGE != 0 {
            raw.image = item.image;
        }
    }
    true
}

/// Width required by what is in a column.
fn content_width(window: u64, column: i32) -> i32 {
    /// With so many, measuring the visible ones is enough.
    const MANY: i32 = 5000;
    let Some(found) = list(window) else {
        return 0;
    };
    let (count, font) = (found.count(), found.font);
    let (first, last) = match count > MANY {
        true => found.visible(),
        false => (0, count),
    };
    let texts: Vec<Vec<u16>> = (first..last)
        .map(|at| text_of(window, at, column))
        .collect();
    let widest = crate::draw::measuring(font, |context| {
        let widths = texts
            .iter()
            .map(|text| crate::draw::measure(context, text).x);
        widths.max().unwrap_or(0)
    });
    let Some(found) = list(window) else {
        return 0;
    };
    match column {
        0 => widest + 8 + found.place.state_width + found.place.small.x,
        _ => widest + 12,
    }
}

fn set_column_width(window: u64, at: i32, width: i32) -> bool {
    const FIT: i32 = -1;
    const FIT_TITLE: i32 = -2;
    let Some(found) = list(window) else {
        return false;
    };
    if found.view == view::LIST && at == 0 {
        found.place.list_width = Some(width.max(1));
        found.arrange(window);
        redraw(window);
        return true;
    }
    if at < 0 || at as usize >= found.columns.len() {
        return false;
    }
    let (header, font) = (found.header, found.font);
    let width = match width {
        FIT => content_width(window, at),
        FIT_TITLE => {
            let title = header::title_width(font, &header::title(header, at as usize));
            let needed = content_width(window, at).max(title);
            let Some(found) = list(window) else {
                return false;
            };
            // The last one fills whatever is left.
            match at as usize + 1 == found.columns.len() {
                true => {
                    let columns = found.columns.iter().take(at as usize);
                    let others: i32 = columns.map(|column| column.width).sum();
                    needed.max(found.place.width - others)
                }
                false => needed,
            }
        }
        width => width.max(0),
    };
    let new = header::Raw {
        mask: header::mask::WIDTH,
        width,
        ..header::Raw::default()
    };
    send(header, hdm::SET_W, at as u64, &raw const new as u64);
    refresh_columns(window);
    true
}

// Buscar.

/// `LVFINDINFO`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawFind {
    flags: u32,
    text: u64,
    data: u64,
    at: Point,
    direction: u32,
}

fn find(window: u64, start: i32, raw: &RawFind, is_narrow: bool) -> i32 {
    const BY_DATA: u32 = 0x1;
    const STRING: u32 = 0x2;
    const SUBSTRING: u32 = 0x4;
    const PARTIAL: u32 = 0x8;
    const WRAP: u32 = 0x20;
    let count = list(window).map_or(0, |list| list.count());
    if is_virtual(window) {
        #[repr(C)]
        struct Search {
            header: Notice,
            start: i32,
            find: RawFind,
        }
        let mut search = Search {
            header: Notice::default(),
            start: start + 1,
            find: *raw,
        };
        return notify_with(window, form(window, lvn::FIND), &mut search) as i32;
    }
    let first = (start + 1).max(0);
    let tail = first..count;
    let head = 0..if raw.flags & WRAP != 0 {
        first.min(count)
    } else {
        0
    };
    if raw.flags & BY_DATA != 0 {
        let is_same = |&at: &i32| list(window).is_some_and(|list| list.data_of(at) == raw.data);
        return tail.chain(head).find(is_same).unwrap_or(-1);
    }
    if raw.flags & (STRING | PARTIAL | SUBSTRING) == 0 {
        return -1;
    }
    // SAFETY: the options say so.
    let wanted = crate::base::lower(&unsafe { read_text(raw.text, is_narrow) });
    let is_match = |&at: &i32| {
        let text = crate::base::lower(&text_of(window, at, 0));
        match raw.flags & (PARTIAL | SUBSTRING) {
            0 => text == wanted,
            _ => text.starts_with(&wanted),
        }
    };
    tail.chain(head).find(is_match).unwrap_or(-1)
}

/// The next one that meets what is requested.
fn next(window: u64, start: i32, flags: u32) -> i32 {
    const STATE: u32 = 0xF;
    const PREVIOUS: u32 = 0x20;
    const ABOVE: u32 = 0x100;
    const BELOW: u32 = 0x200;
    const LEFT: u32 = 0x400;
    const RIGHT: u32 = 0x800;
    let Some(found) = list(window) else {
        return -1;
    };
    // The requested states are in the same order as those of the item.
    let wanted = flags & STATE;
    let count = found.count();
    if wanted & is::FOCUSED != 0 {
        let is_fine = found.focus > start && found.state_of(found.focus) & wanted == wanted;
        return if is_fine { found.focus } else { -1 };
    }
    let step = |at: i32| -> i32 {
        if flags & (ABOVE | BELOW | LEFT | RIGHT) != 0 {
            let direction = match flags & (ABOVE | BELOW | LEFT | RIGHT) {
                ABOVE => key::UP,
                BELOW => key::DOWN,
                LEFT => key::LEFT,
                _ => key::RIGHT,
            };
            let next = found.neighbour(at, direction);
            if next == at { -1 } else { next }
        } else if flags & PREVIOUS != 0 {
            if at < 0 { count - 1 } else { at - 1 }
        } else {
            at + 1
        }
    };
    let mut at = step(start);
    while at >= 0 && at < count {
        if found.state_of(at) & wanted == wanted {
            return at;
        }
        at = step(at);
    }
    -1
}

type Order = unsafe extern "system" fn(u64, u64, u64) -> i32;

/// Sorts with the program's function. The keyboard and the selection go with each item.
fn sort(window: u64, order: Option<Order>, data: u64, by_index: bool) -> bool {
    let (Some(found), Some(order)) = (list(window), order) else {
        return false;
    };
    if is_virtual(window) {
        return false;
    }
    let keys: Vec<u64> = match by_index {
        true => (0..found.items.len() as u64).collect(),
        false => found.items.iter().map(|item| item.data).collect(),
    };
    let compare = |one: usize, two: usize| {
        // SAFETY: it is the function the program gives for this.
        unsafe { order(keys[one], keys[two], data) }
    };
    let places = sorted(keys.len(), compare);
    let Some(found) = list(window) else {
        return false;
    };
    let mut old: Vec<Option<Item>> = core::mem::take(&mut found.items)
        .into_iter()
        .map(Some)
        .collect();
    found.items = places
        .iter()
        .filter_map(|&at| old.get_mut(at).and_then(Option::take))
        .collect();
    let new_place = |at: i32| {
        let place = places.iter().position(|&old| old as i32 == at);
        place.map_or(-1, |place| place as i32)
    };
    (found.focus, found.mark) = (new_place(found.focus), new_place(found.mark));
    if found.layout.is_some() {
        found.arrange(window);
    }
    redraw(window);
    true
}

// Cambiar nombres.

fn edit(window: u64, at: i32, text: Option<Vec<u16>>) -> u64 {
    if style_of(window) & style::EDIT_LABELS == 0 {
        return 0;
    }
    end_edit(window);
    if list(window).is_none_or(|list| !list.has(at)) {
        return 0;
    }
    ensure_visible(window, at, false);
    if list(window).is_some_and(|list| list.focus != at) {
        select_only(window, at);
    }
    let text = text.unwrap_or_else(|| text_of(window, at, 0));
    let Some(found) = list(window) else {
        return 0;
    };
    let Some(label) = found.label(window, at) else {
        return 0;
    };
    let height = crate::draw::line_height(found.font) + 4;
    let top = match found.view {
        view::ICONS => label.top,
        _ => (label.top + label.bottom - height) / 2,
    };
    let place = Rect::sized(label.left, top, label.width(), height);
    let font = found.font;
    found.editing = Some((at, 0));
    let edit = crate::label::begin(
        window,
        place,
        &text,
        font,
        (finish_edit, crate::label::FocusBack::After),
    );
    let Some(found) = list(window) else {
        return 0;
    };
    found.editing = (edit != 0).then_some((at, edit));
    if edit == 0 {
        return 0;
    }
    let mut info = edit_info(window, at, 0);
    let is_refused = notify_with(window, form(window, lvn::BEGIN_EDIT), &mut info) != 0;
    // The program may have ended it already.
    let is_same = |list: &&mut List| list.editing.is_some_and(|(_, now)| now == edit);
    let Some(found) = list(window).filter(is_same) else {
        return 0;
    };
    if is_refused {
        found.editing = None;
        crate::label::discard(edit);
        return 0;
    }
    crate::label::show(edit);
    edit
}

fn edit_info(window: u64, at: i32, text: u64) -> Info {
    Info {
        header: Notice::default(),
        item: Raw {
            mask: mask::TEXT,
            item: at,
            text,
            room: if text == 0 { 0 } else { 260 },
            data: list(window).map_or(0, |list| list.data_of(at)),
            ..Raw::default()
        },
    }
}

fn end_edit(window: u64) {
    if let Some((_, edit)) = list(window).and_then(|list| list.editing)
        && edit != 0
    {
        crate::label::end(edit, true);
    }
}

fn finish_edit(window: u64, text: Option<Vec<u16>>) {
    let Some((at, _)) = list(window).and_then(|list| list.editing.take()) else {
        return;
    };
    let is_wide = is_wide(window);
    let given = text.as_ref().map(|text| Given::new(text, !is_wide));
    let address = given.as_ref().map_or(0, Given::address);
    let mut info = edit_info(window, at, address);
    let is_accepted = notify_with(window, form(window, lvn::END_EDIT), &mut info) != 0;
    if let (Some(text), true) = (text, is_accepted)
        && let Some(found) = list(window)
        && let Some(cell) = found
            .items
            .get_mut(at as usize)
            .and_then(|item| item.cells.first_mut())
        && matches!(cell.text, Text::Own(_))
    {
        cell.text = Text::Own(text);
        tell_text(window, at);
    }
    redraw(window);
}

fn ensure_visible(window: u64, at: i32, partial: bool) -> bool {
    let Some(found) = list(window).filter(|list| list.has(at)) else {
        return false;
    };
    let old = found.scroll;
    let new = found.scroll_to_show(window, at, partial);
    if new != old {
        if found.view != view::REPORT {
            tell_scroll(window, lvn::BEGIN_SCROLL, new, old);
        }
        if let Some(found) = list(window) {
            found.scroll = new;
            found.arrange(window);
        }
        if list(window).is_some_and(|list| list.view != view::REPORT) {
            tell_scroll(window, lvn::END_SCROLL, new, old);
        }
        redraw(window);
    }
    true
}

/// `NMLVSCROLL`.
fn tell_scroll(window: u64, code: i32, new: Point, old: Point) {
    #[repr(C)]
    struct Scroll {
        header: Notice,
        by: Point,
    }
    let mut scroll = Scroll {
        header: Notice::default(),
        by: Point {
            x: new.x - old.x,
            y: new.y - old.y,
        },
    };
    notify_with(window, code, &mut scroll);
}

fn scroll_by(window: u64, dx: i32, dy: i32) {
    let Some(found) = list(window) else {
        return;
    };
    let old = found.scroll;
    let wanted = Point {
        x: old.x.saturating_add(dx),
        y: old.y.saturating_add(dy),
    };
    let new = found.clamped_scroll(wanted);
    if new == old {
        return;
    }
    tell_scroll(window, lvn::BEGIN_SCROLL, new, old);
    if let Some(found) = list(window) {
        found.scroll = new;
        found.arrange(window);
    }
    redraw(window);
    tell_scroll(window, lvn::END_SCROLL, new, old);
}

impl Control for List {
    fn new(window: u64, creation: &Creation) -> Self {
        Self {
            items: Vec::new(),
            states: Vec::new(),
            columns: Vec::new(),
            header: 0,
            view: creation.style & style::VIEW,
            extended: 0,
            font: 0,
            is_wide: wants_wide(window, creation.parent),
            images: [0; 3],
            focus: -1,
            mark: -1,
            scroll: Point::default(),
            place: Place::default(),
            asked_height: None,
            spacing: None,
            back: DEFAULT_COLOR,
            text_color: DEFAULT_COLOR,
            text_back: DEFAULT_COLOR,
            callback_mask: 0,
            hot: -1,
            typed: Typed::default(),
            editing: None,
            band: None,
            has_focus: false,
            hover_time: u32::MAX,
            tips: 0,
            waiting: -1,
            groups: Groups::new(),
            layout: None,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        // SAFETY: the pointers of each message are those its documentation says.
        unsafe { messages::handle(window, message, w, l) }
    }
}

fn create_header(window: u64) {
    let style = style_of(window);
    let mut own = ws::CHILD
        | header::style::DRAG_DROP
        | header::style::FULL_DRAG
        | if style & style::NO_SORT_HEADER != 0 {
            0
        } else {
            header::style::BUTTONS
        };
    if style & style::NO_HEADER != 0 {
        own |= header::style::HIDDEN;
    }
    if style & style::VIEW == view::REPORT {
        own |= ws::VISIBLE;
    }
    let header = create("SysHeader32", &[], (0, own), Rect::default(), window, 0);
    if let Some(found) = list(window) {
        found.header = header;
    }
}

/// What the header sends. Almost everything is also reported to the program.
unsafe fn from_header(window: u64, w: u64, l: u64) -> u64 {
    use header::{Notified, hdn};
    let notice = l as *const Notified;
    let (code, column) = unsafe { ((*notice).header.code, (*notice).item) };
    let forward = || send(parent_of(window), wm::NOTIFY, w, l);
    // Those ending in `A` are 20 higher.
    let code = match code {
        -309..=-300 => code - 20,
        code => code,
    };
    match code {
        hdn::CHANGED => {
            let result = forward();
            refresh_columns(window);
            result
        }
        hdn::CLICK => {
            let result = forward();
            tell_item(window, lvn::COLUMN_CLICK, -1, column, Point::default(), 0);
            result
        }
        hdn::DIVIDER_DOUBLE => {
            let result = forward();
            if result == 0 {
                set_column_width(window, column, -1);
            }
            result
        }
        hdn::BEGIN_DRAG => {
            if list(window).is_some_and(|list| !list.has_extended(extended::HEADER_DRAG)) {
                return 1;
            }
            forward()
        }
        _ => forward(),
    }
}

fn color_or(color: u32, normal: u32) -> u32 {
    match color {
        DEFAULT_COLOR | NO_COLOR => normal,
        color => color,
    }
}
