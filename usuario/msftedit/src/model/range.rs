//! `ITextRange`: a range of the text, which is moved, changed and searched. `ITextSelection` is the
//! one that leads to the selection in the control, and also moves as with the keyboard.

mod second;

pub use second::{read_span, write_span};

use super::dispatch::{self, INTERFACE as DISPATCH, Value};
use super::units::unit;
use super::*;
use crate::clipboard;
use crate::document::{Change, Kind, Piece};
use crate::format::Face;
use crate::lazy::lazy;
use crate::native::{Point, key};
use crate::object::*;
use crate::rich::{clean, may_change_range};
use crate::system::*;
use crate::words;

const SELECTION: u128 = text_interface(1);
const RANGE: u128 = text_interface(2);
const SELECTION_2: u128 = second_interface(1);
const RANGE_2: u128 = second_interface(2);

type Held = Object<Span>;

impl Span {
    /// A loose range.
    pub fn new(model: &Rc<Model>, rich: &Rich, from: usize, to: usize) -> Self {
        Self {
            place: Some(model.place(fitted(rich, from, to))),
            model: model.clone(),
        }
    }

    pub fn into_object(self) -> u64 {
        match self.place {
            Some(_) => Held::create(&RANGE_TABLE, self),
            None => Held::create(&SELECTION_TABLE, self),
        }
    }

    /// Does something with the text of the range, if it can be changed.
    pub(super) fn change(&self, action: impl FnOnce(&mut Rich, (usize, usize)) -> i32) -> i32 {
        let window = self.model.window.get();
        let Some(rich) = rich(window) else {
            return CO_E_RELEASED;
        };
        let place = self.get(rich);
        if !may_change_range(window, place, (0, 0, 0)) {
            return E_ACCESSDENIED;
        }
        self.model.change(|rich| action(rich, place))
    }
}

/// The range of another object, which has to be one of those from here.
unsafe fn other<'a>(object: u64) -> Option<&'a Span> {
    if object == 0 {
        return None;
    }
    let function = unsafe { method::<u64>(object, 0) };
    let is_own = function == query_interface as *const () as u64;
    is_own.then(|| &unsafe { Held::at(object) }.data)
}

fn span<'a>(this: u64) -> &'a Span {
    // SAFETY: it is one of the objects from here.
    &unsafe { Held::at(this) }.data
}

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    let own: &[u128] = match span(this).place {
        Some(_) => &[DISPATCH, RANGE, RANGE_2],
        None => &[DISPATCH, RANGE, RANGE_2, SELECTION, SELECTION_2],
    };
    unsafe { query(this, id, target, own) }
}

impl Rich {
    /// Changes what is between two positions, and the selection moves with it.
    pub fn put_piece(&mut self, kind: Kind, from: usize, to: usize, mut piece: Piece) -> usize {
        let to = to.min(self.document.length());
        let from = from.min(to);
        let end = from + piece.text.len();
        if from == to && piece.text.is_empty() {
            return end;
        }
        let last = self.document.paragraph(self.document.paragraph_of(to));
        if piece.paragraphs.len() > 1 {
            // The tail stays in its paragraph.
            *piece.paragraphs.last_mut().unwrap() = last.clone();
        }
        let after = self.selection_after((from, to - from, piece.text.len()));
        let change = Change::Text {
            at: from,
            length: to - from,
            piece,
        };
        self.edit(kind, alloc::vec![change], after, true);
        end
    }

    /// The same, with characters of a single format.
    fn put_letters(&mut self, from: usize, to: usize, text: Vec<u16>, letter: Letter) -> usize {
        let to = to.min(self.document.length());
        let from = from.min(to);
        let kind = if text.is_empty() {
            Kind::Delete
        } else {
            Kind::Other
        };
        let piece = self.plain_piece(from, to, text, letter);
        self.put_piece(kind, from, to, piece)
    }
}

// What it says about itself.

unsafe extern "system" fn text(this: u64, target: *mut u64) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let text = &rich.document.text()[from..to];
        // SAFETY: the destination belongs to the program.
        unsafe { *target = dispatch::text(text) };
        S_OK
    })
}

unsafe extern "system" fn set_text(this: u64, text: u64) -> i32 {
    let given = unsafe { dispatch::units(text) };
    let span = span(this);
    span.change(|rich, (from, to)| {
        let text = clean(&given, rich.is_multiline);
        let is_same = text.len() == given.len();
        let letter = span.letter(rich);
        let from = from.min(rich.document.length());
        let end = rich.put_letters(from, to, text, letter);
        span.set(rich, from, end);
        done(is_same)
    })
}

unsafe extern "system" fn char(this: u64, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let text = &rich.document.text()[span.get(rich).0..];
        let units = char::decode_utf16(text.iter().copied().take(2)).next();
        unsafe {
            *target = match units {
                Some(Ok(letter)) => letter as i32,
                _ => text[0] as i32,
            };
        }
        S_OK
    })
}

