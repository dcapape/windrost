//! `ListBox`: list of texts or of whatever the program draws. It is also the one that opens under a
//! `ComboBox`, with the class `ComboLBox`.

use crate::controls::{back_brush, common, measuring, notified, notify, paint};
use crate::graphics::{self, draw_text, measure, theme};
use crate::input::{GetKeyState, KillTimer, SetTimer};
use crate::message::send;
use crate::native::*;
use crate::notice::{ReleaseCapture, SetCapture, SetFocus};
use crate::owner::{self, Drawn};
use crate::paint::invalidate;
use crate::scroll::{self, ScrollInfo, SetScrollInfo, order};
use crate::text::{lower, units};
use crate::window::{CreateStruct, SetWindowPos, swp, with};
use crate::{TRUE, combo, directory};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;
use core::cmp::Ordering;

/// List messages.
pub mod lb {
    pub const ADD: u32 = 0x180;
    pub const INSERT: u32 = 0x181;
    pub const DELETE: u32 = 0x182;
    pub const SELECT_RANGE_EX: u32 = 0x183;
    pub const RESET: u32 = 0x184;
    pub const SET_SELECTED: u32 = 0x185;
    pub const SET_CURRENT: u32 = 0x186;
    pub const GET_SELECTED: u32 = 0x187;
    pub const GET_CURRENT: u32 = 0x188;
    pub const GET_TEXT: u32 = 0x189;
    pub const GET_TEXT_LENGTH: u32 = 0x18A;
    pub const GET_COUNT: u32 = 0x18B;
    pub const SELECT_STRING: u32 = 0x18C;
    pub const DIRECTORY: u32 = 0x18D;
    pub const GET_TOP: u32 = 0x18E;
    pub const ADD_FILE: u32 = 0x196;
    pub const FIND: u32 = 0x18F;
    pub const GET_SELECTED_COUNT: u32 = 0x190;
    pub const GET_SELECTED_ITEMS: u32 = 0x191;
    pub const SET_TABS: u32 = 0x192;
    pub const GET_EXTENT: u32 = 0x193;
    pub const SET_EXTENT: u32 = 0x194;
    pub const SET_COLUMN_WIDTH: u32 = 0x195;
    pub const SET_TOP: u32 = 0x197;
    pub const GET_RECT: u32 = 0x198;
    pub const GET_DATA: u32 = 0x199;
    pub const SET_DATA: u32 = 0x19A;
    pub const SELECT_RANGE: u32 = 0x19B;
    pub const SET_ANCHOR: u32 = 0x19C;
    pub const GET_ANCHOR: u32 = 0x19D;
    pub const SET_CARET: u32 = 0x19E;
    pub const GET_CARET: u32 = 0x19F;
    pub const SET_HEIGHT: u32 = 0x1A0;
    pub const GET_HEIGHT: u32 = 0x1A1;
    pub const FIND_EXACT: u32 = 0x1A2;
    pub const SET_LOCALE: u32 = 0x1A5;
    pub const GET_LOCALE: u32 = 0x1A6;
    pub const SET_COUNT: u32 = 0x1A7;
    pub const RESERVE: u32 = 0x1A8;
    pub const FROM_POINT: u32 = 0x1A9;
    pub const GET_INFO: u32 = 0x1B2;
}

/// Estilos.
mod lbs {
    pub const NOTIFY: u32 = 0x1;
    pub const SORT: u32 = 0x2;
    pub const NO_REDRAW: u32 = 0x4;
    pub const MULTIPLE: u32 = 0x8;
    pub const OWNER_FIXED: u32 = 0x10;
    pub const OWNER_VARIABLE: u32 = 0x20;
    pub const STRINGS: u32 = 0x40;
    pub const TABS: u32 = 0x80;
    pub const NO_INTEGRAL: u32 = 0x100;
    pub const COLUMNS: u32 = 0x200;
    pub const WANT_KEYS: u32 = 0x400;
    pub const EXTENDED: u32 = 0x800;
    pub const ALWAYS_BARS: u32 = 0x1000;
    pub const NO_DATA: u32 = 0x2000;
    pub const NO_SELECTION: u32 = 0x4000;
}

/// Avisos.
mod lbn {
    pub const CHANGED: u64 = 1;
    pub const DOUBLE_CLICK: u64 = 2;
    pub const FOCUS: u64 = 4;
    pub const NO_FOCUS: u64 = 5;
}

const ERROR: i32 = -1;
/// Space between the border and the texts.
const MARGIN: i32 = 2;
/// The one that scrolls the list with the button pressed and the mouse outside.
const SCROLL_TIMER: u64 = 1;

#[derive(Clone, Default)]
struct Item {
    text: Vec<u16>,
    data: u64,
    selected: bool,
    height: i32,
}

/// Selection being made with the mouse.
struct Drag {
    /// What was selected before, if it is kept.
    before: Option<Vec<bool>>,
    /// Elegir o quitar.
    select: bool,
    /// The list allows selecting several without dragging.
    single: bool,
}

struct List {
    style: u32,
    /// `ComboBox` it hangs from, or zero.
    combo: u64,
    /// It opens and closes, and has the mouse while it is open.
    popup: bool,
    items: Vec<Item>,
    /// First visible item.
    top: i32,
    /// The selected one, if there can be only one.
    chosen: i32,
    /// The one that has the keyboard.
    caret: i32,
    /// Where a selection with Shift starts from.
    anchor: i32,
    height: i32,
    column: i32,
    /// Width of the texts, for the horizontal bar, and how far it is scrolled.
    extent: i32,
    x: i32,
    tabs: Vec<i32>,
    size: (i32, i32),
    /// Bars that are shown when needed.
    vertical: bool,
    horizontal: bool,
    redraw: bool,
    /// What has been typed to search, and when.
    typed: Vec<u16>,
    typed_at: u32,
    drag: Option<Drag>,
}

static LISTS: Lock<BTreeMap<u64, List>> = Lock::new(BTreeMap::new());

fn with_list<T>(window: u64, action: impl FnOnce(&mut List) -> T) -> Option<T> {
    LISTS.lock().get_mut(&window).map(action)
}

impl List {
    fn has(&self, style: u32) -> bool {
        self.style & style != 0
    }

    /// More than one can be selected.
    fn is_multiple(&self) -> bool {
        self.has(lbs::MULTIPLE | lbs::EXTENDED)
    }

