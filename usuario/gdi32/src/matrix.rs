//! From program coordinates to context ones: the world transform (`SetWorldTransform`) and, after
//! it, that of the `SetMapMode` modes.

use crate::context::screen_size;
use crate::objects::table;
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, Point, TRUE, fail};

/// A point with decimals.
pub type Spot = (f64, f64);

/// `XFORM`, with more precision: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Matrix {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Matrix {
    pub const SAME: Self = Self::scale(1.0, 1.0);

    pub const fn scale(x: f64, y: f64) -> Self {
        Self {
            a: x,
            b: 0.0,
            c: 0.0,
            d: y,
            e: 0.0,
            f: 0.0,
        }
    }

    pub const fn shift(x: f64, y: f64) -> Self {
        Self {
            e: x,
            f: y,
            ..Self::SAME
        }
    }

    /// A counterclockwise rotation, with the vertical axis pointing down.
    pub fn turn(degrees: f64) -> Self {
        let (sin, cos) = libm::sincos(degrees.to_radians());
        Self {
            a: cos,
            b: -sin,
            c: sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        }
    }

    /// First this one and then the other.
    pub fn then(&self, next: &Self) -> Self {
        Self {
            a: self.a * next.a + self.b * next.c,
            b: self.a * next.b + self.b * next.d,
            c: self.c * next.a + self.d * next.c,
            d: self.c * next.b + self.d * next.d,
            e: self.e * next.a + self.f * next.c + next.e,
            f: self.e * next.b + self.f * next.d + next.f,
        }
    }

    pub fn apply(&self, (x, y): Spot) -> Spot {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    pub fn point(&self, point: Point) -> Point {
        whole(self.apply((point.x as f64, point.y as f64)))
    }

    fn determinant(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    pub fn inverse(&self) -> Option<Self> {
        let whole = self.determinant();
        if whole == 0.0 || !whole.is_finite() {
            return None;
        }
        let (a, b) = (self.d / whole, -self.b / whole);
        let (c, d) = (-self.c / whole, self.a / whole);
        Some(Self {
            a,
            b,
            c,
            d,
            e: -(self.e * a + self.f * c),
            f: -(self.e * b + self.f * d),
        })
    }

    /// It neither rotates nor skews: a rectangle is still one.
    pub fn is_straight(&self) -> bool {
        self.b == 0.0 && self.c == 0.0
    }

    /// How much it enlarges, on average: for the width of the pens.
    pub fn growth(&self) -> f64 {
        libm::sqrt(libm::fabs(self.determinant()))
    }

    /// Without the part that moves.
    pub fn linear(&self) -> Self {
        Self {
            e: 0.0,
            f: 0.0,
            ..*self
        }
    }

    pub fn from_xform(values: [f32; 6]) -> Self {
        let [a, b, c, d, e, f] = values.map(f64::from);
        Self { a, b, c, d, e, f }
    }

    pub fn to_xform(self) -> [f32; 6] {
        [self.a, self.b, self.c, self.d, self.e, self.f].map(|value| value as f32)
    }
}

/// The nearest integer; halves, up.
pub fn round(value: f64) -> i32 {
    libm::floor(value + 0.5) as i32
}

pub fn whole((x, y): Spot) -> Point {
    Point {
        x: round(x),
        y: round(y),
    }
}

pub fn spot(point: Point) -> Spot {
    (point.x as f64, point.y as f64)
}

pub mod mode {
    pub const TEXT: i32 = 1;
    pub const LOW_METRIC: i32 = 2;
    pub const HIGH_METRIC: i32 = 3;
    pub const LOW_ENGLISH: i32 = 4;
    pub const HIGH_ENGLISH: i32 = 5;
    pub const TWIPS: i32 = 6;
    pub const ISOTROPIC: i32 = 7;
    pub const ANISOTROPIC: i32 = 8;
}

/// How big a page is.
#[derive(Clone, Copy)]
pub struct Device {
    pub pixels: (i32, i32),
    /// In tenths of a millimeter.
    pub tenths: (i64, i64),
}

/// The part of `State` that changes the coordinates.
#[derive(Clone)]
pub struct Mapping {
    pub mode: i32,
    pub window: Point,
    pub viewport: Point,
    pub window_extent: Point,
    pub viewport_extent: Point,
    pub world: Matrix,
    /// `GM_ADVANCED`.
    pub advanced: bool,
    /// What it draws on, if it is not the screen.
    pub device: Option<Device>,
    /// What places a metafile while it is played: it goes at the end.
    pub after: Option<Matrix>,
}

impl Default for Mapping {
    fn default() -> Self {
        let one = Point { x: 1, y: 1 };
        Self {
            mode: mode::TEXT,
            window: Point::default(),
            viewport: Point::default(),
            window_extent: one,
            viewport_extent: one,
            world: Matrix::SAME,
            advanced: false,
            device: None,
            after: None,
        }
    }
}

impl Mapping {
    /// How much it moves, if it does nothing else.
    pub fn plain(&self) -> Option<(i32, i32)> {
        let is_plain =
            self.mode == mode::TEXT && self.after.is_none() && self.world == Matrix::SAME;
        is_plain.then_some((
            self.viewport.x.wrapping_sub(self.window.x),
            self.viewport.y.wrapping_sub(self.window.y),
        ))
    }

    pub fn matrix(&self) -> Matrix {
        let (window, viewport) = (self.window_extent, self.viewport_extent);
        let scale = Matrix::scale(
            viewport.x as f64 / window.x as f64,
            viewport.y as f64 / window.y as f64,
        );
        let page = Matrix::shift(-self.window.x as f64, -self.window.y as f64)
            .then(&scale)
            .then(&Matrix::shift(
                self.viewport.x as f64,
                self.viewport.y as f64,
            ));
        let all = self.world.then(&page);
        match &self.after {
            Some(after) => all.then(after),
            None => all,
        }
    }

    fn set_mode(&mut self, mode: i32) -> bool {
        let ((width, height), (wide, high)) = match self.device {
            Some(device) => (device.pixels, device.tenths),
            None => {
                // Whole millimeters of the screen, at 96 dots per inch.
                let (width, height) = screen_size();
                let size = |pixels: i32| pixels as i64 * 254 / 960 * 10;
                ((width, height), (size(width), size(height)))
            }
        };
        // Units in a millimeter, as a fraction.
        let units = |up: i64, down: i64| Point {
            x: (wide * up / down / 10).max(1) as i32,
            y: (high * up / down / 10).max(1) as i32,
        };
        let whole = Point {
            x: width.max(1),
            y: -height.max(1),
        };
        (self.window_extent, self.viewport_extent) = match mode {
            mode::TEXT => (Point { x: 1, y: 1 }, Point { x: 1, y: 1 }),
            mode::LOW_METRIC | mode::ISOTROPIC => (units(10, 1), whole),
            mode::HIGH_METRIC => (units(100, 1), whole),
            mode::LOW_ENGLISH => (units(1000, 254), whole),
            mode::HIGH_ENGLISH => (units(10000, 254), whole),
            mode::TWIPS => (units(14400, 254), whole),
            mode::ANISOTROPIC => (self.window_extent, self.viewport_extent),
            _ => return false,
        };
        self.mode = mode;
        true
    }

    /// In `MM_ISOTROPIC` both scales are the smaller one.
    fn even(&mut self) {
        if self.mode != mode::ISOTROPIC {
            return;
        }
        let (window, viewport) = (self.window_extent, &mut self.viewport_extent);
        let part = |to: i32, from: i32| to.unsigned_abs() as f64 / from.unsigned_abs() as f64;
        let (x, y) = (part(viewport.x, window.x), part(viewport.y, window.y));
        let shrink = |extent: &mut i32, scale: f64, from: i32| {
            let size = round(scale * from.unsigned_abs() as f64).max(1);
            *extent = size * extent.signum();
        };
        if x > y {
            shrink(&mut viewport.x, y, window.x);
        } else if y > x {
            shrink(&mut viewport.y, x, window.y);
        }
    }

    fn allows_extents(&self) -> bool {
        matches!(self.mode, mode::ISOTROPIC | mode::ANISOTROPIC)
    }
}

/// Does something with the coordinates of a context, or gives zero if it is not one.
fn with(context: u64, action: impl FnOnce(&mut Mapping) -> i32) -> i32 {
    match table().context(context) {
        Some(context) => action(&mut context.state.mapping),
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMapMode(context: u64, mode: i32) -> i32 {
    crate::record::map_mode(context, mode);
    with(context, |mapping| {
        let old = mapping.mode;
        match mapping.set_mode(mode) {
            true => old,
            false => fail(INVALID_PARAMETER),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMapMode(context: u64) -> i32 {
    with(context, |mapping| mapping.mode)
}

const COMPATIBLE: i32 = 1;
const ADVANCED: i32 = 2;

#[unsafe(no_mangle)]
pub extern "system" fn SetGraphicsMode(context: u64, mode: i32) -> i32 {
    with(context, |mapping| {
        let old = COMPATIBLE + mapping.advanced as i32;
        match mode {
            ADVANCED => mapping.advanced = true,
            // It is not possible to go back with a transform set.
            COMPATIBLE if mapping.world == Matrix::SAME => mapping.advanced = false,
            _ => return fail(INVALID_PARAMETER),
        }
        old
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetGraphicsMode(context: u64) -> i32 {
    with(context, |mapping| COMPATIBLE + mapping.advanced as i32)
}

const IDENTITY: u32 = 1;
const LEFT_MULTIPLY: u32 = 2;
const RIGHT_MULTIPLY: u32 = 3;
const SET: u32 = 4;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ModifyWorldTransform(
    context: u64,
    change: *const [f32; 6],
    how: u32,
) -> Bool {
    let change = match how {
        IDENTITY => Matrix::SAME,
        _ if change.is_null() => return fail(INVALID_PARAMETER),
        // SAFETY: the caller guarantees it.
        _ => Matrix::from_xform(unsafe { change.read_unaligned() }),
    };
    let done = with(context, |mapping| {
        if !mapping.advanced {
            return FALSE;
        }
        let world = match how {
            IDENTITY | SET => change,
            LEFT_MULTIPLY => change.then(&mapping.world),
            RIGHT_MULTIPLY => mapping.world.then(&change),
            _ => return fail(INVALID_PARAMETER),
        };
        if world.inverse().is_none() {
            return fail(INVALID_PARAMETER);
        }
        mapping.world = world;
        TRUE
    });
    if done == TRUE {
        crate::record::world(context);
    }
    done
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWorldTransform(context: u64, change: *const [f32; 6]) -> Bool {
    unsafe { ModifyWorldTransform(context, change, SET) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWorldTransform(context: u64, target: *mut [f32; 6]) -> Bool {
    if target.is_null() {
        return fail(INVALID_PARAMETER);
    }
    with(context, |mapping| {
        // SAFETY: the caller guarantees it.
        unsafe { target.write_unaligned(mapping.world.to_xform()) };
        TRUE
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CombineTransform(
    target: *mut [f32; 6],
    first: *const [f32; 6],
    second: *const [f32; 6],
) -> Bool {
    if target.is_null() || first.is_null() || second.is_null() {
        return FALSE;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let (first, second) = (first.read_unaligned(), second.read_unaligned());
        let both = Matrix::from_xform(first).then(&Matrix::from_xform(second));
        target.write_unaligned(both.to_xform());
    }
    TRUE
}

/// `SetWindowExtEx` and `SetViewportExtEx`, with those that read and scale them.
macro_rules! extents {
    ($($set:ident, $get:ident, $scale:ident, $record:ident: $field:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $set(context: u64, x: i32, y: i32, old: *mut Point) -> Bool {
            let done = unsafe { change_extent(context, |m| &mut m.$field, |_| Some((x, y)), old) };
            if done == TRUE {
                crate::record::$record(context);
            }
            done
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $get(context: u64, target: *mut Point) -> Bool {
            if target.is_null() {
                return fail(INVALID_PARAMETER);
            }
            with(context, |mapping| {
                // SAFETY: the caller guarantees it.
                unsafe { target.write_unaligned(mapping.$field) };
                TRUE
            })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $scale(
            context: u64,
            x: i32,
            x_divisor: i32,
            y: i32,
            y_divisor: i32,
            old: *mut Point,
        ) -> Bool {
            let scaled = |old: Point| {
                let part = |size: i32, up: i32, down: i32| {
                    (size as i64 * up as i64).checked_div(down as i64).map(|size| size as i32)
                };
                Some((part(old.x, x, x_divisor)?, part(old.y, y, y_divisor)?))
            };
            let done = unsafe { change_extent(context, |m| &mut m.$field, scaled, old) };
            if done == TRUE {
                crate::record::$record(context);
            }
            done
        }
    )* };
}

unsafe fn change_extent(
    context: u64,
    field: impl Fn(&mut Mapping) -> &mut Point,
    change: impl Fn(Point) -> Option<(i32, i32)>,
    old: *mut Point,
) -> Bool {
    with(context, |mapping| {
        let is_free = mapping.allows_extents();
        let extent = field(mapping);
        if !old.is_null() {
            // SAFETY: the caller guarantees it.
            unsafe { old.write_unaligned(*extent) };
        }
        // In the other modes it succeeds, but changes nothing.
        if !is_free {
            return TRUE;
        }
        match change(*extent) {
            Some((x, y)) if x != 0 && y != 0 => *extent = Point { x, y },
            _ => return fail(INVALID_PARAMETER),
        }
        mapping.even();
        TRUE
    })
}

extents! {
    SetWindowExtEx, GetWindowExtEx, ScaleWindowExtEx, window_extent: window_extent;
    SetViewportExtEx, GetViewportExtEx, ScaleViewportExtEx, viewport_extent: viewport_extent;
}

/// Converts points between program coordinates and context ones.
unsafe fn convert(context: u64, points: *mut Point, count: i32, back: bool) -> Bool {
    let Some(mapping) = table().context(context).map(|c| c.state.mapping.clone()) else {
        return fail(INVALID_HANDLE);
    };
    let matrix = match back {
        true => match mapping.matrix().inverse() {
            Some(matrix) => matrix,
            None => return FALSE,
        },
        false => mapping.matrix(),
    };
    for index in 0..count.max(0) as usize {
        // SAFETY: the caller guarantees that there are `count`.
        let point = unsafe { &mut *points.add(index) };
        *point = match mapping.plain() {
            Some((x, y)) if back => Point {
                x: point.x.wrapping_sub(x),
                y: point.y.wrapping_sub(y),
            },
            Some((x, y)) => Point {
                x: point.x.wrapping_add(x),
                y: point.y.wrapping_add(y),
            },
            None => matrix.point(*point),
        };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LPtoDP(context: u64, points: *mut Point, count: i32) -> Bool {
    unsafe { convert(context, points, count, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DPtoLP(context: u64, points: *mut Point, count: i32) -> Bool {
    unsafe { convert(context, points, count, true) }
}
