//! The text analyzer (`IDWriteTextAnalyzer2`), for programs that lay out the glyphs themselves:
//! which script each piece is, which way it goes, where it breaks, which glyphs it gets and how far
//! they advance.

use crate::features;
use crate::fonts::Font;
use crate::numbers::{self, Numbers};
use crate::object::{Object, Table, method, query};
use crate::raster::SAME;
use crate::shape::{self, Kind, Shape, Way, is_own, whole};
use crate::simple::Judge;
use crate::stretch;
use crate::upright::{Follower, Turn};
use crate::{E_INVALIDARG, NO_ROOM, Reference, S_OK, face, format, scripts, text};
use alloc::vec::Vec;
use core::ops::Range;
use core::{ptr, slice};
use harfrust::Feature;
use unicode_script::{Script, UnicodeScript};

const ANALYZERS: [u128; 3] = [
    0xB7E6163E_7F46_43B4_84B3_E4E6249C365D,
    0x80DAD800_E21F_4E83_96CE_BFCCE500DB7C,
    0x553A9FF3_5693_4DF7_B52B_74806F7F2EB9,
];

type Analyzer = Object<()>;

static TABLE: Table<22> = Table([
    query_analyzer as *const (),
    Analyzer::add_reference as *const (),
    Analyzer::release as *const (),
    script_runs as *const (),
    level_runs as *const (),
    number_runs as *const (),
    breakpoints as *const (),
    glyphs as *const (),
    placements as *const (),
    gdi_placements as *const (),
    // IDWriteTextAnalyzer1
    stretch::spacing as *const (),
    baseline as *const (),
    orientation as *const (),
    turned as *const (),
    script_properties as *const (),
    complexity as *const (),
    stretch::opportunities as *const (),
    stretch::justify as *const (),
    stretch::justified as *const (),
    // IDWriteTextAnalyzer2
    turned_around as *const (),
    feature_tags as *const (),
    applies as *const (),
]);

pub unsafe extern "system" fn create(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = Analyzer::create(&TABLE, ()) };
    S_OK
}

unsafe extern "system" fn query_analyzer(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &ANALYZERS) }
}

// --- The program gives the text, in pieces ---

const TEXT_AT: usize = 3;
const DIRECTION: usize = 5;
const LOCALE_AT: usize = 6;
const NUMBERS_AT: usize = 7;
const ORIENTATION_AT: usize = 8;

/// `IDWriteTextAnalysisSource`.
pub unsafe fn read(source: u64, start: u32, length: u32) -> Result<Vec<u16>, i32> {
    type Read = unsafe extern "system" fn(u64, u32, *mut *const u16, *mut u32) -> i32;
    if source == 0 || start.checked_add(length).is_none() {
        return Err(E_INVALIDARG);
    }
    let mut text = Vec::new();
    while (text.len() as u32) < length {
        let (mut part, mut count) = (ptr::null(), 0);
        let at = start + text.len() as u32;
        let status = unsafe { method::<Read>(source, TEXT_AT)(source, at, &mut part, &mut count) };
        if status < 0 {
            return Err(status);
        }
        if part.is_null() || count == 0 {
            return Err(E_INVALIDARG);
        }
        let count = count.min(length - text.len() as u32);
        text.extend_from_slice(unsafe { slice::from_raw_parts(part, count as usize) });
    }
    Ok(text)
}

/// The language of the text at that place.
pub unsafe fn locale(source: u64, at: u32) -> alloc::string::String {
    type Ask = unsafe extern "system" fn(u64, u32, *mut u32, *mut *const u16) -> i32;
    let (mut count, mut name) = (0, ptr::null());
    unsafe {
        match method::<Ask>(source, LOCALE_AT)(source, at, &mut count, &mut name) < 0 {
            true => alloc::string::String::new(),
            false => text::read(name),
        }
    }
}

unsafe fn is_backwards(source: u64) -> bool {
    const RIGHT_TO_LEFT: u32 = 1;
    type Ask = unsafe extern "system" fn(u64) -> u32;
    unsafe { method::<Ask>(source, DIRECTION)(source) == RIGHT_TO_LEFT }
}

