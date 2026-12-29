//! Which part of each pixel some polygons cover.
//!
//! With antialiased edges, a grid 8 points wide by 4 high is looked at in each pixel, as GDI+ does.
//! Without antialiasing, only its center.

use crate::Point;
use alloc::vec::Vec;

/// How many parts a pixel has for GDI+, whatever the edges look like.
const PARTS: f32 = 16.0;

/// If it is only an upright rectangle, on the nearest part of a pixel.
pub fn near_rectangle(polygons: &mut [Vec<Point>]) {
    let [polygon] = polygons else {
        return;
    };
    let &[a, b, c, d] = &polygon[..] else {
        return;
    };
    let is_level = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x;
    let is_standing = a.x == b.x && b.y == c.y && c.x == d.x && d.y == a.y;
    if is_level || is_standing {
        let near = |value: f32| libm::floorf(value * PARTS + 0.5) / PARTS;
        for point in polygon {
            *point = Point::new(near(point.x), near(point.y));
        }
    }
}

/// How the edges look.
#[derive(Clone, Copy, PartialEq)]
pub enum Edges {
    /// Each pixel is inside or outside.
    Sharp,
    /// By the points inside of a grid of 8 by 4, or of 8 by 8.
    Smooth,
    Smoothest,
    /// The grid of 8 by 4 of the letters, which is half a point further.
    Letters,
}

impl Edges {
    /// The points in a pixel, and where the first one is.
    fn grid(self) -> ((i32, i32), f32) {
        match self {
            Self::Sharp => ((1, 1), 0.5),
            Self::Smooth => ((8, 4), 0.0),
            Self::Smoothest => ((8, 8), 0.0),
            Self::Letters => ((8, 4), 0.5),
        }
    }
}

/// On the next part of a pixel, except for what a calculation error can add.
pub fn next_part(polygons: &[Vec<Point>]) -> Vec<Vec<Point>> {
    const ERROR: f32 = 1.0 / 64.0;
    let next = |value: f32| libm::ceilf(value * PARTS - ERROR) / PARTS;
    let point = |point: &Point| Point::new(next(point.x), next(point.y));
    let polygons = polygons.iter();
    polygons
        .map(|polygon| polygon.iter().map(point).collect())
        .collect()
}

/// A rectangle of pixels: left, top, right and bottom, the last two excluded.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn is_empty(&self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub fn within(&self, other: &Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    pub fn rect(&self) -> crate::Rect {
        let [left, top, right, bottom] =
            [self.left, self.top, self.right, self.bottom].map(|edge| edge as f32);
        crate::Rect::new(left, top, right - left, bottom - top)
    }

    pub fn width(&self) -> usize {
        (self.right - self.left).max(0) as usize
    }

    /// The pixels those polygons touch.
    pub fn around(polygons: &[Vec<Point>]) -> Self {
        let bounds = crate::Rect::around(polygons.iter().flatten().copied());
        Self {
            left: libm::floorf(bounds.x) as i32,
            top: libm::floorf(bounds.y) as i32,
            right: (libm::ceilf(bounds.right()) as i32).saturating_add(1),
            bottom: (libm::ceilf(bounds.bottom()) as i32).saturating_add(1),
        }
    }
}

struct Edge {
    top: f32,
    bottom: f32,
    /// Where it crosses row zero, and how far it advances per row.
    x: f32,
    slope: f32,
    direction: i32,
}

/// Gives each row of `area` with something covered, from 0 to 255 per pixel. The polygons close by
/// themselves, and pixel (0, 0) goes from 0 to 1.
pub fn cover(
    polygons: &[Vec<Point>],
    is_winding: bool,
    looks: Edges,
    area: &Area,
    mut row_done: impl FnMut(i32, &mut [u8]),
) {
    let ((across, down), first) = looks.grid();
    /// The points are rounded, so that a calculation error does not change anything.
    const STEP: f32 = 1024.0;
    let snap = |point: &Point| {
        Point::new(
            libm::roundf(point.x * STEP) / STEP,
            libm::roundf(point.y * STEP) / STEP,
        )
    };
    let mut edges = Vec::new();
    for polygon in polygons {
        let next = polygon.iter().cycle().skip(1);
        for (a, b) in polygon.iter().map(snap).zip(next.map(snap)) {
            if a.y == b.y {
                continue;
            }
            let (direction, from, to) = if a.y < b.y { (1, a, b) } else { (-1, b, a) };
            let slope = (to.x - from.x) / (to.y - from.y);
            edges.push(Edge {
                top: from.y,
                bottom: to.y,
                x: from.x - from.y * slope,
                slope,
                direction,
            });
        }
    }
    edges.sort_unstable_by(|a, b| a.top.total_cmp(&b.top));

    let width = area.width();
    let whole = across * down;
    // What changes the coverage from each pixel on, and what belongs only to it.
    let mut change = alloc::vec![0i32; width + 1];
    let mut alone = alloc::vec![0i32; width + 1];
    let mut row = alloc::vec![0u8; width];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    let (mut waiting, mut active) = (0, Vec::<usize>::new());
    for y in area.top..area.bottom {
        let mut is_touched = false;
        for part in 0..down {
            let level = y as f32 + (part as f32 + first) / down as f32;
            while edges.get(waiting).is_some_and(|edge| edge.top <= level) {
                active.push(waiting);
                waiting += 1;
            }
            active.retain(|&index| edges[index].bottom > level);
            crossings.clear();
            crossings.extend(active.iter().map(|&index| {
                let edge = &edges[index];
                (edge.x + level * edge.slope, edge.direction)
            }));
            crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));

            let mut turns = 0;
            let mut start = 0.0;
            for &(x, direction) in &crossings {
                let was_inside = turns != 0;
                turns = if is_winding {
                    turns + direction
                } else {
                    turns ^ 1
                };
                match (was_inside, turns != 0) {
                    (false, true) => start = x,
                    (true, false) => {
                        // From points inside the pixel to points from the edge of `area`.
                        let place = |x: f32| {
                            let x = (x - area.left as f32) * across as f32 - first;
                            libm::ceilf(x).clamp(0.0, (width as i32 * across) as f32) as i32
                        };
                        let (from, to) = (place(start), place(x));
                        if from >= to {
                            continue;
                        }
                        is_touched = true;
                        let (first, last) = ((from / across) as usize, (to / across) as usize);
                        if first == last {
                            alone[first] += to - from;
                        } else {
                            alone[first] += across - from % across;
                            change[first + 1] += across;
                            change[last] -= across;
                            alone[last] += to % across;
                        }
                    }
                    _ => {}
                }
            }
        }
        if !is_touched {
            continue;
        }
        let mut total = 0;
        for (index, pixel) in row.iter_mut().enumerate() {
            total += change[index];
            let points = (total + alone[index]).min(whole);
            *pixel = ((points * 255 * 2 + whole) / (whole * 2)) as u8;
        }
        change.fill(0);
        alone.fill(0);
        row_done(y, &mut row);
    }
}
