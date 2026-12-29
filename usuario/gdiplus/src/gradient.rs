//! Gradients: along a line, or from a point to the edge of a figure.

use crate::brush::Brush;
use crate::graphics::Lens;
use crate::matrix::Matrix;
use crate::path::Path;
use crate::records::{Reader, floats, matrix, number, read_path, write_path};
use crate::surface::{divide, multiply};
use crate::{Failure, Point, Rect, Result, WholePoint, WholeRect, api, at, give, list, put};
use alloc::vec::Vec;

/// How it goes from one color to the other.
#[derive(Clone)]
struct Blend {
    /// What share of the second color there is at each place.
    shares: Vec<(f32, f32)>,
    /// If there are any, they replace the other two.
    colors: Vec<(u32, f32)>,
}

/// A color multiplied by its opacity: alpha, red, green and blue, from 0 to 1.
type Color = [f32; 4];

fn split(color: u32) -> Color {
    multiply(color)
        .to_be_bytes()
        .map(|part| part as f32 / 255.0)
}

fn join(color: Color) -> u32 {
    divide(u32::from_be_bytes(
        color.map(|part| (part * 255.0 + 0.5) as u8),
    ))
}

fn mix(one: Color, other: Color, share: f32) -> Color {
    core::array::from_fn(|part| one[part] + (other[part] - one[part]) * share)
}

const GAMMA: f32 = 2.2;

/// The same, with the light that the colors give and not with their numbers.
fn mix_light(one: Color, other: Color, share: f32) -> Color {
    let light = |color: Color| color.map(|part| libm::powf(part, GAMMA));
    let [_, red, green, blue] =
        mix(light(one), light(other), share).map(|part| libm::powf(part, 1.0 / GAMMA));
    [one[0] + (other[0] - one[0]) * share, red, green, blue]
}

/// Where a place is among some: between which two, and how close to the second.
fn between(count: usize, place: impl Fn(usize) -> f32, at: f32) -> (usize, usize, f32) {
    let (mut low, mut high) = (0, count.saturating_sub(1));
    while high > low + 1 {
        let middle = (low + high) / 2;
        match place(middle) <= at {
            true => low = middle,
            false => high = middle,
        }
    }
    let wide = place(high) - place(low);
    let share = match wide > 0.0 {
        true => ((at - place(low)) / wide).clamp(0.0, 1.0),
        false => 0.0,
    };
    (low, high, share)
}

impl Blend {
    fn new(shares: Vec<(f32, f32)>) -> Self {
        Self {
            shares,
            colors: Vec::new(),
        }
    }

    fn usual() -> Self {
        Self::new(alloc::vec![(1.0, 0.0)])
    }

    /// Up to a place it rises to a share, and from there it goes down, in a straight line.
    fn triangle(focus: f32, scale: f32) -> Self {
        let mut all = Vec::new();
        if focus > 0.0 {
            all.push((0.0, 0.0));
        }
        all.push((scale, focus));
        if focus < 1.0 {
            all.push((0.0, 1.0));
        }
        Self::new(all)
    }

    /// The same, with the shape of the sum of a normal curve.
    fn bell(focus: f32, scale: f32) -> Self {
        const STEPS: usize = 255;
        /// From the middle to the ends there are two deviations.
        const DEVIATIONS: f32 = 2.0;
        let sum =
            |t: f32| libm::erff((t * 2.0 - 1.0) * DEVIATIONS * core::f32::consts::FRAC_1_SQRT_2);
        let height = |step: usize| {
            let t = step as f32 / STEPS as f32;
            (sum(t) - sum(0.0)) / (sum(1.0) - sum(0.0)) * scale
        };
        let mut all = Vec::new();
        if focus > 0.0 {
            let place = |step: usize| step as f32 / STEPS as f32 * focus;
            all.extend((0..=STEPS).map(|step| (height(step), place(step))));
        } else {
            all.push((scale, 0.0));
        }
        if focus < 1.0 {
            let place = |step: usize| focus + step as f32 / STEPS as f32 * (1.0 - focus);
            all.extend((1..=STEPS).map(|step| (height(STEPS - step), place(step))));
        }
        Self::new(all)
    }

    fn at(&self, place: f32, ends: [Color; 2], is_light: bool) -> Color {
        let mix = if is_light { mix_light } else { mix };
        if !self.colors.is_empty() {
            let all = &self.colors;
            let (low, high, share) = between(all.len(), |at| all[at].1, place);
            return mix(split(all[low].0), split(all[high].0), share);
        }
        let all = &self.shares;
        if all.len() < 2 {
            return mix(ends[0], ends[1], place);
        }
        let (low, high, share) = between(all.len(), |at| all[at].1, place);
        let share = all[low].0 + (all[high].0 - all[low].0) * share;
        mix(ends[0], ends[1], share)
    }