    fn is_drawn(&self) -> bool {
        self.has(lbs::OWNER_FIXED | lbs::OWNER_VARIABLE)
    }

    fn has_strings(&self) -> bool {
        !self.is_drawn() || self.has(lbs::STRINGS)
    }

    fn count(&self) -> i32 {
        self.items.len() as i32
    }

    fn item(&self, at: i32) -> Option<&Item> {
        self.items.get(usize::try_from(at).ok()?)
    }

    fn height_of(&self, at: i32) -> i32 {
        match self.has(lbs::OWNER_VARIABLE) {
            true => self.item(at).map_or(self.height, |item| item.height),
            false => self.height,
        }
    }

    /// Rows of a column, or those that fit whole from the first visible one.
    fn rows(&self) -> i32 {
        if !self.has(lbs::OWNER_VARIABLE) {
            return (self.size.1 / self.height).max(1);
        }
        let (mut used, mut rows) = (0, 0);
        for at in self.top..self.count() {
            used += self.height_of(at);
            if used > self.size.1 {
                break;
            }
            rows += 1;
        }
        rows.max(1)
    }

    fn columns(&self) -> i32 {
        match self.has(lbs::COLUMNS) {
            true => (self.size.0 / self.column).max(1),
            false => 1,
        }
    }

    fn page(&self) -> i32 {
        self.rows() * self.columns()
    }

    /// The last one that can be the first visible one.
    fn last_top(&self) -> i32 {
        let count = self.count();
        if self.has(lbs::COLUMNS) {
            let rows = self.rows();
            let columns = (count + rows - 1) / rows;
            return (columns - self.columns()).max(0) * rows;
        }
        if !self.has(lbs::OWNER_VARIABLE) {
            return (count - self.rows()).max(0);
        }
        let mut used = 0;
        let mut top = count;
        while top > 0 && used + self.height_of(top - 1) <= self.size.1 {
            top -= 1;
            used += self.height_of(top);
        }
        top.min(count - 1).max(0)
    }

    fn set_top(&mut self, top: i32) {
        let top = top.min(self.last_top()).max(0);
        self.top = match self.has(lbs::COLUMNS) {
            true => top - top % self.rows(),
            false => top,
        };
    }

    /// Scrolls just enough for it to be seen whole.
    fn show(&mut self, at: i32) {
        if at < self.top {
            self.set_top(at);
        } else if self.has(lbs::COLUMNS) {
            let rows = self.rows();
            let hidden = at / rows - self.top / rows - self.columns() + 1;
            if hidden > 0 {
                self.set_top(self.top + hidden * rows);
            }
        } else if self.has(lbs::OWNER_VARIABLE) {
            let mut top = at;
            let mut used = self.height_of(at);
            while top > self.top && used + self.height_of(top - 1) <= self.size.1 {
                top -= 1;
                used += self.height_of(top);
            }
            self.set_top(top);
        } else if at >= self.top + self.rows() {
            self.set_top(at - self.rows() + 1);
        }
    }

    fn rect(&self, at: i32) -> Rect {
        if self.has(lbs::COLUMNS) {
            let rows = self.rows();
            let column = at / rows - self.top / rows;
            let (left, top) = (column * self.column, at % rows * self.height);
            return Rect::sized(left, top, self.column, self.height);
        }
        let top = match self.has(lbs::OWNER_VARIABLE) {
            false => (at - self.top) * self.height,
            true if at >= self.top => (self.top..at).map(|at| self.height_of(at)).sum(),
            true => -(at..self.top).map(|at| self.height_of(at)).sum::<i32>(),
        };
        let width = self.size.0.max(self.extent);
        Rect::sized(-self.x, top, width, self.height_of(at))
    }

    /// The one at a point, or the closest one, and whether the point is outside.
    fn at_point(&self, x: i32, y: i32) -> (i32, bool) {
        let (width, height) = self.size;
        let mut outside = x < 0 || y < 0 || x >= width || y >= height;
        let y = y.clamp(0, height);
        let at = if self.has(lbs::COLUMNS) {
            let rows = self.rows();
            outside |= y >= rows * self.height;
            let row = (y / self.height).min(rows - 1);
            self.top + x.clamp(0, width) / self.column * rows + row
        } else if self.has(lbs::OWNER_VARIABLE) {
            let mut at = self.top;
            let mut bottom = self.height_of(at);
            while bottom <= y && at < self.count() {
                at += 1;
                bottom += self.height_of(at);
            }
            at
        } else {
            self.top + y / self.height
        };
        outside |= at >= self.count();
        (at.min(self.count() - 1), outside)
    }

    fn find(&self, start: i32, wanted: &[u16], exact: bool) -> i32 {
        let count = self.count();
        if wanted.is_empty() || count == 0 {
            return ERROR;
        }
        let wanted = lower(wanted);
        let from = if (0..count).contains(&start) {
            start
        } else {
            -1
        };
        (1..=count)
            .map(|step| (from + step).rem_euclid(count))
            .find(|&at| {
                let text = &self.items[at as usize].text;
                match exact {
                    true => lower(text) == wanted,
                    false => lower(text).starts_with(&wanted),
                }
            })
            .unwrap_or(ERROR)
    }

    fn select_range(&mut self, first: i32, last: i32, selected: bool) {
        let first = first.max(0);
        for at in first..=last.min(self.count() - 1) {
            self.items[at as usize].selected = selected;
        }
    }

    /// Which ones are selected.
    fn selected(&self) -> Vec<i32> {
        let items = (0..).zip(&self.items);
        items
            .filter(|(_, item)| item.selected)
            .map(|(at, _)| at)
            .collect()
    }

    fn choose(&mut self, at: i32) {
        self.chosen = at;
        if at >= 0 {
            self.caret = at;
        }
    }

    /// Selects with the keyboard or with the mouse, according to the type of list.
    fn reach(&mut self, at: i32, extend: bool) {
        self.caret = at;
        if !self.is_multiple() {
            self.chosen = at;
            self.anchor = at;
        } else if self.has(lbs::EXTENDED) {
            let all = self.count();
            self.select_range(0, all, false);
            if extend && self.anchor >= 0 {
                let (first, last) = (self.anchor.min(at), self.anchor.max(at));
                self.select_range(first, last, true);
            } else {
                self.anchor = at;
                self.select_range(at, at, true);
            }
        }
        self.show(at);
    }
}

