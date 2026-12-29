//! Texts: splitting them into lines, measuring them and drawing them.
//!
//! The measurements are, as in Windows, those of the font file multiplied by the size, without
//! rounding to pixels.

use crate::brush::Brush;
use crate::faces;
use crate::font::{Family, Font, STRIKEOUT, UNDERLINE};
use crate::format::*;
use crate::graphics::Graphics;
use crate::matrix::{Matrix, round};
use crate::outline::{Outline, SLANT};
use crate::path::{Path, WINDING};
use crate::raster::Area;
use crate::region::Region;
use crate::scans::{Scans, edge};
use crate::thick::thick;
use crate::{Failure, Point, Rect, Result, WholeRect, api, at, put};
use alloc::vec::Vec;
use core::ops::Range;
use ttf_parser::{GlyphId, OutlineBuilder};

struct Letter {
    /// Where it is in the text of the program.
    unit: usize,
    code: u32,
    face: &'static faces::Font,
    glyph: u16,
    /// The advance of the pen, in pixels.
    advance: f32,
    /// An "&" goes with it: it is underlined.
    is_hot: bool,
}

const NEW_LINE: u32 = b'\n' as u32;
const RETURN: u32 = b'\r' as u32;
const TAB: u32 = b'\t' as u32;
const SPACE: u32 = b' ' as u32;
const DOTS: u32 = 0x2026;

impl Letter {
    fn new(unit: usize, code: u32, font: &Font, size: f32, tracking: f32) -> Self {
        let own = font.face;
        let (face, glyph) = match own.glyph(code) {
            // If the font does not have it, another one may.
            0 if code > SPACE => {
                let others = faces::system().iter().map(|&face| (face, face.glyph(code)));
                let mut found = others.filter(|&(_, glyph)| glyph != 0);
                found.next().unwrap_or((own, 0))
            }
            glyph => (own, glyph),
        };
        /// How much a faked bold is widened.
        const EXTRA: f32 = 1.0 / 48.0;
        let grown = if font.is_bold { size * EXTRA } else { 0.0 };
        // They are stretched in units of the file, without decimals.
        let advance = face.advance(glyph) as f32 * tracking;
        let advance = match code {
            NEW_LINE | RETURN => 0.0,
            _ => libm::floorf(advance + 0.5) * size / face.units() + grown,
        };
        Self {
            unit,
            code,
            face,
            glyph,
            advance,
            is_hot: false,
        }
    }

    fn is_blank(&self) -> bool {
        matches!(self.code, SPACE | NEW_LINE | RETURN | TAB)
    }
}

struct Line {
    letters: Vec<Letter>,
    /// Where it starts, from the left of the box.
    x: f32,
    y: f32,
    width: f32,
}

struct Layout {
    lines: Vec<Line>,
    /// What it takes up.
    bounds: Rect,
    /// How many characters of the text are visible.
    fitted: usize,
    size: f32,
    height: f32,
}

/// Reads the text. The "&" disappear if the format asks for it.
fn letters(text: &[u16], font: &Font, size: f32, format: &Format) -> Vec<Letter> {
    let mut letters: Vec<Letter> = Vec::with_capacity(text.len());
    let mut unit = 0;
    let mut is_hot = false;
    for decoded in char::decode_utf16(text.iter().copied()) {
        // Media letra suelta ocupa uno.
        let length = decoded.as_ref().map_or(1, |c| c.len_utf16());
        let c = decoded.unwrap_or(char::REPLACEMENT_CHARACTER);
        if c == '&' && format.hotkey != 0 && !is_hot {
            is_hot = true;
        } else {
            let mut letter = Letter::new(unit, c as u32, font, size, format.tracking);
            // `HotkeyPrefixShow`; with the other one it is only removed.
            letter.is_hot = is_hot && format.hotkey == 1 && c != '&';
            is_hot = false;
            letters.push(letter);
        }
        unit += length;
    }
    letters
}

