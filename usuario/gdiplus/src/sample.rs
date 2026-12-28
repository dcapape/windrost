//! Drawing images: which points of the original each pixel comes from.
//!
//! The quality modes average, when shrinking, all the points that fall in each pixel. The others
//! only look at those around it, as in Windows.

use crate::bitmap::Image;
use crate::graphics::Graphics;
use crate::matrix::Matrix;
use crate::raster::{Area, cover};
use crate::surface::{divide, multiply};
use crate::{Failure, Point, Rect, Result, WholePoint, WholeRect, api, at, discard, give, list};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// `ImageAttributes`: here, only what is beyond the edge.
#[derive(Clone)]
pub struct Attributes {
    wrap: i32,
    color: u32,
}

const CLAMP: i32 = 4;

impl Attributes {
    const NONE: Self = Self {
        wrap: CLAMP,
        color: 0,
    };

    /// The point of the image that stands in for another one outside it.
    fn place(&self, at: i32, size: i32, is_flipped: bool) -> Option<i32> {
        if (0..size).contains(&at) {
            return Some(at);
        }
        if self.wrap == CLAMP {
            return None;
        }
        let (turn, rest) = (at.div_euclid(size), at.rem_euclid(size));
        Some(match is_flipped && turn & 1 != 0 {
            true => size - 1 - rest,
            false => rest,
        })
    }

    fn across(&self, x: i32, width: i32) -> Option<i32> {
        self.place(x, width, matches!(self.wrap, 1 | 3))
    }

    fn down(&self, y: i32, height: i32) -> Option<i32> {
        self.place(y, height, matches!(self.wrap, 2 | 3))
    }
}

/// `InterpolationMode`.
const BICUBIC: i32 = 4;
const NEAREST: i32 = 5;
const FINE_BILINEAR: i32 = 6;
const FINE_BICUBIC: i32 = 7;

/// How much a point counts depending on how far away it is.
fn triangle(away: f32) -> f32 {
    (1.0 - f32::abs(away)).max(0.0)
}

fn cubic(away: f32) -> f32 {
    /// How much the edges are sharpened.
    const SHARP: f32 = -0.5;
    let x = f32::abs(away);
    if x < 1.0 {
        ((SHARP + 2.0) * x - (SHARP + 3.0)) * x * x + 1.0
    } else if x < 2.0 {
        ((SHARP * x - 5.0 * SHARP) * x + 8.0 * SHARP) * x - 4.0 * SHARP
    } else {
        0.0
    }
}

/// A color multiplied by its opacity, with decimals.
type Color = [f32; 4];

fn add(sum: &mut Color, color: u32, weight: f32) {
    for (total, channel) in sum.iter_mut().zip(color.to_be_bytes()) {
        *total += channel as f32 * weight;
    }
}

fn finish([a, r, g, b]: Color) -> u32 {
    let alpha = a.clamp(0.0, 255.0);
    let channel = |value: f32| (value.clamp(0.0, alpha) + 0.5) as u8;
    divide(u32::from_be_bytes([
        (alpha + 0.5) as u8,
        channel(r),
        channel(g),
        channel(b),
    ]))
}

/// The image, with the rows already prepared for blending: a few of them are kept.
struct Rows<'a> {
    image: &'a Image,
    ready: VecDeque<(i32, Vec<u32>)>,
}

impl Rows<'_> {
    fn get(&mut self, y: i32) -> &[u32] {
        const KEPT: usize = 8;
        let found = self.ready.iter().position(|(row, _)| *row == y);
        let index = found.unwrap_or_else(|| {
            if self.ready.len() >= KEPT {
                self.ready.pop_front();
            }
            let row = self.image.row(y).map(multiply).collect();
            self.ready.push_back((y, row));
            self.ready.len() - 1
        });
        &self.ready[index].1
    }
}

/// Which points of the image, and how much of each one, make up a pixel in one direction.
struct Mixture(Vec<(i32, f32)>);

/// `centers` gives the point of the image where each pixel falls, and `step`, the advance from one
/// to the next.
fn mixtures(
    centers: impl Iterator<Item = f32>,
    step: f32,
    mode: i32,
    place: impl Fn(i32) -> Option<i32>,
) -> Vec<Mixture> {
    let (kernel, reach): (fn(f32) -> f32, f32) = match mode {
        FINE_BICUBIC => (cubic, 2.0),
        _ => (triangle, 1.0),
    };
    let wide = f32::abs(step).max(1.0);
    let mix = |center: f32| {
        let first = libm::ceilf(center - reach * wide) as i32;
        let last = libm::floorf(center + reach * wide) as i32;
        let weight = |at: i32| kernel((at as f32 - center) / wide);
        let total: f32 = (first..=last).map(weight).sum();
        let points = (first..=last).filter_map(|at| Some((place(at)?, weight(at) / total)));
        Mixture(points.filter(|&(_, weight)| weight != 0.0).collect())
    };
    centers.map(mix).collect()
}

