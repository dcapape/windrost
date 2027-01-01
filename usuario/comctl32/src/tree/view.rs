//! Where each item of the tree goes, how it is drawn and what the mouse and the keyboard do.

use super::{
    Answer, ROOT, Raw, Tree, cause, change_state, contents, described, edit, expand, has_children,
    is, mask, open, select, style, tell, text_of, toggle_check, tree, tvn,
};
use crate::base::{
    Header as Notice, client, drags, has_focus, is_enabled, nm, notify, notify_with, redraw, send,
    style_of, to_screen,
};
use crate::draw::{
    Custom, DEFAULT_COLOR, Direction, NO_COLOR, answer, ask, check_box, chevron, fill, focus,
    format, item_state, line_height, measure, measuring, stage, text, theme,
};
use crate::images::{ImageList_Draw, ild, size_of_images};
use crate::list::Text;
use crate::native::*;
use alloc::vec::Vec;

const BAR: i32 = 17;
const CHECK: i32 = 16;
/// Between the button or the image and the name.
const GAP: i32 = 3;

pub mod hit {
    pub const NOWHERE: u32 = 0x1;
    pub const ICON: u32 = 0x2;
    pub const LABEL: u32 = 0x4;
    pub const INDENT: u32 = 0x8;
    pub const BUTTON: u32 = 0x10;
    pub const RIGHT_OF: u32 = 0x20;
    pub const STATE: u32 = 0x40;
    pub const ABOVE: u32 = 0x100;
    pub const BELOW: u32 = 0x200;
    pub const RIGHT: u32 = 0x400;
    pub const LEFT: u32 = 0x800;
}

/// Row height with a given font and images: always even.
pub fn normal_height(font: u64, image_height: i32) -> i32 {
    (line_height(font) + 3).max(image_height) & !1
}

/// Parts of a row, in the window.
#[derive(Clone, Copy)]
struct Row {
    whole: Rect,
    button: Rect,
    state: Rect,
    icon: Rect,
    label: Rect,
}

impl Tree {
    fn state_width(&self, style: u32) -> i32 {
        match size_of_images(self.images[1]) {
            Some((width, _)) => width,
            None if style & style::CHECK_BOXES != 0 => CHECK,
            None => 0,
        }
    }

    fn image_width(&self) -> i32 {
        size_of_images(self.images[0]).map_or(0, |size| size.0)
    }

    fn level(&self, item: u64) -> i32 {
        let mut level = 0;
        let mut item = self.node(item).map_or(0, |node| node.parent);
        while item != 0 {
            level += 1;
            item = self.node(item).map_or(0, |node| node.parent);
        }
        level
    }

    /// Recalculates what is visible, if anything has changed.
    pub fn refresh(&mut self) {
        if !self.is_stale {
            return;
        }
        self.is_stale = false;
        for node in self.nodes.iter_mut().flatten() {
            node.row = None;
        }
        self.rows.clear();
        let mut item = self.root.first;
        while item != 0 {
            let row = self.rows.len() as i32;
            let Some(node) = self.node_mut(item) else {
                break;
            };
            node.row = Some(row);
            let (height, first, is_open) = (node.height, node.first, node.state & is::OPEN != 0);
            // Those that take up several rows are in all of them.
            for _ in 0..height {
                self.rows.push(item);
            }
            if is_open && first != 0 {
                item = first;
                continue;
            }
            // The next one, or the outer one when the inner ones run out.
            while item != 0 {
                let Some(node) = self.node(item) else {
                    return;
                };
                if node.next != 0 {
                    item = node.next;
                    break;
                }
                item = node.parent;
            }
        }
    }

    fn rows_shown(&self) -> i32 {
        (self.size.y / self.height.max(1)).max(1)
    }

    fn row_with(&self, item: u64, row: i32, width: i32, style: u32) -> Row {
        let y = row * self.height - self.scroll.y;
        let height = self.node(item).map_or(1, |node| node.height) * self.height;
        let has_room =
            style & style::LINES_AT_ROOT != 0 && style & (style::LINES | style::BUTTONS) != 0;
        let level = self.level(item) + has_room as i32;
        let start = level * self.indent - self.scroll.x;
        let button = Rect::sized(start - self.indent, y, self.indent, height);
        let state = Rect::sized(start, y, self.state_width(style), height);
        let icon = Rect::sized(state.right, y, self.image_width(), height);
        let label = Rect::sized(icon.right + GAP, y, width + 4, height);
        let whole = Rect::sized(-self.scroll.x, y, self.size.x + self.scroll.x, height);
        Row {
            whole,
            button,
            state,
            icon,
            label,
        }
    }
}