/// Each character, with where it starts and what it takes up.
fn characters(text: &[u16]) -> impl Iterator<Item = (char, usize, usize)> {
    let mut at = 0;
    char::decode_utf16(text.iter().copied()).map(move |c| {
        let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
        let start = at;
        at += c.len_utf16();
        (c, start, c.len_utf16())
    })
}

/// Joins consecutive ones that are equal.
fn joined<T: PartialEq>(parts: impl Iterator<Item = (T, usize)>) -> Vec<(T, Range<usize>)> {
    let mut found: Vec<(T, Range<usize>)> = Vec::new();
    let mut at = 0;
    for (what, length) in parts {
        let end = at + length;
        match found.last_mut() {
            Some((last, range)) if *last == what => range.end = end,
            _ => found.push((what, at..end)),
        }
        at = end;
    }
    found
}

// --- Escrituras ---

/// `DWRITE_SCRIPT_ANALYSIS`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Analysis {
    script: u16,
    /// Whether its glyphs are not seen.
    shapes: u32,
}

const NOT_SEEN: u32 = 1;

impl Analysis {
    pub fn script(self) -> Script {
        scripts::script(self.script)
    }
}

unsafe extern "system" fn script_runs(
    _: u64,
    source: u64,
    start: u32,
    length: u32,
    sink: u64,
) -> i32 {
    type Tell = unsafe extern "system" fn(u64, u32, u32, *const Analysis) -> i32;
    let text = match unsafe { read(source, start, length) } {
        Ok(text) => text,
        Err(status) => return status,
    };
    let own = |c: char| Some(c.script()).filter(|&script| is_own(script));
    let mut last = characters(&text)
        .find_map(|(c, ..)| own(c))
        .map_or(0, scripts::number);
    let parts = characters(&text).map(|(c, _, length)| {
        if shape::kind(c as u32) != Kind::Glyph {
            let hidden = Analysis {
                script: scripts::HIDDEN,
                shapes: NOT_SEEN,
            };
            return (hidden, length);
        }
        last = own(c).map_or(last, scripts::number);
        let seen = Analysis {
            script: last,
            shapes: 0,
        };
        (seen, length)
    });
    for (found, range) in joined(parts) {
        let (at, length) = (start + range.start as u32, range.len() as u32);
        let status = unsafe { method::<Tell>(sink, 3)(sink, at, length, &found) };
        if status < 0 {
            return status;
        }
    }
    S_OK
}

unsafe extern "system" fn script_properties(
    _: u64,
    analysis: Analysis,
    target: *mut scripts::Properties,
) -> i32 {
    unsafe { target.write(scripts::properties(analysis.script)) };
    S_OK
}

// --- Sentidos ---

/// The levels requested by the characters that change the direction, not counting that of each
/// letter.
fn explicit(text: &[u16], base: u8) -> impl Iterator<Item = u8> {
    const MOST: u8 = 125;
    let mut levels = alloc::vec![base];
    characters(text).flat_map(move |(c, _, length)| {
        let last = levels.last().copied().unwrap_or(base);
        match c {
            '\u{202A}' | '\u{202D}' if last < MOST => levels.push((last + 2) & !1),
            '\u{202B}' | '\u{202E}' if last < MOST => levels.push((last + 1) | 1),
            '\u{202C}' if levels.len() > 1 => _ = levels.pop(),
            _ => {}
        }
        // The closing one still belongs to the level it closes.
        let own = levels.last().copied().unwrap_or(base).max(last);
        core::iter::repeat_n(own, length)
    })
}

unsafe extern "system" fn level_runs(
    _: u64,
    source: u64,
    start: u32,
    length: u32,
    sink: u64,
) -> i32 {
    type Tell = unsafe extern "system" fn(u64, u32, u32, u8, u8) -> i32;
    let text = match unsafe { read(source, start, length) } {
        Ok(text) => text,
        Err(status) => return status,
    };
    let base = unsafe { is_backwards(source) } as u8;
    let levels = shape::levels(&text, base);
    let parts = explicit(&text, base).zip(levels).map(|both| (both, 1));
    for ((explicit, level), range) in joined(parts) {
        let (at, length) = (start + range.start as u32, range.len() as u32);
        let status = unsafe { method::<Tell>(sink, 5)(sink, at, length, explicit, level) };
        if status < 0 {
            return status;
        }
    }
    S_OK
}