unsafe extern "system" fn set_char(this: u64, value: i32) -> i32 {
    let Some(letter) = char::from_u32(value as u32) else {
        return E_INVALIDARG;
    };
    let span = span(this);
    span.change(|rich, place| {
        let mut units = [0; 2];
        let text = clean(letter.encode_utf16(&mut units), rich.is_multiline);
        let from = place.0;
        let to = rich.document.after(from).min(rich.document.length());
        let letter = rich.document.letter(from);
        rich.put_letters(from, to, text, letter);
        // The range stays as it was.
        span.set(rich, place.0, place.1.max(place.0));
        S_OK
    })
}

unsafe extern "system" fn duplicate(this: u64, target: *mut u64) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let new = Span::new(&span.model, rich, from, to);
        unsafe { *target = new.into_object() };
        S_OK
    })
}

unsafe extern "system" fn set_formatted(this: u64, source: u64) -> i32 {
    let Some(source) = (unsafe { other(source) }) else {
        return if source == 0 { S_OK } else { E_INVALIDARG };
    };
    let mut names: Vec<Face> = Vec::new();
    let mut piece = None;
    let result = source.model.with(|rich| {
        let (from, to) = source.get(rich);
        let mut copy = rich
            .document
            .piece(from, to.min(rich.document.text().len()));
        // Font numbers are specific to each control.
        for (_, letter) in &mut copy.letters {
            let name = *rich.faces.name(letter.face);
            letter.face = names
                .iter()
                .position(|old| *old == name)
                .unwrap_or_else(|| {
                    names.push(name);
                    names.len() - 1
                }) as u16;
        }
        piece = Some(copy);
        S_OK
    });
    let Some(mut piece) = piece else {
        return result;
    };
    let span = span(this);
    span.change(|rich, (from, to)| {
        for (_, letter) in &mut piece.letters {
            letter.face = rich.faces.number(&names[letter.face as usize]);
        }
        if !rich.is_multiline {
            clipboard::first_line(&mut piece);
        }
        let from = from.min(rich.document.length());
        let end = rich.put_piece(Kind::Other, from, to, piece);
        span.set(rich, from, end);
        S_OK
    })
}

unsafe extern "system" fn start(this: u64, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        unsafe { *target = span.get(rich).0 as i32 };
        S_OK
    })
}

unsafe extern "system" fn end(this: u64, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        unsafe { *target = span.get(rich).1 as i32 };
        S_OK
    })
}

unsafe extern "system" fn set_start(this: u64, at: i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = (position(at), span.get(rich).1);
        done(span.set(rich, from, to.max(from)))
    })
}

unsafe extern "system" fn set_end(this: u64, at: i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = (span.get(rich).0, position(at));
        done(span.set(rich, from.min(to), to))
    })
}

unsafe extern "system" fn font(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = font::create(span(this).clone()) };
    S_OK
}

unsafe extern "system" fn set_font(this: u64, source: u64) -> i32 {
    unsafe { font::apply(span(this), source) }
}

unsafe extern "system" fn paragraph(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = para::create(span(this).clone()) };
    S_OK
}

unsafe extern "system" fn set_paragraph(this: u64, source: u64) -> i32 {
    unsafe { para::apply(span(this), source) }
}

unsafe extern "system" fn story_length(this: u64, target: *mut i32) -> i32 {
    span(this).model.with(|rich| {
        unsafe { *target = rich.document.text().len() as i32 };
        S_OK
    })
}

unsafe extern "system" fn story_type(this: u64, target: *mut i32) -> i32 {
    const MAIN: i32 = 1;
    span(this).model.with(|_| {
        unsafe { *target = MAIN };
        S_OK
    })
}

// Moverse.

extern "system" fn collapse(this: u64, start: i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let at = if start == 0 { to } else { from };
        done(span.set(rich, at, at))
    })
}

/// Sets how far it has moved, if the program wants to know.
unsafe fn tell(target: *mut i32, moved: i32) {
    if !target.is_null() {
        unsafe { *target = moved };
    }
}

/// How far it has moved, or an error.
unsafe fn answer(target: *mut i32, moved: Result<i32, i32>) -> i32 {
    unsafe { tell(target, moved.unwrap_or(0)) };
    match moved {
        Ok(moved) => done(moved != 0),
        Err(error) => error,
    }
}

unsafe extern "system" fn expand(this: u64, unit: i32, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let mut act = || {
            let place = match unit {
                unit::WINDOW => Some(seen(rich)),
                _ => rich.unit(unit, from)?,
            };
            let Some((start, first_end)) = place else {
                return Ok(0);
            };
            let end = match to {
                _ if to <= first_end => first_end,
                _ if rich.starts_unit(unit, to)? => to,
                _ => rich.unit(unit, to)?.map_or(to, |unit| unit.1),
            };
            span.set(rich, start, end);
            Ok((from - start + end - to) as i32)
        };
        let moved = act();
        unsafe { answer(target, moved) }
    })
}

unsafe extern "system" fn index(this: u64, unit: i32, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let number = rich.unit_number(unit, span.get(rich).0);
        unsafe { answer(target, number) }
    })
}

