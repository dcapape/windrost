//! `Edit`: text box with one or several lines.
//!
//! The text is in a single list of UTF-16 units and `lines` says where each line starts. The width
//! of a line is the sum of those of its characters, which is stored.

use crate::controls::{back_brush, common, is_enabled, measuring, notify, paint};
use crate::graphics::{self, measure, theme};
use crate::input::{GetKeyState, KillTimer, SetTimer};
use crate::message::send;
use crate::native::*;
use crate::notice::{ReleaseCapture, SetCapture, SetFocus};
use crate::paint::invalidate;
use crate::scroll::{self, ScrollInfo, SetScrollInfo, order};
use crate::system::{CreateCaret, DestroyCaret, SetCaretPos, ShowCaret};
use crate::text::{CharLowerBuffW, CharUpperBuffW, units};
use crate::window::{CreateStruct, with};
use crate::{TRUE, clipboard, combo, frame, menu};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;

pub mod drops;

/// Text box messages.
pub mod em {
    pub const GET_SELECTION: u32 = 0xB0;
    pub const SET_SELECTION: u32 = 0xB1;
    pub const GET_AREA: u32 = 0xB2;
    pub const SET_AREA: u32 = 0xB3;
    pub const SET_AREA_QUIETLY: u32 = 0xB4;
    pub const SCROLL: u32 = 0xB5;
    pub const SCROLL_LINES: u32 = 0xB6;
    pub const SHOW_CARET: u32 = 0xB7;
    pub const IS_MODIFIED: u32 = 0xB8;
    pub const SET_MODIFIED: u32 = 0xB9;
    pub const LINE_COUNT: u32 = 0xBA;
    pub const LINE_START: u32 = 0xBB;
    pub const SET_BLOCK: u32 = 0xBC;
    pub const GET_BLOCK: u32 = 0xBD;
    pub const THUMB: u32 = 0xBE;
    pub const LINE_LENGTH: u32 = 0xC1;
    pub const REPLACE: u32 = 0xC2;
    pub const GET_LINE: u32 = 0xC4;
    pub const SET_LIMIT: u32 = 0xC5;
    pub const CAN_UNDO: u32 = 0xC6;
    pub const UNDO: u32 = 0xC7;
    pub const SOFT_BREAKS: u32 = 0xC8;
    pub const LINE_OF: u32 = 0xC9;
    pub const SET_TABS: u32 = 0xCB;
    pub const SET_PASSWORD: u32 = 0xCC;
    pub const FORGET_UNDO: u32 = 0xCD;
    pub const FIRST_LINE: u32 = 0xCE;
    pub const SET_READ_ONLY: u32 = 0xCF;
    pub const GET_PASSWORD: u32 = 0xD2;
    pub const SET_MARGINS: u32 = 0xD3;
    pub const GET_MARGINS: u32 = 0xD4;
    pub const GET_LIMIT: u32 = 0xD5;
    pub const PLACE_OF: u32 = 0xD6;
    pub const FROM_POINT: u32 = 0xD7;
    /// Hint text while it is empty.
    pub const SET_CUE: u32 = 0x1501;
    pub const GET_CUE: u32 = 0x1502;
}

/// Estilos.
mod es {
    pub const CENTER: u32 = 0x1;
    pub const RIGHT: u32 = 0x2;
    pub const MULTILINE: u32 = 0x4;
    pub const UPPER: u32 = 0x8;
    pub const LOWER: u32 = 0x10;
    pub const PASSWORD: u32 = 0x20;
    pub const AUTO_VERTICAL: u32 = 0x40;
    pub const AUTO_HORIZONTAL: u32 = 0x80;
    pub const KEEP_SELECTION: u32 = 0x100;
    pub const READ_ONLY: u32 = 0x800;
    pub const WANT_RETURN: u32 = 0x1000;
    pub const NUMBER: u32 = 0x2000;
}

/// Avisos.
pub mod en {
    pub const FOCUS: u64 = 0x100;
    pub const NO_FOCUS: u64 = 0x200;
    pub const CHANGED: u64 = 0x300;
    pub const UPDATED: u64 = 0x400;
    pub const FULL: u64 = 0x501;
    pub const SCROLLED_ACROSS: u64 = 0x601;
    pub const SCROLLED: u64 = 0x602;
}

pub const CUT: u32 = 0x300;
pub const COPY: u32 = 0x301;
pub const PASTE: u32 = 0x302;
pub const CLEAR: u32 = 0x303;
pub const UNDO: u32 = 0x304;

const CARRIAGE: u16 = 0x0D;
const FEED: u16 = 0x0A;
const TAB: u16 = 0x09;
/// What fits if the program does not say otherwise.
const LIMIT: usize = 30_000;
const NO_LIMIT: usize = 0x7FFF_FFFE;
/// The one that scrolls the text with the button pressed and the mouse outside.
const DRAG_TIMER: u64 = 1;

/// What is being done. Consecutive actions of the same type are undone at once.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Typing,
    Backspace,
    Delete,
    Other,
}

/// The last thing that has changed: at `at` there are `added` units where `removed` used to be.
struct Undo {
    at: usize,
    added: usize,
    removed: Vec<u16>,
    kind: Kind,
}

struct Edit {
    style: u32,
    /// `ComboBox` whose field it is, or zero.
    combo: u64,
    text: Vec<u16>,
    /// Where each line starts.
    lines: Vec<usize>,
    /// Width of the longest line.
    widest: i32,
    /// Fixed end of the selection and the moving one, which is the caret.
    anchor: usize,
    caret: usize,
    /// First visible line and the horizontal scroll.
    top: usize,
    x: i32,
    /// Where the text goes, and whether the program has chosen it.
    area: Rect,
    given_area: bool,
    margins: (i32, i32),
    limit: usize,
    modified: bool,
    undo: Option<Undo>,
    password: u16,
    soft_breaks: bool,
    cue: Vec<u16>,
    cue_with_focus: bool,
    /// Font measurements.
    height: i32,
    average: i32,
    widths: BTreeMap<u16, i32>,
    tabs: Vec<i32>,
    redraw: bool,
    /// Where the selected text was pressed: if the mouse moves it is dragged, and if not, the caret
    /// goes there.
    pressed: Option<(i32, i32)>,
    /// The text that is being dragged out.
    taken: Option<(usize, usize)>,
    /// Where what is dragged over the box would be dropped.
    landing: Option<usize>,
    /// Copy of the text in a `LocalAlloc` block, if the program has requested it that way.
    block: u64,
}

static EDITS: Lock<BTreeMap<u64, Edit>> = Lock::new(BTreeMap::new());

fn with_edit<T>(window: u64, action: impl FnOnce(&mut Edit) -> T) -> Option<T> {
    EDITS.lock().get_mut(&window).map(action)
}

fn is_high(unit: u16) -> bool {
    (0xD800..0xDC00).contains(&unit)
}

fn is_low(unit: u16) -> bool {
    (0xDC00..0xE000).contains(&unit)
}

fn is_space(unit: u16) -> bool {
    matches!(unit, 0x20 | TAB | CARRIAGE | FEED)
}

impl Edit {
    fn has(&self, style: u32) -> bool {
        self.style & style != 0
    }

    fn is_multiline(&self) -> bool {
        self.has(es::MULTILINE)
    }

    /// Long lines continue on the one below.
    fn wraps(&self) -> bool {
        let slides = self.has(es::AUTO_HORIZONTAL | ws::HORIZONTAL_SCROLL);
        self.is_multiline() && (!slides || self.has(es::CENTER | es::RIGHT))
    }

