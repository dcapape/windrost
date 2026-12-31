//! The control: what it stores, and what changes what it stores.
//!
//! Changes do not notify anyone: they record in `todo` what is left to do, and `settle` does it at
//! the end of each message, when nobody has the state borrowed any more. That way the program can
//! call the control again from a notification.

use crate::base::*;
use crate::document::*;
use crate::draw::theme;
use crate::format::*;
use crate::host::{
    self, client, command, host, is_enabled, notify_with, redraw_part, system_color,
};
use crate::layout::*;
use crate::links;
use crate::model::{Model, Moved};
use crate::native::*;
use crate::ole;
use crate::print::Printing;
use crate::system::*;
use alloc::rc::Rc;
use alloc::vec::Vec;

/// Estilos.
pub mod es {
    pub const CENTER: u32 = 0x1;
    pub const RIGHT: u32 = 0x2;
    pub const MULTILINE: u32 = 0x4;
    pub const PASSWORD: u32 = 0x20;
    pub const AUTO_HORIZONTAL: u32 = 0x80;
    pub const KEEP_SELECTION: u32 = 0x100;
    pub const READ_ONLY: u32 = 0x800;
    pub const WANT_RETURN: u32 = 0x1000;
    pub const KEEP_BARS: u32 = 0x2000;
    pub const SELECTION_BAR: u32 = 0x100_0000;
}

/// Notifications the program asks for with `EM_SETEVENTMASK`.
pub mod event {
    pub const CHANGE: u32 = 0x1;
    pub const UPDATE: u32 = 0x2;
    pub const SCROLL: u32 = 0x4;
    pub const KEYS: u32 = 0x1_0000;
    pub const MOUSE: u32 = 0x2_0000;
    pub const RESIZE: u32 = 0x4_0000;
    pub const SELECTION: u32 = 0x8_0000;
    pub const PROTECTED: u32 = 0x20_0000;
    pub const LINK: u32 = 0x400_0000;
}

/// Notifications through `WM_COMMAND` and through `WM_NOTIFY`.
pub mod en {
    pub const SET_FOCUS: u32 = 0x100;
    pub const KILL_FOCUS: u32 = 0x200;
    pub const CHANGE: u32 = 0x300;
    pub const UPDATE: u32 = 0x400;
    pub const MAX_TEXT: u32 = 0x501;
    pub const HORIZONTAL_SCROLL: u32 = 0x601;
    pub const VERTICAL_SCROLL: u32 = 0x602;
    pub const FILTER: i32 = 0x700;
    pub const RESIZE: i32 = 0x701;
    pub const SELECTION: i32 = 0x702;
    pub const PROTECTED: i32 = 0x704;
    pub const LINK: i32 = 0x70B;
}

/// The width of the strip on the left from which lines are selected.
pub const BAR: i32 = 10;

/// What is left to do at the end of a message.
#[derive(Clone, Copy, Default)]
pub struct Todo {
    pub selection: bool,
    pub text: bool,
    /// The scroll bars or the position of the caret have changed.
    pub view: bool,
    /// The caret has to be shown if the selection is visible, or in any case.
    pub show: bool,
    pub must_show: bool,
    pub size: bool,
    pub is_full: bool,
}