// What surrounds it.

/// Who draws and measures the items, if it is not the list.
fn drawn(window: u64) -> Drawn {
    match with_list(window, |list| list.combo).unwrap_or(0) {
        0 => Drawn {
            kind: owner::LIST,
            parent: notified(window),
            id: with(window, |window| window.id as u32).unwrap_or(0),
            window,
        },
        combo => combo::drawn(combo),
    }
}

fn tell(window: u64, code: u64) {
    let (combo, wanted) =
        with_list(window, |list| (list.combo, list.has(lbs::NOTIFY))).unwrap_or_default();
    if combo != 0 {
        if code == lbn::CHANGED {
            combo::changed(combo);
        }
    } else if wanted {
        notify(window, code);
    }
}

fn refresh(window: u64) {
    if with_list(window, |list| list.redraw) == Some(true) {
        invalidate(window, None, true);
    }
}

/// Sets the bars according to what there is and redraws.
fn update(window: u64) {
    let measured = with_list(window, |list| {
        list.redraw.then(|| {
            let mask = match list.has(lbs::ALWAYS_BARS) {
                true => scroll::mask::ALL | scroll::mask::DISABLE_USELESS,
                false => scroll::mask::ALL,
            };
            let info = |last: i32, page: i32, position: i32| ScrollInfo {
                mask,
                minimum: 0,
                maximum: last,
                page: page as u32,
                position,
                ..ScrollInfo::default()
            };
            let columns = list.has(lbs::COLUMNS);
            let vertical =
                (list.vertical && !columns).then(|| info(list.count() - 1, list.rows(), list.top));
            let rows = list.rows();
            let horizontal = list.horizontal.then(|| match columns {
                true => {
                    let all = (list.count() + rows - 1) / rows;
                    info(all - 1, list.columns(), list.top / rows)
                }
                false => info(list.extent - 1, list.size.0, list.x),
            });
            (vertical, horizontal)
        })
    });
    let Some(Some((vertical, horizontal))) = measured else {
        return;
    };
    for (which, info) in [
        (scroll::VERTICAL, vertical),
        (scroll::HORIZONTAL, horizontal),
    ] {
        if let Some(info) = info {
            // SAFETY: it is a complete `SCROLLINFO`.
            unsafe { SetScrollInfo(window, which, &info, TRUE) };
        }
    }
    invalidate(window, None, true);
}

/// The last one is seen whole: the list measures an exact number of rows.
fn fit(window: u64) {
    let Some(info) = info(window) else {
        return;
    };
    let size = (info.client.width(), info.client.height());
    let extra = with_list(window, |list| {
        list.size = size;
        let fits = list.has(lbs::NO_INTEGRAL | lbs::OWNER_VARIABLE);
        let extra = match fits || size.1 <= list.height {
            true => 0,
            false => size.1 % list.height,
        };
        // With the bar shown it no longer matches: as in Windows, it is not adjusted again.
        match info.style & ws::HORIZONTAL_SCROLL {
            0 => extra,
            _ => 0,
        }
    });
    let Some(extra) = extra else {
        return;
    };
    if extra != 0 {
        const RESIZE: u32 = swp::NO_MOVE | swp::NO_ORDER | swp::NO_ACTIVATE;
        let (width, height) = (info.frame.width(), info.frame.height() - extra);
        SetWindowPos(window, 0, 0, 0, width, height, RESIZE);
        return; // and it comes back here with the new size
    }
    with_list(window, |list| {
        list.set_top(list.top);
        list.x = list.x.min(list.extent - size.0).max(0);
    });
    update(window);
}

fn set_font(window: u64) {
    let (height, average) = measuring(window, |context| {
        let letters: Vec<u16> = ('A'..='Z').chain('a'..='z').map(|c| c as u16).collect();
        let size = measure(context, &letters);
        (size.y, (size.x / 26 + 1) / 2)
    });
    with_list(window, |list| {
        if !list.is_drawn() {
            list.height = height.max(1);
        }
        if list.column == 0 {
            const LETTERS: i32 = 15;
            list.column = (average * LETTERS).max(1);
        }
    });
}

// Contenido.

/// Where a new item goes in a sorted list.
fn sorted_place(window: u64, item: &Item) -> i32 {
    let strings = with_list(window, |list| list.has_strings()) == Some(true);
    let drawn = drawn(window);
    let (mut first, mut last) = (0, with_list(window, |list| list.count()).unwrap_or(0));
    while first < last {
        let middle = (first + last) / 2;
        let order = match strings {
            true => with_list(window, |list| {
                let other = list.item(middle).map_or(&[][..], |item| &item.text);
                order_texts(&item.text, other)
            }),
            false => {
                let data = with_list(window, |list| list.item(middle).map(|item| item.data));
                let data = data.flatten().unwrap_or(0);
                Some(drawn.compare((-1, item.data), (middle, data)))
            }
        };
        match order.unwrap_or(Ordering::Less) {
            Ordering::Less => last = middle,
            _ => first = middle + 1,
        }
    }
    first
}

/// Order of the texts, without looking at case first.
fn order_texts(first: &[u16], second: &[u16]) -> Ordering {
    // SAFETY: the texts are valid during the call.
    let order = unsafe {
        CompareStringW(
            0x400,
            0,
            first.as_ptr(),
            first.len() as i32,
            second.as_ptr(),
            second.len() as i32,
        )
    };
    order.cmp(&2)
}

fn insert(window: u64, at: Option<i32>, lparam: u64) -> i32 {
    let Some((strings, variable, height, count, width)) = with_list(window, |list| {
        let variable = list.has(lbs::OWNER_VARIABLE);
        let strings = list.has_strings();
        (strings, variable, list.height, list.count(), list.size.0)
    }) else {
        return ERROR;
    };
    if at.is_some_and(|at| at > count || at < -1) {
        return ERROR;
    }
    let mut item = Item {
        height,
        ..Item::default()
    };
    if strings {
        // SAFETY: the sender of the message is responsible for the text.
        item.text = unsafe { units(lparam as *const u16) }.to_vec();
    } else {
        item.data = lparam;
    }
    let at = match at {
        Some(-1) => count,
        Some(at) => at,
        None => sorted_place(window, &item),
    };
    let data = item.data;
    with_list(window, |list| {
        let at = at.min(list.count());
        list.items.insert(at as usize, item);
        if list.chosen >= at {
            list.chosen += 1;
        }
    });
    if variable {
        // Who measures it asks for its text: it has to be there already.
        let height = drawn(window).measure(at, data, width, height);
        with_list(window, |list| {
            if let Some(item) = list.items.get_mut(at as usize) {
                item.height = height;
            }
        });
    }
    update(window);
    at
}