/// Tabs reach the next tab stop. If there are none left, they take up nothing.
fn place_tabs(letters: &mut [Letter], format: &Format) {
    let mut x = 0.0;
    for letter in letters {
        match letter.code {
            NEW_LINE => x = 0.0,
            TAB => {
                let mut stop = 0.0;
                let mut stops = format.tabs.iter().filter(|&&tab| tab > 0.0);
                let next = stops.find_map(|tab| {
                    stop += tab;
                    (stop > x).then_some(stop)
                });
                let next = next.unwrap_or(x);
                letter.advance = next - x;
                x = next;
            }
            _ => x += letter.advance,
        }
    }
}

/// What a piece measures. The trailing spaces only count if requested.
fn measure(letters: &[Letter], flags: i32) -> f32 {
    let kept = match flags & TRAILING_SPACES {
        0 => letters
            .iter()
            .rposition(|letter| !letter.is_blank())
            .map_or(0, |last| last + 1),
        _ => letters.len(),
    };
    letters[..kept].iter().map(|letter| letter.advance).sum()
}

/// The starts and ends of the lines, if `width` pixels fit in each one.
fn split(letters: &[Letter], width: Option<f32>) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let (mut start, mut space) = (0, None);
    let mut used = 0.0;
    let mut at = 0;
    while at < letters.len() {
        let letter = &letters[at];
        if letter.code == NEW_LINE {
            lines.push(start..at + 1);
            (start, space, used) = (at + 1, None, 0.0);
            at += 1;
            continue;
        }
        used += letter.advance;
        /// A sum not giving exactly the same is no reason to break.
        const SLACK: f32 = 0.01;
        let is_over = width.is_some_and(|width| used > width + SLACK);
        if is_over && !letter.is_blank() && at > start {
            let end = space.unwrap_or(at);
            lines.push(start..end);
            (start, space, used) = (end, None, 0.0);
            at = end;
            continue;
        }
        at += 1;
        if letter.is_blank() {
            space = Some(at);
        }
    }
    if start < letters.len() || letters.last().is_some_and(|last| last.code == NEW_LINE) {
        lines.push(start..letters.len());
    }
    lines
}

/// Trims a line so that it fits, with an ellipsis if the format asks for it.
fn trim(line: &mut Vec<Letter>, width: f32, font: &Font, size: f32, format: &Format) {
    let has_dots = matches!(format.trimming, ELLIPSIS | ELLIPSIS_WORD | ELLIPSIS_PATH);
    let is_by_word = matches!(format.trimming, TRIM_WORD | ELLIPSIS_WORD);
    let unit = line.last().map_or(0, |last| last.unit);
    let mut dots = Letter::new(unit, DOTS, font, size, format.tracking);
    let room = width - if has_dots { dots.advance } else { 0.0 };
    let mut used = 0.0;
    let fits = |letter: &Letter| {
        used += letter.advance;
        used <= room
    };
    let mut kept = line.iter().map(fits).take_while(|&fits| fits).count();
    if is_by_word && kept < line.len() && !line[kept].is_blank() {
        let space = line[..kept].iter().rposition(Letter::is_blank);
        kept = space.map_or(kept, |space| space + 1);
    }
    line.truncate(kept.max(!has_dots as usize));
    if has_dots {
        while line.last().is_some_and(Letter::is_blank) {
            line.pop();
        }
        dots.unit = line.last().map_or(dots.unit, |last| last.unit);
        line.push(dots);
    }
}