pub struct Rich {
    pub window: u64,
    pub document: Document,
    pub faces: Faces,
    /// The default format.
    pub normal: Letter,
    pub normal_paragraph: Rc<Paragraph>,
    pub fonts: Fonts,
    pub layout: Layout,
    /// The width it was laid out with.
    room: Room,
    /// Where the selection started, and where the caret is.
    pub anchor: usize,
    pub caret: usize,
    /// The caret goes at the end of a wrapped line, and not at the start of the next one.
    pub at_end: bool,
    /// At what distance from the edge the caret moves up and down.
    pub goal: Option<i32>,
    /// The format of what is typed, if it has been changed with nothing selected.
    pub typing: Option<Letter>,
    pub history: History,
    pub scroll: Point,
    pub events: u32,
    /// `None` is that of the system.
    pub back: Option<u32>,
    pub limit: usize,
    pub options: u32,
    pub is_multiline: bool,
    pub wraps: bool,
    pub finds_links: bool,
    pub is_plain: bool,
    pub is_modified: bool,
    pub overwrites: bool,
    pub hides_selection: bool,
    pub is_quiet: bool,
    pub has_focus: bool,
    pub password: u16,
    /// How far the text is from each edge.
    pub insets: Rect,
    /// The width of the strip on the left, if it has one.
    pub bar_width: i32,
    /// The scroll bars it can have.
    pub bars: (bool, bool),
    pub font: u64,
    pub edit_style: u32,
    pub languages: u32,
    pub typography: u32,
    pub printing: Option<Printing>,
    pub ole: u64,
    /// The object of `ole.rs` that is part of a windowless control, and its owner.
    face: u64,
    pub owner: u64,
    /// Does not notify of changes.
    pub is_silent: bool,
    /// Those of `bUnderlineColor`, from 1.
    pub effect_colors: [u32; 16],
    /// What it shares with the `ITextDocument` objects.
    pub model: Rc<Model>,
    pub drag: crate::input::Drag,
    pub todo: Todo,
    last_height: i32,
}

impl Drop for Rich {
    fn drop(&mut self) {
        self.model.close();
        if self.drag.is_registered {
            crate::drag::revoke(self.window);
        }
        // SAFETY: the reference is ours.
        unsafe {
            crate::object::release(self.ole);
            if self.face != 0 {
                ole::Held::release(self.face);
            }
        }
    }
}

/// Dots per inch of the screen.
pub fn screen_dpi() -> i32 {
    const VERTICAL_DPI: i32 = 90;
    // SAFETY: the context is given back here.
    unsafe {
        let context = GetDC(0);
        let dpi = GetDeviceCaps(context, VERTICAL_DPI);
        ReleaseDC(0, context);
        if dpi > 0 { dpi } else { 96 }
    }
}

/// With paragraph breaks of a single character. If it is single-line, it ends at the first one.
pub fn clean(text: &[u16], is_multiline: bool) -> Vec<u16> {
    let mut clean = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let (unit, count) = match text[at..] {
            // A line break that does not belong to the text.
            [END, END, FEED, ..] => {
                at += 3;
                continue;
            }
            [END, FEED, ..] => (END, 2),
            [END | FEED, ..] => (END, 1),
            [0, ..] => (0x20, 1),
            _ => (text[at], 1),
        };
        if unit == END && !is_multiline {
            break;
        }
        clean.push(unit);
        at += count;
    }
    clean
}

impl Rich {
    pub fn create(window: u64, creation: &Creation) -> Self {
        const CLIENT_EDGE: u32 = 0x200;
        const NORMAL_SIZE: i32 = 195;
        const BULLET: u16 = 0x25CF;
        const KNOWN: u32 = 0xC0
            | es::KEEP_SELECTION
            | es::READ_ONLY
            | es::WANT_RETURN
            | es::SELECTION_BAR
            | 0x8000;
        let style = creation.style;
        let mut faces = Faces::new();
        let mut normal = Letter::new(faces.number(&face("Segoe UI")), NORMAL_SIZE);
        // SAFETY: it only reads a number.
        normal.language = unsafe { GetUserDefaultLangID() } as u32;
        let is_multiline = style & es::MULTILINE != 0;
        let has_edge = style & ws::BORDER != 0 || creation.ex_style & CLIENT_EDGE != 0;
        let sideways = es::AUTO_HORIZONTAL | ws::HORIZONTAL_SCROLL;
        let normal_paragraph = Rc::new(Paragraph {
            alignment: match style & (es::CENTER | es::RIGHT) {
                es::CENTER => align::CENTER,
                es::RIGHT => align::RIGHT,
                _ => align::LEFT,
            },
            ..Paragraph::default()
        });
        let document = Document::new(normal, normal_paragraph.clone());
        let mut rich = Self {
            window,
            document,
            faces,
            normal,
            normal_paragraph,
            fonts: Fonts::new(0, screen_dpi()),
            layout: Layout::new(),
            room: Room {
                width: 0,
                wraps: false,
            },
            anchor: 0,
            caret: 0,
            at_end: false,
            goal: None,
            typing: None,
            history: History::new(),
            scroll: Point::default(),
            events: 0,
            back: None,
            limit: 32767,
            options: style & KNOWN,
            is_multiline,
            wraps: is_multiline && style & sideways == 0,
            finds_links: false,
            is_plain: false,
            is_modified: false,
            overwrites: false,
            hides_selection: false,
            is_quiet: false,
            has_focus: false,
            password: if style & es::PASSWORD != 0 { BULLET } else { 0 },
            insets: Rect::new(1, has_edge as i32, 1, 0),
            bars: (
                style & ws::HORIZONTAL_SCROLL != 0,
                style & ws::VERTICAL_SCROLL != 0 && is_multiline,
            ),
            font: 0,
            edit_style: 0,
            languages: 0x182,
            typography: 0,
            printing: None,
            ole: 0,
            face: 0,
            owner: 0,
            is_silent: false,
            effect_colors: crate::view::EFFECT_COLORS,
            bar_width: BAR,
            model: Model::new(window),
            drag: crate::input::Drag::new(style),
            todo: Todo {
                view: true,
                ..Todo::default()
            },
            last_height: 0,
        };
        rich.arrange();
        if !creation.title.is_null() && creation.title as u64 >> 16 != 0 {
            // SAFETY: it is the text with which the window is created.
            let title = unsafe { read_text(creation.title as u64, false) };
            rich.set_text(&title);
            rich.todo.text = false;
        }
        rich
    }

