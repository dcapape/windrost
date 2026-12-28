//! Lays out paragraphs in lines and says where each character ends up.
//!
//! It serves the window and `EM_FORMATRANGE`, which measures for somewhere else: that is why the
//! dots per inch and the zoom are in `Fonts`.

use crate::document::{Document, END, LINE, TAB, is_high, is_low};
use crate::draw::measure;
use crate::format::{Faces, Letter, Paragraph, align, effect, number};
use crate::native::*;
use crate::system::CharUpperBuffW;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

/// Twentieths of a point in an inch.
const TWIPS: i64 = 1440;
/// How often there is a tab stop if the paragraph does not say otherwise.
const USUAL_TAB: i32 = 720;
const SOFT_HYPHEN: u16 = 0xAD;

struct Font {
    face: u16,
    height: i32,
    weight: u16,
    is_italic: bool,
    handle: u64,
    line: i32,
    ascent: i32,
    /// Of the most common characters, or -1 if not known yet.
    widths: [i16; 128],
    others: BTreeMap<u16, i32>,
}

/// The fonts already created, at a given zoom.
pub struct Fonts {
    /// For measuring.
    context: u64,
    pub dpi: i32,
    /// Zoom, as a fraction.
    pub zoom: (i32, i32),
    /// How often the tab stops if the paragraph does not say.
    pub tab: i32,
    list: Vec<Font>,
}

impl Drop for Fonts {
    fn drop(&mut self) {
        self.clear();
        // SAFETY: the context was created in `new`.
        unsafe { DeleteDC(self.context) };
    }
}