fn remove(window: u64, at: i32) -> i32 {
    let data = with_list(window, |list| list.item(at).map(|item| item.data));
    let Some(Some(data)) = data else {
        return ERROR;
    };
    drawn(window).delete(at, data);
    let left = with_list(window, |list| {
        if list.item(at).is_some() {
            list.items.remove(at as usize);
        }
        match list.chosen.cmp(&at) {
            Ordering::Equal => list.chosen = -1,
            Ordering::Greater => list.chosen -= 1,
            Ordering::Less => {}
        }
        list.anchor = -1;
        list.caret = list.caret.min(list.count() - 1).max(0);
        list.set_top(list.top);
        list.show(list.caret);
        list.count()
    });
    update(window);
    left.unwrap_or(ERROR)
}

fn reset(window: u64) {
    let tell = with_list(window, |list| {
        let items = list.items.iter().map(|item| item.data);
        match list.is_drawn() {
            true => items.collect(),
            false => Vec::new(),
        }
    });
    let drawn = drawn(window);
    for (at, data) in tell.unwrap_or_default().into_iter().enumerate().rev() {
        drawn.delete(at as i32, data);
    }
    with_list(window, |list| {
        list.items.clear();
        (list.top, list.caret, list.chosen, list.x) = (0, 0, -1, 0);
    });
    update(window);
}

fn find(window: u64, start: i32, lparam: u64, exact: bool) -> i32 {
    let Some((strings, sorted, all)) = with_list(window, |list| {
        let data: Vec<u64> = match list.has_strings() {
            true => Vec::new(),
            false => list.items.iter().map(|item| item.data).collect(),
        };
        (list.has_strings(), list.has(lbs::SORT), data)
    }) else {
        return ERROR;
    };
    if strings {
        // SAFETY: the sender of the message is responsible for the text.
        let wanted = unsafe { units(lparam as *const u16) };
        return with_list(window, |list| list.find(start, wanted, exact)).unwrap_or(ERROR);
    }
    let drawn = drawn(window);
    let count = all.len() as i32;
    let from = if (0..count).contains(&start) {
        start
    } else {
        -1
    };
    (1..=count)
        .map(|step| (from + step).rem_euclid(count))
        .find(|&at| {
            let data = all[at as usize];
            match sorted {
                true => drawn.compare((-1, lparam), (at, data)) == Ordering::Equal,
                false => data == lparam,
            }
        })
        .unwrap_or(ERROR)
}

/// Selects one at the program's command. `-1` removes the selection.
fn set_current(window: u64, at: i32) -> i32 {
    let done = with_list(window, |list| {
        if list.is_multiple() || at < -1 || at >= list.count() {
            return ERROR;
        }
        list.choose(at);
        if at >= 0 {
            list.show(at);
        }
        at
    });
    update(window);
    done.unwrap_or(ERROR)
}

fn set_selected(window: u64, at: i32, selected: bool) -> i32 {
    let done = with_list(window, |list| {
        if !list.is_multiple() || at < -1 || at >= list.count() {
            return ERROR;
        }
        if at == -1 {
            let all = list.count();
            list.select_range(0, all, selected);
        } else {
            list.select_range(at, at, selected);
            (list.caret, list.anchor) = (at, at);
            list.show(at);
        }
        0
    });
    update(window);
    done.unwrap_or(ERROR)
}

// Dibujo.

fn draw_line(context: u64, text: &[u16], area: &Rect, tabs: Option<(&[i32], i32)>) {
    const ONE_LINE: u32 = 0x20 | 0x4 | 0x800;
    let Some((stops, every)) = tabs else {
        draw_text(context, text, area, ONE_LINE);
        return;
    };
    let mut x = 0;
    for (at, part) in text.split(|&unit| unit == key::TAB as u16).enumerate() {
        if at > 0 {
            let next = stops.iter().copied().find(|&stop| stop > x);
            x = next.unwrap_or((x / every + 1) * every);
        }
        let place = Rect::new(area.left + x, area.top, area.right, area.bottom);
        draw_text(context, part, &place, ONE_LINE);
        x += measure(context, part).x;
    }
}

fn draw(window: u64, context: u64, area: &Rect) {
    let brush = match with_list(window, |list| list.combo).unwrap_or(0) {
        0 => back_brush(window, context, wm::CONTROL_COLOR_LIST),
        combo => match send(combo, wm::CONTROL_COLOR_LIST, context, window) {
            0 => graphics::control_color(wm::CONTROL_COLOR_LIST, context),
            brush => brush,
        },
    };
    unsafe { graphics::FillRect(context, area, brush) };
    let focused = state().focus == window;
    let enabled = info(window).is_some_and(|info| info.style & style::DISABLED == 0);
    let Some((items, drawn_by_owner, tabs, combo)) = with_list(window, |list| {
        let mut shown = Vec::new();
        for at in list.top..list.count() {
            let place = list.rect(at);
            let is_past = match list.has(lbs::COLUMNS) {
                true => place.left >= area.right,
                false => place.top >= area.bottom,
            };
            if is_past {
                break;
            }
            let item = &list.items[at as usize];
            let selected = match list.is_multiple() {
                true => item.selected,
                false => list.chosen == at,
            };
            let selected = selected && !list.has(lbs::NO_SELECTION);
            // In a single-selection one, the color already tells which one it is.
            let marked = focused && list.caret == at && (list.is_multiple() || !selected);
            shown.push((at, place, item.text.clone(), item.data, selected, marked));
        }
        let tabs = list.has(lbs::TABS).then(|| list.tabs.clone());
        (shown, list.is_drawn(), tabs, list.combo)
    }) else {
        return;
    };
    let drawn = drawn(window);
    let every = match &tabs {
        Some(_) => (measure(context, &['x' as u16]).x * 8).max(1),
        None => 1,
    };
    for (at, place, text, data, selected, marked) in items {
        unsafe {
            let saved = SaveDC(context);
            if selected {
                let back = match enabled {
                    true => theme::accent(),
                    false => theme::field_border_disabled(),
                };
                SetBkColor(context, back);
                SetTextColor(context, theme::accent_text());
            } else if !enabled {
                SetTextColor(context, graphics::GetSysColor(graphics::GRAY_TEXT));
            }
            if drawn_by_owner {
                let bits = [
                    (selected, owner::state::SELECTED),
                    (!enabled, owner::state::DISABLED | owner::state::GRAYED),
                    (focused && (marked || selected), owner::state::FOCUS),
                ];
                let state = bits
                    .iter()
                    .map(|&(on, bit)| if on { bit } else { 0 })
                    .fold(0, |all, bit| all | bit);
                drawn.draw(context, at, data, &place, state);
            } else {
                if selected {
                    let back = SetBkColor(context, 0);
                    graphics::fill(context, &place, back);
                }
                let margin = if combo != 0 { MARGIN + 1 } else { MARGIN };
                let line = Rect {
                    left: place.left + margin,
                    ..place
                };
                let tabs = tabs.as_ref().map(|tabs| (&tabs[..], every));
                draw_line(context, &text, &line, tabs);
                if marked {
                    graphics::DrawFocusRect(context, &place);
                }
            }
            RestoreDC(context, saved);
        }
    }
}

