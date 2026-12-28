//! Paths: lines and curves that are stored to be filled or stroked with the pen together.

use crate::matrix::{Matrix, Spot, spot, whole};
use crate::objects::{Pen, Table, table};
use crate::region::Region;
use crate::stroke::Stroke;
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, Point, TRUE, fail};
use alloc::vec::Vec;
use comun::window::Rect;

const CLOSE: u8 = 1;
const LINE: u8 = 2;
const BEZIER: u8 = 4;
const MOVE: u8 = 6;

/// With the types of `GetPath`. Curves go in groups of three points.
#[derive(Clone, Default)]
pub struct Path {
    pub points: Vec<(Spot, u8)>,
}

/// A figure already without curves, and whether it is closed.
pub struct Line {
    pub points: Vec<Spot>,
    pub closed: bool,
}

/// Curves are split into straight lines so short that it is not noticeable.
pub fn bezier(line: &mut Vec<Spot>, [a, b, c, d]: [Spot; 4]) {
    const TOLERANCE: f64 = 0.1;
    let away = |a: f64, b: f64, c: f64| libm::fabs(a - 2.0 * b + c);
    let bend =
        (away(a.0, b.0, c.0) + away(a.1, b.1, c.1)).max(away(b.0, c.0, d.0) + away(b.1, c.1, d.1));
    let parts = libm::ceil(libm::sqrt(bend / TOLERANCE)).clamp(1.0, 500.0) as i32;
    for part in 1..parts {
        let t = part as f64 / parts as f64;
        let mix = |a: f64, b: f64, c: f64, d: f64| {
            let u = 1.0 - t;
            u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
        };
        line.push((mix(a.0, b.0, c.0, d.0), mix(a.1, b.1, c.1, d.1)));
    }
    line.push(d);
}

impl Path {
    pub fn start(&mut self, at: Spot) {
        // Two in a row: the last one counts.
        if let Some(last) = self.points.last_mut()
            && last.1 == MOVE
        {
            last.0 = at;
            return;
        }
        self.points.push((at, MOVE));
    }

    pub fn line(&mut self, to: Spot) {
        self.points.push((to, LINE));
    }

    pub fn curve(&mut self, points: [Spot; 3]) {
        self.points.extend(points.map(|point| (point, BEZIER)));
    }

    /// Joins the last point with the first one of its figure.
    pub fn close(&mut self) {
        if let Some(last) = self.points.last_mut()
            && last.1 != MOVE
        {
            last.1 |= CLOSE;
        }
    }

    /// Joins all the points.
    pub fn lines(points: impl IntoIterator<Item = Spot>, closed: bool) -> Self {
        let mut path = Self::default();
        for (index, point) in points.into_iter().enumerate() {
            match index {
                0 => path.start(point),
                _ => path.line(point),
            }
        }
        if closed {
            path.close();
        }
        path
    }

    /// An arc of the ellipse that fills `area`, counterclockwise if `sweep` is positive. The
    /// angles, in radians.
    pub fn arc(&mut self, area: &Rect, start: f64, sweep: f64, joined: bool) {
        use core::f64::consts::FRAC_PI_2;
        let (rx, ry) = (area.width() as f64 / 2.0, area.height() as f64 / 2.0);
        let (x, y) = (area.left as f64 + rx, area.top as f64 + ry);
        let at = |angle: f64, out: f64| {
            // `out` moves away along the tangent.
            let (sin, cos) = libm::sincos(angle);
            (x + rx * (cos - out * sin), y - ry * (sin + out * cos))
        };
        let parts = libm::ceil(libm::fabs(sweep) / FRAC_PI_2 - 1e-9).max(1.0);
        let step = sweep / parts;
        let out = 4.0 / 3.0 * libm::tan(step / 4.0);
        match joined {
            true => self.line(at(start, 0.0)),
            false => self.start(at(start, 0.0)),
        }
        for part in 0..parts as i32 {
            let (from, to) = (start + step * part as f64, start + step * (part + 1) as f64);
            self.curve([at(from, out), at(to, -out), at(to, 0.0)]);
        }
    }

