//! Thickens the outline of a glyph from a font that has no bold of its own.

use crate::fonts::Font;
use crate::raster;
use alloc::vec::Vec;
use ttf_parser::{GlyphId, OutlineBuilder};

/// What fraction of its size a glyph is thickened by.
const PART: f32 = 50.0;

#[derive(Clone, Copy)]
enum Step {
    Line,
    Quad,
    Curve,
}

impl Step {
    /// How many points it has.
    fn count(self) -> usize {
        match self {
            Self::Line => 1,
            Self::Quad => 2,
            Self::Curve => 3,
        }
    }
}

/// One contour: where it goes through and how, from the first point.
#[derive(Default)]
struct Contour {
    points: Vec<[f32; 2]>,
    steps: Vec<Step>,
}

#[derive(Default)]
struct Contours(Vec<Contour>);

impl Contours {
    fn step(&mut self, step: Step, points: &[[f32; 2]]) {
        if let Some(contour) = self.0.last_mut() {
            contour.steps.push(step);
            contour.points.extend(points);
        }
    }
}

impl OutlineBuilder for Contours {
    fn move_to(&mut self, x: f32, y: f32) {
        let points = alloc::vec![[x, y]];
        let steps = Vec::new();
        self.0.push(Contour { points, steps });
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.step(Step::Line, &[[x, y]]);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.step(Step::Quad, &[[x1, y1], [x, y]]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.step(Step::Curve, &[[x1, y1], [x2, y2], [x, y]]);
    }

    fn close(&mut self) {}
}

/// The outline of a glyph, thickened if it has to be simulated.
pub fn outline(font: &Font, glyph: u16, target: &mut dyn OutlineBuilder) {
    let glyph = GlyphId(glyph);
    if !font.is_bold_simulated {
        font.face.outline_glyph(glyph, &mut Builder(target));
        return;
    }
    let mut contours = Contours::default();
    font.face.outline_glyph(glyph, &mut contours);
    let area: f32 = contours.0.iter().map(|contour| area(&contour.points)).sum();
    // The outside is on the left if the contours go clockwise.
    let side = if area < 0.0 { 1.0 } else { -1.0 };
    let half = raster::floor(font.units() / PART / 2.0) as f32;
    for contour in contours.0 {
        let points = grown(&contour, half, side);
        let Some((first, mut rest)) = points.split_first() else {
            continue;
        };
        target.move_to(first[0], first[1]);
        for step in contour.steps {
            let (own, next) = rest.split_at(step.count());
            rest = next;
            match *own {
                [[x, y]] => target.line_to(x, y),
                [[x1, y1], [x, y]] => target.quad_to(x1, y1, x, y),
                [[x1, y1], [x2, y2], [x, y]] => target.curve_to(x1, y1, x2, y2, x, y),
                _ => {}
            }
        }
        target.close();
    }
}

struct Builder<'a>(&'a mut dyn OutlineBuilder);

impl OutlineBuilder for Builder<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.curve_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

/// Positive if the contour goes counterclockwise.
fn area(points: &[[f32; 2]]) -> f32 {
    let next = points.iter().cycle().skip(1);
    let parts = points.iter().zip(next);
    parts.map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum()
}

/// Moves each point away from the two sides it joins. Everything is then moved by the same amount,
/// so that the glyph grows upwards and to the right without changing place.
fn grown(contour: &Contour, half: f32, side: f32) -> Vec<[f32; 2]> {
    let points = &contour.points;
    let count = points.len();
    let toward = |a: [f32; 2], b: [f32; 2]| {
        let [x, y] = [b[0] - a[0], b[1] - a[1]];
        let length = libm::sqrtf(x * x + y * y);
        (length > 0.0).then_some([x / length, y / length])
    };
    let grown = |(at, &point): (usize, &[f32; 2])| {
        // A repeated point has no direction: that of the next one is used.
        let mut before = (1..count).map(|back| points[(at + count - back) % count]);
        let mut after = (1..count).map(|on| points[(at + on) % count]);
        let from = before.find_map(|other| toward(other, point));
        let to = after.find_map(|other| toward(point, other));
        let (Some(from), Some(to)) = (from, to) else {
            return point;
        };
        // At a sharp corner it would go extremely far: it never moves away more than a straight
        // side.
        let turn = (1.0 + from[0] * to[0] + from[1] * to[1]).max(f32::EPSILON);
        let apart = |sum: f32| (sum / turn * half * side).clamp(-half, half);
        let x = apart(-from[1] - to[1]);
        let y = apart(from[0] + to[0]);
        // To the right it grows one unit more.
        let more = if x > 0.0 { 1.0 } else { 0.0 };
        [point[0] + x + half + more, point[1] + y + half]
    };
    let mut found: Vec<_> = points.iter().enumerate().map(grown).collect();
    // The midpoint between two curves is not in the file: it comes from those at its sides.
    let half_way = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let mut at = 0;
    for steps in contour.steps.windows(2) {
        at += steps[0].count();
        let is_curve = matches!(steps, [Step::Quad, Step::Quad]);
        if is_curve && points[at] == half_way(points[at - 1], points[at + 1]) {
            found[at] = half_way(found[at - 1], found[at + 1]);
        }
    }
    found
}

/// How much it grows, in units of the file.
pub fn growth(font: &Font) -> u16 {
    match font.is_bold_simulated {
        true => (font.units() / PART + 0.5) as u16,
        false => 0,
    }
}

/// And in pixels, which are always whole.
pub fn pixels(font: &Font, scale: f32) -> i32 {
    match font.is_bold_simulated {
        true => ((font.units() / PART * scale + 0.5) as i32).max(1),
        false => 0,
    }
}