extern "system" fn set_index(this: u64, unit: i32, index: i32, extend: i32) -> i32 {
    let span = span(this);
    span.model
        .with(|rich| match rich.unit_of_number(unit, index) {
            Ok((from, to)) => {
                span.set(rich, from, if extend != 0 { to } else { from });
                S_OK
            }
            Err(error) => error,
        })
}

extern "system" fn set_range(this: u64, anchor: i32, active: i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (anchor, active) = (position(anchor), position(active));
        let (from, to) = fitted(rich, anchor.min(active), anchor.max(active));
        if span.place.is_none() {
            // The selection knows on which side the caret is.
            let old = (rich.anchor, rich.caret);
            let new = if anchor > active {
                (to, from)
            } else {
                (from, to)
            };
            rich.select(new.0, new.1);
            rich.todo.show = true;
            return done(old != new);
        }
        done(span.set(rich, from, to))
    })
}

/// Compares with another range.
unsafe fn compare(
    this: u64,
    object: u64,
    target: *mut i32,
    test: impl FnOnce((usize, usize), (usize, usize)) -> bool,
) -> i32 {
    let span = span(this);
    let is = match unsafe { other(object) } {
        Some(other) if Rc::ptr_eq(&span.model, &other.model) => {
            let mut is = false;
            let result = span.model.with(|rich| {
                is = test(span.get(rich), other.get(rich));
                S_OK
            });
            if result != S_OK {
                return result;
            }
            is
        }
        _ => false,
    };
    unsafe { tell(target, as_bool(is)) };
    done(is)
}

unsafe extern "system" fn in_range(this: u64, object: u64, target: *mut i32) -> i32 {
    unsafe {
        compare(this, object, target, |own, other| {
            own.0 >= other.0 && own.1 <= other.1
        })
    }
}

unsafe extern "system" fn in_story(this: u64, object: u64, target: *mut i32) -> i32 {
    unsafe { compare(this, object, target, |_, _| true) }
}

unsafe extern "system" fn is_equal(this: u64, object: u64, target: *mut i32) -> i32 {
    unsafe { compare(this, object, target, |own, other| own == other) }
}

extern "system" fn select(this: u64) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        rich.select(from, to);
        rich.todo.show = true;
        S_OK
    })
}

/// What is visible in the window, for `tomWindow`.
fn seen(rich: &Rich) -> (usize, usize) {
    let lines = &rich.layout.lines;
    let first = rich.layout.line_at(rich.scroll.y);
    let last = rich
        .layout
        .line_at(rich.scroll.y + rich.area().height() - 1);
    (lines[first].start, lines[last].end)
}

unsafe extern "system" fn start_of(this: u64, unit: i32, extend: i32, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let place = match unit {
            unit::WINDOW => Ok(Some(seen(rich))),
            _ => rich.unit(unit, from),
        };
        let moved = place.map(|place| {
            let Some((start, _)) = place else { return 0 };
            let is_joined = extend == 0 && from != to;
            span.set(rich, start, if extend == 0 { start } else { to.max(start) });
            start as i32 - from as i32 - is_joined as i32
        });
        unsafe { answer(target, moved) }
    })
}

unsafe extern "system" fn end_of(this: u64, unit: i32, extend: i32, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let place = match unit {
            unit::WINDOW => Ok(Some(seen(rich))),
            _ => match rich.starts_unit(unit, to) {
                // It is already at the end of the previous one.
                Ok(true) if to > 0 => rich.unit(unit, to - 1).map(|unit| unit.map(|_| (0, to))),
                _ => rich.unit(unit, to.min(rich.document.length())),
            },
        };
        let moved = place.map(|place| {
            let Some((_, end)) = place else { return 0 };
            let is_joined = extend == 0 && from != to;
            let most = rich.document.text().len() - (extend == 0) as usize;
            let end = end.min(most);
            span.set(rich, if extend == 0 { end } else { from.min(end) }, end);
            end as i32 - to as i32 + is_joined as i32
        });
        unsafe { answer(target, moved) }
    })
}

unsafe extern "system" fn move_by(this: u64, unit: i32, count: i32, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let most = rich.document.length();
        let mut act = || {
            if count == 0 {
                return Ok(0);
            }
            let step = count.signum();
            let mut at = if count > 0 { to.min(most) } else { from };
            let mut moved = 0;
            // Collapsing it already counts, if a unit starts there.
            if from != to && rich.starts_unit(unit, at)? {
                moved = step;
            }
            let (place, passed) = rich.walk(unit, at, count - moved, most)?;
            if passed == 0 && count != moved && at < most && rich.unit(unit, 0)?.is_none() {
                return Ok(0);
            }
            at = place;
            moved += passed;
            if moved != 0 {
                span.set(rich, at, at);
            }
            Ok(moved)
        };
        let moved = act();
        unsafe { answer(target, moved) }
    })
}

unsafe extern "system" fn move_start(this: u64, unit: i32, count: i32, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let moved = rich.walk(unit, from, count, rich.document.length());
        let moved = moved.map(|(at, passed)| {
            span.set(rich, at, to.max(at));
            passed
        });
        unsafe { answer(target, moved) }
    })
}