impl Fonts {
    /// With the look of a context, or of the screen.
    pub fn new(like: u64, dpi: i32) -> Self {
        Self {
            // SAFETY: it creates its own context.
            context: unsafe { CreateCompatibleDC(like) },
            dpi,
            zoom: (1, 1),
            tab: USUAL_TAB,
            list: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        // SAFETY: the fonts belong here, and the one in place is removed.
        unsafe {
            SelectObject(self.context, GetStockObject(DEFAULT_GUI_FONT));
            for font in self.list.drain(..) {
                DeleteObject(font.handle);
            }
        }
    }

    pub fn pixels(&self, twips: i32) -> i32 {
        let above = twips as i64 * self.dpi as i64 * self.zoom.0 as i64;
        let below = TWIPS * self.zoom.1 as i64;
        // Rounds to the nearest.
        (above + below / 2).div_euclid(below) as i32
    }

    /// The one needed for a format. `small` is the one for small caps.
    pub fn find(&mut self, faces: &Faces, letter: &Letter, small: bool) -> usize {
        let mut height = self.pixels(letter.height).max(1);
        if letter.has(effect::RAISED) {
            height = (height * 2 / 3).max(1);
        }
        if small {
            height = (height * 4 / 5).max(1);
        }
        let key = (
            letter.face,
            height,
            letter.weight,
            letter.has(effect::ITALIC),
        );
        let is_it = |font: &Font| (font.face, font.height, font.weight, font.is_italic) == key;
        if let Some(at) = self.list.iter().position(is_it) {
            return at;
        }
        let log = LogFont {
            height: -height,
            width: 0,
            escapement: 0,
            orientation: 0,
            weight: letter.weight as i32,
            italic: key.3 as u8,
            underline: 0,
            strike_out: 0,
            charset: letter.charset,
            precision: [0, 0, 0, letter.pitch],
            name: *faces.name(letter.face),
        };
        let mut metrics = TextMetrics::default();
        // SAFETY: the pointers are valid during each call.
        let handle = unsafe {
            let handle = CreateFontIndirectW(&log);
            SelectObject(self.context, handle);
            GetTextMetricsW(self.context, &mut metrics);
            handle
        };
        self.list.push(Font {
            face: key.0,
            height,
            weight: key.2,
            is_italic: key.3,
            handle,
            line: metrics.height.max(1),
            ascent: metrics.ascent,
            widths: [-1; 128],
            others: BTreeMap::new(),
        });
        self.list.len() - 1
    }

    pub fn handle(&self, font: usize) -> u64 {
        self.list[font].handle
    }

    fn width(&mut self, font: usize, unit: u16) -> i32 {
        let font = &mut self.list[font];
        let common = font.widths.get(unit as usize).copied();
        if let Some(width @ 0..) = common {
            return width as i32;
        }
        if let Some(&width) = font.others.get(&unit) {
            return width;
        }
        // Of a pair, all the width goes in the first half.
        let width = match unit {
            _ if is_low(unit) => 0,
            _ => {
                // SAFETY: both things belong here.
                unsafe { SelectObject(self.context, font.handle) };
                let pair = [unit, 0xDC00];
                let count = 1 + is_high(unit) as usize;
                measure(self.context, &pair[..count]).x
            }
        };
        match font.widths.get_mut(unit as usize) {
            Some(known) => *known = width as i16,
            None => {
                font.others.insert(unit, width);
            }
        }
        width
    }

    pub fn text_width(&mut self, faces: &Faces, letter: &Letter, text: &[u16]) -> i32 {
        let font = self.find(faces, letter, false);
        text.iter().map(|&unit| self.width(font, unit)).sum()
    }

    /// Height of the line and how far it rises from the baseline.
    pub fn size(&mut self, faces: &Faces, letter: &Letter) -> (i32, i32) {
        let font = self.find(faces, letter, false);
        let font = &self.list[font];
        (font.line, font.ascent)
    }

    /// How far it is raised from the baseline.
    fn raise(&mut self, faces: &Faces, letter: &Letter) -> i32 {
        let offset = self.pixels(letter.offset);
        let whole = Letter {
            effects: letter.effects & !effect::RAISED,
            ..*letter
        };
        if offset != 0 {
            return offset;
        }
        match letter.effects & effect::RAISED {
            effect::SUPERSCRIPT => self.size(faces, &whole).1 * 3 / 8,
            effect::SUBSCRIPT => -self.size(faces, &whole).1 / 6,
            _ => 0,
        }
    }
}

/// A piece of a line that is written in one go.
pub struct Run {
    pub from: usize,
    pub to: usize,
    pub letter: Letter,
    pub font: u64,
    /// From the baseline of the line, and its height.
    pub ascent: i32,
    pub height: i32,
    /// How far it is raised from the baseline.
    pub raise: i32,
}

/// A line already laid out. Distances are from the corner of the text.
#[derive(Clone)]
pub struct Line {
    pub start: usize,
    /// Including its break, if it has one.
    pub end: usize,
    pub top: i32,
    pub height: i32,
    /// From the top to the baseline of the characters, including the space before the paragraph.
    pub ascent: i32,
    /// The space before the paragraph.
    pub before: i32,
    pub left: i32,
    pub width: i32,
    /// What there is between the paragraph number and the text.
    pub hang: i32,
    /// What is added to each space to reach the edge, in 256ths of a pixel.
    pub stretch: i32,
    pub is_first: bool,
    pub paragraph: usize,
}

/// The width in which text is written, and whether lines are wrapped on reaching the edge.
#[derive(Clone, Copy, PartialEq)]
pub struct Room {
    pub width: i32,
    pub wraps: bool,
}

/// What is needed for measuring.
pub struct Measure<'a> {
    pub document: &'a Document,
    pub faces: &'a Faces,
    pub fonts: &'a mut Fonts,
    /// What covers the characters of a password, or zero.
    pub password: u16,
}

pub fn is_space(unit: u16) -> bool {
    matches!(unit, 0x20 | TAB | 0x2000..=0x2006 | 0x2008..=0x200A | 0x3000)
}

