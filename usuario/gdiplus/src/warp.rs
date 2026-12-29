//! Stretches a path so that a rectangle becomes any figure with four sides.

use crate::matrix::{Matrix, or_same};
use crate::path::{Figure, Path, at_least};
use crate::{Failure, Point, Rect, Result, api, at};
use alloc::vec::Vec;

/// Where the corners go: top left, top right, bottom left and bottom right.
struct Warp {
    rect: Rect,
    corners: [Point; 4],
    /// The last row of the matrix that gives perspective. Without it, it goes in proportion.
    depth: Option<[f32; 2]>,
}

/// `WarpModeBilinear`.
const IN_PROPORTION: i32 = 1;

impl Warp {
    fn new(rect: Rect, points: &[Point], mode: i32) -> Result<Self> {
        let [one, two, three] = [points[0], points[1], points[2]];
        let fourth = Point::new(two.x + three.x - one.x, two.y + three.y - one.y);
        let four = points.get(3).copied().unwrap_or(fourth);
        if rect.width == 0.0 || rect.height == 0.0 {
            return Err(Failure::InvalidParameter);
        }
        let less = |a: Point, b: Point| Point::new(a.x - b.x, a.y - b.y);
        let depth = (mode != IN_PROPORTION).then(|| {
            let (a, b) = (less(two, four), less(three, four));
            let extra = less(four, fourth);
            let whole = a.x * b.y - a.y * b.x;
            match whole == 0.0 {
                true => [0.0; 2],
                false => [
                    (extra.x * b.y - extra.y * b.x) / whole,
                    (a.x * extra.y - a.y * extra.x) / whole,
                ],
            }
        });
        Ok(Self {
            rect,
            corners: [one, two, three, four],
            depth,
        })
    }

    fn place(&self, point: Point) -> Point {
        let across = (point.x - self.rect.x) / self.rect.width;
        let down = (point.y - self.rect.y) / self.rect.height;
        let [one, two, three, four] = self.corners;
        let mix = |of: fn(Point) -> f32| {
            let [one, two, three, four] = [one, two, three, four].map(of);
            match self.depth {
                None => {
                    let top = one + (two - one) * across;
                    let bottom = three + (four - three) * across;
                    top + (bottom - top) * down
                }
                Some([right, below]) => {
                    let x = (two - one + right * two) * across;
                    let y = (three - one + below * three) * down;
                    (x + y + one) / (right * across + below * down + 1.0)
                }
            }
        };
        Point::new(mix(|point| point.x), mix(|point| point.y))
    }

    /// Straight lines stop being so: they are split.
    fn figure(&self, figure: Figure) -> Figure {
        /// No piece is longer than this part of the rectangle.
        const PART: f32 = 1.0 / 32.0;
        let Figure {
            mut points,
            is_closed,
        } = figure;
        if is_closed {
            points.push(points[0]);
        }
        let longest = f32::max(self.rect.width.abs(), self.rect.height.abs()) * PART;
        let mut result: Vec<Point> = alloc::vec![self.place(points[0])];
        for pair in points.windows(2) {
            let (wide, high) = (pair[1].x - pair[0].x, pair[1].y - pair[0].y);
            let count = libm::ceilf(libm::hypotf(wide, high) / longest).clamp(1.0, 256.0);
            result.extend((1..=count as usize).map(|part| {
                let along = part as f32 / count;
                self.place(Point::new(
                    pair[0].x + wide * along,
                    pair[0].y + high * along,
                ))
            }));
        }
        if is_closed {
            result.pop();
        }
        Figure {
            points: result,
            is_closed,
        }
    }
}

api! {
    fn GdipWarpPath(
        path: *mut Path, matrix: *const Matrix, points: *const Point, count: i32, x: f32, y: f32,
        width: f32, height: f32, mode: i32, flatness: f32,
    ) {
        if count > 4 {
            return Err(Failure::InvalidParameter);
        }
        let points = at_least(points, count, 3)?;
        let warp = Warp::new(Rect::new(x, y, width, height), &points, mode)?;
        let path = at(path)?;
        let figures = path.flatten(&Matrix::SAME, flatness).into_iter();
        let figures = figures.map(|figure| warp.figure(figure));
        *path = Path::from_figures(figures, path.mode);
        path.transform(&or_same(matrix));
    }
}