/// What is needed to draw an image.
struct Drawing<'a> {
    image: &'a Image,
    attributes: &'a Attributes,
    /// From pixels to points of the image.
    back: Matrix,
    /// The place of the pixels that are covered.
    figure: [Vec<Point>; 1],
}

impl Drawing<'_> {
    /// With straight edges, the rows are blended first and then the columns: that way, the more it
    /// is shrunk, the less it costs per point.
    fn fine(&self, area: Area, mode: i32, mut done: impl FnMut(i32, i32, u32)) {
        let [a, b, c, d, dx, dy] = self.back.0;
        // When rotated a quarter turn, the rows of the image are columns of the drawing.
        let is_turned = a == 0.0;
        let (columns, rows) = (area.left..area.right, area.top..area.bottom);
        let (width, height) = (self.image.width, self.image.height);
        let across = |x: i32| self.attributes.across(x, width);
        let down = |y: i32| self.attributes.down(y, height);
        let (xs, ys) = match is_turned {
            true => {
                let centers = rows.clone().map(|y| y as f32 * c + dx);
                let others = columns.clone().map(|x| x as f32 * b + dy);
                (
                    mixtures(centers, c, mode, across),
                    mixtures(others, b, mode, down),
                )
            }
            false => {
                let centers = columns.clone().map(|x| x as f32 * a + dx);
                let others = rows.clone().map(|y| y as f32 * d + dy);
                (
                    mixtures(centers, a, mode, across),
                    mixtures(others, d, mode, down),
                )
            }
        };
        let most = ys.iter().map(|mixture| mixture.0.len()).max().unwrap_or(0);
        // The rows of the image that are already blended horizontally.
        let mut ready: VecDeque<(i32, Vec<Color>)> = VecDeque::new();
        let mut line = alloc::vec![[0.0; 4]; xs.len()];
        for (v, mixture) in ys.iter().enumerate() {
            line.fill([0.0; 4]);
            for &(row, weight) in &mixture.0 {
                if !ready.iter().any(|(other, _)| *other == row) {
                    if ready.len() > most {
                        ready.pop_front();
                    }
                    let colors: Vec<u32> = self.image.row(row).map(multiply).collect();
                    let mixed = xs.iter().map(|mixture| {
                        let mut sum = [0.0; 4];
                        for &(x, weight) in &mixture.0 {
                            add(&mut sum, colors[x as usize], weight);
                        }
                        sum
                    });
                    ready.push_back((row, mixed.collect()));
                }
                let Some((_, mixed)) = ready.iter().find(|(other, _)| *other == row) else {
                    continue;
                };
                for (total, color) in line.iter_mut().zip(mixed) {
                    for (total, channel) in total.iter_mut().zip(color) {
                        *total += channel * weight;
                    }
                }
            }
            for (u, &color) in line.iter().enumerate() {
                let (u, v) = (u as i32, v as i32);
                let (x, y) = if is_turned { (v, u) } else { (u, v) };
                done(area.left + x, area.top + y, finish(color));
            }
        }
    }

    /// The color of a point of the image, looking at those around it.
    fn point(&self, rows: &mut Rows, point: Point, mode: i32) -> u32 {
        let (width, height) = (self.image.width, self.image.height);
        let mut color = |x: i32, y: i32| {
            let place = self.attributes.across(x, width);
            let place = place.zip(self.attributes.down(y, height));
            place.map_or(multiply(self.attributes.color), |(x, y)| {
                rows.get(y)[x as usize]
            })
        };
        if mode == NEAREST {
            let near = |value: f32| libm::floorf(value + 0.5) as i32;
            return divide(color(near(point.x), near(point.y)));
        }
        let (kernel, around): (fn(f32) -> f32, i32) = match mode {
            BICUBIC | FINE_BICUBIC => (cubic, 2),
            _ => (triangle, 1),
        };
        let (left, top) = (libm::floorf(point.x) as i32, libm::floorf(point.y) as i32);
        let mut sum = [0.0; 4];
        for y in top + 1 - around..=top + around {
            for x in left + 1 - around..=left + around {
                let weight = kernel(x as f32 - point.x) * kernel(y as f32 - point.y);
                if weight != 0.0 {
                    add(&mut sum, color(x, y), weight);
                }
            }
        }
        finish(sum)
    }

    fn draw(&self, graphics: &mut Graphics) -> Result {
        let [a, b, c, d, dx, dy] = self.back.0;
        let is_whole = |value: f32| value == libm::floorf(value);
        // Point by point, all the modes do the same.
        let is_exact = [a, b, c, d] == [1.0, 0.0, 0.0, 1.0] && is_whole(dx) && is_whole(dy);
        let mode = match graphics.state.interpolation {
            _ if is_exact => NEAREST,
            mode => mode,
        };
        let is_fine = matches!(mode, FINE_BILINEAR | FINE_BICUBIC) && self.back.is_square();
        graphics.draw(Area::around(&self.figure), |surface, state, area| {
            let width = area.width();
            let mut colors = Vec::new();
            if is_fine {
                // It is done whole before painting: when rotated, the pixels come out by columns.
                colors.resize(width * (area.bottom - area.top) as usize, 0);
                self.fine(area, mode, |x, y, color| {
                    let row = (y - area.top) as usize;
                    colors[row * width + (x - area.left) as usize] = color;
                });
            }
            let mut rows = Rows {
                image: self.image,
                ready: VecDeque::new(),
            };
            let mut line = alloc::vec![0; width];
            cover(&self.figure, true, false, &area, |y, mask| {
                state.clip.clip(y, area.left, mask);
                if is_fine {
                    let start = (y - area.top) as usize * width;
                    line.copy_from_slice(&colors[start..start + width]);
                } else {
                    for (x, color) in line.iter_mut().enumerate() {
                        if mask[x] != 0 {
                            let x = (area.left + x as i32) as f32;
                            let point = self.back.apply(Point::new(x, y as f32));
                            *color = self.point(&mut rows, point, mode);
                        }
                    }
                }
                // SAFETY: the row is inside `area`.
                unsafe { surface.paint(area.left, y, mask, state.mode, |x| line[x]) };
            });
        })
    }
}

