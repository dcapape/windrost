//! Images that are drawn rotated, shrunk or in perspective: where each pixel ends up and what color
//! it gets.

use crate::brush;
use crate::image::outer;
use crate::picture::{CLEAR, Cells, Picture, Pixel, mix, scaled};
use crate::types::{Matrix, Rect};

/// A transformation with perspective: takes `(x, y, 1)` to `(x, y, w)`, by rows.
#[derive(Clone, Copy)]
pub struct Lean([[f32; 3]; 3]);

impl Lean {
    pub fn new(rows: [[f32; 3]; 3]) -> Self {
        Self(rows)
    }

    pub fn flat(&[a, b, c, d, x, y]: &Matrix) -> Self {
        Self([[a, b, 0.0], [c, d, 0.0], [x, y, 1.0]])
    }

    /// From a four-by-four one, for what is at height zero.
    pub fn of(m: &[f32; 16]) -> Self {
        Self([
            [m[0], m[1], m[3]],
            [m[4], m[5], m[7]],
            [m[12], m[13], m[15]],
        ])
    }

    /// First this one and then the other.
    pub fn then(&self, next: &Self) -> Self {
        Self(self.0.map(|row| {
            core::array::from_fn(|at| (0..3).map(|other| row[other] * next.0[other][at]).sum())
        }))
    }

    pub fn invert(&self) -> Option<Self> {
        let [[a, b, c], [d, e, f], [g, h, i]] = self.0.map(|row| row.map(|part| part as f64));
        let value = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if value == 0.0 || !value.is_finite() {
            return None;
        }
        let all = [
            [e * i - f * h, c * h - b * i, b * f - c * e],
            [f * g - d * i, a * i - c * g, c * d - a * f],
            [d * h - e * g, b * g - a * h, a * e - b * d],
        ];
        Some(Self(all.map(|row| row.map(|part| (part / value) as f32))))
    }

    /// Where a point ends up. Nothing, if it is behind the viewer.
    pub fn place(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let part = |at: usize| x * self.0[0][at] + y * self.0[1][at] + self.0[2][at];
        let w = part(2);
        (w > 1e-6).then(|| (part(0) / w, part(1) / w))
    }

    /// What a rectangle takes up.
    pub fn around(&self, rect: &Rect) -> Rect {
        let rect = rect.limited();
        let corners = [
            (rect.left, rect.top),
            (rect.right, rect.top),
            (rect.left, rect.bottom),
            (rect.right, rect.bottom),
        ];
        let mut points = alloc::vec::Vec::new();
        for (x, y) in corners {
            match self.place(x, y) {
                Some((x, y)) => points.push(crate::types::Point { x, y }),
                None => return Rect::INFINITE,
            }
        }
        Rect::of(&points)
    }

    /// A transformed image, in some pixels. `edges` is what is seen of it, in its own pixels. With
    /// `is_soft`, the edge blends into the emptiness; otherwise, it is cut and the cut is smoothed.
    pub fn sampled(
        &self,
        source: &Picture,
        edges: &Rect,
        cells: Cells,
        how: u32,
        is_soft: bool,
    ) -> Option<Picture> {
        let back = self.invert()?;
        let inside = Rect {
            left: source.area.left as f32,
            top: source.area.top as f32,
            right: source.area.right as f32,
            bottom: source.area.bottom as f32,
        };
        let (soft, hard) = (Rect::INFINITE, edges.within(&inside));
        let edges = if is_soft { &soft } else { &hard };
        Some(Picture::made(cells, |x, y| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let Some((u, v)) = back.place(x, y) else {
                return CLEAR;
            };
            // What changes from one pixel to the next.
            let step = |x: f32, y: f32| {
                let (a, b) = back.place(x, y).unwrap_or((u, v));
                (a - u, b - v)
            };
            let covered = if is_soft {
                1.0
            } else {
                let (right, down) = (step(x + 1.0, y), step(x, y + 1.0));
                let wide = libm::hypotf(right.0, down.0).max(1e-6);
                let high = libm::hypotf(right.1, down.1).max(1e-6);
                let part = |inside: f32| (inside + 0.5).clamp(0.0, 1.0);
                let across = part((u - edges.left) / wide).min(part((edges.right - u) / wide));
                let along = part((v - edges.top) / high).min(part((edges.bottom - v) / high));
                across * along
            };
            if covered <= 0.0 {
                return CLEAR;
            }
            scaled(
                pick(source, u, v, how, (!is_soft).then_some(edges)),
                covered,
            )
        }))
    }
}

/// The color of a point that does not fall exactly on a pixel. With `edges`, what is outside is
/// like the edge.
pub fn pick(source: &Picture, u: f32, v: f32, how: u32, edges: Option<&Rect>) -> Pixel {
    let limits = edges.map(outer);
    let at = |x: i32, y: i32| match limits {
        Some(limits) if !limits.is_empty() => source.at(
            x.clamp(limits.left, limits.right - 1),
            y.clamp(limits.top, limits.bottom - 1),
        ),
        _ => source.at(x, y),
    };
    if how == 0 {
        // Exactly on the edge between two, the one on the left.
        return at(libm::floorf(u) as i32, libm::floorf(v) as i32);
    }
    let (left, top) = (libm::floorf(u - 0.5), libm::floorf(v - 0.5));
    let (right, down) = (u - 0.5 - left, v - 0.5 - top);
    let (left, top) = (left as i32, top as i32);
    if how == 2 || how == brush::BEST {
        return cubic(at, (left, top), (right, down));
    }
    mix(
        mix(at(left, top), at(left + 1, top), right),
        mix(at(left, top + 1), at(left + 1, top + 1), right),
        down,
    )
}