impl Layout {
    fn new(text: &[u16], font: &Font, density: f32, area: Rect, format: &Format) -> Self {
        let size = font.pixels(density);
        let height = font.spacing() * size;
        let margin = format.margin * size;
        // A width of zero means having no limit.
        let has_limit = area.width > 0.0;
        let room = (area.width - margin * 2.0).max(0.0);
        let mut letters = letters(text, font, size, format);
        place_tabs(&mut letters, format);
        let is_wrapped = has_limit && format.flags & NO_WRAP == 0;
        let ranges = split(&letters, is_wrapped.then_some(room));

        // Those that fit vertically. Without clipping they all go; with it, so does one that shows
        // more than a quarter.
        let count = ranges.len();
        let is_free = area.height <= 0.0 || format.trimming == NO_TRIM;
        let visible = match is_free {
            true if area.height <= 0.0 || format.flags & LINE_LIMIT == 0 => count,
            _ if format.flags & LINE_LIMIT != 0 => {
                /// So that what measures exactly one line fits.
                const SLACK: f32 = 0.01;
                ((area.height + SLACK) / height) as usize
            }
            _ => (libm::ceilf(area.height / height - 0.25) as usize).max(1),
        }
        .min(count);

        let mut left = letters.into_iter();
        let mut lines = Vec::with_capacity(visible);
        let mut fitted = 0;
        for (index, range) in ranges.into_iter().take(visible).enumerate() {
            let mut line: Vec<Letter> = left.by_ref().take(range.len()).collect();
            let is_cut = is_wrapped && index + 1 == visible && visible < count;
            let is_wide = has_limit && !is_wrapped && measure(&line, format.flags) > room;
            if format.trimming != NO_TRIM && (is_cut || is_wide) {
                // In the last line the space is used with the word that no longer fits.
                if is_cut {
                    line.extend(left.by_ref().take_while(|letter| letter.code != NEW_LINE));
                }
                trim(&mut line, room, font, size, format);
                fitted = line.last().map_or(fitted, |last| last.unit + 1);
            } else {
                fitted = left
                    .as_slice()
                    .first()
                    .map_or(text.len(), |letter| letter.unit);
            }
            let width = measure(&line, format.flags);
            let free = area.width - width;
            let is_mirrored = format.flags & RIGHT_TO_LEFT != 0;
            let x = match format.align {
                CENTER => free / 2.0,
                FAR if is_mirrored => margin,
                0 if !is_mirrored => margin,
                _ => free - margin,
            };
            lines.push(Line {
                letters: line,
                x,
                y: index as f32 * height,
                width,
            });
        }

        // The size also includes a little air underneath, when there are margins.
        let below = if format.margin > 0.0 { size / 8.0 } else { 0.0 };
        let widest = lines.iter().map(|line| line.width).fold(0.0, f32::max);
        let mut whole = (0.0, 0.0);
        if lines.iter().any(|line| !line.letters.is_empty()) {
            whole = (widest + margin * 2.0, lines.len() as f32 * height + below);
        }
        let shift = |align: i32, free: f32| match align {
            CENTER => free / 2.0,
            FAR => free,
            _ => 0.0,
        };
        let down = shift(format.line_align, area.height - whole.1);
        for line in &mut lines {
            line.x += area.x;
            line.y += area.y + down;
        }
        let limit = |size: f32, most: f32| if most > 0.0 { size.min(most) } else { size };
        let (wide, high) = (limit(whole.0, area.width), limit(whole.1, area.height));
        let is_mirrored = format.flags & RIGHT_TO_LEFT != 0;
        let align = match format.align {
            CENTER => CENTER,
            align if (align == FAR) != is_mirrored => FAR,
            _ => 0,
        };
        let bounds = Rect::new(
            area.x + shift(align, area.width - wide),
            area.y + shift(format.line_align, area.height - high),
            wide,
            high,
        );
        Self {
            lines,
            bounds,
            fitted,
            size,
            height,
        }
    }

