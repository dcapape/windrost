//! Keyboard and mouse.

use crate::base::*;
use crate::clipboard;
use crate::document::{Change, END, Kind, LINE, TAB};
use crate::format::{Paragraph, align, effect, number};
use crate::host::{self, has_focus, pointer_in};
use crate::links;
use crate::native::*;
use crate::rich::*;
use crate::system::*;
use crate::words;
use alloc::rc::Rc;
use alloc::vec::Vec;

const DELETE: u64 = 0x2E;
const INSERT: u64 = 0x2D;

/// How often the selection is extended while dragging.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Unit {
    #[default]
    Letter,
    Word,
    Paragraph,
    Line,
}

/// What is being done with the mouse, and the height of the caret currently set.
#[derive(Default)]
pub struct Drag {
    pub caret: Option<i32>,
    is_on: bool,
    unit: Unit,
    /// What was selected on pressing.
    base: (usize, usize),
    /// When and where it was double-clicked, in case it turns out to be three.
    double: Option<(u32, Point)>,
    /// Where the selected text was pressed: if the mouse moves it is dragged, and if not, the caret
    /// goes there.
    pressed: Option<Point>,
    /// The text of this control that is being dragged.
    pub taken: Option<(usize, usize)>,
    /// Where what is dragged over the control would be dropped, and whether at the end of a line.
    landing: Option<(usize, bool)>,
    pub is_registered: bool,
    /// It has already been tried when drawing it for the first time.
    pub was_tried: bool,
    /// The control has started OLE, because the program had not.
    pub has_ole: bool,
    pub refuses_drops: bool,
}

impl Drag {
    /// With the style of the window.
    pub fn new(style: u32) -> Self {
        const NO_DROPS: u32 = 8;
        Self {
            refuses_drops: style & NO_DROPS != 0,
            ..Self::default()
        }
    }

    pub fn landing(&self) -> Option<(usize, bool)> {
        self.landing
    }

    /// Changes where it would be dropped. Returns where it was.
    pub fn land(&mut self, at: Option<(usize, bool)>) -> Option<(usize, bool)> {
        core::mem::replace(&mut self.landing, at)
    }
}

fn is_shift() -> bool {
    is_pressed(key::SHIFT)
}

fn is_control() -> bool {
    is_pressed(key::CONTROL)
}

// Teclado.

/// Handles a key. Says whether nothing more has to be done with it.
pub fn press(window: u64, code: u64, lparam: u64) -> bool {
    const ALT: i32 = 0x12;
    let message = (wm::KEY_DOWN, code, lparam);
    let (shift, control) = (is_shift(), is_control());
    let Some(rich) = rich(window) else {
        return true;
    };
    if (key::PAGE_UP..=key::DOWN).contains(&code) {
        rich.travel(code, shift, control);
        return true;
    }
    match code {
        key::BACK => {
            let (from, to) = rich.range();
            let is_start = from == to && rich.document.starts_paragraph(from);
            if is_start && !control && rich.leave_list() {
                return true;
            }
            let start = match control {
                true => words::left(rich.document.text(), from),
                false => rich.document.before(from),
            };
            erase(window, message, (start, from), Kind::Backspace);
        }
        DELETE if shift => clipboard::cut(window, message),
        DELETE => {
            let from = rich.range().0;
            let end = match control {
                true => words::right(rich.document.text(), from),
                false => rich.document.after(from),
            };
            if control {
                // Removes the word that starts where the selection does.
                rich.select(from, from);
            }
            erase(window, message, (from, end), Kind::Delete);
        }
        INSERT if control => clipboard::copy(window),
        INSERT if shift => clipboard::paste(window, message, 0),
        INSERT => rich.overwrites = !rich.overwrites,
        key::RETURN => {
            if rich.is_multiline {
                let index = rich.document.paragraph_of(rich.caret);
                let start = rich.document.paragraph_start(index);
                let is_empty = rich.document.paragraph_end(index) == start + 1;
                if shift || !is_empty || !rich.leave_list() {
                    put(window, message, if shift { LINE } else { END });
                }
            }
        }
        _ if control && !is_pressed(ALT) => return command(window, message),
        _ => return false,
    }
    true
}

