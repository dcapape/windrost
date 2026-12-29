//! Paths: figures made of straight lines and curves.

use crate::graphics::Graphics;
use crate::matrix::{Matrix, or_same};
use crate::pen::Pen;
use crate::{
    Failure, Point, Rect, Result, WholePoint, WholeRect, api, at, discard, give, list, put,
};
use alloc::vec::Vec;

/// `PathPointType`.
pub const START: u8 = 0;
pub const LINE: u8 = 1;
pub const CURVE: u8 = 3;
pub const KIND: u8 = 7;
/// `PathPointTypePathMarker`.
pub const MARK: u8 = 0x20;
pub const CLOSE: u8 = 0x80;

/// `FillModeWinding`: what is surrounded twice in the same direction is inside too.
pub const WINDING: i32 = 1;

/// How far a curve can stray from the straight lines it is drawn with, in pixels.
pub const FLATNESS: f32 = 0.25;

#[derive(Clone)]
pub struct Path {
    points: Vec<Point>,
    kinds: Vec<u8>,
    pub mode: i32,
    /// What comes next starts another figure.
    is_apart: bool,
}

/// A figure made only of straight lines.
pub struct Figure {
    pub points: Vec<Point>,
    pub is_closed: bool,
}

/// The ends of the straight lines a curve is split into, and how far along it each one is. It is
/// split in halves until none of them bends more than `flatness`.
fn split(points: [Point; 4], flatness: f32) -> Vec<(f32, Point)> {
    const DEEPEST: u32 = 10;
    fn halve(points: [Point; 4], limit: f32, from: f32, size: f32, target: &mut Vec<(f32, Point)>) {
        let [a, b, c, d] = points;
        let away = |a: Point, b: Point, c: Point| {
            f32::abs(a.x - 2.0 * b.x + c.x).max(f32::abs(a.y - 2.0 * b.y + c.y))
        };
        let is_least = size <= 1.0 / (1 << DEEPEST) as f32;
        if is_least || away(a, b, c).max(away(b, c, d)) <= limit {
            return target.push((from + size, d));
        }
        let half = |a: Point, b: Point| Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        let [ab, bc, cd] = [half(a, b), half(b, c), half(c, d)];
        let [abc, bcd] = [half(ab, bc), half(bc, cd)];
        let middle = half(abc, bcd);
        let size = size / 2.0;
        halve([a, ab, abc, middle], limit, from, size, target);
        halve([middle, bcd, cd, d], limit, from + size, size, target);
    }
    let mut ends = Vec::new();
    halve(points, flatness.max(0.01), 0.0, 1.0, &mut ends);
    ends
}

impl Path {
    pub fn new(mode: i32) -> Self {
        Self {
            mode,
            is_apart: true,
            points: Vec::new(),
            kinds: Vec::new(),
        }
    }

    fn push(&mut self, point: Point, kind: u8) {
        self.points.push(point);
        self.kinds.push(kind);
    }