    /// The colors along the way, already calculated.
    fn ramp(&self, ends: [Color; 2], is_light: bool) -> Vec<u32> {
        (0..=RAMP)
            .map(|step| join(self.at(step as f32 / RAMP as f32, ends, is_light)))
            .collect()
    }
}

/// `BrushData`: what there is of each gradient when it is written.
const HAS_PATH: u32 = 1;
const HAS_MATRIX: u32 = 2;
const HAS_COLORS: u32 = 4;
const HAS_SHARES: u32 = 8;
const HAS_FOCUS: u32 = 0x40;
const HAS_GAMMA: u32 = 0x80;

impl Blend {
    fn flags(&self) -> u32 {
        match (self.colors.len(), self.shares.len()) {
            (0, 0 | 1) => 0,
            (0, _) => HAS_SHARES,
            _ => HAS_COLORS,
        }
    }

    fn write(&self, target: &mut Vec<u8>) {
        if self.flags() == 0 {
            return;
        }
        let places: Vec<f32> = match self.colors.is_empty() {
            true => self.shares.iter().map(|&(_, place)| place).collect(),
            false => self.colors.iter().map(|&(_, place)| place).collect(),
        };
        number(target, places.len() as u32);
        floats(target, &places);
        match self.colors.is_empty() {
            true => self
                .shares
                .iter()
                .for_each(|&(share, _)| floats(target, &[share])),
            false => self
                .colors
                .iter()
                .for_each(|&(color, _)| number(target, color)),
        }
    }

    fn read(reader: &mut Reader, flags: u32) -> Result<Self> {
        if flags & (HAS_COLORS | HAS_SHARES) == 0 {
            return Ok(Self::usual());
        }
        let count = reader.count()?;
        if count == 0 {
            return Err(Failure::InvalidParameter);
        }
        let places = (0..count).map(|_| reader.float());
        let places = places.collect::<Result<Vec<f32>>>()?;
        if flags & HAS_COLORS == 0 {
            let shares = places.into_iter().map(|place| Ok((reader.float()?, place)));
            return Ok(Self::new(shares.collect::<Result<_>>()?));
        }
        let colors = places
            .into_iter()
            .map(|place| Ok((reader.number()?, place)));
        Ok(Self {
            colors: colors.collect::<Result<_>>()?,
            ..Self::usual()
        })
    }
}

/// What a gradient has written before anything else.
fn flags_of(blend: &Blend, has_gamma: bool) -> u32 {
    HAS_MATRIX | blend.flags() | if has_gamma { HAS_GAMMA } else { 0 }
}

fn matrix_of(reader: &mut Reader, flags: u32) -> Result<Matrix> {
    match flags & HAS_MATRIX {
        0 => Ok(Matrix::SAME),
        _ => matrix(reader),
    }
}

const RAMP: usize = 1024;

/// `WrapMode`: 0 repeats it, 1 and 3 turn every other one from left to right, 2 and 3 from top to
/// bottom, and with 4 there is only one.
pub const CLAMP: i32 = 4;

/// Where a distance falls in the piece that repeats, from 0 to 1.
fn wrapped(at: f32, is_turned: bool) -> f32 {
    let turn = libm::floorf(at);
    match is_turned && turn % 2.0 != 0.0 {
        true => 1.0 - (at - turn),
        false => at - turn,
    }
}

// --- Along a line ---

#[derive(Clone)]
pub struct Line {
    rect: Rect,
    colors: [u32; 2],
    pub wrap: i32,
    pub matrix: Matrix,
    blend: Blend,
    has_gamma: bool,
}

pub struct LinePaint {
    /// From pixels to how much of the line there is.
    way: [f32; 3],
    is_turned: bool,
    ramp: Vec<u32>,
}

impl Line {
    pub fn write(&self, target: &mut Vec<u8>) {
        let Rect {
            x,
            y,
            width,
            height,
        } = self.rect;
        number(target, flags_of(&self.blend, self.has_gamma));
        number(target, self.wrap as u32);
        floats(target, &[x, y, width, height]);
        // They are twice.
        [self.colors, self.colors]
            .concat()
            .into_iter()
            .for_each(|color| number(target, color));
        floats(target, &self.matrix.0);
        self.blend.write(target);
    }

