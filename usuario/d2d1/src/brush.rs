//! Brushes (`ID2D1Brush`): of one color, of an image or with blended colors.

use crate::bitmap::{Bitmap, Surface};
use crate::error::WRONG_STATE;
use crate::image::{self, Image, Scene};
use crate::maths::{from_light, to_light};
use crate::object::{Object, Table, query};
use crate::owned::Owned;
use crate::types::{
    BITMAP_BRUSH, BITMAP_BRUSH_1, BRUSH, BrushProperties, Color, IMAGE_BRUSH, LINEAR, Matrix,
    Point, RADIAL, RESOURCE, Rect, SAME, SOLID, STOPS, STOPS_1, transform,
};
use crate::{E_INVALIDARG, S_OK, extend, give};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use tiny_skia::{
    FilterQuality, GradientStop, LinearGradient, Pattern, Pixmap, RadialGradient, Shader,
    SpreadMode, Transform,
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LinearProperties {
    pub start: Point,
    pub end: Point,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RadialProperties {
    pub center: Point,
    pub offset: Point,
    pub x: f32,
    pub y: f32,
}

/// What is done outside the image horizontally and vertically, and when enlarging it.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct BitmapProperties {
    x: u32,
    y: u32,
    /// `D2D1_INTERPOLATION_MODE`.
    how: u32,
}

/// `D2D1_IMAGE_BRUSH_PROPERTIES`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ImageProperties {
    /// The piece that is used.
    part: Rect,
    how: BitmapProperties,
}

#[derive(Clone)]
enum Kind {
    Solid(Color),
    Bitmap(Owned, BitmapProperties),
    Image(Owned, ImageProperties),
    Linear(LinearProperties, Owned),
    Radial(RadialProperties, Owned),
}

#[derive(Clone)]
struct State {
    opacity: f32,
    matrix: Matrix,
    kind: Kind,
}

pub struct Data {
    factory: Owned,
    state: Lock<State>,
}

type Brush = Object<Data>;

const COMMON: [*const (); 8] = [
    query_brush as *const (),
    Brush::add_reference as *const (),
    Brush::release as *const (),
    factory as *const (),
    set_opacity as *const (),
    set_matrix as *const (),
    opacity as *const (),
    matrix as *const (),
];

static SOLID_TABLE: Table<10> = extend(COMMON, [set_color as *const (), color as *const ()]);
static BITMAP_TABLE: Table<18> = extend(
    COMMON,
    [
        set_extend_x as *const (),
        set_extend_y as *const (),
        set_smooth as *const (),
        set_bitmap as *const (),
        extend_x as *const (),
        extend_y as *const (),
        smooth as *const (),
        bitmap as *const (),
        // ID2D1BitmapBrush1
        set_how as *const (),
        how as *const (),
    ],
);
static IMAGE_TABLE: Table<18> = extend(
    COMMON,
    [
        set_bitmap as *const (),
        set_extend_x as *const (),
        set_extend_y as *const (),
        set_how as *const (),
        set_part as *const (),
        bitmap as *const (),
        extend_x as *const (),
        extend_y as *const (),
        how as *const (),
        part as *const (),
    ],
);
static LINEAR_TABLE: Table<13> = extend(
    COMMON,
    [
        set_start as *const (),
        set_end as *const (),
        start as *const (),
        end as *const (),
        stops as *const (),
    ],
);
static RADIAL_TABLE: Table<17> = extend(
    COMMON,
    [
        set_center as *const (),
        set_offset as *const (),
        set_x as *const (),
        set_y as *const (),
        center as *const (),
        offset as *const (),
        radius_x as *const (),
        radius_y as *const (),
        stops as *const (),
    ],
);

unsafe fn made<const N: usize>(
    table: &'static Table<N>,
    factory: &Owned,
    properties: *const BrushProperties,
    kind: Kind,
) -> u64 {
    // SAFETY: the caller guarantees it.
    let given = unsafe { properties.as_ref() };
    let state = State {
        opacity: given.map_or(1.0, |given| given.opacity),
        matrix: given.map_or(SAME, |given| given.matrix),
        kind,
    };
    let data = Data {
        factory: factory.clone(),
        state: Lock::new(state),
    };
    Brush::create(table, data)
}