    // Medidas.

    /// Where the text goes inside the window.
    pub fn area(&self) -> Rect {
        let all = client(self.window);
        let insets = &self.insets;
        let (left, top) = (all.left + insets.left, all.top + insets.top);
        Rect::new(
            left,
            top,
            (all.right - insets.right).max(left),
            (all.bottom - insets.bottom).max(top),
        )
    }

    pub fn bar(&self) -> i32 {
        match self.options & es::SELECTION_BAR {
            0 => 0,
            _ => self.bar_width,
        }
    }

    /// Where in the window the corner of the text is.
    pub fn origin(&self) -> Point {
        let area = self.area();
        Point {
            x: area.left + self.bar() - self.scroll.x,
            y: area.top - self.scroll.y,
        }
    }

    fn wanted_room(&self) -> Room {
        Room {
            width: (self.area().width() - self.bar()).max(1),
            wraps: self.wraps,
        }
    }

    pub fn measuring<T>(&mut self, action: impl FnOnce(&mut Layout, &mut Measure) -> T) -> T {
        let mut measure = Measure {
            document: &self.document,
            faces: &self.faces,
            fonts: &mut self.fonts,
            password: self.password,
        };
        action(&mut self.layout, &mut measure)
    }

    /// Coloca todo otra vez.
    pub fn arrange(&mut self) {
        let room = self.wanted_room();
        self.room = room;
        self.measuring(|layout, measure| layout.arrange(measure, room));
        self.printing = None;
        self.laid_out();
        self.dirty(0, i32::MAX);
    }

    /// Lays everything out if the width has changed.
    pub fn fit(&mut self) -> bool {
        let is_new = self.wanted_room() != self.room;
        if is_new {
            self.arrange();
        }
        is_new
    }

    fn laid_out(&mut self) {
        self.todo.view = true;
        let height = self.layout.height();
        self.todo.size |= core::mem::replace(&mut self.last_height, height) != height;
        self.scroll_to(self.scroll.x, self.scroll.y);
    }

    /// Asks for a redraw between two heights of the text.
    pub fn dirty(&mut self, top: i32, bottom: i32) {
        if self.is_quiet {
            return;
        }
        let all = client(self.window);
        let y = self.origin().y;
        // From the very top, or to the end, even if it is scrolled.
        let area = Rect::new(
            all.left,
            match top {
                0 => all.top,
                _ => top.saturating_add(y).max(all.top),
            },
            all.right,
            match bottom {
                i32::MAX => all.bottom,
                _ => bottom.saturating_add(y).min(all.bottom),
            },
        );
        if area.top < area.bottom {
            redraw_part(self.window, &area);
        }
    }

    /// The same, with the lines between two positions.
    pub fn dirty_range(&mut self, from: usize, to: usize) {
        let (from, to) = (from.min(to), from.max(to));
        let first = &self.layout.lines[self.layout.line_of(from, true)];
        let last = &self.layout.lines[self.layout.line_of(to, false)];
        self.dirty(first.top, last.top + last.height);
    }