/// With the sixteen around it, with the Catmull-Rom curve.
fn cubic(
    at: impl Fn(i32, i32) -> Pixel,
    (left, top): (i32, i32),
    (right, down): (f32, f32),
) -> Pixel {
    let weights = |t: f32| {
        let (t2, t3) = (t * t, t * t * t);
        [
            (-t + 2.0 * t2 - t3) / 2.0,
            (2.0 - 5.0 * t2 + 3.0 * t3) / 2.0,
            (t + 4.0 * t2 - 3.0 * t3) / 2.0,
            (t3 - t2) / 2.0,
        ]
    };
    let (across, along) = (weights(right), weights(down));
    let mut all = CLEAR;
    for (y, along) in along.iter().enumerate() {
        for (x, across) in across.iter().enumerate() {
            let pixel = at(left + x as i32 - 1, top + y as i32 - 1);
            for (sum, part) in all.iter_mut().zip(pixel) {
                *sum += part * across * along;
            }
        }
    }
    all
}

/// How the image ends (`D2D1_BORDER_MODE`).
#[derive(Clone, Copy, PartialEq)]
pub enum Border {
    /// It blends into the emptiness.
    Soft,
    /// It is cut, and the last pixel continues the same up to the cut.
    Hard,
}

impl Border {
    pub fn of(mode: u32) -> Self {
        match mode {
            0 => Self::Soft,
            _ => Self::Hard,
        }
    }
}

fn is_cubic(how: u32) -> bool {
    matches!(how, 2 | 5)
}

/// The pixels taken up by something already transformed.
pub fn placed(lean: &Lean, area: &Rect, how: u32, border: Border) -> Rect {
    if area.is_empty() {
        return Rect::default();
    }
    if area.left.is_infinite() || area.top.is_infinite() {
        return Rect::INFINITE;
    }
    // How far the last pixel reaches when blending.
    let reach = match border {
        Border::Hard => 0.0,
        Border::Soft if how == 0 => 0.0,
        Border::Soft if is_cubic(how) => 1.5,
        Border::Soft => 0.5,
    };
    centers(&lean.around(&area.grown(reach, reach)), border)
}

/// The pixels whose center is inside.
///
/// One that falls exactly on the left edge counts if the image is cut there, and if it blends it no
/// longer has anything.
fn centers(rect: &Rect, border: Border) -> Rect {
    /// The error in the calculation.
    const LITTLE: f32 = 1e-3;
    let side = if border == Border::Hard {
        -LITTLE
    } else {
        LITTLE
    };
    Rect {
        left: libm::floorf(rect.left + 0.5 + side),
        top: libm::floorf(rect.top + 0.5 + side),
        right: libm::ceilf(rect.right - 0.5 - LITTLE),
        bottom: libm::ceilf(rect.bottom - 0.5 - LITTLE),
    }
}

/// A piece of something transformed. `make` gives a piece of the original, which takes up `area`.
pub fn lean_with(
    make: &dyn Fn(Cells) -> Result<Picture, i32>,
    area: &Rect,
    lean: &Lean,
    cells: Cells,
    how: u32,
    border: Border,
) -> Result<Picture, i32> {
    let Some(back) = lean.invert() else {
        return Ok(Picture::new(cells));
    };
    let target = Rect {
        left: cells.left as f32,
        top: cells.top as f32,
        right: cells.right as f32,
        bottom: cells.bottom as f32,
    };
    let edges = outer(area);
    let source = make(outer(&back.around(&target)).grown(3, 3).within(&edges))?;
    let limits = (border == Border::Hard).then_some(area);
    Ok(Picture::made(cells, |x, y| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let Some((u, v)) = back.place(x, y) else {
            return CLEAR;
        };
        if let Some(area) = limits {
            /// The error in the calculation.
            const LITTLE: f32 = 1e-3;
            let is_across = u > area.left - LITTLE && u < area.right - LITTLE;
            if !is_across || v < area.top - LITTLE || v > area.bottom - LITTLE {
                return CLEAR;
            }
        }
        let one = |u, v| pick(&source, u, v, if how == 5 { 2 } else { how }, limits);
        if how < 3 {
            return one(u, v);
        }
        // When shrinking, everything that falls in the pixel is looked at, not just the center.
        let step = |x, y| {
            let (a, b) = back.place(x, y).unwrap_or((u, v));
            (a - u, b - v)
        };
        let (across, along) = (step(x + 1.0, y), step(x, y + 1.0));
        let count = |(a, b): (f32, f32)| {
            const MOST: f32 = 16.0;
            libm::ceilf(libm::hypotf(a, b) - 0.01).clamp(1.0, MOST) as i32
        };
        let (wide, high) = (count(across), count(along));
        let mut sum = CLEAR;
        for row in 0..high {
            for column in 0..wide {
                let share = |at: i32, all: i32| (at as f32 + 0.5) / all as f32 - 0.5;
                let (right, down) = (share(column, wide), share(row, high));
                let pixel = one(
                    u + across.0 * right + along.0 * down,
                    v + across.1 * right + along.1 * down,
                );
                for (sum, part) in sum.iter_mut().zip(pixel) {
                    *sum += part;
                }
            }
        }
        scaled(sum, 1.0 / (wide * high) as f32)
    }))
}