/// The letters with Control.
fn command(window: u64, message: (u32, u64, u64)) -> bool {
    let Some(rich) = rich(window) else {
        return true;
    };
    let alignment = match message.1 as u8 {
        b'A' => {
            rich.select(0, rich.document.text().len());
            return true;
        }
        b'C' => {
            clipboard::copy(window);
            return true;
        }
        b'X' => {
            clipboard::cut(window, message);
            return true;
        }
        b'V' => {
            clipboard::paste(window, message, 0);
            return true;
        }
        b'Z' | b'Y' => {
            if !rich.is_read_only() {
                rich.undo(message.1 as u8 == b'Y');
            }
            return true;
        }
        b'L' => align::LEFT,
        b'E' => align::CENTER,
        b'R' => align::RIGHT,
        b'J' => align::JUSTIFY,
        _ => return false,
    };
    if !rich.is_read_only() && !rich.is_plain {
        rich.format_paragraphs(|format| format.alignment = alignment);
    }
    true
}

/// Deletes the selection, or a piece if nothing is selected.
fn erase(window: u64, message: (u32, u64, u64), (from, to): (usize, usize), kind: Kind) {
    let is_free = rich(window).is_some_and(|rich| !rich.is_read_only());
    if !is_free {
        return host::refuse_key(window);
    }
    if !may_change(window, message) {
        return;
    }
    let Some(rich) = rich(window) else { return };
    let (from, to) = match rich.is_empty() {
        true => (from, to),
        false => rich.range(),
    };
    rich.replace_range(kind, from, to, Vec::new(), true);
}

/// A character that arrives from the keyboard.
pub fn write(window: u64, message: (u32, u64, u64)) {
    const RUBOUT: u16 = 0x7F;
    let unit = message.1 as u16;
    if unit >= 0x20 && unit != RUBOUT || unit == TAB {
        put(window, message, unit);
    }
}

fn put(window: u64, message: (u32, u64, u64), unit: u16) {
    let is_free = rich(window).is_some_and(|rich| !rich.is_read_only());
    if !is_free {
        return host::refuse_key(window);
    }
    if !may_change(window, message) {
        return;
    }
    let Some(rich) = rich(window) else { return };
    let (from, mut to) = rich.range();
    let covers = rich.overwrites && from == to && unit != END && unit != LINE;
    if covers && !matches!(rich.document.text().get(from), Some(&END) | None) {
        to = rich.document.after(from);
    }
    if rich.document.length() + 1 - (to - from).min(rich.document.length()) > rich.limit {
        rich.todo.is_full = true;
        return;
    }
    rich.replace_range(Kind::Typing, from, to, alloc::vec![unit], true);
}

impl Rich {
    /// Removes the paragraph from its list. Says whether it was in one.
    fn leave_list(&mut self) -> bool {
        let index = self.document.paragraph_of(self.caret);
        let old = self.document.paragraph(index);
        if old.numbering == number::NONE || self.is_read_only() || !self.is_empty() {
            return false;
        }
        let format = Paragraph {
            numbering: number::NONE,
            start: 0,
            offset: 0,
            ..(**old).clone()
        };
        let change = Change::Paragraphs {
            first: index,
            formats: alloc::vec![Rc::new(format)],
        };
        let place = (self.caret, self.caret);
        self.edit(Kind::Other, alloc::vec![change], place, true);
        true
    }

