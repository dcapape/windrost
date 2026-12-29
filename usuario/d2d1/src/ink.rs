//! Ink (`ID2D1Ink`): a line whose width changes along the way, and the nib it is drawn with
//! (`ID2D1InkStyle`).

use crate::object::{Object, Table, query};
use crate::owned::Owned;
use crate::shape::{Figure, Segment, Shape, apply};
use crate::target::own_factory;
use crate::types::{INK, INK_STYLE, Matrix, Point, RESOURCE, Rect, SAME, matrix_at};
use crate::{E_INVALIDARG, S_OK, geometry, give, sink};
use alloc::vec::Vec;
use comun::user::Lock;

/// `D2D1_INK_POINT`: where it is and how much the nib is enlarged.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Dot {
    x: f32,
    y: f32,
    radius: f32,
}

/// `D2D1_INK_BEZIER_SEGMENT`.
type Bend = [Dot; 3];

#[derive(Default)]
struct Line {
    start: Dot,
    bends: Vec<Bend>,
}

type Ink = Object<(Owned, Lock<Line>)>;

static TABLE: Table<14> = Table([
    query_ink as *const (),
    Ink::add_reference as *const (),
    Ink::release as *const (),
    factory as *const (),
    set_start as *const (),
    start as *const (),
    add as *const (),
    remove as *const (),
    set as *const (),
    set_last as *const (),
    count as *const (),
    get as *const (),
    stream as *const (),
    bounds as *const (),
]);

/// `D2D1_INK_STYLE_PROPERTIES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Nib {
    /// 0 if it is round, and 1 if it is square.
    is_square: u32,
    /// Where it says to move the nib does not count.
    matrix: Matrix,
}

const USUAL: Nib = Nib {
    is_square: 0,
    matrix: SAME,
};

type Style = Object<(Owned, Lock<Nib>)>;

static STYLE_TABLE: Table<8> = Table([
    query_style as *const (),
    Style::add_reference as *const (),
    Style::release as *const (),
    style_factory as *const (),
    set_matrix as *const (),
    matrix as *const (),
    set_shape as *const (),
    shape_of as *const (),
]);

/// How far the straight lines may be from the real curve, in units.
const TOLERANCE: f32 = 0.02;

impl Nib {
    /// Its corners when it is one unit from its center to its edge.
    fn corners(&self, largest: f32) -> Vec<Point> {
        let [a, b, c, d, ..] = self.matrix;
        let place = |x: f32, y: f32| apply(&[a, b, c, d, 0.0, 0.0], Point { x, y });
        if self.is_square != 0 {
            let all = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
            return all.map(|(x, y)| place(x, y)).into();
        }
        let longest = [a, b, c, d].map(f32::abs).into_iter().fold(1.0, f32::max);
        // Each side leaves out a sliver that must be small.
        let sides = libm::sqrtf(5.0 * largest * longest / TOLERANCE);
        let sides = sides.clamp(8.0, 256.0) as usize;
        let turn = core::f32::consts::TAU / sides as f32;
        let corners = (0..sides).map(|at| {
            let (sin, cos) = libm::sincosf(at as f32 * turn);
            place(cos, sin)
        });
        corners.collect()
    }
}

/// The dots of a curve after its first one: enough of them to look like it.
fn flat(from: Dot, [b, c, d]: Bend, target: &mut Vec<Dot>) {
    let mix = |t: f32, part: fn(&Dot) -> f32| {
        let u = 1.0 - t;
        let [a, b, c, d] = [from, b, c, d].map(|dot| part(&dot));
        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
    };
    let away = |a: Dot, b: Dot, c: Dot| {
        let part = |part: fn(&Dot) -> f32| (part(&a) - 2.0 * part(&b) + part(&c)).abs();
        part(|dot| dot.x) + part(|dot| dot.y) + part(|dot| dot.radius)
    };
    let bend = 6.0 * away(from, b, c).max(away(b, c, d));
    let parts = libm::ceilf(libm::sqrtf(bend / (8.0 * TOLERANCE))).clamp(1.0, 500.0) as i32;
    for part in 1..=parts {
        let t = part as f32 / parts as f32;
        target.push(Dot {
            x: mix(t, |dot| dot.x),
            y: mix(t, |dot| dot.y),
            radius: mix(t, |dot| dot.radius),
        });
    }
}