    /// What some characters take up. GDI+ gives it in whole pixels, with each letter rounded
    /// separately.
    fn region(&self, [first, count]: [i32; 2], area: Rect, format: &Format) -> Region {
        let first = first.max(0) as usize;
        let range = match count {
            // From there to the end.
            ..0 => first..usize::MAX,
            _ => first..first + count as usize,
        };
        let mut rects = Vec::new();
        for line in &self.lines {
            let last = line.letters.iter().rposition(|letter| !letter.is_blank());
            let kept = match format.flags & TRAILING_SPACES {
                0 => last.map_or(0, |last| last + 1),
                _ => line.letters.len(),
            };
            let (mut x, advances) = self.fit(line, kept, format);
            let mut edges: Option<(f32, f32)> = None;
            for (letter, advance) in line.letters[..kept].iter().zip(advances) {
                let next = x + advance;
                if range.contains(&letter.unit) {
                    edges = Some((edges.map_or(x as f32, |(left, _)| left), next as f32));
                }
                x = next;
            }
            if let Some((left, right)) = edges {
                let [top, bottom] = [line.y, line.y + self.height].map(|y| edge(y) as f32);
                rects.push(Rect::new(left, top, right - left, bottom - top));
            }
        }
        let scans = Scans::of(rects);
        Region::of(&match format.flags & NO_CLIP {
            0 => scans.within(&Scans::of([area])),
            _ => scans,
        })
    }

    /// Where a line starts and the advance of each letter, all adjusted to the pixels. Only the
    /// first `kept` count.
    fn fit(&self, line: &Line, kept: usize, format: &Format) -> (i32, Vec<i32>) {
        let size = round(self.size).max(1) as f32;
        let advance = |letter: &Letter| match letter.code {
            NEW_LINE | RETURN => 0,
            TAB => round(letter.advance),
            _ => {
                let units = letter.face.advance(letter.glyph) as f32;
                round(units * size / letter.face.units())
            }
        };
        let mut advances: Vec<i32> = line.letters.iter().map(advance).collect();
        // What rounding has in excess is taken from the spaces.
        let whole: i32 = advances[..kept].iter().sum();
        let extra = (whole - libm::ceilf(line.width) as i32).max(0) as usize;
        let spaces = line.letters[..kept].iter().zip(&mut advances);
        let spaces = spaces.filter(|(letter, _)| letter.code == SPACE);
        spaces.take(extra).for_each(|(_, advance)| *advance -= 1);
        let spare = line.width - advances[..kept].iter().sum::<i32>() as f32;
        let start = round(match format.align {
            CENTER => line.x + spare / 2.0,
            FAR => line.x + spare,
            _ => line.x,
        });
        (start, advances)
    }

    fn draw(&self, graphics: &mut Graphics, font: &Font, format: &Format, brush: &Brush) -> Result {
        let ascent = font.face.line().0 as f32 / font.face.units() * self.size;
        for line in &self.lines {
            let baseline = line.y + ascent;
            let mut view = graphics.view();
            // The line the letters rest on falls on a whole pixel, so that they do not come out
            // blurry.
            let [a, b, c, d, _, _] = view.0;
            let is_fitted = graphics.is_text_fitted() && b == 0.0 && c == 0.0;
            if is_fitted {
                let place = view.apply(Point::new(0.0, baseline)).y;
                view.0[5] += round(place) as f32 - place;
            }
            let mut x = line.x;
            let mut advances: Vec<f32> = line.letters.iter().map(|letter| letter.advance).collect();
            // And when nothing is enlarged, each letter also starts on a whole pixel.
            if is_fitted && a == 1.0 && d == 1.0 {
                let last = line.letters.iter().rposition(|letter| !letter.is_blank());
                let (start, fitted) = self.fit(line, last.map_or(0, |last| last + 1), format);
                x = start as f32;
                advances = fitted.into_iter().map(|advance| advance as f32).collect();
            }
            let mut run: Option<(&faces::Font, Outline)> = None;
            let mut underlined = Path::new(WINDING);
            for (letter, advance) in line.letters.iter().zip(advances) {
                let scale = self.size / letter.face.units();
                // The outlines are joined as long as the font file does not change.
                let is_same = |face: &faces::Font| core::ptr::eq(face, letter.face);
                if !run.as_ref().is_some_and(|(face, _)| is_same(face)) {
                    if let Some((_, outline)) = run.take() {
                        graphics.cover_text(&outline, brush)?;
                    }
                    let outline = Outline::new(scale, letter.face.is_simulated, false, view.0);
                    run = Some((letter.face, outline));
                }
                if let (Some((face, outline)), false) = (&mut run, letter.is_blank()) {
                    let mut add = |x: f32| {
                        outline.start_at((x, baseline));
                        face.face.outline_glyph(GlyphId(letter.glyph), outline);
                    };
                    add(x);
                    if font.is_bold {
                        /// How much a faked bold is widened.
                        const EXTRA: f32 = 1.0 / 24.0;
                        add(x + self.size * EXTRA);
                    }
                }
                for rect in marks(letter, font, x, baseline, advance, scale, 1.0) {
                    underlined.rectangle(rect);
                }
                x += advance;
            }
            if let Some((_, outline)) = run {
                graphics.cover_text(&outline, brush)?;
            }
            graphics.fill_path(&underlined, brush)?;
        }
        Ok(())
    }
}