    // Selection.

    pub fn range(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.caret
    }

    /// Selects, and forgets whatever was being done.
    pub fn select(&mut self, anchor: usize, caret: usize) {
        self.select_at(anchor, caret, false);
    }

    pub fn select_at(&mut self, anchor: usize, caret: usize, at_end: bool) {
        let old = (self.anchor, self.caret);
        self.at_end = at_end;
        self.goal = None;
        self.todo.view = true;
        if old == (anchor, caret) {
            return;
        }
        self.history.close();
        self.typing = None;
        self.move_selection(anchor, caret);
    }

    fn move_selection(&mut self, anchor: usize, caret: usize) {
        let old = (self.anchor, self.caret);
        if old == (anchor, caret) {
            return;
        }
        (self.anchor, self.caret) = (anchor, caret);
        self.todo.selection = true;
        self.todo.view = true;
        let length = self.document.text().len();
        let old = (old.0.min(length), old.1.min(length));
        if old.0 != old.1 || anchor != caret {
            if old.0 == anchor {
                self.dirty_range(old.1, caret);
            } else {
                self.dirty_range(old.0, old.1);
                self.dirty_range(anchor, caret);
            }
        }
    }

    // Cambios.

    /// The format used to write where the caret is.
    pub fn typing_letter(&self) -> Letter {
        let (from, to) = self.range();
        self.typing.unwrap_or_else(|| self.letter_between(from, to))
    }

    /// The format with which what is written between two positions continues.
    pub fn letter_between(&self, from: usize, to: usize) -> Letter {
        let document = &self.document;
        let from = from.min(document.length());
        let next = document.letter(from);
        let mut letter = match from < to || document.starts_paragraph(from) {
            true => next,
            false => document.letter(from - 1),
        };
        let is_inside = letter.has(effect::FIXED_LINK) && next.has(effect::FIXED_LINK);
        if !is_inside || letter.has(effect::HIDDEN) {
            letter.set(effect::LINK | effect::FIXED_LINK, false);
        }
        if !next.has(effect::HIDDEN) {
            letter.set(effect::HIDDEN, false);
        }
        letter
    }

    /// A piece to put between two positions, with characters of a single format.
    pub fn plain_piece(&self, from: usize, to: usize, text: Vec<u16>, letter: Letter) -> Piece {
        let document = &self.document;
        let (first, last) = (document.paragraph_of(from), document.paragraph_of(to));
        // If a whole paragraph is removed, the format of the next one remains.
        let is_whole = text.is_empty() && from == document.paragraph_start(first);
        let kept = document.paragraph(if is_whole { last } else { first });
        let breaks = text.iter().filter(|&&unit| unit == END).count();
        Piece {
            letters: alloc::vec![(text.len(), letter)],
            paragraphs: alloc::vec![kept.clone(); breaks + 1],
            text,
        }
    }

    /// Makes some changes and records them so they can be undone. Each one builds on the previous
    /// ones.
    pub fn edit(&mut self, kind: Kind, changes: Vec<Change>, after: Selection, keep: bool) {
        let before = (self.anchor, self.caret);
        let mut undo = Vec::with_capacity(changes.len());
        for change in changes {
            undo.push(self.apply(change));
        }
        if keep {
            self.history.record(Step {
                changes: undo,
                kind,
                before,
                after,
            });
        } else {
            self.history.forget();
        }
        self.typing = None;
        self.at_end = false;
        self.goal = None;
        self.move_selection(after.0, after.1);
        self.changed();
    }

    fn changed(&mut self) {
        self.is_modified = true;
        self.model.changed();
        self.printing = None;
        self.todo.text = true;
        self.laid_out();
    }

