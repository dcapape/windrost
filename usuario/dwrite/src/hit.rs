//! What text is at each point, and where each piece of text is.

use crate::layout::data;
use crate::place::{Axes, Line, Placed, Sign};
use crate::shape::Kind;
use crate::{NO_ROOM, S_OK};
use alloc::vec::Vec;

/// `DWRITE_HIT_TEST_METRICS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HitMetrics {
    start: u32,
    length: u32,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    level: u32,
    is_text: i32,
    is_trimmed: i32,
}

impl HitMetrics {
    /// As seen in its box.
    fn seen(self, axes: Axes) -> Self {
        let [left, top] = axes.swap([self.left, self.top]);
        let [width, height] = axes.swap([self.width, self.height]);
        Self {
            left,
            top,
            width,
            height,
            ..self
        }
    }

    fn holds(&self, x: f32, y: f32) -> bool {
        (self.left..self.left + self.width).contains(&x)
            && (self.top..self.top + self.height).contains(&y)
    }
}

impl Placed {
    /// The place of a cluster, as tall as its glyphs.
    fn hit(&self, at: usize) -> HitMetrics {
        let (cluster, spot) = (&self.clusters[at], &self.spots[at]);
        let run = &self.runs[cluster.run];
        let line = &self.lines[spot.line];
        let (top, height) = match line.is_hidden {
            true => (line.top, 0.0),
            false => (
                self.across(line, run.ascent, run.descent),
                run.ascent + run.descent,
            ),
        };
        HitMetrics {
            start: cluster.start as u32,
            length: cluster.length as u32,
            left: spot.x,
            top,
            width: spot.width,
            height,
            level: spot.level as u32,
            is_text: (run.kind != Kind::Object) as i32,
            is_trimmed: spot.is_hidden as i32,
        }
    }

    /// Everything missing from where the line in which that cluster would be seen is trimmed, and
    /// where it is entered and left: it takes up what the sign that says so does.
    fn hidden(&self, at: usize) -> (HitMetrics, [f32; 2]) {
        let shown = self.lines.iter().take_while(|line| !line.is_hidden).count();
        let number = self.spots[at].line.min(shown - 1);
        let line = &self.lines[number];
        let (edges, level) = match &line.sign {
            Some(sign) => {
                let edges = [sign.x, sign.x + self.sign[0]];
                let is_backwards = sign.level % 2 == 1;
                let edges = if is_backwards {
                    [edges[1], edges[0]]
                } else {
                    edges
                };
                (edges, sign.level)
            }
            None => (self.spots[at].edges(), self.spots[at].level),
        };
        let (start, length) = self.missing(number);
        let hit = HitMetrics {
            start: start as u32,
            length: length as u32,
            left: edges[0].min(edges[1]),
            top: line.top,
            width: (edges[1] - edges[0]).abs(),
            height: line.height,
            level: level as u32,
            is_text: 1,
            is_trimmed: 1,
        };
        (hit, edges)
    }

    /// Where the missing text of a visible line starts, and how much there is, including the lines
    /// that are not seen.
    fn missing(&self, number: usize) -> (usize, usize) {
        let line = &self.lines[number];
        let last = if line.is_cut {
            self.clusters.len()
        } else {
            line.clusters.end
        };
        let mut missing = (line.clusters.start..last).filter(|&c| self.spots[c].is_hidden);
        let Some(first) = missing.next() else {
            return (line.start + line.length, 0);
        };
        let more: usize = missing.map(|c| self.clusters[c].length).sum();
        (
            self.clusters[first].start,
            self.clusters[first].length + more,
        )
    }

    /// Where writing would go after all the text, and where it is entered.
    fn end(&self, length: usize) -> (HitMetrics, f32) {
        let line = &self.lines[self.lines.len() - 1];
        let last = self.clusters.len().checked_sub(1);
        let last = last.filter(|last| line.clusters.contains(last));
        let mut hit = match last {
            Some(last) => self.hit(last),
            None => HitMetrics {
                start: 0,
                length: 0,
                left: line.left,
                top: line.top,
                width: 0.0,
                height: line.height,
                level: 0,
                is_text: 1,
                is_trimmed: 0,
            },
        };
        let edge = last.map_or(line.left, |last| self.spots[last].edges()[1]);
        (hit.start, hit.length) = (length as u32, 0);
        (hit.left, hit.width) = (edge, 0.0);
        hit.is_text = 1;
        (hit, edge)
    }