/// Adds a letter that has its pen at the origin.
pub fn add_glyph(path: &mut Path, font: &Font, glyph: u16, scale: f32) {
    let face = font.face;
    let slant = if face.is_simulated { SLANT } else { 0.0 };
    let (pen, last) = (Point::default(), Point::default());
    let mut letters = Letters {
        path,
        scale,
        slant,
        pen,
        last,
    };
    match font.is_bold {
        true => thick(&face.face, GlyphId(glyph), &mut letters),
        false => {
            face.face.outline_glyph(GlyphId(glyph), &mut letters);
        }
    }
}

/// Puts the outline of the letters in a path, without changing their curves.
struct Letters<'a> {
    path: &'a mut Path,
    scale: f32,
    slant: f32,
    pen: Point,
    last: Point,
}

impl Letters<'_> {
    fn place(&self, x: f32, y: f32) -> Point {
        Point::new(
            self.pen.x + (x + y * self.slant) * self.scale,
            self.pen.y - y * self.scale,
        )
    }
}

impl OutlineBuilder for Letters<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.last = self.place(x, y);
        self.path.start();
        self.path.lines(&[self.last]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.last = self.place(x, y);
        self.path.lines(&[self.last]);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (from, by, to) = (self.last, self.place(x1, y1), self.place(x, y));
        let near = |end: Point| {
            let mix = |end: f32, by: f32| end + (by - end) * 2.0 / 3.0;
            Point::new(mix(end.x, by.x), mix(end.y, by.y))
        };
        self.path.curve([from, near(from), near(to), to]);
        self.last = to;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let to = self.place(x, y);
        let (one, other) = (self.place(x1, y1), self.place(x2, y2));
        self.path.curve([self.last, one, other, to]);
        self.last = to;
    }

    fn close(&mut self) {
        self.path.close_neatly();
    }
}

impl Layout {
    /// The outline of all the letters, wherever they fall.
    fn add_to(&self, path: &mut Path, font: &Font) {
        let ascent = font.face.line().0 as f32 / font.face.units() * self.size;
        for line in &self.lines {
            let baseline = line.y + ascent;
            let mut x = line.x;
            path.mark();
            // The marks of letters in a row are only one.
            let mut lines: [Option<Rect>; 2] = [None; 2];
            for letter in &line.letters {
                let scale = self.size / letter.face.units();
                let slant = if letter.face.is_simulated { SLANT } else { 0.0 };
                if !letter.is_blank() {
                    let pen = Point::new(x, baseline);
                    let last = pen;
                    let mut letters = Letters {
                        path,
                        scale,
                        slant,
                        pen,
                        last,
                    };
                    let glyph = GlyphId(letter.glyph);
                    match font.is_bold {
                        true => thick(&letter.face.face, glyph, &mut letters),
                        false => {
                            letter.face.face.outline_glyph(glyph, &mut letters);
                        }
                    }
                    path.mark();
                }
                let own = marks(letter, font, x, baseline, letter.advance, scale, 0.0);
                for (rect, line) in own.zip(&mut lines) {
                    match line {
                        Some(line) if line.right() >= rect.x && line.y == rect.y => {
                            line.width = rect.right() - line.x;
                        }
                        _ => {
                            if let Some(line) = line.replace(rect) {
                                path.rectangle(line);
                            }
                        }
                    }
                }
                x += letter.advance;
            }
            lines
                .into_iter()
                .flatten()
                .for_each(|line| path.rectangle(line));
        }
    }
}