    /// Takes the pen to a point: with a straight line, if the figure was already started.
    fn reach(&mut self, point: Point) {
        if self.is_apart {
            self.push(point, START);
            self.is_apart = false;
        } else if self.points.last() != Some(&point) {
            self.push(point, LINE);
        }
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// What comes afterwards is another figure.
    pub fn start(&mut self) {
        self.is_apart = true;
    }

    pub fn close(&mut self) {
        if let Some(kind) = self.kinds.last_mut() {
            *kind |= CLOSE;
        }
        self.is_apart = true;
    }

    /// Closes, without the last point if it only goes back to the first one.
    pub fn close_neatly(&mut self) {
        let start = self.kinds.iter().rposition(|kind| kind & KIND == START);
        if let (Some(start), Some(&LINE)) = (start, self.kinds.last())
            && self.points.last() == Some(&self.points[start])
        {
            self.points.pop();
            self.kinds.pop();
        }
        self.close();
    }

    pub fn lines(&mut self, points: &[Point]) {
        for &point in points {
            self.reach(point);
        }
    }

    pub fn polygon(&mut self, points: &[Point]) {
        self.is_apart = true;
        self.lines(points);
        self.close();
    }

    pub fn rectangle(&mut self, rect: Rect) {
        let (right, bottom) = (rect.right(), rect.bottom());
        self.polygon(&[
            Point::new(rect.x, rect.y),
            Point::new(right, rect.y),
            Point::new(right, bottom),
            Point::new(rect.x, bottom),
        ]);
    }

    pub fn curve(&mut self, [a, b, c, d]: [Point; 4]) {
        self.reach(a);
        for point in [b, c, d] {
            self.push(point, CURVE);
        }
    }

    /// Part of the ellipse that fits in a rectangle, in degrees and clockwise.
    pub fn arc(&mut self, rect: Rect, start: f32, sweep: f32) {
        let sweep = sweep.clamp(-360.0, 360.0);
        let (wide, high) = (rect.width / 2.0, rect.height / 2.0);
        let middle = Point::new(rect.x + wide, rect.y + high);
        // The angle is measured on the ellipse, not on the circle it comes from.
        let real = |degrees: f32| {
            const TURN: f32 = core::f32::consts::TAU;
            let angle = degrees.to_radians();
            let real = libm::atan2f(wide * libm::sinf(angle), high * libm::cosf(angle));
            // Both fall in the same quarter turn.
            real + libm::roundf((angle - real) / TURN) * TURN
        };
        let (from, to) = (real(start), real(start + sweep));
        if from == to {
            return;
        }
        // Quarters of a turn, and what is left.
        const QUARTER: f32 = core::f32::consts::FRAC_PI_2;
        const LITTLE: f32 = 1e-3;
        let count = libm::ceilf((to - from).abs() / QUARTER - LITTLE).max(1.0) as usize;
        for part in 0..count {
            let place = |part: usize| match part == count {
                true => to,
                false => from + (QUARTER * part as f32).copysign(to - from),
            };
            let (one, other) = (place(part), place(part + 1));
            let handle = 4.0 / 3.0 * libm::tanf((other - one) / 4.0);
            let (sin, cos) = (libm::sinf(one), libm::cosf(one));
            let (last_sin, last_cos) = (libm::sinf(other), libm::cosf(other));
            let place = |x: f32, y: f32| Point::new(middle.x + x * wide, middle.y + y * high);
            self.curve([
                place(cos, sin),
                place(cos - handle * sin, sin + handle * cos),
                place(last_cos + handle * last_sin, last_sin - handle * last_cos),
                place(last_cos, last_sin),
            ]);
        }
        if sweep.abs() >= 360.0 {
            self.close();
        }
    }

    /// The same, joined to the center.
    pub fn pie(&mut self, rect: Rect, start: f32, sweep: f32) {
        let middle = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        self.is_apart = true;
        self.reach(middle);
        self.arc(rect, start, sweep);
        self.close();
    }

    /// Curves one after another, which share their ends.
    pub fn curves(&mut self, points: &[Point]) {
        let Some((&first, rest)) = points.split_first() else {
            return;
        };
        self.reach(first);
        for &point in rest {
            self.push(point, CURVE);
        }
    }

    /// Here ends a part, for whoever walks the path.
    pub fn mark(&mut self) {
        if let Some(kind) = self.kinds.last_mut() {
            *kind |= MARK;
        }
    }

    pub fn kinds(&self) -> &[u8] {
        &self.kinds
    }

    /// Some points with their kinds, already checked.
    pub fn of(points: Vec<Point>, kinds: Vec<u8>, mode: i32) -> Self {
        Self {
            is_apart: kinds.last().is_none_or(|kind| kind & CLOSE != 0),
            points,
            kinds,
            mode,
        }
    }

    /// Adds the figures of another one. The first can continue what there was.
    pub fn append(&mut self, other: &Self, is_joined: bool) {
        let mut rest = 0;
        if let (true, false, Some(&first)) = (is_joined, self.is_apart, other.points.first()) {
            self.reach(first);
            rest = 1;
        }
        self.points.extend_from_slice(&other.points[rest..]);
        self.kinds.extend_from_slice(&other.kinds[rest..]);
        self.is_apart = other.is_apart;
    }

    /// The same figures, walked from the end to the start.
    fn reverse(&mut self) {
        let count = self.points.len();
        let old = core::mem::take(&mut self.kinds);
        let mut kinds = alloc::vec![LINE; count];
        let mut first = 0;
        while first < count {
            let starts = (first + 1..count).find(|&at| old[at] & KIND == START);
            let last = starts.unwrap_or(count) - 1;
            kinds[count - 1 - last] = START;
            for at in first + 1..=last {
                // What says how it gets to a point now says it of the one before.
                kinds[count - at] = old[at] & KIND;
            }
            kinds[count - 1 - first] |= old[last] & CLOSE;
            first = last + 1;
        }
        for at in 0..count.max(1) - 1 {
            if old[at] & MARK != 0 {
                kinds[count - 2 - at] |= MARK;
            }
        }
        self.points.reverse();
        self.kinds = kinds;
    }

    /// Is a point inside? Whole pixels are looked at, and those of the right and bottom edges are
    /// not inside.
    fn holds(&self, matrix: &Matrix, point: Point) -> bool {
        let Point { x, y } = point.rounded().into();
        let mut turns = 0;
        for polygon in self.polygons(matrix) {
            let next = polygon.iter().cycle().skip(1);
            for (&from, &to) in polygon.iter().zip(next) {
                let slope = (to.x - from.x) / (to.y - from.y);
                if (from.y <= y) != (to.y <= y) && x < from.x + (y - from.y) * slope {
                    turns += if to.y > from.y { 1 } else { -1 };
                }
            }
        }
        match self.mode {
            WINDING => turns != 0,
            _ => turns % 2 != 0,
        }
    }

    pub fn ellipse(&mut self, rect: Rect) {
        self.is_apart = true;
        self.arc(rect, 0.0, 360.0);
        self.close();
    }

    pub fn transform(&mut self, matrix: &Matrix) {
        for point in &mut self.points {
            *point = matrix.apply(*point);
        }
    }

    /// Each figure, with the curves split into straight lines.
    pub fn flatten(&self, matrix: &Matrix, flatness: f32) -> Vec<Figure> {
        let mut figures: Vec<Figure> = Vec::new();
        let mut index = 0;
        while let Some(&point) = self.points.get(index) {
            let kind = self.kinds[index];
            let point = matrix.apply(point);
            if kind & KIND == START {
                figures.push(Figure {
                    points: Vec::new(),
                    is_closed: false,
                });
            }
            let Some(figure) = figures.last_mut() else {
                break;
            };
            let mut last = kind;
            match (kind & KIND, self.points.get(index..index + 3)) {
                (CURVE, Some(&[_, second, end])) if !figure.points.is_empty() => {
                    let from = figure.points[figure.points.len() - 1];
                    let curve = [from, point, matrix.apply(second), matrix.apply(end)];
                    let ends = split(curve, flatness).into_iter();
                    figure.points.extend(ends.map(|(_, end)| end));
                    index += 2;
                    last = self.kinds[index];
                }
                _ => figure.points.push(point),
            }
            figure.is_closed |= last & CLOSE != 0;
            index += 1;
        }
        figures
    }

    /// Each figure with its curves split, saying next to which point of the path each one falls:
    /// halfway from one to the next, the number has decimals.
    pub fn marked(&self) -> Vec<Vec<(Point, f32)>> {
        let mut figures: Vec<Vec<(Point, f32)>> = Vec::new();
        let mut index = 0;
        while let Some(&point) = self.points.get(index) {
            let kind = self.kinds[index] & KIND;
            if kind == START || figures.is_empty() {
                figures.push(Vec::new());
            }
            let last = figures.len() - 1;
            let figure = &mut figures[last];
            match (kind, figure.last(), self.points.get(index..index + 3)) {
                (CURVE, Some(&(from, _)), Some(&[one, other, end])) => {
                    let curve = [from, one, other, end];
                    let ends = split(curve, FLATNESS).into_iter();
                    figure.extend(ends.map(|(t, end)| (end, index as f32 - 1.0 + 3.0 * t)));
                    index += 3;
                }
                _ => {
                    figure.push((point, index as f32));
                    index += 1;
                }
            }
        }
        figures
    }

    /// The polygons to be filled, already in pixels.
    pub fn polygons(&self, matrix: &Matrix) -> Vec<Vec<Point>> {
        let figures = self.flatten(matrix, FLATNESS);
        figures.into_iter().map(|figure| figure.points).collect()
    }

    /// What it occupies, with the points that pull the curves.
    pub fn bounds(&self, matrix: &Matrix) -> Rect {
        Rect::around(self.points.iter().map(|&point| matrix.apply(point)))
    }

    /// What it can occupy at most when stroked: it does not look at how the corners are.
    fn painted(&self, matrix: &Matrix, pen: Option<&Pen>) -> Rect {
        /// A pen never paints less than this.
        const LEAST: f32 = core::f32::consts::SQRT_2;
        const MITERS: [i32; 2] = [0, 3];
        let mut bounds = self.bounds(matrix);
        if let Some(pen) = pen {
            let mut extra = (pen.width * matrix.scale()).max(LEAST) / 2.0;
            if MITERS.contains(&pen.join) {
                extra *= pen.miter;
            }
            bounds.x -= extra;
            bounds.y -= extra;
            bounds.width += extra * 2.0;
            bounds.height += extra * 2.0;
        }
        bounds
    }

    /// The outline of what a pen paints. It is never less than a pixel wide.
    fn widened(&self, pen: &Pen, matrix: &Matrix, flatness: f32) -> Self {
        let scale = matrix.scale();
        if scale == 0.0 {
            return Self::new(WINDING);
        }
        let width = pen.width.max(1.0 / scale);
        let mut path = pen.outline(self.flatten(&Matrix::SAME, flatness / scale), width);
        path.transform(matrix);
        path
    }

    pub fn from_figures(figures: impl Iterator<Item = Figure>, mode: i32) -> Self {
        let mut path = Self::new(mode);
        for figure in figures {
            path.is_apart = true;
            path.lines(&figure.points);
            if figure.is_closed {
                path.close();
            }
        }
        path
    }
}

/// The outline of what several figures cover together, without the lines inside. Only if all the
/// sides are horizontal or vertical, as in the selected text of a document.
fn outline(figures: &[Vec<Point>], mode: i32) -> Option<Vec<Vec<Point>>> {
    let edges = || {
        figures.iter().flat_map(|points| {
            let next = points.iter().cycle().skip(1);
            points.iter().copied().zip(next.copied())
        })
    };
    if edges().any(|(a, b)| a.x != b.x && a.y != b.y) {
        return None;
    }
    let sorted = |of: fn(&Point) -> f32| {
        let mut values: Vec<f32> = figures.iter().flatten().map(of).collect();
        values.sort_unstable_by(f32::total_cmp);
        values.dedup();
        values
    };
    let (xs, ys) = (sorted(|p| p.x), sorted(|p| p.y));
    let (columns, rows) = (xs.len().max(1) - 1, ys.len().max(1) - 1);
    // Which cells of the grid they form are inside.
    let mut inside = alloc::vec![false; columns * rows];
    for row in 0..rows {
        let middle = (ys[row] + ys[row + 1]) / 2.0;
        for column in 0..columns {
            let turns: i32 = edges()
                .filter(|(a, b)| a.x <= xs[column] && (a.y < middle) != (b.y < middle))
                .map(|(a, b)| if a.y < b.y { 1 } else { -1 })
                .sum();
            inside[row * columns + column] = match mode {
                WINDING => turns != 0,
                _ => turns % 2 != 0,
            };
        }
    }
    let is_inside = |column: usize, row: usize| {
        // Those outside on the left or at the top wrap around and are huge.
        column < columns && row < rows && inside[row * columns + column]
    };
    // The sides between a cell inside and another outside, with the inside on the right.
    let mut sides: Vec<[(usize, usize); 2]> = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            if !is_inside(column, row) {
                continue;
            }
            let corners = [
                (column, row),
                (column + 1, row),
                (column + 1, row + 1),
                (column, row + 1),
            ];
            let beside = [
                (column, row.wrapping_sub(1)),
                (column + 1, row),
                (column, row + 1),
                (column.wrapping_sub(1), row),
            ];
            for (side, (column, row)) in beside.into_iter().enumerate() {
                if !is_inside(column, row) {
                    sides.push([corners[side], corners[(side + 1) % 4]]);
                }
            }
        }
    }
    let mut result = Vec::new();
    while let Some([first, mut end]) = sides.pop() {
        let mut around = alloc::vec![first];
        while end != first {
            let next = sides.iter().position(|side| side[0] == end)?;
            around.push(end);
            end = sides.swap_remove(next)[1];
        }
        // Without the corners left in the middle of a side.
        let count = around.len();
        let corners = (0..count).filter(|&at| {
            let (before, here) = (around[(at + count - 1) % count], around[at]);
            let after = around[(at + 1) % count];
            (before.0 == here.0) != (here.0 == after.0)
        });
        result.push(
            corners
                .map(|at| Point::new(xs[around[at].0], ys[around[at].1]))
                .collect(),
        );
    }
    Some(result)
}