    pub fn read(reader: &mut Reader) -> Result<Self> {
        let flags = reader.number()?;
        let wrap = reader.whole()?;
        let rect = reader.rect()?;
        let colors = [reader.number()?, reader.number()?];
        reader.bytes(8)?;
        let line = Self::new(rect, colors, wrap, 0.0, false)?;
        Ok(Self {
            matrix: matrix_of(reader, flags)?,
            blend: Blend::read(reader, flags)?,
            has_gamma: flags & HAS_GAMMA != 0,
            ..line
        })
    }

    fn new(rect: Rect, colors: [u32; 2], wrap: i32, angle: f32, is_scaled: bool) -> Result<Self> {
        if rect.width == 0.0 || rect.height == 0.0 {
            return Err(Failure::OutOfMemory);
        }
        if !(0..CLAMP).contains(&wrap) {
            return Err(Failure::InvalidParameter);
        }
        let mut line = Self {
            rect,
            colors,
            wrap,
            matrix: Matrix::SAME,
            blend: Blend::usual(),
            has_gamma: false,
        };
        if angle != 0.0 {
            line.turn(angle, is_scaled);
        }
        Ok(line)
    }

    /// Turns it around its middle, so that its ends still reach the corners of the rectangle.
    fn turn(&mut self, angle: f32, is_scaled: bool) {
        let Rect {
            x,
            y,
            width,
            height,
        } = self.rect;
        let [cos, sin, ..] = Matrix::turning(angle).0;
        let (across, down) = match is_scaled {
            true => {
                let long = cos.abs() + sin.abs();
                (
                    Point::new(cos * long * width, sin * long * height),
                    Point::new(-sin * long * width, cos * long * height),
                )
            }
            false => {
                let long = width * cos.abs() + height * sin.abs();
                let wide = width * sin.abs() + height * cos.abs();
                (
                    Point::new(cos * long, sin * long),
                    Point::new(-sin * wide, cos * wide),
                )
            }
        };
        let middle = Point::new(x + width / 2.0, y + height / 2.0);
        let turned = Matrix([
            across.x / width,
            across.y / width,
            down.x / height,
            down.y / height,
            middle.x,
            middle.y,
        ]);
        self.matrix = Matrix::moving(-middle.x, -middle.y).then(&turned);
    }

    fn between(from: Point, to: Point, colors: [u32; 2], wrap: i32) -> Result<Self> {
        let mut rect = Rect::around([from, to].into_iter());
        if from == to {
            return Err(Failure::OutOfMemory);
        }
        if rect.height == 0.0 {
            rect.height = rect.width;
            rect.y -= rect.height / 2.0;
        } else if rect.width == 0.0 {
            rect.width = rect.height;
            rect.x -= rect.width / 2.0;
        }
        let angle = libm::atan2f(to.y - from.y, to.x - from.x).to_degrees();
        Self::new(rect, colors, wrap, angle, false)
    }

    pub fn ready(&self, lens: &Lens) -> Option<LinePaint> {
        let [a, _, c, _, x, _] = lens.back(&self.matrix)?.0;
        let ends = self.colors.map(split);
        let Rect { x: left, width, .. } = self.rect;
        Some(LinePaint {
            way: [a / width, c / width, (x - left) / width],
            is_turned: matches!(self.wrap, 1 | 3),
            ramp: self.blend.ramp(ends, self.has_gamma),
        })
    }
}

impl LinePaint {
    pub fn color(&self, x: i32, y: i32) -> u32 {
        let [across, down, start] = self.way;
        let place = x as f32 * across + y as f32 * down + start;
        /// So that what is right at the start does not fall at the end.
        const LITTLE: f32 = 1e-5;
        let place = wrapped(place + LITTLE, self.is_turned);
        self.ramp[(place * RAMP as f32 + 0.5) as usize]
    }
}

// --- From a point to the edge ---

#[derive(Clone)]
pub struct Center {
    path: Path,
    point: Point,
    color: u32,
    around: Vec<u32>,
    pub wrap: i32,
    pub matrix: Matrix,
    blend: Blend,
    focus: Point,
    has_gamma: bool,
}

/// One of the sides of the figure, with the center as the origin.
struct Side {
    from: Point,
    to: Point,
    colors: [Color; 2],
    /// Twice the area of the triangle it forms with the center.
    area: f32,
}

pub struct CenterPaint {
    back: Matrix,
    rect: Rect,
    wrap: i32,
    center: Point,
    color: Color,
    focus: Point,
    sides: Vec<Side>,
    /// Each point belongs to a single side, so it is enough to find it.
    is_simple: bool,
    last: core::cell::Cell<usize>,
    blend: Blend,
    /// If the colors only depend on how far it is from the center.
    ramp: Option<Vec<u32>>,
    is_light: bool,
}