    pub fn ellipse(area: &Rect) -> Self {
        let mut path = Self::default();
        path.arc(area, 0.0, core::f64::consts::TAU, false);
        path.close();
        path
    }

    pub fn rectangle(area: &Rect) -> Self {
        let at = |x: i32, y: i32| (x as f64, y as f64);
        // It starts at the top right and goes counterclockwise.
        let corners = [
            at(area.right, area.top),
            at(area.left, area.top),
            at(area.left, area.bottom),
            at(area.right, area.bottom),
        ];
        Self::lines(corners, true)
    }

    pub fn rounded(area: &Rect, width: i32, height: i32) -> Self {
        use core::f64::consts::{FRAC_PI_2, PI};
        let width = width.abs().min(area.width());
        let height = height.abs().min(area.height());
        if width == 0 || height == 0 {
            return Self::rectangle(area);
        }
        let corner = |x: i32, y: i32| Rect::sized(x, y, width, height);
        let (right, bottom) = (area.right - width, area.bottom - height);
        let corners = [
            (corner(right, area.top), 0.0),
            (corner(area.left, area.top), FRAC_PI_2),
            (corner(area.left, bottom), PI),
            (corner(right, bottom), PI + FRAC_PI_2),
        ];
        let mut path = Self::default();
        for (index, (corner, start)) in corners.iter().enumerate() {
            path.arc(corner, *start, FRAC_PI_2, index != 0);
        }
        path.close();
        path
    }

    pub fn moved(mut self, matrix: &Matrix) -> Self {
        for (point, _) in &mut self.points {
            *point = matrix.apply(*point);
        }
        self
    }

    pub fn add(&mut self, other: Self) {
        for (point, kind) in other.points {
            match kind {
                MOVE => self.start(point),
                _ => self.points.push((point, kind)),
            }
        }
    }

    /// The figures, without curves.
    pub fn flat(&self) -> Vec<Line> {
        let mut all: Vec<Line> = Vec::new();
        let mut curve = Vec::new();
        for &(point, kind) in &self.points {
            if kind == MOVE || all.last().is_none_or(|line| line.closed) {
                let start = match (kind, all.last()) {
                    // After closing one, it continues from where it started.
                    (LINE.., Some(line)) if kind != MOVE => Some(line.points[0]),
                    _ => None,
                };
                all.push(Line {
                    points: alloc::vec![start.unwrap_or(point)],
                    closed: false,
                });
                if kind == MOVE {
                    continue;
                }
            }
            let Some(line) = all.last_mut() else {
                continue;
            };
            match kind & !CLOSE {
                BEZIER => {
                    curve.push(point);
                    if let [b, c, d] = curve[..] {
                        let from = line.points[line.points.len() - 1];
                        bezier(&mut line.points, [from, b, c, d]);
                        curve.clear();
                    }
                }
                _ => line.points.push(point),
            }
            line.closed |= kind & CLOSE != 0 && curve.is_empty();
        }
        all.retain(|line| line.points.len() > 1);
        all
    }

    /// What it encloses. Open figures are closed with a straight line.
    pub fn region(&self, winding: bool, limit: &Rect) -> Region {
        let lines = self.flat();
        fill(lines.iter().map(|line| &line.points[..]), winding, limit)
    }
}

/// The limits of context coordinates, for what is not drawn.
pub const EVERYWHERE: Rect = Rect::new(-32768, -32768, 32767, 32767);