// Keyboard and mouse.

fn is_down(key: u64) -> bool {
    GetKeyState(key as i32) < 0
}

/// Takes the keyboard to another item and notifies if something has changed.
fn go_to(window: u64, at: i32, extend: bool) {
    let changed = with_list(window, |list| {
        if at < 0 || at >= list.count() {
            return false;
        }
        let before = (list.chosen, list.caret);
        list.reach(at, extend);
        before != (list.chosen, list.caret)
    });
    if changed == Some(true) {
        update(window);
        tell(window, lbn::CHANGED);
    }
}

fn press_key(window: u64, key: u64) {
    let Some((count, caret, rows, page, columns, multiple, none)) = with_list(window, |list| {
        let none = !list.is_multiple() && list.chosen < 0;
        let columns = list.has(lbs::COLUMNS);
        let page = (list.page() - 1).max(1);
        let multiple = list.is_multiple();
        (
            list.count(),
            list.caret,
            list.rows(),
            page,
            columns,
            multiple,
            none,
        )
    }) else {
        return;
    };
    if count == 0 {
        return;
    }
    let side = if columns { rows } else { 1 };
    // With nothing selected, the first arrow selects the one that has the keyboard.
    let from = |step: i32| if none { caret } else { caret + step };
    let next = match key {
        key::UP => from(-1),
        key::DOWN => from(1),
        key::LEFT => from(-side),
        key::RIGHT => from(side),
        key::PAGE_UP => caret - page,
        key::PAGE_DOWN => caret + page,
        key::HOME => 0,
        key::END => count - 1,
        key::SPACE if multiple => {
            let extend = is_down(key::SHIFT);
            let toggle = is_down(key::CONTROL);
            with_list(window, |list| {
                if list.has(lbs::EXTENDED) && !toggle {
                    list.reach(caret, extend);
                } else if let Some(item) = list.items.get_mut(caret as usize) {
                    item.selected = !item.selected;
                    list.anchor = caret;
                }
            });
            update(window);
            tell(window, lbn::CHANGED);
            return;
        }
        key::SPACE if none => caret,
        _ => return,
    };
    go_to(window, next.clamp(0, count - 1), is_down(key::SHIFT));
}

/// Asks the program what to do with a key. Returns whether it is already done.
fn asked(window: u64, message: u32, key: u64) -> bool {
    let caret = with_list(window, |list| list.caret).unwrap_or(0);
    let wparam = key & 0xFFFF | (caret as u64) << 16;
    match send(notified(window), message, wparam, window) as i32 {
        -1 => false,
        0.. if message == wm::CHAR_TO_ITEM => false,
        -2 => true,
        at => {
            go_to(window, at, false);
            true
        }
    }
}

/// Searches for what is being typed.
fn type_letter(window: u64, unit: u16) {
    const PAUSE: u32 = 1000;
    // SAFETY: it only reads the clock.
    let now = unsafe { GetTickCount() };
    let found = with_list(window, |list| {
        // In a `ComboBox` only the last letter counts.
        if list.combo != 0 || now.wrapping_sub(list.typed_at) > PAUSE {
            list.typed.clear();
        }
        list.typed_at = now;
        list.typed.push(unit);
        // The same letter several times goes through those that start with it.
        let same = list.typed.iter().all(|&other| other == unit);
        let current = if list.is_multiple() {
            list.caret
        } else {
            list.chosen
        };
        match same {
            true => list.find(current, &[unit], false),
            false => list.find(current - 1, &list.typed, false),
        }
    });
    if let Some(at @ 0..) = found {
        go_to(window, at, false);
    }
}

/// Selects what is under the mouse when pressing.
fn press(window: u64, x: i32, y: i32) {
    let (extend, toggle) = (is_down(key::SHIFT), is_down(key::CONTROL));
    let hit = with_list(window, |list| {
        let (at, outside) = list.at_point(x, y);
        if outside || at < 0 {
            return false;
        }
        let mut drag = Drag {
            before: None,
            select: true,
            single: false,
        };
        if list.has(lbs::EXTENDED) && !toggle {
            list.reach(at, extend);
        } else if list.is_multiple() {
            // That one is toggled and the rest stay as they were.
            let select = !list.items[at as usize].selected;
            drag.select = select;
            drag.single = !list.has(lbs::EXTENDED);
            drag.before = Some(list.items.iter().map(|item| item.selected).collect());
            (list.caret, list.anchor) = (at, at);
            list.select_range(at, at, select);
            list.show(at);
        } else {
            list.reach(at, false);
        }
        list.drag = Some(drag);
        true
    });
    if hit == Some(true) {
        SetCapture(window);
        update(window);
    }
}

