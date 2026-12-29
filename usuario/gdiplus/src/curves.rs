//! Curves that go through some points, and everything that is drawn without making a path first.

use crate::brush::Brush;
use crate::graphics::{Graphics, fill, rectangle, stroke};
use crate::path::{Path, WINDING, at_least};
use crate::pen::Pen;
use crate::{Failure, Point, Rect, Result, WholePoint, WholeRect, api, at, list};
use alloc::vec::Vec;

const TENSION: f32 = 0.5;

/// The points of the curves from each point to the next one. How much they bend depends on the
/// points at both sides.
pub fn through(points: &[Point], is_closed: bool, tension: f32) -> Vec<Point> {
    let count = points.len();
    let place = |at: isize| match is_closed {
        true => points[at.rem_euclid(count as isize) as usize],
        false => points[at.clamp(0, count as isize - 1) as usize],
    };
    let pull = |at: isize, side: f32| {
        let (before, here, after) = (place(at - 1), place(at), place(at + 1));
        let times = tension / 3.0 * side;
        Point::new(
            here.x + (after.x - before.x) * times,
            here.y + (after.y - before.y) * times,
        )
    };
    let mut result = alloc::vec![points[0]];
    let last = if is_closed { count } else { count - 1 };
    for at in 0..last as isize {
        result.extend([pull(at, 1.0), pull(at + 1, -1.0), place(at + 1)]);
    }
    result
}

unsafe fn open<P: Copy + Into<Point>>(
    path: &mut Path,
    points: *const P,
    count: i32,
    part: Option<(i32, i32)>,
    tension: f32,
) -> Result {
    let points = unsafe { at_least(points, count, 2) }?;
    let (offset, segments) = part.unwrap_or((0, count - 1));
    if offset < 0 || segments < 1 || segments > count - 1 - offset {
        return Err(Failure::InvalidParameter);
    }
    let (first, last) = (offset as usize * 3, (offset + segments) as usize * 3);
    path.curves(&through(&points, false, tension)[first..=last]);
    Ok(())
}

unsafe fn closed<P: Copy + Into<Point>>(
    path: &mut Path,
    points: *const P,
    count: i32,
    tension: f32,
) -> Result {
    let points = unsafe { at_least(points, count, 3) }?;
    path.start();
    path.curves(&through(&points, true, tension));
    path.close();
    Ok(())
}

/// Makes a path, to be used at once.
fn with(mode: i32, make: impl FnOnce(&mut Path) -> Result) -> Result<Path> {
    let mut path = Path::new(mode);
    make(&mut path)?;
    Ok(path)
}

macro_rules! through {
    ($($point:ty: $add:ident $add_2:ident $add_3:ident $add_closed:ident $add_closed_2:ident
        $draw:ident $draw_2:ident $draw_3:ident $draw_closed:ident $draw_closed_2:ident
        $fill_closed:ident $fill_closed_2:ident $draw_beziers:ident $fill_polygon:ident;)*) => {
    api! { $(
        fn $add(path: *mut Path, points: *const $point, count: i32) {
            open(at(path)?, points, count, None, TENSION)?;
        }

        fn $add_2(path: *mut Path, points: *const $point, count: i32, tension: f32) {
            open(at(path)?, points, count, None, tension)?;
        }

        fn $add_3(
            path: *mut Path, points: *const $point, count: i32, offset: i32, segments: i32,
            tension: f32,
        ) {
            open(at(path)?, points, count, Some((offset, segments)), tension)?;
        }

        fn $add_closed(path: *mut Path, points: *const $point, count: i32) {
            closed(at(path)?, points, count, TENSION)?;
        }

        fn $add_closed_2(path: *mut Path, points: *const $point, count: i32, tension: f32) {
            closed(at(path)?, points, count, tension)?;
        }

        fn $draw(graphics: *mut Graphics, pen: *mut Pen, points: *const $point, count: i32) {
            let path = with(WINDING, |path| open(path, points, count, None, TENSION))?;
            stroke(graphics, pen, &path)?;
        }

        fn $draw_2(
            graphics: *mut Graphics, pen: *mut Pen, points: *const $point, count: i32,
            tension: f32,
        ) {
            let path = with(WINDING, |path| open(path, points, count, None, tension))?;
            stroke(graphics, pen, &path)?;
        }

        fn $draw_3(
            graphics: *mut Graphics, pen: *mut Pen, points: *const $point, count: i32,
            offset: i32, segments: i32, tension: f32,
        ) {
            let part = Some((offset, segments));
            let path = with(WINDING, |path| open(path, points, count, part, tension))?;
            stroke(graphics, pen, &path)?;
        }

        fn $draw_closed(
            graphics: *mut Graphics, pen: *mut Pen, points: *const $point, count: i32,
        ) {
            let path = with(WINDING, |path| closed(path, points, count, TENSION))?;
            stroke(graphics, pen, &path)?;
        }

        fn $draw_closed_2(
            graphics: *mut Graphics, pen: *mut Pen, points: *const $point, count: i32,
            tension: f32,
        ) {
            let path = with(WINDING, |path| closed(path, points, count, tension))?;
            stroke(graphics, pen, &path)?;
        }

        fn $fill_closed(
            graphics: *mut Graphics, brush: *mut Brush, points: *const $point, count: i32,
        ) {
            let path = with(0, |path| closed(path, points, count, TENSION))?;
            fill(graphics, brush, &path)?;
        }

        fn $fill_closed_2(
            graphics: *mut Graphics, brush: *mut Brush, points: *const $point, count: i32,
            tension: f32, mode: i32,
        ) {
            let path = with(mode, |path| closed(path, points, count, tension))?;
            fill(graphics, brush, &path)?;
        }

        fn $draw_beziers(
            graphics: *mut Graphics, pen: *mut Pen, points: *const $point, count: i32,
        ) {
            if count % 3 != 1 {
                return Err(Failure::InvalidParameter);
            }
            let mut path = Path::new(WINDING);
            path.curves(&at_least(points, count, 4)?);
            stroke(graphics, pen, &path)?;
        }

        fn $fill_polygon(
            graphics: *mut Graphics, brush: *mut Brush, points: *const $point, count: i32,
        ) {
            let mut path = Path::new(0);
            path.polygon(&at_least(points, count, 3)?);
            fill(graphics, brush, &path)?;
        }
    )* } };
}