impl Center {
    fn new(path: Path, wrap: i32) -> Result<Self> {
        let points = path.points();
        if points.len() < 2 {
            return Err(Failure::OutOfMemory);
        }
        let count = points.len() as f32;
        let sum = points.iter().fold(Point::default(), |sum, point| {
            Point::new(sum.x + point.x, sum.y + point.y)
        });
        Ok(Self {
            point: Point::new(sum.x / count, sum.y / count),
            color: 0xFF00_0000,
            around: alloc::vec![u32::MAX],
            wrap,
            matrix: Matrix::SAME,
            blend: Blend::usual(),
            focus: Point::default(),
            has_gamma: false,
            path,
        })
    }

    pub fn write(&self, target: &mut Vec<u8>) {
        let has_focus = self.focus != Point::default();
        let focus = if has_focus { HAS_FOCUS } else { 0 };
        number(
            target,
            flags_of(&self.blend, self.has_gamma) | HAS_PATH | focus,
        );
        number(target, self.wrap as u32);
        number(target, self.color);
        floats(target, &[self.point.x, self.point.y]);
        number(target, self.around.len() as u32);
        self.around.iter().for_each(|&color| number(target, color));
        let mut path = Vec::new();
        write_path(&self.path, &mut path);
        number(target, path.len() as u32);
        target.extend(path);
        floats(target, &self.matrix.0);
        self.blend.write(target);
        if has_focus {
            number(target, 2);
            floats(target, &[self.focus.x, self.focus.y]);
        }
    }

    pub fn read(reader: &mut Reader) -> Result<Self> {
        let flags = reader.number()?;
        let wrap = reader.whole()?;
        let color = reader.number()?;
        let point = reader.point()?;
        let count = reader.count()?;
        let around = (0..count).map(|_| reader.number());
        let around = around.collect::<Result<Vec<u32>>>()?;
        let size = reader.count()?;
        let path = match flags & HAS_PATH {
            0 => {
                let mut path = Path::new(0);
                path.polygon(&reader.points(size, 0)?);
                path
            }
            _ => read_path(&mut reader.piece(size)?)?,
        };
        if !(0..=CLAMP).contains(&wrap) || around.is_empty() {
            return Err(Failure::InvalidParameter);
        }
        let mut center = Self::new(path, wrap)?;
        center.matrix = matrix_of(reader, flags)?;
        center.blend = Blend::read(reader, flags)?;
        if flags & HAS_FOCUS != 0 {
            reader.number()?;
            center.focus = reader.point()?;
        }
        Ok(Self {
            color,
            point,
            around,
            has_gamma: flags & HAS_GAMMA != 0,
            ..center
        })
    }

    fn rect(&self) -> Rect {
        self.path.bounds(&Matrix::SAME)
    }

    /// The color of a point of the figure. The last one is repeated.
    fn around(&self, at: usize) -> u32 {
        let last = self.around.len() - 1;
        self.around[at.min(last)]
    }

    pub fn ready(&self, lens: &Lens) -> Option<CenterPaint> {
        let back = lens.back(&self.matrix)?;
        let mut sides = Vec::new();
        // Windows joins the figures: from the end of each one it goes to the start of the next.
        let points: Vec<_> = self.path.marked().into_iter().flatten().collect();
        let count = points.len();
        for at in 0..count {
            let [(from, one), (to, other)] = [points[at], points[(at + 1) % count]];
            // The place of a point says between which two colors it is.
            let color = |place: f32| {
                let low = place as usize;
                let colors = [low, low + 1].map(|at| split(self.around(at)));
                mix(colors[0], colors[1], place - low as f32)
            };
            let near = |point: Point| Point::new(point.x - self.point.x, point.y - self.point.y);
            let (from, to) = (near(from), near(to));
            sides.push(Side {
                from,
                to,
                colors: [color(one), color(other)],
                area: from.x * to.y - from.y * to.x,
            });
        }
        let is_convex =
            sides.iter().all(|side| side.area >= 0.0) || sides.iter().all(|side| side.area <= 0.0);
        // If it goes around the center more than once, some sides cover others.
        let turn = |side: &Side| {
            let along = side.from.x * side.to.x + side.from.y * side.to.y;
            libm::atan2f(side.area, along)
        };
        const ONCE: f32 = 6.5;
        let is_simple = is_convex && sides.iter().map(turn).sum::<f32>().abs() < ONCE;
        let color = split(self.color);
        let is_plain = !self.blend.colors.is_empty() || self.around.len() == 1;
        Some(CenterPaint {
            back,
            rect: self.rect(),
            wrap: self.wrap,
            center: self.point,
            color,
            focus: self.focus,
            sides,
            is_simple,
            last: core::cell::Cell::new(0),
            ramp: is_plain.then(|| {
                let around = split(self.around(0));
                self.blend.ramp([around, color], self.has_gamma)
            }),
            blend: self.blend.clone(),
            is_light: self.has_gamma,
        })
    }
}