    /// Makes a change and lays out again what is affected. Returns the opposite.
    fn apply(&mut self, change: Change) -> Change {
        let document = &self.document;
        let (first, old, new, moved) = match &change {
            Change::Text { at, length, piece } => {
                let first = document.paragraph_of(*at);
                let old = document.paragraph_of(at + length) - first + 1;
                let moved = piece.text.len() as isize - *length as isize;
                (first, old, piece.breaks() + 1, moved)
            }
            Change::Letters { at, letters } => {
                let length: usize = letters.iter().map(|run| run.0).sum();
                let first = document.paragraph_of(*at);
                let count = document.paragraph_of((at + length).max(1) - 1) - first + 1;
                (first, count, count, 0)
            }
            Change::Paragraphs { first, formats } => (*first, formats.len(), formats.len(), 0),
        };
        if let Some(moved) = change.moved() {
            self.model.moved(moved);
        }
        let undo = change.apply(&mut self.document);
        if self.finds_links {
            links::mark(&mut self.document, first, new);
        }
        // The numbers that come after depend on those before.
        let is_counted = |&index: &usize| self.document.paragraph(index).numbering > number::BULLET;
        let rest = first + new..self.document.paragraph_count();
        let more = rest.take_while(is_counted).count();
        let (counts, room) = ((old + more, new + more), self.room);
        let (top, bottom) =
            self.measuring(|layout, measure| layout.update(measure, room, first, counts, moved));
        self.dirty(top, bottom);
        undo
    }

    /// Replaces the selection with an unformatted text.
    pub fn replace(&mut self, kind: Kind, text: Vec<u16>, keep: bool) {
        let (from, to) = self.range();
        self.replace_range(kind, from, to, text, keep);
    }

    pub fn replace_range(
        &mut self,
        kind: Kind,
        from: usize,
        to: usize,
        text: Vec<u16>,
        keep: bool,
    ) {
        // The last paragraph end cannot be removed.
        let to = to.min(self.document.length());
        let from = from.min(to);
        if from == to && text.is_empty() {
            return;
        }
        let letter = self.typing_letter();
        let is_deleting = text.is_empty();
        let after = from + text.len();
        let piece = self.plain_piece(from, to, text, letter);
        let change = Change::Text {
            at: from,
            length: to - from,
            piece,
        };
        let is_chosen = !self.is_empty();
        self.edit(kind, alloc::vec![change], (after, after), keep);
        if is_deleting && is_chosen {
            // What is typed now continues like what was there.
            self.typing = Some(letter);
        }
        self.todo.show = true;
    }

    /// Replaces the selection with a piece with its formatting.
    pub fn replace_piece(&mut self, kind: Kind, piece: Piece, keep: bool) {
        let (from, to) = self.range();
        let to = to.min(self.document.length());
        let from = from.min(to);
        let mut piece = piece;
        // The tail stays in its paragraph.
        let last = self.document.paragraph(self.document.paragraph_of(to));
        *piece.paragraphs.last_mut().unwrap() = last.clone();
        let after = from + piece.text.len();
        let change = Change::Text {
            at: from,
            length: to - from,
            piece,
        };
        self.edit(kind, alloc::vec![change], (after, after), keep);
        self.todo.show = true;
    }

    /// Replaces everything with another text, with no way back.
    pub fn load(&mut self, document: Document) {
        let lengths = (self.document.length(), document.length());
        self.model.moved((0, lengths.0, lengths.1));
        self.model.changed();
        self.document = document;
        if self.finds_links {
            links::mark_all(&mut self.document);
        }
        self.history.forget();
        self.typing = None;
        self.at_end = false;
        self.goal = None;
        if (self.anchor, self.caret) != (0, 0) {
            (self.anchor, self.caret) = (0, 0);
            self.todo.selection = true;
        }
        self.scroll = Point::default();
        self.arrange();
        self.todo.text = true;
        self.is_modified = false;
    }

    pub fn set_text(&mut self, text: &[u16]) {
        let text = clean(text, self.is_multiline);
        let mut document = Document::new(self.normal, self.normal_paragraph.clone());
        if !text.is_empty() {
            let breaks = text.iter().filter(|&&unit| unit == END).count();
            let piece = Piece {
                letters: alloc::vec![(text.len(), self.normal)],
                paragraphs: alloc::vec![self.normal_paragraph.clone(); breaks + 1],
                text,
            };
            document.swap(0, 0, piece);
        }
        self.load(document);
    }