/// The size of a name.
fn width_of(window: u64, item: u64) -> i32 {
    let known = tree(window)
        .and_then(|tree| tree.node(item))
        .and_then(|node| node.width);
    if let Some(width) = known {
        return width;
    }
    let text = text_of(window, item);
    let Some(found) = tree(window) else {
        return 0;
    };
    let is_bold = found.state_of(item) & is::BOLD != 0;
    let font = if is_bold { found.bold } else { found.font };
    let width = measuring(font, |context| measure(context, &text).x);
    if let Some(node) = tree(window).and_then(|tree| tree.node_mut(item))
        && matches!(node.text, Text::Own(_))
    {
        node.width = Some(width);
    }
    width
}

fn row_of(window: u64, item: u64) -> Option<Row> {
    let found = tree(window)?;
    found.refresh();
    let row = found.node(item)?.row?;
    let width = width_of(window, item);
    Some(tree(window)?.row_with(item, row, width, style_of(window)))
}

/// Position of an expanded item: the whole row or only the name.
pub fn area(window: u64, item: u64, only_label: bool) -> Option<Rect> {
    let row = row_of(window, item)?;
    Some(if only_label { row.label } else { row.whole })
}

pub fn label(window: u64, item: u64) -> Option<Rect> {
    arrange(window);
    area(window, item, true)
}

/// Calculates what is visible and sets the scroll bars.
pub fn arrange(window: u64) {
    const RANGE_PAGE_POSITION: u32 = 7;
    /// With many, only the visible ones count for the width.
    const MANY: usize = 2000;
    let style = style_of(window);
    let Some(found) = tree(window) else {
        return;
    };
    found.refresh();
    let inner = client(window);
    let mut whole = Point {
        x: inner.right,
        y: inner.bottom,
    };
    if style & ws::VERTICAL_SCROLL != 0 {
        whole.x += BAR;
    }
    if style & ws::HORIZONTAL_SCROLL != 0 {
        whole.y += BAR;
    }
    let can_scroll = style & style::NO_SCROLL == 0;
    let has_width = can_scroll && style & style::NO_HORIZONTAL == 0;
    let mut widest = 0;
    if has_width {
        let rows = found.rows.clone();
        let first = (found.scroll.y / found.height.max(1)).max(0) as usize;
        let shown = found.rows_shown() as usize + 1;
        let measured: Vec<u64> = match rows.len() > MANY {
            true => rows.iter().copied().skip(first).take(shown).collect(),
            false => rows,
        };
        for item in measured {
            // Requesting a text just to measure it is expensive: those given by the program, when
            // drawing.
            let is_known = tree(window)
                .and_then(|tree| tree.node(item))
                .is_some_and(|node| matches!(node.text, Text::Own(_)));
            if is_known && let Some(row) = row_of(window, item) {
                let scroll = tree(window).map_or(0, |tree| tree.scroll.x);
                widest = widest.max(row.label.right + scroll);
            }
        }
    }
    let Some(found) = tree(window) else {
        return;
    };
    let count = found.rows.len() as i32;
    let (mut needs_x, mut needs_y) = (false, false);
    for _ in 0..2 {
        let free = Point {
            x: whole.x - if needs_y { BAR } else { 0 },
            y: whole.y - if needs_x { BAR } else { 0 },
        };
        needs_x = has_width && widest > free.x;
        needs_y = can_scroll && count.saturating_mul(found.height) > free.y;
    }
    found.size = Point {
        x: whole.x - if needs_y { BAR } else { 0 },
        y: whole.y - if needs_x { BAR } else { 0 },
    };
    let shown = found.rows_shown();
    let most = Point {
        x: (widest - found.size.x).max(0),
        y: (count - shown).max(0).saturating_mul(found.height),
    };
    found.scroll = Point {
        x: found.scroll.x.clamp(0, most.x),
        y: found.scroll.y.clamp(0, most.y),
    };
    let vertical = (
        1,
        needs_y,
        ws::VERTICAL_SCROLL,
        count,
        shown,
        found.scroll.y / found.height.max(1),
    );
    let horizontal = (
        0,
        needs_x,
        ws::HORIZONTAL_SCROLL,
        widest,
        found.size.x,
        found.scroll.x,
    );
    for (bar, needed, flag, count, page, position) in [vertical, horizontal] {
        if !needed && style & flag == 0 {
            continue;
        }
        let info = ScrollInfo {
            size: size_of::<ScrollInfo>() as u32,
            mask: RANGE_PAGE_POSITION,
            maximum: if needed { count - 1 } else { 0 },
            page: if needed { page.max(1) as u32 } else { 1 },
            position,
            ..ScrollInfo::default()
        };
        // SAFETY: the pointer is valid.
        unsafe { SetScrollInfo(window, bar, &info, 1) };
    }
}

