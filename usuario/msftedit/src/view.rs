//! Drawing, the caret and the scroll bars.

use crate::base::*;
use crate::document::{END, LINE, TAB, is_low};
use crate::draw::{self, theme};
use crate::format::{Letter, effect, extra, number};
use crate::host::{self, host, is_enabled, style_of};
use crate::layout::*;
use crate::native::*;
use crate::rich::{Rich, es, rich};
use crate::system::*;
use alloc::vec::Vec;
use core::ops::Range;

/// Links, like those of Windows 10.
const LINK: u32 = 0xCC_6600;
const SELECTED_TEXT: u32 = 0xFF_FFFF;

/// The colors used for drawing.
pub struct Look {
    pub text: u32,
    pub selection: Option<(usize, usize)>,
    /// Those of `bUnderlineColor`, from 1.
    pub colors: [u32; 16],
}

/// Draws some lines. `origin` is the corner of the text.
pub fn draw_lines(context: u64, measure: &mut Measure, lines: &[Line], origin: Point, look: &Look) {
    for line in lines {
        Drawing {
            places: measure.places(line),
            runs: measure.runs_of(line),
            context,
            line,
            origin,
            base: origin.y + line.top + line.ascent,
            look,
        }
        .draw(measure);
    }
}

/// A line that is being drawn.
struct Drawing<'a> {
    context: u64,
    line: &'a Line,
    places: Vec<i32>,
    runs: Vec<Run>,
    origin: Point,
    /// The height at which the characters rest.
    base: i32,
    look: &'a Look,
}

