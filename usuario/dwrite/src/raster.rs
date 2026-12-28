//! Turns the outline of a glyph into pixels, with how much of each one it covers.

use alloc::vec::Vec;
use ttf_parser::OutlineBuilder;

/// How much each glyph is slanted when faking an italic: the same as in Windows.
pub const SLANT: f32 = 87.0 / 256.0;

pub fn floor(value: f32) -> i32 {
    let whole = value as i32;
    whole - (whole as f32 > value) as i32
}

pub fn ceil(value: f32) -> i32 {
    -floor(-value)
}

/// What the matrix of normal text does: nothing.
pub const SAME: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// The outline in pixels, split into straight lines, with the vertical axis pointing down.
pub struct Outline {
    lines: Vec<[(f32, f32); 2]>,
    scale: f32,
    slant: f32,
    /// With the glyphs lying to the left.
    is_sideways: bool,
    /// `DWRITE_MATRIX`: rotates, stretches or moves what is already placed.
    matrix: [f32; 6],
    pen: (f32, f32),
    first: (f32, f32),
    last: (f32, f32),
}

impl Outline {
    pub fn new(scale: f32, is_oblique: bool, is_sideways: bool, matrix: [f32; 6]) -> Self {
        Self {
            lines: Vec::new(),
            scale,
            slant: if is_oblique { SLANT } else { 0.0 },
            is_sideways,
            matrix,
            pen: (0.0, 0.0),
            first: (0.0, 0.0),
            last: (0.0, 0.0),
        }
    }

    /// Puts the pen at that point, for the glyph drawn next.
    pub fn start_at(&mut self, pen: (f32, f32)) {
        self.pen = pen;
    }

    fn place(&self, x: f32, y: f32) -> (f32, f32) {
        let lean = floor(x * self.slant + 0.5) as f32 * self.scale;
        let (x, y) = (x * self.scale, y * self.scale);
        let (x, y) = match self.is_sideways {
            // When lying down, the italic slants towards the same side as the others.
            true => (self.pen.0 - y + lean, self.pen.1 - x),
            false => (self.pen.0 + x + y * self.slant, self.pen.1 - y),
        };
        let [m11, m12, m21, m22, dx, dy] = self.matrix;
        (x * m11 + y * m21 + dx, x * m12 + y * m22 + dy)
    }

    fn line(&mut self, to: (f32, f32)) {
        self.lines.push([self.last, to]);
        self.last = to;
    }

    /// Splits a curve into pieces so short that it is not noticeable: `bend` is how far it strays
    /// from the straight line.
    fn curve(&mut self, bend: f32, at: impl Fn(f32) -> (f32, f32)) {
        const TOLERANCE: f32 = 0.05;
        let mut parts = 1;
        while (parts * parts) as f32 * TOLERANCE < bend && parts < 64 {
            parts += 1;
        }
        for part in 1..=parts {
            self.line(at(part as f32 / parts as f32));
        }
    }

    /// The pixels it touches: left, top, right and bottom. Windows looks at a few points of each
    /// one: those it barely grazes do not count.
    pub fn bounds(&self) -> [i32; 4] {
        const TOUCH: (f32, f32) = (1.0 / 12.0, 1.0 / 8.0);
        let points = || self.lines.iter().flatten();
        if self.lines.is_empty() {
            return [0; 4];
        }
        let least = |of: fn(&(f32, f32)) -> f32| points().map(of).fold(f32::MAX, f32::min);
        let most = |of: fn(&(f32, f32)) -> f32| points().map(of).fold(f32::MIN, f32::max);
        [
            floor(least(|p| p.0) + TOUCH.0),
            floor(least(|p| p.1) + TOUCH.1),
            ceil(most(|p| p.0) - TOUCH.0),
            ceil(most(|p| p.1) - TOUCH.1),
        ]
    }

    /// How much of each pixel of that rectangle it covers, from 0 to 1. Each pixel is split
    /// horizontally into `across` columns.
    pub fn cover(&self, [left, top, right, bottom]: [i32; 4], across: i32) -> Vec<f32> {
        let columns = ((right - left).max(0) * across) as usize;
        let rows = (bottom - top).max(0) as usize;
        // One more column, for what is left to the right of the last one.
        let mut changes = alloc::vec![0.0; (columns + 1) * rows];
        for &[from, to] in &self.lines {
            let place = |(x, y): (f32, f32)| ((x - left as f32) * across as f32, y - top as f32);
            edge(&mut changes, (columns, rows), place(from), place(to));
        }
        let mut covered = Vec::with_capacity(columns * rows);
        for row in changes.chunks_exact(columns + 1) {
            let mut total = 0.0;
            covered.extend(row[..columns].iter().map(|change| {
                total += change;
                f32::abs(total).min(1.0)
            }));
        }
        covered
    }
}

/// Records in each row how much a line changes the coverage from each column on.
fn edge(changes: &mut [f32], (columns, rows): (usize, usize), a: (f32, f32), b: (f32, f32)) {
    if a.1 == b.1 {
        return;
    }
    let (direction, from, to) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
    let slope = (to.0 - from.0) / (to.1 - from.1);
    let x_at = |y: f32| from.0 + (y - from.1) * slope;
    let first = floor(from.1).max(0) as usize;
    let last = (ceil(to.1).max(0) as usize).min(rows);
    for row in first..last {
        let top = from.1.max(row as f32);
        let bottom = to.1.min((row + 1) as f32);
        let (start, end) = (x_at(top), x_at(bottom));
        let (left, right) = (start.min(end), start.max(end));
        let mut add = |column: i32, amount: f32| {
            let column = (column.max(0) as usize).min(columns);
            changes[row * (columns + 1) + column] += amount * direction;
        };
        // It is split at the columns it crosses.
        let mut x = left;
        loop {
            let column = floor(x);
            let next = right.min((column + 1) as f32);
            let part = if right > left {
                (next - x) / (right - left)
            } else {
                1.0
            };
            let height = (bottom - top) * part;
            // What lies to the left of the line within its column.
            let inside = (x + next) / 2.0 - column as f32;
            add(column, height * (1.0 - inside));
            add(column + 1, height * inside);
            if next >= right {
                break;
            }
            x = next;
        }
    }
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.last = self.place(x, y);
        self.first = self.last;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line(self.place(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.last, self.place(x1, y1), self.place(x, y));
        let bend = f32::abs(a.0 - 2.0 * b.0 + c.0) + f32::abs(a.1 - 2.0 * b.1 + c.1);
        self.curve(bend / 4.0, |t| {
            let mix = |a: f32, b: f32, c: f32| {
                let u = 1.0 - t;
                u * u * a + 2.0 * u * t * b + t * t * c
            };
            (mix(a.0, b.0, c.0), mix(a.1, b.1, c.1))
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b) = (self.last, self.place(x1, y1));
        let (c, d) = (self.place(x2, y2), self.place(x, y));
        let away = |a: f32, b: f32, c: f32| f32::abs(a - 2.0 * b + c);
        let first = away(a.0, b.0, c.0) + away(a.1, b.1, c.1);
        let second = away(b.0, c.0, d.0) + away(b.1, c.1, d.1);
        self.curve(first.max(second), |t| {
            let mix = |a: f32, b: f32, c: f32, d: f32| {
                let u = 1.0 - t;
                u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
            };
            (mix(a.0, b.0, c.0, d.0), mix(a.1, b.1, c.1, d.1))
        });
    }

    fn close(&mut self) {
        self.line(self.first);
    }
}