/// Leaves an item in view: expands those that contain it and scrolls as needed. Says whether it has
/// expanded any.
pub fn show(window: u64, item: u64) -> bool {
    let mut parents = Vec::new();
    let mut parent = tree(window)
        .and_then(|tree| tree.node(item))
        .map_or(0, |node| node.parent);
    while parent != 0 {
        parents.push(parent);
        parent = tree(window)
            .and_then(|tree| tree.node(parent))
            .map_or(0, |node| node.parent);
    }
    let mut opened = false;
    for parent in parents.into_iter().rev() {
        if tree(window).is_some_and(|tree| !tree.is_open(parent)) {
            opened |= open(window, parent, expand::OPEN, true);
        }
    }
    arrange(window);
    let Some(found) = tree(window) else {
        return opened;
    };
    let Some((row, height)) = found
        .node(item)
        .and_then(|node| Some((node.row?, node.height)))
    else {
        return opened;
    };
    let (top, shown) = (found.scroll.y / found.height.max(1), found.rows_shown());
    let new = if row < top {
        row
    } else if row + height > top + shown {
        (row + height - shown).max(0)
    } else {
        top
    };
    if new != top {
        found.scroll.y = new * found.height;
        arrange(window);
        redraw(window);
    }
    opened
}

/// Makes an item the first of the visible ones.
pub fn show_first(window: u64, item: u64) {
    show(window, item);
    let Some(found) = tree(window) else {
        return;
    };
    if let Some(row) = found.node(item).and_then(|node| node.row) {
        found.scroll.y = row * found.height;
        arrange(window);
        redraw(window);
    }
}

/// The item at a point, and in which part.
pub fn hit_test(window: u64, x: i32, y: i32) -> (u64, u32) {
    arrange(window);
    let area = client(window);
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
        return (0, outside);
    }
    let Some(found) = tree(window) else {
        return (0, hit::NOWHERE);
    };
    let at = (y + found.scroll.y) / found.height.max(1);
    let Some(&item) = found.rows.get(at as usize) else {
        return (0, hit::NOWHERE);
    };
    let Some(row) = row_of(window, item) else {
        return (0, hit::NOWHERE);
    };
    let has_button = style_of(window) & style::BUTTONS != 0;
    let part = if x < row.button.left {
        hit::INDENT
    } else if x < row.button.right {
        match has_button && has_children(window, item) {
            true => hit::BUTTON,
            false => hit::INDENT,
        }
    } else if x < row.state.right {
        hit::STATE
    } else if x < row.icon.right {
        hit::ICON
    } else if x < row.label.right {
        hit::LABEL
    } else {
        hit::RIGHT_OF
    };
    (item, part)
}

/// The visible one just before or after another.
pub fn neighbour(window: u64, item: u64, step: i32) -> u64 {
    let Some(found) = tree(window) else {
        return 0;
    };
    found.refresh();
    let Some(node) = found.node(item) else {
        return 0;
    };
    let Some(row) = node.row else {
        return 0;
    };
    let to = if step > 0 { row + node.height } else { row - 1 };
    let found_item = usize::try_from(to).ok().and_then(|to| found.rows.get(to));
    found_item.copied().unwrap_or(0)
}

pub fn first_shown(window: u64) -> u64 {
    arrange(window);
    let Some(found) = tree(window) else {
        return 0;
    };
    let at = found.scroll.y / found.height.max(1);
    found.rows.get(at as usize).copied().unwrap_or(0)
}