impl CenterPaint {
    /// How close to the center a point is, and where along a side, if it belongs to it.
    fn on_side(&self, side: &Side, point: Point) -> Option<(f32, f32)> {
        let (dx, dy) = (side.to.x - side.from.x, side.to.y - side.from.y);
        let (ex, ey) = (1.0 - self.focus.x, 1.0 - self.focus.y);
        let one = point.x * dy;
        let other = point.y * dx;
        let whole = side.from.x * dy - side.from.y * dx;
        if whole == 0.0 {
            return None;
        }
        let c = one - other - whole;
        let near = if ex == 1.0 && ey == 1.0 {
            -c / whole
        } else {
            // The side gets closer to the center until it goes through the point:
            // `a·t² + b·t + c = 0`.
            let a = -whole * ex * ey;
            let b = whole * (ex + ey) - one * ey + other * ex;
            if a.abs() < 1e-6 * whole.abs() {
                -c / b
            } else {
                let inside = b * b - 4.0 * a * c;
                if inside < 0.0 {
                    return None;
                }
                let root = libm::sqrtf(inside);
                let roots = [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)];
                roots[0].min(roots[1])
            }
        };
        if !(0.0..=1.0).contains(&near) {
            return None;
        }
        let size = |edge: f32| (1.0 - edge * near).max(1e-9);
        let along = match dx.abs() > dy.abs() {
            true => (point.x / size(ex) - side.from.x) / dx,
            false => (point.y / size(ey) - side.from.y) / dy,
        };
        /// What is right between two sides belongs to both.
        const LITTLE: f32 = 1e-3;
        let is_on = (-LITTLE..=1.0 + LITTLE).contains(&along);
        is_on.then_some((near, along.clamp(0.0, 1.0)))
    }

    pub fn color(&self, x: i32, y: i32) -> u32 {
        /// What is right on the edge is only inside at the top and on the left.
        const LITTLE: f32 = 1.0 / 1024.0;
        const LESS: f32 = LITTLE / 32.0;
        let mut point = self
            .back
            .apply(Point::new(x as f32 + LITTLE, y as f32 + LESS));
        let Rect {
            x: left,
            y: top,
            width,
            height,
        } = self.rect;
        if self.wrap != CLAMP {
            // The turned ones have their pixels in reverse, not their edges.
            let [a, b, c, d, ..] = self.back.0;
            let place = |at: f32, size: f32, step: f32, is_turned: bool| {
                let turn = libm::floorf(at / size);
                let rest = at - turn * size;
                match is_turned && turn % 2.0 != 0.0 {
                    true => size - step - rest + 2.0 * LITTLE * step,
                    false => rest,
                }
            };
            let steps = (libm::hypotf(a, c), libm::hypotf(b, d));
            let across = place(point.x - left, width, steps.0, matches!(self.wrap, 1 | 3));
            let down = place(point.y - top, height, steps.1, matches!(self.wrap, 2 | 3));
            point = Point::new(left + across, top + down);
        }
        let point = Point::new(point.x - self.center.x, point.y - self.center.y);
        let count = self.sides.len();
        // The last one painted covers those before it.
        let start = if self.is_simple {
            self.last.get()
        } else {
            count - 1
        };
        for step in 0..count {
            let at = (start + count - step) % count;
            let side = &self.sides[at];
            if let Some((near, along)) = self.on_side(side, point) {
                self.last.set(at);
                if let Some(ramp) = &self.ramp {
                    return ramp[(near * RAMP as f32 + 0.5) as usize];
                }
                let around = mix(side.colors[0], side.colors[1], along);
                return join(self.blend.at(near, [around, self.color], self.is_light));
            }
        }
        let is_focused = self.focus != Point::default();
        if is_focused && self.sides.iter().any(|side| side.holds(point)) {
            return join(self.blend.at(1.0, [self.color; 2], self.is_light));
        }
        0
    }
}

impl Side {
    /// Is it inside the triangle it forms with the center?
    fn holds(&self, point: Point) -> bool {
        let one = (point.x * self.to.y - point.y * self.to.x) / self.area;
        let other = (self.from.x * point.y - self.from.y * point.x) / self.area;
        one >= 0.0 && other >= 0.0 && one + other <= 1.0
    }
}

// --- What programs ask for ---

fn line_of(brush: &mut Brush) -> Result<&mut Line> {
    match brush {
        Brush::Line(line) => Ok(line),
        _ => Err(Failure::InvalidParameter),
    }
}

