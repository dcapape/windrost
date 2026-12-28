//! A figure: straight lines and curves, and the calculations done with them.

use crate::stroke;
use crate::types::{Arc, Ellipse, Matrix, Point, Rect, Rounded, SAME};
use alloc::vec::Vec;
use tiny_skia::{Path, PathBuilder, PathSegment};

/// A point with more precision, for the calculations.
pub type Spot = (f64, f64);

/// A figure without curves, and whether it is closed.
pub struct Line {
    pub points: Vec<Spot>,
    pub closed: bool,
}

#[derive(Clone, Copy)]
pub enum Segment {
    Line(Point),
    Curve([Point; 3]),
}

/// The segment is filled, but the pen does not go over it.
pub const UNSTROKED: u32 = 1;

#[derive(Clone)]
pub struct Figure {
    pub start: Point,
    /// With their `D2D1_PATH_SEGMENT`.
    pub segments: Vec<(Segment, u32)>,
    pub closed: bool,
    /// Hollow ones are only seen when the pen goes over them.
    pub filled: bool,
}

#[derive(Clone, Default)]
pub struct Shape {
    pub figures: Vec<Figure>,
    /// Inside is where the figures wind around at all, not where they are odd.
    pub winding: bool,
}

pub fn apply(matrix: &Matrix, point: Point) -> Point {
    let [a, b, c, d, x, y] = *matrix;
    Point {
        x: point.x * a + point.y * c + x,
        y: point.x * b + point.y * d + y,
    }
}

fn wide(point: Point) -> Spot {
    (point.x as f64, point.y as f64)
}

/// How far a quarter-turn curve departs from its ends.
const ROUND: f32 = 0.552_284_8;

impl Figure {
    pub fn new(start: Point) -> Self {
        Self {
            start,
            segments: Vec::new(),
            closed: true,
            filled: true,
        }
    }

    fn polygon(points: &[Point]) -> Self {
        let mut figure = Self::new(points[0]);
        let lines = points[1..].iter();
        figure
            .segments
            .extend(lines.map(|&point| (Segment::Line(point), 0)));
        figure
    }

    pub fn end(&self) -> Point {
        match self.segments.last() {
            Some((Segment::Line(to) | Segment::Curve([_, _, to]), _)) => *to,
            None => self.start,
        }
    }

    /// An ellipse arc, like the SVG ones: where it ends is known and the center is searched for.
    pub fn arc(&mut self, arc: &Arc, flags: u32) {
        use core::f64::consts::{FRAC_PI_2, TAU};
        let ((x1, y1), (x2, y2)) = (wide(self.end()), wide(arc.to));
        let (mut rx, mut ry) = (
            libm::fabs(arc.size.width as f64),
            libm::fabs(arc.size.height as f64),
        );
        let is_same = x1 == x2 && y1 == y2;
        if is_same || rx < 1e-9 || ry < 1e-9 {
            self.segments.push((Segment::Line(arc.to), flags));
            return;
        }
        let (sin, cos) = libm::sincos((arc.rotation as f64).to_radians());
        // The midpoint, without the rotation and with the center between the two ends.
        let (hx, hy) = ((x1 - x2) / 2.0, (y1 - y2) / 2.0);
        let (px, py) = (cos * hx + sin * hy, cos * hy - sin * hx);
        let needed = (px / rx) * (px / rx) + (py / ry) * (py / ry);
        if needed > 1.0 {
            // It does not reach: it is enlarged just enough.
            let more = libm::sqrt(needed);
            (rx, ry) = (rx * more, ry * more);
        }
        let away = libm::sqrt((1.0 / needed.min(1.0) - 1.0).max(0.0));
        let away = if (arc.is_large != 0) == (arc.is_clockwise != 0) {
            -away
        } else {
            away
        };
        let (cx, cy) = (away * rx * py / ry, -away * ry * px / rx);
        let from = libm::atan2((py - cy) / ry, (px - cx) / rx);
        let to = libm::atan2((-py - cy) / ry, (-px - cx) / rx);
        let mut sweep = to - from;
        if arc.is_clockwise != 0 && sweep < 0.0 {
            sweep += TAU;
        } else if arc.is_clockwise == 0 && sweep > 0.0 {
            sweep -= TAU;
        }
        let (mx, my) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
        let at = |angle: f64, out: f64| {
            let (s, c) = libm::sincos(angle);
            let (x, y) = (cx + rx * (c - out * s), cy + ry * (s + out * c));
            Point {
                x: (cos * x - sin * y + mx) as f32,
                y: (sin * x + cos * y + my) as f32,
            }
        };
        let parts = libm::ceil(libm::fabs(sweep) / FRAC_PI_2 - 1e-9).max(1.0);
        let step = sweep / parts;
        let out = 4.0 / 3.0 * libm::tan(step / 4.0);
        for part in 0..parts as i32 {
            let (a, b) = (from + step * part as f64, from + step * (part + 1) as f64);
            let end = match part + 1 == parts as i32 {
                true => arc.to,
                false => at(b, 0.0),
            };
            self.segments
                .push((Segment::Curve([at(a, out), at(b, -out), end]), flags));
        }
    }