pub unsafe fn new_solid(factory: &Owned, color: Color, properties: *const BrushProperties) -> u64 {
    unsafe { made(&SOLID_TABLE, factory, properties, Kind::Solid(color)) }
}

pub unsafe fn new_bitmap(
    factory: &Owned,
    bitmap: Owned,
    own: Option<&BitmapProperties>,
    properties: *const BrushProperties,
) -> u64 {
    // If nothing is said, the pixels are blended.
    let own = own.copied().unwrap_or(BitmapProperties {
        how: 1,
        ..Default::default()
    });
    let kind = Kind::Bitmap(bitmap, own);
    unsafe { made(&BITMAP_TABLE, factory, properties, kind) }
}

pub unsafe fn new_linear(
    factory: &Owned,
    own: &LinearProperties,
    stops: Owned,
    properties: *const BrushProperties,
) -> u64 {
    let kind = Kind::Linear(*own, stops);
    unsafe { made(&LINEAR_TABLE, factory, properties, kind) }
}

pub unsafe fn new_radial(
    factory: &Owned,
    own: &RadialProperties,
    stops: Owned,
    properties: *const BrushProperties,
) -> u64 {
    let kind = Kind::Radial(*own, stops);
    unsafe { made(&RADIAL_TABLE, factory, properties, kind) }
}

pub unsafe fn new_image(
    factory: &Owned,
    image: Owned,
    own: &ImageProperties,
    properties: *const BrushProperties,
) -> u64 {
    let kind = Kind::Image(image, *own);
    unsafe { made(&IMAGE_TABLE, factory, properties, kind) }
}

/// Another brush like this one is now.
pub unsafe fn copy(brush: &Owned) -> Owned {
    if brush.0 == 0 {
        return Owned(0);
    }
    // SAFETY: the caller guarantees it.
    let own = unsafe { &Brush::at(brush.0).data };
    let state = own.state.lock().clone();
    let factory = own.factory.clone();
    let data = |state| Data {
        factory,
        state: Lock::new(state),
    };
    Owned(match state.kind {
        Kind::Solid(_) => Brush::create(&SOLID_TABLE, data(state)),
        Kind::Bitmap(..) => Brush::create(&BITMAP_TABLE, data(state)),
        Kind::Image(..) => Brush::create(&IMAGE_TABLE, data(state)),
        Kind::Linear(..) => Brush::create(&LINEAR_TABLE, data(state)),
        Kind::Radial(..) => Brush::create(&RADIAL_TABLE, data(state)),
    })
}

/// A color for `tiny-skia`, with red and blue swapped.
pub fn swapped([red, green, blue, alpha]: Color, opacity: f32) -> tiny_skia::Color {
    let limit = |part: f32| if part > 0.0 { part.min(1.0) } else { 0.0 };
    let alpha = limit(alpha) * limit(opacity);
    tiny_skia::Color::from_rgba(limit(blue), limit(green), limit(red), alpha)
        .unwrap_or(tiny_skia::Color::TRANSPARENT)
}

fn spread(mode: u32) -> SpreadMode {
    match mode {
        1 => SpreadMode::Repeat,
        2 => SpreadMode::Reflect,
        _ => SpreadMode::Pad,
    }
}

/// The last of `D2D1_INTERPOLATION_MODE`: the high-quality cubic one.
pub const BEST: u32 = 5;

pub fn quality(how: u32) -> FilterQuality {
    match how {
        0 => FilterQuality::Nearest,
        2 | BEST => FilterQuality::Bicubic,
        _ => FilterQuality::Bilinear,
    }
}