fn center_of(brush: &mut Brush) -> Result<&mut Center> {
    match brush {
        Brush::Center(center) => Ok(center),
        _ => Err(Failure::InvalidParameter),
    }
}

fn is_share(value: f32) -> Result {
    match (0.0..=1.0).contains(&value) {
        true => Ok(()),
        false => Err(Failure::InvalidParameter),
    }
}

/// Pairs of values and places, which must go from 0 to 1.
unsafe fn pairs<T: Copy>(
    values: *const T,
    places: *const f32,
    count: i32,
) -> Result<Vec<(T, f32)>> {
    let (values, places) = unsafe { (list(values, count)?, list(places, count)?) };
    let is_right = match places {
        [] => false,
        [_] => true,
        [first, .., last] => *first == 0.0 && *last == 1.0,
    };
    match is_right {
        true => Ok(values.iter().copied().zip(places.iter().copied()).collect()),
        false => Err(Failure::InvalidParameter),
    }
}

unsafe fn give_pairs<T: Copy>(
    all: &[(T, f32)],
    values: *mut T,
    places: *mut f32,
    count: i32,
) -> Result {
    if values.is_null() || places.is_null() || count <= 0 {
        return Err(Failure::InvalidParameter);
    }
    if (count as usize) < all.len() {
        return Err(Failure::InsufficientBuffer);
    }
    for (at, &(value, place)) in all.iter().enumerate() {
        unsafe {
            values.add(at).write(value);
            places.add(at).write(place);
        }
    }
    Ok(())
}

/// What both kinds of gradient have, with the names of each one.
macro_rules! common {
    ($($of:ident: $set_blend:ident $blend:ident $blend_count:ident $set_preset:ident $preset:ident
        $preset_count:ident $sigma:ident $linear:ident $set_gamma:ident $gamma:ident
        $set_wrap:ident $wrap:ident $last_wrap:literal $rect:ident $whole_rect:ident;)*) => {
    api! { $(
        fn $set_blend(brush: *mut Brush, shares: *const f32, places: *const f32, count: i32) {
            $of(at(brush)?)?.blend = Blend::new(pairs(shares, places, count)?);
        }

        fn $blend(brush: *mut Brush, shares: *mut f32, places: *mut f32, count: i32) {
            give_pairs(&$of(at(brush)?)?.blend.shares, shares, places, count)?;
        }

        fn $blend_count(brush: *mut Brush, target: *mut i32) {
            put(target, $of(at(brush)?)?.blend.shares.len() as i32)?;
        }

        fn $set_preset(brush: *mut Brush, colors: *const u32, places: *const f32, count: i32) {
            if count < 2 {
                return Err(Failure::InvalidParameter);
            }
            $of(at(brush)?)?.blend.colors = pairs(colors, places, count)?;
        }

        fn $preset(brush: *mut Brush, colors: *mut u32, places: *mut f32, count: i32) {
            give_pairs(&$of(at(brush)?)?.blend.colors, colors, places, count)?;
        }

        fn $preset_count(brush: *mut Brush, target: *mut i32) {
            put(target, $of(at(brush)?)?.blend.colors.len() as i32)?;
        }

        fn $sigma(brush: *mut Brush, focus: f32, scale: f32) {
            is_share(focus)?;
            is_share(scale)?;
            $of(at(brush)?)?.blend = Blend::bell(focus, scale);
        }

        fn $linear(brush: *mut Brush, focus: f32, scale: f32) {
            is_share(focus)?;
            is_share(scale)?;
            $of(at(brush)?)?.blend = Blend::triangle(focus, scale);
        }

        fn $set_gamma(brush: *mut Brush, has_gamma: i32) {
            $of(at(brush)?)?.has_gamma = has_gamma != 0;
        }

        fn $gamma(brush: *mut Brush, target: *mut i32) {
            put(target, $of(at(brush)?)?.has_gamma as i32)?;
        }

        fn $set_wrap(brush: *mut Brush, wrap: i32) {
            if !(0..=$last_wrap).contains(&wrap) {
                return Err(Failure::InvalidParameter);
            }
            $of(at(brush)?)?.wrap = wrap;
        }

        fn $wrap(brush: *mut Brush, target: *mut i32) {
            put(target, $of(at(brush)?)?.wrap)?;
        }

        fn $rect(brush: *mut Brush, target: *mut Rect) {
            put(target, $of(at(brush)?)?.rect())?;
        }

        fn $whole_rect(brush: *mut Brush, target: *mut WholeRect) {
            put(target, $of(at(brush)?)?.rect().rounded())?;
        }
    )* } };
}

