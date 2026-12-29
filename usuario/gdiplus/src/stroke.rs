//! From a line and a pen to the outline of what it paints.
//!
//! The outlines always turn in the same direction, so that where two overlap they add up.

use crate::caps::{Cap, Custom};
use crate::path::{Figure, Path, WINDING};
use crate::pen::Pen;
use crate::{Point, matrix::Matrix};
use alloc::vec::Vec;

const SQUARE: i32 = 1;
const ROUND: i32 = 2;
const TRIANGLE: i32 = 3;
const SQUARE_ANCHOR: i32 = 0x11;
const ROUND_ANCHOR: i32 = 0x12;
const DIAMOND_ANCHOR: i32 = 0x13;
const ARROW_ANCHOR: i32 = 0x14;

const BEVEL: i32 = 1;
const ROUND_JOIN: i32 = 2;
const MITER_CLIPPED: i32 = 3;

/// `PenAlignmentInset`.
const INSET: i32 = 1;

/// How far the handles of a quarter of a circle are, for each unit of its radius.
const HANDLE: f32 = 0.552_285;

impl Point {
    fn plus(self, other: Self, times: f32) -> Self {
        Self::new(self.x + other.x * times, self.y + other.y * times)
    }

    fn length(self) -> f32 {
        libm::hypotf(self.x, self.y)
    }

    /// Towards another one, with a length of one. Nothing if they are the same.
    fn towards(self, other: Self) -> Option<Self> {
        let way = other.plus(self, -1.0);
        let length = way.length();
        (length > 0.0).then(|| Self::new(way.x / length, way.y / length))
    }

    /// Turned a quarter, to the side that stays on the left when walking that way.
    fn left(self) -> Self {
        Self::new(self.y, -self.x)
    }

    fn cross(self, other: Self) -> f32 {
        self.x * other.y - self.y * other.x
    }

    fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }
}

/// A quarter of a circle, or less, from one point to another.
fn bend(target: &mut Path, center: Point, from: Point, to: Point) {
    let (one, other) = (from.plus(center, -1.0), to.plus(center, -1.0));
    let angle = libm::atan2f(one.cross(other), one.dot(other));
    let handle = 4.0 / 3.0 * libm::tanf(angle / 4.0);
    target.curve([
        from,
        from.plus(one.left(), -handle),
        to.plus(other.left(), handle),
        to,
    ]);
}

/// How the corners are.
#[derive(Clone, Copy)]
struct Corners {
    join: i32,
    miter: f32,
    /// On the inside, a single point where the two sides cross.
    is_crossed: bool,
}

impl Corners {
    /// The side of a line at a distance to its left.
    fn side(&self, target: &mut Path, points: &[Point], is_closed: bool, away: f32) {
        let count = points.len();
        let way = |at: usize| {
            let (from, to) = (points[at % count], points[(at + 1) % count]);
            from.towards(to).unwrap_or(Point::new(1.0, 0.0))
        };
        for (at, &point) in points.iter().enumerate() {
            if !is_closed && (at == 0 || at + 1 == count) {
                let way = way(if at == 0 { 0 } else { at - 1 });
                target.lines(&[point.plus(way.left(), away)]);
                continue;
            }
            self.corner(target, point, way(at + count - 1), way(at), away);
        }
    }