/// Draws with a brush. `place` goes from the program's units to the pixels of the place being drawn
/// on, which measures `size`, with `scale` pixels per unit; `own` is that place, which cannot be
/// used at the same time.
pub unsafe fn with_shader(
    brush: u64,
    place: Transform,
    size: (u32, u32),
    scale: [f32; 2],
    own: &Surface,
    draw: impl FnOnce(Shader),
) -> i32 {
    if brush == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    let state = unsafe { Brush::at(brush) }.data.state.lock().clone();
    let place = transform(&state.matrix).post_concat(place);
    let nothing = || Shader::SolidColor(tiny_skia::Color::TRANSPARENT);
    match &state.kind {
        Kind::Solid(color) => draw(Shader::SolidColor(swapped(*color, state.opacity))),
        Kind::Linear(line, stops) => {
            let stops = unsafe { &Stops::at(stops.0).data };
            let points = [line.start, line.end].map(|p| tiny_skia::Point::from_xy(p.x, p.y));
            let all = stops.colors(state.opacity);
            let last = all[all.len() - 1];
            let mode = spread(stops.extend);
            // If it goes nowhere, everything falls after the end.
            let is_point = line.start == line.end;
            draw(match is_point {
                true => Shader::SolidColor(stops.last(state.opacity)),
                false => LinearGradient::new(
                    points[0],
                    points[1],
                    if all.len() == 1 {
                        alloc::vec![last]
                    } else {
                        all
                    },
                    mode,
                    place,
                )
                .unwrap_or_else(nothing),
            });
        }
        Kind::Radial(round, stops) => {
            let stops = unsafe { &Stops::at(stops.0).data };
            // In a circle of radius one.
            let place =
                Transform::from_row(round.x, 0.0, 0.0, round.y, round.center.x, round.center.y)
                    .post_concat(place);
            let mut from = (round.offset.x / round.x, round.offset.y / round.y);
            let away = libm::hypotf(from.0, from.1);
            if away > 0.999 {
                // From outside the circle there are no colors to give: it is left at the edge.
                from = (from.0 * 0.999 / away, from.1 * 0.999 / away);
            }
            draw(
                RadialGradient::new(
                    tiny_skia::Point::from_xy(from.0, from.1),
                    tiny_skia::Point::from_xy(0.0, 0.0),
                    1.0,
                    stops.colors(state.opacity),
                    spread(stops.extend),
                    place,
                )
                .unwrap_or_else(|| Shader::SolidColor(stops.last(state.opacity))),
            );
        }
        Kind::Bitmap(bitmap, how) => {
            if bitmap.0 == 0 {
                draw(nothing());
                return S_OK;
            }
            let bitmap = unsafe { &Bitmap::at(bitmap.0).data };
            if Arc::ptr_eq(&bitmap.pixels, own) {
                return WRONG_STATE;
            }
            bitmap.refresh();
            let [x, y] = bitmap.dpi.map(|dpi| 96.0 / dpi);
            let place = Transform::from_scale(x, y).post_concat(place);
            let pixels = bitmap.pixels.lock();
            spread_out(&pixels, how, place, size, state.opacity, draw);
        }
        Kind::Image(image, how) => {
            // SAFETY: the brush keeps it alive.
            let Some(image) = (unsafe { Image::of(image.0) }) else {
                draw(nothing());
                return S_OK;
            };
            if matches!(image, Image::Bitmap(bitmap) if Arc::ptr_eq(&bitmap.pixels, own)) {
                return WRONG_STATE;
            }
            let scene = Scene::new(scale);
            let part = how.part.limited();
            let [x, y] = scale;
            let cells = image::outer(&Rect {
                left: part.left * x,
                top: part.top * y,
                right: part.right * x,
                bottom: part.bottom * y,
            });
            let made = match image.render(cells, &scene) {
                Ok(made) => made,
                Err(status) => return status,
            };
            let Some(pixels) = made.to_pixmap() else {
                draw(nothing());
                return S_OK;
            };
            // The corner of the piece is the start of the brush.
            let place = Transform::from_translate(cells.left as f32, cells.top as f32)
                .post_scale(1.0 / x, 1.0 / y)
                .post_translate(-part.left, -part.top)
                .post_concat(place);
            spread_out(&pixels, &how.how, place, size, state.opacity, draw);
        }
    }
    S_OK
}