/// Of those that can be split anywhere.
fn is_ideograph(unit: u16) -> bool {
    matches!(unit, 0x2E80..=0xA4CF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// What is displayed of a character: `None` if it is not visible.
pub fn shown(unit: u16, letter: &Letter, password: u16) -> Option<u16> {
    /// Those of the Symbol font and of the Wingdings ones go in a private area.
    const SYMBOL_BULLET: u16 = 0xF0B7;
    const SYMBOL_SQUARE: u16 = 0xF0A7;
    if letter.has(effect::HIDDEN) || matches!(unit, END | LINE | SOFT_HYPHEN | 0x0C) {
        return None;
    }
    if password != 0 {
        return (!is_low(unit)).then_some(password);
    }
    Some(match unit {
        SYMBOL_BULLET => 0x2022,
        SYMBOL_SQUARE => 0x25AA,
        _ if letter.has(effect::CAPITALS | effect::SMALL_CAPITALS) => upper(unit),
        _ => unit,
    })
}

pub fn upper(unit: u16) -> u16 {
    let mut text = [unit];
    // SAFETY: it changes a character in place.
    unsafe { CharUpperBuffW(text.as_mut_ptr(), 1) };
    text[0]
}

fn is_small(unit: u16, letter: &Letter) -> bool {
    letter.has(effect::SMALL_CAPITALS) && upper(unit) != unit
}

impl Measure<'_> {
    fn unit(&self, at: usize) -> u16 {
        self.document.text()[at]
    }

    /// The pieces of a line already laid out, each at its height.
    pub fn runs_of(&mut self, line: &Line) -> Vec<Run> {
        const TOP: u8 = 1;
        const BOTTOM: u8 = 3;
        const CENTER: u8 = 4;
        let upright = self.document.paragraph(line.paragraph).upright;
        let mut runs = self.runs(line.start, line.end);
        if !matches!(upright, TOP | BOTTOM | CENTER) {
            return runs;
        }
        let seen = |run: &&Run| !run.letter.has(effect::HIDDEN);
        let above = runs.iter().filter(seen).map(|run| run.ascent).max();
        let below = runs.iter().filter(seen).map(|run| run.height - run.ascent);
        let (above, below) = (above.unwrap_or(0), below.max().unwrap_or(0));
        for run in &mut runs {
            let free = above + below - run.height;
            let ascent = match upright {
                TOP => above,
                BOTTOM => above - free,
                _ => above - free / 2,
            };
            run.raise += ascent - run.ascent;
            run.ascent = ascent;
        }
        runs
    }

    /// The pieces of a line that are written the same way.
    pub fn runs(&mut self, from: usize, to: usize) -> Vec<Run> {
        let mut runs = Vec::new();
        for (from, to, letter) in self.document.letters(from, to) {
            let text = &self.document.text()[from..to];
            let mut start = 0;
            while start < text.len() {
                let small = is_small(text[start], &letter);
                let same = |unit: &&u16| is_small(**unit, &letter) == small;
                let count = text[start..].iter().take_while(same).count();
                let index = self.fonts.find(self.faces, &letter, small);
                let raise = self.fonts.raise(self.faces, &letter);
                let font = &self.fonts.list[index];
                runs.push(Run {
                    from: from + start,
                    to: from + start + count,
                    letter,
                    font: font.handle,
                    ascent: font.ascent + raise,
                    height: font.line,
                    raise,
                });
                start += count;
            }
        }
        runs
    }

    /// How far a character that is not a tab advances.
    fn advance(&mut self, at: usize, letter: &Letter) -> i32 {
        let unit = self.unit(at);
        let Some(seen) = shown(unit, letter, self.password) else {
            return 0;
        };
        let font = self.fonts.find(self.faces, letter, is_small(unit, letter));
        let spacing = match letter.spacing {
            0 => 0,
            spacing => self.fonts.pixels(spacing as i32),
        };
        (self.fonts.width(font, seen) + spacing).max(0)
    }

    /// How far a tab that starts at `x` reaches, from the edge of the text.
    fn tab(&mut self, format: &Paragraph, x: i32, at: usize, end: usize) -> i32 {
        const PLACE: i32 = 0xFF_FFFF;
        const CENTER: i32 = 1;
        const RIGHT: i32 = 2;
        const DECIMAL: i32 = 3;
        // After the first line, the indent of the others acts as a tab stop.
        let hanging = self.fonts.pixels(format.start + format.offset);
        let mut found: Option<(i32, i32)> = None;
        for &tab in &format.tabs {
            let place = self.fonts.pixels(tab & PLACE);
            if place > x && found.is_none_or(|(other, _)| place < other) {
                found = Some((place, tab >> 24 & 0xF));
            }
        }
        if format.offset > 0 && hanging > x && found.is_none_or(|(other, _)| hanging < other) {
            found = Some((hanging, 0));
        }
        let Some((place, kind)) = found else {
            let every = self.fonts.pixels(self.fonts.tab).max(1);
            return (x / every + 1) * every;
        };
        if !matches!(kind, CENTER | RIGHT | DECIMAL) {
            return place;
        }
        // The width of what comes after, up to the next one.
        let mut width = 0;
        let stops = |unit: u16| {
            let is_point = [b',' as u16, b'.' as u16].contains(&unit);
            matches!(unit, TAB | END | LINE) || kind == DECIMAL && is_point
        };
        for next in at + 1..end {
            if stops(self.unit(next)) {
                break;
            }
            let letter = self.document.letter(next);
            width += self.advance(next, &letter);
        }
        let back = if kind == CENTER { width / 2 } else { width };
        (place - back).max(x)
    }

    /// Lays out a paragraph in lines.
    pub fn arrange(&mut self, index: usize, room: Room, mut top: i32, to: &mut Vec<Line>) {
        let document = self.document;
        let format = document.paragraph(index).clone();
        let (start, end) = (
            document.paragraph_start(index),
            document.paragraph_end(index),
        );
        let right = room.width - self.fonts.pixels(format.right);
        let mut from = start;
        while from < end {
            let is_first = from == start;
            let left = self.indent(&format, index, is_first);
            let limit = match room.wraps {
                true => right.max(left + 1),
                false => i32::MAX,
            };
            let (next, width) = self.fit(&format, from, end, left, limit);
            let mut line = Line {
                start: from,
                end: next,
                top,
                height: 0,
                ascent: 0,
                before: 0,
                left,
                width,
                hang: 0,
                stretch: 0,
                is_first,
                paragraph: index,
            };
            if is_first && format.numbering != number::NONE {
                line.hang = left - self.fonts.pixels(format.start);
            }
            self.set_height(&mut line, &format, next == end);
            self.align(&mut line, &format, right, next == end);
            top += line.height;
            from = next;
            to.push(line);
        }
    }

    /// Where the text of a line starts.
    fn indent(&mut self, format: &Paragraph, index: usize, is_first: bool) -> i32 {
        let first = self.fonts.pixels(format.start);
        let others = self.fonts.pixels(format.start + format.offset).max(0);
        match is_first {
            false => others,
            true if format.numbering == number::NONE => first.max(0),
            true => {
                // The text goes after the number.
                let text = number_text(self.document, index);
                let letter = self.number_letter(index);
                let width = self.fonts.text_width(self.faces, &letter, &text);
                let tab = self.fonts.pixels(format.start + format.number_tab as i32);
                let gap = self.fonts.pixels(60);
                others.max(tab).max(first + width + gap)
            }
        }
    }

    /// How the number is written: like the end of its paragraph.
    pub fn number_letter(&self, index: usize) -> Letter {
        let mut letter = self.document.letter(self.document.paragraph_end(index) - 1);
        letter.set(
            effect::UNDERLINE | effect::STRIKE_OUT | effect::HIDDEN,
            false,
        );
        letter
    }

    /// How far a line reaches, and the width of its characters without the trailing spaces.
    fn fit(
        &mut self,
        format: &Paragraph,
        from: usize,
        end: usize,
        left: i32,
        limit: i32,
    ) -> (usize, i32) {
        let mut x = left;
        // The last thing that is not a space.
        let mut used = left;
        // Where it can be split, and the width up to there.
        let mut cut: Option<(usize, i32)> = None;
        for (run_from, run_to, letter) in self.document.letters(from, end) {
            for at in run_from..run_to {
                let unit = self.unit(at);
                if matches!(unit, END | LINE) {
                    return (at + 1, used - left);
                }
                let next = match unit {
                    TAB if !letter.has(effect::HIDDEN) => self.tab(format, x, at, end),
                    _ => x + self.advance(at, &letter),
                };
                if at > from && is_ideograph(unit) {
                    cut = Some((at, used));
                }
                if next > limit && !is_space(unit) && at > from && !is_low(unit) {
                    let (at, used) = cut.unwrap_or((at, used));
                    return (at, used - left);
                }
                x = next;
                if !is_space(unit) {
                    used = x;
                }
                if is_space(unit) || matches!(unit, 0x2D | 0x2010 | 0x2013 | 0x2014 | SOFT_HYPHEN) {
                    cut = Some((at + 1, used));
                }
            }
        }
        (end, used - left)
    }

    fn set_height(&mut self, line: &mut Line, format: &Paragraph, is_last: bool) {
        let (mut above, mut below) = (0, 0);
        // The break only counts if there is nothing else.
        let text = &self.document.text()[line.start..line.end];
        let is_break = matches!(text.last(), Some(&(END | LINE)));
        let end = match is_break && text.len() > 1 {
            true => line.end - 1,
            false => line.end,
        };
        for run in self.runs(line.start, end) {
            if !run.letter.has(effect::HIDDEN) {
                above = above.max(run.ascent);
                below = below.max(run.height - run.ascent);
            }
        }
        if above + below == 0 {
            let letter = self.document.letter(line.end - 1);
            let (height, ascent) = self.fonts.size(self.faces, &letter);
            (above, below) = (ascent, height - ascent);
        }
        let usual = above + below;
        let asked = self.fonts.pixels(format.line);
        let height = match format.rule {
            1 => usual * 3 / 2,
            2 => usual * 2,
            3 => usual.max(asked),
            4 if asked > 0 => asked,
            // In twentieths of a line.
            5 if format.line > 0 => (usual * format.line / 20).max(1),
            _ => usual,
        };
        if line.is_first {
            line.before = self.fonts.pixels(format.before);
        }
        let after = if is_last {
            self.fonts.pixels(format.after)
        } else {
            0
        };
        line.ascent = line.before + above.min(height);
        line.height = line.before + height + after;
    }

    fn align(&mut self, line: &mut Line, format: &Paragraph, right: i32, is_last: bool) {
        let free = (right - line.left - line.width).max(0);
        match format.alignment {
            align::RIGHT => line.left += free,
            align::CENTER => line.left += free / 2,
            align::JUSTIFY if !is_last => {
                let text = &self.document.text()[line.start..line.end];
                let used = text.iter().rposition(|&unit| !is_space(unit));
                let spaces = text[..used.unwrap_or(0)]
                    .iter()
                    .filter(|&&unit| unit == 0x20);
                let spaces = spaces.count() as i32;
                if spaces > 0 && !text.contains(&LINE) {
                    line.stretch = (free << 8) / spaces;
                }
            }
            _ => {}
        }
    }

    /// Where each character of a line starts, and where the last one ends.
    pub fn places(&mut self, line: &Line) -> Vec<i32> {
        let format = self.document.paragraph(line.paragraph).clone();
        let mut places = Vec::with_capacity(line.end - line.start + 1);
        let mut x = line.left;
        let mut spaces = 0;
        for (from, to, letter) in self.document.letters(line.start, line.end) {
            for at in from..to {
                places.push(x + ((spaces * line.stretch) >> 8));
                match self.unit(at) {
                    TAB if !letter.has(effect::HIDDEN) => {
                        x = self.tab(&format, x, at, line.end);
                    }
                    unit => {
                        x += self.advance(at, &letter);
                        spaces += (unit == 0x20) as i32;
                    }
                }
            }
        }
        places.push(x + ((spaces * line.stretch) >> 8));
        places
    }
}

/// The number of a paragraph in a list, with its signs.
pub fn number_text(document: &Document, index: usize) -> Vec<u16> {
    let format = document.paragraph(index);
    if format.numbering == number::BULLET {
        return alloc::vec![0x2022];
    }
    if format.number_style & 0xF00 == number::HIDDEN {
        return Vec::new();
    }
    // Continues the count of the previous ones with the same list.
    let is_same = |other: &Paragraph| {
        (other.numbering, other.number_style, other.number_start)
            == (format.numbering, format.number_style, format.number_start)
    };
    let before = (0..index).rev();
    let before = before.take_while(|&other| is_same(document.paragraph(other)));
    let value = format.number_start.max(1) as usize + before.count();
    let digits = match format.numbering {
        number::LOWER_LETTER => letters(value, b'a'),
        number::UPPER_LETTER => letters(value, b'A'),
        number::LOWER_ROMAN => roman(value).to_ascii_lowercase(),
        number::UPPER_ROMAN => roman(value),
        _ => alloc::format!("{value}"),
    };
    let text = match format.number_style & 0xF00 {
        number::PARENTHESES => alloc::format!("({digits})"),
        number::PERIOD => alloc::format!("{digits}."),
        number::PLAIN => digits,
        _ => alloc::format!("{digits})"),
    };
    text.encode_utf16().collect()
}

/// a, b… z, aa, bb…
fn letters(value: usize, first: u8) -> String {
    let letter = (first + ((value - 1) % 26) as u8) as char;
    core::iter::repeat_n(letter, (value - 1) / 26 + 1).collect()
}

fn roman(mut value: usize) -> String {
    const PARTS: [(usize, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut text = String::new();
    for (worth, sign) in PARTS {
        while value >= worth {
            text.push_str(sign);
            value -= worth;
        }
    }
    text
}

// All the lines.

/// The lines of the whole text.
pub struct Layout {
    pub lines: Vec<Line>,
    /// The width of the longest one.
    pub width: i32,
}

impl Layout {
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            width: 0,
        }
    }

    pub fn height(&self) -> i32 {
        self.lines.last().map_or(0, |line| line.top + line.height)
    }

    /// Coloca todo otra vez.
    pub fn arrange(&mut self, measure: &mut Measure, room: Room) {
        self.lines.clear();
        for index in 0..measure.document.paragraph_count() {
            measure.arrange(index, room, self.height(), &mut self.lines);
        }
        self.measure_width();
    }

    /// Lays out only some paragraphs. There was `old` and now there is `new`, and what comes after
    /// has moved by `moved` characters. Says between which heights it has to be redrawn.
    pub fn update(
        &mut self,
        measure: &mut Measure,
        room: Room,
        first: usize,
        (old, new): (usize, usize),
        moved: isize,
    ) -> (i32, i32) {
        let from = self.lines.partition_point(|line| line.paragraph < first);
        let to = self
            .lines
            .partition_point(|line| line.paragraph < first + old);
        let top = match from {
            0 => 0,
            _ => self.lines[from - 1].top + self.lines[from - 1].height,
        };
        let before = self.lines[to - 1].top + self.lines[to - 1].height;
        let mut lines = Vec::new();
        let mut now = top;
        for index in first..first + new {
            measure.arrange(index, room, now, &mut lines);
            now = lines.last().map_or(now, |line| line.top + line.height);
        }
        for line in &mut self.lines[to..] {
            line.start = line.start.wrapping_add_signed(moved);
            line.end = line.end.wrapping_add_signed(moved);
            line.top += now - before;
            line.paragraph = line.paragraph + new - old;
        }
        self.lines.splice(from..to, lines);
        self.measure_width();
        (top, if now == before { now } else { i32::MAX })
    }

    fn measure_width(&mut self) {
        let widths = self.lines.iter().map(|line| line.left + line.width);
        self.width = widths.max().unwrap_or(0);
    }

    /// The line of a position. At the break of a wrapped line there are two: `at_end` chooses the
    /// upper one.
    pub fn line_of(&self, at: usize, at_end: bool) -> usize {
        let line = self.lines.partition_point(|line| line.start <= at).max(1) - 1;
        match at_end && line > 0 && self.lines[line].start == at {
            true => line - 1,
            false => line,
        }
    }

    /// The one at a given height, or the closest.
    pub fn line_at(&self, y: i32) -> usize {
        self.lines.partition_point(|line| line.top <= y).max(1) - 1
    }
}
