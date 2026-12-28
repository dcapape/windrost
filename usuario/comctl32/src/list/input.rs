//! Mouse and keyboard of the list.

use super::{
    Column, List, change_state, deselect_all, edit, ensure_visible, extended, find, form, groups,
    is, list, lvn, scroll_by, select_only, select_range, style, tell_item, toggle_check, unfocus,
    view,
};
use crate::base::{
    Header as Notice, client, contains, drags, from_screen, nm, notify, notify_with, pointer_in,
    redraw, send, style_of, to_screen,
};
use crate::native::*;

pub mod hit {
    pub const NOWHERE: u32 = 0x1;
    pub const ICON: u32 = 0x2;
    pub const LABEL: u32 = 0x4;
    pub const STATE: u32 = 0x8;
}

/// `LVHITTESTINFO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HitTest {
    pub at: Point,
    pub flags: u32,
    pub item: i32,
    pub column: i32,
}

/// `NMITEMACTIVATE`.
#[repr(C)]
#[derive(Default)]
struct Activate {
    header: Notice,
    item: i32,
    column: i32,
    new: u32,
    old: u32,
    changed: u32,
    at: Point,
    data: u64,
    keys: u32,
}

impl List {
    /// The item at a point, and in which part.
    pub fn hit(&self, window: u64, x: i32, y: i32) -> (i32, u32) {
        let area = client(window);
        let is_inside = contains(&area, x, y);
        let nothing = match self.hit_group(x, y) {
            Some((_, part)) => (-1, part),
            None => (-1, hit::NOWHERE),
        };
        if self.view == view::REPORT {
            let at = self.row_at(y);
            if !is_inside || !self.has(at) {
                return nothing;
            }
            let Some(parts) = self.parts(window, at) else {
                return nothing;
            };
            let state_left = parts.icon.left - self.place.state_width;
            if x >= state_left && x < parts.icon.left {
                return (at, hit::STATE);
            }
            if x >= parts.icon.left && x < parts.icon.right {
                return (at, hit::ICON);
            }
            let is_full = self.has_extended(extended::FULL_ROW);
            if x >= parts.icon.left && x < parts.text.right || is_full && x < parts.bounds.right {
                return (at, hit::LABEL);
            }
            return nothing;
        }
        if !is_inside {
            return nothing;
        }
        let (first, last) = self.visible();
        for at in first..last {
            // Measuring the name is expensive: only those at that height.
            let top = self.cell_at(at).y - self.scroll.y;
            if self.layout.is_some() && (top > y || top + 2 * self.place.cell.y < y) {
                continue;
            }
            let Some(parts) = self.parts(window, at) else {
                continue;
            };
            let is_small = matches!(self.view, view::SMALL | view::LIST);
            let icon = match is_small {
                true => parts.icon,
                false => {
                    let middle = (parts.icon.left + parts.icon.right) / 2;
                    let left = middle - self.place.big.x / 2;
                    let (width, height) = (self.place.big.x, self.place.big.y);
                    Rect::sized(left, parts.icon.top + 2, width, height)
                }
            };
            if self.place.state_width > 0 {
                let left = parts.icon.left - if is_small { self.place.state_width } else { 0 };
                let width = self.place.state_width;
                let state = Rect::sized(left, parts.icon.top, width, parts.icon.height());
                if contains(&state, x, y) {
                    return (at, hit::STATE);
                }
            }
            if contains(&icon, x, y) {
                return (at, hit::ICON);
            }
            if contains(&parts.text, x, y) {
                return (at, hit::LABEL);
            }
        }
        nothing
    }

    /// Row and column of a point in the details.
    pub fn hit_cell(&self, window: u64, x: i32, y: i32) -> HitTest {
        let (item, flags) = self.hit(window, x, y);
        let mut found = HitTest {
            at: Point { x, y },
            flags,
            item,
            column: 0,
        };
        if self.view != view::REPORT {
            return found;
        }
        let at = self.row_at(y);
        let right = self.columns.iter().map(|column| column.left + column.width);
        let is_past = x >= right.max().unwrap_or(0) - self.scroll.x;
        let area = client(window);
        if !self.has(at) || is_past || y < 0 || y >= area.bottom {
            (found.item, found.column) = (-1, -1);
            return found;
        }
        let is_over = |column: &Column| {
            let left = column.left - self.scroll.x;
            x >= left && x < left + column.width
        };
        let column = self.columns.iter().position(is_over);
        found.item = at;
        found.column = column.map_or(-1, |column| column as i32);
        if item < 0 {
            found.flags = hit::LABEL;
        }
        found
    }
}

