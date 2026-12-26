//! Líneas y figuras.

use crate::blit::{combine, pattern};
use crate::objects::{Pen, Table, table};
use crate::region::Region;
use crate::{Bool, FALSE, INVALID_HANDLE, Point, TRUE, fail};
use alloc::vec::Vec;
use comun::window::Rect;

/// Rellena zonas del mapa de bits con el pincel del contexto. `rop` no puede
/// depender de ningún origen.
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
                    // SAFETY: la zona cabe en el mapa de bits.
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
                        // Se queda con el tono: claro es uno.
                        color = ((color & 0xFF_FFFF == 0xFF_FFFF) as u32).wrapping_neg();
                    }
                    target.write(x, y, combine(rop, color, 0, target.read(x, y)));
                }
            }
        }
    }
    TRUE
}

/// El color del pincel, si es de uno solo.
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

/// De un modo de `SetROP2` a la operación equivalente con el pincel.
pub fn rop_of(mode: i32) -> u8 {
    let bits = (mode - 1) as u8 & 0xF;
    let low = bits & 3;
    let high = bits >> 2;
    (high | high << 2) << 4 | low | low << 2
}

/// Rellena con el pincel y el modo del contexto.
fn fill_region(table: &mut Table, context: u64, region: &Region) -> Bool {
    let mode = match table.context(context) {
        Some(context) => context.state.rop,
        None => return fail(INVALID_HANDLE),
    };
    fill(table, context, &region.0, rop_of(mode))
}

/// El lápiz de un contexto con su color, o `None` si no pinta.
fn pen_of(table: &mut Table, context: u64) -> Option<Pen> {
    let state = &table.context(context)?.state;
    let (pen, color) = (state.pen, state.pen_color);
    let mut pen = table.pen(pen)?;
    if pen.of_context {
        pen.color = color;
    }
    (pen.style != Pen::NULL).then_some(pen)
}

/// Pinta puntos con el lápiz. Los que dan `false` son huecos de una línea a trazos.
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

/// Pinta una zona con el color del lápiz.
fn plot_region(table: &mut Table, context: u64, pen: &Pen, region: &Region) {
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

/// Píxeles de una línea, sin el último. En los empates se queda con el de arriba o
/// el de la izquierda.
fn line(from: Point, to: Point) -> impl Iterator<Item = (i32, i32)> {
    let (dx, dy) = ((to.x - from.x) as i64, (to.y - from.y) as i64);
    let length = dx.abs().max(dy.abs());
    let along = move |start: i32, delta: i64, step: i64| {
        if delta.abs() == length {
            return start + (delta.signum() * step) as i32;
        }
        // Redondea `delta * step / length` y los medios los lleva hacia abajo.
        let twice = 2 * delta * step - length;
        start + twice.div_euclid(2 * length) as i32 + (twice.rem_euclid(2 * length) != 0) as i32
    };
    (0..length).map(move |step| (along(from.x, dx, step), along(from.y, dy, step)))
}

/// Tramos pintados y huecos de las líneas a trazos.
fn dashes(style: u32) -> &'static [u32] {
    match style {
        1 => &[18, 6],
        2 => &[3, 3],
        3 => &[9, 6, 3, 6],
        4 => &[9, 3, 3, 3, 3, 3],
        _ => &[],
    }
}

