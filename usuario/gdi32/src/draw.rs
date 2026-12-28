//! Lines and shapes.

use crate::blit::{combine, pattern};
use crate::matrix::{Matrix, spot};
use crate::objects::{Pen, Table, table};
use crate::path::{Paint, Path, capture, extend, paint};
use crate::record;
use crate::region::Region;
use crate::{Bool, FALSE, INVALID_HANDLE, Point, TRUE, fail};
use alloc::vec::Vec;
use comun::window::Rect;

/// Fills areas of the bitmap with the brush of the context. `rop` cannot depend on any source.
pub fn fill(table: &mut Table, context: u64, areas: &[Rect], rop: u8) -> Bool {
    let Some(brush) = pattern(table, context) else {
        return fail(INVALID_HANDLE);
    };
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let visible = target.visible();
    let whole = target.area;
    areas
        .iter()
        .for_each(|area| target.mark(&area.intersect(&whole)));
    let bitmap = target.bitmap;
    let uses_brush = rop >> 4 != rop & 0xF;
    let solid = match brush_color(table, context) {
        Some(color) if rop == 0xF0 => Some(color),
        _ => None,
    };
    let Some(target) = table.bitmap(bitmap) else {
        return TRUE;
    };
    let to_mono = target.is_mono();
    for area in areas {
        for part in &visible {
            let part = part.intersect(area);
            for y in part.top..part.bottom {
                if let (Some(color), Some(row)) = (solid, target.direct(y)) {
                    let (start, count) = (part.left as usize, part.width() as usize);
                    // SAFETY: the area fits in the bitmap.
                    unsafe { core::slice::from_raw_parts_mut(row.add(start), count) }.fill(color);
                    continue;
                }
                for x in part.left..part.right {
                    let color = brush(x, y);
                    if color.is_none() && uses_brush {
                        continue;
                    }
                    let mut color = color.unwrap_or(0);
                    if to_mono {
                        // It keeps the tone: light is one.
                        color = ((color & 0xFF_FFFF == 0xFF_FFFF) as u32).wrapping_neg();
                    }
                    target.write(x, y, combine(rop, color, 0, target.read(x, y)));
                }
            }
        }
    }
    TRUE
}

/// The color of the brush, if it has a single one.
fn brush_color(table: &mut Table, context: u64) -> Option<u32> {
    use crate::objects::BrushKind;
    let state = &table.context(context)?.state;
    let (brush, color) = (state.brush, state.brush_color);
    match table.brush(brush)?.kind {
        BrushKind::Solid(color) => Some(color),
        BrushKind::Context => Some(color),
        _ => None,
    }
}

/// From a `SetROP2` mode to the equivalent operation with the brush.
pub fn rop_of(mode: i32) -> u8 {
    let bits = (mode - 1) as u8 & 0xF;
    let low = bits & 3;
    let high = bits >> 2;
    (high | high << 2) << 4 | low | low << 2
}

/// Fills with the brush and the mode of the context.
pub fn fill_region(table: &mut Table, context: u64, region: &Region) -> Bool {
    let mode = match table.context(context) {
        Some(context) => context.state.rop,
        None => return fail(INVALID_HANDLE),
    };
    fill(table, context, &region.0, rop_of(mode))
}

/// The pen of a context with its color, or `None` if it does not paint.
pub fn pen_of(table: &mut Table, context: u64) -> Option<Pen> {
    let state = &table.context(context)?.state;
    let (pen, color) = (state.pen, state.pen_color);
    let mut pen = table.pen(pen)?;
    if pen.of_context {
        pen.color = color;
    }
    (pen.style != Pen::NULL).then_some(pen)
}

/// Paints points with the pen. Those that give `false` are gaps in a dashed line.
fn plot(
    table: &mut Table,
    context: u64,
    pen: &Pen,
    points: impl Iterator<Item = (i32, i32, bool)>,
) {
    let Some(target) = table.context(context) else {
        return;
    };
    let visible = target.visible();
    let rop = rop_of(target.state.rop);
    let gaps = (!target.state.transparent).then_some(target.state.back_color);
    let bitmap = target.bitmap;
    let mut changed = Rect::default();
    if let Some(target) = table.bitmap(bitmap) {
        let to_mono = target.is_mono();
        for (x, y, on) in points {
            let color = if on { Some(pen.color) } else { gaps };
            let Some(mut color) = color else {
                continue;
            };
            if to_mono {
                color = ((color == 0xFF_FFFF) as u32).wrapping_neg();
            }
            if visible.iter().any(|area| area.contains(x, y)) {
                target.write(x, y, combine(rop, color, 0, target.read(x, y)));
                changed = changed.union(&Rect::sized(x, y, 1, 1));
            }
        }
    }
    if let Some(target) = table.context(context) {
        target.mark(&changed);
    }
}