fn point(l: u64) -> Point {
    Point {
        x: low(l),
        y: high(l),
    }
}

/// Notifies a click, with what is under it.
fn tell_click(window: u64, code: i32, at: Point, keys: u64) -> u64 {
    const SHIFT: u64 = 4;
    const CONTROL: u64 = 8;
    let Some(cell) = list(window).map(|list| list.hit_cell(window, at.x, at.y)) else {
        return 0;
    };
    let mut flags = 0;
    for (key, flag) in [(CONTROL, 2), (SHIFT, 4)] {
        if keys & key != 0 {
            flags |= flag;
        }
    }
    let mut click = Activate {
        item: cell.item,
        column: cell.column.max(0),
        at,
        keys: flags,
        ..Activate::default()
    };
    notify_with(window, code, &mut click)
}

fn activate(window: u64, item: i32, keys: u32) {
    let mut activate = Activate {
        item,
        keys,
        ..Activate::default()
    };
    notify_with(window, lvn::ACTIVATE, &mut activate);
}

/// What is selected when pressing on an item.
fn choose(window: u64, item: i32, keys: u64) {
    const SHIFT: u64 = 4;
    const CONTROL: u64 = 8;
    let is_single = style_of(window) & style::SINGLE != 0;
    let Some(found) = list(window) else {
        return;
    };
    if !is_single && keys & SHIFT != 0 {
        select_range(window, item);
    } else if !is_single && keys & CONTROL != 0 {
        let value = match found.is_selected(item) {
            true => 0,
            false => is::SELECTED,
        };
        if found.focus != item {
            unfocus(window);
        }
        change_state(window, item, value, is::SELECTED);
        change_state(window, item, is::FOCUSED, is::FOCUSED);
        set_mark(window, item);
    } else {
        // If it is already the only one selected there is nothing to change.
        let is_done =
            found.focus == item && found.is_selected(item) && found.selected().take(2).count() == 1;
        if !is_done {
            select_only(window, item);
        }
        set_mark(window, item);
    }
}

pub fn set_mark(window: u64, at: i32) {
    if let Some(found) = list(window) {
        found.mark = at;
    }
}

const EDIT_TIMER: u64 = 43;

pub fn left_down(window: u64, w: u64, l: u64) {
    super::end_edit(window);
    let at = point(l);
    let Some(found) = list(window) else {
        return;
    };
    found.waiting = -1;
    let had_focus = found.has_focus;
    let (item, part) = found.hit(window, at.x, at.y);
    // A second click on the name of the one that was already selected is for changing it.
    let was_ready = item >= 0
        && had_focus
        && part == hit::LABEL
        && found.focus == item
        && found.is_selected(item)
        && w & 0xC == 0
        && style_of(window) & style::EDIT_LABELS != 0;
    let is_dragging = drags(window, at.x, at.y);
    notify(window, nm::RELEASED);
    if item < 0 && !is_dragging && groups::left_down(window, at, w) {
        take_focus(window);
        tell_click(window, nm::CLICK, at, w);
        return;
    }
    groups::set_focus(window, None);
    if is_dragging && item < 0 && style_of(window) & style::SINGLE == 0 {
        take_focus(window);
        rubber_band(window, at, w);
        return;
    }
    if item >= 0 && part == hit::STATE && !is_dragging {
        toggle_check(window, item);
    } else if item >= 0 {
        let is_selected = list(window).is_some_and(|list| list.is_selected(item));
        if !is_dragging || !is_selected {
            choose(window, item, w);
        }
    } else if w & 0xC == 0 {
        deselect_all(window);
    }
    take_focus(window);
    if is_dragging {
        if item >= 0 {
            tell_item(window, lvn::BEGIN_DRAG, item, 0, at, 0);
        }
        return;
    }
    tell_click(window, nm::CLICK, at, w);
    let Some(found) = list(window) else {
        return;
    };
    if found.has_extended(extended::ONE_CLICK) && item >= 0 && w & 0xC == 0 {
        activate(window, item, 0);
    }
    if was_ready && let Some(found) = list(window) {
        const WAIT_MS: u32 = 500;
        found.waiting = item;
        // SAFETY: the timer belongs to this window.
        unsafe { SetTimer(window, EDIT_TIMER, WAIT_MS, 0) };
    }
}

