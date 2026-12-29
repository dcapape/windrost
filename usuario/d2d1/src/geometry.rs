//! Figures as objects: `ID2D1Geometry` and the ones that extend it, and triangle meshes.

use crate::error::WRONG_STATE;
use crate::object::{Object, Table, method, query};
use crate::owned::Owned;
use crate::shape::{Figure, Line, Segment, Shape, on_edge};
use crate::types::{
    ELLIPSE, Ellipse, GEOMETRY, GROUP, MESH, Matrix, PATH, PATH_1, Point, RECTANGLE, RESOURCE,
    ROUNDED, Rect, Rounded, TESSELLATION_SINK, TRANSFORMED, matrix_at,
};
use crate::{E_INVALIDARG, S_OK, extend, give, sink, stroke, sweep};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;

enum Kind {
    Rectangle(Rect),
    Rounded(Rounded),
    Ellipse(Ellipse),
    Group(bool, Vec<Owned>),
    Transformed(Owned, Matrix),
    Path(sink::Shared),
}

pub struct Data {
    factory: Owned,
    kind: Kind,
}

type Geometry = Object<Data>;

const COMMON: [*const (); 17] = [
    query_geometry as *const (),
    Geometry::add_reference as *const (),
    Geometry::release as *const (),
    factory as *const (),
    bounds as *const (),
    widened_bounds as *const (),
    stroke_contains as *const (),
    fill_contains as *const (),
    compare as *const (),
    simplify as *const (),
    tessellate as *const (),
    combine as *const (),
    outline as *const (),
    area as *const (),
    length as *const (),
    point_at as *const (),
    widen as *const (),
];

static RECTANGLE_TABLE: Table<18> = extend(COMMON, [rectangle as *const ()]);
static ROUNDED_TABLE: Table<18> = extend(COMMON, [rounded as *const ()]);
static ELLIPSE_TABLE: Table<18> = extend(COMMON, [ellipse as *const ()]);
static GROUP_TABLE: Table<20> = extend(
    COMMON,
    [
        fill_mode as *const (),
        source_count as *const (),
        sources as *const (),
    ],
);
static TRANSFORMED_TABLE: Table<19> = extend(COMMON, [source as *const (), matrix as *const ()]);
static PATH_TABLE: Table<22> = extend(
    COMMON,
    [
        open as *const (),
        stream as *const (),
        segment_count as *const (),
        figure_count as *const (),
        // ID2D1PathGeometry1
        point_and_segment as *const (),
    ],
);

unsafe fn kind<'a>(this: u64) -> &'a Kind {
    // SAFETY: the caller guarantees it.
    unsafe { &Geometry::at(this).data.kind }
}

/// The figure of an object. A path that has not been closed yet has none.
pub unsafe fn shape(this: u64) -> Result<Shape, i32> {
    if this == 0 {
        return Err(E_INVALIDARG);
    }
    Ok(match unsafe { kind(this) } {
        Kind::Rectangle(rect) => Shape::rectangle(rect),
        Kind::Rounded(rounded) => Shape::rounded(rounded),
        Kind::Ellipse(ellipse) => Shape::ellipse(ellipse),
        Kind::Group(winding, sources) => {
            let mut all = Shape {
                figures: Vec::new(),
                winding: *winding,
            };
            for source in sources {
                all.figures.extend(unsafe { shape(source.0) }?.figures);
            }
            all
        }
        Kind::Transformed(source, matrix) => unsafe { shape(source.0) }?.moved(matrix),
        Kind::Path(state) => {
            let state = state.lock();
            if !state.is_closed {
                return Err(WRONG_STATE);
            }
            state.shape.clone()
        }
    })
}

/// The figure, already moved by the given matrix.
unsafe fn placed(this: u64, matrix: *const Matrix) -> Result<Shape, i32> {
    unsafe { Ok(shape(this)?.moved(&matrix_at(matrix))) }
}

/// What the pen paints: the matrix goes afterwards.
unsafe fn widened(
    this: u64,
    width: f32,
    style: u64,
    matrix: *const Matrix,
    tolerance: f32,
) -> Result<Shape, i32> {
    unsafe {
        let scale = 0.25 / tolerance.max(1e-3);
        let widened = shape(this)?.widened(width, stroke::of(style), scale);
        Ok(widened.moved(&matrix_at(matrix)))
    }
}

/// Writes the result, or says why it cannot be done.
unsafe fn put<T>(target: *mut T, value: Result<T, i32>) -> i32 {
    match value {
        // SAFETY: the caller guarantees it.
        Ok(value) if !target.is_null() => unsafe { target.write(value) },
        Ok(_) => return E_INVALIDARG,
        Err(status) => return status,
    }
    S_OK
}

