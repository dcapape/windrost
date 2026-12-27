//! Teclado y ratón.

use crate::base::*;
use crate::clipboard;
use crate::document::{Change, END, Kind, LINE, TAB};
use crate::format::{Paragraph, align, effect, number};
use crate::links;
use crate::native::*;
use crate::rich::*;
use crate::system::*;
use crate::words;
use alloc::rc::Rc;
use alloc::vec::Vec;

const DELETE: u64 = 0x2E;
const INSERT: u64 = 0x2D;

/// De cuánto en cuánto se elige arrastrando.
#[derive(Clone, Copy, Default, PartialEq)]
enum Unit {
    #[default]
    Letter,
    Word,
    Paragraph,
    Line,
}

/// Lo que se está haciendo con el ratón, y el alto del cursor que está puesto.
#[derive(Default)]
pub struct Drag {
    pub caret: Option<i32>,
    is_on: bool,
    unit: Unit,
    /// Lo que se eligió al pulsar.
    base: (usize, usize),
    /// Cuándo y dónde se pulsó dos veces, por si son tres.
    double: Option<(u32, Point)>,
}

fn is_shift() -> bool {
    is_pressed(key::SHIFT)
}

fn is_control() -> bool {
    is_pressed(key::CONTROL)
}

// Teclado.

/// Atiende una tecla. Dice si no hay que hacer nada más con ella.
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
                // Quita la palabra que empieza donde lo elegido.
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

/// Las letras con Control.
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

/// Borra lo elegido, o un trozo si no hay nada elegido.
fn erase(window: u64, message: (u32, u64, u64), (from, to): (usize, usize), kind: Kind) {
    let is_free = rich(window).is_some_and(|rich| !rich.is_read_only());
    if !is_free || !may_change(window, message) {
        return;
    }
    let Some(rich) = rich(window) else { return };
    let (from, to) = match rich.is_empty() {
        true => (from, to),
        false => rich.range(),
    };
    rich.replace_range(kind, from, to, Vec::new(), true);
}

/// Una letra que llega del teclado.
pub fn write(window: u64, message: (u32, u64, u64)) {
    const RUBOUT: u16 = 0x7F;
    let unit = message.1 as u16;
    if unit >= 0x20 && unit != RUBOUT || unit == TAB {
        put(window, message, unit);
    }
}

fn put(window: u64, message: (u32, u64, u64), unit: u16) {
    let is_free = rich(window).is_some_and(|rich| !rich.is_read_only());
    if !is_free || !may_change(window, message) {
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
    /// Quita el párrafo de su lista. Dice si estaba en una.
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

    /// Mueve el cursor con una tecla.
    fn travel(&mut self, code: u64, shift: bool, control: bool) {
        let (from, to) = self.range();
        let length = self.document.length();
        // Hasta dónde se llega: eligiendo, también detrás del último final.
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
                    // Se queda en la suya, aunque la posición sea también de la siguiente.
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
                        // Ya no hay más páginas.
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

    /// Si un sitio cuenta como el final de una línea y no como el principio de la otra.
    fn closes_line(&self, at: usize, shift: bool) -> bool {
        let ends = at > 0 && matches!(self.document.text()[at - 1], END | LINE);
        self.at_end && at == self.caret || !shift && !self.is_empty() && ends
    }

    /// La letra de al lado, sin pararse en lo que no se ve.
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

    /// Una página, en líneas enteras.
    pub fn turn_page(&mut self, is_down: bool) {
        let line = &self.layout.lines[self.layout.line_at(self.scroll.y)];
        let line = line.height.max(1);
        let page = (self.area().height() / line).max(1) * line;
        let y = self.scroll.y + if is_down { page } else { -page };
        let top = self.layout.lines[self.layout.line_at(y.max(0))].top;
        self.scroll_to(self.scroll.x, top.max(0));
    }
}

// Ratón.

const DRAG_TIMER: u64 = 0x5E1;

/// Pulsa el botón. `is_double` es si es la segunda vez.
pub fn mouse_down(window: u64, x: i32, y: i32, is_double: bool) {
    const NEAR: i32 = 4;
    // SAFETY: no llevan punteros. Mandan mensajes, así que nadie tiene prestado el estado.
    unsafe {
        if !has_focus(window) {
            SetFocus(window);
        }
        SetCapture(window);
    }
    let Some(rich) = rich(window) else { return };
    // SAFETY: solo leen números.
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
    let Some(rich) = rich(window) else { return };
    if !rich.drag.is_on {
        return;
    }
    let area = rich.area();
    let is_out = y < area.top || y >= area.bottom || x < area.left || x >= area.right;
    // SAFETY: el reloj es de esta ventana.
    unsafe {
        match is_out {
            // Fuera se sigue moviendo aunque el ratón esté quieto.
            true => SetTimer(window, DRAG_TIMER, PACE_MS, 0),
            false => KillTimer(window, DRAG_TIMER) as u64,
        };
    }
    rich.extend(x, y);
}

/// El ratón sigue fuera con el botón pulsado.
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
    if core::mem::take(&mut rich.drag.is_on) {
        // SAFETY: no llevan punteros, y el estado no se vuelve a usar.
        unsafe {
            KillTimer(window, DRAG_TIMER);
            ReleaseCapture();
        }
    }
}

/// Otra ventana se queda con el ratón.
pub fn lose_capture(window: u64) {
    if let Some(rich) = rich(window) {
        rich.drag.is_on = false;
        // SAFETY: el reloj es de esta ventana.
        unsafe { KillTimer(window, DRAG_TIMER) };
    }
}

/// Pulsar con el derecho fuera de lo elegido mueve el cursor.
pub fn right_down(window: u64, x: i32, y: i32) {
    if !has_focus(window) {
        // SAFETY: no lleva punteros, y nadie tiene prestado el estado.
        unsafe { SetFocus(window) };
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

    /// La palabra, el párrafo o la línea de un sitio.
    fn unit_at(&self, unit: Unit, at: usize, at_end: bool) -> (usize, usize) {
        let document = &self.document;
        match unit {
            Unit::Letter => (at, at),
            Unit::Word => {
                let text = document.text();
                // Los espacios van con la palabra de delante, si es del mismo párrafo.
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

    /// Lleva lo elegido hasta donde está el ratón.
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

    /// La letra que hay justo en un punto.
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

    pub fn link_at(&mut self, x: i32, y: i32) -> Option<(usize, usize)> {
        let at = self.letter_at(x, y)?;
        match self.document.letter(at).has(effect::LINK) {
            true => links::address_at(&self.document, at),
            false => None,
        }
    }
}

/// Avisa de lo que hace el ratón sobre un enlace. Dice si el programa se encarga.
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

/// Pone el puntero que toca. Devuelve si lo ha puesto.
pub fn set_cursor(window: u64) -> bool {
    const ARROW: u64 = 32512;
    const TEXT: u64 = 32513;
    const HAND: u64 = 32649;
    let at = pointer_in(window);
    let Some(rich) = rich(window) else {
        return false;
    };
    let shape = match rich.link_at(at.x, at.y) {
        Some(_) => HAND,
        None if at.x < rich.area().left + rich.bar() && rich.bar() > 0 => ARROW,
        None => TEXT,
    };
    // SAFETY: son punteros del sistema.
    unsafe { SetCursor(LoadCursorW(0, shape)) };
    true
}
