//! Matrices: they rotate, stretch and move points.

use crate::{Failure, Point, Rect, WholePoint, WholeRect, api, at, discard, give, list, put};

/// `[m11, m12, m21, m22, dx, dy]`: `x' = x·m11 + y·m21 + dx`, `y' = x·m12 + y·m22 + dy`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Matrix(pub [f32; 6]);

/// `MatrixOrderAppend`: the new part is done after what the matrix already did.
const APPEND: i32 = 1;

impl Matrix {
    pub const SAME: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub const fn moving(x: f32, y: f32) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }

    /// The one that takes a rectangle to the parallelogram with those corners: the first one, the
    /// one on its right and the one below.
    pub fn between(from: Rect, [corner, right, below]: [Point; 3]) -> Option<Self> {
        if from.width == 0.0 || from.height == 0.0 {
            return None;
        }
        let to = Self([
            (right.x - corner.x) / from.width,
            (right.y - corner.y) / from.width,
            (below.x - corner.x) / from.height,
            (below.y - corner.y) / from.height,
            corner.x,
            corner.y,
        ]);
        Some(Self::moving(-from.x, -from.y).then(&to))
    }

    pub const fn scaling(x: f32, y: f32) -> Self {
        Self([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    pub fn turning(degrees: f32) -> Self {
        // Quarter turns, exact: otherwise, a rotated page would come out blurry.
        let quarters = degrees / 90.0;
        let (sin, cos) = if quarters == quarters as i32 as f32 {
            [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)]
                [(quarters as i32).rem_euclid(4) as usize]
        } else {
            let angle = degrees.to_radians();
            (libm::sinf(angle), libm::cosf(angle))
        };
        Self([cos, sin, -sin, cos, 0.0, 0.0])
    }

    /// Do this one, and then the other.
    pub fn then(&self, other: &Self) -> Self {
        let [a, b, c, d, x, y] = self.0;
        let [e, f, g, h, dx, dy] = other.0;
        Self([
            a * e + b * g,
            a * f + b * h,
            c * e + d * g,
            c * f + d * h,
            x * e + y * g + dx,
            x * f + y * h + dy,
        ])
    }

    pub fn join(&mut self, other: &Self, order: i32) {
        *self = match order {
            APPEND => self.then(other),
            _ => other.then(self),
        };
    }

    pub fn apply(&self, point: Point) -> Point {
        let [a, b, c, d, dx, dy] = self.0;
        Point::new(
            point.x * a + point.y * c + dx,
            point.x * b + point.y * d + dy,
        )
    }

    fn determinant(&self) -> f32 {
        let [a, b, c, d, ..] = self.0;
        a * d - b * c
    }

    pub fn inverse(&self) -> Option<Self> {
        let determinant = self.determinant();
        if determinant == 0.0 || !determinant.is_finite() {
            return None;
        }
        let [a, b, c, d, x, y] = self.0;
        Some(Self([
            d / determinant,
            -b / determinant,
            -c / determinant,
            a / determinant,
            (c * y - d * x) / determinant,
            (b * x - a * y) / determinant,
        ]))
    }

    /// How much a measurement grows, on average.
    pub fn scale(&self) -> f32 {
        libm::sqrtf(self.determinant().abs())
    }

    /// Straight sides are still horizontal and vertical.
    pub fn is_square(&self) -> bool {
        let [a, b, c, d, ..] = self.0;
        b == 0.0 && c == 0.0 || a == 0.0 && d == 0.0
    }
}

/// That of a program. Without one, the one that does nothing.
pub unsafe fn or_same(matrix: *const Matrix) -> Matrix {
    unsafe { matrix.as_ref() }.copied().unwrap_or(Matrix::SAME)
}

api! {
    fn GdipCreateMatrix(target: *mut *mut Matrix) {
        give(target, Matrix::SAME)?;
    }

    fn GdipCreateMatrix2(
        m11: f32, m12: f32, m21: f32, m22: f32, dx: f32, dy: f32, target: *mut *mut Matrix,
    ) {
        give(target, Matrix([m11, m12, m21, m22, dx, dy]))?;
    }

    fn GdipCloneMatrix(matrix: *mut Matrix, target: *mut *mut Matrix) {
        give(target, *at(matrix)?)?;
    }

    fn GdipDeleteMatrix(matrix: *mut Matrix) {
        discard(matrix)?;
    }

    fn GdipSetMatrixElements(
        matrix: *mut Matrix, m11: f32, m12: f32, m21: f32, m22: f32, dx: f32, dy: f32,
    ) {
        *at(matrix)? = Matrix([m11, m12, m21, m22, dx, dy]);
    }

    fn GdipGetMatrixElements(matrix: *mut Matrix, target: *mut [f32; 6]) {
        put(target, at(matrix)?.0)?;
    }

    fn GdipMultiplyMatrix(matrix: *mut Matrix, other: *mut Matrix, order: i32) {
        let other = *at(other)?;
        at(matrix)?.join(&other, order);
    }

    fn GdipTranslateMatrix(matrix: *mut Matrix, x: f32, y: f32, order: i32) {
        at(matrix)?.join(&Matrix::moving(x, y), order);
    }

    fn GdipScaleMatrix(matrix: *mut Matrix, x: f32, y: f32, order: i32) {
        at(matrix)?.join(&Matrix::scaling(x, y), order);
    }

    fn GdipRotateMatrix(matrix: *mut Matrix, degrees: f32, order: i32) {
        at(matrix)?.join(&Matrix::turning(degrees), order);
    }

    fn GdipShearMatrix(matrix: *mut Matrix, x: f32, y: f32, order: i32) {
        at(matrix)?.join(&Matrix([1.0, y, x, 1.0, 0.0, 0.0]), order);
    }

    fn GdipInvertMatrix(matrix: *mut Matrix) {
        let matrix = at(matrix)?;
        *matrix = matrix.inverse().ok_or(Failure::InvalidParameter)?;
    }

    fn GdipIsMatrixInvertible(matrix: *mut Matrix, answer: *mut i32) {
        put(answer, at(matrix)?.inverse().is_some() as i32)?;
    }

    fn GdipIsMatrixIdentity(matrix: *mut Matrix, answer: *mut i32) {
        put(answer, (*at(matrix)? == Matrix::SAME) as i32)?;
    }

    fn GdipIsMatrixEqual(one: *mut Matrix, other: *mut Matrix, answer: *mut i32) {
        put(answer, (*at(one)? == *at(other)?) as i32)?;
    }

    fn GdipTransformMatrixPoints(matrix: *mut Matrix, points: *mut Point, count: i32) {
        let matrix = at(matrix)?;
        for index in 0..list(points, count)?.len() {
            let point = &mut *points.add(index);
            *point = matrix.apply(*point);
        }
    }

    fn GdipTransformMatrixPointsI(matrix: *mut Matrix, points: *mut WholePoint, count: i32) {
        let matrix = at(matrix)?;
        for index in 0..list(points, count)?.len() {
            let point = &mut *points.add(index);
            let Point { x, y } = matrix.apply((*point).into());
            *point = WholePoint { x: round(x), y: round(y) };
        }
    }

    /// Like the previous one, without moving: it is for distances.
    fn GdipVectorTransformMatrixPoints(matrix: *mut Matrix, points: *mut Point, count: i32) {
        let [a, b, c, d, ..] = at(matrix)?.0;
        let matrix = Matrix([a, b, c, d, 0.0, 0.0]);
        for index in 0..list(points, count)?.len() {
            let point = &mut *points.add(index);
            *point = matrix.apply(*point);
        }
    }

    fn GdipVectorTransformMatrixPointsI(
        matrix: *mut Matrix, points: *mut WholePoint, count: i32,
    ) {
        let [a, b, c, d, ..] = at(matrix)?.0;
        let matrix = Matrix([a, b, c, d, 0.0, 0.0]);
        for index in 0..list(points, count)?.len() {
            let point = &mut *points.add(index);
            *point = matrix.apply((*point).into()).rounded();
        }
    }

    /// The one that takes a rectangle to a parallelogram: its first three corners are given.
    fn GdipCreateMatrix3(rect: *const Rect, points: *const Point, target: *mut *mut Matrix) {
        let rect = *rect.as_ref().ok_or(Failure::InvalidParameter)?;
        let points = points.cast::<[Point; 3]>().as_ref().ok_or(Failure::InvalidParameter)?;
        give(target, Matrix::between(rect, *points).ok_or(Failure::InvalidParameter)?)?;
    }

    fn GdipCreateMatrix3I(
        rect: *const WholeRect, points: *const WholePoint, target: *mut *mut Matrix,
    ) {
        let rect = *rect.as_ref().ok_or(Failure::InvalidParameter)?;
        let points = points.cast::<[WholePoint; 3]>().as_ref().ok_or(Failure::InvalidParameter)?;
        let matrix = Matrix::between(rect.into(), points.map(Point::from));
        give(target, matrix.ok_or(Failure::InvalidParameter)?)?;
    }
}

/// To the nearest integer; halves, up.
pub fn round(value: f32) -> i32 {
    libm::floorf(value + 0.5) as i32
}