fn made<const N: usize>(table: &'static Table<N>, factory: &Owned, kind: Kind) -> u64 {
    let factory = factory.clone();
    Geometry::create(table, Data { factory, kind })
}

pub fn new_rectangle(factory: &Owned, rect: &Rect) -> u64 {
    made(&RECTANGLE_TABLE, factory, Kind::Rectangle(*rect))
}

pub fn new_rounded(factory: &Owned, rounded: &Rounded) -> u64 {
    made(&ROUNDED_TABLE, factory, Kind::Rounded(*rounded))
}

pub fn new_ellipse(factory: &Owned, ellipse: &Ellipse) -> u64 {
    made(&ELLIPSE_TABLE, factory, Kind::Ellipse(*ellipse))
}

pub fn new_group(factory: &Owned, winding: bool, sources: Vec<Owned>) -> u64 {
    made(&GROUP_TABLE, factory, Kind::Group(winding, sources))
}

pub fn new_transformed(factory: &Owned, source: Owned, matrix: &Matrix) -> u64 {
    let kind = Kind::Transformed(source, *matrix);
    made(&TRANSFORMED_TABLE, factory, kind)
}

pub fn new_path(factory: &Owned) -> u64 {
    made(&PATH_TABLE, factory, Kind::Path(Arc::default()))
}

/// A path already closed.
pub fn from_shape(factory: &Owned, shape: Shape) -> u64 {
    let state = sink::Shared::default();
    {
        let mut state = state.lock();
        state.shape = shape;
        state.is_closed = true;
    }
    made(&PATH_TABLE, factory, Kind::Path(state))
}

unsafe extern "system" fn query_geometry(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let own = match kind(this) {
            Kind::Rectangle(_) => RECTANGLE,
            Kind::Rounded(_) => ROUNDED,
            Kind::Ellipse(_) => ELLIPSE,
            Kind::Group(..) => GROUP,
            Kind::Transformed(..) => TRANSFORMED,
            Kind::Path(_) => PATH,
        };
        let new = if own == PATH { PATH_1 } else { own };
        query(this, id, target, &[RESOURCE, GEOMETRY, own, new])
    }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Geometry::at(this).data.factory, target) }
}

/// The rectangle that contains it. If there is nothing, an inverted one.
fn around(shape: &Shape) -> Rect {
    shape.bounds().unwrap_or(Rect {
        left: f32::INFINITY,
        top: f32::INFINITY,
        right: f32::MAX,
        bottom: f32::MAX,
    })
}

unsafe extern "system" fn bounds(this: u64, matrix: *const Matrix, target: *mut Rect) -> i32 {
    unsafe { put(target, placed(this, matrix).map(|shape| around(&shape))) }
}

unsafe extern "system" fn widened_bounds(
    this: u64,
    width: f32,
    style: u64,
    matrix: *const Matrix,
    tolerance: f32,
    target: *mut Rect,
) -> i32 {
    unsafe {
        let shape = widened(this, width, style, matrix, tolerance);
        put(target, shape.map(|shape| around(&shape)))
    }
}

unsafe extern "system" fn stroke_contains(
    this: u64,
    point: Point,
    width: f32,
    style: u64,
    matrix: *const Matrix,
    tolerance: f32,
    target: *mut i32,
) -> i32 {
    unsafe {
        let shape = widened(this, width, style, matrix, tolerance);
        put(
            target,
            shape.map(|shape| shape.contains(point, tolerance) as i32),
        )
    }
}

unsafe extern "system" fn fill_contains(
    this: u64,
    point: Point,
    matrix: *const Matrix,
    tolerance: f32,
    target: *mut i32,
) -> i32 {
    unsafe {
        let shape = placed(this, matrix);
        put(
            target,
            shape.map(|shape| shape.contains(point, tolerance) as i32),
        )
    }
}