    /// The points it goes through, without repeating the first one at the end.
    fn points(&self, tolerance: f64) -> Vec<Spot> {
        let mut points = alloc::vec![wide(self.start)];
        for (segment, _) in &self.segments {
            match segment {
                Segment::Line(to) => points.push(wide(*to)),
                Segment::Curve(ends) => curve(&mut points, ends.map(wide), tolerance),
            }
        }
        points
    }
}

/// Splits a curve into straight lines that deviate no more than `tolerance`.
fn curve(points: &mut Vec<Spot>, [b, c, d]: [Spot; 3], tolerance: f64) {
    let a = points[points.len() - 1];
    let away =
        |a: Spot, b: Spot, c: Spot| libm::hypot(a.0 - 2.0 * b.0 + c.0, a.1 - 2.0 * b.1 + c.1);
    let bend = 6.0 * away(a, b, c).max(away(b, c, d));
    let parts = libm::ceil(libm::sqrt(bend / (8.0 * tolerance))).clamp(1.0, 1000.0) as i32;
    for part in 1..parts {
        let t = part as f64 / parts as f64;
        let u = 1.0 - t;
        let mix = |a: f64, b: f64, c: f64, d: f64| {
            u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
        };
        points.push((mix(a.0, b.0, c.0, d.0), mix(a.1, b.1, c.1, d.1)));
    }
    points.push(d);
}

impl Shape {
    fn of(figure: Figure) -> Self {
        Self {
            figures: alloc::vec![figure],
            winding: false,
        }
    }

    pub fn rectangle(rect: &Rect) -> Self {
        let [left, right] = [rect.left, rect.right];
        let corners = [
            (left, rect.top),
            (right, rect.top),
            (right, rect.bottom),
            (left, rect.bottom),
        ];
        Self::of(Figure::polygon(&corners.map(|(x, y)| Point { x, y })))
    }

    pub fn ellipse(ellipse: &Ellipse) -> Self {
        let Ellipse { center, x, y } = *ellipse;
        Self::rounded(&Rounded {
            rect: Rect {
                left: center.x - x,
                top: center.y - y,
                right: center.x + x,
                bottom: center.y + y,
            },
            x,
            y,
        })
    }

    pub fn rounded(rounded: &Rounded) -> Self {
        let Rect {
            left,
            top,
            right,
            bottom,
        } = rounded.rect;
        let limit = |radius: f32, room: f32| radius.abs().min((room / 2.0).abs());
        let (x, y) = (
            limit(rounded.x, right - left),
            limit(rounded.y, bottom - top),
        );
        if x == 0.0 || y == 0.0 {
            return Self::rectangle(&rounded.rect);
        }
        let at = |x: f32, y: f32| Point { x, y };
        let (kx, ky) = (x * (1.0 - ROUND), y * (1.0 - ROUND));
        // It starts on the left, as in Windows.
        let mut figure = Figure::new(at(left, top + y));
        let mut corner = |line: Point, curve: [Point; 3]| {
            if line != figure.end() {
                figure.segments.push((Segment::Line(line), 0));
            }
            figure.segments.push((Segment::Curve(curve), 0));
        };
        corner(
            at(left, top + y),
            [at(left, top + ky), at(left + kx, top), at(left + x, top)],
        );
        corner(
            at(right - x, top),
            [at(right - kx, top), at(right, top + ky), at(right, top + y)],
        );
        corner(
            at(right, bottom - y),
            [
                at(right, bottom - ky),
                at(right - kx, bottom),
                at(right - x, bottom),
            ],
        );
        corner(
            at(left + x, bottom),
            [
                at(left + kx, bottom),
                at(left, bottom - ky),
                at(left, bottom - y),
            ],
        );
        Self::of(figure)
    }