/// Paints an area with the color of the pen.
pub fn plot_region(table: &mut Table, context: u64, pen: &Pen, region: &Region) {
    let Some(target) = table.context(context) else {
        return;
    };
    let region = region.intersect(&Region(target.visible()));
    let points = region.0.iter().flat_map(|area| {
        let area = *area;
        (area.top..area.bottom)
            .flat_map(move |y| (area.left..area.right).map(move |x| (x, y, true)))
    });
    plot(table, context, pen, points);
}

/// Pixels of a line, without the last one. On ties it takes the top one or the left one.
fn line(from: Point, to: Point) -> impl Iterator<Item = (i32, i32)> {
    let (dx, dy) = ((to.x - from.x) as i64, (to.y - from.y) as i64);
    let length = dx.abs().max(dy.abs());
    let along = move |start: i32, delta: i64, step: i64| {
        if delta.abs() == length {
            return start + (delta.signum() * step) as i32;
        }
        // Rounds `delta * step / length`, taking halves down.
        let twice = 2 * delta * step - length;
        start + twice.div_euclid(2 * length) as i32 + (twice.rem_euclid(2 * length) != 0) as i32
    };
    (0..length).map(move |step| (along(from.x, dx, step), along(from.y, dy, step)))
}

/// Draws connected lines, with the points already in the bitmap.
fn polyline(table: &mut Table, context: u64, points: &[Point]) {
    let Some(pen) = pen_of(table, context) else {
        return;
    };
    let is_plain = table.context(context).is_some_and(|c| c.plain().is_some());
    if pen.width > 1 && (pen.extended || !is_plain) {
        let path = Path::lines(points.iter().copied().map(spot), false);
        return paint(table, context, &path, Paint::Stroke);
    }
    let segments = points.windows(2);
    if pen.width > 1 {
        // Moves a circle as wide as the pen along the whole line.
        let (width, before) = (pen.width, pen.width / 2);
        let mut whole = Region::default();
        for pair in segments {
            let (from, to) = (pair[0], pair[1]);
            if from.x == to.x || from.y == to.y {
                let area = Rect::new(
                    from.x.min(to.x),
                    from.y.min(to.y),
                    from.x.max(to.x) + 1,
                    from.y.max(to.y) + 1,
                );
                let after = width - 1 - before;
                let area = Rect::new(
                    area.left - before,
                    area.top - before,
                    area.right + after,
                    area.bottom + after,
                );
                whole = whole.union(&rounded(
                    Rect::new(area.left, area.top, area.right, area.bottom),
                    width,
                    width,
                ));
                continue;
            }
            let (dx, dy) = ((to.x - from.x) as i64, (to.y - from.y) as i64);
            let square = dx * dx + dy * dy;
            let length = square.isqrt().max(1);
            // Half the width, perpendicular to the line, in sixteenths.
            let across = |delta: i64| (delta * width as i64 * 8 / length) as i32;
            let (nx, ny) = (across(-dy), across(dx));
            let corner = |point: Point, sign: i32| Point {
                x: point.x * 16 + nx * sign,
                y: point.y * 16 + ny * sign,
            };
            let quad = [
                corner(from, 1),
                corner(to, 1),
                corner(to, -1),
                corner(from, -1),
            ];
            whole = whole.union(&scan(&quad, true, 16));
            for end in [from, to] {
                let circle = Rect::sized(end.x - before, end.y - before, width, width);
                whole = whole.union(&ellipse(circle));
            }
        }
        plot_region(table, context, &pen, &whole);
        return;
    }
    thin(table, context, &pen, points);
}

/// The same, one pixel wide.
pub fn thin(table: &mut Table, context: u64, pen: &Pen, points: &[Point]) {
    let segments = points.windows(2);
    let dashes = pen.thin_dashes();
    let period: u32 = dashes.iter().sum();
    let is_on = |step: usize| {
        if period == 0 {
            return true;
        }
        let mut at = step as u32 % period;
        for (index, &length) in dashes.iter().enumerate() {
            if at < length {
                return index % 2 == 0;
            }
            at -= length;
        }
        true
    };
    let pixels = segments.flat_map(|pair| line(pair[0], pair[1])).enumerate();
    let pixels = pixels.map(|(step, (x, y))| (x, y, is_on(step)));
    plot(table, context, pen, pixels);
}