/// How this one stands with respect to another.
unsafe extern "system" fn compare(
    this: u64,
    other: u64,
    matrix: *const Matrix,
    tolerance: f32,
    target: *mut u32,
) -> i32 {
    const APART: u32 = 1;
    const IS_INSIDE: u32 = 2;
    const CONTAINS: u32 = 3;
    const OVERLAP: u32 = 4;
    let relation = || -> Result<u32, i32> {
        let (own, other) = unsafe { (shape(this)?, placed(other, matrix)?) };
        let (a, b) = (own.filled(tolerance), other.filled(tolerance));
        let within = |is_in: fn(bool, bool) -> bool| {
            let bands = sweep::bands(&a, &b, |x, y| is_in(own.is_inside(x), other.is_inside(y)));
            sweep::area(&bands)
        };
        let shared = within(|a, b| a && b);
        // What does not reach this does not count: it is the curves split into straight lines.
        let least = 1e-4 * within(|a, b| a || b);
        Ok(if shared <= least {
            // Touching at the edge also counts.
            let touches = |a: &[Line], b: &[Line]| {
                let mut points = a.iter().flat_map(|line| &line.points);
                points.any(|&point| on_edge(b, point, tolerance as f64))
            };
            if touches(&a, &b) || touches(&b, &a) {
                OVERLAP
            } else {
                APART
            }
        } else if within(|a, b| a && !b) <= least {
            IS_INSIDE
        } else if within(|a, b| b && !a) <= least {
            CONTAINS
        } else {
            OVERLAP
        })
    };
    unsafe { put(target, relation()) }
}

/// The same figure without curves.
fn straight(shape: &Shape, tolerance: f32) -> Shape {
    let lines = shape.flat(tolerance).into_iter().zip(&shape.figures);
    let point = |(x, y): (f64, f64)| Point {
        x: x as f32,
        y: y as f32,
    };
    let figures = lines.map(|(line, figure)| Figure {
        start: figure.start,
        segments: line.points[1..]
            .iter()
            .map(|&to| (Segment::Line(point(to)), 0))
            .collect(),
        ..*figure
    });
    Shape {
        figures: figures.collect(),
        winding: shape.winding,
    }
}

unsafe extern "system" fn simplify(
    this: u64,
    only_lines: u32,
    matrix: *const Matrix,
    tolerance: f32,
    sink: u64,
) -> i32 {
    unsafe {
        match placed(this, matrix) {
            Ok(shape) if only_lines != 0 => sink::send(&straight(&shape, tolerance), sink),
            Ok(shape) => sink::send(&shape, sink),
            Err(status) => status,
        }
    }
}

/// The bands of a single figure.
fn split(shape: &Shape, tolerance: f32) -> Vec<sweep::Band> {
    sweep::bands(&shape.filled(tolerance), &[], |turns, _| {
        shape.is_inside(turns)
    })
}

/// The outline of everything a figure covers, without pieces on top of others.
pub fn joined(shape: &Shape, tolerance: f32) -> Shape {
    sweep::outline(&split(shape, tolerance))
}

unsafe extern "system" fn tessellate(
    this: u64,
    matrix: *const Matrix,
    tolerance: f32,
    sink: u64,
) -> i32 {
    type Add = unsafe extern "system" fn(u64, *const [Point; 3], u32);
    if sink == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        match placed(this, matrix) {
            Ok(shape) => {
                let all = sweep::triangles(&split(&shape, tolerance));
                method::<Add>(sink, 3)(sink, all.as_ptr(), all.len() as u32);
                S_OK
            }
            Err(status) => status,
        }
    }
}

unsafe extern "system" fn combine(
    this: u64,
    other: u64,
    mode: u32,
    matrix: *const Matrix,
    tolerance: f32,
    sink: u64,
) -> i32 {
    let is_in: fn(bool, bool) -> bool = match mode {
        0 => |a, b| a || b,
        1 => |a, b| a && b,
        2 => |a, b| a != b,
        3 => |a, b| a && !b,
        _ => return E_INVALIDARG,
    };
    unsafe {
        let (own, other) = match (shape(this), placed(other, matrix)) {
            (Ok(own), Ok(other)) => (own, other),
            (Err(status), _) | (_, Err(status)) => return status,
        };
        let (a, b) = (own.filled(tolerance), other.filled(tolerance));
        let bands = sweep::bands(&a, &b, |x, y| is_in(own.is_inside(x), other.is_inside(y)));
        sink::send(&sweep::outline(&bands), sink)
    }
}

unsafe extern "system" fn outline(
    this: u64,
    matrix: *const Matrix,
    tolerance: f32,
    sink: u64,
) -> i32 {
    unsafe {
        match placed(this, matrix) {
            Ok(shape) => sink::send(&joined(&shape, tolerance), sink),
            Err(status) => status,
        }
    }
}

unsafe extern "system" fn area(
    this: u64,
    matrix: *const Matrix,
    tolerance: f32,
    target: *mut f32,
) -> i32 {
    unsafe {
        let shape = placed(this, matrix);
        put(
            target,
            shape.map(|shape| sweep::area(&split(&shape, tolerance))),
        )
    }
}

