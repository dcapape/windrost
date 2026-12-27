//! Trazados: figuras hechas de rectas y curvas.

use crate::brush::Pen;
use crate::matrix::{Matrix, or_same};
use crate::{
    Failure, Point, Rect, Result, WholePoint, WholeRect, api, at, discard, give, list, put,
};
use alloc::vec::Vec;

/// `PathPointType`.
const START: u8 = 0;
const LINE: u8 = 1;
const CURVE: u8 = 3;
const KIND: u8 = 7;
const CLOSE: u8 = 0x80;

/// `FillModeWinding`: lo rodeado dos veces en el mismo sentido también está dentro.
pub const WINDING: i32 = 1;

/// Lo que se puede apartar una curva de las rectas con las que se dibuja, en píxeles.
const FLATNESS: f32 = 0.1;

#[derive(Clone, Default)]
pub struct Path {
    points: Vec<Point>,
    kinds: Vec<u8>,
    pub mode: i32,
    /// Lo siguiente empieza otra figura.
    is_apart: bool,
}

/// Una figura hecha solo de rectas.
pub struct Figure {
    pub points: Vec<Point>,
    pub is_closed: bool,
}

/// Punto de una curva de Bézier.
fn on_curve([a, b, c, d]: [Point; 4], t: f32) -> Point {
    let u = 1.0 - t;
    let mix = |a: f32, b: f32, c: f32, d: f32| {
        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
    };
    Point::new(mix(a.x, b.x, c.x, d.x), mix(a.y, b.y, c.y, d.y))
}

/// En cuántas rectas hay que partirla para que no se note.
fn parts(points: [Point; 4], flatness: f32) -> usize {
    let [a, b, c, d] = points;
    let away = |a: Point, b: Point, c: Point| {
        f32::abs(a.x - 2.0 * b.x + c.x) + f32::abs(a.y - 2.0 * b.y + c.y)
    };
    let bend = away(a, b, c).max(away(b, c, d));
    let parts = libm::ceilf(libm::sqrtf(0.75 * bend / flatness.max(0.01)));
    (parts as usize).clamp(1, 200)
}

impl Path {
    pub fn new(mode: i32) -> Self {
        Self {
            mode,
            is_apart: true,
            ..Self::default()
        }
    }

    fn push(&mut self, point: Point, kind: u8) {
        self.points.push(point);
        self.kinds.push(kind);
    }

    /// Lleva la pluma a un punto: con una recta, si la figura ya estaba empezada.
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

    /// Lo que venga después es otra figura.
    pub fn start(&mut self) {
        self.is_apart = true;
    }