pub fn last_open(window: u64) -> u64 {
    let Some(found) = tree(window) else {
        return 0;
    };
    found.refresh();
    found.rows.last().copied().unwrap_or(0)
}

pub fn shown_count(window: u64) -> i32 {
    arrange(window);
    tree(window).map_or(0, |tree| tree.rows_shown())
}

// Mouse and keyboard.

fn take_focus(window: u64) {
    // SAFETY: it is a window that exists.
    unsafe {
        if IsWindow(window) != 0 && GetFocus() != window {
            SetFocus(window);
        }
    }
}

const EDIT_TIMER: u64 = 42;

pub fn left_down(window: u64, l: u64) {
    super::end_edit(window, false);
    let (x, y) = (low(l), high(l));
    let (item, part) = hit_test(window, x, y);
    let style = style_of(window);
    let was_ready = part == hit::LABEL
        && has_focus(window)
        && tree(window).is_some_and(|tree| tree.caret == item)
        && style & style::EDIT_LABELS != 0;
    let on_item = part & (hit::ICON | hit::LABEL) != 0
        || part & hit::RIGHT_OF != 0 && style & style::FULL_ROW != 0;
    let is_dragging = on_item && style & style::NO_DRAG == 0 && drags(window, x, y);
    if is_dragging {
        take_focus(window);
        drag(window, item, tvn::BEGIN_DRAG, x, y);
        return;
    }
    if notify(window, nm::CLICK) != 0 {
        return;
    }
    // The click selects before taking the keyboard: with nothing selected, the tree would select
    // the first one.
    if on_item && part & (hit::BUTTON | hit::STATE) == 0 {
        select(window, item, cause::MOUSE);
    }
    take_focus(window);
    match part {
        hit::BUTTON => {
            open(window, item, expand::TOGGLE, true);
            arrange(window);
        }
        hit::STATE => toggle_check(window, item),
        _ if on_item => {
            single_expand(window, item);
            if was_ready && let Some(found) = tree(window) {
                const WAIT_MS: u32 = 500;
                found.waiting = item;
                // SAFETY: the timer belongs to this window.
                unsafe { SetTimer(window, EDIT_TIMER, WAIT_MS, 0) };
            }
        }
        _ => {}
    }
}

/// In some trees one click is enough to expand an item and collapse the others.
fn single_expand(window: u64, item: u64) {
    if style_of(window) & style::SINGLE_EXPAND == 0 {
        return;
    }
    let new = described(window, item);
    let old = Raw::default();
    let codes = [tvn::SINGLE_EXPAND; 2];
    if tell(window, codes, cause::MOUSE, old, new, Point::default()) == 0 {
        open(window, item, expand::TOGGLE, true);
        arrange(window);
    }
}

pub fn timer(window: u64, id: u64) {
    if id != EDIT_TIMER {
        return;
    }
    // SAFETY: it is our timer.
    unsafe { KillTimer(window, EDIT_TIMER) };
    if let Some(found) = tree(window) {
        let item = core::mem::take(&mut found.waiting);
        if item != 0 {
            edit(window, item, None);
        }
    }
}

fn drag(window: u64, item: u64, codes: [i32; 2], x: i32, y: i32) {
    let new = described(window, item);
    tell(window, codes, 0, Raw::default(), new, Point { x, y });
}

pub fn double_click(window: u64, l: u64) {
    if let Some(found) = tree(window) {
        found.waiting = 0;
    }
    let (item, part) = hit_test(window, low(l), high(l));
    if notify(window, nm::DOUBLE_CLICK) != 0 {
        return;
    }
    if part & (hit::ICON | hit::LABEL | hit::BUTTON) != 0 {
        open(window, item, expand::TOGGLE, true);
        arrange(window);
    } else if part == hit::STATE {
        toggle_check(window, item);
    }
}

pub fn right_down(window: u64, l: u64) {
    super::end_edit(window, false);
    let (x, y) = (low(l), high(l));
    let (item, part) = hit_test(window, x, y);
    let is_dragging = drags(window, x, y);
    take_focus(window);
    if is_dragging {
        if part & (hit::ICON | hit::LABEL) != 0 && style_of(window) & style::NO_DRAG == 0 {
            drag(window, item, tvn::BEGIN_RIGHT_DRAG, x, y);
        }
        return;
    }
    if notify(window, nm::RIGHT_CLICK) == 0 {
        let at = to_screen(window, x, y);
        send(window, wm::CONTEXT_MENU, window, pack(at.x, at.y));
    }
}