impl Drawing<'_> {
    fn x(&self, at: usize) -> i32 {
        self.origin.x + self.places[at - self.line.start]
    }

    fn is_chosen(&self, at: usize) -> bool {
        let selection = self.look.selection;
        selection.is_some_and(|(from, to)| (from..to).contains(&at))
    }

    fn color(&self, letter: &Letter, is_chosen: bool) -> u32 {
        const OFF: u32 = 0x2000;
        match letter.has(effect::AUTO_COLOR) {
            _ if is_chosen => SELECTED_TEXT,
            _ if letter.has(OFF) => theme::text_disabled(),
            true if letter.has(effect::LINK) => LINK,
            true => self.look.text,
            false => letter.color & 0xFF_FFFF,
        }
    }

    fn draw(&self, measure: &mut Measure) {
        if self.line.is_first {
            self.draw_number(measure);
        }
        let (top, bottom) = (
            self.origin.y + self.line.top + self.line.before,
            self.origin.y + self.line.top + self.line.height,
        );
        for run in &self.runs {
            if !run.letter.has(effect::AUTO_BACK | effect::HIDDEN) {
                let area = Rect::new(self.x(run.from), top, self.x(run.to), bottom);
                draw::fill(self.context, &area, run.letter.back & 0xFF_FFFF);
            }
        }
        self.draw_selection(measure, bottom);
        for run in &self.runs {
            // SAFETY: the font lives as long as `Fonts`, and whoever draws restores the previous
            // one.
            unsafe { SelectObject(self.context, run.font) };
            self.draw_text(measure, run);
            self.decorate(measure, run);
        }
    }

    fn draw_number(&self, measure: &mut Measure) {
        let index = self.line.paragraph;
        if measure.document.paragraph(index).numbering == number::NONE {
            return;
        }
        let text = number_text(measure.document, index);
        let mut letter = measure.number_letter(index);
        letter.set(effect::LINK, false);
        let (_, ascent) = measure.fonts.size(measure.faces, &letter);
        let font = measure.fonts.find(measure.faces, &letter, false);
        let x = self.origin.x + self.line.left - self.line.hang;
        // SAFETY: the length is that of the text.
        unsafe {
            SelectObject(self.context, measure.fonts.handle(font));
            SetTextColor(self.context, self.color(&letter, false));
            let (text, count) = (text.as_ptr(), text.len() as i32);
            TextOutW(self.context, x, self.base - ascent, text, count);
        }
    }

    fn draw_selection(&self, measure: &Measure, bottom: i32) {
        let Some((from, to)) = self.look.selection else {
            return;
        };
        let (from, to) = (from.max(self.line.start), to.min(self.line.end));
        if from >= to {
            return;
        }
        let mut right = self.x(to);
        // The break is displayed as a space.
        if matches!(measure.document.text()[to - 1], END | LINE) {
            right += (self.line.height - self.line.before).min(48) / 4;
        }
        let top = self.origin.y + self.line.top;
        let area = Rect::new(self.x(from), top, right, bottom);
        draw::fill(self.context, &area, theme::accent());
    }

    fn draw_text(&self, measure: &Measure, run: &Run) {
        let units = measure.document.text();
        let mut text: Vec<u16> = Vec::new();
        let mut start = run.from;
        let mut is_chosen = false;
        let flush = |text: &mut Vec<u16>, start: usize, is_chosen: bool| {
            if text.is_empty() {
                return;
            }
            // SAFETY: the length is that of the text.
            unsafe {
                SetTextColor(self.context, self.color(&run.letter, is_chosen));
                let (x, y) = (self.x(start), self.base - run.ascent);
                TextOutW(self.context, x, y, text.as_ptr(), text.len() as i32);
            }
            text.clear();
        };
        for at in run.from..run.to {
            let unit = units[at];
            let seen = shown(unit, &run.letter, measure.password).filter(|_| unit != TAB);
            let Some(seen) = seen else {
                flush(&mut text, start, is_chosen);
                continue;
            };
            let was = core::mem::replace(&mut is_chosen, self.is_chosen(at));
            // What is not contiguous is written separately.
            let is_moved = run.letter.spacing != 0
                || self.line.stretch != 0 && at > run.from && units[at - 1] == 0x20;
            if was != is_chosen || is_moved && !is_low(unit) {
                flush(&mut text, start, was);
            }
            if text.is_empty() {
                start = at;
            }
            text.push(seen);
        }
        flush(&mut text, start, is_chosen);
    }

    /// Underline and strikethrough.
    fn decorate(&self, measure: &Measure, run: &Run) {
        const WORDS: u8 = 2;
        let letter = &run.letter;
        let is_link = letter.has(effect::LINK);
        let is_under = letter.has(effect::UNDERLINE) || is_link;
        let is_struck = letter.has(effect::STRIKE_OUT) || letter.extra & extra::DOUBLE_STRIKE != 0;
        if !is_under && !is_struck || letter.has(effect::HIDDEN) {
            return;
        }
        let units = &measure.document.text()[run.from..run.to];
        let is_drawn = |at: usize| {
            let unit = units[at - run.from];
            let skips = letter.underline == WORDS && !is_struck;
            !matches!(unit, END | LINE) && !(skips && is_space(unit))
        };
        let mut at = run.from;
        while at < run.to {
            let is_chosen = self.is_chosen(at);
            let start = at;
            while at < run.to && is_drawn(at) && self.is_chosen(at) == is_chosen {
                at += 1;
            }
            if start == at {
                at += 1;
                continue;
            }
            let (left, right) = (self.x(start), self.x(at));
            let color = self.color(letter, is_chosen);
            let base = self.base - run.raise;
            let thick = (run.height / 18).max(1);
            if is_under {
                let kind = if letter.has(effect::UNDERLINE) {
                    letter.underline
                } else {
                    1
                };
                let own = self
                    .look
                    .colors
                    .get(letter.underline_color.wrapping_sub(1) as usize);
                let color = own.copied().filter(|_| !is_chosen).unwrap_or(color);
                underline(
                    self.context,
                    (left, right),
                    base + thick,
                    thick,
                    kind,
                    color,
                );
            }
            if is_struck {
                let y = base - (run.ascent - run.raise) * 3 / 10;
                let lines = match letter.extra & extra::DOUBLE_STRIKE {
                    0 => 0..1,
                    _ => -1..1,
                };
                for step in lines {
                    let y = y + 2 * thick * step;
                    draw::fill(self.context, &Rect::new(left, y, right, y + thick), color);
                }
            }
        }
    }
}