/// A list of points of the program, with decimals or without them.
pub unsafe fn points<P: Copy + Into<Point>>(data: *const P, count: i32) -> Result<Vec<Point>> {
    let points = unsafe { list(data, count) }?.iter();
    Ok(points.map(|&point| point.into()).collect())
}

/// The same, if there have to be at least that many.
pub unsafe fn at_least<P: Copy + Into<Point>>(
    data: *const P,
    count: i32,
    least: i32,
) -> Result<Vec<Point>> {
    match count < least {
        true => Err(Failure::InvalidParameter),
        false => unsafe { points(data, count) },
    }
}

/// Of these, only those that occupy something are added.
fn is_some(rect: &Rect) -> bool {
    rect.width > 0.0 && rect.height > 0.0
}

/// `PathData`.
#[repr(C)]
pub struct Data {
    count: i32,
    points: *mut Point,
    kinds: *mut u8,
}

/// The figures with whole numbers and with decimals.
macro_rules! adding {
    ($($number:ty, $point:ty, $rect:ty: $bezier:ident $beziers:ident $lines:ident $polygon:ident
        $rectangle:ident $rectangles:ident $ellipse:ident $arc:ident $pie:ident;)*) => { api! { $(
        fn $bezier(
            path: *mut Path, x1: $number, y1: $number, x2: $number, y2: $number, x3: $number,
            y3: $number, x4: $number, y4: $number,
        ) {
            let curve = [(x1, y1), (x2, y2), (x3, y3), (x4, y4)];
            at(path)?.curve(curve.map(|(x, y)| Point::new(x as f32, y as f32)));
        }

        fn $beziers(path: *mut Path, data: *const $point, count: i32) {
            if count % 3 != 1 {
                return Err(Failure::InvalidParameter);
            }
            at(path)?.curves(&at_least(data, count, 4)?);
        }

        fn $lines(path: *mut Path, data: *const $point, count: i32) {
            at(path)?.lines(&at_least(data, count, 1)?);
        }

        fn $polygon(path: *mut Path, data: *const $point, count: i32) {
            at(path)?.polygon(&at_least(data, count, 3)?);
        }

        fn $rectangle(path: *mut Path, x: $number, y: $number, width: $number, height: $number) {
            let rect = Rect::new(x as f32, y as f32, width as f32, height as f32);
            let path = at(path)?;
            if is_some(&rect) {
                path.rectangle(rect);
            }
        }

        fn $rectangles(path: *mut Path, rects: *const $rect, count: i32) {
            let path = at(path)?;
            for rect in list(rects, count)? {
                let rect: Rect = (*rect).into();
                if is_some(&rect) {
                    path.rectangle(rect);
                }
            }
        }

        fn $ellipse(path: *mut Path, x: $number, y: $number, width: $number, height: $number) {
            at(path)?.ellipse(Rect::new(x as f32, y as f32, width as f32, height as f32));
        }

        fn $arc(
            path: *mut Path, x: $number, y: $number, width: $number, height: $number, start: f32,
            sweep: f32,
        ) {
            let rect = Rect::new(x as f32, y as f32, width as f32, height as f32);
            at(path)?.arc(rect, start, sweep);
        }

        fn $pie(
            path: *mut Path, x: $number, y: $number, width: $number, height: $number, start: f32,
            sweep: f32,
        ) {
            let rect = Rect::new(x as f32, y as f32, width as f32, height as f32);
            at(path)?.pie(rect, start, sweep);
        }
    )* } };
}