    pub fn undo(&mut self, is_redo: bool) -> bool {
        let model = self.model.clone();
        let mut moved = |moved: Moved| model.moved(moved);
        let selection = match is_redo {
            false => self.history.undo(&mut self.document, &mut moved),
            true => self.history.redo(&mut self.document, &mut moved),
        };
        let Some((anchor, caret)) = selection else {
            return false;
        };
        if self.finds_links {
            links::mark_all(&mut self.document);
        }
        // The previous lines are no longer valid: everything is laid out before moving anything.
        self.arrange();
        self.typing = None;
        self.at_end = false;
        self.goal = None;
        self.move_selection(anchor, caret);
        self.changed();
        self.todo.show = true;
        true
    }

    // Formato.

    /// Changes the characters between two positions.
    pub fn format_letters(&mut self, from: usize, to: usize, change: impl Fn(&mut Letter)) {
        if from >= to {
            return;
        }
        let letters = self.document.letters(from, to);
        let letters = letters.map(|(from, to, mut letter)| {
            change(&mut letter);
            (to - from, letter)
        });
        let change = Change::Letters {
            at: from,
            letters: letters.collect(),
        };
        let selection = (self.anchor, self.caret);
        self.edit(Kind::Other, alloc::vec![change], selection, true);
    }

    pub fn chosen_paragraphs(&self) -> (usize, usize) {
        let (from, to) = self.range();
        self.paragraphs_between(from, to)
    }

    /// The paragraphs a piece touches: the first one, and the one past the last.
    pub fn paragraphs_between(&self, from: usize, to: usize) -> (usize, usize) {
        // The one that starts right where the selection ends does not count.
        let last = if to > from { to - 1 } else { to };
        (
            self.document.paragraph_of(from),
            self.document.paragraph_of(last) + 1,
        )
    }

    pub fn format_paragraphs(&mut self, change: impl Fn(&mut Paragraph)) {
        let (first, end) = self.chosen_paragraphs();
        self.format_paragraphs_in(first, end, change);
    }

    pub fn format_paragraphs_in(
        &mut self,
        first: usize,
        end: usize,
        change: impl Fn(&mut Paragraph),
    ) {
        let formats = (first..end).map(|index| {
            let mut format = (**self.document.paragraph(index)).clone();
            change(&mut format);
            Rc::new(format)
        });
        let change = Change::Paragraphs {
            first,
            formats: formats.collect(),
        };
        let selection = (self.anchor, self.caret);
        self.edit(Kind::Other, alloc::vec![change], selection, true);
    }

    // Sitios.

    /// Where each character of a line starts.
    pub fn places(&mut self, line: usize) -> Vec<i32> {
        self.measuring(|layout, measure| measure.places(&layout.lines[line]))
    }

    /// The distance from a position to the edge of the text.
    pub fn x_of(&mut self, at: usize, at_end: bool) -> i32 {
        let line = self.layout.line_of(at, at_end);
        let start = self.layout.lines[line].start;
        let places = self.places(line);
        places[(at - start).min(places.len() - 1)]
    }

    /// The position on a line closest to a distance, and whether it is its wrapped end.
    pub fn at_x(&mut self, index: usize, x: i32) -> (usize, bool) {
        let places = self.places(index);
        let line = &self.layout.lines[index];
        let (start, end) = (line.start, line.end);
        let text = self.document.text();
        let is_cut = !matches!(text[end - 1], END | LINE);
        let last = if is_cut { end } else { end - 1 };
        let mut best = (last, i32::MAX);
        for at in start..=last {
            let is_place = at == last || !is_low(text[at]) && !self.document.is_hidden(at);
            let far = (places[at - start] - x).abs();
            if is_place && far < best.1 {
                best = (at, far);
            }
        }
        (best.0, is_cut && best.0 == end)
    }

    /// The position at a point of the window.
    pub fn at_point(&mut self, x: i32, y: i32) -> (usize, bool) {
        let origin = self.origin();
        let line = self.layout.line_at(y - origin.y);
        self.at_x(line, x - origin.x)
    }

    /// The caret: where it is in the text and its size.
    pub fn caret_box(&mut self) -> Rect {
        self.caret_box_at(self.caret, self.at_end, self.typing_letter())
    }