    pub fn line(from: Point, to: Point) -> Self {
        let mut figure = Figure::polygon(&[from, to]);
        (figure.closed, figure.filled) = (false, false);
        Self::of(figure)
    }

    pub fn moved(mut self, matrix: &Matrix) -> Self {
        if *matrix == SAME {
            return self;
        }
        for figure in &mut self.figures {
            figure.start = apply(matrix, figure.start);
            for (segment, _) in &mut figure.segments {
                *segment = match *segment {
                    Segment::Line(to) => Segment::Line(apply(matrix, to)),
                    Segment::Curve(points) => {
                        Segment::Curve(points.map(|point| apply(matrix, point)))
                    }
                };
            }
        }
        self
    }

    /// What is filled, or what the pen goes over.
    pub fn path(&self, for_pen: bool) -> Option<Path> {
        let mut path = PathBuilder::new();
        let shown = |figure: &&Figure| for_pen || figure.filled;
        for figure in self.figures.iter().filter(shown) {
            let is_hidden = |flags: u32| for_pen && flags & UNSTROKED != 0;
            let is_broken = figure.segments.iter().any(|(_, flags)| is_hidden(*flags));
            path.move_to(figure.start.x, figure.start.y);
            for (segment, flags) in &figure.segments {
                match segment {
                    Segment::Line(to) | Segment::Curve([_, _, to]) if is_hidden(*flags) => {
                        path.move_to(to.x, to.y);
                    }
                    Segment::Line(to) => path.line_to(to.x, to.y),
                    Segment::Curve([a, b, c]) => path.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y),
                }
            }
            match (figure.closed, is_broken) {
                (true, false) => path.close(),
                (true, true) => path.line_to(figure.start.x, figure.start.y),
                (false, _) => {}
            }
        }
        path.finish()
    }

    pub fn from_path(path: &Path) -> Self {
        let mut shape = Self {
            figures: Vec::new(),
            winding: true,
        };
        let at = |point: tiny_skia::Point| Point {
            x: point.x,
            y: point.y,
        };
        for part in path.segments() {
            if let PathSegment::MoveTo(point) = part {
                let mut figure = Figure::new(at(point));
                figure.closed = false;
                shape.figures.push(figure);
                continue;
            }
            let Some(figure) = shape.figures.last_mut() else {
                continue;
            };
            let segment = match part {
                PathSegment::LineTo(to) => Segment::Line(at(to)),
                PathSegment::QuadTo(middle, to) => {
                    Segment::Curve(quadratic(figure.end(), at(middle), at(to)))
                }
                PathSegment::CubicTo(a, b, c) => Segment::Curve([a, b, c].map(at)),
                PathSegment::MoveTo(_) | PathSegment::Close => {
                    figure.closed = true;
                    continue;
                }
            };
            figure.segments.push((segment, 0));
        }
        shape.figures.retain(|figure| !figure.segments.is_empty());
        shape
    }

    /// The figures without curves.
    pub fn flat(&self, tolerance: f32) -> Vec<Line> {
        let tolerance = (tolerance as f64).max(1e-4);
        let lines = self.figures.iter().map(|figure| Line {
            points: figure.points(tolerance),
            closed: figure.closed,
        });
        lines.collect()
    }

    /// The ones that are filled, without curves.
    pub fn filled(&self, tolerance: f32) -> Vec<Line> {
        let lines = self.flat(tolerance).into_iter().zip(&self.figures);
        lines
            .filter_map(|(line, figure)| figure.filled.then_some(line))
            .collect()
    }

    /// Is that point inside?
    pub fn contains(&self, point: Point, tolerance: f32) -> bool {
        let (x, y) = wide(point);
        let mut turns = 0;
        let lines = self.filled(tolerance);
        if on_edge(&lines, (x, y), tolerance as f64) {
            return true;
        }
        for line in lines {
            for (at, &from) in line.points.iter().enumerate() {
                let to = line.points[(at + 1) % line.points.len()];
                if (from.1 <= y) == (to.1 <= y) {
                    continue;
                }
                let cross = from.0 + (y - from.1) / (to.1 - from.1) * (to.0 - from.0);
                if cross > x {
                    turns += if from.1 < to.1 { 1 } else { -1 };
                }
            }
        }
        self.is_inside(turns)
    }

    pub fn is_inside(&self, turns: i32) -> bool {
        match self.winding {
            true => turns != 0,
            false => turns & 1 != 0,
        }
    }

    /// The rectangle that contains it, not counting hollow figures.
    pub fn bounds(&self) -> Option<Rect> {
        let mut points = Vec::new();
        for line in self.filled(0.01) {
            points.extend(line.points);
        }
        let first = *points.first()?;
        let mut all = [first.0, first.1, first.0, first.1];
        for (x, y) in points {
            all = [all[0].min(x), all[1].min(y), all[2].max(x), all[3].max(y)];
        }
        let [left, top, right, bottom] = all.map(|value| value as f32);
        Some(Rect {
            left,
            top,
            right,
            bottom,
        })
    }

    /// The straight lines of all the figures, with the length of each one.
    fn steps(&self, tolerance: f32) -> Vec<(Spot, Spot, f64)> {
        let mut all = Vec::new();
        for line in self.flat(tolerance) {
            let mut points = line.points;
            if line.closed {
                points.push(points[0]);
            }
            let pairs = points.windows(2).map(|pair| {
                let length = libm::hypot(pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
                (pair[0], pair[1], length)
            });
            all.extend(pairs.filter(|(_, _, length)| *length > 0.0));
        }
        all
    }

    pub fn length(&self, tolerance: f32) -> f32 {
        let steps = self.steps(tolerance);
        steps.iter().map(|(_, _, length)| length).sum::<f64>() as f32
    }

    /// The point at that distance from the start, and which way the line goes there.
    pub fn point_at(&self, distance: f32, tolerance: f32) -> Option<(Point, Point)> {
        // With more detail than requested, so that the direction comes out right.
        let steps = self.steps(tolerance.min(0.001));
        let mut left = (distance as f64).max(0.0);
        let last = steps.len().checked_sub(1)?;
        for (at, (from, to, length)) in steps.into_iter().enumerate() {
            if left > length && at != last {
                left -= length;
                continue;
            }
            let way = ((to.0 - from.0) / length, (to.1 - from.1) / length);
            let left = left.min(length);
            let at = |x: f64, y: f64| Point {
                x: x as f32,
                y: y as f32,
            };
            let place = at(from.0 + way.0 * left, from.1 + way.1 * left);
            return Some((place, at(way.0, way.1)));
        }
        None
    }

    /// What a pen paints when going over it.
    pub fn widened(&self, width: f32, style: &stroke::Style, scale: f32) -> Self {
        match stroke::outline(self, width, style, scale) {
            Some(path) => Self::from_path(&path),
            None => Self {
                figures: Vec::new(),
                winding: true,
            },
        }
    }
}

/// Is that point on the edge of one of them, or very close?
pub fn on_edge(lines: &[Line], (x, y): (f64, f64), tolerance: f64) -> bool {
    lines.iter().any(|line| {
        line.points.iter().enumerate().any(|(at, &from)| {
            let to = line.points[(at + 1) % line.points.len()];
            let way = (to.0 - from.0, to.1 - from.1);
            let length = way.0 * way.0 + way.1 * way.1;
            let along = ((x - from.0) * way.0 + (y - from.1) * way.1) / length;
            let along = if length > 0.0 {
                along.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (x, y) = (from.0 + way.0 * along - x, from.1 + way.1 * along - y);
            x * x + y * y <= tolerance * tolerance
        })
    })
}

/// A curve with a single control point, as one with two.
pub fn quadratic(from: Point, middle: Point, to: Point) -> [Point; 3] {
    let mix = |end: Point| Point {
        x: end.x + (middle.x - end.x) * 2.0 / 3.0,
        y: end.y + (middle.y - end.y) * 2.0 / 3.0,
    };
    [mix(from), mix(to), to]
}