// --- Cortes ---

unsafe extern "system" fn breakpoints(
    _: u64,
    source: u64,
    start: u32,
    length: u32,
    sink: u64,
) -> i32 {
    type Tell = unsafe extern "system" fn(u64, u32, u32, *const u8) -> i32;
    const CAN: u8 = 1;
    const MAY_NOT: u8 = 2;
    const MUST: u8 = 3;
    const SPACE: u8 = 1 << 4;
    const SOFT_HYPHEN: u8 = 1 << 5;
    let text = match unsafe { read(source, start, length) } {
        Ok(text) => text,
        Err(status) => return status,
    };
    if text.is_empty() {
        return S_OK;
    }
    let mut after: Vec<u8> = shape::breaks(&text)
        .into_iter()
        .map(|kind| match kind {
            0 => MAY_NOT,
            1 => CAN,
            _ => MUST,
        })
        .collect();
    // After the last one it is always possible, but only a line break makes it mandatory.
    let ends = |unit: &u16| shape::kind(*unit as u32) == Kind::Break;
    if let (Some(last), Some(unit)) = (after.last_mut(), text.last()) {
        *last = if ends(unit) { MUST } else { CAN };
    }
    let before = [MAY_NOT].into_iter().chain(after.iter().copied());
    let mut found: Vec<u8> = before
        .zip(&after)
        .map(|(before, after)| before | after << 2)
        .collect();
    for (c, at, _) in characters(&text) {
        found[at] |= match c {
            '\u{AD}' => SOFT_HYPHEN,
            c if c.is_whitespace() => SPACE,
            _ => 0,
        };
    }
    unsafe { method::<Tell>(sink, 4)(sink, start, found.len() as u32, found.as_ptr()) }
}

// --- Cifras ---

unsafe extern "system" fn number_runs(
    _: u64,
    source: u64,
    start: u32,
    length: u32,
    sink: u64,
) -> i32 {
    type Ask = unsafe extern "system" fn(u64, u32, *mut u32, *mut u64) -> i32;
    type Tell = unsafe extern "system" fn(u64, u32, u32, u64) -> i32;
    let text = match unsafe { read(source, start, length) } {
        Ok(text) => text,
        Err(status) => return status,
    };
    let mut at = 0;
    while at < text.len() {
        let (mut count, mut numbers) = (0, 0);
        let status = unsafe {
            method::<Ask>(source, NUMBERS_AT)(source, start + at as u32, &mut count, &mut numbers)
        };
        if status < 0 {
            return status;
        }
        let numbers = Reference(numbers);
        let end = match count {
            0 => text.len(),
            _ => text.len().min(at + count as usize),
        };
        let how = (*numbers != 0).then(|| unsafe { numbers::numbers(*numbers) });
        if let Some(how) = how.filter(|how| !how.is_none) {
            let is_arabic = |(c, ..): (char, usize, usize)| {
                let script = Some(c.script()).filter(|&script| is_own(script))?;
                Some(script == Script::Arabic)
            };
            let before = characters(&text[..at]).filter_map(is_arabic).last();
            let before = before.unwrap_or_else(|| unsafe { is_backwards(source) });
            for [from, length] in numbers::runs(&text[at..end], how.is_contextual, before) {
                let place = start + (at + from) as u32;
                let tell = unsafe { method::<Tell>(sink, 6) };
                let status = unsafe { tell(sink, place, length as u32, *numbers) };
                if status < 0 {
                    return status;
                }
            }
        }
        at = end;
    }
    S_OK
}

// --- Letras ---

/// `DWRITE_SHAPING_TEXT_PROPERTIES`: it can be split there without them changing.
const ALONE: u16 = 1;
/// `DWRITE_SHAPING_GLYPH_PROPERTIES`.
const BY_LETTER: u16 = 2;
const BY_SPACE: u16 = 4;
pub const STARTS: u16 = 1 << 4;
const DIACRITIC: u16 = 1 << 5;
const NO_WIDTH: u16 = 1 << 6;