/// The mouse moves with the button pressed.
fn drag_to(window: u64, x: i32, y: i32) {
    let outside = with_list(window, |list| {
        let (mut at, _) = list.at_point(x.clamp(0, list.size.0 - 1), y);
        let (width, height) = list.size;
        let outside = match list.has(lbs::COLUMNS) {
            true => x < 0 || x >= width,
            false => y < 0 || y >= height,
        };
        if outside {
            let forward = y >= height || x >= width;
            let step = if list.has(lbs::COLUMNS) {
                list.rows()
            } else {
                1
            };
            at = match forward {
                true => list.top + list.page() - 1 + step,
                false => list.top - step,
            };
        }
        at = at.clamp(0, (list.count() - 1).max(0));
        let drag = list.drag.take()?;
        if at != list.caret && !drag.single {
            if let Some(before) = &drag.before {
                for (item, &selected) in list.items.iter_mut().zip(before) {
                    item.selected = selected;
                }
                let (first, last) = (list.anchor.min(at), list.anchor.max(at));
                list.select_range(first, last, drag.select);
                list.caret = at;
                list.show(at);
            } else {
                list.reach(at, true);
            }
        }
        list.drag = Some(drag);
        Some(outside)
    });
    match outside.flatten() {
        Some(true) => {
            const EVERY: u32 = 50;
            SetTimer(window, SCROLL_TIMER, EVERY, 0);
        }
        Some(false) => {
            KillTimer(window, SCROLL_TIMER);
        }
        None => return,
    }
    update(window);
}

/// Stops following the mouse. Returns whether it was following it.
fn release(window: u64) -> bool {
    KillTimer(window, SCROLL_TIMER);
    let dragging = with_list(window, |list| list.drag.take().is_some()) == Some(true);
    if state().capture == window {
        ReleaseCapture();
    }
    dragging
}

/// In the list of a `ComboBox`, the mouse selects just by passing over.
pub fn point_to(window: u64, x: i32, y: i32) {
    let changed = with_list(window, |list| {
        let (at, outside) = list.at_point(x, y);
        let new = !outside && at != list.chosen;
        if new {
            list.choose(at);
        }
        new
    });
    if changed == Some(true) {
        refresh(window);
    }
}

/// With nothing selected, the list of a `ComboBox` starts from the beginning.
pub fn forget(window: u64) {
    with_list(window, |list| list.caret = -1);
}

/// There is an item at that point.
pub fn is_over_item(window: u64, x: i32, y: i32) -> bool {
    with_list(window, |list| !list.at_point(x, y).1) == Some(true)
}

fn scroll_by(window: u64, wparam: u64, vertical: bool) {
    let mut info = ScrollInfo {
        mask: scroll::mask::ALL,
        ..ScrollInfo::default()
    };
    let which = if vertical {
        scroll::VERTICAL
    } else {
        scroll::HORIZONTAL
    };
    // SAFETY: it is a complete `SCROLLINFO`.
    unsafe { scroll::GetScrollInfo(window, which, &mut info) };
    with_list(window, |list| {
        let columns = list.has(lbs::COLUMNS);
        // Unit, page, position and end, in what is being scrolled.
        let (step, page, now) = match (vertical, columns) {
            (true, _) => (1, list.rows(), list.top),
            (false, true) => (1, list.columns(), list.top / list.rows()),
            (false, false) => (8, list.size.0, list.x),
        };
        let next = match wparam as u32 & 0xFFFF {
            order::LINE_BACK => now - step,
            order::LINE_FORWARD => now + step,
            order::PAGE_BACK => now - page,
            order::PAGE_FORWARD => now + page,
            order::THUMB_POSITION | order::THUMB_TRACK => info.tracked,
            order::FIRST => 0,
            order::LAST => i32::MAX / 0x1_0000,
            _ => return,
        };
        match (vertical, columns) {
            (true, _) => list.set_top(next),
            (false, true) => list.set_top(next * list.rows()),
            (false, false) => list.x = next.min(list.extent - list.size.0).max(0),
        }
    });
    update(window);
}

// The class function.

fn create(window: u64, lparam: u64) {
    // SAFETY: it is the `CREATESTRUCT` of `WM_NCCREATE`.
    let create = unsafe { &*(lparam as *const CreateStruct) };
    let list = List {
        style: create.style,
        combo: combo::owner(create.parameter),
        popup: create.style & style::CHILD == 0,
        items: Vec::new(),
        top: 0,
        chosen: -1,
        caret: 0,
        anchor: -1,
        height: 1,
        column: 0,
        extent: 0,
        x: 0,
        tabs: Vec::new(),
        size: (0, 0),
        vertical: create.style & ws::VERTICAL_SCROLL != 0,
        horizontal: create.style & ws::HORIZONTAL_SCROLL != 0,
        redraw: create.style & lbs::NO_REDRAW == 0,
        typed: Vec::new(),
        typed_at: 0,
        drag: None,
    };
    LISTS.lock().insert(window, list);
    with(window, |window| window.flat = true);
}