pub fn key_down(window: u64, w: u64) {
    // `NMTVKEYDOWN`, which has no padding.
    #[repr(C)]
    struct Pressed {
        header: Notice,
        key: [u16; 3],
    }
    let mut pressed = Pressed {
        header: Notice::default(),
        key: [w as u16, 0, 0],
    };
    let used = notify_with(window, tvn::KEY_DOWN, &mut pressed) != 0;
    arrange(window);
    let Some(found) = tree(window) else {
        return;
    };
    found.is_key_used = used;
    let control = crate::base::is_pressed(key::CONTROL);
    let caret = found.caret;
    if control {
        const LINE: i32 = 1;
        const PAGE: i32 = 3;
        let how = match w {
            key::UP => LINE - 1,
            key::DOWN => LINE,
            key::PAGE_UP => PAGE - 1,
            key::PAGE_DOWN => PAGE,
            _ => return,
        };
        scroll(window, how as u64, true);
        return;
    }
    let first = found.root.first;
    match w {
        key::RETURN => {
            notify(window, nm::RETURN);
            return;
        }
        key::SPACE => {
            if caret != 0 && style_of(window) & style::CHECK_BOXES != 0 {
                toggle_check(window, caret);
                if let Some(found) = tree(window) {
                    found.is_key_used = true;
                }
            }
            return;
        }
        _ if caret == 0 => {
            if (key::PAGE_UP..=key::DOWN).contains(&w) && first != 0 {
                select(window, first, cause::KEYBOARD);
            }
            return;
        }
        key::ADD => {
            open(window, caret, expand::OPEN, true);
        }
        key::SUBTRACT => {
            open(window, caret, expand::CLOSE, true);
        }
        key::MULTIPLY => open_all(window, caret),
        key::RIGHT => {
            let child = found.node(caret).map_or(0, |node| node.first);
            if found.is_open(caret) && child != 0 {
                select(window, child, cause::KEYBOARD);
            } else {
                open(window, caret, expand::OPEN, true);
            }
        }
        key::LEFT => {
            let parent = found.node(caret).map_or(0, |node| node.parent);
            if found.is_open(caret) {
                open(window, caret, expand::CLOSE, true);
            } else if parent != 0 {
                select(window, parent, cause::KEYBOARD);
            }
        }
        key::BACK => {
            let parent = found.node(caret).map_or(0, |node| node.parent);
            if parent != 0 {
                select(window, parent, cause::KEYBOARD);
            }
        }
        _ => {
            let row = found.node(caret).and_then(|node| node.row).unwrap_or(0);
            let last = found.rows.len() as i32 - 1;
            let page = (found.rows_shown() - 1).max(1);
            let top = found.scroll.y / found.height.max(1);
            let to = match w {
                key::UP => {
                    let to = neighbour(window, caret, -1);
                    if to != 0 {
                        select(window, to, cause::KEYBOARD);
                    }
                    return;
                }
                key::DOWN => {
                    let to = neighbour(window, caret, 1);
                    if to != 0 {
                        select(window, to, cause::KEYBOARD);
                    }
                    return;
                }
                key::HOME => 0,
                key::END => last,
                key::PAGE_DOWN if row < top + page => (top + page).min(last),
                key::PAGE_DOWN => (row + page).min(last),
                key::PAGE_UP if row > top => top,
                key::PAGE_UP => (row - page).max(0),
                _ => return,
            };
            if let Some(&item) = found.rows.get(to as usize) {
                select(window, item, cause::KEYBOARD);
            }
        }
    }
    arrange(window);
}

/// Expands an item and everything inside it.
fn open_all(window: u64, item: u64) {
    open(window, item, expand::OPEN, true);
    let children = tree(window).map(|tree| tree.siblings(item));
    for child in children.unwrap_or_default() {
        if has_children(window, child) {
            open_all(window, child);
        }
    }
}