/// The pixels that are inside some polygons, without leaving `limit`.
pub fn fill<'a>(polygons: impl Iterator<Item = &'a [Spot]>, winding: bool, limit: &Rect) -> Region {
    let edges: Vec<[Spot; 2]> = polygons
        .flat_map(|points| {
            let next = |at: usize| points[(at + 1) % points.len()];
            (0..points.len()).map(move |at| [points[at], next(at)])
        })
        .filter(|[from, to]| from.1 != to.1 && from.0.is_finite() && to.0.is_finite())
        .collect();
    let ends = |pick: fn(f64, f64) -> f64, start: f64| {
        edges
            .iter()
            .flatten()
            .fold(start, |all, point| pick(all, point.1))
    };
    let row_of = |y: f64| libm::ceil(y).clamp(limit.top as f64, limit.bottom as f64) as i32;
    let (top, bottom) = (
        row_of(ends(f64::min, f64::MAX)),
        row_of(ends(f64::max, f64::MIN)),
    );
    if edges.is_empty() || top >= bottom {
        return Region::default();
    }
    // In each row, where it crosses each side and which way it goes.
    let mut rows: Vec<Vec<(i32, i32)>> = Vec::new();
    rows.resize_with((bottom - top) as usize, Vec::new);
    for [from, to] in edges {
        let (upper, lower, direction) = match from.1 < to.1 {
            true => (from, to, 1),
            false => (to, from, -1),
        };
        let slope = (lower.0 - upper.0) / (lower.1 - upper.1);
        for row in row_of(upper.1).max(top)..row_of(lower.1).min(bottom) {
            let x = upper.0 + (row as f64 - upper.1) * slope;
            // A tiny bit less, so that rounding does not remove a whole pixel.
            let x = libm::ceil(x - 1e-6).clamp(limit.left as f64, limit.right as f64);
            rows[(row - top) as usize].push((x as i32, direction));
        }
    }
    let mut areas: Vec<Rect> = Vec::new();
    // Where those of the row above start, to extend them if they stay the same.
    let mut above = 0;
    for (row, mut crossings) in (top..).zip(rows) {
        crossings.sort_unstable();
        let first = areas.len();
        let mut inside = 0;
        for pair in crossings.windows(2) {
            inside += if winding { pair[0].1 } else { 1 };
            let filled = if winding {
                inside != 0
            } else {
                inside % 2 != 0
            };
            if !filled || pair[0].0 >= pair[1].0 {
                continue;
            }
            match areas[first..].last_mut() {
                Some(last) if last.right == pair[0].0 => last.right = pair[1].0,
                _ => areas.push(Rect::new(pair[0].0, row, pair[1].0, row + 1)),
            }
        }
        let same = areas.len() - first == first - above
            && (0..first - above).all(|at| {
                let (old, new) = (&areas[above + at], &areas[first + at]);
                old.bottom == row && (old.left, old.right) == (new.left, new.right)
            });
        if same {
            areas.truncate(first);
            areas[above..].iter_mut().for_each(|area| area.bottom += 1);
        } else {
            above = first;
        }
    }
    Region(areas)
}

/// What has to be done with a figure, already in bitmap coordinates.
#[derive(Clone, Copy, PartialEq)]
pub enum Paint {
    Fill,
    Stroke,
    Both,
}

/// Draws a path that is already in the bitmap.
pub fn paint(table: &mut Table, context: u64, path: &Path, how: Paint) {
    let Some(target) = table.context(context) else {
        return;
    };
    let (winding, growth) = (target.state.fill_winding, target.matrix().growth());
    let (miter, limit) = (target.state.miter, target.area);
    let pen = crate::draw::pen_of(table, context);
    if how != Paint::Stroke {
        let region = path.region(winding, &limit);
        crate::draw::fill_region(table, context, &region);
    }
    let Some(pen) = pen.filter(|_| how != Paint::Fill) else {
        return;
    };
    let lines = path.flat();
    match Stroke::of(&pen, growth, miter) {
        Some(stroke) => {
            let region = outline(&lines, &stroke, &limit);
            crate::draw::plot_region(table, context, &pen, &region);
        }
        None => {
            for mut line in lines {
                if line.closed {
                    line.points.push(line.points[0]);
                }
                let points: Vec<Point> = line.points.into_iter().map(whole).collect();
                crate::draw::thin(table, context, &pen, &points);
            }
        }
    }
}

