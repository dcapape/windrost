//! Figures split into horizontal bands: within each one, the straight lines do not cross, and it is
//! known what is inside. It is used to join them, subtract them, measure them and split them into
//! triangles.

use crate::shape::{Figure, Line, Segment, Shape, Spot};
use crate::types::Point;
use alloc::vec::Vec;

struct Edge {
    from: Spot,
    to: Spot,
    /// 1 if it goes down and −1 if it goes up.
    turn: i32,
    is_second: bool,
}

impl Edge {
    fn x(&self, y: f64) -> f64 {
        let share = (y - self.from.1) / (self.to.1 - self.from.1);
        self.from.0 + (self.to.0 - self.from.0) * share.clamp(0.0, 1.0)
    }
}

/// A piece of a band that is inside: the top and bottom x of each side.
type Span = [(f64, f64); 2];

pub struct Band {
    top: f64,
    bottom: f64,
    spans: Vec<Span>,
}

/// Less than this is the same.
const NEAR: f64 = 1e-7;

/// Splits two sets of figures. `is_inside` receives the windings of each one.
pub fn bands(first: &[Line], second: &[Line], is_inside: impl Fn(i32, i32) -> bool) -> Vec<Band> {
    let mut edges = Vec::new();
    for (lines, is_second) in [(first, false), (second, true)] {
        for line in lines {
            for (at, &a) in line.points.iter().enumerate() {
                let b = line.points[(at + 1) % line.points.len()];
                let is_down = a.1 < b.1;
                let (from, to) = if is_down { (a, b) } else { (b, a) };
                if to.1 - from.1 > NEAR && (from.0 + to.0).is_finite() {
                    let turn = if is_down { 1 } else { -1 };
                    edges.push(Edge {
                        from,
                        to,
                        turn,
                        is_second,
                    });
                }
            }
        }
    }
    edges.sort_by(|a, b| a.from.1.total_cmp(&b.from.1));
    let mut levels: Vec<f64> = edges.iter().flat_map(|e| [e.from.1, e.to.1]).collect();
    for (at, a) in edges.iter().enumerate() {
        for b in &edges[at + 1..] {
            if b.from.1 >= a.to.1 {
                break;
            }
            // They cross if the order at the top and at the bottom of what they share is not the
            // same.
            let (top, bottom) = (b.from.1, a.to.1.min(b.to.1));
            let (above, below) = (a.x(top) - b.x(top), a.x(bottom) - b.x(bottom));
            if above * below < 0.0 {
                levels.push(top + (bottom - top) * above / (above - below));
            }
        }
    }
    levels.sort_by(f64::total_cmp);
    levels.dedup_by(|b, a| *b - *a < NEAR);

    let mut all = Vec::new();
    let (mut next, mut active): (usize, Vec<&Edge>) = (0, Vec::new());
    for pair in levels.windows(2) {
        let (top, bottom) = (pair[0], pair[1]);
        let middle = (top + bottom) / 2.0;
        while edges.get(next).is_some_and(|edge| edge.from.1 < middle) {
            active.push(&edges[next]);
            next += 1;
        }
        active.retain(|edge| edge.to.1 > middle);
        active.sort_by(|a, b| a.x(middle).total_cmp(&b.x(middle)));
        let mut spans: Vec<Span> = Vec::new();
        let (mut turns, mut start) = ([0; 2], None);
        for edge in &active {
            turns[edge.is_second as usize] += edge.turn;
            let x = (edge.x(top), edge.x(bottom));
            match (is_inside(turns[0], turns[1]), start) {
                (true, None) => start = Some(x),
                (false, Some(from)) => {
                    start = None;
                    let same = |a: (f64, f64), b: (f64, f64)| {
                        (a.0 - b.0).abs() < NEAR && (a.1 - b.1).abs() < NEAR
                    };
                    match spans.last_mut() {
                        Some(last) if same(last[1], from) => last[1] = x,
                        _ if same(from, x) => {}
                        _ => spans.push([from, x]),
                    }
                }
                _ => {}
            }
        }
        if !spans.is_empty() {
            all.push(Band { top, bottom, spans });
        }
    }
    all
}

/// What they take up.
pub fn area(bands: &[Band]) -> f32 {
    let mut total = 0.0;
    for band in bands {
        for [left, right] in &band.spans {
            let widths = right.0 - left.0 + right.1 - left.1;
            total += widths / 2.0 * (band.bottom - band.top);
        }
    }
    total as f32
}

fn point((x, y): Spot) -> Point {
    Point {
        x: x as f32,
        y: y as f32,
    }
}

/// Each piece is a trapezoid: two triangles, or one if it ends in a point.
pub fn triangles(bands: &[Band]) -> Vec<[Point; 3]> {
    let mut all = Vec::new();
    for band in bands {
        for [left, right] in &band.spans {
            let [a, b] = [left.0, right.0].map(|x| point((x, band.top)));
            let [c, d] = [left.1, right.1].map(|x| point((x, band.bottom)));
            if a.x != b.x {
                all.push([a, b, d]);
            }
            if c.x != d.x {
                all.push([a, d, c]);
            }
        }
    }
    all
}

/// Joins those that are almost the same x, so that the straight lines meet.
struct Marks(Vec<f64>);

impl Marks {
    fn new(mut all: Vec<f64>) -> Self {
        all.sort_by(f64::total_cmp);
        all.dedup_by(|b, a| *b - *a < NEAR * 10.0);
        Self(all)
    }

    fn at(&self, x: f64) -> f64 {
        let after = self.0.partition_point(|mark| *mark < x);
        let near = [after.wrapping_sub(1), after];
        let near = near.iter().filter_map(|&at| self.0.get(at));
        near.copied()
            .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
            .unwrap_or(x)
    }
}