/// Searches with the characters that are typed, among what is expanded.
pub fn typed(window: u64, unit: u16) {
    let Some(found) = tree(window) else {
        return;
    };
    let is_space = unit == b' ' as u16 && found.typed.is_empty();
    if unit < b' ' as u16 || is_space || core::mem::take(&mut found.is_key_used) {
        return;
    }
    found.refresh();
    let (wanted, is_new) = found.typed.add(unit);
    let wanted = crate::base::lower(&wanted);
    let rows = found.rows.clone();
    if rows.is_empty() {
        return;
    }
    let now = rows.iter().position(|&item| item == found.caret);
    let start = now.map_or(0, |now| now + is_new as usize);
    let matching = (0..rows.len())
        .map(|step| rows[(start + step) % rows.len()])
        .find(|&item| crate::base::lower(&text_of(window, item)).starts_with(&wanted));
    if let Some(item) = matching {
        select(window, item, cause::KEYBOARD);
        arrange(window);
    }
}

pub fn scroll(window: u64, w: u64, vertical: bool) {
    const TRACK: u32 = 0x10;
    const BACK: i32 = 0;
    const ON: i32 = 1;
    const PAGE_BACK: i32 = 2;
    const PAGE_ON: i32 = 3;
    const THUMB: i32 = 4;
    const THUMB_TRACK: i32 = 5;
    const FIRST: i32 = 6;
    const LAST: i32 = 7;
    arrange(window);
    let Some(found) = tree(window) else {
        return;
    };
    let (line, page, unit) = match vertical {
        true => (
            found.height,
            found.rows_shown() * found.height,
            found.height,
        ),
        false => (8, found.size.x, 1),
    };
    let place = match vertical {
        true => &mut found.scroll.y,
        false => &mut found.scroll.x,
    };
    let old = *place;
    *place = match low(w) {
        BACK => old - line,
        ON => old + line,
        PAGE_BACK => old - page,
        PAGE_ON => old + page,
        THUMB | THUMB_TRACK => {
            let mut info = ScrollInfo {
                size: size_of::<ScrollInfo>() as u32,
                mask: TRACK,
                ..ScrollInfo::default()
            };
            // SAFETY: the pointer is valid.
            unsafe { GetScrollInfo(window, vertical as i32, &mut info) };
            info.tracked.saturating_mul(unit)
        }
        FIRST => 0,
        LAST => i32::MAX / 2 / unit.max(1) * unit,
        _ => return,
    };
    arrange(window);
    redraw(window);
}

pub fn wheel(window: u64, w: u64) {
    let lines = crate::base::wheel_lines(w);
    super::end_edit(window, false);
    if let Some(found) = tree(window) {
        found.scroll.y -= lines * found.height;
    }
    arrange(window);
    redraw(window);
}

/// The item under the mouse, if the tree underlines them.
pub fn mouse_move(window: u64, l: u64) {
    if style_of(window) & style::TRACK == 0 {
        return;
    }
    let (item, part) = hit_test(window, low(l), high(l));
    let hot = if part & (hit::ICON | hit::LABEL) != 0 {
        item
    } else {
        0
    };
    if let Some(found) = tree(window)
        && found.hot != hot
    {
        found.hot = hot;
        crate::base::watch_leave(window);
        redraw(window);
    }
}

// Dibujo.

/// `NMTVCUSTOMDRAW`.
#[repr(C)]
#[derive(Default)]
struct CustomItem {
    base: Custom,
    text: u32,
    back: u32,
    level: i32,
}

fn color_or(color: u32, normal: u32) -> u32 {
    match color {
        DEFAULT_COLOR | NO_COLOR => normal,
        color => color,
    }
}

pub fn draw(window: u64, context: u64, whole: &Rect, update: &Rect) {
    let Some(found) = tree(window) else {
        return;
    };
    let back = match is_enabled(window) {
        true => color_or(found.back, theme::window()),
        false => theme::face(),
    };
    fill(context, whole, back);
    let mut custom = CustomItem {
        base: Custom {
            stage: stage::BEFORE,
            context,
            area: *whole,
            ..Custom::default()
        },
        ..CustomItem::default()
    };
    let asked = ask(window, &mut custom);
    if asked & answer::SKIP != 0 {
        return;
    }
    let Some(found) = tree(window) else {
        return;
    };
    let first = (found.scroll.y / found.height.max(1)).max(0) as usize;
    let shown = (whole.bottom / found.height.max(1)) as usize + 1;
    let mut items: Vec<u64> = found.rows.iter().skip(first).take(shown).copied().collect();
    items.dedup();
    for item in items {
        let Some(row) = row_of(window, item) else {
            continue;
        };
        if row.whole.bottom > update.top && row.whole.top < update.bottom {
            draw_item(window, context, item, &row, asked, back);
        }
    }
    if let Some((item, is_after)) = tree(window).and_then(|tree| tree.insert_mark)
        && let Some(row) = row_of(window, item)
    {
        let y = if is_after {
            row.whole.bottom
        } else {
            row.whole.top
        };
        let line = Rect::new(row.icon.left, y - 1, whole.right - 4, y + 1);
        fill(context, &line, theme::accent());
    }
    if asked & answer::AFTER != 0 {
        custom.base.stage = stage::AFTER;
        ask(window, &mut custom);
    }
}