    /// The same, in another place.
    pub fn caret_box_at(&mut self, at: usize, at_end: bool, letter: Letter) -> Rect {
        let x = self.x_of(at, at_end);
        let (height, ascent) = self.fonts.size(&self.faces, &letter);
        let line = &self.layout.lines[self.layout.line_of(at, at_end)];
        Rect::sized(x, line.top + line.ascent - ascent, 1, height)
    }

    // Desplazamiento.

    pub fn furthest(&self) -> Point {
        let area = self.area();
        let width = self.layout.width + 1 - (area.width() - self.bar());
        Point {
            x: if self.wraps { 0 } else { width.max(0) },
            y: match self.is_multiline {
                true => (self.layout.height() - area.height()).max(0),
                false => 0,
            },
        }
    }

    pub fn scroll_to(&mut self, x: i32, y: i32) {
        let most = self.furthest();
        let new = Point {
            x: x.clamp(0, most.x),
            y: y.clamp(0, most.y),
        };
        if new != self.scroll {
            self.scroll = new;
            self.todo.view = true;
            self.dirty(0, i32::MAX);
        }
    }

    /// Scrolls just enough for the caret to be visible.
    pub fn show_caret(&mut self) {
        let caret = self.caret_box();
        self.show_box(self.caret, self.at_end, caret.left, caret.right);
    }

    /// The same, with another position in the text.
    pub fn show_place(&mut self, at: usize) {
        let left = self.x_of(at, false);
        self.show_box(at, false, left, left + 1);
    }

    fn show_box(&mut self, at: usize, at_end: bool, left: i32, right: i32) {
        let area = self.area();
        let (width, height) = (area.width() - self.bar(), area.height());
        let line = &self.layout.lines[self.layout.line_of(at, at_end)];
        let (top, bottom) = (line.top, line.top + line.height);
        let mut y = self.scroll.y;
        if bottom > y + height {
            y = bottom - height;
        }
        if top < y {
            y = top;
        }
        let mut x = self.scroll.x;
        if right > x + width {
            x = right - width + width / 4;
        }
        if left < x {
            x = left - width / 4;
        }
        self.scroll_to(x, y);
    }

    pub fn back_color(&self) -> u32 {
        const WINDOW: i32 = 5;
        const FACE: i32 = 15;
        let is_off = !is_enabled(self.window);
        let system = |index| system_color(self.window, index);
        self.back
            .unwrap_or_else(|| system(if is_off { FACE } else { WINDOW }))
    }

    pub fn text_color(&self) -> u32 {
        const WINDOW_TEXT: i32 = 8;
        match is_enabled(self.window) {
            true => system_color(self.window, WINDOW_TEXT),
            false => theme::text_disabled(),
        }
    }

    /// Changes the default format, also in the characters that have it.
    pub fn renew_letters(&mut self, new: Letter) {
        let old = core::mem::replace(&mut self.normal, new);
        let end = self.document.text().len();
        self.document.change_letters(0, end, |letter| {
            if *letter == old {
                *letter = new;
            }
        });
    }

    /// Changes the paragraphs that have the previous default format to the current one.
    pub fn renew_paragraphs(&mut self, old: &Rc<Paragraph>) {
        let new = (0..self.document.paragraph_count()).map(|index| {
            let format = self.document.paragraph(index);
            match **format == **old {
                true => self.normal_paragraph.clone(),
                false => format.clone(),
            }
        });
        let new = new.collect();
        self.document.set_paragraphs(0, new);
    }

    /// The object of `ole.rs`, by the face of an interface: a separate one each time or, without a
    /// window, the one that is part of the control. It does not count a new reference.
    pub fn face(&mut self, id: u128) -> u64 {
        if self.face == 0 {
            self.face = ole::create_in(self.model.clone(), self.owner);
        }
        match ole::is_document(id) {
            true => self.face + ole::DOCUMENT_FACE as u64,
            false => self.face,
        }
    }

    pub fn is_read_only(&self) -> bool {
        self.options & es::READ_ONLY != 0
    }

    pub fn shows_selection(&self) -> bool {
        !self.hides_selection && (self.has_focus || self.options & es::KEEP_SELECTION != 0)
    }
}

// Avisos.