unsafe extern "system" fn length(
    this: u64,
    matrix: *const Matrix,
    tolerance: f32,
    target: *mut f32,
) -> i32 {
    unsafe {
        let shape = placed(this, matrix);
        put(target, shape.map(|shape| shape.length(tolerance)))
    }
}

unsafe extern "system" fn point_at(
    this: u64,
    distance: f32,
    matrix: *const Matrix,
    tolerance: f32,
    place: *mut Point,
    way: *mut Point,
) -> i32 {
    unsafe {
        let shape = match placed(this, matrix) {
            Ok(shape) => shape,
            Err(status) => return status,
        };
        let not_a_number = Point {
            x: f32::NAN,
            y: f32::NAN,
        };
        let found = shape.point_at(distance, tolerance);
        let found = found.unwrap_or((not_a_number, not_a_number));
        for (target, value) in [(place, found.0), (way, found.1)] {
            if !target.is_null() {
                *target = value;
            }
        }
    }
    S_OK
}

unsafe extern "system" fn widen(
    this: u64,
    width: f32,
    style: u64,
    matrix: *const Matrix,
    tolerance: f32,
    sink: u64,
) -> i32 {
    unsafe {
        match widened(this, width, style, matrix, tolerance) {
            Ok(shape) => sink::send(&shape, sink),
            Err(status) => status,
        }
    }
}

// --- What is specific to each one ---

unsafe extern "system" fn rectangle(this: u64, target: *mut Rect) {
    if let Kind::Rectangle(rect) = unsafe { kind(this) } {
        unsafe { *target = *rect };
    }
}

unsafe extern "system" fn rounded(this: u64, target: *mut Rounded) {
    if let Kind::Rounded(rounded) = unsafe { kind(this) } {
        unsafe { *target = *rounded };
    }
}

unsafe extern "system" fn ellipse(this: u64, target: *mut Ellipse) {
    if let Kind::Ellipse(ellipse) = unsafe { kind(this) } {
        unsafe { *target = *ellipse };
    }
}

unsafe extern "system" fn fill_mode(this: u64) -> u32 {
    matches!(unsafe { kind(this) }, Kind::Group(true, _)) as u32
}

unsafe extern "system" fn source_count(this: u64) -> u32 {
    match unsafe { kind(this) } {
        Kind::Group(_, sources) => sources.len() as u32,
        _ => 0,
    }
}

unsafe extern "system" fn sources(this: u64, target: *mut u64, count: u32) {
    if let Kind::Group(_, sources) = unsafe { kind(this) } {
        for at in 0..count as usize {
            unsafe {
                *target.add(at) = 0;
                if let Some(source) = sources.get(at) {
                    give(source, target.add(at));
                }
            }
        }
    }
}

unsafe extern "system" fn source(this: u64, target: *mut u64) {
    if let Kind::Transformed(source, _) = unsafe { kind(this) } {
        unsafe { give(source, target) };
    }
}

unsafe extern "system" fn matrix(this: u64, target: *mut Matrix) {
    if let Kind::Transformed(_, matrix) = unsafe { kind(this) } {
        unsafe { *target = *matrix };
    }
}

/// The path is filled in only once.
unsafe extern "system" fn open(this: u64, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let Kind::Path(state) = kind(this) else {
            return WRONG_STATE;
        };
        if Arc::strong_count(state) > 1 || state.lock().is_closed {
            return WRONG_STATE;
        }
        *target = sink::create(state);
    }
    S_OK
}

unsafe extern "system" fn stream(this: u64, sink: u64) -> i32 {
    match unsafe { shape(this) } {
        Ok(shape) => unsafe { sink::send(&shape, sink) },
        Err(status) => status,
    }
}

unsafe fn count(this: u64, target: *mut u32, of: fn(&sink::State) -> u32) -> i32 {
    let Kind::Path(state) = (unsafe { kind(this) }) else {
        return WRONG_STATE;
    };
    let state = state.lock();
    let value = if state.is_closed {
        Ok(of(&state))
    } else {
        Err(WRONG_STATE)
    };
    unsafe { put(target, value) }
}

unsafe extern "system" fn segment_count(this: u64, target: *mut u32) -> i32 {
    unsafe { count(this, target, |state| state.segments) }
}

unsafe extern "system" fn figure_count(this: u64, target: *mut u32) -> i32 {
    unsafe { count(this, target, |state| state.shape.figures.len() as u32) }
}