    fn corner(&self, target: &mut Path, point: Point, before: Point, after: Point, away: f32) {
        /// Those that turn less than this are the pieces of a curve: the cosine of eight degrees.
        const ALMOST: f32 = 0.99;
        let ends = [before, after].map(|way| point.plus(way.left(), away));
        let (cross, dot) = (before.cross(after), before.dot(after));
        let middle = before.plus(after, 1.0);
        // Where the two sides cross, from the point.
        let tip = middle.left();
        let tip = point.plus(tip, away * 2.0 / tip.dot(tip).max(1e-9));
        let is_outer = cross * away > 0.0 || dot < 0.0 && cross == 0.0;
        if away == 0.0 || dot > ALMOST {
            target.lines(&[tip]);
        } else if !is_outer {
            match self.is_crossed {
                true => target.lines(&[tip]),
                false => target.lines(&ends),
            }
        } else if self.join == ROUND_JOIN {
            let outwards = after.plus(before, -1.0);
            let length = outwards.length().max(1e-9);
            let middle = point.plus(outwards, -away.abs() / length);
            target.lines(&ends[..1]);
            bend(target, point, ends[0], middle);
            bend(target, point, middle, ends[1]);
        } else {
            let far = 1.0 / libm::sqrtf(((1.0 + dot) / 2.0).max(1e-12));
            let is_far = far > self.miter;
            if self.join == BEVEL || is_far && self.join == MITER_CLIPPED {
                target.lines(&ends);
            } else if is_far {
                // The corner is cut where it gets too far.
                let along = away.abs() * libm::sqrtf(self.miter * self.miter - 1.0);
                target.lines(&[ends[0].plus(before, along), ends[1].plus(after, -along)]);
            } else {
                target.lines(&[tip]);
            }
        }
    }
}

/// How long a line is.
fn length(points: &[Point]) -> f32 {
    let pairs = points.windows(2);
    pairs.map(|pair| pair[1].plus(pair[0], -1.0).length()).sum()
}

/// What there is of a line between two distances from its start.
fn piece(points: &[Point], from: f32, to: f32) -> Vec<Point> {
    let mut result = Vec::new();
    let mut done = 0.0;
    for pair in points.windows(2) {
        let way = pair[1].plus(pair[0], -1.0);
        let long = way.length();
        let place = |at: f32| pair[0].plus(way, ((at - done) / long).clamp(0.0, 1.0));
        let next = done + long;
        if next >= from && done <= to {
            for point in [place(from), place(to)] {
                if result.last() != Some(&point) {
                    result.push(point);
                }
            }
        }
        done = next;
    }
    result
}

/// A stretch that is painted without stopping.
struct Dash {
    points: Vec<Point>,
    is_closed: bool,
    /// If its ends are those of the whole line.
    is_first: bool,
    is_last: bool,
}

/// How far each dash goes, from where to where.
fn stretches(dashes: &[f32], offset: f32, whole: f32) -> Vec<(f32, f32)> {
    /// Nobody can see more.
    const MOST: usize = 20_000;
    let period: f32 = dashes.iter().sum();
    let mut result: Vec<(f32, f32)> = Vec::new();
    if period <= 0.0 {
        return alloc::vec![(0.0, whole)];
    }
    let mut at = -(offset - libm::floorf(offset / period) * period);
    while at < whole && result.len() < MOST {
        for (index, dash) in dashes.iter().enumerate() {
            let next = at + dash;
            if index % 2 == 0 && next > 0.0 && at < whole {
                let (from, to) = (at.max(0.0), next.min(whole));
                match result.last_mut() {
                    // With an odd number, the last one joins the first.
                    Some(last) if last.1 >= from => last.1 = to,
                    _ => result.push((from, to)),
                }
            }
            at = next;
        }
    }
    result
}

impl Pen {
    /// Splits the figures into dashes. With no dashes, each one is one.
    fn split(&self, figures: Vec<Figure>, width: f32) -> Vec<Dash> {
        let dashes: Vec<f32> = self.dashes().iter().map(|dash| dash * width).collect();
        let mut result = Vec::new();
        for Figure {
            mut points,
            is_closed,
        } in figures
        {
            points.dedup();
            // An ellipse does not always end exactly where it starts.
            let is_near = |points: &[Point]| {
                let ends = points[points.len() - 1].plus(points[0], -1.0);
                ends.length() <= width * 1e-3
            };
            while is_closed && points.len() > 1 && is_near(&points) {
                points.pop();
            }
            if points.len() < 2 {
                continue;
            }
            if dashes.is_empty() {
                result.push(Dash {
                    is_closed: is_closed && points.len() > 2,
                    points,
                    is_first: true,
                    is_last: true,
                });
                continue;
            }
            if is_closed {
                // It starts with the side that closes it.
                points.insert(0, points[points.len() - 1]);
            }
            let whole = length(&points);
            let stretches = stretches(&dashes, self.offset * width, whole);
            let cap = self.dash_cap;
            for (from, to) in stretches {
                let is_first = !is_closed && from <= 0.0;
                let is_last = !is_closed && to >= whole;
                let (mut start, mut end) = (from, to);
                // The caps go inside the dash, although not centered.
                if cap != 0 && is_closed {
                    start = (from + width).min(to);
                } else if cap != 0 && !is_last {
                    end = (to - width).max(from);
                }
                // A dot also has a direction.
                let little = whole * 1e-5;
                if end - start < little {
                    (start, end) = (start - little, start + little);
                }
                result.push(Dash {
                    points: piece(&points, start, end),
                    is_closed: false,
                    is_first,
                    is_last,
                });
            }
        }
        result
    }