fn draw_item(window: u64, context: u64, item: u64, row: &Row, asked: u64, back: u32) {
    let style = style_of(window);
    let wanted = mask::TEXT | mask::IMAGE | mask::SELECTED_IMAGE | mask::CHILDREN;
    let given = contents(window, item, wanted);
    let Some(found) = tree(window) else {
        return;
    };
    let state = found.state_of(item);
    let is_selected = state & (is::SELECTED | is::DROP_TARGET) != 0;
    let shows = is_selected
        && (found.has_focus || style & style::SHOW_SELECTION != 0 || state & is::DROP_TARGET != 0);
    let is_strong = found.has_focus || state & is::DROP_TARGET != 0;
    let is_full = style & style::FULL_ROW != 0 && style & style::LINES == 0;
    let normal = match is_enabled(window) {
        true => color_or(found.text_color, theme::text()),
        false => theme::text_disabled(),
    };
    let (mut text_color, mut label_back) = match (shows, is_strong) {
        (true, true) if is_full => (theme::text(), theme::selected_row()),
        (true, true) => (theme::accent_text(), theme::accent()),
        (true, false) => (theme::text(), theme::selected_away()),
        _ if found.hot == item => (theme::accent_ink(), back),
        _ => (normal, back),
    };
    let mut flags = 0;
    if shows {
        flags |= item_state::SELECTED;
    }
    if state & is::SELECTED != 0 && found.has_focus {
        flags |= item_state::FOCUSED;
    }
    if found.hot == item {
        flags |= item_state::HOT;
    }
    let mut custom = CustomItem {
        base: Custom {
            stage: stage::ITEM | stage::BEFORE,
            context,
            area: row.whole,
            item,
            state: flags,
            data: found.node(item).map_or(0, |node| node.data),
            ..Custom::default()
        },
        text: text_color,
        back: label_back,
        level: found.level(item),
    };
    let is_bold = state & is::BOLD != 0;
    let bold = found.bold;
    // SAFETY: what is saved is restored when the item is finished.
    let saved = unsafe {
        let saved = SaveDC(context);
        if is_bold {
            SelectObject(context, bold);
        }
        saved
    };
    let reply = match asked & answer::EACH_ITEM {
        0 => 0,
        _ => ask(window, &mut custom),
    };
    if reply & answer::SKIP == 0 {
        (text_color, label_back) = (custom.text, custom.back);
        if is_full && label_back != back {
            fill(context, &row.whole, label_back);
        }
        draw_parts(window, context, item, row, &given, state);
        let label = match is_full {
            true => Rect {
                right: row.whole.right.max(row.label.right),
                ..row.label
            },
            false => row.label,
        };
        if label_back != back {
            fill(context, &label, label_back);
        }
        let space = Rect::new(label.left + 2, label.top, label.right, label.bottom);
        let options = format::ONE_LINE | format::MIDDLE | format::NO_PREFIX;
        let is_editing = tree(window)
            .and_then(|tree| tree.editing)
            .is_some_and(|(editing, _)| editing == item);
        if !is_editing {
            text(context, &given.text, &space, options, text_color);
        }
        if state & is::SELECTED != 0 && flags & item_state::FOCUSED != 0 && !shows {
            focus(context, &label);
        }
    }
    // SAFETY: it is what was saved before.
    unsafe { RestoreDC(context, saved) };
    if reply & answer::AFTER != 0 {
        custom.base.stage = stage::ITEM | stage::AFTER;
        ask(window, &mut custom);
    }
}

