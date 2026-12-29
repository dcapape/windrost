//! A whole line at once (`ScriptString*`): splitting it, placing it and drawing it.

use crate::positions::{breaks, logical_widths, unit_at};
use crate::scripts::{itemize, order};
use crate::shape::{ExtTextOutW, GLYPH_INDEX, advances, height, shape};
use crate::*;
use alloc::boxed::Box;
use alloc::vec::Vec;

/// `SSA_*`.
mod flag {
    pub const PASSWORD: u32 = 1;
    pub const TAB: u32 = 2;
    pub const CLIP: u32 = 4;
    pub const FIT: u32 = 8;
    pub const RIGHT_TO_LEFT: u32 = 0x100;
}

/// A piece, in its place.
struct Piece {
    start: usize,
    end: usize,
    is_backward: bool,
    x: i32,
    glyphs: Vec<u16>,
    widths: Vec<i32>,
    /// Of each unit of the text.
    each: Vec<i32>,
}

/// What is behind a `SCRIPT_STRING_ANALYSIS`.
pub struct Line {
    context: u64,
    /// In the order they are seen.
    pieces: Vec<Piece>,
    count: i32,
    size: [i32; 2],
    breaks: Vec<u8>,
}

/// `SCRIPT_TABDEF`.
#[repr(C)]
pub struct Tabs {
    count: i32,
    scale: i32,
    stops: *const i32,
    origin: i32,
}

/// The next stop after `x`.
unsafe fn next_stop(tabs: *const Tabs, usual: i32, x: i32) -> i32 {
    // SAFETY: the caller guarantees it.
    let (stops, origin) = match unsafe { tabs.as_ref() } {
        Some(tabs) => (unsafe { list(tabs.stops, tabs.count) }, tabs.origin),
        None => (&[][..], 0),
    };
    let from_start = x - origin;
    // Only one is the distance between all of them.
    let step = match stops {
        [step] if *step > 0 => *step,
        _ => usual.max(1),
    };
    let known = stops.iter().filter(|_| stops.len() > 1);
    let next = known.copied().find(|&stop| stop > from_start);
    origin + next.unwrap_or((from_start.div_euclid(step) + 1) * step)
}

unsafe fn analyse(
    context: u64,
    text: &[u16],
    flags: u32,
    width: i32,
    state: Option<u16>,
    tabs: *const Tabs,
) -> Result<Line, i32> {
    const TAB: u16 = 9;
    let hidden;
    let text = match flags & flag::PASSWORD {
        0 => text,
        _ => {
            hidden = alloc::vec![b'*' as u16; text.len()];
            &hidden
        }
    };
    let base = (flags & flag::RIGHT_TO_LEFT != 0) as u16;
    let mut items = itemize(text, Some(state.unwrap_or(0) | base));
    if flags & flag::TAB != 0 {
        // Each tab in a piece of its own.
        let mut split: Vec<Item> = Vec::new();
        for (at, item) in items.iter().enumerate() {
            let end = items
                .get(at + 1)
                .map_or(text.len(), |next| next.start as usize);
            let mut was_tab = true;
            for (unit, &letter) in text.iter().enumerate().take(end).skip(item.start as usize) {
                let is_tab = letter == TAB;
                if is_tab || was_tab {
                    split.push(Item {
                        start: unit as i32,
                        analysis: item.analysis,
                    });
                }
                was_tab = is_tab;
            }
        }
        items = split;
    }
    let height = height(context).ok_or(E_FAIL)?;
    let levels: Vec<u8> = items
        .iter()
        .map(|item| (item.analysis.state & Analysis::LEVEL) as u8)
        .collect();
    let mut pieces = Vec::new();
    let mut x = 0;
    for index in order(&levels) {
        let start = items[index].start as usize;
        let end = items
            .get(index + 1)
            .map_or(text.len(), |next| next.start as usize);
        let mut analysis = items[index].analysis;
        let own = &text[start..end];
        let shaped = shape(context, own, analysis).or_else(|error| match error {
            // With the letters it has.
            NOT_IN_FONT => {
                analysis.script &= !Analysis::SCRIPT;
                shape(context, own, analysis)
            }
            error => Err(error),
        })?;
        let mut widths = advances(context, &shaped.glyphs, &shaped.attributes).ok_or(E_FAIL)?;
        if flags & flag::TAB != 0 && own == [TAB] {
            // SAFETY: the caller guarantees it.
            widths = alloc::vec![unsafe { next_stop(tabs, height * 4, x) } - x];
        }
        let each = logical_widths(&shaped.clusters, &widths, analysis.is_reversed());
        let whole: i32 = widths.iter().sum();
        pieces.push(Piece {
            start,
            end,
            is_backward: analysis.is_backward(),
            x,
            glyphs: shaped.glyphs,
            widths,
            each,
        });
        x += whole;
    }
    let mut line = Line {
        context,
        pieces,
        count: text.len() as i32,
        size: [x, height],
        breaks: breaks(text),
    };
    if flags & flag::CLIP != 0 && x > width {
        line.clip(width);
    } else if flags & flag::FIT != 0 && x != width {
        line.stretch(width - x);
    }
    Ok(line)
}