/// Draws a piece of the image in the parallelogram that starts at `corner` and has the other two
/// corners at `right` and `below`.
fn draw(
    graphics: &mut Graphics,
    image: &Image,
    [corner, right, below]: [Point; 3],
    source: Rect,
    attributes: Option<&Attributes>,
) -> Result {
    if source.width == 0.0 || source.height == 0.0 {
        return Ok(());
    }
    let to_program = Matrix([
        (right.x - corner.x) / source.width,
        (right.y - corner.y) / source.width,
        (below.x - corner.x) / source.height,
        (below.y - corner.y) / source.height,
        corner.x,
        corner.y,
    ]);
    let to_pixels = Matrix::moving(-source.x, -source.y)
        .then(&to_program)
        .then(&graphics.view());
    let Some(back) = to_pixels.inverse() else {
        return Ok(());
    };
    // The points of the image also have their center at their number or half beyond it.
    let half = graphics.half();
    let center = 0.5 - half;
    let back = Matrix::moving(center, center)
        .then(&back)
        .then(&Matrix::moving(-center, -center));
    let corners = [
        Point::new(source.x, source.y),
        Point::new(source.right(), source.y),
        Point::new(source.right(), source.bottom()),
        Point::new(source.x, source.bottom()),
    ];
    let placed = to_pixels.then(&Matrix::moving(half, half));
    let drawing = Drawing {
        image,
        attributes: attributes.unwrap_or(&Attributes::NONE),
        back,
        figure: [corners.map(|corner| placed.apply(corner)).to_vec()],
    };
    drawing.draw(graphics)
}

fn in_rect(rect: Rect) -> [Point; 3] {
    [
        Point::new(rect.x, rect.y),
        Point::new(rect.right(), rect.y),
        Point::new(rect.x, rect.bottom()),
    ]
}

/// `UnitPixel`, the only one the piece of the image can be measured in.
const PIXEL: i32 = 2;

unsafe fn part(
    graphics: *mut Graphics,
    image: *mut Image,
    target: [Point; 3],
    source: Rect,
    unit: i32,
    attributes: *const Attributes,
) -> Result {
    if unit != PIXEL {
        return Err(Failure::NotImplemented);
    }
    unsafe {
        let attributes = attributes.as_ref();
        draw(at(graphics)?, at(image)?, target, source, attributes)
    }
}