/// Pixels of each row whose center falls in the ellipse that fills `area`.
fn ellipse_spans(width: i32, height: i32) -> impl Iterator<Item = (i32, i32)> {
    (0..height).map(move |row| {
        let (w, h) = (width as i64, height as i64);
        let y = 2 * row as i64 + 1 - h;
        // (x / w)² + (y / h)² <= 1, with everything multiplied by two.
        let reach = ((h * h - y * y) * w * w / (h * h)).max(0).isqrt();
        let left = (w - reach) / 2;
        (left as i32, (w - left) as i32)
    })
}

pub fn ellipse(area: Rect) -> Region {
    let (width, height) = (area.width(), area.height());
    if area.is_empty() {
        return Region::default();
    }
    let spans = ellipse_spans(width, height);
    let spans = spans.map(|(left, right)| (area.left + left, area.left + right));
    Region::rows(area.top, spans)
}

/// Rectangle with the corners of an ellipse of that width and height.
pub fn rounded(area: Rect, width: i32, height: i32) -> Region {
    let (width, height) = (
        width.abs().min(area.width()),
        height.abs().min(area.height()),
    );
    if width <= 1 || height <= 1 {
        return Region::rectangle(area);
    }
    let corners: Vec<(i32, i32)> = ellipse_spans(width, height).collect();
    let half = height / 2;
    let spans = (0..area.height()).map(|row| {
        let from_bottom = area.height() - 1 - row;
        let at = if row < half {
            row
        } else if from_bottom < half {
            height - 1 - from_bottom
        } else {
            half
        };
        let inset = corners[at as usize].0;
        (area.left + inset, area.right - inset)
    });
    Region::rows(area.top, spans)
}

/// Polygon fill: for each row, the pixels between one side and another.
pub fn polygon(points: &[Point], winding: bool) -> Region {
    scan(points, winding, 1)
}

/// Like `polygon`, with the points multiplied by `scale`.
fn scan(points: &[Point], winding: bool, scale: i32) -> Region {
    let top = points.iter().map(|p| p.y).min().unwrap_or(0);
    let bottom = points.iter().map(|p| p.y).max().unwrap_or(0);
    let first = top.div_euclid(scale) + (top.rem_euclid(scale) != 0) as i32;
    let mut areas = Vec::new();
    let mut row = first;
    while row * scale < bottom {
        let y = row * scale;
        let mut crossings: Vec<(i32, i32)> = Vec::new();
        for (index, from) in points.iter().enumerate() {
            let to = points[(index + 1) % points.len()];
            let (upper, lower, direction) = match from.y <= to.y {
                true => (*from, to, 1),
                false => (to, *from, -1),
            };
            if upper.y <= y && y < lower.y {
                let run = (lower.x - upper.x) as i64 * (y - upper.y) as i64;
                let divisor = (lower.y - upper.y) as i64;
                // It is rounded up: the first pixel that is inside.
                let x = (upper.x as i64 * divisor + run + divisor * scale as i64 - 1)
                    .div_euclid(divisor * scale as i64);
                crossings.push((x as i32, direction));
            }
        }
        crossings.sort_unstable();
        let mut inside = 0;
        for pair in crossings.windows(2) {
            inside += if winding { pair[0].1 } else { 1 };
            let filled = if winding {
                inside != 0
            } else {
                inside % 2 != 0
            };
            if filled && pair[0].0 < pair[1].0 {
                areas.push(Rect::new(pair[0].0, row, pair[1].0, row + 1));
            }
        }
        row += 1;
    }
    Region(areas)
}

/// Removes one pixel from each side of a shape without holes.
fn shrink(region: &Region) -> Region {
    let bounds = region.bounds();
    let mut spans = alloc::vec![(0, 0); bounds.height() as usize + 2];
    for area in &region.0 {
        for y in area.top..area.bottom {
            spans[(y - bounds.top) as usize + 1] = (area.left, area.right);
        }
    }
    let rows = spans.windows(3).map(|near| {
        let (above, at, below) = (near[0], near[1], near[2]);
        if above.0 >= above.1 || below.0 >= below.1 {
            return (0, 0);
        }
        (
            (at.0 + 1).max(above.0).max(below.0),
            (at.1 - 1).min(above.1).min(below.1),
        )
    });
    Region::rows(bounds.top, rows)
}