/// The lines that go below a letter or through it.
fn marks(
    letter: &Letter,
    font: &Font,
    x: f32,
    baseline: f32,
    advance: f32,
    scale: f32,
    least: f32,
) -> impl Iterator<Item = Rect> {
    let face = &letter.face.face;
    let mark = letter.is_hot || font.style & UNDERLINE != 0;
    let below = face.underline_metrics().filter(|_| mark);
    let through = face.strikeout_metrics();
    let through = through.filter(|_| font.style & STRIKEOUT != 0);
    // The file says where the middle of the lower one is, and the top of the other.
    let below = below.map(|metrics| (metrics.thickness, metrics.thickness as f32 / 2.0, metrics));
    let through = through.map(|metrics| (metrics.thickness, 0.0, metrics));
    let marks = [below, through].into_iter().flatten();
    marks.map(move |(thick, half, metrics)| {
        let thick = (thick as f32 * scale).max(least);
        let y = baseline - (metrics.position as f32 + half) * scale;
        Rect::new(x, y, advance, thick)
    })
}

unsafe fn add_string(
    path: *mut Path,
    text: &[u16],
    family: *mut Family,
    (style, size): (i32, f32),
    area: Rect,
    format: *const Format,
) -> Result {
    unsafe {
        let path = at(path)?;
        let font = Font::new(at(family)?, size, style, 0)?;
        let format = format.as_ref().unwrap_or(&USUAL);
        Layout::new(text, &font, 1.0, area, format).add_to(path, &font);
        path.start();
        Ok(())
    }
}

impl Graphics {
    /// The letters are adjusted to the pixels, unless the program asks otherwise.
    fn is_text_fitted(&self) -> bool {
        /// `SingleBitPerPixel` and `AntiAlias`.
        const NOT_FITTED: [i32; 2] = [2, 4];
        !NOT_FITTED.contains(&self.state.hint)
    }

    fn cover_text(&mut self, outline: &Outline, brush: &Brush) -> Result {
        let is_sharp = matches!(self.state.hint, 1 | 2);
        let [left, top, right, bottom] = outline.bounds();
        let area = Area {
            left,
            top,
            right,
            bottom,
        };
        let paint = brush.ready(&self.lens());
        self.draw(area, |surface, state, area| {
            let edges = [area.left, area.top, area.right, area.bottom];
            let covered = outline.cover(edges, 1);
            let mut mask = alloc::vec![0; area.width()];
            for (row, y) in covered.chunks_exact(area.width()).zip(area.top..) {
                for (mask, &covered) in mask.iter_mut().zip(row) {
                    *mask = match is_sharp {
                        true => (covered >= 0.5) as u8 * 255,
                        false => (covered * 255.0 + 0.5) as u8,
                    };
                }
                state.clip.clip(y, area.left, &mut mask);
                let color = |x: usize| paint.color(area.left + x as i32, y);
                // SAFETY: the row is inside `area`.
                unsafe { surface.paint(area.left, y, &mask, state.mode, color) };
            }
        })
    }
}

/// A text inside a rectangle, which cuts what does not fit.
pub fn draw(
    graphics: &mut Graphics,
    text: &[u16],
    font: &Font,
    area: Rect,
    format: &Format,
    brush: &Brush,
) -> Result {
    if graphics.is_recording() {
        return graphics.record(
            |recorder| recorder.text(text, font, area, format, brush),
            |shadow| draw(shadow, text, font, area, format, brush),
        );
    }
    let layout = Layout::new(text, font, graphics.density, area, format);
    let is_clipped = area.width > 0.0 && area.height > 0.0 && format.flags & NO_CLIP == 0;
    let before = is_clipped.then(|| graphics.state.clip.clone());
    if let Some(clip) = &before {
        let view: Matrix = graphics.view();
        graphics.state.clip = clip.within(&Scans::of_rect(area, &view));
    }
    let answer = layout.draw(graphics, font, format, brush);
    if let Some(clip) = before {
        graphics.state.clip = clip;
    }
    answer
}