    /// Moves the caret with a key.
    pub fn travel(&mut self, code: u64, shift: bool, control: bool) {
        let (from, to) = self.range();
        let length = self.document.length();
        // How far it reaches: when selecting, also past the last end.
        let most = if shift { length + 1 } else { length };
        let is_chosen = from < to;
        let text = self.document.text();
        let mut goal = None;
        let (at, at_end) = match code {
            key::LEFT if control => {
                let base = if shift { self.caret } else { to };
                (words::left(text, base), false)
            }
            key::RIGHT if control => {
                let base = if shift { self.caret } else { from };
                (words::right(text, base), false)
            }
            key::LEFT if is_chosen && !shift => (from, false),
            key::RIGHT if is_chosen && !shift => (to, false),
            key::LEFT => (self.beside(false), false),
            key::RIGHT => (self.beside(true), false),
            key::HOME if control => (0, false),
            key::END if control => (most, false),
            key::HOME => {
                let line = match shift {
                    true => self.layout.line_of(self.caret, self.at_end),
                    false => self.layout.line_of(from, self.at_end && !is_chosen),
                };
                (self.layout.lines[line].start, false)
            }
            key::END => {
                let base = if shift { self.caret } else { to };
                let line = self.layout.line_of(base, self.at_end && base == self.caret);
                let end = self.layout.lines[line].end;
                match text[end - 1] {
                    END | LINE if !shift => (end - 1, false),
                    // It stays on its own, even if the position also belongs to the next one.
                    _ => (end, true),
                }
            }
            key::UP if control => {
                let base = if shift { self.caret } else { from };
                let index = self.document.paragraph_of(base);
                let start = self.document.paragraph_start(index);
                match start == base && index > 0 {
                    true => (self.document.paragraph_start(index - 1), false),
                    false => (start, false),
                }
            }
            key::DOWN if control => {
                let base = if shift { self.caret } else { to };
                let is_after = self.closes_line(base, shift);
                let index = self.document.paragraph_of(base - is_after as usize);
                (self.document.paragraph_end(index), false)
            }
            key::UP | key::DOWN => {
                let is_down = code == key::DOWN;
                let base = match (shift, is_down) {
                    (true, _) => self.caret,
                    (false, true) => to,
                    (false, false) => from,
                };
                let at_end = match is_down {
                    true => self.closes_line(base, shift),
                    false => self.at_end && base == self.caret,
                };
                let line = self.layout.line_of(base, at_end);
                let kept = self.goal.filter(|_| !shift);
                let x = match kept {
                    Some(x) => x,
                    None => self.x_of(self.caret, self.at_end),
                };
                goal = Some(x);
                match is_down {
                    true if line + 1 < self.layout.lines.len() => self.at_x(line + 1, x),
                    false if line > 0 => self.at_x(line - 1, x),
                    _ if !shift => (base, at_end),
                    true => (length + 1, false),
                    false => (0, false),
                }
            }
            _ => {
                let is_down = code == key::PAGE_DOWN;
                let x = match self.goal {
                    Some(x) => x,
                    None => self.x_of(self.caret, self.at_end),
                };
                goal = Some(x);
                let caret = self.caret_box();
                let old = self.scroll.y;
                self.turn_page(is_down);
                match self.scroll.y - old {
                    0 => {
                        // There are no more pages.
                        goal = None;
                        (if is_down { most } else { 0 }, false)
                    }
                    moved => {
                        let middle = (caret.top + caret.bottom) / 2 + moved;
                        let line = self.layout.line_at(middle);
                        self.at_x(line, x)
                    }
                }
            }
        };
        let at = at.min(most);
        self.select_at(if shift { self.anchor } else { at }, at, at_end);
        self.goal = goal;
        self.todo.show = true;
    }

    /// Whether a position counts as the end of one line and not as the start of the other.
    fn closes_line(&self, at: usize, shift: bool) -> bool {
        let ends = at > 0 && matches!(self.document.text()[at - 1], END | LINE);
        self.at_end && at == self.caret || !shift && !self.is_empty() && ends
    }

    /// The adjacent character, without stopping at what is not visible.
    fn beside(&self, forward: bool) -> usize {
        let document = &self.document;
        let mut at = self.caret;
        loop {
            at = if forward {
                document.after(at)
            } else {
                document.before(at)
            };
            let is_edge = at == 0 || at >= document.length();
            if is_edge || !document.is_hidden(at) {
                return at;
            }
        }
    }

    /// A page, in whole lines.
    pub fn turn_page(&mut self, is_down: bool) {
        let line = &self.layout.lines[self.layout.line_at(self.scroll.y)];
        let line = line.height.max(1);
        let page = (self.area().height() / line).max(1) * line;
        let y = self.scroll.y + if is_down { page } else { -page };
        let top = self.layout.lines[self.layout.line_at(y.max(0))].top;
        self.scroll_to(self.scroll.x, top.max(0));
    }
}

// Mouse.

const DRAG_TIMER: u64 = 0x5E1;

