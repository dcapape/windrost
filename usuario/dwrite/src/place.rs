//! Arranges the glyph clusters of a text into lines and puts each one in its place.
//!
//! Here everything goes as if writing from side to side: in columns, `x` is how far down a cluster
//! is and the `top` of a line, its left edge. `Placed::tell` sets it straight.

use crate::face;
use crate::format::{Paragraph, Spacing};
use crate::object::method;
use crate::raster::SLANT;
use crate::shape::{
    BACKWARDS, CAN_WRAP, Cluster, DELIMITER, Glyph, Kind, NEWLINE, Run, SPACE, Shaped, Whole,
    object_size,
};
use crate::upright::{self, Turn};
use alloc::vec::Vec;
use core::ops::Range;

/// `DWRITE_TEXT_ALIGNMENT`.
const TRAILING: u32 = 1;
const CENTER: u32 = 2;
const JUSTIFIED: u32 = 3;
/// `DWRITE_WORD_WRAPPING`.
const WRAP: u32 = 0;
const NO_WRAP: u32 = 1;
const WHOLE_WORD: u32 = 3;
const CHARACTER: u32 = 4;
/// `DWRITE_TRIMMING_GRANULARITY_WORD`.
const WORD: u32 = 2;

pub struct Line {
    pub clusters: Range<usize>,
    /// Units of the text: all of them, the ones that are only trailing space and the ones that end
    /// it.
    pub length: usize,
    pub trailing: usize,
    pub newline: usize,
    pub start: usize,
    pub top: f32,
    pub height: f32,
    pub baseline: f32,
    pub is_trimmed: bool,
    /// There are more lines after it, which are not seen.
    pub is_cut: bool,
    /// It does not fit vertically: it is not seen.
    pub is_hidden: bool,
    /// Where the text that is not seen starts, and where the sign that says so is.
    pub sign: Option<Sign>,
    /// Where its text starts.
    pub left: f32,
}

pub struct Sign {
    pub start: usize,
    pub x: f32,
    pub level: u8,
}

/// Where a cluster has fallen.
#[derive(Clone, Default)]
pub struct Spot {
    pub line: usize,
    pub x: f32,
    pub width: f32,
    /// The level it has been ordered with.
    pub level: u8,
    pub is_hidden: bool,
}

impl Spot {
    /// Where it is entered and where it is left, depending on which way writing goes.
    pub fn edges(&self) -> [f32; 2] {
        let edges = [self.x, self.x + self.width];
        match self.level % 2 {
            0 => edges,
            _ => [edges[1], edges[0]],
        }
    }
}

/// What is painted in one go.
pub struct Piece {
    pub run: usize,
    pub line: usize,
    pub clusters: Range<usize>,
    pub turn: Turn,
    pub x: f32,
    pub width: f32,
    pub glyphs: Vec<Glyph>,
    pub is_trailing: bool,
}

impl Piece {
    pub fn is_backwards(&self) -> bool {
        self.turn.order % 2 == 1
    }
}

/// Which way the letters and the lines go.
#[derive(Clone, Copy)]
pub struct Axes {
    /// In columns, whether all the letters that can be are put upright.
    pub stacked: Option<bool>,
    /// The lines go from bottom to top, or the columns from right to left.
    pub is_reversed: bool,
}

impl Axes {
    /// `None` if the lines would go in the same direction as the letters.
    pub fn of(paragraph: &Paragraph) -> Option<Self> {
        let is_vertical = paragraph.is_vertical();
        (is_vertical == (paragraph.flow >= 2)).then_some(Self {
            stacked: is_vertical.then_some(paragraph.vertical == 1),
            // Columns go the opposite way to lines: `RIGHT_TO_LEFT` is 3.
            is_reversed: paragraph.flow % 2 == 1,
        })
    }

    pub fn is_vertical(&self) -> bool {
        self.stacked.is_some()
    }

    /// Width and height, or the other way round.
    pub fn swap(&self, [a, b]: [f32; 2]) -> [f32; 2] {
        if self.is_vertical() { [b, a] } else { [a, b] }
    }
}