/// Draws with an image that repeats, is mirrored or stays at the edge.
fn spread_out(
    pixels: &Pixmap,
    how: &BitmapProperties,
    place: Transform,
    size: (u32, u32),
    opacity: f32,
    draw: impl FnOnce(Shader),
) {
    let opacity = opacity.clamp(0.0, 1.0);
    if how.x == how.y {
        draw(Pattern::new(
            pixels.as_ref(),
            spread(how.x),
            quality(how.how),
            opacity,
            place,
        ));
        return;
    }
    // `tiny-skia` does the same horizontally and vertically: this is given to it already repeated.
    match lay(pixels, how, place, size) {
        Some(laid) => draw(Pattern::new(
            laid.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Nearest,
            opacity,
            Transform::identity(),
        )),
        None => draw(Shader::SolidColor(tiny_skia::Color::TRANSPARENT)),
    }
}

/// An image spread over the whole place being drawn on.
fn lay(
    pixels: &Pixmap,
    how: &BitmapProperties,
    place: Transform,
    (width, height): (u32, u32),
) -> Option<Pixmap> {
    let back = place.invert()?;
    let mut laid = Pixmap::new(width, height)?;
    let wrap = |at: i32, count: i32, mode: u32| match mode {
        1 => at.rem_euclid(count),
        2 => {
            let at = at.rem_euclid(count * 2);
            at.min(count * 2 - 1 - at)
        }
        _ => at.clamp(0, count - 1),
    };
    let (columns, rows) = (pixels.width() as i32, pixels.height() as i32);
    let pixel = |x: i32, y: i32| {
        let (x, y) = (wrap(x, columns, how.x), wrap(y, rows, how.y));
        let start = (y * columns + x) as usize * 4;
        &pixels.data()[start..start + 4]
    };
    for (at, target) in laid
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (x, y) = (at as u32 % width, at as u32 / width);
        let mut spot = tiny_skia::Point::from_xy(x as f32 + 0.5, y as f32 + 0.5);
        back.map_point(&mut spot);
        if how.how == 0 {
            let (x, y) = (libm::floorf(spot.x) as i32, libm::floorf(spot.y) as i32);
            target.copy_from_slice(pixel(x, y));
            continue;
        }
        let (left, top) = (libm::floorf(spot.x - 0.5), libm::floorf(spot.y - 0.5));
        let (right, down) = (spot.x - 0.5 - left, spot.y - 0.5 - top);
        let (left, top) = (left as i32, top as i32);
        for (part, target) in target.iter_mut().enumerate() {
            let at = |x: i32, y: i32| pixel(left + x, top + y)[part] as f32;
            let above = at(0, 0) * (1.0 - right) + at(1, 0) * right;
            let below = at(0, 1) * (1.0 - right) + at(1, 1) * right;
            *target = (above * (1.0 - down) + below * down + 0.5) as u8;
        }
    }
    Some(laid)
}

// --- Common parts ---

unsafe fn state<T>(this: u64, make: impl FnOnce(&mut State) -> T) -> T {
    // SAFETY: the caller guarantees it.
    make(&mut unsafe { Brush::at(this) }.data.state.lock())
}

/// Does it paint with an image?
pub unsafe fn is_bitmap(brush: u64) -> bool {
    unsafe { brush != 0 && state(brush, |state| matches!(state.kind, Kind::Bitmap(..))) }
}

unsafe extern "system" fn query_brush(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let own = state(this, |state| match state.kind {
            Kind::Solid(_) => SOLID,
            Kind::Bitmap(..) => BITMAP_BRUSH,
            Kind::Image(..) => IMAGE_BRUSH,
            Kind::Linear(..) => LINEAR,
            Kind::Radial(..) => RADIAL,
        });
        let new = if own == BITMAP_BRUSH {
            BITMAP_BRUSH_1
        } else {
            own
        };
        query(this, id, target, &[RESOURCE, BRUSH, own, new])
    }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Brush::at(this).data.factory, target) }
}

unsafe extern "system" fn set_opacity(this: u64, opacity: f32) {
    unsafe { state(this, |state| state.opacity = opacity) }
}