adding! {
    f32, Point, Rect: GdipAddPathBezier GdipAddPathBeziers GdipAddPathLine2 GdipAddPathPolygon
        GdipAddPathRectangle GdipAddPathRectangles GdipAddPathEllipse GdipAddPathArc
        GdipAddPathPie;
    i32, WholePoint, WholeRect: GdipAddPathBezierI GdipAddPathBeziersI GdipAddPathLine2I
        GdipAddPathPolygonI GdipAddPathRectangleI GdipAddPathRectanglesI GdipAddPathEllipseI
        GdipAddPathArcI GdipAddPathPieI;
}

/// Starts must have something after them, and the points of a curve go in threes.
fn are_right(kinds: &[u8]) -> bool {
    let mut at = 0;
    let mut has_line = false;
    while let Some(kind) = kinds.get(at) {
        match kind & KIND {
            START if has_line || at == 0 => (has_line, at) = (false, at + 1),
            _ if at == 0 => at = 1,
            LINE => (has_line, at) = (true, at + 1),
            CURVE => {
                let is_whole = kinds.get(at..at + 3);
                if !is_whole.is_some_and(|all| all.iter().all(|kind| kind & KIND == CURVE)) {
                    return false;
                }
                (has_line, at) = (true, at + 3);
            }
            _ => return false,
        }
    }
    has_line || kinds.is_empty()
}