pub struct Placed {
    pub axes: Axes,
    /// How much further below the baseline the sign that text is missing goes.
    pub drop: f32,
    pub runs: Vec<Run>,
    pub clusters: Vec<Cluster>,
    pub spots: Vec<Spot>,
    pub lines: Vec<Line>,
    pub pieces: Vec<Piece>,
    /// What the sign that text is missing measures.
    pub sign: [f32; 3],
    /// Left, top, width without the trailing spaces, with them, and height.
    pub area: [f32; 5],
    /// How many pieces of a single direction a line is split into, at most.
    pub levels: usize,
}

/// What a line with nothing on it measures: the same as its font.
pub type Empty = (f32, f32, f32);

pub unsafe fn place(
    text: Shaped,
    paragraph: &Paragraph,
    axes: Axes,
    room: [f32; 2],
    base: u8,
    empty: Empty,
    end: usize,
) -> Placed {
    let room = axes.swap(room);
    let sign = match *paragraph.sign {
        0 => [0.0; 3],
        sign => unsafe { object_size(sign) },
    };
    let count = text.clusters.len();
    let mut placed = Placed {
        axes,
        drop: empty.2,
        runs: text.runs,
        clusters: text.clusters,
        spots: alloc::vec![Spot::default(); count],
        lines: Vec::new(),
        pieces: Vec::new(),
        sign,
        area: [0.0; 5],
        levels: 1,
    };
    placed.split(paragraph, room, empty, end);
    placed.hide(paragraph, room);
    for line in 0..placed.lines.len() {
        placed.arrange(line, paragraph, room[0], base);
    }
    placed.finish(paragraph, room, base);
    placed
}

/// What is added on each side of a cluster to fill the line.
type Pads = Vec<[f32; 2]>;

impl Placed {
    /// Splits the text into lines.
    fn split(&mut self, paragraph: &Paragraph, room: [f32; 2], empty: Empty, end: usize) {
        let mut first = 0;
        let mut top = 0.0;
        loop {
            let is_last_seen = !paragraph.last_wraps && {
                let height = self.lines.last().map_or(empty.0 + empty.1, |l| l.height);
                top + height * 2.0 > room[1]
            };
            let wrap = match paragraph.wrap {
                _ if is_last_seen => NO_WRAP,
                // A word that does not fit is trimmed instead of being split.
                WRAP if paragraph.trimming[0] != 0 => WHOLE_WORD,
                wrap => wrap,
            };
            let last = self.fill(first, wrap, paragraph.tab, room[0]);
            let line = self.line(first..last, &paragraph.spacing, top, empty, end);
            let is_ended = line.newline > 0;
            top += line.height;
            self.lines.push(line);
            first = last;
            if first == self.clusters.len() && !is_ended {
                break;
            }
        }
    }

    /// Up to which cluster the line that starts at that one goes.
    fn fill(&mut self, first: usize, wrap: u32, tab: f32, room: f32) -> usize {
        let mut x = 0.0;
        let mut chance = None;
        for at in first..self.clusters.len() {
            if self.runs[self.clusters[at].run].kind == Kind::Tab {
                let stops = crate::raster::floor(x / tab) + 1;
                self.clusters[at].width = stops as f32 * tab - x;
            }
            let cluster = &self.clusters[at];
            // Trailing spaces can go outside, and so can tabs.
            let is_over = x + cluster.width > room && cluster.flags & SPACE == 0;
            if is_over && at > first && wrap != NO_WRAP {
                if wrap == CHARACTER {
                    return at;
                }
                match chance {
                    Some(chance) => return chance,
                    None if wrap != WHOLE_WORD => return at,
                    None => {}
                }
            }
            x += cluster.width;
            if cluster.flags & NEWLINE != 0 {
                return at + 1;
            }
            if cluster.flags & CAN_WRAP != 0 {
                chance = Some(at + 1);
            }
        }
        self.clusters.len()
    }