unsafe extern "system" fn set_matrix(this: u64, matrix: *const Matrix) {
    unsafe { state(this, |state| state.matrix = *matrix) }
}

unsafe extern "system" fn opacity(this: u64) -> f32 {
    unsafe { state(this, |state| state.opacity) }
}

unsafe extern "system" fn matrix(this: u64, target: *mut Matrix) {
    unsafe { *target = state(this, |state| state.matrix) }
}

// --- Of one color ---

unsafe extern "system" fn set_color(this: u64, color: *const Color) {
    unsafe { state(this, |state| state.kind = Kind::Solid(*color)) }
}

unsafe extern "system" fn color(this: u64, target: *mut Color) -> *mut Color {
    unsafe {
        if let Kind::Solid(color) = state(this, |state| state.kind.clone()) {
            *target = color;
        }
    }
    target
}

// --- Of an image ---

unsafe fn with_bitmap<T: Default>(
    this: u64,
    make: impl FnOnce(&mut Owned, &mut BitmapProperties) -> T,
) -> T {
    unsafe {
        state(this, |state| match &mut state.kind {
            Kind::Bitmap(bitmap, how) => make(bitmap, how),
            Kind::Image(image, own) => make(image, &mut own.how),
            _ => T::default(),
        })
    }
}

unsafe extern "system" fn set_extend_x(this: u64, mode: u32) {
    unsafe { with_bitmap(this, |_, how| how.x = mode) }
}

unsafe extern "system" fn set_extend_y(this: u64, mode: u32) {
    unsafe { with_bitmap(this, |_, how| how.y = mode) }
}

unsafe extern "system" fn set_smooth(this: u64, mode: u32) {
    unsafe { with_bitmap(this, |_, how| how.how = mode) }
}

unsafe extern "system" fn set_bitmap(this: u64, bitmap: u64) {
    unsafe {
        let bitmap = Owned::new(bitmap);
        // The previous one is released once outside the lock.
        drop(with_bitmap(this, |own, _| {
            Some(core::mem::replace(own, bitmap))
        }));
    }
}

unsafe extern "system" fn extend_x(this: u64) -> u32 {
    unsafe { with_bitmap(this, |_, how| how.x) }
}

unsafe extern "system" fn extend_y(this: u64) -> u32 {
    unsafe { with_bitmap(this, |_, how| how.y) }
}

unsafe extern "system" fn smooth(this: u64) -> u32 {
    // Of the old ones there are only two: without smoothing or smoothed.
    unsafe { with_bitmap(this, |_, how| how.how.min(1)) }
}

unsafe extern "system" fn set_how(this: u64, mode: u32) {
    unsafe { with_bitmap(this, |_, how| how.how = mode) }
}

unsafe extern "system" fn how(this: u64) -> u32 {
    unsafe { with_bitmap(this, |_, how| how.how) }
}

unsafe extern "system" fn set_part(this: u64, part: *const Rect) {
    unsafe {
        state(this, |state| {
            if let Kind::Image(_, own) = &mut state.kind {
                own.part = *part;
            }
        });
    }
}

unsafe extern "system" fn part(this: u64, target: *mut Rect) {
    unsafe {
        state(this, |state| {
            if let Kind::Image(_, own) = &state.kind {
                *target = own.part;
            }
        });
    }
}

unsafe extern "system" fn bitmap(this: u64, target: *mut u64) {
    unsafe { with_bitmap(this, |bitmap, _| give(bitmap, target)) }
}

// --- With blended colors ---

unsafe fn with_line<T: Default>(this: u64, make: impl FnOnce(&mut LinearProperties) -> T) -> T {
    unsafe {
        state(this, |state| match &mut state.kind {
            Kind::Linear(line, _) => make(line),
            _ => T::default(),
        })
    }
}

unsafe fn with_round<T: Default>(this: u64, make: impl FnOnce(&mut RadialProperties) -> T) -> T {
    unsafe {
        state(this, |state| match &mut state.kind {
            Kind::Radial(round, _) => make(round),
            _ => T::default(),
        })
    }
}

unsafe extern "system" fn set_start(this: u64, point: Point) {
    unsafe { with_line(this, |line| line.start = point) }
}