/// `D2D1_POINT_DESCRIPTION`.
#[repr(C)]
struct Place {
    point: Point,
    way: Point,
    segment: u32,
    figure: u32,
    /// What there is from the start up to that segment.
    before: f32,
}

unsafe extern "system" fn point_and_segment(
    this: u64,
    distance: f32,
    first: u32,
    matrix: *const Matrix,
    tolerance: f32,
    target: *mut Place,
) -> i32 {
    unsafe {
        let shape = match placed(this, matrix) {
            Ok(shape) => shape,
            Err(status) => return status,
        };
        let (mut left, mut before) = (distance.max(0.0), 0.0);
        let (mut index, mut last) = (0, None);
        for (figure, own) in shape.figures.iter().enumerate() {
            let mut start = own.start;
            for (segment, flags) in &own.segments {
                let mut one = Figure::new(start);
                one.segments.push((*segment, *flags));
                start = one.end();
                let one = Shape {
                    figures: alloc::vec![one],
                    winding: false,
                };
                let length = one.length(tolerance);
                if index >= first {
                    let is_here = left <= length;
                    if let Some((point, way)) = one.point_at(left.min(length), tolerance) {
                        last = Some(Place {
                            point,
                            way,
                            segment: index,
                            figure: figure as u32,
                            before,
                        });
                    }
                    if is_here {
                        break;
                    }
                    left -= length;
                }
                before += length;
                index += 1;
            }
            if last.as_ref().is_some_and(|last| last.segment == index) {
                break;
            }
        }
        match last {
            Some(place) => *target = place,
            None => return E_INVALIDARG,
        }
    }
    S_OK
}

// --- Meshes ---

#[derive(Default)]
pub struct Triangles {
    all: Vec<[Point; 3]>,
    is_open: bool,
    is_closed: bool,
}

type SharedTriangles = Arc<Lock<Triangles>>;
type Mesh = Object<(Owned, SharedTriangles)>;
type TriangleSink = Object<SharedTriangles>;

static MESH_TABLE: Table<5> = Table([
    query_mesh as *const (),
    Mesh::add_reference as *const (),
    Mesh::release as *const (),
    mesh_factory as *const (),
    open_mesh as *const (),
]);

static TRIANGLE_TABLE: Table<5> = Table([
    query_triangles as *const (),
    TriangleSink::add_reference as *const (),
    TriangleSink::release as *const (),
    add_triangles as *const (),
    close_triangles as *const (),
]);

pub fn new_mesh(factory: &Owned) -> u64 {
    Mesh::create(&MESH_TABLE, (factory.clone(), Arc::default()))
}

/// The triangles of a mesh, as a single figure.
pub unsafe fn mesh_shape(mesh: u64) -> Shape {
    // SAFETY: the caller guarantees it.
    let triangles = unsafe { &Mesh::at(mesh).data.1 }.lock();
    let figures = triangles.all.iter().map(|&[mut a, b, mut c]| {
        // All facing the same way: that way, the ones that touch do not cancel out.
        if (b.x - a.x) * (c.y - a.y) < (b.y - a.y) * (c.x - a.x) {
            (a, c) = (c, a);
        }
        let mut figure = Figure::new(a);
        figure
            .segments
            .extend([b, c].map(|to| (Segment::Line(to), 0)));
        figure
    });
    Shape {
        figures: figures.collect(),
        winding: true,
    }
}

unsafe extern "system" fn query_mesh(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, MESH]) }
}

unsafe extern "system" fn mesh_factory(this: u64, target: *mut u64) {
    unsafe { give(&Mesh::at(this).data.0, target) }
}

unsafe extern "system" fn open_mesh(this: u64, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let shared = &Mesh::at(this).data.1;
        let mut triangles = shared.lock();
        if triangles.is_open {
            return WRONG_STATE;
        }
        triangles.is_open = true;
        *target = TriangleSink::create(&TRIANGLE_TABLE, shared.clone());
    }
    S_OK
}

unsafe extern "system" fn query_triangles(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[TESSELLATION_SINK]) }
}

unsafe extern "system" fn add_triangles(this: u64, triangles: *const [Point; 3], count: u32) {
    let mut own = unsafe { TriangleSink::at(this) }.data.lock();
    if !own.is_closed {
        let given = (0..count as usize).map(|at| unsafe { *triangles.add(at) });
        own.all.extend(given);
    }
}

unsafe extern "system" fn close_triangles(this: u64) -> i32 {
    let mut own = unsafe { TriangleSink::at(this) }.data.lock();
    if core::mem::replace(&mut own.is_closed, true) {
        return WRONG_STATE;
    }
    S_OK
}
