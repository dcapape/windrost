//! What `ITextRange2` adds to a range. Neither tables, nor images, nor formulas are implemented in
//! the control, so whatever concerns them says no.

use super::*;
use crate::clipboard::Taken;
use crate::format::effect;
use crate::layout::number_text;

lazy! { c"oleaut32.dll":
    fn SysAllocStringByteLen(bytes: *const u8, count: u32) -> u64;
    fn SysStringByteLen(text: u64) -> u32;
}
lazy! { c"kernel32.dll":
    fn LCIDToLocaleName(id: u32, name: *mut u16, count: i32, flags: u32) -> i32;
}

/// How the text is read or written.
mod how {
    pub const CRLF: i32 = 0x2;
    pub const ALLOW_LAST: i32 = 0x8;
    pub const UNLINK: i32 = 0x8;
    pub const UNHIDE: i32 = 0x10;
    pub const NO_HIDDEN: i32 = 0x20;
    pub const CHECK_LIMIT: i32 = 0x20;
    pub const NUMBERS: i32 = 0x40;
    pub const LANGUAGE: i32 = 0x1000;
    pub const RTF: i32 = 0x2000;
}

pub extern "system" fn absent(_: u64) -> i32 {
    E_NOTIMPL
}

/// There is none of that in the range.
pub extern "system" fn missing(_: u64) -> i32 {
    E_FAIL
}

/// A loose range always grows from the start, and what is typed in it replaces it.
pub unsafe extern "system" fn range_flags(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = flag::START_ACTIVE | flag::REPLACES };
    S_OK
}

/// Its length, negative if it grows from the start.
pub unsafe extern "system" fn signed_length(this: u64, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let length = (to - from) as i32;
        let is_ahead = span.place.is_none() && rich.caret > rich.anchor;
        unsafe { *target = if is_ahead { length } else { -length } };
        S_OK
    })
}

/// How many separate ranges it is made of: always one.
pub unsafe extern "system" fn count(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = 1 };
    S_OK
}

pub unsafe extern "system" fn subrange(this: u64, index: i32, from: *mut i32, to: *mut i32) -> i32 {
    if index != 0 {
        return E_FAIL;
    }
    let span = span(this);
    span.model.with(|rich| {
        let (start, end) = span.get(rich);
        unsafe {
            tell(from, start as i32);
            tell(to, end as i32);
        }
        S_OK
    })
}

fn gravity_of(span: &Span) -> &Cell<i32> {
    match &span.place {
        Some(place) => &place.gravity,
        None => &span.model.gravity,
    }
}

pub unsafe extern "system" fn gravity(this: u64, target: *mut i32) -> i32 {
    unsafe { *target = gravity_of(span(this)).get() };
    S_OK
}

/// It is only stored: in Windows it does not change which way the range goes either.
pub extern "system" fn set_gravity(this: u64, value: i32) -> i32 {
    const OUTSIDE: i32 = 4;
    if !(0..=OUTSIDE).contains(&value) {
        return E_INVALIDARG;
    }
    gravity_of(span(this)).set(if value == OUTSIDE { 0 } else { value });
    S_OK
}

pub unsafe extern "system" fn paragraph_start(this: u64, target: *mut i32) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let document = &rich.document;
        let index = document.paragraph_of(span.get(rich).0);
        unsafe { *target = document.paragraph_start(index) as i32 };
        S_OK
    })
}

/// A character, counted from the end of the range.
pub unsafe extern "system" fn char_at(this: u64, target: *mut i32, offset: i32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let span = span(this);
    span.model.with(|rich| {
        let at = span.get(rich).1 as i64 + offset as i64;
        let text = rich.document.text();
        let ahead = usize::try_from(at).ok().and_then(|at| text.get(at..));
        let units = ahead.unwrap_or(&[]).iter().copied().take(2);
        let letter = char::decode_utf16(units).next();
        unsafe {
            *target = match &letter {
                Some(Ok(letter)) => *letter as i32,
                Some(Err(half)) => half.unpaired_surrogate() as i32,
                None => 0,
            };
        }
        done(letter.is_some())
    })
}