    /// The lines without their width, for those of a single pixel.
    pub fn lines(&self, figures: Vec<Figure>, width: f32) -> Vec<Figure> {
        let dashes = self.split(figures, width).into_iter();
        let figures = dashes.map(|dash| Figure {
            points: dash.points,
            is_closed: dash.is_closed,
        });
        figures.collect()
    }

    /// The outline of what it paints when it goes along some figures.
    pub fn outline(&self, mut figures: Vec<Figure>, width: f32) -> Path {
        // With a matrix the tip of the pen is not round.
        let [a, b, c, d, ..] = self.matrix.0;
        let matrix = Matrix([a, b, c, d, 0.0, 0.0]);
        let back = matrix.inverse().filter(|_| matrix != Matrix::SAME);
        if let Some(back) = &back {
            for point in figures.iter_mut().flat_map(|figure| &mut figure.points) {
                *point = back.apply(*point);
            }
        }
        let mut target = Path::new(WINDING);
        for dash in self.split(figures, width) {
            self.ribbon(&mut target, dash, width);
        }
        if back.is_some() {
            target.transform(&matrix);
        }
        target
    }

    fn ribbon(&self, target: &mut Path, dash: Dash, width: f32) {
        let half = width / 2.0;
        let corners = Corners {
            join: self.join,
            miter: self.miter,
            is_crossed: !self.bands.is_empty(),
        };
        let Dash {
            mut points,
            is_closed,
            is_first,
            is_last,
        } = dash;
        if points.len() < 2 {
            return;
        }
        let whole = [0.0, 1.0];
        let bands = match self.bands.is_empty() {
            true => &whole[..],
            false => &self.bands,
        };
        if is_closed {
            let mut inwards = 0.0;
            if self.alignment == INSET {
                let sum: f32 = (0..points.len())
                    .map(|at| points[at].cross(points[(at + 1) % points.len()]))
                    .sum();
                if sum < 0.0 {
                    points.reverse();
                }
                inwards = half;
            }
            let turned: Vec<Point> = points.iter().rev().copied().collect();
            for band in bands.as_chunks::<2>().0 {
                let [one, other] = band.map(|place| half - place * width - inwards);
                target.start();
                corners.side(target, &points, true, one);
                target.close();
                corners.side(target, &turned, true, -other);
                target.close();
            }
            return;
        }

        let dash_cap = Cap::Simple(self.dash_cap);
        let start = if is_first { &self.start } else { &dash_cap };
        let end = if is_last { &self.end } else { &dash_cap };
        let count = points.len();
        let (Some(first), Some(last)) = (
            points[1].towards(points[0]),
            points[count - 2].towards(points[count - 1]),
        ) else {
            return;
        };
        let tips = [points[0], points[count - 1]];
        let long = length(&points);
        let (from, to) = (start.inset(width), long - end.inset(width));
        if from > 0.0 || to < long {
            points = match from < to {
                true => piece(&points, from, to),
                false => Vec::new(),
            };
        }
        if let [a, .., b] = &mut points[..] {
            for (point, way, cap) in [(a, first, start), (b, last, end)] {
                if matches!(cap, Cap::Simple(SQUARE)) {
                    *point = point.plus(way, half);
                }
            }
            let turned: Vec<Point> = points.iter().rev().copied().collect();
            let is_whole = self.bands.is_empty();
            for band in bands.as_chunks::<2>().0 {
                let [one, other] = band.map(|place| half - place * width);
                target.start();
                corners.side(target, &points, false, one);
                if is_whole {
                    end.join(target, points[points.len() - 1], last, half);
                }
                corners.side(target, &turned, false, -other);
                if is_whole {
                    start.join(target, points[0], first, half);
                }
                target.close();
            }
            if !is_whole {
                for (point, way, cap) in [(tips[0], first, start), (tips[1], last, end)] {
                    target.start();
                    cap.join(target, point, way, half);
                    target.close();
                }
            }
        }
        start.add(target, tips[0], first, width);
        end.add(target, tips[1], last, width);
    }
}