impl Line {
    fn rect(&self) -> Rect {
        self.rect
    }
}

common! {
    line_of: GdipSetLineBlend GdipGetLineBlend GdipGetLineBlendCount GdipSetLinePresetBlend
        GdipGetLinePresetBlend GdipGetLinePresetBlendCount GdipSetLineSigmaBlend
        GdipSetLineLinearBlend GdipSetLineGammaCorrection GdipGetLineGammaCorrection
        GdipSetLineWrapMode GdipGetLineWrapMode 3 GdipGetLineRect GdipGetLineRectI;
    center_of: GdipSetPathGradientBlend GdipGetPathGradientBlend GdipGetPathGradientBlendCount
        GdipSetPathGradientPresetBlend GdipGetPathGradientPresetBlend
        GdipGetPathGradientPresetBlendCount GdipSetPathGradientSigmaBlend
        GdipSetPathGradientLinearBlend GdipSetPathGradientGammaCorrection
        GdipGetPathGradientGammaCorrection GdipSetPathGradientWrapMode
        GdipGetPathGradientWrapMode 4 GdipGetPathGradientRect GdipGetPathGradientRectI;
}

/// The angles of the four `LinearGradientMode`.
fn angle_of(mode: i32) -> Result<f32> {
    match mode {
        0..=3 => Ok([0.0, 90.0, 45.0, 135.0][mode as usize]),
        _ => Err(Failure::OutOfMemory),
    }
}

unsafe fn give_line(
    rect: *const Rect,
    colors: [u32; 2],
    wrap: i32,
    (angle, is_scaled): (f32, bool),
    target: *mut *mut Brush,
) -> Result {
    unsafe {
        let rect = *rect.as_ref().ok_or(Failure::InvalidParameter)?;
        give(
            target,
            Brush::Line(Line::new(rect, colors, wrap, angle, is_scaled)?),
        )
    }
}

unsafe fn give_center(path: Path, wrap: i32, target: *mut *mut Brush) -> Result {
    if !(0..=CLAMP).contains(&wrap) {
        return Err(Failure::InvalidParameter);
    }
    unsafe { give(target, Brush::Center(Center::new(path, wrap)?)) }
}

unsafe fn polygon(points: &[Point]) -> Result<Path> {
    if points.len() < 2 {
        return Err(Failure::OutOfMemory);
    }
    let mut path = Path::new(0);
    path.polygon(points);
    Ok(path)
}

/// The rectangle with whole numbers, as one with decimals.
unsafe fn widened(rect: *const WholeRect) -> Result<Rect> {
    let rect = unsafe { rect.as_ref() }.ok_or(Failure::InvalidParameter)?;
    Ok((*rect).into())
}