pub unsafe extern "system" fn property(_: u64, _kind: i32, target: *mut i32) -> i32 {
    unsafe { tell(target, 0) };
    E_NOTIMPL
}

/// The rectangle that contains all of it.
pub unsafe extern "system" fn rectangle(
    this: u64,
    kind: i32,
    left: *mut i32,
    top: *mut i32,
    right: *mut i32,
    bottom: *mut i32,
    hit: *mut i32,
) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let (from, to) = span.get(rich);
        let first = rich.layout.line_of(from, false);
        let last = rich.layout.line_of(to, from < to);
        let mut sides = (i32::MAX, i32::MIN);
        for index in first..=last {
            let line = &rich.layout.lines[index];
            let (first, end) = (from.max(line.start), to.min(line.end));
            let start = rich.x_of(first, false);
            let end = rich.x_of(end, index < last || from < to);
            sides = (sides.0.min(start), sides.1.max(end));
        }
        let (high, low) = (&rich.layout.lines[first], &rich.layout.lines[last]);
        let origin = rich.origin();
        let corner = match kind & point::IN_WINDOW {
            0 => corner(rich),
            _ => Point::default(),
        };
        let (x, y) = (origin.x + corner.x, origin.y + corner.y);
        unsafe {
            tell(left, x + sides.0);
            tell(right, x + sides.1);
            tell(top, y + high.top);
            tell(bottom, y + low.top + low.height);
            tell(hit, 0);
        }
        S_OK
    })
}

/// Searches for what another range says.
pub unsafe extern "system" fn find(
    this: u64,
    wanted: u64,
    count: i32,
    flags: i32,
    target: *mut i32,
) -> i32 {
    let Some(wanted) = (unsafe { other(wanted) }) else {
        return E_INVALIDARG;
    };
    let mut text = Vec::new();
    let result = wanted.model.with(|rich| {
        let (from, to) = wanted.get(rich);
        text = rich.document.text()[from..to].to_vec();
        S_OK
    });
    if result != S_OK || count == 0 {
        unsafe { tell(target, 0) };
        return result;
    }
    unsafe { find_units(this, &text, count, flags, target, Side::Both) }
}

// The text.

/// The name of a language, with its zero.
fn language_name(id: u32) -> Vec<u16> {
    const LONGEST: usize = 85;
    const USER_DEFAULT: u32 = 0x400;
    let mut name = [0; LONGEST];
    let id = if id == 0 { USER_DEFAULT } else { id };
    // SAFETY: the place has the stated size.
    let count = unsafe { LCIDToLocaleName(id, name.as_mut_ptr(), LONGEST as i32, 0) };
    name[..count.max(0) as usize].to_vec()
}

/// A text for the program with what is between two positions.
fn read(rich: &Rich, (from, to): (usize, usize), flags: i32) -> u64 {
    let document = &rich.document;
    if flags & how::LANGUAGE != 0 {
        return dispatch::text(&language_name(document.letter(from).language));
    }
    if flags & how::RTF != 0 {
        let data = crate::rtf::write::write(rich, from, to);
        // SAFETY: they are valid during the call.
        return unsafe { SysAllocStringByteLen(data.as_ptr(), data.len() as u32) };
    }
    let is_crlf = flags & how::CRLF != 0;
    let to = match is_crlf && flags & how::ALLOW_LAST == 0 {
        // The last paragraph end is put in by the control.
        true => to.min(document.length()).max(from),
        false => to,
    };
    let mut text = Vec::with_capacity(to - from);
    for (from, to, letter) in document.letters(from, to) {
        if flags & how::NO_HIDDEN != 0 && letter.has(effect::HIDDEN) {
            continue;
        }
        for at in from..to {
            let index = document.paragraph_of(at);
            let has_number = flags & how::NUMBERS != 0
                && document.paragraph_start(index) == at
                && document.paragraph(index).numbering != 0;
            if has_number {
                text.extend(number_text(document, index));
                text.push(b'\t' as u16);
            }
            let unit = document.text()[at];
            text.push(unit);
            if is_crlf && unit == crate::document::END {
                text.push(b'\n' as u16);
            }
        }
    }
    dispatch::text(&text)
}