unsafe extern "system" fn set_end(this: u64, point: Point) {
    unsafe { with_line(this, |line| line.end = point) }
}

unsafe extern "system" fn start(this: u64, target: *mut Point) -> *mut Point {
    unsafe { *target = with_line(this, |line| line.start) };
    target
}

unsafe extern "system" fn end(this: u64, target: *mut Point) -> *mut Point {
    unsafe { *target = with_line(this, |line| line.end) };
    target
}

unsafe extern "system" fn set_center(this: u64, point: Point) {
    unsafe { with_round(this, |round| round.center = point) }
}

unsafe extern "system" fn set_offset(this: u64, point: Point) {
    unsafe { with_round(this, |round| round.offset = point) }
}

unsafe extern "system" fn set_x(this: u64, x: f32) {
    unsafe { with_round(this, |round| round.x = x) }
}

unsafe extern "system" fn set_y(this: u64, y: f32) {
    unsafe { with_round(this, |round| round.y = y) }
}

unsafe extern "system" fn center(this: u64, target: *mut Point) -> *mut Point {
    unsafe { *target = with_round(this, |round| round.center) };
    target
}

unsafe extern "system" fn offset(this: u64, target: *mut Point) -> *mut Point {
    unsafe { *target = with_round(this, |round| round.offset) };
    target
}

unsafe extern "system" fn radius_x(this: u64) -> f32 {
    unsafe { with_round(this, |round| round.x) }
}

unsafe extern "system" fn radius_y(this: u64) -> f32 {
    unsafe { with_round(this, |round| round.y) }
}

unsafe extern "system" fn stops(this: u64, target: *mut u64) {
    unsafe {
        state(this, |state| match &state.kind {
            Kind::Linear(_, stops) | Kind::Radial(_, stops) => give(stops, target),
            _ => {}
        });
    }
}

/// `D2D1_GRADIENT_STOP`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Stop {
    pub position: f32,
    pub color: Color,
}

/// Which colors they are blended in and which ones they are converted to afterwards
/// (`D2D1_COLOR_SPACE`).
#[derive(Clone, Copy)]
pub struct Mixing {
    /// 1 if it was requested, with the old function, that they be blended by the light they give:
    /// the colors come in as usual and go out as usual.
    pub by_light: u32,
    pub before: u32,
    pub after: u32,
    pub precision: u32,
    /// Whether they are blended already multiplied by their opacity.
    pub is_multiplied: u32,
}

impl Mixing {
    const PLAIN: u32 = 1;
    const LINEAR: u32 = 2;

    /// What can be requested with the old function.
    pub const fn old(gamma: u32) -> Self {
        Self {
            by_light: gamma,
            before: Self::PLAIN,
            after: Self::PLAIN,
            precision: 1,
            is_multiplied: 0,
        }
    }
}

pub struct StopData {
    factory: Owned,
    all: Vec<Stop>,
    extend: u32,
    mixing: Mixing,
}

type Stops = Object<StopData>;

static STOPS_TABLE: Table<13> = Table([
    query_stops as *const (),
    Stops::add_reference as *const (),
    Stops::release as *const (),
    stops_factory as *const (),
    stop_count as *const (),
    get_stops as *const (),
    gamma as *const (),
    stops_extend as *const (),
    // ID2D1GradientStopCollection1
    get_stops as *const (),
    space_before as *const (),
    space_after as *const (),
    precision as *const (),
    multiplied as *const (),
]);

pub unsafe fn new_stops(
    factory: &Owned,
    stops: *const Stop,
    count: u32,
    mixing: Mixing,
    extend: u32,
    target: *mut u64,
) -> i32 {
    if stops.is_null() || count == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let all = core::slice::from_raw_parts(stops, count as usize).to_vec();
        let data = StopData {
            factory: factory.clone(),
            all,
            extend,
            mixing,
        };
        *target = Stops::create(&STOPS_TABLE, data);
    }
    S_OK
}