fn message(window: u64, message: u32, wparam: u64, lparam: u64) -> Option<i64> {
    let at = wparam as i32;
    let changed = |action: &mut dyn FnMut(&mut List) -> i32| {
        let answer = with_list(window, action).unwrap_or(ERROR);
        update(window);
        answer
    };
    let read = |action: &dyn Fn(&List) -> i32| with_list(window, |list| action(list));
    let answer = match message {
        lb::ADD => {
            let sorted = with_list(window, |list| list.has(lbs::SORT));
            let place = if sorted == Some(true) { None } else { Some(-1) };
            insert(window, place, lparam)
        }
        lb::INSERT => insert(window, Some(at), lparam),
        // SAFETY: they are texts of the program.
        lb::DIRECTORY => unsafe { directory::list(window, false, wparam, lparam) as i32 },
        lb::ADD_FILE => unsafe { directory::add_file(window, lparam) as i32 },
        lb::DELETE => remove(window, at),
        lb::RESET => {
            reset(window);
            0
        }
        lb::SET_COUNT => changed(&mut |list| {
            if !list.has(lbs::NO_DATA) {
                return ERROR;
            }
            list.items.resize_with(at.max(0) as usize, Item::default);
            list.chosen = -1;
            list.set_top(list.top);
            0
        }),
        lb::RESERVE => read(&|list| list.count() + at)?,
        lb::GET_COUNT => read(&List::count)?,
        lb::GET_TEXT | lb::GET_TEXT_LENGTH => {
            let found = with_list(window, |list| {
                let strings = list.has_strings();
                let item = list.item(at);
                item.map(|item| (strings, item.text.clone(), item.data))
            });
            let target = lparam as *mut u16;
            match found? {
                None => ERROR,
                Some((false, _, data)) => {
                    if message == lb::GET_TEXT {
                        // SAFETY: the sender of the message answers for the space.
                        unsafe { target.cast::<u64>().write_unaligned(data) };
                    }
                    size_of::<u64>() as i32
                }
                Some((true, text, _)) => {
                    if message == lb::GET_TEXT {
                        // SAFETY: as above.
                        unsafe { crate::text::give(&text, target, i32::MAX) };
                    }
                    text.len() as i32
                }
            }
        }
        lb::GET_DATA => {
            let data = with_list(window, |list| list.item(at).map(|item| item.data))?;
            return Some(data.map_or(ERROR as i64, |data| data as i64));
        }
        lb::SET_DATA => with_list(window, |list| match list.items.get_mut(at as usize) {
            Some(item) if at >= 0 => {
                item.data = lparam;
                1
            }
            _ => ERROR,
        })?,
        lb::GET_CURRENT => read(&|list| match list.is_multiple() {
            true => list.caret,
            false => list.chosen,
        })?,
        lb::SET_CURRENT => set_current(window, at),
        lb::GET_SELECTED => read(&|list| match list.item(at) {
            None => ERROR,
            Some(item) if list.is_multiple() => item.selected as i32,
            Some(_) => (list.chosen == at) as i32,
        })?,
        lb::SET_SELECTED => set_selected(window, lparam as i32, wparam != 0),
        lb::GET_SELECTED_COUNT => read(&|list| match list.is_multiple() {
            true => list.selected().len() as i32,
            false => ERROR,
        })?,
        lb::GET_SELECTED_ITEMS => {
            let selected = with_list(window, |list| list.is_multiple().then(|| list.selected()));
            match selected? {
                None => ERROR,
                Some(mut selected) => {
                    selected.truncate(at.max(0) as usize);
                    let target = lparam as *mut i32;
                    // SAFETY: the sender of the message says how many fit.
                    unsafe {
                        target.copy_from_nonoverlapping(selected.as_ptr(), selected.len());
                    }
                    selected.len() as i32
                }
            }
        }
        lb::SELECT_RANGE | lb::SELECT_RANGE_EX => {
            let (first, last, selected) = match message {
                lb::SELECT_RANGE => (low(lparam), high(lparam), wparam != 0),
                // Reversed, it removes them.
                _ if at <= lparam as i32 => (at, lparam as i32, true),
                _ => (lparam as i32, at, false),
            };
            changed(&mut |list| {
                if !list.is_multiple() {
                    return ERROR;
                }
                list.select_range(first, last, selected);
                0
            })
        }
        lb::SELECT_STRING => {
            let multiple = with_list(window, |list| list.is_multiple())?;
            match find(window, at, lparam, false) {
                _ if multiple => ERROR,
                ERROR => ERROR,
                found => set_current(window, found),
            }
        }
        lb::FIND => find(window, at, lparam, false),
        lb::FIND_EXACT => find(window, at, lparam, true),
        lb::GET_TOP => read(&|list| list.top)?,
        lb::SET_TOP => changed(&mut |list| {
            if list.item(at).is_none() {
                return ERROR;
            }
            list.set_top(at);
            0
        }),
        lb::GET_CARET => read(&|list| list.caret)?,
        lb::SET_CARET => changed(&mut |list| {
            if !list.is_multiple() || list.item(at).is_none() {
                return ERROR;
            }
            list.caret = at;
            list.show(at);
            0
        }),
        lb::GET_ANCHOR => read(&|list| list.anchor)?,
        lb::SET_ANCHOR => with_list(window, |list| {
            if list.item(at).is_none() {
                return ERROR;
            }
            list.anchor = at;
            0
        })?,
        lb::GET_HEIGHT => read(&|list| match list.has(lbs::OWNER_VARIABLE) {
            true if list.item(at).is_none() => ERROR,
            _ => list.height_of(at),
        })?,
        lb::SET_HEIGHT => {
            let height = lparam as i32;
            if !(1..=0xFF).contains(&height) {
                return Some(ERROR as i64);
            }
            let set = with_list(window, |list| {
                if !list.has(lbs::OWNER_VARIABLE) {
                    list.height = height;
                    return 0;
                }
                match list.items.get_mut(at as usize) {
                    Some(item) if at >= 0 => {
                        item.height = height;
                        0
                    }
                    _ => ERROR,
                }
            });
            fit(window);
            set?
        }
        lb::GET_RECT => {
            let found = with_list(window, |list| {
                let area = match list.item(at) {
                    Some(_) => list.rect(at),
                    None => Rect::default(),
                };
                let shown = Rect::new(0, 0, list.size.0, list.size.1);
                let answer = match list.item(at) {
                    Some(_) => !area.intersect(&shown).is_empty() as i32,
                    None => ERROR,
                };
                (area, answer)
            });
            let (area, answer) = found?;
            // SAFETY: the sender of the message is responsible for the rectangle.
            unsafe { *(lparam as *mut Rect) = area };
            answer
        }
        lb::FROM_POINT => read(&|list| {
            let (x, y) = (low(lparam), high(lparam));
            let (at, outside) = list.at_point(x, y);
            at & 0xFFFF | (outside as i32) << 16
        })?,
        lb::GET_EXTENT => read(&|list| list.extent)?,
        lb::SET_EXTENT => changed(&mut |list| {
            list.extent = at.max(0);
            list.x = list.x.min(list.extent - list.size.0).max(0);
            0
        }),
        lb::SET_COLUMN_WIDTH => changed(&mut |list| {
            if !list.has(lbs::COLUMNS) || at <= 0 {
                return 0;
            }
            list.column = at;
            list.set_top(list.top);
            0
        }),
        lb::SET_TABS => {
            let count = wparam as usize;
            let stops: Vec<i32> = match lparam as *const i32 {
                stops if stops.is_null() || count == 0 => Vec::new(),
                // SAFETY: the sender of the message says how many there are.
                stops => unsafe { core::slice::from_raw_parts(stops, count) }.to_vec(),
            };
            // In dialog units: four are the width of a character.
            let average = measuring(window, |context| {
                let letters: Vec<u16> = ('a'..='z').map(|c| c as u16).collect();
                measure(context, &letters).x / 26
            });
            let mut stops: Vec<i32> = stops.iter().map(|stop| stop * average / 4).collect();
            if let [every] = stops[..]
                && every > 0
            {
                const MOST: i32 = 40;
                stops = (1..=MOST).map(|at| at * every).collect();
            }
            changed(&mut |list| {
                if !list.has(lbs::TABS) {
                    return 0;
                }
                list.tabs = core::mem::take(&mut stops);
                1
            })
        }
        lb::GET_INFO => read(&|list| match list.count() {
            0 => 0,
            _ => list.rows(),
        })?,
        lb::GET_LOCALE | lb::SET_LOCALE => 0x409,
        _ => return None,
    };
    Some(answer as i64)
}