/// Whether it takes up no room, so it is not spaced from anything either.
pub fn is_flat(properties: u16) -> bool {
    properties & (DIACRITIC | NO_WIDTH) != 0
}

/// `DWRITE_TYPOGRAPHIC_FEATURES`.
#[repr(C)]
struct Features {
    list: *const format::Feature,
    count: u32,
}

/// The features the program requests for each piece.
unsafe fn asked(lists: *const *const Features, lengths: *const u32, count: u32) -> Vec<Feature> {
    let mut found = Vec::new();
    if lists.is_null() || lengths.is_null() {
        return found;
    }
    let mut start = 0;
    for at in 0..count as usize {
        unsafe {
            let end = start + *lengths.add(at);
            if let Some(own) = (*lists.add(at)).as_ref().filter(|own| !own.list.is_null()) {
                let list = slice::from_raw_parts(own.list, own.count as usize);
                let range = start as usize..end as usize;
                found.extend(list.iter().map(|one| one.over(range.clone())));
            }
            start = end;
        }
    }
    found
}

struct Asked<'a> {
    text: &'a [u16],
    font: &'static Font,
    analysis: Analysis,
    is_backwards: bool,
    is_upright: bool,
    locale: alloc::string::String,
    numbers: Option<&'a Numbers>,
    features: Vec<Feature>,
}

impl Asked<'_> {
    fn advance(&self, glyph: u16) -> i32 {
        match self.is_upright {
            true => self.font.heights(glyph)[0],
            false => self.font.advance(glyph) as i32,
        }
    }

    fn shape(&self) -> Vec<Shape> {
        let space = self.font.glyph(' ' as u32);
        if self.analysis.shapes & NOT_SEEN != 0 {
            let hidden = |(_, at, _): (char, usize, usize)| Shape {
                id: space,
                cluster: at as u32,
                advance: 0,
                offset: [0; 2],
            };
            return characters(self.text).map(hidden).collect();
        }
        let text = characters(self.text).map(|(c, at, _)| {
            let c = self.numbers.map_or(c, |numbers| numbers.change(c));
            (c, at as u32)
        });
        let mut shaped = shape::shape(
            self.font,
            text,
            self.analysis.script(),
            match (self.is_upright, self.is_backwards) {
                (true, _) => Way::Down,
                (_, true) => Way::Left,
                _ => Way::Right,
            },
            &self.locale,
            &self.features,
        );
        // The hyphen that is only seen when breaking is always given: whoever does the layout will
        // say whether it is painted.
        for glyph in &mut shaped {
            if self.text.get(glyph.cluster as usize) == Some(&0xAD) {
                glyph.id = self.font.glyph(0xAD);
                glyph.advance = self.advance(glyph.id);
            }
        }
        shaped
    }
}

unsafe extern "system" fn glyphs(
    _: u64,
    text: *const u16,
    length: u32,
    face: u64,
    is_sideways: i32,
    is_backwards: i32,
    analysis: *const Analysis,
    locale: *const u16,
    numbers: u64,
    features: *const *const Features,
    lengths: *const u32,
    ranges: u32,
    room: u32,
    map: *mut u16,
    of_text: *mut u16,
    target: *mut u16,
    of_glyphs: *mut u16,
    count: *mut u32,
) -> i32 {
    unsafe {
        *count = 0;
        if face == 0 || analysis.is_null() || (text.is_null() && length != 0) {
            return E_INVALIDARG;
        }
        if length == 0 {
            return S_OK;
        }
        let asked = Asked {
            text: slice::from_raw_parts(text, length as usize),
            font: face::font_of(face),
            analysis: *analysis,
            is_backwards: is_backwards != 0,
            is_upright: is_sideways != 0,
            locale: text::read(locale),
            numbers: (numbers != 0).then(|| numbers::numbers(numbers)),
            features: asked(features, lengths, ranges),
        };
        let shaped = asked.shape();
        if shaped.len() > room as usize {
            return NO_ROOM;
        }
        *count = shaped.len() as u32;
        let marks = asked.font.face.tables().gdef;
        for (at, glyph) in shaped.iter().enumerate() {
            let is_first = at == 0 || shaped[at - 1].cluster != glyph.cluster;
            let rest = asked.text.get(glyph.cluster as usize..).unwrap_or_default();
            let c = characters(rest).next().map_or('\0', |(c, ..)| c);
            let class = marks.and_then(|own| own.glyph_class(ttf_parser::GlyphId(glyph.id)));
            let mut properties = if is_first { STARTS } else { 0 };
            properties |= match c {
                _ if glyph.advance == 0 && class == Some(ttf_parser::gdef::GlyphClass::Mark) => {
                    DIACRITIC
                }
                _ if glyph.advance == 0 && !is_own(c.script()) => NO_WIDTH,
                c if c.is_whitespace() => BY_SPACE,
                _ => BY_LETTER,
            };
            *target.add(at) = glyph.id;
            *of_glyphs.add(at) = properties;
        }
        // Each character goes with the last cluster that starts at it or before.
        let mut last = 0;
        for (at, &unit) in asked.text.iter().enumerate() {
            let starts = |glyph: &Shape| glyph.cluster as usize == at;
            last = shaped.iter().position(starts).unwrap_or(last);
            *map.add(at) = last as u16;
            let is_space = char::from_u32(unit as u32).is_some_and(char::is_whitespace);
            *of_text.add(at) = if is_space { ALONE } else { 0 };
        }
    }
    S_OK
}