impl Line {
    /// How many units fit.
    fn clip(&mut self, width: i32) {
        let widths = self.widths();
        let mut left = width;
        let fit = widths.iter().take_while(|&&width| {
            left -= width;
            left >= 0
        });
        self.count = fit.count() as i32;
    }

    fn stretch(&mut self, missing: i32) {
        let mut left: i32 = self
            .pieces
            .iter()
            .map(|piece| piece.widths.len() as i32)
            .sum();
        let mut missing = missing;
        let mut x = 0;
        for piece in &mut self.pieces {
            piece.x = x;
            for width in &mut piece.widths {
                let share = (missing / left).max(-*width);
                *width += share;
                missing -= share;
                left -= 1;
                x += *width;
            }
            // One glyph for each unit, except in those of two.
            if piece.each.len() == piece.widths.len() {
                piece.each.clone_from(&piece.widths);
                if piece.is_backward {
                    piece.each.reverse();
                }
            }
        }
        self.size[0] = x;
    }

    /// Of each unit, in the order of the text.
    fn widths(&self) -> Vec<i32> {
        let mut widths = alloc::vec![0; self.breaks.len()];
        for piece in &self.pieces {
            widths[piece.start..piece.end].copy_from_slice(&piece.each);
        }
        widths
    }

    /// Where a unit starts or ends.
    fn place(&self, unit: usize, is_after: bool) -> i32 {
        let has = |piece: &&Piece| (piece.start..piece.end).contains(&unit);
        let Some(piece) = self.pieces.iter().find(has) else {
            return self.size[0];
        };
        let until = unit - piece.start + is_after as usize;
        let before: i32 = piece.each[..until].iter().sum();
        match piece.is_backward {
            true => piece.x + piece.each.iter().sum::<i32>() - before,
            false => piece.x + before,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptStringAnalyse(
    context: u64,
    text: *const u16,
    size: i32,
    _room: i32,
    charset: i32,
    flags: u32,
    width: i32,
    _control: *const u32,
    state: *const u16,
    _widths: *const i32,
    tabs: *const Tabs,
    _classes: *const u8,
    target: *mut *mut Line,
) -> i32 {
    /// The text is in UTF-16, and not in the bytes of a code page.
    const WIDE: i32 = -1;
    if context == 0 || text.is_null() || size <= 0 || target.is_null() || charset != WIDE {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = core::ptr::null_mut();
        let state = state.as_ref().copied();
        match analyse(context, list(text, size), flags, width, state, tabs) {
            Ok(line) => {
                *target = Box::into_raw(Box::new(line));
                S_OK
            }
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptStringFree(line: *mut *mut Line) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if line.is_null() || (*line).is_null() {
            return E_INVALIDARG;
        }
        drop(Box::from_raw(*line));
        *line = core::ptr::null_mut();
    }
    S_OK
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn SetTextColor(context: u64, color: u32) -> u32;
    fn SetBkColor(context: u64, color: u32) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetSysColor(which: i32) -> u32;
}

const CLIPPED: u32 = 4;
const OPAQUE: u32 = 2;

unsafe fn draw(line: &Line, x: i32, y: i32, options: u32, rect: *const Rect) -> bool {
    line.pieces.iter().enumerate().all(|(index, piece)| {
        // The background only once: it would erase the previous pieces.
        let options = match index {
            0 => options,
            _ if rect.is_null() => options,
            _ => options & !OPAQUE,
        };
        let size = piece.glyphs.len() as u32;
        let (glyphs, widths) = (piece.glyphs.as_ptr(), piece.widths.as_ptr());
        let options = options | GLYPH_INDEX;
        // SAFETY: the caller guarantees the context and the rectangle.
        unsafe {
            ExtTextOutW(
                line.context,
                x + piece.x,
                y,
                options,
                rect,
                glyphs,
                size,
                widths,
            ) != 0
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptStringOut(
    line: *const Line,
    x: i32,
    y: i32,
    options: u32,
    rect: *const Rect,
    selected_from: i32,
    selected_to: i32,
    is_disabled: i32,
) -> i32 {
    const HIGHLIGHT: i32 = 13;
    const HIGHLIGHT_TEXT: i32 = 14;
    const BUTTON: i32 = 15;
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(line) = line.as_ref() else {
            return E_INVALIDARG;
        };
        if !draw(line, x, y, options, rect) {
            return E_FAIL;
        }
        let selected =
            selected_from.max(0) as usize..(selected_to.max(0) as usize).min(line.breaks.len());
        if selected.is_empty() {
            return S_OK;
        }
        let back = if is_disabled != 0 { BUTTON } else { HIGHLIGHT };
        let old_back = SetBkColor(line.context, GetSysColor(back));
        let old_text = SetTextColor(line.context, GetSysColor(HIGHLIGHT_TEXT));
        // The same line on top, cut to what is selected of each piece.
        let mut is_good = true;
        for piece in &line.pieces {
            let (from, to) = (selected.start.max(piece.start), selected.end.min(piece.end));
            if from >= to {
                continue;
            }
            let ends = [line.place(from, false), line.place(to - 1, true)];
            let mut part = Rect {
                left: x + ends[0].min(ends[1]),
                top: y,
                right: x + ends[0].max(ends[1]),
                bottom: y + line.size[1],
            };
            if options & CLIPPED != 0
                && let Some(rect) = rect.as_ref()
            {
                part = Rect {
                    left: part.left.max(rect.left),
                    top: part.top.max(rect.top),
                    right: part.right.min(rect.right),
                    bottom: part.bottom.min(rect.bottom),
                };
            }
            if part.left < part.right && part.top < part.bottom {
                is_good &= draw(line, x, y, options | CLIPPED | OPAQUE, &part);
            }
        }
        SetBkColor(line.context, old_back);
        SetTextColor(line.context, old_text);
        if is_good { S_OK } else { E_FAIL }
    }
}

macro_rules! parts {
    ($($name:ident: $kind:ty = |$line:ident| $value:expr;)*) => { $(
        /// Lasts as long as the line.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(line: *const Line) -> *const $kind {
            // SAFETY: the caller guarantees it.
            unsafe { line.as_ref() }.map_or(core::ptr::null(), |$line| $value)
        }
    )* };
}

parts! {
    ScriptString_pSize: [i32; 2] = |line| &raw const line.size;
    ScriptString_pcOutChars: i32 = |line| &raw const line.count;
    ScriptString_pLogAttr: u8 = |line| line.breaks.as_ptr();
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptStringGetLogicalWidths(
    line: *const Line,
    target: *mut i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(line) = line.as_ref() else {
            return E_INVALIDARG;
        };
        fill(target, &line.widths());
    }
    S_OK
}

/// The place in which each unit is seen.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptStringGetOrder(line: *const Line, target: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(line) = line.as_ref().filter(|_| !target.is_null()) else {
            return E_INVALIDARG;
        };
        let mut seen = 0;
        for piece in &line.pieces {
            let mut units: Vec<usize> = (piece.start..piece.end).collect();
            if piece.is_backward {
                units.reverse();
            }
            for unit in units {
                target.add(unit).write(seen);
                seen += 1;
            }
        }
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptStringCPtoX(
    line: *const Line,
    unit: i32,
    is_after: i32,
    target: *mut i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(line) = line.as_ref().filter(|_| !target.is_null()) else {
            return E_INVALIDARG;
        };
        if unit < 0 || unit as usize > line.breaks.len() {
            return E_INVALIDARG;
        }
        *target = line.place(unit as usize, is_after != 0);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptStringXtoCP(
    line: *const Line,
    x: i32,
    unit: *mut i32,
    is_after: *mut i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(line) = line.as_ref().filter(|_| !unit.is_null()) else {
            return E_INVALIDARG;
        };
        let (mut found, mut after) = match x {
            ..0 => (-1, 1),
            _ => (line.breaks.len() as i32, 0),
        };
        for piece in &line.pieces {
            let width: i32 = piece.each.iter().sum();
            if (piece.x..piece.x + width).contains(&x) {
                let place = match piece.is_backward {
                    true => width - 1 - (x - piece.x),
                    false => x - piece.x,
                };
                let (at, is_after) = unit_at(&piece.each, place);
                (found, after) = (piece.start as i32 + at, is_after);
            }
        }
        *unit = found;
        if !is_after.is_null() {
            *is_after = after;
        }
    }
    S_OK
}

/// Are there characters that are not valid? They are drawn in any case.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptStringValidate(line: *const Line) -> i32 {
    if line.is_null() { E_INVALIDARG } else { S_OK }
}