/// The text given by the program, which in RTF may come with one character per byte.
unsafe fn rtf_bytes(text: u64) -> Vec<u8> {
    if text == 0 {
        return Vec::new();
    }
    let data = unsafe {
        let count = SysStringByteLen(text) as usize;
        core::slice::from_raw_parts(text as *const u8, count)
    };
    if crate::rtf::is_rtf(data) {
        return data.to_vec();
    }
    let units = unsafe { dispatch::units(text) };
    units.into_iter().map(|unit| unit as u8).collect()
}

pub fn read_span(span: &Span, flags: i32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    span.model.with(|rich| {
        // SAFETY: the destination belongs to the program.
        unsafe { *target = read(rich, span.get(rich), flags) };
        S_OK
    })
}

pub unsafe fn write_span(span: &Span, flags: i32, text: u64) -> i32 {
    if flags & how::RTF != 0 {
        let data = unsafe { rtf_bytes(text) };
        return span.change(|rich, (from, to)| {
            let Some(Taken::Piece(piece)) = rich.prepared(Some(data), None) else {
                return E_INVALIDARG;
            };
            let from = from.min(rich.document.length());
            let end = rich.put_piece(Kind::Other, from, to, piece);
            span.set(rich, from, end);
            S_OK
        });
    }
    let given = unsafe { dispatch::units(text) };
    span.change(|rich, (from, to)| {
        let text = clean(&given, rich.is_multiline);
        let is_same = text.len() == given.len();
        let from = from.min(rich.document.length());
        let left = rich.document.length() - (to.min(rich.document.length()) - from);
        if flags & how::CHECK_LIMIT != 0 && left + text.len() > rich.limit {
            return S_FALSE;
        }
        let mut letter = span.letter(rich);
        if flags & how::UNHIDE != 0 {
            letter.set(effect::HIDDEN, false);
        }
        if flags & how::UNLINK != 0 {
            letter.set(effect::LINK | effect::FIXED_LINK, false);
        }
        let end = rich.put_letters(from, to, text, letter);
        span.set(rich, from, end);
        done(is_same)
    })
}

pub unsafe extern "system" fn text_with(this: u64, flags: i32, target: *mut u64) -> i32 {
    read_span(span(this), flags, target)
}

pub unsafe extern "system" fn set_text_with(this: u64, flags: i32, text: u64) -> i32 {
    unsafe { write_span(span(this), flags, text) }
}

/// The number that ends where the range does, or that is the range, becomes the character with that
/// number.
pub extern "system" fn from_number(this: u64) -> i32 {
    const MOST_DIGITS: usize = 6;
    let span = span(this);
    span.change(|rich, (from, to)| {
        let to = to.min(rich.document.length());
        let text = rich.document.text();
        let digit = |unit: u16| char::from_u32(unit as u32).and_then(|unit| unit.to_digit(16));
        let least = if from < to { from } else { 0 };
        let mut start = to;
        let mut value = 0;
        while start > least && to - start < MOST_DIGITS {
            let Some(next) = digit(text[start - 1]) else {
                break;
            };
            value |= next << (4 * (to - start));
            start -= 1;
        }
        let Some(letter) = char::from_u32(value).filter(|&letter| letter != '\0') else {
            return S_FALSE;
        };
        if start >= 2 && text[start - 1] == b'+' as u16 && matches!(text[start - 2], 0x55 | 0x75) {
            start -= 2;
        }
        let mut units = [0; 2];
        let units = letter.encode_utf16(&mut units).to_vec();
        let format = rich.document.letter(start);
        let end = rich.put_letters(start, to, units, format);
        span.set(rich, end, end);
        S_OK
    })
}