unsafe extern "system" fn move_end(this: u64, unit: i32, count: i32, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let moved = rich.walk(unit, to, count, rich.document.text().len());
        let moved = moved.map(|(at, passed)| {
            span.set(rich, from.min(at), at);
            passed
        });
        unsafe { answer(target, moved) }
    })
}

// Moving over the characters of a set.

/// The characters that are valid: some given ones or those of some classes (`C1_…`).
enum Set {
    Units(Vec<u16>),
    Classes(u16),
}

impl Set {
    unsafe fn read(value: *const Value) -> Option<Self> {
        const CLASSES: i32 = 0xFFF;
        if value.is_null() {
            return None;
        }
        match unsafe { dispatch::read(&*value) } {
            dispatch::Read::Text(units) => Some(Self::Units(units)),
            dispatch::Read::Number(number) => Some(Self::Classes((number & CLASSES) as u16)),
            _ => None,
        }
    }

    fn has(&self, unit: u16) -> bool {
        const CLASS: u32 = 1;
        match self {
            Self::Units(units) => units.contains(&unit),
            Self::Classes(classes) => {
                let mut class = 0;
                // SAFETY: the pointers are valid during the call.
                unsafe { GetStringTypeW(CLASS, &unit, 1, &mut class) };
                class & classes != 0
            }
        }
    }
}

/// Which end is moved.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Both,
    Start,
    End,
}

unsafe fn move_in(
    this: u64,
    set: *const Value,
    count: i32,
    target: *mut i32,
    side: Side,
    is_while: bool,
) -> i32 {
    let span = span(this);
    unsafe { tell(target, 0) };
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let base = match side {
            Side::Start => from,
            Side::End => to,
            Side::Both if count > 0 => to,
            Side::Both => from,
        };
        let text = rich.document.text();
        let left = if count > 0 { text.len() - base } else { base };
        let most = left.min(count.unsigned_abs() as usize);
        if most == 0 {
            return S_FALSE;
        }
        let Some(set) = (unsafe { Set::read(set) }) else {
            return E_INVALIDARG;
        };
        let unit = |step: usize| match count > 0 {
            true => text[base + step],
            false => text[base - step - 1],
        };
        let stop = (0..most).find(|&step| set.has(unit(step)) != is_while);
        let (passed, moved) = match stop {
            Some(step) if is_while => (step, step),
            None if is_while => (most, most),
            Some(step) => (step, step + 1),
            None => return S_FALSE,
        };
        if moved == 0 {
            return S_FALSE;
        }
        let (at, moved) = match count > 0 {
            true => (base + passed, moved as i32),
            false => (base - passed, -(moved as i32)),
        };
        let has_changed = match side {
            Side::Both => span.set(rich, at, at),
            Side::Start => span.set(rich, at, to.max(at)),
            Side::End => span.set(rich, from.min(at), at),
        };
        unsafe { tell(target, moved) };
        done(has_changed || !is_while)
    })
}

macro_rules! movers {
    ($($name:ident: $side:ident, $is_while:literal;)*) => { $(
        unsafe extern "system" fn $name(
            this: u64,
            set: *const Value,
            count: i32,
            target: *mut i32,
        ) -> i32 {
            unsafe { move_in(this, set, count, target, Side::$side, $is_while) }
        }
    )* };
}
movers! {
    move_while: Both, true;
    move_start_while: Start, true;
    move_end_while: End, true;
    move_until: Both, false;
    move_start_until: Start, false;
    move_end_until: End, false;
}

// Buscar.

unsafe fn find_in(
    this: u64,
    wanted: u64,
    count: i32,
    flags: i32,
    target: *mut i32,
    side: Side,
) -> i32 {
    let wanted = unsafe { dispatch::units(wanted) };
    unsafe { find_units(this, &wanted, count, flags, target, side) }
}

unsafe fn find_units(
    this: u64,
    wanted: &[u16],
    count: i32,
    flags: i32,
    target: *mut i32,
    side: Side,
) -> i32 {
    if wanted.is_empty() {
        return S_FALSE;
    }
    let span = span(this);
    let options = flags as u64 & (words::search::WHOLE_WORD | words::search::MATCH_CASE);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let text = rich.document.text();
        let length = rich.document.length();
        let find = |first: usize, last: usize| {
            let down = if first <= last {
                words::search::DOWN
            } else {
                0
            };
            words::find(text, wanted, options | down, first as i32, last as i32)
        };
        let far = count.unsigned_abs() as usize;
        let found = match count {
            // Inside the range.
            0 if side == Side::End => find(to, from),
            0 => find(from, to),
            1.. => {
                let base = if side == Side::End { to } else { from };
                let last = base.saturating_add(far).min(length);
                let found = find(base, last);
                match side {
                    // What is already selected does not count.
                    Side::Both if found == Some(from) && to - from == wanted.len() => {
                        find(from + 1, last)
                    }
                    _ => found,
                }
            }
            _ => {
                let base = if side == Side::Start { from } else { to };
                let last = base.saturating_sub(far);
                let found = find(base, last);
                match side {
                    Side::Both if found == Some(from) && to - from == wanted.len() => {
                        find(to - 1, last)
                    }
                    _ => found,
                }
            }
        };
        let Some(at) = found else {
            unsafe { tell(target, 0) };
            return S_FALSE;
        };
        let end = at + wanted.len();
        match side {
            Side::Both => span.set(rich, at, end),
            Side::Start => span.set(rich, at, to.max(at)),
            Side::End => span.set(rich, from.min(end), end),
        };
        unsafe { tell(target, wanted.len() as i32) };
        S_OK
    })
}