/// Those of `bUnderlineColor`, from 1.
pub const EFFECT_COLORS: [u32; 16] = [
    0x00_0000, 0xFF_0000, 0xFF_FF00, 0x00_FF00, 0xFF_00FF, 0x00_00FF, 0x00_FFFF, 0xFF_FFFF,
    0x80_0000, 0x80_8000, 0x00_8000, 0x80_0080, 0x00_0080, 0x00_8080, 0x80_8080, 0xC0_C0C0,
];

/// Line in one of the `bUnderlineType` styles.
fn underline(context: u64, (left, right): (i32, i32), y: i32, thick: i32, kind: u8, color: u32) {
    const DOUBLE: u8 = 3;
    const WAVE: u8 = 8;
    const THICK: u8 = 9;
    const DOUBLE_WAVE: u8 = 11;
    const HEAVY_WAVE: u8 = 12;
    let line = |from: i32, to: i32, y: i32, thick: i32| {
        draw::fill(
            context,
            &Rect::new(from, y, to.min(right), y + thick),
            color,
        );
    };
    // What is drawn and what is skipped, in turns.
    let pattern: &[i32] = match kind {
        4 | 13 => &[1, 1],
        5 | 14 => &[4, 2],
        6 | 15 => &[4, 2, 1, 2],
        7 | 16 => &[4, 2, 1, 2, 1, 2],
        17 | 18 => &[8, 3],
        _ => &[],
    };
    match kind {
        DOUBLE => {
            line(left, right, y, thick);
            line(left, right, y + 2 * thick, thick);
        }
        THICK => line(left, right, y, 2 * thick),
        WAVE | DOUBLE_WAVE | HEAVY_WAVE => {
            for x in left..right {
                let rise = [0, 1, 2, 1][(x & 3) as usize];
                line(x, x + 1, y + rise, thick);
            }
        }
        _ if pattern.is_empty() => line(left, right, y, thick),
        _ => {
            let mut x = left;
            for (index, &part) in pattern.iter().cycle().enumerate() {
                if x >= right {
                    break;
                }
                if index % 2 == 0 {
                    line(x, x + part * thick, y, thick);
                }
                x += part * thick;
            }
        }
    }
}

/// The lines that fall between two heights.
pub fn lines_between(layout: &Layout, top: i32, bottom: i32) -> Range<usize> {
    let end = layout.lines.partition_point(|line| line.top < bottom);
    let first = layout.lines[..end].partition_point(|line| line.top + line.height <= top);
    first..end
}

pub fn paint(window: u64, given: u64) {
    draw::paint(window, given, 0, |context, _, update| {
        if let Some(rich) = rich(window) {
            paint_part(rich, context, update);
        }
    });
}

/// Draws what falls in a part, with its background if it has one.
pub fn paint_part(rich: &mut Rich, context: u64, update: &Rect) {
    if host(rich.window).is_none_or(|host| !host.is_clear.get()) {
        draw::fill(context, update, rich.back_color());
    }
    let (area, origin) = (rich.area(), rich.origin());
    let look = Look {
        text: rich.text_color(),
        selection: rich.shows_selection().then(|| rich.range()),
        colors: rich.effect_colors,
    };
    // The caret fits in the border, and scrolled text does not leave its place.
    let area = Rect::new(area.left - 1, area.top, area.right + 1, area.bottom);
    draw::clipped(context, &area, || {
        rich.measuring(|layout, measure| {
            let (top, bottom) = (update.top.max(area.top), update.bottom.min(area.bottom));
            let lines = lines_between(layout, top - origin.y, bottom - origin.y);
            draw_lines(context, measure, &layout.lines[lines], origin, &look);
        });
    });
}