/// How far each glyph advances. They are looked up again to know how much they move closer to each
/// other; one that the program has replaced with another advances by its own amount.
unsafe fn placed(
    asked: &Asked,
    given: &[u16],
    of_glyphs: *const u16,
    [size, density]: [f32; 2],
    advances: *mut f32,
    offsets: *mut [f32; 2],
) {
    let shaped = asked.shape();
    let is_like = shaped.len() == given.len();
    let scale = size / asked.font.units();
    let density = (density > 0.0).then_some(density);
    for (at, &glyph) in given.iter().enumerate() {
        let own = shaped.get(at).filter(|own| is_like && own.id == glyph);
        let (advance, offset) = match own {
            Some(own) => (own.advance, own.offset),
            None if is_flat(unsafe { *of_glyphs.add(at) }) => (0, [0; 2]),
            None => (asked.advance(glyph), [0; 2]),
        };
        // SAFETY: the caller gives room for all of them.
        unsafe {
            *advances.add(at) = whole(advance as f32 * scale, density);
            *offsets.add(at) = offset.map(|value| value as f32 * scale);
        }
    }
}

unsafe extern "system" fn placements(
    _: u64,
    text: *const u16,
    _map: *const u16,
    _of_text: *mut u16,
    length: u32,
    given: *const u16,
    of_glyphs: *const u16,
    count: u32,
    face: u64,
    size: f32,
    is_sideways: i32,
    is_backwards: i32,
    analysis: *const Analysis,
    locale: *const u16,
    features: *const *const Features,
    lengths: *const u32,
    ranges: u32,
    advances: *mut f32,
    offsets: *mut [f32; 2],
) -> i32 {
    unsafe {
        if face == 0 || analysis.is_null() {
            return E_INVALIDARG;
        }
        if count == 0 || length == 0 {
            return S_OK;
        }
        let asked = Asked {
            text: slice::from_raw_parts(text, length as usize),
            font: face::font_of(face),
            analysis: *analysis,
            is_backwards: is_backwards != 0,
            is_upright: is_sideways != 0,
            locale: text::read(locale),
            numbers: None,
            features: asked(features, lengths, ranges),
        };
        let given = slice::from_raw_parts(given, count as usize);
        placed(&asked, given, of_glyphs, [size, 0.0], advances, offsets);
    }
    S_OK
}