macro_rules! finders {
    ($($name:ident: $side:ident;)*) => { $(
        unsafe extern "system" fn $name(
            this: u64,
            text: u64,
            count: i32,
            flags: i32,
            target: *mut i32,
        ) -> i32 {
            unsafe { find_in(this, text, count, flags, target, Side::$side) }
        }
    )* };
}
finders! {
    find_text: Both;
    find_text_start: Start;
    find_text_end: End;
}

// Cambiarlo.

unsafe extern "system" fn delete(this: u64, unit: i32, count: i32, target: *mut i32) -> i32 {
    unsafe { tell(target, 0) };
    let span = span(this);
    span.change(|rich, (mut from, mut to)| {
        let mut act = || {
            // What is already in the range counts as one.
            let (mut moved, mut left) = (0, count);
            if from != to {
                moved = if count < 0 { -1 } else { 1 };
                left = if count == 0 { 0 } else { count - moved };
            }
            let most = rich.document.text().len();
            if left > 0 {
                let (at, passed) = rich.walk(unit, to, left, most)?;
                (to, moved) = (at, moved + passed);
            } else if left < 0 {
                let (at, passed) = rich.walk(unit, from, left, most)?;
                (from, moved) = (at, moved + passed);
            }
            if to > from && from >= rich.document.length() {
                // The last paragraph end is not removed.
                moved = 0;
            }
            if moved != 0 {
                let letter = span.letter(rich);
                rich.put_letters(from, to, Vec::new(), letter);
                span.set(rich, from, from);
            }
            Ok(moved)
        };
        let moved = act();
        unsafe { answer(target, moved) }
    })
}

/// Changes upper and lower case, without touching the formatting.
extern "system" fn change_case(this: u64, kind: i32) -> i32 {
    const LOWER: i32 = 0;
    const UPPER: i32 = 1;
    const TITLE: i32 = 2;
    const SENTENCE: i32 = 4;
    const TOGGLE: i32 = 5;
    if ![LOWER, UPPER, TITLE, SENTENCE, TOGGLE].contains(&kind) {
        return S_FALSE;
    }
    let span = span(this);
    span.change(|rich, (from, to)| {
        let to = to.min(rich.document.length());
        if from >= to {
            return S_FALSE;
        }
        let mut piece = rich.document.piece(from, to);
        let upper = crate::layout::upper;
        let lower = |mut unit: u16| {
            // SAFETY: it is a single character.
            unsafe { CharLowerBuffW(&mut unit, 1) };
            unit
        };
        for (step, unit) in piece.text.iter_mut().enumerate() {
            let at = from + step;
            *unit = match kind {
                LOWER => lower(*unit),
                UPPER => upper(*unit),
                TOGGLE if upper(*unit) == *unit => lower(*unit),
                TOGGLE => upper(*unit),
                TITLE => match rich.unit(unit::WORD, at) {
                    Ok(Some((start, _))) if start == at => upper(*unit),
                    _ => lower(*unit),
                },
                _ => match rich.unit(unit::SENTENCE, at) {
                    Ok(Some((start, _))) if start == at && rich.follows_stop(at) => upper(*unit),
                    _ => *unit,
                },
            };
        }
        if piece.text != rich.document.text()[from..to] {
            let place = span.get(rich);
            rich.put_piece(Kind::Other, from, to, piece);
            span.set(rich, place.0, place.1);
        }
        S_OK
    })
}

// The clipboard.

unsafe extern "system" fn cut(this: u64, value: u64) -> i32 {
    let result = unsafe { copy(this, value) };
    if result != S_OK {
        return result;
    }
    let span = span(this);
    span.change(|rich, (from, to)| {
        let letter = span.letter(rich);
        let piece = rich.plain_piece(
            from.min(to),
            to.min(rich.document.length()),
            Vec::new(),
            letter,
        );
        rich.put_piece(Kind::Cut, from, to, piece);
        span.set(rich, from, from);
        S_OK
    })
}

/// To the clipboard. It cannot leave it in an object of the program's.
unsafe extern "system" fn copy(this: u64, value: u64) -> i32 {
    if value != 0 && unsafe { (*(value as *const Value)).kind() } != 0 {
        return E_NOTIMPL;
    }
    let span = span(this);
    let mut place = (0, 0);
    let result = span.model.with(|rich| {
        place = span.get(rich);
        done(place.0 != place.1 && rich.password == 0)
    });
    if result == S_OK {
        clipboard::copy_range(span.model.window.get(), place);
    }
    result
}