    fn line(
        &self,
        clusters: Range<usize>,
        spacing: &Spacing,
        top: f32,
        empty: Empty,
        end: usize,
    ) -> Line {
        let inside = &self.clusters[clusters.clone()];
        let units = |clusters: &[Cluster]| clusters.iter().map(|c| c.length).sum::<usize>();
        let spaces = inside.iter().rev().take_while(|c| self.hangs(c));
        let ends = inside.iter().rev();
        let ends = ends.take_while(|c| self.runs[c.run].kind == Kind::Break);
        let trailing = inside.len() - spaces.count();
        let newline = inside.len() - ends.count();
        let mut runs: Vec<usize> = inside.iter().map(|c| c.run).collect();
        runs.dedup();
        let tallest = runs.iter().map(|&run| &self.runs[run]);
        let reach = tallest.map(|run| (run.ascent, run.descent));
        let reach = reach.reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)));
        let (ascent, descent) = reach.unwrap_or((empty.0, empty.1));
        let (height, baseline) = spacing.apply(ascent, descent);
        Line {
            start: inside.first().map_or(end, |c| c.start),
            length: units(inside),
            trailing: units(&inside[trailing..]),
            newline: units(&inside[newline..]),
            clusters,
            top,
            height,
            baseline,
            is_trimmed: false,
            is_cut: false,
            is_hidden: false,
            sign: None,
            left: 0.0,
        }
    }

    /// Decides which lines do not fit vertically and which ones have text missing.
    fn hide(&mut self, paragraph: &Paragraph, room: [f32; 2]) {
        if paragraph.trimming[0] == 0 {
            return;
        }
        let shown = self.lines.iter().enumerate();
        let shown = shown.take_while(|(at, line)| *at == 0 || line.top + line.height <= room[1]);
        let shown = shown.count();
        let bottom = self.lines[shown - 1].top + self.lines[shown - 1].height;
        for line in &mut self.lines[shown..] {
            line.is_hidden = true;
            line.is_trimmed = true;
            (line.top, line.height, line.baseline) = (bottom, 0.0, 0.0);
        }
        let is_cut = shown < self.lines.len();
        self.lines[shown - 1].is_cut = is_cut;
        for at in 0..shown {
            let line = &self.lines[at];
            let inside = &self.clusters[self.without_end(line)];
            let width: f32 = inside.iter().map(|c| c.width).sum();
            if width > room[0] || is_cut && at + 1 == shown {
                self.lines[at].is_trimmed = true;
            }
        }
    }

    /// Whether at the end of a line it can go outside without counting.
    fn hangs(&self, cluster: &Cluster) -> bool {
        let kind = self.runs[cluster.run].kind;
        cluster.flags & SPACE != 0 && kind != Kind::Tab
    }

    /// The clusters of a line, without the trailing spaces.
    fn without_end(&self, line: &Line) -> Range<usize> {
        let inside = &self.clusters[line.clusters.clone()];
        let spaces = inside.iter().rev().take_while(|c| self.hangs(c));
        line.clusters.start..line.clusters.end - spaces.count()
    }

    /// The clusters of a trimmed line that are not seen.
    fn cut(&self, line: &Line, paragraph: &Paragraph, room: f32) -> Range<usize> {
        let [granularity, delimiter, count] = paragraph.trimming;
        let mut inside = self.without_end(line);
        let mut room = room - self.sign[0];
        // The end that is kept, from that delimiter.
        let mut end = line.clusters.end;
        if delimiter != 0 && count > 0 {
            let is_one = |at: &usize| self.clusters[*at].flags & DELIMITER != 0;
            let found = inside.clone().rev().filter(is_one).nth(count as usize - 1);
            if let Some(found) = found {
                let kept = &self.clusters[found..inside.end];
                let width: f32 = kept.iter().map(|c| c.width).sum();
                if width < room {
                    room -= width;
                    inside.end = found;
                    end = found;
                }
            }
        }
        let start = inside.start;
        let mut x = 0.0;
        let mut last = start;
        for at in inside {
            let cluster = &self.clusters[at];
            x += cluster.width;
            if x > room {
                break;
            }
            if granularity != WORD || cluster.flags & CAN_WRAP != 0 {
                last = at + 1;
            }
        }
        // If more lines follow, something of this one is missing too.
        if line.is_cut && end == line.clusters.end {
            last = last.min(end - 1);
        }
        // At least one letter is seen.
        let last = last.max(start + 1).min(end);
        let seen = self.clusters[start..last].iter().rev();
        let spaces = seen.take_while(|c| c.flags & SPACE != 0).count();
        last - spaces..end
    }

    /// Puts the clusters of a line from left to right.
    fn arrange(&mut self, at: usize, paragraph: &Paragraph, room: f32, base: u8) {
        let line = &self.lines[at];
        let all = line.clusters.clone();
        let text = self.without_end(line);
        let is_backwards = base % 2 == 1;
        let hidden = match (line.is_hidden, line.is_trimmed) {
            (true, _) => all.clone(),
            (_, true) => self.cut(line, paragraph, room),
            _ => all.end..all.end,
        };
        let has_sign = !line.is_hidden && line.is_trimmed && *paragraph.sign != 0;
        let base_turn = |is_upright: bool| match self.axes.stacked {
            Some(is_stacked) => Turn::of(is_upright, base, is_stacked),
            None => upright::flat(base),
        };
        let own = base_turn(false);
        let is_whole = at + 1 < self.lines.len() && line.newline == 0 && !line.is_trimmed;
        let sum = |clusters: &[Cluster]| clusters.iter().map(|c| c.width).sum::<f32>();
        let mut width = if hidden.is_empty() {
            sum(&self.clusters[text.clone()])
        } else {
            let sign = if has_sign { self.sign[0] } else { 0.0 };
            sum(&self.clusters[all.start..hidden.start])
                + sign
                + sum(&self.clusters[hidden.end..all.end])
        };
        let mut pads: Pads = Vec::new();
        if paragraph.align == JUSTIFIED && is_whole && width < room {
            pads = self.stretch(text.clone(), room - width);
            width += pads.iter().flatten().sum::<f32>();
        }
        let left = match (paragraph.align, is_backwards) {
            (TRAILING, false) => room - width,
            (CENTER, _) => (room - width) / 2.0,
            (TRAILING, true) => 0.0,
            (_, false) => 0.0,
            (_, true) => room - width,
        };
        // The pieces, in text order. The one for the sign has no run.
        let mut parts: Vec<Part> = Vec::new();
        for cluster in all.clone() {
            if cluster == hidden.start && has_sign {
                parts.push(Part::sign(cluster, own, self.sign[0]));
            }
            if hidden.contains(&cluster) {
                parts.push(Part::hidden(cluster, own));
                continue;
            }
            let one = &self.clusters[cluster];
            let is_trailing = cluster >= text.end;
            let turn = self.runs[one.run].turn;
            let turn = match is_trailing {
                true => base_turn(turn.is_upright),
                false => turn,
            };
            let pad = pads.get(cluster.wrapping_sub(text.start));
            let [before, after] = pad.copied().unwrap_or_default();
            let width = one.width + before + after;
            match parts.last_mut() {
                Some(part) if part.takes(one.run, turn, is_trailing) => {
                    part.clusters.end += 1;
                    part.width += width;
                }
                _ => parts.push(Part {
                    clusters: cluster..cluster + 1,
                    run: Some(one.run),
                    turn,
                    width,
                    is_trailing,
                    is_sign: false,
                }),
            }
        }
        if has_sign && hidden.start == all.end {
            parts.push(Part::sign(all.end, own, self.sign[0]));
        }
        let seen = parts.iter().filter(|part| part.run.is_some());
        let mut levels: Vec<u8> = seen.map(|part| part.turn.level).collect();
        levels.dedup();
        self.levels = self.levels.max(levels.len());
        let order = visual(&parts.iter().map(|part| part.turn.order).collect::<Vec<_>>());
        // Trailing spaces go outside on the side writing goes towards.
        let ending: f32 = parts
            .iter()
            .filter(|part| part.is_trailing)
            .map(|part| part.width)
            .sum();
        let mut x = if is_backwards { left - ending } else { left };
        let mut places = alloc::vec![0.0; parts.len()];
        for part in order {
            places[part] = x;
            x += parts[part].width;
        }
        self.lines[at].left = match is_backwards {
            true => left + width,
            false => left,
        };
        for (part, x) in parts.iter().zip(places) {
            self.put(at, part, x, &pads, text.start);
        }
    }

    fn put(&mut self, line: usize, part: &Part, left: f32, pads: &Pads, first: usize) {
        if part.is_sign {
            let hidden = self.clusters.get(part.clusters.start);
            let end = self.lines[line].start + self.lines[line].length;
            self.lines[line].sign = Some(Sign {
                start: hidden.map_or(end, |c| c.start),
                x: left,
                level: part.turn.order,
            });
            return;
        }
        let is_backwards = part.turn.order % 2 == 1;
        let mut x = if is_backwards {
            left + part.width
        } else {
            left
        };
        let mut glyphs = Vec::new();
        for at in part.clusters.clone() {
            let cluster = &self.clusters[at];
            let pad = pads.get(at.wrapping_sub(first));
            let [before, after] = pad.copied().unwrap_or_default();
            let width = match part.run {
                Some(_) => cluster.width + before + after,
                None => 0.0,
            };
            if is_backwards {
                x -= width;
            }
            self.spots[at] = Spot {
                line,
                x,
                width,
                level: part.turn.order,
                is_hidden: part.run.is_none(),
            };
            if !is_backwards {
                x += width;
            }
            let count = cluster.glyphs.len();
            let own = &self.runs[cluster.run].glyphs[cluster.glyphs.clone()];
            glyphs.extend(own.iter().enumerate().map(|(at, glyph)| {
                let more = if at + 1 == count { before + after } else { 0.0 };
                Glyph {
                    id: glyph.id,
                    advance: glyph.advance + more,
                    offset: [glyph.offset[0] + before, glyph.offset[1]],
                }
            }));
        }
        if let Some(run) = part.run {
            self.pieces.push(Piece {
                run,
                line,
                clusters: part.clusters.clone(),
                turn: part.turn,
                x: left,
                width: part.width,
                glyphs,
                is_trailing: part.is_trailing,
            });
        }
    }

    /// Distributes what is left over: first, up to half a letter in each space, and the rest
    /// between the letters, on both sides of each one except at the edges.
    fn stretch(&self, text: Range<usize>, spare: f32) -> Pads {
        const SPACE_LIMIT: f32 = 0.5;
        const LETTER_LIMIT: f32 = 0.125;
        let clusters = &self.clusters[text];
        let size = |cluster: &Cluster| self.runs[cluster.run].size;
        let is_space = |cluster: &&Cluster| cluster.flags & SPACE != 0;
        let mut pads = alloc::vec![[0.0; 2]; clusters.len()];
        let wanted: f32 = clusters
            .iter()
            .filter(is_space)
            .map(|c| size(c) * SPACE_LIMIT)
            .sum();
        let part = |wanted: f32, spare: f32| match wanted > spare {
            true => spare / wanted,
            false => 1.0,
        };
        let share = part(wanted, spare);
        for (cluster, pad) in clusters.iter().zip(&mut pads) {
            if is_space(&cluster) {
                pad[1] = size(cluster) * SPACE_LIMIT * share;
            }
        }
        let spare = spare - wanted * share;
        let last = clusters.len().saturating_sub(1);
        let sides = |at: usize| [at > 0, at < last];
        let letters = clusters.iter().enumerate();
        let letters: Vec<_> = letters.filter(|(_, c)| !is_space(c)).collect();
        let wanted: f32 = letters
            .iter()
            .map(|(at, c)| {
                let count = sides(*at).into_iter().filter(|&side| side).count();
                size(c) * LETTER_LIMIT * count as f32
            })
            .sum();
        let share = part(wanted, spare);
        for (at, cluster) in letters {
            let own = sides(at).map(|side| f32::from(side as u8));
            pads[at] = own.map(|own| own * size(cluster) * LETTER_LIMIT * share);
        }
        pads
    }

    fn finish(&mut self, paragraph: &Paragraph, room: [f32; 2], base: u8) {
        // `DWRITE_PARAGRAPH_ALIGNMENT`.
        const FAR: u32 = 1;
        const MIDDLE: u32 = 2;
        let height: f32 = self.lines.iter().map(|line| line.height).sum();
        let top = match paragraph.paragraph {
            FAR => room[1] - height,
            MIDDLE => (room[1] - height) / 2.0,
            _ => 0.0,
        };
        for line in &mut self.lines {
            line.top += top;
            if self.axes.is_reversed {
                line.top = room[1] - line.top - line.height;
            }
        }
        let top = match self.axes.is_reversed {
            true => room[1] - top - height,
            false => top,
        };
        // What it takes up, without the trailing spaces and with them.
        let mut text: Option<[f32; 2]> = None;
        let mut whole: Option<[f32; 2]> = None;
        let grow = |area: &mut Option<[f32; 2]>, left: f32, width: f32| {
            let [from, to] = area.unwrap_or([left, left]);
            *area = Some([from.min(left), to.max(left + width)]);
        };
        for piece in &self.pieces {
            if !piece.is_trailing {
                grow(&mut text, piece.x, piece.width);
            }
            grow(&mut whole, piece.x, piece.width);
        }
        for line in &self.lines {
            if let Some(sign) = &line.sign {
                grow(&mut text, sign.x, self.sign[0]);
                grow(&mut whole, sign.x, self.sign[0]);
            } else if line.clusters.is_empty() {
                grow(&mut whole, line.left, 0.0);
            }
        }
        let edge = match base % 2 {
            0 => 0.0,
            _ => room[0],
        };
        let [left, right] = whole.unwrap_or([edge; 2]);
        let [from, to] = text.unwrap_or([left; 2]);
        self.area = [left, top, to - from, right - left, height];
    }

    /// The top edge (in columns, the left one) of something that rises and descends that much on a
    /// line.
    pub fn across(&self, line: &Line, ascent: f32, descent: f32) -> f32 {
        match self.axes.is_vertical() {
            true => line.top + line.height - line.baseline - descent,
            false => line.top + line.baseline - ascent,
        }
    }

    pub fn sign_top(&self, line: &Line) -> f32 {
        let [_, height, baseline] = self.sign;
        self.across(line, baseline - self.drop, height - baseline + self.drop)
    }

    /// Where the baseline of some glyphs rotated by those quarter turns is. For the upright ones,
    /// at their middle.
    pub fn baseline(&self, line: &Line, drop: f32, angle: u8) -> f32 {
        let middle = self.across(line, 0.0, 0.0);
        match angle {
            1 => middle - drop,
            3 => middle + drop,
            _ => middle,
        }
    }

    /// The cluster that has that character.
    pub fn cluster_at(&self, at: usize) -> Option<usize> {
        let next = self.clusters.partition_point(|c| c.start + c.length <= at);
        (next < self.clusters.len()).then_some(next)
    }

    /// The narrowest it can be made without splitting any word.
    pub fn least(&self) -> f32 {
        let mut widest = 0.0f32;
        let (mut x, mut width) = (0.0, 0.0);
        for cluster in &self.clusters {
            x += cluster.width;
            if cluster.flags & SPACE == 0 {
                width = x;
            }
            if cluster.flags & CAN_WRAP != 0 {
                widest = widest.max(width);
                (x, width) = (0.0, 0.0);
            }
        }
        widest.max(width)
    }

    /// `DWRITE_CLUSTER_METRICS` of each cluster: width, units and what it is.
    pub fn told(&self) -> impl Iterator<Item = (f32, u16, u16)> {
        self.clusters.iter().zip(&self.spots).map(|(c, spot)| {
            let backwards = if spot.level % 2 == 1 { BACKWARDS } else { 0 };
            let width = if spot.is_hidden { c.width } else { spot.width };
            (width, c.length as u16, c.flags & !DELIMITER | backwards)
        })
    }

    /// `DWRITE_OVERHANG_METRICS`: how far the ink of an object goes outside its place, which in
    /// columns is rotated.
    unsafe fn object_ink(&self, object: u64, from: [f32; 2], size: [f32; 2]) -> [f32; 4] {
        type Ink = unsafe extern "system" fn(u64, *mut [f32; 4]) -> i32;
        let mut over = [0.0; 4];
        if object != 0 {
            unsafe { method::<Ink>(object, 5)(object, &mut over) };
        }
        if self.axes.is_vertical() {
            let [left, top, right, bottom] = over;
            over = [bottom, left, top, right];
        }
        let ([x, y], [width, height]) = (self.axes.swap(from), self.axes.swap(size));
        let [left, top, right, bottom] = over;
        [x - left, y - top, x + width + right, y + height + bottom]
    }

    /// How far the ink reaches: left, top, right and bottom.
    pub unsafe fn ink(&self, looks: &dyn Fn(usize) -> u64, sign: u64, density: Whole) -> [f32; 4] {
        let mut ink: Option<[f32; 4]> = None;
        let mut grow = |area: [f32; 4]| {
            let [left, top, right, bottom] = ink.unwrap_or(area);
            ink = Some([
                left.min(area[0]),
                top.min(area[1]),
                right.max(area[2]),
                bottom.max(area[3]),
            ]);
        };
        for piece in &self.pieces {
            let run = &self.runs[piece.run];
            let line = &self.lines[piece.line];
            if run.kind == Kind::Object {
                let top = self.across(line, run.ascent, run.descent);
                let size = [piece.width, run.ascent + run.descent];
                grow(unsafe { self.object_ink(looks(run.look), [piece.x, top], size) });
            }
            let baseline = self.baseline(line, run.drop, piece.turn.angle);
            let scale = run.size / run.font.units();
            let is_backwards = piece.is_backwards();
            let mut pen = piece.x + if is_backwards { piece.width } else { 0.0 };
            for glyph in &piece.glyphs {
                let start = match is_backwards {
                    true => pen - glyph.advance - glyph.offset[0],
                    false => pen + glyph.offset[0],
                };
                pen += if is_backwards {
                    -glyph.advance
                } else {
                    glyph.advance
                };
                if run.font.bounds(glyph.id).is_none() {
                    continue;
                }
                let own = match density {
                    Some(density) => {
                        let is_turned = self.axes.is_vertical();
                        face::in_pixels(run.font, glyph.id, scale * density, is_turned)
                    }
                    None => face::design(run.font, glyph.id),
                };
                let width = own.width as i32;
                let bottom = own.bottom + own.base - own.height as i32;
                let sides = [own.left, bottom, width - own.right, own.base - own.top];
                let [left, bottom, right, top] = sides.map(|side| side as f32 * scale);
                let up = glyph.offset[1];
                grow(match (self.axes.is_vertical(), piece.turn.angle) {
                    (false, _) => {
                        let y = baseline - up;
                        [start + left, y - top, start + right, y - bottom]
                    }
                    (_, 1) => {
                        let x = baseline + up;
                        [x + bottom, start + left, x + top, start + right]
                    }
                    (_, 3) => {
                        let (x, end) = (baseline - up, start + glyph.advance);
                        [x - top, end - right, x - bottom, end - left]
                    }
                    _ => {
                        // Simulated italics, when upright, slant downwards.
                        let half = width as f32 * scale / 2.0;
                        let slant = if run.font.is_simulated { SLANT } else { 0.0 };
                        let (left, right) = (left - bottom * slant, right - top * slant);
                        let (high, low) = ((left - half) * slant, (right - half) * slant);
                        let (top, bottom) = (top - high, bottom - low);
                        let x = baseline + up - half;
                        let y = start + own.base as f32 * scale;
                        [x + left, y - top, x + right, y - bottom]
                    }
                });
            }
        }
        for line in &self.lines {
            if let Some(own) = &line.sign {
                let from = [own.x, self.sign_top(line)];
                grow(unsafe { self.object_ink(sign, from, [self.sign[0], self.sign[1]]) });
            }
        }
        ink.unwrap_or_default()
    }
}