api! {
    fn GdipCreateLineBrush(
        from: *const Point, to: *const Point, one: u32, other: u32, wrap: i32,
        target: *mut *mut Brush,
    ) {
        let (Some(&from), Some(&to)) = (from.as_ref(), to.as_ref()) else {
            return Err(Failure::InvalidParameter);
        };
        give(target, Brush::Line(Line::between(from, to, [one, other], wrap)?))?;
    }

    fn GdipCreateLineBrushI(
        from: *const WholePoint, to: *const WholePoint, one: u32, other: u32, wrap: i32,
        target: *mut *mut Brush,
    ) {
        let (Some(&from), Some(&to)) = (from.as_ref(), to.as_ref()) else {
            return Err(Failure::InvalidParameter);
        };
        let line = Line::between(from.into(), to.into(), [one, other], wrap)?;
        give(target, Brush::Line(line))?;
    }

    fn GdipCreateLineBrushFromRect(
        rect: *const Rect, one: u32, other: u32, mode: i32, wrap: i32, target: *mut *mut Brush,
    ) {
        give_line(rect, [one, other], wrap, (angle_of(mode)?, true), target)?;
    }

    fn GdipCreateLineBrushFromRectI(
        rect: *const WholeRect, one: u32, other: u32, mode: i32, wrap: i32,
        target: *mut *mut Brush,
    ) {
        give_line(&widened(rect)?, [one, other], wrap, (angle_of(mode)?, true), target)?;
    }

    fn GdipCreateLineBrushFromRectWithAngle(
        rect: *const Rect, one: u32, other: u32, angle: f32, is_scaled: i32, wrap: i32,
        target: *mut *mut Brush,
    ) {
        give_line(rect, [one, other], wrap, (angle, is_scaled != 0), target)?;
    }

    fn GdipCreateLineBrushFromRectWithAngleI(
        rect: *const WholeRect, one: u32, other: u32, angle: f32, is_scaled: i32, wrap: i32,
        target: *mut *mut Brush,
    ) {
        give_line(&widened(rect)?, [one, other], wrap, (angle, is_scaled != 0), target)?;
    }

    fn GdipSetLineColors(brush: *mut Brush, one: u32, other: u32) {
        line_of(at(brush)?)?.colors = [one, other];
    }

    fn GdipGetLineColors(brush: *mut Brush, target: *mut [u32; 2]) {
        put(target, line_of(at(brush)?)?.colors)?;
    }

    fn GdipCreatePathGradient(
        points: *const Point, count: i32, wrap: i32, target: *mut *mut Brush,
    ) {
        give_center(polygon(list(points, count)?)?, wrap, target)?;
    }

    fn GdipCreatePathGradientI(
        points: *const WholePoint, count: i32, wrap: i32, target: *mut *mut Brush,
    ) {
        let points = list(points, count)?.iter().map(|&point| point.into());
        give_center(polygon(&points.collect::<Vec<_>>())?, wrap, target)?;
    }

    fn GdipCreatePathGradientFromPath(path: *const Path, target: *mut *mut Brush) {
        let path = path.as_ref().ok_or(Failure::InvalidParameter)?.clone();
        give_center(path, CLAMP, target)?;
    }

    fn GdipSetPathGradientCenterColor(brush: *mut Brush, color: u32) {
        center_of(at(brush)?)?.color = color;
    }

    fn GdipGetPathGradientCenterColor(brush: *mut Brush, target: *mut u32) {
        put(target, center_of(at(brush)?)?.color)?;
    }

    fn GdipSetPathGradientCenterPoint(brush: *mut Brush, point: *const Point) {
        let point = *point.as_ref().ok_or(Failure::InvalidParameter)?;
        center_of(at(brush)?)?.point = point;
    }

    fn GdipSetPathGradientCenterPointI(brush: *mut Brush, point: *const WholePoint) {
        let point = *point.as_ref().ok_or(Failure::InvalidParameter)?;
        center_of(at(brush)?)?.point = point.into();
    }

    fn GdipGetPathGradientCenterPoint(brush: *mut Brush, target: *mut Point) {
        put(target, center_of(at(brush)?)?.point)?;
    }

    fn GdipGetPathGradientCenterPointI(brush: *mut Brush, target: *mut WholePoint) {
        put(target, center_of(at(brush)?)?.point.rounded())?;
    }

    /// There cannot be more colors than points. How many are different is given back.
    fn GdipSetPathGradientSurroundColorsWithCount(
        brush: *mut Brush, colors: *const u32, count: *mut i32,
    ) {
        let count = at(count)?;
        let center = center_of(at(brush)?)?;
        let colors = list(colors, *count)?;
        if colors.is_empty() || colors.len() > center.path.points().len() {
            return Err(Failure::InvalidParameter);
        }
        let same = colors.iter().all(|color| *color == colors[0]);
        center.around = if same { alloc::vec![colors[0]] } else { colors.to_vec() };
    }

    fn GdipGetPathGradientSurroundColorsWithCount(
        brush: *mut Brush, target: *mut u32, count: *mut i32,
    ) {
        let count = at(count)?;
        let center = center_of(at(brush)?)?;
        let whole = center.path.points().len();
        if target.is_null() || (*count as usize) < whole {
            return Err(Failure::InvalidParameter);
        }
        for index in 0..whole {
            target.add(index).write(center.around(index));
        }
        *count = center.around.len() as i32;
    }

    fn GdipGetPathGradientPointCount(brush: *mut Brush, target: *mut i32) {
        put(target, center_of(at(brush)?)?.path.points().len() as i32)?;
    }

    fn GdipGetPathGradientSurroundColorCount(brush: *mut Brush, target: *mut i32) {
        put(target, center_of(at(brush)?)?.path.points().len() as i32)?;
    }

    fn GdipSetPathGradientFocusScales(brush: *mut Brush, x: f32, y: f32) {
        is_share(x)?;
        is_share(y)?;
        center_of(at(brush)?)?.focus = Point::new(x, y);
    }

    fn GdipGetPathGradientFocusScales(brush: *mut Brush, x: *mut f32, y: *mut f32) {
        let focus = center_of(at(brush)?)?.focus;
        put(x, focus.x)?;
        put(y, focus.y)?;
    }
}

/// Nor does the one of Windows do it.
#[unsafe(no_mangle)]
pub extern "system" fn GdipGetPathGradientPath(_brush: *mut Brush, _path: *mut Path) -> i32 {
    Failure::NotImplemented as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GdipSetPathGradientPath(_brush: *mut Brush, _path: *const Path) -> i32 {
    Failure::NotImplemented as i32
}