unsafe extern "system" fn paste(this: u64, value: u64, format: i32) -> i32 {
    if value != 0 && unsafe { (*(value as *const Value)).kind() } != 0 {
        return E_NOTIMPL;
    }
    let span = span(this);
    let window = span.model.window.get();
    if !clipboard::can_paste(window, format as u32) {
        return S_FALSE;
    }
    let Some(taken) = clipboard::taken(window, format as u32) else {
        return S_FALSE;
    };
    span.change(|rich, (from, to)| {
        let from = from.min(rich.document.length());
        let piece = match taken {
            clipboard::Taken::Piece(piece) => piece,
            clipboard::Taken::Text(text) => {
                let letter = span.letter(rich);
                rich.plain_piece(from, to.min(rich.document.length()), text, letter)
            }
        };
        let end = rich.put_piece(Kind::Paste, from, to, piece);
        span.set(rich, end, end);
        S_OK
    })
}

unsafe extern "system" fn can_paste(this: u64, value: u64, format: i32, target: *mut i32) -> i32 {
    let is_clipboard = value == 0 || unsafe { (*(value as *const Value)).kind() } == 0;
    let window = span(this).model.window.get();
    let can = is_clipboard && clipboard::can_paste(window, format as u32);
    unsafe { tell(target, as_bool(can)) };
    done(can)
}

unsafe extern "system" fn can_edit(this: u64, target: *mut i32) -> i32 {
    let span = span(this);
    let mut can = false;
    let result = span.model.with(|rich| {
        can = !rich.is_read_only();
        S_OK
    });
    if result != S_OK {
        return result;
    }
    unsafe { tell(target, as_bool(can)) };
    done(can)
}

// Where it is displayed.

/// In `GetPoint` and `SetPoint`, which end is meant and where it is measured from.
mod point {
    pub const AT_START: i32 = 32;
    pub const IN_WINDOW: i32 = 256;
    pub const MAY_BE_OUT: i32 = 512;
    pub const BASELINE: i32 = 24;
    pub const BOTTOM: i32 = 8;
    pub const RIGHT: i32 = 2;
    pub const CENTER: i32 = 6;
}

fn corner(rich: &Rich) -> Point {
    crate::host::to_screen(rich.window, 0, 0)
}

unsafe extern "system" fn get_point(this: u64, kind: i32, x: *mut i32, y: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let at = if kind & point::AT_START != 0 {
            from
        } else {
            to
        };
        let origin = rich.origin();
        let left = rich.x_of(at, false);
        let wide = match kind & point::CENTER {
            0 => 0,
            across => {
                let index = rich.layout.line_of(at, false);
                let end = rich.layout.lines[index].end;
                let next = rich.document.after(at).min(end);
                let start = rich.layout.lines[index].start;
                let places = rich.places(index);
                let right = places[(next - start).min(places.len() - 1)];
                match across {
                    point::RIGHT => right - left,
                    _ => (right - left) / 2,
                }
            }
        };
        let line = &rich.layout.lines[rich.layout.line_of(at, false)];
        let down = match kind & point::BASELINE {
            point::BASELINE => line.ascent,
            point::BOTTOM => line.height,
            _ => 0,
        };
        let mut place = Point {
            x: origin.x + left + wide,
            y: origin.y + line.top + down,
        };
        let area = rich.area();
        let is_seen = (area.left..=area.right).contains(&place.x)
            && (area.top..=area.bottom).contains(&place.y);
        if !is_seen && kind & point::MAY_BE_OUT == 0 {
            return S_FALSE;
        }
        if kind & point::IN_WINDOW == 0 {
            let corner = corner(rich);
            place.x += corner.x;
            place.y += corner.y;
        }
        unsafe {
            tell(x, place.x);
            tell(y, place.y);
        }
        S_OK
    })
}

/// The position at a point of the screen.
pub fn at_screen(rich: &mut Rich, x: i32, y: i32) -> usize {
    let corner = corner(rich);
    rich.at_point(x - corner.x, y - corner.y).0
}

extern "system" fn set_point(this: u64, x: i32, y: i32, kind: i32, extend: i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let at = match kind & point::IN_WINDOW {
            0 => at_screen(rich, x, y),
            _ => rich.at_point(x, y).0,
        };
        let (from, to) = span.get(rich);
        let (from, to) = match extend {
            0 => (at, at),
            _ if at < from => (at, to),
            _ if at > to => (from, at),
            _ if kind & point::AT_START != 0 => (at, to),
            _ => (from, at),
        };
        span.set(rich, from, to);
        S_OK
    })
}

extern "system" fn scroll_into_view(this: u64, value: i32) -> i32 {
    if value & !(point::AT_START | point::MAY_BE_OUT) != 0 {
        return E_INVALIDARG;
    }
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        rich.show_place(if value & point::AT_START != 0 {
            from
        } else {
            to
        });
        S_OK
    })
}