impl Cap {
    /// How much of the line is left without painting, because the cap covers it.
    fn inset(&self, width: f32) -> f32 {
        match self {
            Self::Simple(ARROW_ANCHOR) => width,
            Self::Simple(_) => 0.0,
            Self::Custom(custom) => custom.inset() * width,
        }
    }

    /// The caps that continue the outline of the line, from its left side to its right one.
    fn join(&self, target: &mut Path, point: Point, way: Point, half: f32) {
        let side = way.left();
        let ends = [point.plus(side, half), point.plus(side, -half)];
        let tip = point.plus(way, half);
        match self {
            Self::Simple(ROUND) => {
                bend(target, point, ends[0], tip);
                bend(target, point, tip, ends[1]);
            }
            Self::Simple(TRIANGLE) => target.lines(&[ends[0], tip, ends[1]]),
            _ => {}
        }
    }

    /// Those that are a figure of their own.
    fn add(&self, target: &mut Path, point: Point, way: Point, width: f32) {
        /// They are never smaller than for a pen of this width.
        const LEAST: f32 = 2.0;
        let side = way.left();
        let place = |along: f32, right: f32| point.plus(way, along).plus(side, -right);
        let size = width.max(LEAST);
        match self {
            Self::Simple(SQUARE_ANCHOR) => {
                let size = size * core::f32::consts::FRAC_1_SQRT_2;
                target.polygon(&[
                    place(-size, size),
                    place(-size, -size),
                    place(size, -size),
                    place(size, size),
                ]);
            }
            Self::Simple(ROUND_ANCHOR) => {
                let handle = size * HANDLE;
                let ends = [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)];
                target.start();
                for at in 0..4 {
                    let ((x, y), (to_x, to_y)) = (ends[at], ends[(at + 1) % 4]);
                    target.curve([
                        place(x * size, y * size),
                        place(x * size + to_x * handle, y * size + to_y * handle),
                        place(to_x * size + x * handle, to_y * size + y * handle),
                        place(to_x * size, to_y * size),
                    ]);
                }
                target.close();
            }
            Self::Simple(DIAMOND_ANCHOR) => target.polygon(&[
                place(size, 0.0),
                place(0.0, size),
                place(-size, 0.0),
                place(0.0, -size),
            ]),
            Self::Simple(ARROW_ANCHOR) => {
                let long = size * 1.732_050_8;
                target.polygon(&[point, place(-long, size), place(-long, -size)]);
            }
            Self::Simple(_) => {}
            Self::Custom(custom) => custom.add(target, point, way, width),
        }
    }
}

impl Custom {
    fn add(&self, target: &mut Path, point: Point, way: Point, width: f32) {
        let size = width * self.scale;
        // In its own axes, the line comes from below.
        let side = way.left();
        let matrix = Matrix([
            side.x * size,
            side.y * size,
            way.x * size,
            way.y * size,
            point.x,
            point.y,
        ]);
        let (path, is_filled) = self.shape();
        // In a thin line the curves are not seen.
        let figures = path.flatten(&matrix, crate::path::FLATNESS);
        if is_filled {
            for Figure { mut points, .. } in figures {
                let sum: f32 = (0..points.len())
                    .map(|at| points[at].cross(points[(at + 1) % points.len()]))
                    .sum();
                if sum < 0.0 {
                    points.reverse();
                }
                target.polygon(&points);
            }
            return;
        }
        let mut pen = Pen::plain(size);
        pen.start = Cap::Simple(self.start);
        pen.end = Cap::Simple(self.end);
        pen.join = self.join;
        target.append(&pen.outline(figures, size), false);
    }
}