/// The character that ends where the range does becomes its number.
pub extern "system" fn to_number(this: u64) -> i32 {
    let span = span(this);
    span.change(|rich, (_, to)| {
        let to = to.min(rich.document.length());
        if to == 0 {
            return S_FALSE;
        }
        let start = rich.document.before(to);
        let units = rich.document.text()[start..to].iter().copied();
        let Some(Ok(letter)) = char::decode_utf16(units).next() else {
            return S_FALSE;
        };
        let number = alloc::format!("{:02X}", letter as u32);
        let format = rich.document.letter(start);
        let end = rich.put_letters(start, to, number.encode_utf16().collect(), format);
        span.set(rich, start, end);
        S_OK
    })
}

// Links with their address kept apart: before what is visible goes a hidden command.

const QUOTE: u16 = b'"' as u16;

/// From where to where the link at a position goes, and where the visible part starts.
fn link_at(rich: &Rich, at: usize) -> Option<(usize, usize, usize)> {
    let document = &rich.document;
    let is_link = |at: usize| document.letter(at).has(effect::FIXED_LINK);
    if !is_link(at) {
        return None;
    }
    let mut start = at;
    // A command after what is visible belongs to another link.
    while start > 0
        && is_link(start - 1)
        && (document.is_hidden(start - 1) || !document.is_hidden(start))
    {
        start -= 1;
    }
    let mut seen = start;
    while seen < document.length() && is_link(seen) && document.is_hidden(seen) {
        seen += 1;
    }
    let mut end = seen;
    while end < document.length() && is_link(end) && !document.is_hidden(end) {
        end += 1;
    }
    Some((start, seen, end))
}

/// The address, in quotes.
pub unsafe extern "system" fn address(this: u64, target: *mut u64) -> i32 {
    let span = span(this);
    span.model.with(|rich| {
        let text = link_at(rich, span.get(rich).0).and_then(|(start, seen, _)| {
            let order = &rich.document.text()[start..seen];
            let first = order.iter().position(|&unit| unit == QUOTE)?;
            Some(dispatch::text(&order[first..]))
        });
        // SAFETY: the destination belongs to the program.
        unsafe { *target = text.unwrap_or(0) };
        done(text.is_some())
    })
}

pub unsafe extern "system" fn set_address(this: u64, text: u64) -> i32 {
    const LINK: u32 = effect::LINK | effect::FIXED_LINK;
    let address = unsafe { dispatch::units(text) };
    let is_quoted =
        address.len() > 2 && address.first() == Some(&QUOTE) && address.last() == Some(&QUOTE);
    if !address.is_empty() && !is_quoted {
        return E_INVALIDARG;
    }
    let span = span(this);
    span.change(|rich, (from, to)| {
        let (mut from, mut to) = (from, to.min(rich.document.length()));
        if from >= to || rich.is_plain {
            return E_INVALIDARG;
        }
        rich.history.start_group();
        if let Some((start, seen, end)) = link_at(rich, from) {
            // Any existing one is removed.
            rich.format_letters(seen, end, |letter: &mut Letter| letter.set(LINK, false));
            let letter = rich.document.letter(start);
            rich.put_letters(start, seen, Vec::new(), letter);
            let moved = |at: usize| if at < seen { start } else { at + start - seen };
            (from, to) = (moved(from), moved(to));
        }
        if !address.is_empty() && from < to {
            let mut letter = rich.document.letter(from);
            letter.set(LINK, true);
            rich.format_letters(from, to, |letter: &mut Letter| letter.set(LINK, true));
            letter.set(effect::HIDDEN, true);
            let mut order: Vec<u16> = "HYPERLINK ".encode_utf16().collect();
            order.extend(&address);
            to += order.len();
            rich.put_letters(from, from, order, letter);
        }
        rich.history.end_group();
        span.set(rich, from, to);
        S_OK
    })
}