impl StopData {
    fn sorted(&self) -> Vec<Stop> {
        let mut all = self.all.clone();
        all.sort_by(|a, b| a.position.total_cmp(&b.position));
        all
    }

    /// How a color ends up after blending it.
    fn finished(&self, [red, green, blue, alpha]: Color) -> Color {
        let Mixing { before, after, .. } = self.mixing;
        let change = match (before, after) {
            (Mixing::PLAIN, Mixing::LINEAR) => to_light,
            (Mixing::LINEAR, Mixing::PLAIN) => from_light,
            _ => return [red, green, blue, alpha],
        };
        [change(red), change(green), change(blue), alpha]
    }

    fn last(&self, opacity: f32) -> tiny_skia::Color {
        let all = self.sorted();
        swapped(self.finished(all[all.len() - 1].color), opacity)
    }

    /// A color between two.
    fn between(&self, from: Color, to: Color, t: f32) -> Color {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let alpha = mix(from[3], to[3]);
        let part = |at: usize| {
            let (a, b) = (from[at], to[at]);
            if self.mixing.by_light == 1 {
                return from_light(mix(to_light(a), to_light(b)));
            }
            if self.mixing.is_multiplied == 0 {
                return mix(a, b);
            }
            match alpha > 0.0 {
                true => mix(a * from[3], b * to[3]) / alpha,
                false => 0.0,
            }
        };
        [part(0), part(1), part(2), alpha]
    }

    fn colors(&self, opacity: f32) -> Vec<GradientStop> {
        const PARTS: usize = 16;
        let Mixing {
            by_light,
            before,
            after,
            ..
        } = self.mixing;
        let all = self.sorted();
        let mut stops = Vec::new();
        for (at, stop) in all.iter().enumerate() {
            let one = |position: f32, color: Color| {
                let color = swapped(self.finished(color), opacity);
                GradientStop::new(position.clamp(0.0, 1.0), color)
            };
            stops.push(one(stop.position, stop.color));
            let Some(next) = all.get(at + 1) else {
                continue;
            };
            let is_plain = by_light != 1
                && before == after
                && (self.mixing.is_multiplied == 0 || stop.color[3] == next.color[3]);
            if is_plain {
                continue;
            }
            // If the calculation is not linear, a few in between are computed.
            for part in 1..PARTS {
                // Closer together near the ends, which is where it is least linear.
                let t = part as f32 / PARTS as f32;
                let t = t * t * (3.0 - 2.0 * t);
                let position = stop.position + (next.position - stop.position) * t;
                stops.push(one(position, self.between(stop.color, next.color, t)));
            }
        }
        stops
    }
}

unsafe extern "system" fn query_stops(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, STOPS, STOPS_1]) }
}

unsafe extern "system" fn stops_factory(this: u64, target: *mut u64) {
    unsafe { give(&Stops::at(this).data.factory, target) }
}

unsafe extern "system" fn stop_count(this: u64) -> u32 {
    unsafe { Stops::at(this) }.data.all.len() as u32
}

unsafe extern "system" fn get_stops(this: u64, target: *mut Stop, count: u32) {
    unsafe {
        let all = &Stops::at(this).data.all;
        for (at, stop) in all.iter().take(count as usize).enumerate() {
            target.add(at).write(*stop);
        }
    }
}

unsafe fn mixing(this: u64) -> Mixing {
    // SAFETY: the caller guarantees it.
    unsafe { Stops::at(this) }.data.mixing
}

unsafe extern "system" fn gamma(this: u64) -> u32 {
    unsafe { mixing(this) }.by_light
}

unsafe extern "system" fn stops_extend(this: u64) -> u32 {
    unsafe { Stops::at(this) }.data.extend
}

unsafe extern "system" fn space_before(this: u64) -> u32 {
    unsafe { mixing(this) }.before
}

unsafe extern "system" fn space_after(this: u64) -> u32 {
    unsafe { mixing(this) }.after
}

unsafe extern "system" fn precision(this: u64) -> u32 {
    unsafe { mixing(this) }.precision
}

unsafe extern "system" fn multiplied(this: u64) -> u32 {
    unsafe { mixing(this) }.is_multiplied
}