/// The pixels touched by the pen.
fn outline(lines: &[Line], stroke: &Stroke, limit: &Rect) -> Region {
    let polygons: Vec<Vec<Spot>> = lines.iter().flat_map(|line| stroke.around(line)).collect();
    fill(polygons.iter().map(|polygon| &polygon[..]), true, limit)
}

/// If a path is being built, adds something to it and it does not have to be drawn.
pub fn capture(table: &mut Table, context: u64, make: impl FnOnce(&Matrix) -> Path) -> bool {
    let Some(target) = table.context(context) else {
        return false;
    };
    if !target.in_path {
        return false;
    }
    let added = make(&target.state.mapping.matrix());
    if let Some(path) = &mut target.path {
        path.add(added);
    }
    true
}

/// The same, with a line that continues from the current position.
pub fn extend(
    table: &mut Table,
    context: u64,
    add: impl FnOnce(&mut Path, &dyn Fn(Point) -> Spot),
) -> bool {
    let Some(target) = table.context(context) else {
        return false;
    };
    if !target.in_path {
        return false;
    }
    let matrix = target.state.mapping.matrix();
    let place = |point: Point| matrix.apply(spot(point));
    let from = place(target.state.position);
    if let Some(path) = &mut target.path {
        // It continues the figure if the last point is the current one.
        let follows = path
            .points
            .last()
            .is_some_and(|last| last.1 & CLOSE == 0 && whole(last.0) == whole(from));
        if !follows {
            path.start(from);
        }
        add(path, &place);
    }
    true
}

const CANNOT: u32 = 1003; // ERROR_CAN_NOT_COMPLETE