/// Dibuja líneas unidas, con los puntos ya en el mapa de bits.
fn polyline(table: &mut Table, context: u64, points: &[Point]) {
    let Some(pen) = pen_of(table, context) else {
        return;
    };
    let segments = points.windows(2);
    if pen.width > 1 {
        // Pasa un círculo del ancho del lápiz por toda la línea.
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
            // La mitad del ancho, perpendicular a la línea, en dieciseisavos.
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
    let dashes = dashes(pen.style);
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
    plot(table, context, &pen, pixels);
}

/// Píxeles de cada fila cuyo centro cae en la elipse que llena `area`.
fn ellipse_spans(width: i32, height: i32) -> impl Iterator<Item = (i32, i32)> {
    (0..height).map(move |row| {
        let (w, h) = (width as i64, height as i64);
        let y = 2 * row as i64 + 1 - h;
        // (x / w)² + (y / h)² <= 1, con todo multiplicado por dos.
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

/// Rectángulo con las esquinas de una elipse de ese ancho y alto.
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

/// Relleno de un polígono: de cada fila, los píxeles entre un lado y otro.
pub fn polygon(points: &[Point], winding: bool) -> Region {
    scan(points, winding, 1)
}

/// Como `polygon`, con los puntos multiplicados por `scale`.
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
                // Se redondea hacia arriba: el primer píxel que queda dentro.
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

/// Quita un píxel por cada lado a una figura sin huecos.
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

/// Rellena una figura con el pincel y le pone el borde con el lápiz.
fn figure(context: u64, shape: impl Fn(Rect) -> Region, area: Rect) -> Bool {
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let (left, top) = target.origin();
    let area = Rect::new(
        area.left.min(area.right),
        area.top.min(area.bottom),
        area.left.max(area.right),
        area.top.max(area.bottom),
    )
    .offset(left, top);
    let Some(pen) = pen_of(&mut table, context) else {
        // Sin borde, la figura es un píxel más pequeña.
        let area = Rect::new(area.left, area.top, area.right - 1, area.bottom - 1);
        return fill_region(&mut table, context, &shape(area));
    };
    let before = pen.width.max(1) / 2;
    let after = (pen.width.max(1) - 1) / 2;
    let area = match pen.width {
        // Un punto solo es una línea de largo cero.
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
    let outer = shape(area);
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
    figure(context, Region::rectangle, area)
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
    figure(context, |area| rounded(area, width, height), area)
}

#[unsafe(no_mangle)]
pub extern "system" fn Ellipse(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> Bool {
    figure(context, ellipse, Rect::new(left, top, right, bottom))
}

#[unsafe(no_mangle)]
pub extern "system" fn LineTo(context: u64, x: i32, y: i32) -> Bool {
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let (left, top) = target.origin();
    let from = core::mem::replace(&mut target.state.position, Point { x, y });
    let moved = |point: Point| Point {
        x: point.x + left,
        y: point.y + top,
    };
    polyline(&mut table, context, &[moved(from), moved(Point { x, y })]);
    TRUE
}

/// Puntos del programa, en el mapa de bits.
unsafe fn moved(
    table: &mut Table,
    context: u64,
    points: *const Point,
    count: i32,
) -> Option<Vec<Point>> {
    let (left, top) = table.context(context)?.origin();
    let points = unsafe { core::slice::from_raw_parts(points, count.max(0) as usize) };
    let moved = points.iter().map(|point| Point {
        x: point.x + left,
        y: point.y + top,
    });
    Some(moved.collect())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Polyline(context: u64, points: *const Point, count: i32) -> Bool {
    let mut table = table();
    match unsafe { moved(&mut table, context, points, count) } {
        Some(points) if points.len() >= 2 => {
            polyline(&mut table, context, &points);
            TRUE
        }
        _ => FALSE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolylineTo(context: u64, points: *const Point, count: u32) -> Bool {
    for index in 0..count as usize {
        let point = unsafe { *points.add(index) };
        if LineTo(context, point.x, point.y) == FALSE {
            return FALSE;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Polygon(context: u64, points: *const Point, count: i32) -> Bool {
    let mut table = table();
    let Some(mut points) = (unsafe { moved(&mut table, context, points, count) }) else {
        return fail(INVALID_HANDLE);
    };
    if points.len() < 2 {
        return FALSE;
    }
    let winding = table.context(context).is_some_and(|c| c.state.fill_winding);
    fill_region(&mut table, context, &polygon(&points, winding));
    points.push(points[0]);
    polyline(&mut table, context, &points);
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
    let (left, top) = target.origin();
    let brush = if brush == 0 {
        target.state.brush
    } else {
        brush
    };
    let old = core::mem::replace(&mut target.state.brush, brush);
    let result = fill_region(&mut table, context, &region.offset(left, top));
    if let Some(target) = table.context(context) {
        target.state.brush = old;
    }
    result
}

#[unsafe(no_mangle)]
pub extern "system" fn FillRgn(context: u64, region: u64, brush: u64) -> Bool {
    with_brush(context, brush, region, Region::clone)
}

#[unsafe(no_mangle)]
pub extern "system" fn PaintRgn(context: u64, region: u64) -> Bool {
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
    let mut table = table();
    let Some(region) = table.region(region).cloned() else {
        return fail(INVALID_HANDLE);
    };
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let (left, top) = target.origin();
    fill(&mut table, context, &region.offset(left, top).0, INVERT)
}