/// Whole, in the place and with the size the program says.
unsafe fn whole(graphics: *mut Graphics, image: *mut Image, target: Rect) -> Result {
    let source = unsafe { at(image) }?.bounds();
    unsafe {
        part(
            graphics,
            image,
            in_rect(target),
            source,
            PIXEL,
            core::ptr::null(),
        )
    }
}

/// What an image measures in the units of the drawing, according to its dots per inch.
unsafe fn natural(graphics: *mut Graphics, image: *mut Image) -> Result<(f32, f32)> {
    let (graphics, image) = unsafe { (at(graphics)?, at(image)?) };
    let (across, down) = image.density;
    Ok((
        image.width as f32 * graphics.density / across,
        image.height as f32 * graphics.density / down,
    ))
}

api! {
    fn GdipDrawImage(graphics: *mut Graphics, image: *mut Image, x: f32, y: f32) {
        let (width, height) = natural(graphics, image)?;
        whole(graphics, image, Rect::new(x, y, width, height))?;
    }

    fn GdipDrawImageI(graphics: *mut Graphics, image: *mut Image, x: i32, y: i32) {
        let (width, height) = natural(graphics, image)?;
        whole(graphics, image, Rect::new(x as f32, y as f32, width, height))?;
    }

    fn GdipDrawImageRect(
        graphics: *mut Graphics, image: *mut Image, x: f32, y: f32, width: f32, height: f32,
    ) {
        whole(graphics, image, Rect::new(x, y, width, height))?;
    }

    fn GdipDrawImageRectI(
        graphics: *mut Graphics, image: *mut Image, x: i32, y: i32, width: i32, height: i32,
    ) {
        whole(graphics, image, WholeRect { x, y, width, height }.into())?;
    }

    fn GdipDrawImagePoints(
        graphics: *mut Graphics, image: *mut Image, points: *const Point, count: i32,
    ) {
        let points = list(points, count)?.first_chunk().ok_or(Failure::InvalidParameter)?;
        let source = at(image)?.bounds();
        part(graphics, image, *points, source, PIXEL, core::ptr::null())?;
    }

    fn GdipDrawImagePointsI(
        graphics: *mut Graphics, image: *mut Image, points: *const WholePoint, count: i32,
    ) {
        let points: &[_; 3] = list(points, count)?
            .first_chunk()
            .ok_or(Failure::InvalidParameter)?;
        let source = at(image)?.bounds();
        part(graphics, image, points.map(Point::from), source, PIXEL, core::ptr::null())?;
    }

    fn GdipDrawImageRectRect(
        graphics: *mut Graphics, image: *mut Image,
        x: f32, y: f32, width: f32, height: f32,
        source_x: f32, source_y: f32, source_width: f32, source_height: f32,
        unit: i32, attributes: *const Attributes, _stop: u64, _data: u64,
    ) {
        let source = Rect::new(source_x, source_y, source_width, source_height);
        let target = in_rect(Rect::new(x, y, width, height));
        part(graphics, image, target, source, unit, attributes)?;
    }

    fn GdipDrawImageRectRectI(
        graphics: *mut Graphics, image: *mut Image,
        x: i32, y: i32, width: i32, height: i32,
        source_x: i32, source_y: i32, source_width: i32, source_height: i32,
        unit: i32, attributes: *const Attributes, _stop: u64, _data: u64,
    ) {
        let source = WholeRect {
            x: source_x,
            y: source_y,
            width: source_width,
            height: source_height,
        };
        let target = in_rect(WholeRect { x, y, width, height }.into());
        part(graphics, image, target, source.into(), unit, attributes)?;
    }

    fn GdipCreateImageAttributes(target: *mut *mut Attributes) {
        give(target, Attributes::NONE)?;
    }

    fn GdipCloneImageAttributes(attributes: *mut Attributes, target: *mut *mut Attributes) {
        give(target, at(attributes)?.clone())?;
    }

    fn GdipDisposeImageAttributes(attributes: *mut Attributes) {
        discard(attributes)?;
    }

    fn GdipResetImageAttributes(attributes: *mut Attributes, _kind: i32) {
        *at(attributes)? = Attributes::NONE;
    }

    fn GdipSetImageAttributesWrapMode(
        attributes: *mut Attributes, wrap: i32, color: u32, _clamp: i32,
    ) {
        if !(0..=CLAMP).contains(&wrap) {
            return Err(Failure::InvalidParameter);
        }
        *at(attributes)? = Attributes { wrap, color };
    }
}