/// Presses the button. `is_double` is whether it is the second time.
pub fn mouse_down(window: u64, x: i32, y: i32, is_double: bool) {
    const NEAR: i32 = 4;
    // They send messages, so nobody has the state borrowed.
    if !has_focus(window) {
        host::take_focus(window);
    }
    host::capture(window, true);
    let Some(rich) = rich(window) else { return };
    // SAFETY: they only read numbers.
    let (now, pause) = unsafe { (GetTickCount(), GetDoubleClickTime()) };
    let is_triple = rich.drag.double.take().is_some_and(|(when, at)| {
        let is_near = (at.x - x).abs() <= NEAR && (at.y - y).abs() <= NEAR;
        !is_double && is_near && now.wrapping_sub(when) <= pause
    });
    if is_double {
        rich.drag.double = Some((now, Point { x, y }));
    }
    let is_bar = x < rich.area().left + rich.bar();
    let unit = match (is_bar, is_double, is_triple) {
        (true, false, _) => Unit::Line,
        (true, true, _) | (_, _, true) => Unit::Paragraph,
        (_, true, _) => Unit::Word,
        _ => Unit::Letter,
    };
    if unit == Unit::Letter && !is_shift() && rich.is_over_selection(x, y) {
        rich.drag.pressed = Some(Point { x, y });
        return;
    }
    let (at, at_end) = rich.at_point(x, y);
    rich.drag.is_on = true;
    rich.drag.unit = unit;
    if unit == Unit::Letter {
        let anchor = if is_shift() { rich.anchor } else { at };
        rich.drag.base = (anchor, anchor);
        rich.select_at(anchor, at, at_end);
    } else {
        rich.drag.base = rich.unit_at(unit, at, at_end);
        let (from, to) = rich.drag.base;
        rich.select(from, to);
    }
    rich.todo.show = !is_bar;
}

pub fn mouse_move(window: u64, x: i32, y: i32) {
    const PACE_MS: u32 = 60;
    /// What the mouse can move without it being a drag.
    const STILL: i32 = 4;
    let Some(rich) = rich(window) else { return };
    if let Some(at) = rich.drag.pressed {
        if (at.x - x).abs() >= STILL || (at.y - y).abs() >= STILL {
            rich.drag.pressed = None;
            // The state is not used again.
            host::capture(window, false);
            crate::drag::start(window);
        }
        return;
    }
    if !rich.drag.is_on {
        return;
    }
    let area = rich.area();
    let is_out = y < area.top || y >= area.bottom || x < area.left || x >= area.right;
    // Outside it keeps moving even if the mouse is still.
    host::timer(window, DRAG_TIMER, is_out.then_some(PACE_MS));
    rich.extend(x, y);
}

/// The mouse is still outside with the button pressed.
pub fn tick(window: u64, timer: u64) -> bool {
    if timer != DRAG_TIMER {
        return false;
    }
    let at = pointer_in(window);
    mouse_move(window, at.x, at.y);
    true
}

pub fn mouse_up(window: u64) {
    let Some(rich) = rich(window) else { return };
    if let Some(at) = rich.drag.pressed.take() {
        let (at, at_end) = rich.at_point(at.x, at.y);
        rich.select_at(at, at, at_end);
        host::capture(window, false);
        return;
    }
    if core::mem::take(&mut rich.drag.is_on) {
        // The state is not used again.
        host::timer(window, DRAG_TIMER, None);
        host::capture(window, false);
    }
}

/// Another window takes the mouse.
pub fn lose_capture(window: u64) {
    if let Some(rich) = rich(window) {
        rich.drag.is_on = false;
        rich.drag.pressed = None;
        host::timer(window, DRAG_TIMER, None);
    }
}

/// Right-clicking outside the selection moves the caret.
pub fn right_down(window: u64, x: i32, y: i32) {
    if !has_focus(window) {
        // Nobody has the state borrowed.
        host::take_focus(window);
    }
    let Some(rich) = rich(window) else { return };
    let (at, at_end) = rich.at_point(x, y);
    let (from, to) = rich.range();
    if from == to || !(from..to).contains(&at) {
        rich.select_at(at, at, at_end);
    }
}

pub fn wheel(window: u64, wparam: u64) {
    let Some(rich) = rich(window) else { return };
    let turn = high(wparam);
    if is_control() {
        const STEP: i32 = 10;
        let (up, down) = rich.fonts.zoom;
        let now = up * 100 / down;
        let next = (now + turn.signum() * STEP).clamp(10, 500);
        rich.set_zoom(next, 100);
        return;
    }
    let line = rich.layout.lines[rich.layout.line_at(rich.scroll.y)].height;
    rich.scroll_to(rich.scroll.x, rich.scroll.y - wheel_lines(wparam) * line);
}