/// The smallest figure without dents that has all the points, in order around it.
fn hull(mut points: Vec<Point>) -> Vec<Point> {
    points.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let turns = |a: Point, b: Point, c: Point| {
        (b.x - a.x) as f64 * (c.y - a.y) as f64 - (b.y - a.y) as f64 * (c.x - a.x) as f64
    };
    let mut around: Vec<Point> = Vec::with_capacity(points.len());
    let mut half = |points: &mut dyn Iterator<Item = Point>| {
        let first = around.len();
        for point in points {
            while let [.., a, b] = around[first..]
                && turns(a, b, point) <= 0.0
            {
                around.pop();
            }
            around.push(point);
        }
        // The last one is the first of the other half.
        around.pop();
    };
    half(&mut points.iter().copied());
    half(&mut points.iter().rev().copied());
    around
}

/// What a line covers: the nib at each dot, and what it goes over up to the next one.
pub unsafe fn shape(ink: u64, style: u64) -> Result<Shape, i32> {
    // SAFETY: the caller guarantees it.
    unsafe {
        if !Ink::is(ink, &TABLE) || (style != 0 && !Style::is(style, &STYLE_TABLE)) {
            return Err(E_INVALIDARG);
        }
        let nib = match style {
            0 => USUAL,
            style => *Style::at(style).data.1.lock(),
        };
        let line = Ink::at(ink).data.1.lock();
        let mut dots = alloc::vec![line.start];
        for &bend in &line.bends {
            flat(dots[dots.len() - 1], bend, &mut dots);
        }
        let largest = dots.iter().map(|dot| dot.radius.abs()).fold(0.0, f32::max);
        let corners = nib.corners(largest);
        let around = |dot: &Dot| {
            let dot = *dot;
            corners.iter().map(move |corner| Point {
                x: dot.x + corner.x * dot.radius,
                y: dot.y + corner.y * dot.radius,
            })
        };
        let mut all = Shape {
            figures: Vec::new(),
            winding: true,
        };
        let mut push = |points: Vec<Point>| {
            let points = hull(points);
            if let [first, rest @ ..] = &points[..]
                && rest.len() > 1
            {
                let mut figure = Figure::new(*first);
                let lines = rest.iter().map(|&point| (Segment::Line(point), 0));
                figure.segments.extend(lines);
                all.figures.push(figure);
            }
        };
        if let [only] = &dots[..] {
            push(around(only).collect());
        }
        for pair in dots.windows(2) {
            push(around(&pair[0]).chain(around(&pair[1])).collect());
        }
        Ok(all)
    }
}

// --- ID2D1Ink ---

pub unsafe extern "system" fn create(this: u64, start: *const Dot, target: *mut u64) -> i32 {
    unsafe {
        let Some(&start) = start.as_ref() else {
            return crate::factory::nothing(target, E_INVALIDARG);
        };
        let line = Line {
            start,
            bends: Vec::new(),
        };
        *target = Ink::create(&TABLE, (own_factory(this).clone(), Lock::new(line)));
    }
    S_OK
}

unsafe extern "system" fn query_ink(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, INK]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Ink::at(this).data.0, target) }
}

unsafe extern "system" fn set_start(this: u64, start: *const Dot) {
    unsafe { Ink::at(this).data.1.lock().start = *start }
}

unsafe extern "system" fn start(this: u64, target: *mut Dot) -> *mut Dot {
    unsafe { *target = Ink::at(this).data.1.lock().start };
    target
}

unsafe extern "system" fn add(this: u64, bends: *const Bend, count: u32) -> i32 {
    unsafe {
        if count != 0 {
            let given = core::slice::from_raw_parts(bends, count as usize);
            Ink::at(this).data.1.lock().bends.extend_from_slice(given);
        }
    }
    S_OK
}

