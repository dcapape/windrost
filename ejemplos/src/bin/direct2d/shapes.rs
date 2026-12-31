//! The calculations with shapes. What is printed must be the same on Windows.

use crate::com::*;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::null;

/// A `D2D1_TRIANGLE` is three points, and so is a curve.
type Three = [Point; 3];

// --- A sink of our own, which records what it is told ---

thread_local! {
    static HEARD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn hear(text: String) {
    HEARD.with_borrow_mut(|all| all.push(text));
}

/// It is only what it says: a sink for shapes or for triangles.
unsafe extern "system" fn same(this: u64, id: *const [u8; 16], target: *mut u64) -> i32 {
    const NO_INTERFACE: i32 = 0x8000_4002_u32 as i32;
    let known = [0x2CD9069E, 0x2CD9069F, 0x2CD906C1].map(own_id);
    unsafe {
        let is_known = known.contains(&*id);
        *target = if is_known { this } else { 0 };
        if is_known { 0 } else { NO_INTERFACE }
    }
}

extern "system" fn one(_: u64) -> u32 {
    1
}

extern "system" fn fill_mode(_: u64, mode: u32) {
    hear(format!("relleno {mode}"));
}

extern "system" fn flags(_: u64, flags: u32) {
    hear(format!("marcas {flags}"));
}

extern "system" fn begin(_: u64, start: Spot, is_hollow: u32) {
    hear(format!(
        "empieza {:?} {is_hollow}",
        short([start.0, start.1])
    ));
}

unsafe extern "system" fn lines(_: u64, points: *const Point, count: u32) {
    for at in 0..count as usize {
        hear(format!("a {:?}", short(unsafe { *points.add(at) })));
    }
}

unsafe extern "system" fn curves(_: u64, curves: *const Three, count: u32) {
    for at in 0..count as usize {
        let curve = unsafe { *curves.add(at) }.map(short);
        hear(format!("curva {curve:?}"));
    }
}

unsafe extern "system" fn line(this: u64, to: Spot) {
    unsafe { lines(this, &[to.0, to.1], 1) };
}

unsafe extern "system" fn curve(this: u64, curve: *const Three) {
    unsafe { curves(this, curve, 1) };
}

/// Windows reports the ones with a single control point as they are, and windrost already converted.
unsafe extern "system" fn quadratic(this: u64, curve: *const [Point; 2]) {
    let [middle, to] = unsafe { *curve };
    let last = HEARD.with_borrow(|all| all.last().cloned().unwrap_or_default());
    assert!(
        last.ends_with("[100.0, 100.0]]"),
        "no viene de donde toca: {last}"
    );
    let mix = |end: Point| [0, 1].map(|at| end[at] + (middle[at] - end[at]) * 2.0 / 3.0);
    unsafe { curves(this, &[mix([100.0, 100.0]), mix(to), to], 1) };
}

extern "system" fn end(_: u64, is_closed: u32) {
    hear(format!("acaba {is_closed}"));
}

extern "system" fn close(_: u64) -> i32 {
    hear("cierra".into());
    0
}

unsafe extern "system" fn triangles(_: u64, triangles: *const Three, count: u32) {
    let area = |[a, b, c]: Three| {
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
    };
    let all = (0..count as usize).map(|at| area(unsafe { *triangles.add(at) }));
    hear(format!("triángulos: {:?}", short([all.sum()])));
}

fn listen(run: impl FnOnce(u64) -> i32) -> (i32, Vec<String>) {
    let table = [
        same as *const c_void,
        one as *const c_void,
        one as *const c_void,
        fill_mode as *const c_void,
        flags as *const c_void,
        begin as *const c_void,
        lines as *const c_void,
        curves as *const c_void,
        end as *const c_void,
        close as *const c_void,
        line as *const c_void,
        curve as *const c_void,
        quadratic as *const c_void,
    ];
    let sink = &raw const table;
    let status = run(&raw const sink as u64);
    (status, HEARD.take())
}

fn listen_triangles(run: impl FnOnce(u64) -> i32) -> (i32, Vec<String>) {
    let mut table = [close as *const c_void; 10];
    table[0] = same as *const c_void;
    table[1] = one as *const c_void;
    table[2] = one as *const c_void;
    table[3] = triangles as *const c_void;
    let sink = &raw const table;
    let status = run(&raw const sink as u64);
    (status, HEARD.take())
}

// --- The shapes ---

/// `D2D1_FIGURE_BEGIN` and `D2D1_FIGURE_END`.
const FILLED: u32 = 0;
const HOLLOW: u32 = 1;
const OPEN: u32 = 0;
const CLOSED: u32 = 1;

pub fn rectangle(factory: Object, rect: Rect) -> Object {
    unsafe { make!(factory, 5, *const Rect: &rect) }
}

pub fn ellipse(factory: Object, ellipse: [f32; 4]) -> Object {
    unsafe { make!(factory, 7, *const [f32; 4]: &ellipse) }
}

/// A path with whatever its sink is told.
pub fn path(factory: Object, tell: impl FnOnce(Object)) -> Object {
    unsafe {
        let path = make!(factory, 10);
        let sink = make!(path, 17);
        tell(sink);
        let status = call!(sink, 9 => i32);
        assert!(status == 0, "cerrar: {status:#x}");
        release(sink);
        path
    }
}

pub fn polygon(factory: Object, points: &[Point]) -> Object {
    path(factory, |sink| unsafe {
        let start = Spot(points[0][0], points[0][1]);
        call!(sink, 5, Spot: start, u32: FILLED => ());
        let rest = &points[1..];
        call!(sink, 6, *const Point: rest.as_ptr(), u32: rest.len() as u32 => ());
        call!(sink, 8, u32: CLOSED => ());
    })
}

const TOLERANCE: f32 = 0.05;

fn bounds(geometry: Object, matrix: Option<&Matrix>) -> Rect {
    let mut bounds = [0.0; 4];
    let matrix = matrix.map_or(null(), |matrix| matrix);
    unsafe { call!(geometry, 4, *const Matrix: matrix, *mut Rect: &mut bounds => i32) };
    bounds
}

fn number(geometry: Object, which: usize) -> f32 {
    let mut value = 0.0;
    let status = unsafe { call!(geometry, which, u64: 0, f32: 0.001, *mut f32: &mut value => i32) };
    assert!(status == 0, "función {which}: {status:#x}");
    value
}

fn contains(geometry: Object, x: f32, y: f32) -> i32 {
    let mut found = -1;
    unsafe {
        call!(geometry, 7, Spot: Spot(x, y), u64: 0, f32: TOLERANCE, *mut i32: &mut found => i32);
    }
    found
}

fn stroke_contains(geometry: Object, x: f32, y: f32, width: f32, style: Object) -> i32 {
    let mut found = -1;
    unsafe {
        call!(geometry, 6, Spot: Spot(x, y), f32: width, u64: style, u64: 0, f32: TOLERANCE,
            *mut i32: &mut found => i32);
    }
    found
}

fn describe(name: &str, geometry: Object) {
    println!(
        "{name}: mide {:?}, área {:?}, largo {:?}",
        short(bounds(geometry, None)),
        number(geometry, 13).round(),
        number(geometry, 14).round(),
    );
}

/// `D2D1_STROKE_STYLE_PROPERTIES`.
#[repr(C)]
pub struct Stroke {
    pub start: u32,
    pub end: u32,
    pub dash: u32,
    pub join: u32,
    pub miter: f32,
    pub pattern: u32,
    pub offset: f32,
}

pub fn style(factory: Object, stroke: &Stroke, dashes: &[f32]) -> Object {
    let count = dashes.len() as u32;
    // A non-null pointer, without any segment, is an error on Windows.
    let given = if count == 0 { null() } else { dashes.as_ptr() };
    unsafe { make!(factory, 11, *const Stroke: stroke, *const f32: given, u32: count) }
}

pub fn run(factory: Object) {
    let rect = rectangle(factory, [10.0, 20.0, 110.0, 70.0]);
    describe("rectángulo", rect);
    let rounded = [10.0_f32, 20.0, 110.0, 70.0, 10.0, 15.0];
    let rounded = unsafe { make!(factory, 6, *const [f32; 6]: &rounded) };
    describe("redondeado", rounded);
    let round = ellipse(factory, [50.0, 60.0, 40.0, 20.0]);
    describe("elipse", round);

    // A star that crosses itself, with its two fills.
    let star = [
        [50.0, 0.0],
        [80.0, 90.0],
        [0.0, 35.0],
        [100.0, 35.0],
        [20.0, 90.0],
    ];
    let star = polygon(factory, &star);
    describe("estrella", star);
    let edges = [
        (10.0, 45.0),
        (110.0, 45.0),
        (9.97, 45.0),
        (110.03, 45.0),
        (110.1, 45.0),
        (60.0, 20.0),
        (60.0, 70.03),
        (10.0, 20.0),
    ];
    println!("  borde: {:?}", edges.map(|(x, y)| contains(rect, x, y)));
    println!(
        "  dentro: {} {} {}",
        contains(star, 50.0, 50.0),
        contains(star, 50.0, 20.0),
        contains(star, 5.0, 5.0)
    );
    curves_and_arcs(factory);
    relations(rect, round, star, factory);
    combined(rect, factory);
    strokes(factory, rect);
    walk(rect, rounded, round);
    objects(factory, rect);
    mistakes(factory);
    for geometry in [rect, rounded, round, star] {
        release(geometry);
    }
}

fn curves_and_arcs(factory: Object) {
    let bent = path(factory, |sink| unsafe {
        call!(sink, 3, u32: 1 => ());
        call!(sink, 5, Spot: Spot(0.0, 0.0), u32: FILLED => ());
        call!(sink, 10, Spot: Spot(100.0, 0.0) => ());
        call!(sink, 11, *const Three: &[[120.0, 30.0], [80.0, 60.0], [100.0, 100.0]] => ());
        call!(sink, 12, *const [Point; 2]: &[[50.0, 150.0], [0.0, 100.0]] => ());
        call!(sink, 8, u32: CLOSED => ());
        call!(sink, 5, Spot: Spot(200.0, 0.0), u32: HOLLOW => ());
        call!(sink, 10, Spot: Spot(250.0, 50.0) => ());
        call!(sink, 8, u32: OPEN => ());
    });
    describe("con curvas", bent);
    let count = |which: usize| {
        let mut count = 0;
        unsafe { call!(bent, which, *mut u32: &mut count => i32) };
        count
    };
    println!("  segmentos {}, figuras {}", count(19), count(20));
    let told = listen(|sink| unsafe { call!(bent, 18, u64: sink => i32) });
    println!("  contada: {told:?}");
    let told = listen(|sink| unsafe {
        let shift: Matrix = [2.0, 0.0, 0.0, 2.0, 5.0, 5.0];
        call!(bent, 9, u32: 0, *const Matrix: &shift, f32: TOLERANCE, u64: sink => i32)
    });
    println!("  simple: {told:?}");
    release(bent);

    /// `D2D1_ARC_SEGMENT`.
    #[repr(C)]
    struct Arc {
        to: Point,
        size: [f32; 2],
        rotation: f32,
        is_clockwise: u32,
        is_large: u32,
    }
    for (rotation, is_clockwise, is_large) in [
        (0.0, 0, 0),
        (0.0, 1, 0),
        (0.0, 0, 1),
        (0.0, 1, 1),
        (30.0, 1, 0),
        (30.0, 0, 1),
    ] {
        let arc = path(factory, |sink| unsafe {
            call!(sink, 5, Spot: Spot(10.0, 10.0), u32: FILLED => ());
            let arc = Arc {
                to: [60.0, 40.0],
                size: [50.0, 35.0],
                rotation,
                is_clockwise,
                is_large,
            };
            call!(sink, 14, *const Arc: &arc => ());
            call!(sink, 8, u32: OPEN => ());
        });
        describe(&format!("arco {rotation} {is_clockwise} {is_large}"), arc);
        release(arc);
    }
}

fn relations(rect: Object, round: Object, star: Object, factory: Object) {
    let relation = |a: Object, b: Object| {
        let mut relation = 9;
        unsafe {
            call!(a, 8, u64: b, u64: 0, f32: TOLERANCE, *mut u32: &mut relation => i32);
        }
        relation
    };
    let small = rectangle(factory, [20.0, 30.0, 40.0, 50.0]);
    let away = rectangle(factory, [300.0, 30.0, 340.0, 50.0]);
    let next = rectangle(factory, [110.0, 20.0, 150.0, 70.0]);
    println!(
        "relaciones: {:?}",
        [
            relation(rect, small),
            relation(small, rect),
            relation(rect, away),
            relation(rect, round),
            relation(rect, star),
            relation(rect, rect),
            relation(rect, next),
        ]
    );
    for geometry in [small, away, next] {
        release(geometry);
    }
}

/// What a combination takes up, and with how many figures.
fn combined(rect: Object, factory: Object) {
    let other = rectangle(factory, [60.0, 0.0, 80.0, 200.0]);
    for (mode, name) in ["unión", "intersección", "o", "resta"].iter().enumerate() {
        let made = unsafe { make!(factory, 10) };
        let sink = unsafe { make!(made, 17) };
        let status = unsafe {
            call!(rect, 11, u64: other, u32: mode as u32, u64: 0, f32: TOLERANCE, u64: sink => i32)
        };
        let closed = unsafe { call!(sink, 9 => i32) };
        release(sink);
        let mut figures = 0;
        unsafe { call!(made, 20, *mut u32: &mut figures => i32) };
        println!("{name}: {status:#x} {closed:#x}, {figures} figuras");
        describe("  mide", made);
        release(made);
    }
    let told = listen_triangles(|sink| unsafe {
        call!(rect, 10, u64: 0, f32: TOLERANCE, u64: sink => i32)
    });
    // In how many calls they are reported is up to each one.
    println!("en triángulos: {:#x} {}", told.0, !told.1.is_empty());
    release(other);
}

fn strokes(factory: Object, rect: Object) {
    let line = path(factory, |sink| unsafe {
        call!(sink, 5, Spot: Spot(10.0, 10.0), u32: HOLLOW => ());
        call!(sink, 10, Spot: Spot(60.0, 10.0) => ());
        call!(sink, 10, Spot: Spot(60.0, 50.0) => ());
        call!(sink, 8, u32: OPEN => ());
    });
    let widened = |geometry: Object, style: Object| {
        let mut bounds = [0.0; 4];
        unsafe {
            call!(geometry, 5, f32: 10.0, u64: style, u64: 0, f32: TOLERANCE,
                *mut Rect: &mut bounds => i32);
        }
        short(bounds)
    };
    println!("lápiz: {:?} {:?}", widened(rect, 0), widened(line, 0));
    let plain = |cap: u32, join: u32, pattern: u32| Stroke {
        start: cap,
        end: cap,
        dash: cap,
        join,
        miter: 10.0,
        pattern,
        offset: 0.0,
    };
    for (cap, name) in ["plano", "cuadrado", "redondo", "en punta"]
        .iter()
        .enumerate()
    {
        let style = style(factory, &plain(cap as u32, 0, 0), &[]);
        let inside = [(7.0, 10.0), (7.0, 13.5), (5.5, 14.5), (64.0, 6.0)];
        let inside = inside.map(|(x, y)| stroke_contains(line, x, y, 10.0, style));
        println!("  remate {name}: {:?} {inside:?}", widened(line, style));
        release(style);
    }
    for (join, name) in ["en punta", "cortada", "redonda", "o cortada"]
        .iter()
        .enumerate()
    {
        let style = style(factory, &plain(0, join as u32, 0), &[]);
        let inside = [(64.5, 5.5), (62.0, 7.0), (63.2, 6.8)];
        let inside = inside.map(|(x, y)| stroke_contains(line, x, y, 10.0, style));
        println!("  esquina {name}: {inside:?}");
        release(style);
    }
    let long = polygon(factory, &[[0.0, 0.0], [200.0, 0.0]]);
    let open = path(factory, |sink| unsafe {
        call!(sink, 5, Spot: Spot(6.0, 0.0), u32: HOLLOW => ());
        call!(sink, 10, Spot: Spot(56.0, 0.0) => ());
        call!(sink, 8, u32: OPEN => ());
    });
    for (pattern, dashes, cap) in [
        (1, &[][..], 0),
        (2, &[], 2),
        (3, &[], 1),
        (4, &[], 3),
        (5, &[3.0, 1.0, 1.0], 0),
    ] {
        let mut stroke = plain(cap, 0, pattern);
        stroke.offset = 0.5;
        let style = style(factory, &stroke, dashes);
        let count = unsafe { call!(style, 11 => u32) };
        let mut kept = [0.0; 6];
        unsafe { call!(style, 12, *mut f32: kept.as_mut_ptr(), u32: 6 => ()) };
        let look = |line: Object, style: Object| -> String {
            (0..62)
                .map(|at| stroke_contains(line, at as f32 + 0.5, 0.3, 4.0, style))
                .map(|found| if found == 1 { '#' } else { '.' })
                .collect()
        };
        println!("  trazos {pattern}: {count} {kept:?}");
        println!("    {}\n    {}", look(long, style), look(open, style));
        release(style);
        stroke.offset = 0.0;
        let style = self::style(factory, &stroke, dashes);
        println!("    {}", look(open, style));
        release(style);
    }
    release(long);
    release(open);
    release(line);
}

fn walk(rect: Object, rounded: Object, round: Object) {
    for (name, geometry, distances) in [
        ("rectángulo", rect, [0.0, 30.0, 120.0, 9999.0]),
        ("redondeado", rounded, [0.0, 30.0, 120.0, 9999.0]),
        ("elipse", round, [0.0, 30.0, 120.0, 9999.0]),
    ] {
        let found = distances.map(|distance| {
            let (mut place, mut way) = ([0.0; 2], [0.0; 2]);
            unsafe {
                call!(geometry, 15, f32: distance, u64: 0, f32: TOLERANCE, *mut Point: &mut place,
                    *mut Point: &mut way => i32);
            }
            (short(place), short(way))
        });
        println!("por el {name}: {found:?}");
    }
}

/// The groups and the moved ones, and the interfaces of each thing.
fn objects(factory: Object, rect: Object) {
    let inner = rectangle(factory, [30.0, 30.0, 60.0, 60.0]);
    let group = |mode: u32| unsafe {
        make!(factory, 8, u32: mode, *const [u64; 2]: &[rect, inner], u32: 2)
    };
    let (odd, all) = (group(0), group(1));
    describe("grupo", odd);
    describe("grupo entero", all);
    println!(
        "  dentro: {} {}",
        contains(odd, 45.0, 45.0),
        contains(all, 45.0, 45.0)
    );
    let turn: Matrix = [0.0, 1.0, -1.0, 0.0, 200.0, 0.0];
    let turned = unsafe { make!(factory, 9, u64: rect, *const Matrix: &turn) };
    describe("girado", turned);
    println!(
        "  y estirado: {:?}",
        bounds(turned, Some(&[2.0, 0.0, 0.0, 1.0, 0.0, 0.0]))
    );
    let mut source = 0;
    unsafe { call!(turned, 17, *mut u64: &mut source => ()) };
    println!("  es de: {}", source == rect);
    release(source);
    let mut home = 0;
    unsafe { call!(rect, 3, *mut u64: &mut home => ()) };
    println!("fábrica: {}", home == factory);
    release(home);
    // Resource, shape, rectangle, ellipse, brush.
    let known = [0x2CD90691, 0x2CD906A1, 0x2CD906A2, 0x2CD906A4, 0x2CD906A8];
    let known = known.map(|number| ask(rect, &own_id(number)).map(release).is_ok());
    println!("es: {known:?}");
    for geometry in [turned, odd, all, inner] {
        release(geometry);
    }
}

fn mistakes(factory: Object) {
    unsafe {
        let path = make!(factory, 10);
        let mut value = 0.0_f32;
        let mut count = 0;
        println!(
            "sin abrir: {:#x} {:#x}",
            call!(path, 13, u64: 0, f32: TOLERANCE, *mut f32: &mut value => i32),
            call!(path, 19, *mut u32: &mut count => i32)
        );
        let sink = make!(path, 17);
        let mut again = 0;
        println!(
            "otra vez: {:#x}",
            call!(path, 17, *mut u64: &mut again => i32)
        );
        call!(sink, 5, Spot: Spot(0.0, 0.0), u32: FILLED => ());
        println!("a medias: {:#x}", call!(sink, 9 => i32));
        release(sink);
        release(path);
        let empty = make!(factory, 10);
        let sink = make!(empty, 17);
        println!("vacío: {:#x}", call!(sink, 9 => i32));
        println!("cerrado: {:#x}", call!(sink, 9 => i32));
        println!(
            "otra vez: {:#x}",
            call!(empty, 17, *mut u64: &mut again => i32)
        );
        println!("  mide {:?}", bounds(empty, None));
        release(sink);
        release(empty);
        let mut style = 0;
        let stroke = Stroke {
            start: 0,
            end: 0,
            dash: 0,
            join: 0,
            miter: 1.0,
            pattern: 1,
            offset: 0.0,
        };
        for (pattern, dashes) in [(1, &[1.0_f32][..]), (5, &[]), (5, &[1.0, -1.0])] {
            let stroke = Stroke { pattern, ..stroke };
            let status = call!(factory, 11, *const Stroke: &stroke, *const f32: dashes.as_ptr(),
                u32: dashes.len() as u32, *mut u64: &mut style => i32);
            println!("trazos raros: {status:#x}");
            if status >= 0 {
                release(style);
            }
        }
    }
}