/// The border, if it has one: a line that says whether it has the keyboard.
pub fn paint_edge(window: u64) {
    const EX_STYLE: i32 = -20;
    const CLIENT_EDGE: i64 = 0x200;
    if host(window).is_some() {
        return;
    }
    let Some(rich) = rich(window) else { return };
    // SAFETY: it only reads a number.
    let ex_style = unsafe { GetWindowLongPtrW(window, EX_STYLE) };
    if style_of(window) & ws::BORDER == 0 && ex_style & CLIENT_EDGE == 0 {
        return;
    }
    let whole = place_in(window, 0);
    let corner = to_screen(window, 0, 0);
    let size = (corner.x - whole.left).max(1);
    let line = match (is_enabled(window), rich.has_focus) {
        (false, _) => theme::edge(),
        (true, true) => theme::accent(),
        (true, false) => 0x7A_7A7A,
    };
    let back = rich.back_color();
    // SAFETY: the context is given back here.
    unsafe {
        let context = GetWindowDC(window);
        for at in 0..size {
            let area = Rect::new(at, at, whole.width() - at, whole.height() - at);
            draw::frame(context, &area, if at == 0 { line } else { back });
        }
        ReleaseDC(window, context);
    }
}

// Scroll bars and caret.

/// Puts the scroll bars and the caret where they belong.
pub fn update(window: u64, show: bool) {
    const HORIZONTAL: i32 = 0;
    const VERTICAL: i32 = 1;
    const RANGE_PAGE_POSITION: u32 = 7;
    const KEEP: u32 = 8;
    for _ in 0..2 {
        let Some(rich) = rich(window) else { return };
        let area = rich.area();
        let keeps = style_of(window) & es::KEEP_BARS != 0;
        let width = if rich.wraps { 1 } else { rich.layout.width + 1 };
        let bar = |size: i32, page: i32, position: i32| ScrollInfo {
            size: size_of::<ScrollInfo>() as u32,
            mask: RANGE_PAGE_POSITION | if keeps { KEEP } else { 0 },
            minimum: 0,
            maximum: (size - 1).max(0),
            page: page.max(1) as u32,
            position,
            tracked: 0,
        };
        let sideways = bar(width, area.width() - rich.bar(), rich.scroll.x);
        let down = bar(rich.layout.height(), area.height(), rich.scroll.y);
        let bars = rich.bars;
        if let Some(host) = host(window) {
            host.set_bar(HORIZONTAL as usize, bars.0, &sideways);
            host.set_bar(VERTICAL as usize, bars.1, &down);
            break;
        }
        // SAFETY: the pointers are valid during each call. `WM_SIZE` may arrive.
        unsafe {
            if bars.0 {
                SetScrollInfo(window, HORIZONTAL, &sideways, 1);
            }
            if bars.1 {
                SetScrollInfo(window, VERTICAL, &down, 1);
            }
        }
        let Some(rich) = self::rich(window) else {
            return;
        };
        // With the scroll bar, or without it, the width may be different.
        let is_new = rich.fit();
        if show {
            rich.show_caret();
        }
        if !is_new && !rich.todo.view {
            break;
        }
        rich.todo.view = false;
    }
    place_caret(window);
}

fn place_caret(window: u64) {
    let Some(rich) = rich(window) else { return };
    // While something is dragged over, the caret says where it would be dropped.
    let landing = rich.drag.landing();
    if !rich.has_focus && landing.is_none() {
        return rich.drop_caret();
    }
    let place = match landing {
        Some((at, at_end)) => {
            let at = at.min(rich.document.length());
            rich.caret_box_at(at, at_end, rich.letter_between(at, at))
        }
        None => rich.caret_box(),
    };
    let place = place.offset(rich.origin().x, rich.origin().y);
    let area = rich.area();
    let is_wanted = rich.model.caret.get() != crate::model::NO_CARET;
    let is_seen = is_wanted
        && (rich.is_empty() || landing.is_some())
        && place.bottom > area.top
        && place.top < area.bottom;
    if !is_seen {
        return rich.drop_caret();
    }
    let height = place.height();
    let is_new = rich.drag.caret.replace(height) != Some(height);
    if is_new {
        host::create_caret(window, height);
    }
    host::place_caret(window, place.left, place.top);
}

impl Rich {
    /// No caret until it is needed again.
    pub fn drop_caret(&mut self) {
        if self.drag.caret.take().is_some() {
            host::destroy_caret(self.window);
        }
    }
}