    /// The sign that text is missing, and everything that is missing.
    fn sign_hit(&self, at: usize, sign: &Sign) -> HitMetrics {
        let line = &self.lines[at];
        let (_, length) = self.missing(at);
        HitMetrics {
            start: sign.start as u32,
            length: length as u32,
            left: sign.x,
            top: self.sign_top(line),
            width: self.sign[0],
            height: self.sign[1],
            level: sign.level as u32,
            is_text: 0,
            is_trimmed: 1,
        }
    }
}

/// What is at a point: the text, whether it is in its back half and whether it really falls inside.
pub unsafe extern "system" fn point(
    this: u64,
    x: f32,
    y: f32,
    is_after: *mut i32,
    is_inside: *mut i32,
    target: *mut HitMetrics,
) -> i32 {
    unsafe {
        let data = data(this);
        let laid = match data.placed() {
            Ok(laid) => laid,
            Err(status) => {
                (*is_after, *is_inside) = (0, 0);
                target.write_bytes(0, 1);
                return status;
            }
        };
        let placed = &laid.placed;
        let axes = placed.axes;
        let [x, y] = axes.swap([x, y]);
        let seen = placed.lines.iter().filter(|line| !line.is_hidden);
        let is_reached = |line: &&Line| match axes.is_reversed {
            true => line.top + line.height > y,
            false => line.top <= y,
        };
        let at = seen.take_while(is_reached).count().max(1) - 1;
        let line = &placed.lines[at];
        // Beyond what is seen is what is missing.
        let is_beyond = match axes.is_reversed {
            true => y < line.top,
            false => y >= line.top + line.height,
        };
        if line.is_cut && is_beyond {
            let (hit, _) = placed.hidden(placed.clusters.len() - 1);
            let is_right = x >= hit.left + hit.width / 2.0;
            *is_after = (is_right != (hit.level % 2 == 1)) as i32;
            *is_inside = 0;
            target.write(hit.seen(axes));
            return S_OK;
        }
        let seen = line
            .clusters
            .clone()
            .filter(|&c| !placed.spots[c].is_hidden);
        // What ends the line only counts beyond everything else.
        let is_break = |c: &usize| placed.runs[placed.clusters[*c].run].kind == Kind::Break;
        let first_break = seen.clone().find(is_break);
        let mut hits: Vec<(HitMetrics, bool)> = seen
            .filter(|c| !is_break(c))
            .map(|c| (placed.hit(c), true))
            .collect();
        if let Some(sign) = &line.sign {
            hits.push((placed.sign_hit(at, sign), true));
        }
        hits.sort_by(|(a, _), (b, _)| a.left.total_cmp(&b.left));
        if let Some(end) = first_break {
            let end = (placed.hit(end), false);
            let is_first = hits.first().is_some_and(|(hit, _)| end.0.left <= hit.left);
            let place = if is_first { 0 } else { hits.len() };
            hits.insert(place, end);
        }
        let is_here =
            |(hit, _): &&(HitMetrics, bool)| (hit.left..hit.left + hit.width).contains(&x);
        let found = hits.iter().find(is_here);
        let nearest = || match hits.first() {
            Some((first, _)) if x < first.left => hits.first(),
            _ => hits.last(),
        };
        let Some((hit, has_sides)) = found.or_else(nearest) else {
            let start = match line.clusters.is_empty() {
                true => data.text.len(),
                false => line.start,
            };
            target.write(placed.end(start).0.seen(axes));
            (*is_after, *is_inside) = (0, 0);
            return S_OK;
        };
        let is_right = x >= hit.left + hit.width / 2.0;
        *is_after = (*has_sides && is_right != (hit.level % 2 == 1)) as i32;
        *is_inside = hit.holds(x, y) as i32;
        target.write(hit.seen(axes));
    }
    S_OK
}