pub fn timer(window: u64, id: u64) {
    if id != EDIT_TIMER {
        return;
    }
    // SAFETY: it is our timer.
    unsafe { KillTimer(window, EDIT_TIMER) };
    if let Some(found) = list(window) {
        let item = core::mem::replace(&mut found.waiting, -1);
        if item >= 0 {
            edit(window, item, None);
        }
    }
}

fn take_focus(window: u64) {
    // SAFETY: it is a window that exists.
    unsafe {
        if IsWindow(window) != 0 && GetFocus() != window {
            SetFocus(window);
        }
    }
}

pub fn double_click(window: u64, w: u64, l: u64) {
    let at = point(l);
    if let Some(found) = list(window) {
        found.waiting = -1;
    }
    notify(window, nm::RELEASED);
    tell_click(window, nm::DOUBLE_CLICK, at, w);
    let Some(found) = list(window) else {
        return;
    };
    let (item, part) = found.hit(window, at.x, at.y);
    if item < 0 && groups::double_click(window, at) {
        return;
    }
    if item >= 0 && part == hit::STATE {
        toggle_check(window, item);
    } else if item >= 0 && !found.has_extended(extended::ONE_CLICK) {
        activate(window, item, 0);
    }
}

pub fn right_down(window: u64, w: u64, l: u64) {
    super::end_edit(window);
    let at = point(l);
    let is_dragging = drags(window, at.x, at.y);
    notify(window, nm::RELEASED);
    let Some(found) = list(window) else {
        return;
    };
    let (item, _) = found.hit(window, at.x, at.y);
    if item >= 0 {
        if !found.is_selected(item) {
            choose(window, item, w);
        } else if found.focus != item {
            unfocus(window);
            change_state(window, item, is::FOCUSED, is::FOCUSED);
        }
    } else if w & 0xC == 0 {
        deselect_all(window);
    }
    take_focus(window);
    if is_dragging {
        if item >= 0 {
            tell_item(window, lvn::BEGIN_RIGHT_DRAG, item, 0, at, 0);
        }
        return;
    }
    if tell_click(window, nm::RIGHT_CLICK, at, w) == 0 {
        let at = to_screen(window, at.x, at.y);
        send(window, wm::CONTEXT_MENU, window, pack(at.x, at.y));
    }
}