/// The shapes that fill a rectangle.
#[derive(Clone, Copy)]
enum Shape {
    Rectangle,
    /// With the corners of an ellipse of that width and height.
    Rounded(i32, i32),
    Ellipse,
}

impl Shape {
    fn region(&self, area: Rect) -> Region {
        match *self {
            Self::Rectangle => Region::rectangle(area),
            Self::Rounded(width, height) => rounded(area, width, height),
            Self::Ellipse => ellipse(area),
        }
    }

    fn path(&self, area: &Rect) -> Path {
        match *self {
            Self::Rectangle => Path::rectangle(area),
            Self::Rounded(width, height) => Path::rounded(area, width, height),
            Self::Ellipse => Path::ellipse(area),
        }
    }
}

/// With the edges in order.
fn ordered(area: Rect) -> Rect {
    Rect::new(
        area.left.min(area.right),
        area.top.min(area.bottom),
        area.left.max(area.right),
        area.top.max(area.bottom),
    )
}

/// Fills a shape with the brush and gives it its border with the pen.
fn figure(context: u64, shape: Shape, area: Rect) -> Bool {
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    // In the usual mode the right and bottom edges are not drawn.
    let less = !target.state.mapping.advanced as i32;
    let inside = |area: Rect| {
        let area = ordered(area);
        Rect::new(area.left, area.top, area.right - less, area.bottom - less)
    };
    let (matrix, is_plain) = (target.matrix(), target.plain().is_some());
    let placed = target.place_area(&area);
    let make = |matrix: &Matrix| shape.path(&inside(area)).moved(matrix);
    if capture(&mut table, context, make) {
        return TRUE;
    }
    let pen = pen_of(&mut table, context);
    let wide = pen.is_some_and(|pen| pen.geometric && pen.width > 1);
    if !matrix.is_straight() || wide {
        let path = shape.path(&inside(area)).moved(&matrix);
        paint(&mut table, context, &path, Paint::Both);
        return TRUE;
    }
    let shape = match shape {
        Shape::Rounded(width, height) if !is_plain => {
            let scaled = |size: i32, by: f64| crate::matrix::round(size as f64 * by);
            Shape::Rounded(scaled(width, matrix.a), scaled(height, matrix.d))
        }
        shape => shape,
    };
    let area = ordered(placed);
    let Some(mut pen) = pen else {
        // Without a border, the shape is one pixel smaller.
        let area = Rect::new(area.left, area.top, area.right - 1, area.bottom - 1);
        return fill_region(&mut table, context, &shape.region(area));
    };
    if !is_plain {
        pen.width = crate::matrix::round(pen.width as f64 * matrix.growth());
    }
    let before = pen.width.max(1) / 2;
    let after = (pen.width.max(1) - 1) / 2;
    let area = match pen.width {
        // A single point is a line of zero length.
        0 | 1 if area.width() == 1 && area.height() == 1 => return TRUE,
        0 | 1 => area,
        _ if pen.style == Pen::INSIDE => area,
        _ => Rect::new(
            area.left - before,
            area.top - before,
            area.right + after,
            area.bottom + after,
        ),
    };
    let outer = shape.region(area);
    let mut inner = outer.clone();
    for _ in 0..pen.width.max(1) {
        inner = if inner.0.is_empty() {
            inner
        } else {
            shrink(&inner)
        };
    }
    fill_region(&mut table, context, &inner);
    plot_region(&mut table, context, &pen, &outer.subtract(&inner));
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn Rectangle(
    context: u64,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> Bool {
    let area = Rect::new(left, top, right, bottom);
    record::area(context, record::RECTANGLE, &area, &[]);
    figure(context, Shape::Rectangle, area)
}

#[unsafe(no_mangle)]
pub extern "system" fn RoundRect(
    context: u64,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    width: i32,
    height: i32,
) -> Bool {
    let area = Rect::new(left, top, right, bottom);
    record::area(context, record::ROUND_RECT, &area, &[width, height]);
    figure(context, Shape::Rounded(width, height), area)
}

#[unsafe(no_mangle)]
pub extern "system" fn Ellipse(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> Bool {
    let area = Rect::new(left, top, right, bottom);
    record::area(context, record::ELLIPSE, &area, &[]);
    figure(context, Shape::Ellipse, area)
}

/// How arcs end.
#[derive(Clone, Copy, PartialEq)]
enum Ending {
    Open,
    /// Joined by a straight line.
    Chord,
    /// With two straight lines to the center.
    Pie,
}

/// The arc of an ellipse between the lines that go from the center to two points.
fn arc_path(area: &Rect, from: Point, to: Point, clockwise: bool, ending: Ending) -> Path {
    use core::f64::consts::TAU;
    let (rx, ry) = (area.width() as f64 / 2.0, area.height() as f64 / 2.0);
    let center = (area.left as f64 + rx, area.top as f64 + ry);
    let angle = |point: Point| {
        let (x, y) = (point.x as f64 - center.0, point.y as f64 - center.1);
        libm::atan2(-y / ry.max(1e-9), x / rx.max(1e-9))
    };
    let start = angle(from);
    let mut sweep = libm::fmod(angle(to) - start, TAU);
    if clockwise && sweep >= 0.0 {
        sweep -= TAU;
    } else if !clockwise && sweep <= 0.0 {
        sweep += TAU;
    }
    let mut path = Path::default();
    path.arc(area, start, sweep, false);
    if ending == Ending::Pie {
        path.line(center);
    }
    if ending != Ending::Open {
        path.close();
    }
    path
}

fn arc(context: u64, area: Rect, from: Point, to: Point, ending: Ending) -> Bool {
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let less = !target.state.mapping.advanced as i32;
    let area = ordered(area);
    let area = Rect::new(area.left, area.top, area.right - less, area.bottom - less);
    if area.is_empty() {
        return TRUE;
    }
    let path = arc_path(&area, from, to, target.state.clockwise, ending);
    let matrix = target.matrix();
    if capture(&mut table, context, |matrix| path.clone().moved(matrix)) {
        return TRUE;
    }
    let how = match ending {
        Ending::Open => Paint::Stroke,
        _ => Paint::Both,
    };
    paint(&mut table, context, &path.moved(&matrix), how);
    TRUE
}

/// The ones that give the arc with a rectangle and two points.
macro_rules! arcs {
    ($($name:ident $record:ident $ending:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(
            context: u64,
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
            x1: i32,
            y1: i32,
            x2: i32,
            y2: i32,
        ) -> Bool {
            let area = Rect::new(left, top, right, bottom);
            record::area(context, record::$record, &area, &[x1, y1, x2, y2]);
            let (from, to) = (Point { x: x1, y: y1 }, Point { x: x2, y: y2 });
            arc(context, area, from, to, Ending::$ending)
        }
    )* };
}

arcs! {
    Arc ARC Open;
    Chord CHORD Chord;
    Pie PIE Pie;
}

/// Joins the current position with a path that starts somewhere else, and leaves the position at
/// `end`.
fn continue_with(context: u64, path: Path, end: Point) -> Bool {
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let (matrix, inner) = (target.matrix(), target.state.mapping.matrix());
    let from = target.state.position;
    let captured = extend(&mut table, context, |to, _| {
        // The first point no longer opens a figure: it is reached with a straight line.
        let placed = path.clone().moved(&inner);
        let mut points = placed.points.into_iter();
        if let Some(first) = points.next() {
            to.line(first.0);
        }
        to.points.extend(points);
    });
    if !captured {
        let mut whole = Path::default();
        whole.start(spot(from));
        let mut points = path.points.iter();
        if let Some(first) = points.next() {
            whole.line(first.0);
        }
        whole.points.extend(points);
        paint(&mut table, context, &whole.moved(&matrix), Paint::Stroke);
    }
    if let Some(target) = table.context(context) {
        target.state.position = end;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ArcTo(
    context: u64,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
) -> Bool {
    let area = Rect::new(left, top, right, bottom);
    record::area(context, record::ARC_TO, &area, &[x1, y1, x2, y2]);
    let clockwise = {
        let mut table = table();
        let Some(target) = table.context(context) else {
            return fail(INVALID_HANDLE);
        };
        target.state.clockwise
    };
    let (from, to) = (Point { x: x1, y: y1 }, Point { x: x2, y: y2 });
    let area = ordered(area);
    if area.is_empty() {
        return TRUE;
    }
    let path = arc_path(&area, from, to, clockwise, Ending::Open);
    let end = path
        .points
        .last()
        .map_or(from, |last| crate::matrix::whole(last.0));
    continue_with(context, path, end)
}

/// A straight line and a circular arc, with the angles in degrees.
#[unsafe(no_mangle)]
pub extern "system" fn AngleArc(
    context: u64,
    x: i32,
    y: i32,
    radius: u32,
    start: f32,
    sweep: f32,
) -> Bool {
    record::angle_arc(context, x, y, radius, start, sweep);
    let radius = radius.min(1 << 28) as i32;
    let area = Rect::new(x - radius, y - radius, x + radius, y + radius);
    let mut path = Path::default();
    let (start, sweep) = ((start as f64).to_radians(), (sweep as f64).to_radians());
    path.arc(&area, start, sweep, false);
    let end = path
        .points
        .last()
        .map_or(Point { x, y }, |last| crate::matrix::whole(last.0));
    continue_with(context, path, end)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetArcDirection(context: u64, direction: i32) -> i32 {
    const COUNTER: i32 = 1;
    const CLOCKWISE: i32 = 2;
    if !matches!(direction, COUNTER | CLOCKWISE) {
        return fail(crate::INVALID_PARAMETER);
    }
    record::number(context, record::SET_ARC_DIRECTION, direction as u32);
    let mut table = table();
    match table.context(context) {
        Some(context) => {
            let clockwise = direction == CLOCKWISE;
            COUNTER + core::mem::replace(&mut context.state.clockwise, clockwise) as i32
        }
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetArcDirection(context: u64) -> i32 {
    match table().context(context) {
        Some(context) => 1 + context.state.clockwise as i32,
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetMiterLimit(context: u64, limit: f32, old: *mut f32) -> Bool {
    if limit < 1.0 {
        return fail(crate::INVALID_PARAMETER);
    }
    record::number(context, record::SET_MITER_LIMIT, limit.to_bits());
    let mut table = table();
    let Some(context) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let before = core::mem::replace(&mut context.state.miter, limit);
    if !old.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { old.write_unaligned(before) };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMiterLimit(context: u64, target: *mut f32) -> Bool {
    match table().context(context) {
        Some(context) if !target.is_null() => {
            // SAFETY: the caller guarantees it.
            unsafe { target.write_unaligned(context.state.miter) };
            TRUE
        }
        _ => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn LineTo(context: u64, x: i32, y: i32) -> Bool {
    record::point(context, record::LINE_TO, x, y);
    let mut table = table();
    let to = Point { x, y };
    let captured = extend(&mut table, context, |path, place| path.line(place(to)));
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let from = core::mem::replace(&mut target.state.position, to);
    if !captured {
        let ends = [target.place(from), target.place(to)];
        polyline(&mut table, context, &ends);
    }
    TRUE
}

unsafe fn all_points<'a>(points: *const Point, count: i32) -> &'a [Point] {
    if points.is_null() || count <= 0 {
        return &[];
    }
    // SAFETY: the caller guarantees that there are `count`.
    unsafe { core::slice::from_raw_parts(points, count as usize) }
}

/// Points of the program, in the bitmap.
fn placed(table: &mut Table, context: u64, points: &[Point]) -> Vec<Point> {
    match table.context(context) {
        Some(context) => points.iter().map(|&point| context.place(point)).collect(),
        None => Vec::new(),
    }
}

/// The straight lines of some points, in a path.
fn lines(points: &[Point], closed: bool) -> impl FnOnce(&Matrix) -> Path {
    move |matrix| Path::lines(points.iter().copied().map(spot), closed).moved(matrix)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Polyline(context: u64, points: *const Point, count: i32) -> Bool {
    let points = unsafe { all_points(points, count) };
    record::points(context, record::POLYLINE, points);
    let mut table = table();
    if table.context(context).is_none() {
        return fail(INVALID_HANDLE);
    }
    if points.len() < 2 {
        return fail(crate::INVALID_PARAMETER);
    }
    if !capture(&mut table, context, lines(points, false)) {
        let points = placed(&mut table, context, points);
        polyline(&mut table, context, &points);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolylineTo(context: u64, points: *const Point, count: u32) -> Bool {
    let points = unsafe { all_points(points, count as i32) };
    record::points(context, record::POLYLINE_TO, points);
    let _paused = record::pause(context);
    for point in points {
        if LineTo(context, point.x, point.y) == FALSE {
            return FALSE;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Polygon(context: u64, points: *const Point, count: i32) -> Bool {
    let points = unsafe { all_points(points, count) };
    record::points(context, record::POLYGON, points);
    polygons(context, points, &[count])
}

/// Draws several polygons at once: `counts` says how many points each one has.
fn polygons(context: u64, points: &[Point], counts: &[i32]) -> Bool {
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let (winding, limit) = (target.state.fill_winding, target.area);
    let mut all = Vec::new();
    let mut rest = points;
    for &count in counts {
        let count = count.max(0) as usize;
        if count < 2 || count > rest.len() {
            return fail(crate::INVALID_PARAMETER);
        }
        let (these, others) = rest.split_at(count);
        all.push(these);
        rest = others;
    }
    let whole = |matrix: &Matrix| {
        let mut path = Path::default();
        all.iter()
            .for_each(|points| path.add(lines(points, true)(matrix)));
        path
    };
    if capture(&mut table, context, whole) {
        return TRUE;
    }
    let mut all: Vec<Vec<Point>> = all
        .iter()
        .map(|points| placed(&mut table, context, points))
        .collect();
    let region = match &all[..] {
        [points] => polygon(points, winding),
        _ => {
            let spots: Vec<Vec<_>> = all
                .iter()
                .map(|points| points.iter().copied().map(spot).collect())
                .collect();
            crate::path::fill(spots.iter().map(|points| &points[..]), winding, &limit)
        }
    };
    fill_region(&mut table, context, &region);
    for points in &mut all {
        points.push(points[0]);
        polyline(&mut table, context, points);
    }
    TRUE
}

/// How many points there are in total.
fn total(counts: &[i32]) -> i32 {
    counts
        .iter()
        .fold(0, |all, &count| all.saturating_add(count.max(0)))
}

unsafe fn all_counts<'a>(counts: *const i32, count: i32) -> &'a [i32] {
    if counts.is_null() || count <= 0 {
        return &[];
    }
    // SAFETY: the caller guarantees that there are `count`.
    unsafe { core::slice::from_raw_parts(counts, count as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyPolygon(
    context: u64,
    points: *const Point,
    counts: *const i32,
    count: i32,
) -> Bool {
    let counts = unsafe { all_counts(counts, count) };
    let points = unsafe { all_points(points, total(counts)) };
    if counts.is_empty() {
        return fail(crate::INVALID_PARAMETER);
    }
    record::many(context, record::POLY_POLYGON, points, counts);
    polygons(context, points, counts)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyPolyline(
    context: u64,
    points: *const Point,
    counts: *const i32,
    count: u32,
) -> Bool {
    let counts = unsafe { all_counts(counts, count as i32) };
    let mut points = unsafe { all_points(points, total(counts)) };
    record::many(context, record::POLY_POLYLINE, points, counts);
    let _paused = record::pause(context);
    for &count in counts {
        let (these, others) = points.split_at(count.max(0) as usize);
        // SAFETY: it is a part of the above.
        if unsafe { Polyline(context, these.as_ptr(), count) } == FALSE {
            return FALSE;
        }
        points = others;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyBezier(context: u64, points: *const Point, count: u32) -> Bool {
    let points = unsafe { all_points(points, count as i32) };
    // The first one and then in threes.
    if points.len() < 4 || points.len() % 3 != 1 {
        return fail(crate::INVALID_PARAMETER);
    }
    record::points(context, record::POLY_BEZIER, points);
    let mut path = Path::default();
    path.start(spot(points[0]));
    for curve in points[1..].as_chunks::<3>().0.iter() {
        path.curve([spot(curve[0]), spot(curve[1]), spot(curve[2])]);
    }
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let matrix = target.matrix();
    if !capture(&mut table, context, |matrix| path.clone().moved(matrix)) {
        paint(&mut table, context, &path.moved(&matrix), Paint::Stroke);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyBezierTo(context: u64, points: *const Point, count: u32) -> Bool {
    let points = unsafe { all_points(points, count as i32) };
    if points.is_empty() || !points.len().is_multiple_of(3) {
        return fail(crate::INVALID_PARAMETER);
    }
    record::points(context, record::POLY_BEZIER_TO, points);
    let kinds = alloc::vec![4; points.len()];
    draw_mixed(context, points, &kinds)
}

/// Lines, curves and moves, as `GetPath` gives them.
fn draw_mixed(context: u64, points: &[Point], kinds: &[u8]) -> Bool {
    const CLOSE: u8 = 1;
    const MOVE: u8 = 6;
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let matrix = target.matrix();
    let add = |path: &mut Path, place: &dyn Fn(Point) -> crate::matrix::Spot| {
        for (&point, &kind) in points.iter().zip(kinds) {
            match kind & !CLOSE {
                MOVE => path.start(place(point)),
                _ => path.points.push((place(point), kind)),
            }
        }
    };
    if !extend(&mut table, context, add) {
        let from = table
            .context(context)
            .map_or(Point::default(), |c| c.state.position);
        let mut path = Path::default();
        path.start(spot(from));
        add(&mut path, &spot);
        paint(&mut table, context, &path.moved(&matrix), Paint::Stroke);
    }
    if let (Some(target), Some(&last)) = (table.context(context), points.last()) {
        target.state.position = last;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyDraw(
    context: u64,
    points: *const Point,
    kinds: *const u8,
    count: i32,
) -> Bool {
    let points = unsafe { all_points(points, count) };
    if points.is_empty() || kinds.is_null() {
        return fail(crate::INVALID_PARAMETER);
    }
    // SAFETY: there are as many as points.
    let kinds = unsafe { core::slice::from_raw_parts(kinds, points.len()) };
    // The curves, in threes.
    let mut left = 0;
    for &kind in kinds {
        let is_curve = kind & !1 == 4;
        if !is_curve && (left != 0 || !matches!(kind, 2 | 3 | 6)) {
            return fail(crate::INVALID_PARAMETER);
        }
        left = if is_curve { (left + 1) % 3 } else { 0 };
    }
    if left != 0 {
        return fail(crate::INVALID_PARAMETER);
    }
    record::mixed(context, points, kinds);
    draw_mixed(context, points, kinds)
}

/// Calls a function of the program with each point of a line.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LineDDA(
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    told: Option<unsafe extern "system" fn(i32, i32, u64)>,
    data: u64,
) -> Bool {
    let Some(told) = told else {
        return fail(crate::INVALID_PARAMETER);
    };
    for (x, y) in line(Point { x: x1, y: y1 }, Point { x: x2, y: y2 }) {
        // SAFETY: it is the function of the program.
        unsafe { told(x, y, data) };
    }
    TRUE
}

fn with_brush(context: u64, brush: u64, region: u64, change: impl Fn(&Region) -> Region) -> Bool {
    let mut table = table();
    let Some(region) = table.region(region).map(change) else {
        return fail(INVALID_HANDLE);
    };
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let region = target.place_whole(&region);
    let brush = if brush == 0 {
        target.state.brush
    } else {
        brush
    };
    let old = core::mem::replace(&mut target.state.brush, brush);
    let result = fill_region(&mut table, context, &region);
    if let Some(target) = table.context(context) {
        target.state.brush = old;
    }
    result
}

#[unsafe(no_mangle)]
pub extern "system" fn FillRgn(context: u64, region: u64, brush: u64) -> Bool {
    record::region(context, record::FILL_RGN, region, Some(brush), &[]);
    with_brush(context, brush, region, Region::clone)
}

#[unsafe(no_mangle)]
pub extern "system" fn PaintRgn(context: u64, region: u64) -> Bool {
    record::region(context, record::PAINT_RGN, region, None, &[]);
    with_brush(context, 0, region, Region::clone)
}

#[unsafe(no_mangle)]
pub extern "system" fn FrameRgn(
    context: u64,
    region: u64,
    brush: u64,
    width: i32,
    height: i32,
) -> Bool {
    let size = [width, height];
    record::region(context, record::FRAME_RGN, region, Some(brush), &size);
    with_brush(context, brush, region, |region| {
        let mut inner = region.clone();
        for (x, y) in [(width, 0), (-width, 0), (0, height), (0, -height)] {
            inner = inner.intersect(&region.offset(x, y));
        }
        region.subtract(&inner)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn InvertRgn(context: u64, region: u64) -> Bool {
    const INVERT: u8 = 0x55;
    record::region(context, record::INVERT_RGN, region, None, &[]);
    let mut table = table();
    let Some(region) = table.region(region).cloned() else {
        return fail(INVALID_HANDLE);
    };
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let region = target.place_whole(&region);
    fill(&mut table, context, &region.0, INVERT)
}