impl Rich {
    pub fn set_zoom(&mut self, up: i32, down: i32) {
        self.fonts.zoom = (up, down);
        self.fonts.clear();
        self.arrange();
    }

    /// The word, paragraph or line at a position.
    pub fn unit_at(&self, unit: Unit, at: usize, at_end: bool) -> (usize, usize) {
        let document = &self.document;
        match unit {
            Unit::Letter => (at, at),
            Unit::Word => {
                let text = document.text();
                // Spaces go with the word before them, if it is in the same paragraph.
                let (start, _) = words::around(text, at);
                let is_space = words::is_white(text[start]);
                let has_word = start > 0 && !matches!(text[start - 1], END | 0x0B | 0x0C);
                let start = match is_space && has_word {
                    true => words::left(text, start),
                    false => start,
                };
                (start, words::right(text, at).max(start))
            }
            Unit::Paragraph => {
                let index = document.paragraph_of(at);
                (
                    document.paragraph_start(index),
                    document.paragraph_end(index),
                )
            }
            Unit::Line => {
                let line = &self.layout.lines[self.layout.line_of(at, at_end)];
                (line.start, line.end)
            }
        }
    }

    /// Extends the selection to where the mouse is.
    fn extend(&mut self, x: i32, y: i32) {
        let (at, at_end) = self.at_point(x, y);
        let base = self.drag.base;
        let (from, to) = self.unit_at(self.drag.unit, at, at_end);
        match from < base.0 {
            true => self.select_at(base.1, from, at_end),
            false => self.select_at(base.0, to.max(base.1), at_end),
        }
        self.todo.show = true;
    }

    /// The character that is right at a point.
    fn letter_at(&mut self, x: i32, y: i32) -> Option<usize> {
        let origin = self.origin();
        let (x, y) = (x - origin.x, y - origin.y);
        if y < 0 || y >= self.layout.height() {
            return None;
        }
        let index = self.layout.line_at(y);
        let start = self.layout.lines[index].start;
        let places = self.places(index);
        let at = places
            .windows(2)
            .position(|pair| (pair[0]..pair[1]).contains(&x))?;
        Some(start + at)
    }

    /// Whether what can be dragged is at a point.
    fn is_over_selection(&mut self, x: i32, y: i32) -> bool {
        let (from, to) = self.range();
        let is_shown = from != to && self.password == 0;
        is_shown
            && self
                .letter_at(x, y)
                .is_some_and(|at| (from..to).contains(&at))
    }

    pub fn link_at(&mut self, x: i32, y: i32) -> Option<(usize, usize)> {
        let at = self.letter_at(x, y)?;
        match self.document.letter(at).has(effect::LINK) {
            true => links::address_at(&self.document, at),
            false => None,
        }
    }
}

/// Notifies of what the mouse does over a link. Says whether the program takes care of it.
pub fn notify_link(window: u64, message: (u32, u64, u64), x: i32, y: i32) -> bool {
    let Some(rich) = rich(window) else {
        return false;
    };
    if rich.events & event::LINK == 0 || rich.drag.is_on && message.0 == wm::MOUSE_MOVE {
        return false;
    }
    match rich.link_at(x, y) {
        Some(range) => notify_about(window, en::LINK, message, range),
        None => false,
    }
}

/// Sets the appropriate pointer. Returns whether it has set it.
pub fn set_cursor(window: u64) -> bool {
    set_cursor_at(window, pointer_in(window))
}

/// The same, with the pointer at a position.
pub fn set_cursor_at(window: u64, at: Point) -> bool {
    const ARROW: u64 = 32512;
    const TEXT: u64 = 32513;
    const HAND: u64 = 32649;
    let Some(rich) = rich(window) else {
        return false;
    };
    let shape = match rich.link_at(at.x, at.y) {
        Some(_) => HAND,
        None if at.x < rich.area().left + rich.bar() && rich.bar() > 0 => ARROW,
        None if rich.is_over_selection(at.x, at.y) => ARROW,
        None => TEXT,
    };
    // SAFETY: they are system pointers.
    let cursor = unsafe { LoadCursorW(0, shape) };
    host::set_cursor(window, cursor, shape == TEXT);
    true
}