/// The text given by a program: with its length, or with -1 if it ends in a zero.
pub unsafe fn units<'a>(text: *const u16, length: i32) -> Result<&'a [u16]> {
    if text.is_null() {
        return Err(Failure::InvalidParameter);
    }
    let most = if length < 0 {
        usize::MAX
    } else {
        length as usize
    };
    let ends = |&at: &usize| unsafe { *text.add(at) } == 0;
    // It also stops at an earlier zero.
    let length = (0..most).find(ends).unwrap_or(most);
    Ok(unsafe { core::slice::from_raw_parts(text, length) })
}

/// The one used if the program gives none. It differs from the normal one in that it does not split
/// words to fill the last line.
pub static USUAL: Format = {
    let mut format = Format::new(0, 0);
    format.trimming = TRIM_WORD;
    format
};

api! {
    /// The size is in the units of the path.
    fn GdipAddPathString(
        path: *mut Path, text: *const u16, length: i32, family: *mut Family, style: i32,
        size: f32, area: *const Rect, format: *const Format,
    ) {
        let area = *area.as_ref().ok_or(Failure::InvalidParameter)?;
        add_string(path, units(text, length)?, family, (style, size), area, format)?;
    }

    fn GdipAddPathStringI(
        path: *mut Path, text: *const u16, length: i32, family: *mut Family, style: i32,
        size: f32, area: *const WholeRect, format: *const Format,
    ) {
        let area = *area.as_ref().ok_or(Failure::InvalidParameter)?;
        add_string(path, units(text, length)?, family, (style, size), area.into(), format)?;
    }

    fn GdipMeasureString(
        graphics: *mut Graphics, text: *const u16, length: i32, font: *mut Font,
        area: *const Rect, format: *const Format, bounds: *mut Rect, fitted: *mut i32,
        lines: *mut i32,
    ) {
        let (graphics, font) = (at(graphics)?, at(font)?);
        let area = *area.as_ref().ok_or(Failure::InvalidParameter)?;
        let format = format.as_ref().unwrap_or(&USUAL);
        let layout = Layout::new(units(text, length)?, font, graphics.density, area, format);
        put(bounds, layout.bounds)?;
        if !fitted.is_null() {
            put(fitted, layout.fitted as i32)?;
        }
        if !lines.is_null() {
            put(lines, layout.lines.len() as i32)?;
        }
    }

    fn GdipMeasureCharacterRanges(
        graphics: *mut Graphics, text: *const u16, length: i32, font: *mut Font,
        area: *const Rect, format: *const Format, count: i32, regions: *const *mut Region,
    ) {
        let (graphics, font) = (at(graphics)?, at(font)?);
        let area = *area.as_ref().ok_or(Failure::InvalidParameter)?;
        let format = format.as_ref().unwrap_or(&USUAL);
        let regions = crate::list(regions, count)?;
        if regions.len() < format.ranges.len() {
            return Err(Failure::InvalidParameter);
        }
        let layout = Layout::new(units(text, length)?, font, graphics.density, area, format);
        for (&region, &range) in regions.iter().zip(&format.ranges) {
            *at(region)? = layout.region(range, area, format);
        }
    }

    fn GdipDrawString(
        graphics: *mut Graphics, text: *const u16, length: i32, font: *mut Font,
        area: *const Rect, format: *const Format, brush: *mut Brush,
    ) {
        let (graphics, font, brush) = (at(graphics)?, at(font)?, at(brush)?);
        let area = *area.as_ref().ok_or(Failure::InvalidParameter)?;
        let format = format.as_ref().unwrap_or(&USUAL);
        draw(graphics, units(text, length)?, font, area, format, brush)?;
    }
}