unsafe fn made(points: Vec<Point>, kinds: *const u8, mode: i32) -> Result<Path> {
    let kinds = unsafe { list(kinds, points.len() as i32) }?;
    Ok(match are_right(kinds) {
        true => {
            let mut kinds = kinds.to_vec();
            if let Some(first) = kinds.first_mut() {
                *first &= !KIND;
            }
            Path::of(points, kinds, mode)
        }
        false => Path::new(mode),
    })
}

api! {
    fn GdipCreatePath(mode: i32, target: *mut *mut Path) {
        give(target, Path::new(mode))?;
    }

    fn GdipClonePath(path: *mut Path, target: *mut *mut Path) {
        give(target, at(path)?.clone())?;
    }

    fn GdipDeletePath(path: *mut Path) {
        discard(path)?;
    }

    fn GdipResetPath(path: *mut Path) {
        *at(path)? = Path::new(0);
    }

    fn GdipGetPathFillMode(path: *mut Path, target: *mut i32) {
        put(target, at(path)?.mode)?;
    }

    fn GdipSetPathFillMode(path: *mut Path, mode: i32) {
        at(path)?.mode = mode;
    }

    fn GdipGetPointCount(path: *mut Path, target: *mut i32) {
        put(target, at(path)?.points.len() as i32)?;
    }

    fn GdipGetPathPoints(path: *mut Path, target: *mut Point, count: i32) {
        let points = &at(path)?.points;
        if target.is_null() || points.len() > count.max(0) as usize {
            return Err(Failure::InsufficientBuffer);
        }
        target.copy_from_nonoverlapping(points.as_ptr(), points.len());
    }

    fn GdipGetPathTypes(path: *mut Path, target: *mut u8, count: i32) {
        let kinds = &at(path)?.kinds;
        if target.is_null() || kinds.len() > count.max(0) as usize {
            return Err(Failure::InsufficientBuffer);
        }
        target.copy_from_nonoverlapping(kinds.as_ptr(), kinds.len());
    }

    fn GdipStartPathFigure(path: *mut Path) {
        at(path)?.start();
    }

    fn GdipClosePathFigure(path: *mut Path) {
        at(path)?.close();
    }

    fn GdipAddPathLine(path: *mut Path, x1: f32, y1: f32, x2: f32, y2: f32) {
        at(path)?.lines(&[Point::new(x1, y1), Point::new(x2, y2)]);
    }

    fn GdipAddPathLineI(path: *mut Path, x1: i32, y1: i32, x2: i32, y2: i32) {
        at(path)?.lines(&[
            Point::new(x1 as f32, y1 as f32),
            Point::new(x2 as f32, y2 as f32),
        ]);
    }










    fn GdipCreatePath2(
        data: *const Point, kinds: *const u8, count: i32, mode: i32, target: *mut *mut Path,
    ) {
        give(target, made(points(data, count)?, kinds, mode)?)?;
    }

    fn GdipCreatePath2I(
        data: *const WholePoint, kinds: *const u8, count: i32, mode: i32, target: *mut *mut Path,
    ) {
        give(target, made(points(data, count)?, kinds, mode)?)?;
    }

    fn GdipGetPathPointsI(path: *mut Path, target: *mut WholePoint, count: i32) {
        let points = &at(path)?.points;
        if target.is_null() || points.len() > count.max(0) as usize {
            return Err(Failure::InsufficientBuffer);
        }
        for (index, point) in points.iter().enumerate() {
            target.add(index).write(point.rounded());
        }
    }

    fn GdipGetPathData(path: *mut Path, data: *mut Data) {
        let (path, data) = (at(path)?, at(data)?);
        let count = path.points.len();
        if (data.count.max(0) as usize) < count {
            return Err(Failure::OutOfMemory);
        }
        if data.points.is_null() || data.kinds.is_null() {
            return Err(Failure::InvalidParameter);
        }
        data.points.copy_from_nonoverlapping(path.points.as_ptr(), count);
        data.kinds.copy_from_nonoverlapping(path.kinds.as_ptr(), count);
        data.count = count as i32;
    }

    fn GdipGetPathLastPoint(path: *mut Path, target: *mut Point) {
        put(target, *at(path)?.points.last().ok_or(Failure::InvalidParameter)?)?;
    }

    fn GdipAddPathPath(path: *mut Path, other: *const Path, is_joined: i32) {
        let other = other.as_ref().ok_or(Failure::InvalidParameter)?.clone();
        at(path)?.append(&other, is_joined != 0);
    }

    fn GdipClosePathFigures(path: *mut Path) {
        let path = at(path)?;
        for at in 0..path.kinds.len() {
            if path.kinds.get(at + 1).is_none_or(|next| next & KIND == START) {
                path.kinds[at] |= CLOSE;
            }
        }
        path.is_apart = true;
    }

    fn GdipSetPathMarker(path: *mut Path) {
        if let Some(kind) = at(path)?.kinds.last_mut() {
            *kind |= MARK;
        }
    }

    fn GdipClearPathMarkers(path: *mut Path) {
        at(path)?.kinds.iter_mut().for_each(|kind| *kind &= !MARK);
    }

    fn GdipReversePath(path: *mut Path) {
        at(path)?.reverse();
    }

    fn GdipIsVisiblePathPoint(
        path: *mut Path, x: f32, y: f32, graphics: *mut Graphics, answer: *mut i32,
    ) {
        let view = graphics.as_ref().map_or(Matrix::SAME, Graphics::view);
        let point = view.apply(Point::new(x, y));
        put(answer, at(path)?.holds(&view, point) as i32)?;
    }

    fn GdipIsVisiblePathPointI(
        path: *mut Path, x: i32, y: i32, graphics: *mut Graphics, answer: *mut i32,
    ) {
        let view = graphics.as_ref().map_or(Matrix::SAME, Graphics::view);
        let point = view.apply(WholePoint { x, y }.into());
        put(answer, at(path)?.holds(&view, point) as i32)?;
    }

    fn GdipIsOutlineVisiblePathPoint(
        path: *mut Path, x: f32, y: f32, pen: *mut Pen, graphics: *mut Graphics,
        answer: *mut i32,
    ) {
        let view = graphics.as_ref().map_or(Matrix::SAME, Graphics::view);
        let widened = at(path)?.widened(at(pen)?, &view, FLATNESS);
        let point = view.apply(Point::new(x, y));
        put(answer, widened.holds(&Matrix::SAME, point) as i32)?;
    }

    fn GdipIsOutlineVisiblePathPointI(
        path: *mut Path, x: i32, y: i32, pen: *mut Pen, graphics: *mut Graphics,
        answer: *mut i32,
    ) {
        let view = graphics.as_ref().map_or(Matrix::SAME, Graphics::view);
        let widened = at(path)?.widened(at(pen)?, &view, FLATNESS);
        let point = view.apply(WholePoint { x, y }.into());
        put(answer, widened.holds(&Matrix::SAME, point) as i32)?;
    }

    fn GdipWidenPath(path: *mut Path, pen: *mut Pen, matrix: *const Matrix, flatness: f32) {
        let path = at(path)?;
        *path = path.widened(at(pen)?, &or_same(matrix), flatness);
    }

    fn GdipTransformPath(path: *mut Path, matrix: *const Matrix) {
        at(path)?.transform(&or_same(matrix));
    }

    fn GdipFlattenPath(path: *mut Path, matrix: *const Matrix, flatness: f32) {
        let path = at(path)?;
        let figures = path.flatten(&or_same(matrix), flatness);
        *path = Path::from_figures(figures.into_iter(), path.mode);
    }

    /// Leaves only the outline. With slanted sides it stays as it was.
    fn GdipWindingModeOutline(path: *mut Path, matrix: *const Matrix, flatness: f32) {
        let path = at(path)?;
        let matrix = or_same(matrix);
        let figures = path.flatten(&matrix, flatness);
        let figures: Vec<_> = figures.into_iter().map(|figure| figure.points).collect();
        match outline(&figures, path.mode) {
            Some(figures) => {
                let closed = |points| Figure { points, is_closed: true };
                *path = Path::from_figures(figures.into_iter().map(closed), WINDING);
            }
            None => path.transform(&matrix),
        }
    }

    fn GdipGetPathWorldBounds(
        path: *mut Path, target: *mut Rect, matrix: *const Matrix, pen: *const Pen,
    ) {
        put(target, at(path)?.painted(&or_same(matrix), pen.as_ref()))?;
    }

    fn GdipGetPathWorldBoundsI(
        path: *mut Path, target: *mut WholeRect, matrix: *const Matrix, pen: *const Pen,
    ) {
        let bounds = at(path)?.painted(&or_same(matrix), pen.as_ref());
        // Always with one more pixel.
        let [x, y] = [bounds.x, bounds.y].map(|edge| libm::floorf(edge) as i32);
        let end = |edge: f32| libm::ceilf(edge) as i32 + 1;
        let (width, height) = (end(bounds.right()) - x, end(bounds.bottom()) - y);
        put(target, WholeRect { x, y, width, height })?;
    }
}