/// Where a character falls. The one after the last is the end of the text.
pub unsafe extern "system" fn position(
    this: u64,
    at: u32,
    is_after: i32,
    x: *mut f32,
    y: *mut f32,
    target: *mut HitMetrics,
) -> i32 {
    unsafe {
        let data = data(this);
        let laid = match data.placed() {
            Ok(laid) => laid,
            Err(status) => {
                (*x, *y) = (0.0, 0.0);
                target.write_bytes(0, 1);
                return status;
            }
        };
        let placed = &laid.placed;
        let (hit, edge) = match placed.cluster_at(at as usize) {
            Some(cluster) => {
                let (hit, [before, after]) = match placed.spots[cluster].is_hidden {
                    true => placed.hidden(cluster),
                    false => (placed.hit(cluster), placed.spots[cluster].edges()),
                };
                (hit, if is_after != 0 { after } else { before })
            }
            None => placed.end(data.text.len()),
        };
        (*x, *y) = match placed.axes.is_vertical() {
            true => (hit.top + hit.height, edge),
            false => (edge, hit.top),
        };
        target.write(hit.seen(placed.axes));
    }
    S_OK
}

/// The rectangles that cover a piece of text: one per line and direction.
pub unsafe extern "system" fn range(
    this: u64,
    start: u32,
    length: u32,
    x: f32,
    y: f32,
    target: *mut HitMetrics,
    room: u32,
    count: *mut u32,
) -> i32 {
    unsafe {
        let data = data(this);
        let laid = match data.placed() {
            Ok(laid) => laid,
            Err(status) => {
                *count = 0;
                return status;
            }
        };
        let placed = &laid.placed;
        let whole = data.text.len();
        let start = (start as usize).min(whole);
        let end = start.saturating_add(length as usize).min(whole);
        let mut hits = Vec::new();
        if start == end {
            let hit = match placed.cluster_at(start) {
                Some(cluster) => {
                    let spot = &placed.spots[cluster];
                    let line = &placed.lines[spot.line];
                    let has_sign = spot.is_hidden && line.sign.is_some();
                    let (hit, edge) = match has_sign {
                        true => {
                            let (hit, edges) = placed.hidden(cluster);
                            (HitMetrics { is_text: 0, ..hit }, edges[0])
                        }
                        false => (placed.hit(cluster), spot.edges()[0]),
                    };
                    HitMetrics {
                        start: start as u32,
                        length: 0,
                        left: edge,
                        top: line.top,
                        width: 0.0,
                        height: line.height,
                        ..hit
                    }
                }
                None => placed.end(whole).0,
            };
            hits.push(hit);
        }
        for number in 0..placed.lines.len() {
            if start < end {
                placed.cover(number, start, end, &mut hits);
            }
        }
        *count = hits.len() as u32;
        if hits.len() > room as usize {
            return NO_ROOM;
        }
        for (at, hit) in hits.iter().enumerate() {
            let hit = hit.seen(placed.axes);
            target.add(at).write(HitMetrics {
                left: hit.left + x,
                top: hit.top + y,
                ..hit
            });
        }
    }
    S_OK
}

impl Placed {
    /// Adds the rectangles of a line.
    fn cover(&self, number: usize, start: usize, end: usize, hits: &mut Vec<HitMetrics>) {
        let line = &self.lines[number];
        let first = hits.len();
        for at in line.clusters.clone() {
            let (cluster, spot) = (&self.clusters[at], &self.spots[at]);
            // A cluster always goes whole.
            let (from, to) = (cluster.start, cluster.start + cluster.length);
            if to <= start || from >= end {
                continue;
            }
            let is_text = (self.runs[cluster.run].kind != Kind::Object) as i32;
            let is_trimmed = spot.is_hidden as i32;
            let level = spot.level as u32;
            if let Some(sign) = &line.sign
                && sign.start == cluster.start
            {
                hits.push(HitMetrics {
                    start: sign.start as u32,
                    length: 0,
                    left: sign.x,
                    top: line.top,
                    width: self.sign[0],
                    height: line.height,
                    level: sign.level as u32,
                    is_text: 0,
                    is_trimmed: 0,
                });
            }
            let is_new = hits.len() == first;
            match hits.last_mut().filter(|_| !is_new) {
                Some(hit)
                    if (hit.level, hit.is_text, hit.is_trimmed) == (level, is_text, is_trimmed)
                        && is_text != 0 =>
                {
                    hit.length += (to - from) as u32;
                    hit.left = hit.left.min(spot.x);
                    hit.width += spot.width;
                }
                _ => hits.push(HitMetrics {
                    start: from as u32,
                    length: (to - from) as u32,
                    left: spot.x,
                    top: line.top,
                    width: spot.width,
                    height: line.height,
                    level,
                    is_text,
                    is_trimmed,
                }),
            }
        }
    }
}