pub unsafe extern "system" fn procedure(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    const SET_REDRAW: u32 = 0x0B;
    if message == wm::NC_CREATE {
        create(window, lparam);
        return common(window, message, wparam, lparam);
    }
    if (lb::ADD..=lb::GET_INFO).contains(&message) {
        return self::message(window, message, wparam, lparam).unwrap_or(0) as u64;
    }
    let (combo, multiple, popup) = with_list(window, |list| {
        let popup = list.popup && list.combo != 0;
        (list.combo, list.is_multiple(), popup)
    })
    .unwrap_or_default();
    match message {
        wm::CREATE => {
            set_font(window);
            let fixed = with_list(window, |list| {
                let variable = list.has(lbs::OWNER_VARIABLE);
                (list.is_drawn() && !variable).then_some(list.height)
            });
            let height = measuring(window, |context| measure(context, &['X' as u16]).y);
            if let Some(Some(_)) = fixed {
                let height = drawn(window).measure(0, 0, 0, height);
                with_list(window, |list| list.height = height);
            } else {
                with_list(window, |list| list.height = height.max(1));
            }
            fit(window);
            0
        }
        wm::NC_DESTROY => {
            LISTS.lock().remove(&window);
            common(window, message, wparam, lparam)
        }
        wm::DESTROY => {
            reset(window);
            0
        }
        wm::PAINT | wm::PRINT_CLIENT => {
            paint(window, wparam, |context, area| draw(window, context, area));
            0
        }
        wm::SIZE => {
            fit(window);
            0
        }
        wm::SET_FONT => {
            common(window, message, wparam, 0);
            set_font(window);
            fit(window);
            0
        }
        SET_REDRAW => {
            with_list(window, |list| list.redraw = wparam != 0);
            update(window);
            0
        }
        wm::GET_DIALOG_CODE => 0x81, // DLGC_WANTARROWS | DLGC_WANTCHARS
        wm::SET_FOCUS | wm::KILL_FOCUS => {
            crate::frame::refresh(window);
            refresh(window);
            tell(
                window,
                match message {
                    wm::SET_FOCUS => lbn::FOCUS,
                    _ => lbn::NO_FOCUS,
                },
            );
            0
        }
        wm::ENABLE => {
            crate::frame::refresh(window);
            refresh(window);
            0
        }
        wm::VERTICAL_SCROLL | wm::HORIZONTAL_SCROLL => {
            scroll_by(window, wparam, message == wm::VERTICAL_SCROLL);
            0
        }
        wm::WHEEL => {
            const ZOOM: u64 = 0x8;
            let scrolls = with_list(window, |list| {
                list.vertical || list.combo != 0 || list.has(lbs::COLUMNS)
            });
            if wparam & ZOOM != 0 || scrolls != Some(true) {
                return common(window, message, wparam, lparam);
            }
            let lines = crate::controls::wheel_lines(wparam);
            with_list(window, |list| {
                let step = match list.has(lbs::COLUMNS) {
                    true => lines.signum() * list.rows(),
                    false => lines,
                };
                list.set_top(list.top - step);
            });
            update(window);
            0
        }
        wm::LEFT_DOWN if !popup => {
            SetFocus(if combo == 0 { window } else { combo });
            press(window, low(lparam), high(lparam));
            0
        }
        wm::LEFT_DOUBLE if !popup => {
            let (_, outside) = with_list(window, |list| list.at_point(low(lparam), high(lparam)))
                .unwrap_or((0, true));
            if !outside {
                tell(window, lbn::DOUBLE_CLICK);
            }
            0
        }
        wm::MOUSE_MOVE if !popup => {
            if state().capture == window {
                drag_to(window, low(lparam), high(lparam));
            }
            0
        }
        wm::TIMER if wparam == SCROLL_TIMER => {
            let state = state();
            let origin = info(window).map_or((0, 0), |info| (info.client.left, info.client.top));
            drag_to(window, state.x - origin.0, state.y - origin.1);
            0
        }
        wm::LEFT_UP if !popup => {
            if release(window) {
                tell(window, lbn::CHANGED);
            }
            0
        }
        wm::CAPTURE_CHANGED if !popup => {
            KillTimer(window, SCROLL_TIMER);
            with_list(window, |list| list.drag = None);
            0
        }
        wm::KEY_DOWN => {
            let wants = with_list(window, |list| list.has(lbs::WANT_KEYS)) == Some(true);
            if !(wants && asked(window, wm::KEY_TO_ITEM, wparam)) {
                press_key(window, wparam);
            }
            0
        }
        wm::CHAR => {
            let (wants, strings) = with_list(window, |list| {
                (list.has(lbs::WANT_KEYS), list.has_strings())
            })
            .unwrap_or_default();
            if wants && !strings {
                asked(window, wm::CHAR_TO_ITEM, wparam);
            } else if strings && wparam >= key::SPACE && !(multiple && wparam == key::SPACE) {
                type_letter(window, wparam as u16);
            }
            0
        }
        wm::STYLE_CHANGED => {
            if let Some(info) = info(window) {
                // Not the bars: the list shows and removes them.
                with_list(window, |list| list.style = info.style);
            }
            0
        }
        message::MOUSE_FIRST..=message::MOUSE_LAST if popup => {
            combo::list_mouse(combo, window, message, lparam);
            0
        }
        _ => common(window, message, wparam, lparam),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetListBoxInfo(list: u64) -> u32 {
    send(list, lb::GET_INFO, 0, 0) as u32
}