/// Selects those that fall inside a rectangle stretched with the mouse.
fn rubber_band(window: u64, start: Point, keys: u64) {
    const CONTROL: u64 = 8;
    if notify(window, lvn::MARQUEE) != 0 {
        return;
    }
    if keys & CONTROL == 0 {
        deselect_all(window);
    }
    let Some(found) = list(window) else {
        return;
    };
    // In scrolled coordinates, so that the rectangle stays where it started.
    let from = Point {
        x: start.x + found.scroll.x,
        y: start.y + found.scroll.y,
    };
    // SAFETY: the pointers are valid during each call.
    unsafe {
        SetCapture(window);
        let mut message = Message::default();
        while GetCapture() == window {
            match GetMessageW(&mut message, 0, 0, 0) {
                // The program is closing: let its loop see it too.
                0 => {
                    PostQuitMessage(message.wparam as i32);
                    break;
                }
                ..0 => break,
                _ => {}
            }
            match message.message {
                wm::LEFT_UP => break,
                wm::KEY_DOWN if message.wparam == key::ESCAPE => break,
                wm::MOUSE_MOVE => {
                    let at = from_screen(window, message.x, message.y);
                    stretch_band(window, from, at);
                }
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
        ReleaseCapture();
    }
    if let Some(found) = list(window) {
        found.band = None;
        redraw(window);
        notify(window, nm::RELEASED);
    }
}

fn stretch_band(window: u64, from: Point, at: Point) {
    let area = client(window);
    let Some(found) = list(window) else {
        return;
    };
    let (step_x, step_y) = found.steps();
    let away = |value: i32, end: i32, step: i32| match value {
        value if value < 0 => -step.max(8),
        value if value >= end => step.max(8),
        _ => 0,
    };
    let (dx, dy) = (
        away(at.x, area.right, step_x),
        away(at.y, area.bottom, step_y),
    );
    if (dx, dy) != (0, 0) {
        scroll_by(window, dx, dy);
    }
    let Some(found) = list(window) else {
        return;
    };
    let start = Point {
        x: from.x - found.scroll.x,
        y: from.y - found.scroll.y,
    };
    let band = Rect::new(
        start.x.min(at.x),
        start.y.min(at.y),
        start.x.max(at.x) + 1,
        start.y.max(at.y) + 1,
    );
    found.band = Some(band);
    let (first, last) = found.visible();
    for item in first..last {
        let Some(parts) = list(window).and_then(|list| list.parts(window, item)) else {
            continue;
        };
        let own = Rect {
            right: parts.text.right,
            ..parts.bounds
        };
        let is_in = own.left < band.right
            && own.right > band.left
            && own.top < band.bottom
            && own.bottom > band.top;
        let is_selected = list(window).is_some_and(|list| list.is_selected(item));
        if is_in != is_selected {
            let value = if is_in { is::SELECTED } else { 0 };
            change_state(window, item, value, is::SELECTED);
        }
    }
    redraw(window);
}

pub fn key_down(window: u64, w: u64) {
    // `NMLVKEYDOWN`, which has no padding.
    #[repr(C)]
    struct Pressed {
        header: Notice,
        key: [u16; 3],
    }
    let mut pressed = Pressed {
        header: Notice::default(),
        key: [w as u16, 0, 0],
    };
    notify_with(window, lvn::KEY_DOWN, &mut pressed);
    let Some(found) = list(window) else {
        return;
    };
    let (control, shift) = (
        crate::base::is_pressed(key::CONTROL),
        crate::base::is_pressed(key::SHIFT),
    );
    let is_single = style_of(window) & style::SINGLE != 0;
    let count = found.count();
    let focus = found.focus;
    match w {
        key::RETURN => {
            notify(window, nm::RETURN);
            if focus >= 0 {
                activate(window, focus, 0);
            }
            return;
        }
        key::SPACE if focus >= 0 => {
            if found.has_extended(extended::CHECK_BOXES) && !control {
                toggle_check(window, focus);
            } else if control && !is_single {
                let value = is::SELECTED & !(found.own_state(focus));
                change_state(window, focus, value, is::SELECTED);
                set_mark(window, focus);
            } else if !found.is_selected(focus) {
                change_state(window, focus, is::SELECTED, is::SELECTED);
                set_mark(window, focus);
            }
            return;
        }
        // All the columns to their size.
        key::ADD if control => {
            for column in 0..found.columns.len() as i32 {
                super::set_column_width(window, column, -1);
            }
            return;
        }
        _ => {}
    }
    if count == 0 || groups::key_down(window, w) {
        return;
    }
    let page = (found.per_page() - 1).max(1);
    let top = found.top_index();
    if found.view == view::REPORT && matches!(w, key::LEFT | key::RIGHT) {
        const STEP: i32 = 8;
        scroll_by(window, if w == key::LEFT { -STEP } else { STEP }, 0);
        return;
    }
    let to = match w {
        key::UP | key::DOWN | key::LEFT | key::RIGHT if focus < 0 => 0,
        key::UP | key::DOWN | key::LEFT | key::RIGHT => found.neighbour(focus, w),
        key::HOME => found.at_position(0),
        key::END => found.at_position(count - 1),
        // With groups, page by page in the order in which they are seen.
        key::PAGE_DOWN if found.layout.is_some() => found.at_position(found.position(focus) + page),
        key::PAGE_UP if found.layout.is_some() => found.at_position(found.position(focus) - page),
        // First to the edge of what is visible, and then page by page.
        key::PAGE_DOWN if focus < top + page => (top + page).min(count - 1),
        key::PAGE_DOWN => (focus + page).min(count - 1),
        key::PAGE_UP if focus > top => top,
        key::PAGE_UP => (focus - page).max(0),
        _ => return,
    };
    if to != focus {
        go(window, to, control && !is_single, shift && !is_single);
    }
    ensure_visible(window, to, false);
}

/// Takes the keyboard to another item.
fn go(window: u64, to: i32, control: bool, shift: bool) {
    if shift {
        select_range(window, to);
        return;
    }
    if control {
        unfocus(window);
        change_state(window, to, is::FOCUSED, is::FOCUSED);
        return;
    }
    select_only(window, to);
    set_mark(window, to);
}

/// Searches with the characters that are typed.
pub fn typed(window: u64, unit: u16) {
    /// Let the list search, or let nobody search.
    const NORMAL: i64 = -1;
    const NOTHING: i64 = -2;
    let Some(found) = list(window) else {
        return;
    };
    if unit < b' ' as u16 || unit == b' ' as u16 && found.typed.is_empty() {
        return;
    }
    let (text, is_new) = found.typed.add(unit);
    let focus = found.focus;
    let start = if is_new { focus } else { focus - 1 };
    let given = crate::base::Given::new(&text, !found.is_wide);
    let mut raw = super::RawFind {
        flags: 0x8 | 0x20,
        text: given.address(),
        data: NORMAL as u64,
        ..super::RawFind::default()
    };
    // `NMLVFINDITEM`.
    #[repr(C)]
    struct Search {
        header: Notice,
        start: i32,
        find: super::RawFind,
    }
    let mut search = Search {
        header: Notice::default(),
        start: start + 1,
        find: raw,
    };
    notify_with(window, form(window, lvn::SEARCH), &mut search);
    let to = match search.find.data as i64 {
        NOTHING => return,
        NORMAL => {
            let is_narrow = !super::is_wide(window);
            raw.data = 0;
            find(window, start.max(-1), &raw, is_narrow)
        }
        to => to as i32,
    };
    if list(window).is_some_and(|list| list.has(to)) {
        go(window, to, false, false);
        ensure_visible(window, to, false);
    }
}

pub fn scroll(window: u64, w: u64, vertical: bool) {
    let Some(found) = list(window) else {
        return;
    };
    const TRACK: u32 = 0x10;
    const LINE_BACK: i32 = 0;
    const LINE_ON: i32 = 1;
    const PAGE_BACK: i32 = 2;
    const PAGE_ON: i32 = 3;
    const THUMB: i32 = 4;
    const THUMB_TRACK: i32 = 5;
    const FIRST: i32 = 6;
    const LAST: i32 = 7;
    let (step_x, step_y) = found.steps();
    let (line, page, now) = match (vertical, found.view) {
        (true, view::REPORT) => {
            let row = found.place.row.max(1);
            (row, found.place.rows * row, found.scroll.y)
        }
        (true, _) => (16, found.place.height, found.scroll.y),
        (false, view::LIST) => (step_x, found.place.width / step_x * step_x, found.scroll.x),
        (false, _) => (8, found.place.width, found.scroll.x),
    };
    // The position of the bar can be in rows or in columns.
    let unit = match (vertical, found.view) {
        (true, view::REPORT) => step_y,
        (false, view::LIST) => step_x,
        _ => 1,
    };
    let by = match low(w) {
        LINE_BACK => -line,
        LINE_ON => line,
        PAGE_BACK => -page.max(line),
        PAGE_ON => page.max(line),
        THUMB | THUMB_TRACK => {
            let mut info = ScrollInfo {
                size: size_of::<ScrollInfo>() as u32,
                mask: TRACK,
                ..ScrollInfo::default()
            };
            // SAFETY: the pointer is valid.
            unsafe { GetScrollInfo(window, vertical as i32, &mut info) };
            info.tracked.saturating_mul(unit) - now
        }
        FIRST => -now,
        LAST => i32::MAX / 2,
        _ => return,
    };
    match vertical {
        true => scroll_by(window, 0, by),
        false => scroll_by(window, by, 0),
    }
}

pub fn wheel(window: u64, w: u64) {
    let lines = crate::base::wheel_lines(w);
    let Some(found) = list(window) else {
        return;
    };
    match found.view {
        view::REPORT => scroll_by(window, 0, -lines * found.place.row),
        view::LIST => scroll_by(window, -lines.signum() * found.place.cell.x, 0),
        _ => scroll_by(window, 0, -lines * 16),
    }
}

/// Menu with the keyboard: it appears next to the item that has it.
pub fn menu_place(window: u64) -> Point {
    let found = list(window);
    let area = found.and_then(|list| list.parts(window, list.focus));
    match area {
        Some(parts) => to_screen(window, parts.icon.left + 8, parts.bounds.bottom),
        None => to_screen(window, 8, 8),
    }
}

/// The item under the mouse, for the cursor of the single-click ones.
pub fn hovered(window: u64) -> i32 {
    let at = pointer_in(window);
    list(window).map_or(-1, |list| list.hit(window, at.x, at.y).0)
}