    pub fn close(&mut self) {
        if let Some(kind) = self.kinds.last_mut() {
            *kind |= CLOSE;
        }
        self.is_apart = true;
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

    /// Parte de la elipse que cabe en un rectángulo, en grados y como las agujas del reloj.
    pub fn arc(&mut self, rect: Rect, start: f32, sweep: f32) {
        let sweep = sweep.clamp(-360.0, 360.0);
        let (wide, high) = (rect.width / 2.0, rect.height / 2.0);
        let middle = Point::new(rect.x + wide, rect.y + high);
        // El ángulo se mide en la elipse, no en el círculo del que sale.
        let real = |degrees: f32| {
            const TURN: f32 = core::f32::consts::TAU;
            let angle = degrees.to_radians();
            let real = libm::atan2f(wide * libm::sinf(angle), high * libm::cosf(angle));
            // Los dos caen en el mismo cuarto de vuelta.
            real + libm::roundf((angle - real) / TURN) * TURN
        };
        let (from, to) = (real(start), real(start + sweep));
        let count = libm::ceilf(sweep.abs() / 90.0).max(1.0);
        let step = (to - from) / count;
        let handle = 4.0 / 3.0 * libm::tanf(step / 4.0);
        for part in 0..count as usize {
            let one = from + step * part as f32;
            let other = one + step;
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

    /// Cada figura, con las curvas partidas en rectas.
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
                    let count = parts(curve, flatness);
                    let steps = (1..=count).map(|part| part as f32 / count as f32);
                    figure.points.extend(steps.map(|t| on_curve(curve, t)));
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

    /// Los polígonos que se rellenan, ya en píxeles.
    pub fn polygons(&self, matrix: &Matrix) -> Vec<Vec<Point>> {
        let figures = self.flatten(matrix, FLATNESS);
        figures.into_iter().map(|figure| figure.points).collect()
    }

    pub fn bounds(&self, matrix: &Matrix) -> Rect {
        let figures = self.flatten(matrix, FLATNESS);
        Rect::around(figures.into_iter().flat_map(|figure| figure.points))
    }

    /// El trazado para la biblioteca que engorda las líneas.
    pub fn build(&self) -> Option<tiny_skia_path::Path> {
        let mut builder = tiny_skia_path::PathBuilder::new();
        let mut index = 0;
        while let Some(point) = self.points.get(index) {
            let mut last = self.kinds[index];
            match (last & KIND, self.points.get(index..index + 3)) {
                (START, _) => builder.move_to(point.x, point.y),
                (CURVE, Some([a, b, c])) => {
                    builder.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y);
                    index += 2;
                    last = self.kinds[index];
                }
                _ => builder.line_to(point.x, point.y),
            }
            if last & CLOSE != 0 {
                builder.close();
            }
            index += 1;
        }
        builder.finish()
    }

    fn from_figures(figures: impl Iterator<Item = Figure>, mode: i32) -> Self {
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

/// El contorno de lo que tapan varias figuras juntas, sin las líneas de dentro. Solo si
/// todos los lados son horizontales o verticales, como en el texto elegido de un documento.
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
    // Qué casillas de la cuadrícula que forman están dentro.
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
        // Las de fuera por la izquierda o por arriba dan la vuelta y son enormes.
        column < columns && row < rows && inside[row * columns + column]
    };
    // Los lados entre una casilla de dentro y otra de fuera, con lo de dentro a la derecha.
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
        // Sin las esquinas que quedan en medio de un lado.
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

/// Un punto de la lista de un programa.
unsafe fn points(data: *const Point, count: i32) -> Result<Vec<Point>> {
    Ok(unsafe { list(data, count) }?.to_vec())
}

unsafe fn whole_points(data: *const WholePoint, count: i32) -> Result<Vec<Point>> {
    let points = unsafe { list(data, count) }?.iter();
    Ok(points.map(|&point| point.into()).collect())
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

    fn GdipAddPathArc(
        path: *mut Path, x: f32, y: f32, width: f32, height: f32, start: f32, sweep: f32,
    ) {
        at(path)?.arc(Rect::new(x, y, width, height), start, sweep);
    }

    fn GdipAddPathArcI(
        path: *mut Path, x: i32, y: i32, width: i32, height: i32, start: f32, sweep: f32,
    ) {
        at(path)?.arc(WholeRect { x, y, width, height }.into(), start, sweep);
    }

    fn GdipAddPathBezier(
        path: *mut Path, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32, x4: f32, y4: f32,
    ) {
        let curve = [(x1, y1), (x2, y2), (x3, y3), (x4, y4)];
        at(path)?.curve(curve.map(|(x, y)| Point::new(x, y)));
    }

    fn GdipAddPathRectangle(path: *mut Path, x: f32, y: f32, width: f32, height: f32) {
        at(path)?.rectangle(Rect::new(x, y, width, height));
    }

    fn GdipAddPathRectangleI(path: *mut Path, x: i32, y: i32, width: i32, height: i32) {
        at(path)?.rectangle(WholeRect { x, y, width, height }.into());
    }

    fn GdipAddPathEllipse(path: *mut Path, x: f32, y: f32, width: f32, height: f32) {
        at(path)?.ellipse(Rect::new(x, y, width, height));
    }

    fn GdipAddPathEllipseI(path: *mut Path, x: i32, y: i32, width: i32, height: i32) {
        at(path)?.ellipse(WholeRect { x, y, width, height }.into());
    }

    fn GdipAddPathPolygon(path: *mut Path, data: *const Point, count: i32) {
        at(path)?.polygon(&points(data, count)?);
    }

    fn GdipAddPathPolygonI(path: *mut Path, data: *const WholePoint, count: i32) {
        at(path)?.polygon(&whole_points(data, count)?);
    }

    fn GdipTransformPath(path: *mut Path, matrix: *const Matrix) {
        at(path)?.transform(&or_same(matrix));
    }

    fn GdipFlattenPath(path: *mut Path, matrix: *const Matrix, flatness: f32) {
        let path = at(path)?;
        let figures = path.flatten(&or_same(matrix), flatness);
        *path = Path::from_figures(figures.into_iter(), path.mode);
    }

    /// Deja solo el contorno. Con lados inclinados se queda como estaba.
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
        let matrix = or_same(matrix);
        let mut bounds = at(path)?.bounds(&matrix);
        if let Some(pen) = pen.as_ref() {
            let extra = pen.width * matrix.scale() / 2.0;
            bounds.x -= extra;
            bounds.y -= extra;
            bounds.width += extra * 2.0;
            bounds.height += extra * 2.0;
        }
        put(target, bounds)?;
    }
}