unsafe extern "system" fn gdi_placements(
    _: u64,
    text: *const u16,
    _map: *const u16,
    _of_text: *mut u16,
    length: u32,
    given: *const u16,
    of_glyphs: *const u16,
    count: u32,
    face: u64,
    size: f32,
    density: f32,
    _matrix: *const [f32; 6],
    _is_natural: i32,
    is_sideways: i32,
    is_backwards: i32,
    analysis: *const Analysis,
    locale: *const u16,
    features: *const *const Features,
    lengths: *const u32,
    ranges: u32,
    advances: *mut f32,
    offsets: *mut [f32; 2],
) -> i32 {
    unsafe {
        if face == 0 || analysis.is_null() || density <= 0.0 {
            return E_INVALIDARG;
        }
        if count == 0 || length == 0 {
            return S_OK;
        }
        let asked = Asked {
            text: slice::from_raw_parts(text, length as usize),
            font: face::font_of(face),
            analysis: *analysis,
            is_backwards: is_backwards != 0,
            is_upright: is_sideways != 0,
            locale: text::read(locale),
            numbers: None,
            features: asked(features, lengths, ranges),
        };
        let given = slice::from_raw_parts(given, count as usize);
        placed(&asked, given, of_glyphs, [size, density], advances, offsets);
    }
    S_OK
}

// --- The rest ---

/// What height each baseline is at, downwards from the usual one. No font here has it recorded, so
/// it is only computed if the program accepts it.
unsafe extern "system" fn baseline(
    _: u64,
    face: u64,
    which: u32,
    _is_vertical: i32,
    is_allowed: i32,
    _analysis: Analysis,
    _locale: *const u16,
    target: *mut i32,
    exists: *mut i32,
) -> i32 {
    unsafe {
        (*target, *exists) = (0, 0);
        if face == 0 || which > 8 {
            return E_INVALIDARG;
        }
        if is_allowed == 0 {
            return S_OK;
        }
        let font = face::font_of(face);
        let (ascent, descent, _) = font.line();
        let (ascent, descent) = (ascent as i32, descent as i32);
        let [capital, small] = [font.face.capital_height(), font.face.x_height()];
        *target = match which {
            // The middle one and the math one.
            2 | 3 => -(ascent - descent) / 2,
            // The one glyphs hang from.
            4 => -(capital.unwrap_or(0) as i32 + small.unwrap_or(0) as i32) / 2,
            // The very bottom one and the very top one.
            5 | 7 => descent,
            6 | 8 => -ascent,
            _ => 0,
        };
    }
    S_OK
}

/// A quarter turn for each `angle`, and another if the glyph is sideways.
fn turn(angle: u32, is_sideways: i32) -> Option<[f32; 4]> {
    let quarters = (angle + (is_sideways != 0) as u32) % 4;
    (angle < 4).then_some(match quarters {
        0 => [1.0, 0.0, 0.0, 1.0],
        1 => [0.0, 1.0, -1.0, 0.0],
        2 => [-1.0, 0.0, 0.0, -1.0],
        _ => [0.0, -1.0, 1.0, 0.0],
    })
}

unsafe extern "system" fn turned(
    this: u64,
    angle: u32,
    is_sideways: i32,
    target: *mut [f32; 6],
) -> i32 {
    unsafe { turned_around(this, angle, is_sideways, 0.0, 0.0, target) }
}

unsafe extern "system" fn turned_around(
    _: u64,
    angle: u32,
    is_sideways: i32,
    x: f32,
    y: f32,
    target: *mut [f32; 6],
) -> i32 {
    let Some([m11, m12, m21, m22]) = turn(angle, is_sideways) else {
        return E_INVALIDARG;
    };
    let mut matrix = SAME;
    matrix[..4].copy_from_slice(&[m11, m12, m21, m22]);
    matrix[4] = x - (x * m11 + y * m21);
    matrix[5] = y - (x * m12 + y * m22);
    unsafe { *target = matrix };
    S_OK
}