unsafe extern "system" fn embedded(this: u64, target: *mut u64) -> i32 {
    span(this).model.with(|_| {
        unsafe { *target = 0 };
        S_FALSE
    })
}

// The selection.

mod flag {
    pub const START_ACTIVE: i32 = 1;
    pub const AT_LINE_END: i32 = 2;
    pub const OVERWRITES: i32 = 4;
    pub const ACTIVE: i32 = 8;
    /// What is typed removes the selection. Here, always.
    pub const REPLACES: i32 = 16;
}

unsafe extern "system" fn flags(this: u64, target: *mut i32) -> i32 {
    span(this).model.with(|rich| {
        let mut flags = flag::REPLACES;
        for (flag, is) in [
            (flag::START_ACTIVE, rich.caret <= rich.anchor),
            (flag::AT_LINE_END, rich.at_end),
            (flag::OVERWRITES, rich.overwrites),
            (flag::ACTIVE, rich.has_focus),
        ] {
            flags |= if is { flag } else { 0 };
        }
        unsafe { *target = flags };
        S_OK
    })
}

extern "system" fn set_flags(this: u64, flags: i32) -> i32 {
    span(this).model.with(|rich| {
        let (from, to) = rich.range();
        match flags & flag::START_ACTIVE {
            0 => rich.select(from, to),
            _ => rich.select(to, from),
        }
        rich.overwrites = flags & flag::OVERWRITES != 0;
        S_OK
    })
}

unsafe extern "system" fn kind(this: u64, target: *mut i32) -> i32 {
    const PLACE: i32 = 1;
    const TEXT: i32 = 2;
    span(this).model.with(|rich| {
        unsafe { *target = if rich.is_empty() { PLACE } else { TEXT } };
        S_OK
    })
}

/// Which key does the job of each unit, and whether it goes with Control.
type Keys = &'static [(i32, u64, bool)];

unsafe fn travel(
    this: u64,
    (unit, count, extend): (i32, i32, i32),
    target: *mut i32,
    keys: (Keys, Keys),
) -> i32 {
    unsafe { tell(target, 0) };
    // Backwards it is the other key.
    let known = if count < 0 { keys.1 } else { keys.0 };
    let Some(&(_, code, control)) = known.iter().find(|key| key.0 == unit) else {
        return E_INVALIDARG;
    };
    span(this).model.with(|rich| {
        let is_down = matches!(code, key::DOWN | key::PAGE_DOWN);
        let mut moved = 0;
        if unit == unit::WINDOW {
            // To the edge of what is visible, whatever is requested.
            let old = (rich.anchor, rich.caret);
            let (first, last) = seen(rich);
            let most = rich.document.length() + (extend != 0) as usize;
            let at = if is_down { last.min(most) } else { first };
            rich.select(if extend != 0 { rich.anchor } else { at }, at);
            rich.todo.show = true;
            moved = ((rich.anchor, rich.caret) != old) as i32;
        } else {
            let (from, to) = rich.range();
            if control && extend == 0 && count != 0 && matches!(code, key::LEFT | key::RIGHT) {
                // From the edge on that side, and not from the other as with the keyboard.
                let at = if code == key::LEFT { from } else { to };
                rich.select(at, at);
            }
            for _ in 0..count.unsigned_abs() {
                let old = (rich.anchor, rich.caret);
                rich.travel(code, extend != 0, control);
                if (rich.anchor, rich.caret) == old {
                    break;
                }
                moved += 1;
            }
        }
        let moved = if count < 0 { -moved } else { moved };
        unsafe { answer(target, Ok(moved)) }
    })
}

const LEFT: Keys = &[
    (unit::CHARACTER, key::LEFT, false),
    (unit::WORD, key::LEFT, true),
];
const RIGHT: Keys = &[
    (unit::CHARACTER, key::RIGHT, false),
    (unit::WORD, key::RIGHT, true),
];
const UP: Keys = &[
    (unit::LINE, key::UP, false),
    (unit::PARAGRAPH, key::UP, true),
    (unit::SCREEN, key::PAGE_UP, false),
    (unit::WINDOW, key::PAGE_UP, false),
];
const DOWN: Keys = &[
    (unit::LINE, key::DOWN, false),
    (unit::PARAGRAPH, key::DOWN, true),
    (unit::SCREEN, key::PAGE_DOWN, false),
    (unit::WINDOW, key::PAGE_DOWN, false),
];

macro_rules! travelers {
    ($($name:ident: $ahead:ident, $back:ident;)*) => { $(
        unsafe extern "system" fn $name(
            this: u64,
            unit: i32,
            count: i32,
            extend: i32,
            target: *mut i32,
        ) -> i32 {
            unsafe { travel(this, (unit, count, extend), target, ($ahead, $back)) }
        }
    )* };
}
travelers! {
    move_left: LEFT, RIGHT;
    move_right: RIGHT, LEFT;
    move_up: UP, DOWN;
    move_down: DOWN, UP;
}