#[unsafe(no_mangle)]
pub extern "system" fn BeginPath(context: u64) -> Bool {
    crate::record::simple(context, crate::record::BEGIN_PATH);
    match table().context(context) {
        Some(context) => {
            context.path = Some(Path::default());
            context.in_path = true;
            TRUE
        }
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EndPath(context: u64) -> Bool {
    crate::record::simple(context, crate::record::END_PATH);
    match table().context(context) {
        Some(context) if context.in_path => {
            context.in_path = false;
            TRUE
        }
        Some(_) => fail(CANNOT),
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn AbortPath(context: u64) -> Bool {
    crate::record::simple(context, crate::record::ABORT_PATH);
    match table().context(context) {
        Some(context) => {
            context.path = None;
            context.in_path = false;
            TRUE
        }
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseFigure(context: u64) -> Bool {
    crate::record::simple(context, crate::record::CLOSE_FIGURE);
    match table().context(context) {
        Some(context) if context.in_path => {
            if let Some(path) = &mut context.path {
                path.close();
            }
            TRUE
        }
        Some(_) => fail(CANNOT),
        None => fail(INVALID_HANDLE),
    }
}

/// Removes the finished path from a context, and the area it is in.
fn take(table: &mut Table, context: u64) -> Result<Path, Bool> {
    let Some(context) = table.context(context) else {
        return Err(fail(INVALID_HANDLE));
    };
    match context.path.take_if(|_| !context.in_path) {
        Some(path) => Ok(path),
        None => Err(fail(CANNOT)),
    }
}

fn finish(context: u64, how: Paint) -> Bool {
    let mut table = table();
    let path = match take(&mut table, context) {
        Ok(path) => path,
        Err(failed) => return failed,
    };
    let area = table.context(context).map_or(Rect::default(), |c| c.area);
    let path = path.moved(&Matrix::shift(area.left as f64, area.top as f64));
    paint(&mut table, context, &path, how);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn FillPath(context: u64) -> Bool {
    crate::record::bounded(context, crate::record::FILL_PATH);
    finish(context, Paint::Fill)
}

#[unsafe(no_mangle)]
pub extern "system" fn StrokePath(context: u64) -> Bool {
    crate::record::bounded(context, crate::record::STROKE_PATH);
    finish(context, Paint::Stroke)
}

#[unsafe(no_mangle)]
pub extern "system" fn StrokeAndFillPath(context: u64) -> Bool {
    crate::record::bounded(context, crate::record::STROKE_AND_FILL_PATH);
    finish(context, Paint::Both)
}

/// Replaces the finished path with another.
fn change(context: u64, make: impl FnOnce(&Path, Option<(Pen, f64, f32)>) -> Option<Path>) -> Bool {
    let mut table = table();
    let path = match take(&mut table, context) {
        Ok(path) => path,
        Err(failed) => return failed,
    };
    let pen = crate::draw::pen_of(&mut table, context);
    let Some(context) = table.context(context) else {
        return FALSE;
    };
    let growth = context.state.mapping.matrix().growth();
    let miter = context.state.miter;
    let changed = make(&path, pen.map(|pen| (pen, growth, miter)));
    let done = changed.is_some();
    context.path = Some(changed.unwrap_or(path));
    if done { TRUE } else { fail(CANNOT) }
}

fn joined(polygons: impl Iterator<Item = (Vec<Spot>, bool)>) -> Path {
    let mut path = Path::default();
    for (points, closed) in polygons {
        path.add(Path::lines(points, closed));
    }
    path
}

#[unsafe(no_mangle)]
pub extern "system" fn FlattenPath(context: u64) -> Bool {
    crate::record::simple(context, crate::record::FLATTEN_PATH);
    change(context, |path, _| {
        let lines = path.flat().into_iter();
        Some(joined(lines.map(|line| (line.points, line.closed))))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn WidenPath(context: u64) -> Bool {
    crate::record::simple(context, crate::record::WIDEN_PATH);
    change(context, |path, pen| {
        let (pen, growth, miter) = pen?;
        // With a one-pixel pen there is nothing to widen.
        let stroke = Stroke::of(&pen, growth, miter)?;
        let lines = path.flat();
        let around = lines.iter().flat_map(|line| stroke.around(line));
        Some(joined(around.map(|points| (points, true))))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn PathToRegion(context: u64) -> u64 {
    let mut table = table();
    let Ok(path) = take(&mut table, context) else {
        return 0;
    };
    let winding = table.context(context).is_some_and(|c| c.state.fill_winding);
    drop(table);
    crate::region::add(path.region(winding, &EVERYWHERE))
}

#[unsafe(no_mangle)]
pub extern "system" fn SelectClipPath(context: u64, mode: i32) -> Bool {
    crate::record::number(context, crate::record::SELECT_CLIP_PATH, mode as u32);
    let mut table = table();
    let path = match take(&mut table, context) {
        Ok(path) => path,
        Err(failed) => return failed,
    };
    let winding = table.context(context).is_some_and(|c| c.state.fill_winding);
    drop(table);
    let region = path.region(winding, &EVERYWHERE);
    (crate::region::combine_clip(context, region, mode) != 0) as Bool
}

/// The points, in program coordinates.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPath(
    context: u64,
    points: *mut Point,
    kinds: *mut u8,
    count: i32,
) -> i32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        fail(INVALID_HANDLE);
        return -1;
    };
    let path = context.path.as_ref().filter(|_| !context.in_path);
    let (Some(path), Some(back)) = (path, context.state.mapping.matrix().inverse()) else {
        fail(CANNOT);
        return -1;
    };
    let total = path.points.len();
    if count == 0 {
        return total as i32;
    }
    if (count.max(0) as usize) < total || points.is_null() || kinds.is_null() {
        fail(INVALID_PARAMETER);
        return -1;
    }
    for (index, &(point, kind)) in path.points.iter().enumerate() {
        // SAFETY: caben todos.
        unsafe {
            points.add(index).write_unaligned(whole(back.apply(point)));
            *kinds.add(index) = kind;
        }
    }
    total as i32
}