/// Consecutive clusters of a line that go together.
struct Part {
    clusters: Range<usize>,
    /// None, for the sign and for what is not seen.
    run: Option<usize>,
    turn: Turn,
    width: f32,
    is_trailing: bool,
    is_sign: bool,
}

impl Part {
    fn sign(at: usize, turn: Turn, width: f32) -> Self {
        Self {
            clusters: at..at,
            run: None,
            turn,
            width,
            is_trailing: false,
            is_sign: true,
        }
    }

    fn hidden(at: usize, turn: Turn) -> Self {
        Self {
            clusters: at..at + 1,
            is_sign: false,
            ..Self::sign(at, turn, 0.0)
        }
    }

    fn takes(&self, run: usize, turn: Turn, is_trailing: bool) -> bool {
        self.run == Some(run) && self.turn == turn && self.is_trailing == is_trailing
    }
}

/// The order in which some pieces with those levels go from left to right.
pub fn visual(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let highest = levels.iter().copied().max().unwrap_or(0);
    for level in (1..=highest).rev() {
        let mut at = 0;
        while at < order.len() {
            let is_over = |&&part: &&usize| levels[part] >= level;
            let count = order[at..].iter().take_while(is_over).count();
            order[at..at + count].reverse();
            at += count.max(1);
        }
    }
    order
}