/// When writing from top to bottom, Asian letters go upright and the others sideways.
unsafe extern "system" fn orientation(
    _: u64,
    source: u64,
    start: u32,
    length: u32,
    sink: u64,
) -> i32 {
    type Ask = unsafe extern "system" fn(u64, u32, *mut u32, *mut u32, *mut u8) -> i32;
    type Tell = unsafe extern "system" fn(u64, u32, u32, u32, u8, i32, i32) -> i32;
    const STACKED: u32 = 1;
    let text = match unsafe { read(source, start, length) } {
        Ok(text) => text,
        Err(status) => return status,
    };
    let mut at = 0;
    while at < text.len() {
        let (mut count, mut how, mut level) = (0, 0, 0);
        let status = unsafe {
            let ask = method::<Ask>(source, ORIENTATION_AT);
            ask(source, start + at as u32, &mut count, &mut how, &mut level)
        };
        if status < 0 {
            return status;
        }
        let end = match count {
            0 => text.len(),
            _ => text.len().min(at + count as usize),
        };
        let mut follower = Follower::new(how == STACKED);
        let parts = characters(&text[at..end]).map(|(c, _, length)| (follower.next(c), length));
        for (is_upright, range) in joined(parts) {
            let Turn { angle, order, .. } = Turn::of(is_upright, level, how == STACKED);
            // Upright and stacked, it no longer goes backwards.
            let own = if is_upright { order } else { level };
            let place = start + (at + range.start) as u32;
            let status = unsafe {
                method::<Tell>(sink, 7)(
                    sink,
                    place,
                    range.len() as u32,
                    angle as u32,
                    order,
                    is_upright as i32,
                    (own % 2) as i32,
                )
            };
            if status < 0 {
                return status;
            }
        }
        at = end;
    }
    S_OK
}

/// Whether its letters are joined and cannot be stacked.
pub fn is_joined(script: Script) -> bool {
    use Script::{Arabic, Mandaic, Manichaean, Mongolian, Nko, Syriac};
    matches!(
        script,
        Arabic | Mandaic | Manichaean | Mongolian | Nko | Syriac
    )
}

/// How much text can be laid out by putting one glyph after another, without analyzing anything.
unsafe extern "system" fn complexity(
    _: u64,
    text: *const u16,
    length: u32,
    face: u64,
    is_simple: *mut i32,
    read: *mut u32,
    target: *mut u16,
) -> i32 {
    unsafe {
        if face == 0 || (text.is_null() && length != 0) {
            return E_INVALIDARG;
        }
        (*is_simple, *read) = (1, 0);
        if length == 0 {
            return S_OK;
        }
        let text = slice::from_raw_parts(text, length as usize);
        let font = face::font_of(face);
        let mut judge = Judge::new(font);
        let mut glyph = |c: char| judge.glyph(c);
        let all: Vec<_> = characters(text).collect();
        let mut is_plain = |at: usize| {
            let is_accented = |&(c, ..): &(char, usize, usize)| c.script() == Script::Inherited;
            glyph(all[at].0).filter(|_| !all.get(at + 1).is_some_and(is_accented))
        };
        let first = is_plain(0).is_some();
        let end = (0..all.len()).find(|&at| is_plain(at).is_some() != first);
        *is_simple = first as i32;
        *read = end.map_or(length, |at| all[at].1 as u32);
        if target.is_null() {
            return S_OK;
        }
        let target = slice::from_raw_parts_mut(target, length as usize);
        target.fill(0);
        if first {
            let known = all.iter().map_while(|&(c, at, _)| Some((at, glyph(c)?)));
            known.for_each(|(at, glyph)| target[at] = glyph);
        }
    }
    S_OK
}

unsafe extern "system" fn feature_tags(
    _: u64,
    face: u64,
    analysis: Analysis,
    _locale: *const u16,
    room: u32,
    count: *mut u32,
    target: *mut u32,
) -> i32 {
    unsafe {
        *count = 0;
        if face == 0 {
            return E_INVALIDARG;
        }
        let tags = features::tags(face::font_of(face), analysis.script());
        *count = tags.len() as u32;
        if tags.len() > room as usize {
            return NO_ROOM;
        }
        target.copy_from_nonoverlapping(tags.as_ptr(), tags.len());
    }
    S_OK
}

unsafe extern "system" fn applies(
    _: u64,
    face: u64,
    analysis: Analysis,
    _locale: *const u16,
    tag: u32,
    count: u32,
    glyphs: *const u16,
    target: *mut u8,
) -> i32 {
    unsafe {
        if face == 0 || glyphs.is_null() || target.is_null() {
            return E_INVALIDARG;
        }
        let glyphs = slice::from_raw_parts(glyphs, count as usize);
        let found = features::applies(face::font_of(face), analysis.script(), tag, glyphs);
        target.copy_from_nonoverlapping(found.as_ptr(), found.len());
    }
    S_OK
}