/// The lines, the button, the check box and the image.
fn draw_parts(window: u64, context: u64, item: u64, row: &Row, given: &Answer, state: u32) {
    let style = style_of(window);
    let Some(found) = tree(window) else {
        return;
    };
    let has_button = style & style::BUTTONS != 0 && given.children != 0;
    if style & style::LINES != 0 {
        draw_lines(found, context, item, row, style);
    }
    if has_button && (found.level(item) > 0 || style & style::LINES_AT_ROOT != 0) {
        let (direction, color) = match state & is::OPEN {
            0 => (Direction::Right, theme::branch_closed()),
            _ => (Direction::Down, theme::branch_open()),
        };
        let area = Rect::new(
            row.button.left + 1,
            row.button.top,
            row.button.right,
            row.button.bottom,
        );
        if style & style::LINES != 0 {
            // So that the line does not cross the arrow.
            let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
            let back = color_or(found.back, theme::window());
            fill(context, &Rect::new(x - 6, y - 6, x + 6, y + 6), back);
        }
        chevron(context, &area, direction, 4, color);
    }
    let image = state >> 12 & 0xF;
    if image != 0 && row.state.width() > 0 {
        let (top, height) = (row.state.top, row.state.height());
        match size_of_images(found.images[1]) {
            Some((_, own)) => {
                let y = top + (height - own) / 2;
                ImageList_Draw(found.images[1], image as i32, context, row.state.left, y, 1);
            }
            None => {
                const SIDE: i32 = 13;
                let y = top + (height - SIDE) / 2;
                let area = Rect::sized(row.state.left + 1, y, SIDE, SIDE);
                check_box(context, &area, image == 2, false);
            }
        }
    }
    if let Some((_, height)) = size_of_images(found.images[0]) {
        let at = match state & is::SELECTED {
            0 => given.image,
            _ => given.selected_image,
        };
        if at >= 0 {
            let y = row.icon.top + (row.icon.height() - height) / 2;
            let blend = if state & is::CUT != 0 {
                ild::BLEND_HALF
            } else {
                0
            };
            let options = ild::TRANSPARENT | blend | state & is::OVERLAY;
            ImageList_Draw(found.images[0], at, context, row.icon.left, y, options);
        }
    }
}

/// The lines that join an item with those of its level and with those that contain it.
fn draw_lines(found: &Tree, context: u64, item: u64, row: &Row, style: u32) {
    let color = color_or(found.line_color, theme::branch_line());
    let at_root = style & style::LINES_AT_ROOT != 0;
    let Some(node) = found.node(item) else {
        return;
    };
    let middle = (row.button.top + row.button.bottom) / 2;
    let dotted = |x: i32, top: i32, bottom: i32| {
        for y in (top..bottom).filter(|y| (x + y) % 2 == 0) {
            fill(context, &Rect::sized(x, y, 1, 1), color);
        }
    };
    let x = (row.button.left + row.button.right) / 2;
    if node.parent != 0 || at_root {
        let has_above = node.previous != 0 || node.parent != 0;
        let top = if has_above { row.button.top } else { middle };
        let bottom = if node.next != 0 {
            row.button.bottom
        } else {
            middle
        };
        dotted(x, top, bottom);
        for x in (x..row.button.right).filter(|x| (x + middle) % 2 == 0) {
            fill(context, &Rect::sized(x, middle, 1, 1), color);
        }
    }
    let (mut parent, mut x) = (node.parent, x - found.indent);
    while let Some(node) = found.node(parent) {
        if node.next != 0 && (node.parent != 0 || at_root) {
            dotted(x, row.button.top, row.button.bottom);
        }
        (parent, x) = (node.parent, x - found.indent);
    }
}

/// Where the menu appears if requested with the keyboard.
pub fn menu_place(window: u64) -> Point {
    let caret = tree(window).map_or(0, |tree| tree.caret);
    match area(window, caret, true) {
        Some(area) => to_screen(window, area.left + 4, area.bottom),
        None => to_screen(window, 8, 8),
    }
}

/// Changes the item highlighted when dragging something over it.
pub fn point_out(window: u64, item: u64) -> bool {
    let old = tree(window).map_or(0, |tree| tree.drop_target);
    if old != 0 {
        change_state(window, old, 0, is::DROP_TARGET);
    }
    item == 0 || item != ROOT && change_state(window, item, is::DROP_TARGET, is::DROP_TARGET)
}