unsafe extern "system" fn remove(this: u64, count: u32) -> i32 {
    let bends = &mut unsafe { Ink::at(this) }.data.1.lock().bends;
    match bends.len().checked_sub(count as usize) {
        Some(left) => bends.truncate(left),
        None => return E_INVALIDARG,
    }
    S_OK
}

/// Those that are already there. Nothing, if there are not that many.
fn some(bends: &mut [Bend], start: u32, count: u32) -> Option<&mut [Bend]> {
    let start = start as usize;
    bends.get_mut(start..start.checked_add(count as usize)?)
}

unsafe extern "system" fn set(this: u64, start: u32, bends: *const Bend, count: u32) -> i32 {
    unsafe {
        let own = &mut Ink::at(this).data.1.lock().bends;
        let Some(own) = some(own, start, count) else {
            return E_INVALIDARG;
        };
        core::ptr::copy_nonoverlapping(bends, own.as_mut_ptr(), own.len());
    }
    S_OK
}

unsafe extern "system" fn set_last(this: u64, bend: *const Bend) -> i32 {
    unsafe {
        match Ink::at(this).data.1.lock().bends.last_mut() {
            Some(last) => *last = *bend,
            None => return E_INVALIDARG,
        }
    }
    S_OK
}

unsafe extern "system" fn count(this: u64) -> u32 {
    unsafe { Ink::at(this) }.data.1.lock().bends.len() as u32
}

unsafe extern "system" fn get(this: u64, start: u32, bends: *mut Bend, count: u32) -> i32 {
    unsafe {
        let own = &mut Ink::at(this).data.1.lock().bends;
        let Some(own) = some(own, start, count) else {
            return E_INVALIDARG;
        };
        core::ptr::copy_nonoverlapping(own.as_ptr(), bends, own.len());
    }
    S_OK
}

unsafe extern "system" fn stream(
    this: u64,
    style: u64,
    matrix: *const Matrix,
    tolerance: f32,
    target: u64,
) -> i32 {
    unsafe {
        match shape(this, style) {
            Ok(shape) => {
                let shape = shape.moved(&matrix_at(matrix));
                sink::send(&geometry::joined(&shape, tolerance), target)
            }
            Err(status) => status,
        }
    }
}

unsafe extern "system" fn bounds(
    this: u64,
    style: u64,
    matrix: *const Matrix,
    target: *mut Rect,
) -> i32 {
    unsafe {
        match shape(this, style) {
            Ok(shape) => {
                let shape = shape.moved(&matrix_at(matrix));
                *target = shape.bounds().unwrap_or_default();
                S_OK
            }
            Err(status) => status,
        }
    }
}

// --- ID2D1InkStyle ---

pub unsafe extern "system" fn create_style(this: u64, nib: *const Nib, target: *mut u64) -> i32 {
    unsafe {
        let nib = nib.as_ref().copied().unwrap_or(USUAL);
        *target = Style::create(&STYLE_TABLE, (own_factory(this).clone(), Lock::new(nib)));
    }
    S_OK
}

unsafe extern "system" fn query_style(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, INK_STYLE]) }
}

unsafe extern "system" fn style_factory(this: u64, target: *mut u64) {
    unsafe { give(&Style::at(this).data.0, target) }
}

unsafe extern "system" fn set_matrix(this: u64, matrix: *const Matrix) {
    unsafe { Style::at(this).data.1.lock().matrix = matrix_at(matrix) }
}

unsafe extern "system" fn matrix(this: u64, target: *mut Matrix) {
    unsafe { *target = Style::at(this).data.1.lock().matrix }
}

unsafe extern "system" fn set_shape(this: u64, is_square: u32) {
    unsafe { Style::at(this) }.data.1.lock().is_square = is_square;
}

unsafe extern "system" fn shape_of(this: u64) -> u32 {
    unsafe { Style::at(this) }.data.1.lock().is_square
}