through! {
    Point: GdipAddPathCurve GdipAddPathCurve2 GdipAddPathCurve3 GdipAddPathClosedCurve
        GdipAddPathClosedCurve2 GdipDrawCurve GdipDrawCurve2 GdipDrawCurve3 GdipDrawClosedCurve
        GdipDrawClosedCurve2 GdipFillClosedCurve GdipFillClosedCurve2 GdipDrawBeziers
        GdipFillPolygon2;
    WholePoint: GdipAddPathCurveI GdipAddPathCurve2I GdipAddPathCurve3I GdipAddPathClosedCurveI
        GdipAddPathClosedCurve2I GdipDrawCurveI GdipDrawCurve2I GdipDrawCurve3I
        GdipDrawClosedCurveI GdipDrawClosedCurve2I GdipFillClosedCurveI GdipFillClosedCurve2I
        GdipDrawBeziersI GdipFillPolygon2I;
}

macro_rules! within {
    ($($number:ty, $rect:ty: $arc:ident $pie:ident $fill_pie:ident $rectangles:ident
        $bezier:ident;)*) => { api! { $(
        fn $arc(
            graphics: *mut Graphics, pen: *mut Pen, x: $number, y: $number, width: $number,
            height: $number, start: f32, sweep: f32,
        ) {
            let mut path = Path::new(WINDING);
            path.arc(Rect::new(x as f32, y as f32, width as f32, height as f32), start, sweep);
            stroke(graphics, pen, &path)?;
        }

        fn $pie(
            graphics: *mut Graphics, pen: *mut Pen, x: $number, y: $number, width: $number,
            height: $number, start: f32, sweep: f32,
        ) {
            let mut path = Path::new(WINDING);
            path.pie(Rect::new(x as f32, y as f32, width as f32, height as f32), start, sweep);
            stroke(graphics, pen, &path)?;
        }

        fn $fill_pie(
            graphics: *mut Graphics, brush: *mut Brush, x: $number, y: $number, width: $number,
            height: $number, start: f32, sweep: f32,
        ) {
            let mut path = Path::new(WINDING);
            path.pie(Rect::new(x as f32, y as f32, width as f32, height as f32), start, sweep);
            fill(graphics, brush, &path)?;
        }

        fn $rectangles(graphics: *mut Graphics, pen: *mut Pen, rects: *const $rect, count: i32) {
            for &rect in list(rects, count)? {
                stroke(graphics, pen, &rectangle(rect.into()))?;
            }
        }

        fn $bezier(
            graphics: *mut Graphics, pen: *mut Pen, x1: $number, y1: $number, x2: $number,
            y2: $number, x3: $number, y3: $number, x4: $number, y4: $number,
        ) {
            let curve = [(x1, y1), (x2, y2), (x3, y3), (x4, y4)];
            let mut path = Path::new(WINDING);
            path.curves(&curve.map(|(x, y)| Point::new(x as f32, y as f32)));
            stroke(graphics, pen, &path)?;
        }
    )* } };
}

within! {
    f32, Rect: GdipDrawArc GdipDrawPie GdipFillPie GdipDrawRectangles GdipDrawBezier;
    i32, WholeRect: GdipDrawArcI GdipDrawPieI GdipFillPieI GdipDrawRectanglesI GdipDrawBezierI;
}