/// `HomeKey` and `EndKey`. They say how many characters they have moved.
unsafe fn edge(this: u64, code: u64, unit: i32, extend: i32, target: *mut i32) -> i32 {
    unsafe { tell(target, 0) };
    let control = match unit {
        unit::LINE => false,
        unit::STORY => true,
        _ => return E_INVALIDARG,
    };
    span(this).model.with(|rich| {
        let old = rich.caret as i32;
        rich.travel(code, extend != 0, control);
        unsafe { answer(target, Ok(rich.caret as i32 - old)) }
    })
}

unsafe extern "system" fn home(this: u64, unit: i32, extend: i32, target: *mut i32) -> i32 {
    unsafe { edge(this, key::HOME, unit, extend, target) }
}

unsafe extern "system" fn end_key(this: u64, unit: i32, extend: i32, target: *mut i32) -> i32 {
    unsafe { edge(this, key::END, unit, extend, target) }
}

/// Types as with the keyboard: the caret ends up behind.
unsafe extern "system" fn type_text(this: u64, text: u64) -> i32 {
    let text = unsafe { dispatch::units(text) };
    let span = span(this);
    span.change(|rich, (from, mut to)| {
        let text = clean(&text, rich.is_multiline);
        if rich.overwrites && from == to {
            // To the end of the paragraph.
            let ahead = rich.document.text()[to..].iter().take(text.len());
            to += ahead
                .take_while(|&&unit| unit != crate::document::END)
                .count();
        }
        let from = from.min(rich.document.length());
        let letter = rich.typing_letter();
        let end = rich.put_letters(from, to, text, letter);
        rich.select(end, end);
        rich.todo.show = true;
        S_OK
    })
}

/// Both tables start the same.
macro_rules! table {
    ($names:ty $(, $more:ident)*) => {
        Table([
            query_interface as *const (),
            Held::add_reference as *const (),
            Held::release as *const (),
            dispatch::count as *const (),
            dispatch::information as *const (),
            dispatch::ids::<$names> as *const (),
            dispatch::invoke::<$names> as *const (),
            text as *const (),
            set_text as *const (),
            char as *const (),
            set_char as *const (),
            duplicate as *const (),
            // `GetFormattedText` also gives an identical range.
            duplicate as *const (),
            set_formatted as *const (),
            start as *const (),
            set_start as *const (),
            end as *const (),
            set_end as *const (),
            font as *const (),
            set_font as *const (),
            paragraph as *const (),
            set_paragraph as *const (),
            story_length as *const (),
            story_type as *const (),
            collapse as *const (),
            expand as *const (),
            index as *const (),
            set_index as *const (),
            set_range as *const (),
            in_range as *const (),
            in_story as *const (),
            is_equal as *const (),
            select as *const (),
            start_of as *const (),
            end_of as *const (),
            move_by as *const (),
            move_start as *const (),
            move_end as *const (),
            move_while as *const (),
            move_start_while as *const (),
            move_end_while as *const (),
            move_until as *const (),
            move_start_until as *const (),
            move_end_until as *const (),
            find_text as *const (),
            find_text_start as *const (),
            find_text_end as *const (),
            delete as *const (),
            cut as *const (),
            copy as *const (),
            paste as *const (),
            can_paste as *const (),
            can_edit as *const (),
            change_case as *const (),
            get_point as *const (),
            set_point as *const (),
            scroll_into_view as *const (),
            embedded as *const (),
            $($more as *const (),)*
            // `ITextRange2`.
            second::signed_length as *const (),
            second::absent as *const (),
            second::absent as *const (),
            second::count as *const (),
            duplicate as *const (),
            font as *const (),
            set_font as *const (),
            duplicate as *const (),
            set_formatted as *const (),
            second::gravity as *const (),
            second::set_gravity as *const (),
            paragraph as *const (),
            set_paragraph as *const (),
            second::missing as *const (),
            second::paragraph_start as *const (),
            second::absent as *const (),
            second::address as *const (),
            second::set_address as *const (),
            second::absent as *const (),
            second::absent as *const (),
            second::absent as *const (),
            second::find as *const (),
            second::char_at as *const (),
            second::absent as *const (),
            second::missing as *const (),
            second::property as *const (),
            second::rectangle as *const (),
            second::subrange as *const (),
            second::text_with as *const (),
            second::from_number as *const (),
            second::absent as *const (),
            second::absent as *const (),
            second::absent as *const (),
            second::absent as *const (),
            second::absent as *const (),
            second::set_text_with as *const (),
            second::to_number as *const (),
            second::absent as *const (),
            second::absent as *const (),
            second::absent as *const (),
        ])
    };
}

use second::{absent, range_flags};

/// It also carries the functions of the selection, which in a loose range say no.
static RANGE_TABLE: Table<108> = table!(
    dispatch::RangeNames,
    range_flags,
    absent,
    absent,
    absent,
    absent,
    absent,
    absent,
    absent,
    absent,
    absent
);
static SELECTION_TABLE: Table<108> = table!(
    dispatch::SelectionNames,
    flags,
    set_flags,
    kind,
    move_left,
    move_right,
    move_up,
    move_down,
    home,
    end_key,
    type_text
);