    fn selection(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    fn rows(&self) -> usize {
        (self.area.height() / self.height).max(1) as usize
    }

    fn last_top(&self) -> usize {
        self.lines.len().saturating_sub(self.rows())
    }

    // Lines.

    fn line_of(&self, at: usize) -> usize {
        self.lines.partition_point(|&start| start <= at).max(1) - 1
    }

    /// End of a line, without its line break.
    fn line_end(&self, line: usize) -> usize {
        let Some(&next) = self.lines.get(line + 1) else {
            return self.text.len();
        };
        match self.text[..next].ends_with(&[CARRIAGE, FEED]) {
            true => next - 2,
            false => next,
        }
    }

    // Medidas.

    /// Records the width of the characters not yet known.
    fn learn(&mut self, window: u64, from: usize, to: usize) {
        let missing = |unit: &&u16| !self.widths.contains_key(unit);
        let mut new: Vec<u16> = self.text[from..to]
            .iter()
            .filter(missing)
            .copied()
            .collect();
        if self.password != 0 && !self.widths.contains_key(&self.password) {
            new.push(self.password);
        }
        new.sort_unstable();
        new.dedup();
        if new.is_empty() {
            return;
        }
        measuring(window, |context| {
            for unit in new {
                // Of a pair, all the width goes in the first half.
                let width = match unit {
                    _ if is_low(unit) => 0,
                    _ if is_high(unit) => measure(context, &[unit, 0xDC00]).x,
                    _ => measure(context, &[unit]).x,
                };
                self.widths.insert(unit, width);
            }
        });
    }

    fn advance(&self, unit: u16, x: i32) -> i32 {
        let unit = match self.password {
            0 => unit,
            _ if is_low(unit) => return 0,
            password => password,
        };
        if unit != TAB {
            return self.widths.get(&unit).copied().unwrap_or(0);
        }
        let every = (self.average * 8).max(1);
        let stop = match self.tabs[..] {
            [] => None,
            [every] => Some((x / every.max(1) + 1) * every),
            ref stops => stops.iter().copied().find(|&stop| stop > x),
        };
        stop.unwrap_or((x / every + 1) * every) - x
    }

    fn width(&self, from: usize, to: usize) -> i32 {
        let units = self.text[from..to].iter();
        units.fold(0, |x, &unit| x + self.advance(unit, x))
    }

    /// How far a line is from the left edge if it is centered or right-aligned.
    fn indent(&self, line: usize) -> i32 {
        if !self.has(es::CENTER | es::RIGHT) {
            return 0;
        }
        let used = self.width(self.lines[line], self.line_end(line));
        let free = (self.area.width() - used - 1).max(0);
        if self.has(es::CENTER) { free / 2 } else { free }
    }

    /// Where a position is, relative to the window.
    fn place(&self, at: usize) -> (i32, i32) {
        let line = self.line_of(at);
        let end = at.min(self.line_end(line));
        let x = self.indent(line) + self.width(self.lines[line], end) - self.x;
        let y = (line as i32 - self.top as i32) * self.height;
        (self.area.left + x, self.area.top + y)
    }

    /// The position of a line closest to a distance from the edge.
    fn nearest(&self, line: usize, x: i32) -> usize {
        let (start, end) = (self.lines[line], self.line_end(line));
        let mut now = self.indent(line);
        let mut at = start;
        while at < end {
            let next = self.after(at);
            let width = self.width(start, next) + self.indent(line) - now;
            if x < now + (width + 1) / 2 {
                break;
            }
            (now, at) = (now + width, next);
        }
        at.min(end)
    }

    fn at_point(&self, x: i32, y: i32) -> usize {
        let row = (y - self.area.top).div_euclid(self.height);
        let line = (self.top as i32 + row).clamp(0, self.lines.len() as i32 - 1);
        self.nearest(line as usize, x - self.area.left + self.x)
    }

    /// Finds where each line starts.
    fn arrange(&mut self, window: u64) {
        self.learn(window, 0, self.text.len());
        self.lines.clear();
        self.lines.push(0);
        self.widest = 0;
        if !self.is_multiline() {
            self.widest = self.width(0, self.text.len());
            self.top = 0;
            return;
        }
        let room = match self.wraps() {
            true => self.area.width().max(1),
            false => i32::MAX,
        };
        let (mut start, mut x) = (0, 0);
        // After the last space, where it can be broken.
        let mut word = 0;
        let mut at = 0;
        while at < self.text.len() {
            let unit = self.text[at];
            if self.text[at..].starts_with(&[CARRIAGE, FEED]) {
                self.widest = self.widest.max(x);
                (at, x) = (at + 2, 0);
                (start, word) = (at, at);
                self.lines.push(at);
                continue;
            }
            let width = self.advance(unit, x);
            if x + width > room && at > start && !is_space(unit) && !is_low(unit) {
                start = if word > start { word } else { at };
                (at, word, x) = (start, start, 0);
                self.lines.push(start);
                continue;
            }
            x += width;
            at += 1;
            if is_space(unit) {
                word = at;
            }
            self.widest = self.widest.max(x);
        }
        self.top = self.top.min(self.last_top());
    }

    /// Everything fits, if the box does not scroll.
    fn fits(&self) -> bool {
        if self.is_multiline() {
            let slides = self.has(es::AUTO_VERTICAL | ws::VERTICAL_SCROLL);
            return slides || self.lines.len() <= self.rows();
        }
        self.has(es::AUTO_HORIZONTAL) || self.widest < self.area.width()
    }

    /// Scrolls just enough for the caret to be visible.
    fn show_caret(&mut self) {
        let line = self.line_of(self.caret);
        let rows = self.rows();
        if line < self.top {
            self.top = line;
        } else if line >= self.top + rows {
            self.top = line + 1 - rows;
        }
        if self.wraps() {
            self.x = 0;
            return;
        }
        let width = self.area.width().max(1);
        let end = self.line_end(line);
        let x = self.width(self.lines[line], self.caret.min(end));
        if x < self.x {
            self.x = (x - width / 3).max(0);
        } else if x >= self.x + width {
            self.x = x - width + 1 + width / 3;
        }
        // Without leaving a gap at the end.
        self.x = self.x.min((self.widest + 1 - width).max(0));
    }

    // Movimiento.

    fn before(&self, at: usize) -> usize {
        match at {
            0 => 0,
            _ if self.is_multiline() && self.text[..at].ends_with(&[CARRIAGE, FEED]) => at - 2,
            2.. if is_low(self.text[at - 1]) && is_high(self.text[at - 2]) => at - 2,
            _ => at - 1,
        }
    }

    fn after(&self, at: usize) -> usize {
        match self.text[at..] {
            [] => at,
            [CARRIAGE, FEED, ..] if self.is_multiline() => at + 2,
            [first, second, ..] if is_high(first) && is_low(second) => at + 2,
            _ => at + 1,
        }
    }

    fn word_before(&self, mut at: usize) -> usize {
        while at > 0 && is_space(self.text[at - 1]) {
            at -= 1;
        }
        while at > 0 && !is_space(self.text[at - 1]) {
            at -= 1;
        }
        at
    }

    fn word_after(&self, mut at: usize) -> usize {
        while at < self.text.len() && !is_space(self.text[at]) {
            at += 1;
        }
        while at < self.text.len() && is_space(self.text[at]) {
            at += 1;
        }
        at
    }

    /// Moves the caret to another line, at the same horizontal position.
    fn move_lines(&self, lines: i32) -> usize {
        let line = self.line_of(self.caret);
        let start = self.lines[line];
        let x = self.indent(line) + self.width(start, self.caret.min(self.line_end(line)));
        let last = self.lines.len() as i32 - 1;
        self.nearest((line as i32 + lines).clamp(0, last) as usize, x)
    }

    // Cambios.

    /// Replaces the selection with another text, without checking whether it fits.
    fn replace(&mut self, window: u64, new: &[u16], kind: Option<Kind>) {
        let (start, end) = self.selection();
        let removed: Vec<u16> = self.text.splice(start..end, new.iter().copied()).collect();
        (self.caret, self.anchor) = (start + new.len(), start + new.len());
        self.record(start, new.len(), removed, kind);
        self.modified = true;
        self.arrange(window);
    }

    fn record(&mut self, at: usize, added: usize, mut removed: Vec<u16>, kind: Option<Kind>) {
        let Some(kind) = kind else {
            self.undo = None;
            return;
        };
        if let Some(last) = &mut self.undo
            && last.kind == kind
        {
            match kind {
                Kind::Typing if removed.is_empty() && at == last.at + last.added => {
                    last.added += added;
                    return;
                }
                Kind::Backspace if last.at == at + removed.len() => {
                    removed.append(&mut last.removed);
                    (last.at, last.removed) = (at, removed);
                    return;
                }
                Kind::Delete if last.at == at => {
                    last.removed.append(&mut removed);
                    return;
                }
                _ => {}
            }
        }
        self.undo = Some(Undo {
            at,
            added,
            removed,
            kind,
        });
    }

    /// Text given to the program, with the line breaks added by word wrap if it has requested them.
    fn given_text(&self) -> Vec<u16> {
        if !self.soft_breaks || !self.wraps() {
            return self.text.clone();
        }
        let mut text = Vec::with_capacity(self.text.len());
        let ends = self.lines.iter().skip(1).copied().chain([self.text.len()]);
        for (index, (&start, end)) in self.lines.iter().zip(ends).enumerate() {
            text.extend_from_slice(&self.text[start..end]);
            let is_soft = !self.text[start..end].ends_with(&[CARRIAGE, FEED]);
            if is_soft && index + 1 < self.lines.len() {
                text.extend_from_slice(&[CARRIAGE, CARRIAGE, FEED]);
            }
        }
        text
    }

    /// The block with the current text. It belongs to the box until the program gives it another.
    fn fill_block(&mut self) -> u64 {
        let mut text = self.given_text();
        text.push(0);
        // SAFETY: the block is from `LocalAlloc` and it is checked that the text fits.
        unsafe {
            if self.block == 0 || LocalSize(self.block) < size_of_val(&text[..]) {
                let new = LocalAlloc(0, size_of_val(&text[..]));
                if new == 0 {
                    return 0;
                }
                LocalFree(self.block);
                self.block = new;
            }
            (self.block as *mut u16).copy_from_nonoverlapping(text.as_ptr(), text.len());
        }
        self.block
    }
}

// What surrounds it.

fn tell(window: u64, code: u64) {
    match with_edit(window, |edit| edit.combo).unwrap_or(0) {
        0 => notify(window, code),
        combo => combo::edit_told(combo, code),
    }
}

/// Measures the font and finds the place of the text.
fn set_font(window: u64) {
    let (height, average) = measuring(window, |context| {
        let letters: Vec<u16> = ('A'..='Z').chain('a'..='z').map(|c| c as u16).collect();
        let size = measure(context, &letters);
        (size.y.max(1), (size.x / 26 + 1) / 2)
    });
    with_edit(window, |edit| {
        edit.widths.clear();
        (edit.height, edit.average) = (height, average);
        // How far the characters stick out.
        edit.margins = (height / 5, height / 5);
    });
    place_text(window);
}

/// Computes the text area and lays out the lines again.
fn place_text(window: u64) {
    let Some(info) = info(window) else {
        return;
    };
    let (width, height) = (info.client.width(), info.client.height());
    with_edit(window, |edit| {
        if !edit.given_area {
            // One pixel between the border and the text, if it fits.
            let has_border = info.frame.width() > width;
            let gap = has_border as i32;
            let top = if height >= edit.height + 2 * gap {
                gap
            } else {
                0
            };
            let left = gap + edit.margins.0;
            let right = (width - gap - edit.margins.1).max(left);
            let bottom = match edit.is_multiline() {
                true => (height - top).max(top),
                false => (top + edit.height).min(height),
            };
            edit.area = Rect::new(left, top, right, bottom);
            if edit.is_multiline() {
                // Whole lines.
                let rows = edit.rows() as i32;
                edit.area.bottom = (top + rows * edit.height).min(height);
            }
        }
        edit.arrange(window);
        edit.show_caret();
    });
    update(window);
}

fn place_caret(window: u64) {
    if state().focus != window {
        return;
    }
    let at = with_edit(window, |edit| {
        let (x, y) = edit.place(edit.caret);
        // At the end of a wrapped line it stays inside.
        (x.min(edit.area.right - 1).max(edit.area.left - 1), y)
    });
    if let Some((x, y)) = at {
        SetCaretPos(x, y);
    }
}

/// Sets the scroll bars and redraws.
fn update(window: u64) {
    let measured = with_edit(window, |edit| {
        let info = |last: i32, page: i32, position: i32| ScrollInfo {
            mask: scroll::mask::ALL | scroll::mask::DISABLE_USELESS,
            minimum: 0,
            maximum: last,
            page: page as u32,
            position,
            ..ScrollInfo::default()
        };
        let lines = edit.lines.len() as i32 - 1;
        let vertical = edit
            .has(ws::VERTICAL_SCROLL)
            .then(|| info(lines, edit.rows() as i32, edit.top as i32));
        let horizontal = edit
            .has(ws::HORIZONTAL_SCROLL)
            .then(|| info(edit.widest, edit.area.width(), edit.x));
        (edit.redraw && edit.is_multiline()).then_some((vertical, horizontal))
    });
    if let Some(Some((vertical, horizontal))) = measured {
        for (which, info) in [
            (scroll::VERTICAL, vertical),
            (scroll::HORIZONTAL, horizontal),
        ] {
            if let Some(info) = info {
                // SAFETY: it is a complete `SCROLLINFO`.
                unsafe { SetScrollInfo(window, which, &info, TRUE) };
            }
        }
    }
    place_caret(window);
    if with_edit(window, |edit| edit.redraw) == Some(true) {
        invalidate(window, None, true);
    }
}

/// Shows the caret, redraws and notifies if it has scrolled.
fn follow(window: u64) {
    let moved = with_edit(window, |edit| {
        let before = (edit.top, edit.x);
        edit.show_caret();
        (
            edit.top != before.0,
            edit.x != before.1 && edit.is_multiline(),
        )
    });
    update(window);
    let (down, across) = moved.unwrap_or_default();
    if across {
        tell(window, en::SCROLLED_ACROSS);
    }
    if down {
        tell(window, en::SCROLLED);
    }
}

/// After changing the text: notifies before and after drawing it.
fn changed(window: u64) {
    follow(window);
    tell(window, en::UPDATED);
    tell(window, en::CHANGED);
}

// Editing.

/// Puts a text in place of the selection, as much as fits. With `None` it cannot be undone.
fn insert(window: u64, new: &[u16], kind: Option<Kind>) {
    let Some((new, cut, replaces)) = with_edit(window, |edit| {
        let (start, end) = edit.selection();
        let room = edit.limit.saturating_sub(edit.text.len() - (end - start));
        let mut new = cased(edit.style, new);
        let cut = new.len() > room;
        new.truncate(room);
        (new, cut, start != end)
    }) else {
        return;
    };
    let mut full = cut;
    let mut fitting = new.len();
    if cut && new.is_empty() && !replaces {
        tell(window, en::FULL);
        return;
    }
    let done = with_edit(window, |edit| {
        let limited = match edit.is_multiline() {
            true => !edit.has(es::AUTO_VERTICAL | ws::VERTICAL_SCROLL),
            false => !edit.has(es::AUTO_HORIZONTAL),
        };
        if limited && !new.is_empty() {
            // The longest one that fits, by binary search.
            let (start, end) = edit.selection();
            let old = edit.text.clone();
            let attempt = |edit: &mut Edit, length: usize| {
                let units = new[..length].iter().copied();
                edit.text.clone_from(&old);
                edit.text.splice(start..end, units);
                edit.arrange(window);
                edit.fits()
            };
            if !attempt(edit, fitting) {
                full = true;
                let (mut yes, mut no) = (0, fitting);
                while no - yes > 1 {
                    let middle = (yes + no) / 2;
                    match attempt(edit, middle) {
                        true => yes = middle,
                        false => no = middle,
                    }
                }
                fitting = yes;
            }
            edit.text = old;
            if fitting == 0 && !replaces {
                edit.arrange(window);
                return false;
            }
        }
        edit.replace(window, &new[..fitting], kind);
        true
    });
    if full {
        tell(window, en::FULL);
    }
    if done == Some(true) {
        changed(window);
    }
}

/// Aplica `ES_UPPERCASE` o `ES_LOWERCASE`.
fn cased(style: u32, text: &[u16]) -> Vec<u16> {
    let mut text = text.to_vec();
    let count = text.len() as u32;
    // SAFETY: it changes each character in place.
    unsafe {
        if style & es::UPPER != 0 {
            CharUpperBuffW(text.as_mut_ptr(), count);
        } else if style & es::LOWER != 0 {
            CharLowerBuffW(text.as_mut_ptr(), count);
        }
    }
    text
}

/// Deletes the selection, or if there is none, up to where `reach` says.
fn erase(window: u64, kind: Kind, reach: impl FnOnce(&Edit) -> usize) {
    let done = with_edit(window, |edit| {
        let mut kind = kind;
        if edit.anchor == edit.caret {
            edit.anchor = reach(edit);
        } else {
            kind = Kind::Other;
        }
        if edit.anchor == edit.caret {
            return false;
        }
        edit.replace(window, &[], Some(kind));
        true
    });
    if done == Some(true) {
        changed(window);
    }
}

fn undo(window: u64) {
    let done = with_edit(window, |edit| {
        let Some(last) = edit.undo.take() else {
            return false;
        };
        (edit.anchor, edit.caret) = (last.at, last.at + last.added);
        // The opposite gets recorded, so undoing again redoes it.
        edit.replace(window, &last.removed, Some(Kind::Other));
        edit.anchor = last.at;
        true
    });
    if done == Some(true) {
        changed(window);
    }
}

fn select(window: u64, anchor: usize, caret: usize) {
    with_edit(window, |edit| {
        let last = edit.text.len();
        (edit.anchor, edit.caret) = (anchor.min(last), caret.min(last));
    });
}

fn copy(window: u64) -> bool {
    let text = with_edit(window, |edit| {
        let (start, end) = edit.selection();
        match edit.password {
            0 => edit.text[start..end].to_vec(),
            _ => Vec::new(), // passwords are not copied
        }
    });
    text.is_some_and(|text| !text.is_empty() && clipboard::put_text(window, &text))
}

fn paste(window: u64) {
    let text = clipboard::text(window);
    if let Some(text) = text.and_then(|text| fitting(window, &text)) {
        insert(window, &text, Some(Kind::Other));
    }
}

/// What the box takes of a text that comes from elsewhere, if it takes any.
fn fitting(window: u64, text: &[u16]) -> Option<Vec<u16>> {
    let mut text = text.to_vec();
    let style = with_edit(window, |edit| edit.style).unwrap_or(0);
    if style & es::MULTILINE == 0 {
        // Only the first line.
        let end = text.iter().position(|unit| [CARRIAGE, FEED].contains(unit));
        text.truncate(end.unwrap_or(text.len()));
    }
    let is_digit = |unit: &u16| (0x30..=0x39).contains(unit);
    let is_good = style & es::NUMBER == 0 || text.iter().all(is_digit);
    is_good.then_some(text)
}

fn is_read_only(window: u64) -> bool {
    with_edit(window, |edit| edit.has(es::READ_ONLY)) != Some(false)
}

/// Handles the clipboard and menu commands.
fn command(window: u64, message: u32) {
    match message {
        COPY => {
            copy(window);
        }
        _ if is_read_only(window) => {}
        CUT => {
            if copy(window) {
                erase(window, Kind::Other, |edit| edit.caret);
            }
        }
        PASTE => paste(window),
        CLEAR => erase(window, Kind::Other, |edit| edit.caret),
        _ => undo(window),
    }
}

fn show_menu(window: u64, lparam: u64) {
    const GRAYED: u32 = 1;
    const SEPARATOR: u32 = 0x800;
    const RETURN_COMMAND: u32 = 0x100;
    const UNICODE_TEXT: u32 = 13;
    let Some((selected, all, can_undo, writes, secret)) = with_edit(window, |edit| {
        let (start, end) = edit.selection();
        let all = end - start == edit.text.len();
        let writes = !edit.has(es::READ_ONLY);
        let can_undo = edit.undo.is_some();
        (start != end, all, can_undo, writes, edit.password != 0)
    }) else {
        return;
    };
    let can_paste = clipboard::IsClipboardFormatAvailable(UNICODE_TEXT) != 0;
    let entries = [
        (UNDO, "&Deshacer", can_undo && writes),
        (0, "", true),
        (CUT, "Cor&tar", selected && writes && !secret),
        (COPY, "&Copiar", selected && !secret),
        (PASTE, "&Pegar", can_paste && writes),
        (CLEAR, "&Eliminar", selected && writes),
        (0, "", true),
        (em::SET_SELECTION, "&Seleccionar todo", !all),
    ];
    let (mut x, mut y) = (low(lparam), high(lparam));
    if lparam as u32 == u32::MAX {
        // With the keyboard, next to the caret.
        let origin = info(window).map_or((0, 0), |info| (info.client.left, info.client.top));
        let at = with_edit(window, |edit| edit.place(edit.caret)).unwrap_or_default();
        (x, y) = (origin.0 + at.0, origin.1 + at.1);
    }
    let popup = menu::CreatePopupMenu();
    for (id, text, enabled) in entries {
        let flags = match (id, enabled) {
            (0, _) => SEPARATOR,
            (_, false) => GRAYED,
            _ => 0,
        };
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // SAFETY: the text is valid during the call.
        unsafe { menu::AppendMenuW(popup, flags, id as u64, text.as_ptr() as u64) };
    }
    // SAFETY: no recibe punteros.
    let chosen = unsafe { menu::TrackPopupMenuEx(popup, RETURN_COMMAND, x, y, window, 0) };
    menu::DestroyMenu(popup);
    match chosen as u32 {
        0 => {}
        em::SET_SELECTION => {
            send(window, em::SET_SELECTION, 0, -1i64 as u64);
        }
        message => {
            send(window, message, 0, 0);
        }
    }
}

// Desplazamiento.

/// Scrolls lines and horizontal pixels. Returns the lines it has moved.
fn scroll_by(window: u64, lines: i32, across: i32) -> i32 {
    let moved = with_edit(window, |edit| {
        let before = (edit.top as i32, edit.x);
        let last = edit.last_top() as i32;
        edit.top = before.0.saturating_add(lines).min(last).max(0) as usize;
        let most = (edit.widest + 1 - edit.area.width()).max(0);
        edit.x = before.1.saturating_add(across).min(most).max(0);
        (edit.top as i32 - before.0, edit.x - before.1)
    });
    let (down, across) = moved.unwrap_or_default();
    if (down, across) != (0, 0) {
        update(window);
    }
    if across != 0 {
        tell(window, en::SCROLLED_ACROSS);
    }
    if down != 0 {
        tell(window, en::SCROLLED);
    }
    down
}

fn scroll_order(window: u64, wparam: u64, vertical: bool) -> i32 {
    const FAR: i32 = 0x100_0000;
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
    let measured = with_edit(window, |edit| match vertical {
        true => (1, edit.rows() as i32, edit.top as i32),
        false => (edit.average, edit.area.width(), edit.x),
    });
    let Some((step, page, now)) = measured else {
        return 0;
    };
    let distance = match wparam as u32 & 0xFFFF {
        order::LINE_BACK => -step,
        order::LINE_FORWARD => step,
        order::PAGE_BACK => -page,
        order::PAGE_FORWARD => page,
        order::THUMB_POSITION | order::THUMB_TRACK => info.tracked - now,
        order::FIRST => -FAR,
        order::LAST => FAR,
        _ => return 0,
    };
    match vertical {
        true => scroll_by(window, distance, 0),
        false => scroll_by(window, 0, distance),
    }
}

// Keyboard and mouse.

fn is_down(key: u64) -> bool {
    GetKeyState(key as i32) < 0
}

/// Takes the caret to a position, with Shift without moving the other end.
fn go_to(window: u64, at: usize, extend: bool) {
    with_edit(window, |edit| {
        edit.caret = at.min(edit.text.len());
        if !extend {
            edit.anchor = edit.caret;
        }
    });
    follow(window);
}

fn press_key(window: u64, key: u64) {
    let (extend, control) = (is_down(key::SHIFT), is_down(key::CONTROL));
    let read_only = is_read_only(window);
    match key {
        key::DELETE if extend && !control => return command(window, CUT),
        key::DELETE if !read_only => {
            return erase(window, Kind::Delete, |edit| match control {
                // Up to the end of the line.
                true => edit.line_end(edit.line_of(edit.caret)).max(edit.caret),
                false => edit.after(edit.caret),
            });
        }
        key::INSERT if control => return command(window, COPY),
        key::INSERT if extend => return command(window, PASTE),
        key::PAGE_UP | key::PAGE_DOWN => {
            let page = with_edit(window, |edit| {
                edit.is_multiline().then_some(edit.rows() as i32)
            });
            let Some(Some(page)) = page else {
                return;
            };
            let page = if key == key::PAGE_UP { -page } else { page };
            let moved = scroll_by(window, page, 0);
            // The caret goes with the text, and if it can no longer scroll, to the beginning or the
            // end.
            let lines = if moved == 0 { page } else { moved };
            if let Some(at) = with_edit(window, |edit| edit.move_lines(lines)) {
                go_to(window, at, extend);
            }
            return;
        }
        _ => {}
    }
    let next = with_edit(window, |edit| {
        let at = edit.caret;
        let line = edit.line_of(at);
        let multiline = edit.is_multiline();
        Some(match key {
            key::LEFT if control => edit.word_before(at),
            key::RIGHT if control => edit.word_after(at),
            key::LEFT => edit.before(at),
            key::RIGHT => edit.after(at),
            key::UP if multiline => edit.move_lines(-1),
            key::DOWN if multiline => edit.move_lines(1),
            key::UP => edit.before(at),
            key::DOWN => edit.after(at),
            key::HOME if control => 0,
            key::END if control => edit.text.len(),
            key::HOME => edit.lines[line],
            key::END => {
                // In a wrapped line, before the last one: what follows belongs to another.
                let end = edit.line_end(line);
                match edit.lines.get(line + 1) {
                    Some(&next) if next == end => edit.before(end).max(at),
                    _ => end,
                }
            }
            _ => return None,
        })
    });
    if let Some(Some(at)) = next {
        go_to(window, at, extend);
    }
}

fn type_unit(window: u64, unit: u16) {
    const BACKSPACE: u16 = 0x08;
    const WORD_BACKSPACE: u16 = 0x7F;
    // What Ctrl types with a letter.
    let control = |letter: u8| (letter & 0x1F) as u16;
    match unit {
        _ if unit == control(b'A') => {
            select(window, 0, usize::MAX);
            update(window);
            return;
        }
        _ if unit == control(b'C') => return command(window, COPY),
        _ if unit == control(b'X') => return command(window, CUT),
        _ if unit == control(b'V') => return command(window, PASTE),
        _ if unit == control(b'Z') => return command(window, UNDO),
        _ => {}
    }
    let style = with_edit(window, |edit| edit.style).unwrap_or(0);
    if style & es::READ_ONLY != 0 {
        return;
    }
    let multiline = style & es::MULTILINE != 0;
    match unit {
        BACKSPACE => erase(window, Kind::Backspace, |edit| edit.before(edit.caret)),
        WORD_BACKSPACE => erase(window, Kind::Backspace, |edit| edit.word_before(edit.caret)),
        CARRIAGE | FEED if multiline => {
            insert(window, &[CARRIAGE, FEED], Some(Kind::Typing));
        }
        TAB if multiline => insert(window, &[TAB], Some(Kind::Typing)),
        0..0x20 => {}
        _ if style & es::NUMBER != 0 && !(0x30..=0x39).contains(&unit) => {}
        _ => insert(window, &[unit], Some(Kind::Typing)),
    }
}

/// Follows the mouse with the button pressed, and scrolls the text if it goes outside.
fn drag_to(window: u64, x: i32, y: i32) {
    let Some((at, outside)) = with_edit(window, |edit| {
        let area = edit.area;
        let outside = x < area.left || x >= area.right || y < area.top || y >= area.bottom;
        (edit.at_point(x, y), outside)
    }) else {
        return;
    };
    const EVERY: u32 = 50;
    match outside {
        true => {
            SetTimer(window, DRAG_TIMER, EVERY, 0);
        }
        false => {
            KillTimer(window, DRAG_TIMER);
        }
    }
    if with_edit(window, |edit| edit.caret) != Some(at) {
        go_to(window, at, true);
    }
}

// Dibujo.

fn draw(window: u64, context: u64, whole: &Rect) {
    const COLOR_EDIT: u32 = 0x0133;
    let enabled = is_enabled(window);
    let message = match enabled && !is_read_only(window) {
        true => COLOR_EDIT,
        false => wm::CONTROL_COLOR_STATIC,
    };
    let brush = back_brush(window, context, message);
    unsafe { graphics::FillRect(context, whole, brush) };
    let focused = state().focus == window;
    if !enabled {
        unsafe { SetTextColor(context, graphics::GetSysColor(graphics::GRAY_TEXT)) };
    }
    with_edit(window, |edit| {
        let area = edit.area;
        unsafe {
            IntersectClipRect(
                context,
                area.left - 1,
                area.top,
                area.right + 1,
                area.bottom,
            );
        }
        let write = |x: i32, y: i32, units: &[u16]| unsafe {
            TextOutW(context, x, y, units.as_ptr(), units.len() as i32);
        };
        if edit.text.is_empty() {
            if !edit.cue.is_empty() && (!focused || edit.cue_with_focus) {
                unsafe { SetTextColor(context, graphics::GetSysColor(graphics::GRAY_TEXT)) };
                write(area.left, area.top, &edit.cue);
            }
            return;
        }
        // In a `ComboBox` it is only shown with the keyboard, even if it has that style.
        let shown = focused || edit.combo == 0 && edit.has(es::KEEP_SELECTION);
        let (first, last) = if shown { edit.selection() } else { (0, 0) };
        let bottom = (edit.top + edit.rows() + 1).min(edit.lines.len());
        for line in edit.top..bottom {
            let (start, end) = (edit.lines[line], edit.line_end(line));
            let left = area.left + edit.indent(line) - edit.x;
            let y = area.top + (line - edit.top) as i32 * edit.height;
            // The selected line break is shown as one more piece.
            let next = edit.lines.get(line + 1).copied().unwrap_or(end);
            let (from, to) = (first.clamp(start, end), last.clamp(start, end));
            let is_break_chosen = next > end && first <= end && last >= next;
            for (from, to, chosen) in [(start, from, false), (from, to, true), (to, end, false)] {
                let mut x = left + edit.width(start, from);
                let mut right = left + edit.width(start, to);
                if chosen && is_break_chosen {
                    right += edit.average / 2 + 1;
                }
                if right <= area.left || x > area.right || right == x {
                    continue;
                }
                let color = unsafe { SetTextColor(context, theme::accent_text()) };
                if chosen {
                    let height = edit.height;
                    let back = match enabled {
                        true => theme::accent(),
                        false => theme::field_border_disabled(),
                    };
                    graphics::fill(context, &Rect::new(x, y, right, y + height), back);
                } else {
                    unsafe { SetTextColor(context, color) };
                }
                let mut run = from;
                for at in from..to {
                    // Tabs are not drawn: their width is skipped.
                    if edit.text[at] == TAB && edit.password == 0 {
                        write(x, y, &edit.text[run..at]);
                        x = left + edit.width(start, at + 1);
                        run = at + 1;
                    }
                }
                match edit.password {
                    0 => write(x, y, &edit.text[run..to]),
                    mark => {
                        let units = edit.text[run..to].iter().filter(|&&unit| !is_low(unit));
                        let marks = alloc::vec![mark; units.count()];
                        write(x, y, &marks);
                    }
                }
                unsafe { SetTextColor(context, color) };
            }
        }
    });
    let landing = with_edit(window, |edit| {
        let (x, y) = edit.place(edit.landing?);
        Some(Rect::new(x, y, x + 1, y + edit.height))
    });
    if let Some(Some(place)) = landing {
        let color = graphics::GetSysColor(graphics::WINDOW_TEXT);
        graphics::fill(context, &place, color);
    }
}

// Mensajes.

fn create(window: u64, lparam: u64) {
    const DOT: u16 = 0x25CF; // "●"
    // SAFETY: it is the `CREATESTRUCT` of `WM_NCCREATE`.
    let create = unsafe { &*(lparam as *const CreateStruct) };
    let mut style = create.style;
    if style & es::MULTILINE != 0 {
        style &= !es::PASSWORD;
    }
    // With a scroll bar, it scrolls.
    if style & ws::VERTICAL_SCROLL != 0 {
        style |= es::AUTO_VERTICAL;
    }
    let edit = Edit {
        style,
        combo: combo::owner(create.parameter),
        text: Vec::new(),
        lines: alloc::vec![0],
        widest: 0,
        anchor: 0,
        caret: 0,
        top: 0,
        x: 0,
        area: Rect::default(),
        given_area: false,
        margins: (0, 0),
        limit: LIMIT,
        modified: false,
        undo: None,
        password: if style & es::PASSWORD != 0 { DOT } else { 0 },
        soft_breaks: false,
        cue: Vec::new(),
        cue_with_focus: false,
        height: 1,
        average: 1,
        widths: BTreeMap::new(),
        tabs: Vec::new(),
        redraw: true,
        pressed: None,
        taken: None,
        landing: None,
        block: 0,
    };
    EDITS.lock().insert(window, edit);
    with(window, |window| window.flat = true);
}

fn set_text(window: u64, text: &[u16]) {
    let multiline = with_edit(window, |edit| {
        edit.text = cased(edit.style, text);
        (edit.anchor, edit.caret, edit.top, edit.x) = (0, 0, 0, 0);
        (edit.undo, edit.modified) = (None, false);
        edit.arrange(window);
        edit.is_multiline()
    });
    update(window);
    if multiline == Some(false) {
        tell(window, en::UPDATED);
        tell(window, en::CHANGED);
    }
}

/// Replaces the text with that of a block, which becomes the box's. The previous one is freed by
/// the program. It does not notify anyone or check the limit.
fn set_block(window: u64, block: u64) -> bool {
    let is_changed = with_edit(window, |edit| {
        if !edit.is_multiline() || block == 0 {
            return false;
        }
        // SAFETY: the sender of the message is responsible for the block, and nothing is read
        // outside it.
        let text = unsafe {
            core::slice::from_raw_parts(block as *const u16, LocalSize(block) / size_of::<u16>())
        };
        let end = text.iter().position(|&unit| unit == 0);
        edit.text = text[..end.unwrap_or(text.len())].to_vec();
        edit.block = block;
        (edit.anchor, edit.caret, edit.top, edit.x) = (0, 0, 0, 0);
        (edit.undo, edit.modified) = (None, false);
        edit.arrange(window);
        true
    });
    if is_changed == Some(true) {
        update(window);
    }
    is_changed == Some(true)
}

fn edit_message(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const ERROR: i32 = -1;
    let at = wparam as i32;
    let read = |action: &dyn Fn(&Edit) -> i32| {
        let answer = with_edit(window, |edit| action(edit));
        answer.unwrap_or(0) as i64 as u64
    };
    match message {
        em::GET_SELECTION => {
            let Some((start, end)) = with_edit(window, |edit| edit.selection()) else {
                return 0;
            };
            for (target, value) in [(wparam, start), (lparam, end)] {
                let target = target as *mut u32;
                if !target.is_null() {
                    // SAFETY: the sender of the message is responsible for both places.
                    unsafe { *target = value as u32 };
                }
            }
            match start.max(end) {
                0..=0xFFFF => (start | end << 16) as u32 as u64,
                _ => ERROR as i64 as u64,
            }
        }
        em::SET_SELECTION => {
            let (first, last) = (at, lparam as i32);
            with_edit(window, |edit| {
                let length = edit.text.len();
                let place = |at: i32| usize::try_from(at).map_or(length, |at| at.min(length));
                (edit.anchor, edit.caret) = match first {
                    ..0 => {
                        let end = edit.selection().1;
                        (end, end)
                    }
                    _ => {
                        let (first, last) = (place(first), place(last));
                        (first.min(last), first.max(last))
                    }
                };
            });
            update(window);
            1
        }
        em::GET_AREA => {
            let area = with_edit(window, |edit| edit.area).unwrap_or_default();
            // SAFETY: the sender of the message is responsible for the rectangle.
            unsafe { *(lparam as *mut Rect) = area };
            1
        }
        em::SET_AREA | em::SET_AREA_QUIETLY => {
            // SAFETY: as above.
            let given = unsafe { (lparam as *const Rect).as_ref() }.copied();
            let gap = info(window).is_some_and(|info| info.frame.width() > info.client.width());
            let gap = gap as i32;
            with_edit(window, |edit| {
                if !edit.is_multiline() {
                    return;
                }
                edit.given_area = given.is_some();
                if let Some(given) = given {
                    let (left, top) = (given.left + gap, given.top + gap);
                    let right = (given.right - gap).max(left + 1);
                    edit.area = Rect::new(left, top, right, given.bottom - gap);
                    let rows = edit.rows() as i32;
                    edit.area.bottom = top + rows * edit.height;
                }
            });
            place_text(window);
            0
        }
        em::SCROLL => {
            if with_edit(window, |edit| edit.is_multiline()) != Some(true) || wparam > 3 {
                return 0;
            }
            let moved = scroll_order(window, wparam, true);
            0x1_0000 | (moved as u16) as u64
        }
        em::SCROLL_LINES => {
            let average = with_edit(window, |edit| (edit.is_multiline(), edit.average));
            let Some((true, average)) = average else {
                return 0;
            };
            scroll_by(window, lparam as i32, at.saturating_mul(average));
            1
        }
        em::SHOW_CARET => {
            follow(window);
            read(&|edit| edit.is_multiline() as i32)
        }
        em::IS_MODIFIED => read(&|edit| edit.modified as i32),
        em::SET_MODIFIED => {
            with_edit(window, |edit| edit.modified = wparam != 0);
            1
        }
        em::LINE_COUNT => read(&|edit| edit.lines.len() as i32),
        em::LINE_START => read(&|edit| match at {
            _ if !edit.is_multiline() => 0,
            -1 => edit.lines[edit.line_of(edit.caret)] as i32,
            _ => match edit.lines.get(at as usize) {
                Some(&start) => start as i32,
                None => ERROR,
            },
        }),
        em::SET_BLOCK => set_block(window, wparam) as u64,
        em::GET_BLOCK => {
            let block = with_edit(window, |edit| match edit.is_multiline() {
                true => edit.fill_block(),
                false => 0,
            });
            block.unwrap_or(0)
        }
        em::LINE_LENGTH => read(&|edit| {
            let length = |line: usize| edit.line_end(line) - edit.lines[line];
            match at {
                _ if !edit.is_multiline() => edit.text.len() as i32,
                // What is not selected of the lines of the selection.
                ..0 => {
                    let (start, end) = edit.selection();
                    let (first, last) = (edit.line_of(start), edit.line_of(end));
                    let after = edit.line_end(last).saturating_sub(end);
                    (start - edit.lines[first] + after) as i32
                }
                _ => length(edit.line_of(at as usize)) as i32,
            }
        }),
        em::REPLACE => {
            // SAFETY: the sender of the message is responsible for the text.
            let new = unsafe { units(lparam as *const u16) }.to_vec();
            let kind = (wparam != 0).then_some(Kind::Other);
            let in_two = with_edit(window, |edit| {
                edit.is_multiline() && edit.anchor != edit.caret && !new.is_empty()
            });
            if in_two == Some(true) {
                // With several lines, Windows first notifies about what was deleted.
                let before = with_edit(window, |edit| {
                    edit.replace(window, &[], kind);
                    edit.undo.take()
                });
                changed(window);
                insert(window, &new, kind);
                with_edit(window, |edit| {
                    if let (Some(Some(before)), Some(last)) = (before, &mut edit.undo) {
                        last.removed = before.removed;
                    }
                });
            } else {
                insert(window, &new, kind);
            }
            1
        }
        em::GET_LINE => {
            let line = with_edit(window, |edit| {
                let line = if edit.is_multiline() { at as usize } else { 0 };
                let start = *edit.lines.get(line)?;
                Some(edit.text[start..edit.line_end(line)].to_vec())
            });
            let Some(Some(line)) = line else {
                return 0;
            };
            let target = lparam as *mut u16;
            // SAFETY: the first unit says how many fit.
            unsafe {
                let count = line.len().min(target.read_unaligned() as usize);
                target.copy_from_nonoverlapping(line.as_ptr(), count);
                count as u64
            }
        }
        em::SET_LIMIT => {
            with_edit(window, |edit| {
                edit.limit = match wparam as u32 as usize {
                    0 => NO_LIMIT,
                    limit => limit.min(NO_LIMIT),
                };
            });
            1
        }
        em::GET_LIMIT => read(&|edit| edit.limit as i32),
        em::CAN_UNDO => read(&|edit| edit.undo.is_some() as i32),
        em::UNDO => {
            undo(window);
            1
        }
        em::FORGET_UNDO => {
            with_edit(window, |edit| edit.undo = None);
            1
        }
        em::SOFT_BREAKS => with_edit(window, |edit| {
            edit.soft_breaks = wparam != 0 && edit.is_multiline();
            edit.soft_breaks as u64
        })
        .unwrap_or(0),
        em::LINE_OF => read(&|edit| match at {
            ..0 => edit.line_of(edit.caret) as i32,
            _ => edit.line_of((at as usize).min(edit.text.len())) as i32,
        }),
        em::SET_TABS => {
            let count = wparam as usize;
            let stops: Vec<i32> = match lparam as *const i32 {
                stops if stops.is_null() || count == 0 => Vec::new(),
                // SAFETY: the sender of the message says how many there are.
                stops => unsafe { core::slice::from_raw_parts(stops, count) }.to_vec(),
            };
            let done = with_edit(window, |edit| {
                // In dialog units: four are the width of a character.
                edit.tabs = stops.iter().map(|stop| stop * edit.average / 4).collect();
                edit.arrange(window);
                edit.is_multiline() as u64
            });
            done.unwrap_or(0)
        }
        em::SET_PASSWORD => {
            with_edit(window, |edit| {
                if !edit.is_multiline() {
                    edit.password = wparam as u16;
                    edit.arrange(window);
                }
            });
            update(window);
            1
        }
        em::GET_PASSWORD => read(&|edit| edit.password as i32),
        em::FIRST_LINE => read(&|edit| match edit.is_multiline() {
            true => edit.top as i32,
            // With a single line, the first visible character.
            false => edit.nearest(0, edit.x) as i32,
        }),
        em::SET_READ_ONLY => {
            let set = |style: u32| match wparam {
                0 => style & !es::READ_ONLY,
                _ => style | es::READ_ONLY,
            };
            with_edit(window, |edit| edit.style = set(edit.style));
            if let Some(info) = info(window) {
                crate::window::set_styles(window, set(info.style), info.ex_style);
            }
            update(window);
            1
        }
        em::SET_MARGINS => {
            const LEFT: u64 = 1;
            const RIGHT: u64 = 2;
            const FROM_FONT: i32 = 0xFFFF;
            with_edit(window, |edit| {
                let usual = edit.height / 5;
                let side = |given: u64| match given as i32 & 0xFFFF {
                    FROM_FONT => usual,
                    given => given,
                };
                if wparam & LEFT != 0 {
                    edit.margins.0 = side(lparam);
                }
                if wparam & RIGHT != 0 {
                    edit.margins.1 = side(lparam >> 16);
                }
            });
            place_text(window);
            0
        }
        em::GET_MARGINS => read(&|edit| edit.margins.0 | edit.margins.1 << 16),
        em::PLACE_OF => read(&|edit| {
            if at < 0 || at as usize >= edit.text.len() {
                return ERROR;
            }
            let (x, y) = edit.place(at as usize);
            x & 0xFFFF | y << 16
        }),
        em::FROM_POINT => read(&|edit| {
            let (x, y) = (low(lparam), high(lparam));
            if x < 0 || y < 0 || x >= edit.area.right + edit.margins.1 || y > edit.area.bottom {
                return ERROR;
            }
            let at = edit.at_point(x, y);
            at as i32 & 0xFFFF | (edit.line_of(at) as i32) << 16
        }),
        em::THUMB => read(&|edit| edit.top as i32),
        _ => 0,
    }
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
    let Some((combo, multiline, style)) =
        with_edit(window, |edit| (edit.combo, edit.is_multiline(), edit.style))
    else {
        return common(window, message, wparam, lparam);
    };
    match message {
        em::GET_SELECTION..=em::FROM_POINT => edit_message(window, message, wparam, lparam),
        em::SET_CUE => {
            // SAFETY: the sender of the message is responsible for the text.
            let cue = unsafe { units(lparam as *const u16) }.to_vec();
            with_edit(window, |edit| {
                (edit.cue, edit.cue_with_focus) = (cue, wparam != 0)
            });
            update(window);
            1
        }
        em::GET_CUE => {
            let cue = with_edit(window, |edit| edit.cue.clone()).unwrap_or_default();
            // SAFETY: the sender of the message says how much fits.
            unsafe { crate::text::give(&cue, wparam as *mut u16, lparam as i32) };
            1
        }
        wm::CREATE => {
            set_font(window);
            // SAFETY: it is the `CREATESTRUCT`, with the title as text.
            let text = unsafe { units((*(lparam as *const CreateStruct)).name as *const u16) };
            match text {
                [] => update(window),
                text => set_text(window, text),
            }
            0
        }
        wm::NC_DESTROY => {
            let edit = EDITS.lock().remove(&window);
            // SAFETY: the block belongs to the box, which no longer exists.
            unsafe { LocalFree(edit.map_or(0, |edit| edit.block)) };
            common(window, message, wparam, lparam)
        }
        wm::PAINT | wm::PRINT_CLIENT => {
            paint(window, wparam, |context, area| draw(window, context, area));
            0
        }
        wm::SIZE => {
            place_text(window);
            0
        }
        wm::SET_FONT => {
            common(window, message, wparam, 0);
            set_font(window);
            if state().focus == window {
                make_caret(window);
            }
            0
        }
        SET_REDRAW => {
            with_edit(window, |edit| edit.redraw = wparam != 0);
            update(window);
            0
        }
        wm::SET_TEXT => {
            // SAFETY: the sender of the message is responsible for the text.
            let text = unsafe { units(lparam as *const u16) }.to_vec();
            set_text(window, &text);
            1
        }
        wm::GET_TEXT => {
            let text = with_edit(window, |edit| edit.given_text()).unwrap_or_default();
            // SAFETY: the sender of the message says how much fits.
            unsafe { crate::text::give(&text, lparam as *mut u16, wparam as i32) as u64 }
        }
        wm::GET_TEXT_LENGTH => {
            with_edit(window, |edit| edit.given_text().len()).unwrap_or(0) as u64
        }
        CUT | COPY | PASTE | CLEAR => {
            command(window, message);
            0
        }
        UNDO => {
            command(window, message);
            1
        }
        wm::GET_DIALOG_CODE => {
            const CONTROL: u64 = 0x89; // arrows, characters and selection
            const ALL_KEYS: u64 = 0x4;
            let closes = combo != 0
                && [key::RETURN, key::ESCAPE].contains(&wparam)
                && combo::is_dropped(combo);
            // With several lines, Enter is only its own if there is no default button.
            let leaves = lparam != 0
                && match wparam {
                    key::RETURN => style & es::WANT_RETURN == 0 && !is_down(key::CONTROL),
                    key::TAB => true,
                    key::ESCAPE => true,
                    _ => false,
                };
            match closes || multiline && !leaves {
                true => CONTROL | ALL_KEYS,
                false => CONTROL,
            }
        }
        wm::SET_FOCUS => {
            make_caret(window);
            frame::refresh(window);
            invalidate(window, None, true);
            tell(window, en::FOCUS);
            0
        }
        wm::KILL_FOCUS => {
            DestroyCaret();
            if state().capture == window {
                ReleaseCapture();
            }
            frame::refresh(window);
            invalidate(window, None, true);
            tell(window, en::NO_FOCUS);
            0
        }
        wm::ENABLE => {
            frame::refresh(window);
            invalidate(window, None, true);
            0
        }
        wm::STYLE_CHANGED => {
            // What can be changed after creating it.
            const CHANGING: u32 = es::UPPER | es::LOWER | es::NUMBER | es::WANT_RETURN;
            if let Some(info) = info(window) {
                with_edit(window, |edit| {
                    edit.style = edit.style & !CHANGING | info.style & CHANGING;
                });
            }
            0
        }
        wm::VERTICAL_SCROLL | wm::HORIZONTAL_SCROLL => {
            scroll_order(window, wparam, message == wm::VERTICAL_SCROLL);
            0
        }
        wm::WHEEL => {
            const ZOOM: u64 = 0x8;
            if combo != 0 {
                return send(combo, message, wparam, lparam);
            }
            if wparam & ZOOM != 0 || !multiline {
                return common(window, message, wparam, lparam);
            }
            scroll_by(window, -crate::controls::wheel_lines(wparam), 0);
            0
        }
        wm::LEFT_DOWN => {
            let place = (low(lparam), high(lparam));
            let focused = state().focus == window;
            let is_chosen = with_edit(window, |edit| {
                // Only if it is seen.
                let shown = focused || edit.combo == 0 && edit.has(es::KEEP_SELECTION);
                shown && edit.is_chosen_at(place.0, place.1)
            });
            SetFocus(window);
            SetCapture(window);
            if is_chosen == Some(true) && !is_down(key::SHIFT) {
                with_edit(window, |edit| edit.pressed = Some(place));
                return 1;
            }
            let at = with_edit(window, |edit| edit.at_point(low(lparam), high(lparam)));
            go_to(window, at.unwrap_or(0), is_down(key::SHIFT));
            1
        }
        wm::LEFT_DOUBLE => {
            // Selects the word, with the spaces that follow it.
            SetFocus(window);
            SetCapture(window);
            with_edit(window, |edit| {
                let at = edit.at_point(low(lparam), high(lparam));
                edit.anchor = match at {
                    0 => 0,
                    _ if is_space(edit.text[at - 1]) => at,
                    _ => edit.word_before(at),
                };
                edit.caret = edit.word_after(edit.anchor);
            });
            follow(window);
            1
        }
        wm::MOUSE_MOVE => {
            /// What the mouse can move without it being a drag.
            const STILL: i32 = 4;
            if let Some(Some((x, y))) = with_edit(window, |edit| edit.pressed) {
                let is_far = |from: i32, to: i32| (from - to).abs() >= STILL;
                if is_far(x, low(lparam)) || is_far(y, high(lparam)) {
                    with_edit(window, |edit| edit.pressed = None);
                    ReleaseCapture();
                    drops::drag_out(window);
                }
                return 1;
            }
            if state().capture == window {
                drag_to(window, low(lparam), high(lparam));
            }
            1
        }
        wm::TIMER if wparam == DRAG_TIMER => {
            let state = state();
            let origin = info(window).map_or((0, 0), |info| (info.client.left, info.client.top));
            drag_to(window, state.x - origin.0, state.y - origin.1);
            0
        }
        wm::LEFT_UP => {
            if let Some(Some((x, y))) = with_edit(window, |edit| edit.pressed.take()) {
                let at = with_edit(window, |edit| edit.at_point(x, y));
                go_to(window, at.unwrap_or(0), false);
            }
            if state().capture == window {
                ReleaseCapture();
            }
            1
        }
        wm::CAPTURE_CHANGED => {
            KillTimer(window, DRAG_TIMER);
            with_edit(window, |edit| edit.pressed = None);
            0
        }
        wm::CONTEXT_MENU => {
            SetFocus(window);
            show_menu(window, lparam);
            0
        }
        wm::KEY_DOWN => {
            if combo == 0 || !combo::edit_key(combo, wparam, false) {
                press_key(window, wparam);
            }
            1
        }
        wm::SYSTEM_KEY_DOWN if combo != 0 && combo::edit_key(combo, wparam, true) => 0,
        wm::CHAR => {
            type_unit(window, wparam as u16);
            1
        }
        _ => common(window, message, wparam, lparam),
    }
}

fn make_caret(window: u64) {
    let height = with_edit(window, |edit| edit.height).unwrap_or(1);
    CreateCaret(window, 0, 1, height);
    place_caret(window);
    ShowCaret(window);
}