pub fn rich<'a>(window: u64) -> Option<&'a mut Rich> {
    match host(window) {
        // SAFETY: it belongs to a single thread, like a window, and is not freed while in use.
        Some(host) => unsafe { (*host.control.get()).as_mut() },
        None if window == 0 => None,
        None => state::<Rich>(window),
    }
}

/// `SELCHANGE`.
#[repr(C, packed(4))]
struct SelectionChange {
    header: Header,
    range: [i32; 2],
    kind: u16,
    gap: u16,
}

/// `ENPROTECTED` and `ENLINK`.
#[repr(C, packed(4))]
pub struct About {
    header: Header,
    message: u32,
    wparam: u64,
    lparam: u64,
    range: [i32; 2],
}

pub fn notify_about(
    window: u64,
    code: i32,
    (message, wparam, lparam): (u32, u64, u64),
    (from, to): (usize, usize),
) -> bool {
    let mut about = About {
        header: Header::default(),
        message,
        wparam,
        lparam,
        range: [from as i32, to as i32],
    };
    notify_with(window, code, &mut about) != 0
}

/// Asks whether the selection can be changed, as it may be protected.
pub fn may_change(window: u64, message: (u32, u64, u64)) -> bool {
    rich(window).is_some_and(|rich| may_change_range(window, rich.range(), message))
}

/// The same, with the text between two positions.
pub fn may_change_range(window: u64, range: (usize, usize), message: (u32, u64, u64)) -> bool {
    let Some(rich) = rich(window) else {
        return false;
    };
    let (from, to) = (range.0, range.1.min(rich.document.text().len()));
    let mut letters = rich.document.letters(from, to);
    let is_protected = letters.any(|(_, _, letter)| letter.has(effect::PROTECTED));
    drop(letters);
    if !is_protected || rich.events & event::PROTECTED == 0 {
        return true;
    }
    !notify_about(window, en::PROTECTED, message, range)
}

/// `GT_…`: what kind of thing is selected.
pub fn selection_type(rich: &Rich) -> u16 {
    const TEXT: u16 = 1;
    const SEVERAL: u16 = 4;
    match rich.range() {
        (from, to) if from == to => 0,
        (from, to) if to - from == 1 => TEXT,
        _ => TEXT | SEVERAL,
    }
}

/// Asks for the size the text takes up: `REQRESIZE`.
pub fn request_size(window: u64) {
    #[repr(C, packed(4))]
    struct Asked {
        header: Header,
        area: Rect,
    }
    let Some(rich) = rich(window) else { return };
    let height = rich.layout.height() + rich.insets.top + rich.insets.bottom;
    let mut asked = Asked {
        header: Header::default(),
        area: Rect::new(0, 0, client(window).width(), height),
    };
    notify_with(window, en::RESIZE, &mut asked);
}

/// Does what a message has left pending.
pub fn settle(window: u64) {
    let Some(rich) = rich(window) else { return };
    let todo = rich.todo;
    if rich.is_quiet {
        // What is visible waits until drawing is possible again.
        rich.todo = Todo {
            view: todo.view,
            show: todo.show,
            must_show: todo.must_show,
            ..Todo::default()
        };
    } else {
        rich.todo = Todo::default();
        let show = todo.must_show || todo.show && rich.shows_selection();
        if show {
            rich.show_caret();
        }
        if todo.view || rich.todo.view {
            crate::view::update(window, show);
        }
    }
    if let Some(host) = host(window) {
        host.flush();
    }
    let wants = |event: u32| {
        self::rich(window).is_some_and(|rich| rich.events & event != 0 && !rich.is_silent)
    };
    if todo.is_full {
        command(window, en::MAX_TEXT);
    }
    if todo.size && wants(event::RESIZE) {
        request_size(window);
    }
    if todo.selection && wants(event::SELECTION) {
        let Some(rich) = self::rich(window) else {
            return;
        };
        let (from, to) = rich.range();
        let mut change = SelectionChange {
            header: Header::default(),
            range: [from as i32, to as i32],
            kind: selection_type(rich),
            gap: 0,
        };
        notify_with(window, en::SELECTION, &mut change);
    }
    if todo.text {
        if wants(event::UPDATE) && host::is_visible(window) {
            command(window, en::UPDATE);
        }
        if wants(event::CHANGE) {
            command(window, en::CHANGE);
        }
    }
}