/// The border of everything, without unnecessary lines. The inside is on the right.
pub fn outline(bands: &[Band]) -> Shape {
    let mut steps: Vec<[Spot; 2]> = Vec::new();
    let none: &[Span] = &[];
    let mut above: Option<&Band> = None;
    // Each level between two bands, with what is above and below.
    for at in 0..=bands.len() {
        let below = bands.get(at);
        let is_joined = |a: &&Band| below.is_some_and(|b| b.top - a.bottom < NEAR);
        let mut levels = Vec::new();
        match above.filter(is_joined) {
            Some(band) => levels.push((band.bottom, Some(band), below)),
            None => {
                levels.extend(above.map(|band| (band.bottom, above, None)));
                levels.extend(below.map(|band| (band.top, None, below)));
            }
        }
        for (y, above, below) in levels {
            let above = above.map_or(none, |band| &band.spans[..]);
            let below = below.map_or(none, |band| &band.spans[..]);
            let ends = above.iter().flatten().map(|side| side.1);
            let starts = below.iter().flatten().map(|side| side.0);
            let marks = Marks::new(ends.chain(starts).collect());
            for pair in marks.0.windows(2) {
                let middle = (pair[0] + pair[1]) / 2.0;
                let over = above.iter().any(|[l, r]| l.1 < middle && middle < r.1);
                let under = below.iter().any(|[l, r]| l.0 < middle && middle < r.0);
                let (left, right) = ((pair[0], y), (pair[1], y));
                match (over, under) {
                    (false, true) => steps.push([left, right]),
                    (true, false) => steps.push([right, left]),
                    _ => {}
                }
            }
        }
        above = below;
    }
    // The sides, with the same x values that have been used at each level.
    let level = |y: f64| {
        let mut all = Vec::new();
        for band in bands {
            if (band.bottom - y).abs() < NEAR {
                all.extend(band.spans.iter().flatten().map(|side| side.1));
            }
            if (band.top - y).abs() < NEAR {
                all.extend(band.spans.iter().flatten().map(|side| side.0));
            }
        }
        Marks::new(all)
    };
    let mut tops: Option<(f64, Marks)> = None;
    for band in bands {
        let start = match tops.take() {
            Some((y, marks)) if (y - band.top).abs() < NEAR => (y, marks),
            _ => (band.top, level(band.top)),
        };
        let end = (band.bottom, level(band.bottom));
        for [left, right] in &band.spans {
            let top = |x: f64| (start.1.at(x), start.0);
            let bottom = |x: f64| (end.1.at(x), end.0);
            steps.push([top(right.0), bottom(right.1)]);
            steps.push([bottom(left.1), top(left.0)]);
        }
        tops = Some(end);
    }
    let figures = chain(steps);
    Shape {
        figures,
        winding: true,
    }
}

/// Joins the straight lines by their ends until each figure is closed.
fn chain(mut steps: Vec<[Spot; 2]>) -> Vec<Figure> {
    let order = |a: Spot, b: Spot| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0));
    steps.sort_by(|a, b| order(a[0], b[0]));
    let mut used = alloc::vec![false; steps.len()];
    let mut figures = Vec::new();
    for first in 0..steps.len() {
        if used[first] {
            continue;
        }
        let start = steps[first][0];
        let (mut points, mut at) = (alloc::vec![start], first);
        loop {
            used[at] = true;
            let [from, to] = steps[at];
            if to == start {
                break;
            }
            points.push(to);
            let begin = steps.partition_point(|step| order(step[0], to).is_lt());
            let same = (begin..steps.len()).take_while(|&next| steps[next][0] == to);
            // Where two figures touch there are several ways out: the rightmost one leaves them
            // separate.
            let way = (to.0 - from.0, to.1 - from.1);
            let turn = |next: usize| {
                let end = steps[next][1];
                let next = (end.0 - to.0, end.1 - to.1);
                libm::atan2(
                    way.0 * next.1 - way.1 * next.0,
                    way.0 * next.0 + way.1 * next.1,
                )
            };
            let free = same.filter(|&next| !used[next]);
            match free.max_by(|&a, &b| turn(a).total_cmp(&turn(b))) {
                Some(next) => at = next,
                None => break,
            }
        }
        figures.extend(simple(points));
    }
    figures
}

/// Removes the points that fall in the middle of a straight line.
fn simple(points: Vec<Spot>) -> Option<Figure> {
    let mut kept: Vec<Spot> = Vec::new();
    let is_between = |a: Spot, b: Spot, c: Spot| {
        let (ab, bc) = ((b.0 - a.0, b.1 - a.1), (c.0 - b.0, c.1 - b.1));
        let cross = libm::fabs(ab.0 * bc.1 - ab.1 * bc.0);
        let size = libm::hypot(ab.0, ab.1) * libm::hypot(bc.0, bc.1);
        size == 0.0 || (cross < 1e-5 * size && ab.0 * bc.0 + ab.1 * bc.1 > 0.0)
    };
    for point in points {
        while let [.., a, b] = kept[..]
            && is_between(a, b, point)
        {
            kept.pop();
        }
        kept.push(point);
    }
    while kept.len() > 3 && is_between(kept[kept.len() - 2], kept[kept.len() - 1], kept[0]) {
        kept.pop();
    }
    while kept.len() > 3 && is_between(kept[kept.len() - 1], kept[0], kept[1]) {
        kept.remove(0);
    }
    if kept.len() < 3 {
        return None;
    }
    let mut figure = Figure::new(point(kept[0]));
    let lines = kept[1..].iter();
    figure
        .segments
        .extend(lines.map(|&end| (Segment::Line(point(end)), 0)));
    Some(figure)
}
