//! The ones that move the image, crop it or repeat it.

use super::{Call, Plan, rounded};
use crate::image::outer;
use crate::lean::{Border, Lean, lean_with, pick, placed};
use crate::picture::{CLEAR, Cells, Picture, Pixel, scaled};
use crate::types::{Matrix, Rect};
use alloc::vec::Vec;

/// The same, with the input of the effect.
pub fn leaned(
    call: &Call,
    lean: &Lean,
    cells: Cells,
    how: u32,
    border: Border,
) -> Result<Picture, i32> {
    let make = |cells| call.pixels(0, cells);
    lean_with(&make, &call.area(0)?, lean, cells, how, border)
}

/// An enlarged image whose edge continues outwards.
pub fn clamped(source: &Picture, lean: &Lean, cells: Cells) -> Picture {
    let area = source.area;
    let edges = Rect {
        left: area.left as f32,
        top: area.top as f32,
        right: area.right as f32,
        bottom: area.bottom as f32,
    };
    let back = lean.invert();
    Picture::made(cells, |x, y| {
        let place = back.and_then(|back| back.place(x as f32 + 0.5, y as f32 + 0.5));
        place.map_or(CLEAR, |(u, v)| pick(source, u, v, 1, Some(&edges)))
    })
}

fn plan<'a>(call: &'a Call, lean: Lean, how: u32, border: Border) -> Result<Plan<'a>, i32> {
    let bounds = placed(&lean, &call.area(0)?, how, border);
    Ok(Plan::new(bounds, move |cells| {
        leaned(call, &lean, cells, how, border)
    }))
}

/// From units to pixels, on both sides.
fn in_pixels(call: &Call, lean: &Lean) -> Lean {
    let [x, y] = call.scene.scale;
    let to = Lean::flat(&[x, 0.0, 0.0, y, 0.0, 0.0]);
    let from = Lean::flat(&[1.0 / x, 0.0, 0.0, 1.0 / y, 0.0, 0.0]);
    from.then(lean).then(&to)
}

pub fn scaled_matrix(call: &Call, matrix: &Matrix) -> Lean {
    in_pixels(call, &Lean::flat(matrix))
}

pub fn affine_transform<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let lean = scaled_matrix(call, &call.some::<6>(2));
    plan(call, lean, call.number(0), Border::of(call.number(1)))
}

pub fn scale<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let ([wide, high], [x, y]) = (call.some::<2>(0), call.some::<2>(1));
    let matrix = [wide, 0.0, 0.0, high, x - x * wide, y - y * high];
    let lean = scaled_matrix(call, &matrix);
    plan(call, lean, call.number(2), Border::of(call.number(3)))
}

pub fn dpi_compensation<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let dpi = call.some::<2>(2);
    let [x, y] = [0, 1].map(|at| call.scene.scale[at] * 96.0 / dpi[at]);
    let lean = Lean::flat(&[x, 0.0, 0.0, y, 0.0, 0.0]);
    plan(call, lean, call.number(0), Border::of(call.number(1)))
}

pub fn space_transform<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let lean = in_pixels(call, &Lean::of(&call.some::<16>(2)));
    plan(call, lean, call.number(0), Border::of(call.number(1)))
}

/// Rotates the image in space and looks at it from afar.
pub fn perspective_transform<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    type Place = [f32; 3];
    let depth = call.float(2);
    let depth = if depth.abs() > 1e-3 { depth } else { 1e-3 };
    let [eye_x, eye_y] = call.some::<2>(3);
    let [own, moved, middle]: [Place; 3] = [4, 5, 6].map(|index| call.some(index));
    let angles: Place = call.some(7);
    let turned = |place: Place| {
        // First about the X axis, then about Y and finally about Z.
        (0..3).fold(place, |place, axis| {
            let angle = angles[axis] * core::f32::consts::PI / 180.0;
            let (sin, cos) = (libm::sinf(angle), libm::cosf(angle));
            let (one, other) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut made = place;
            made[one] = place[one] * cos - place[other] * sin;
            made[other] = place[one] * sin + place[other] * cos;
            made
        })
    };
    let corner = turned(core::array::from_fn(|at| own[at] - middle[at]));
    let corner: Place = core::array::from_fn(|at| corner[at] + middle[at] + moved[at]);
    // What is seen of a point, depending on how close it is.
    let seen = |[x, y, z]: Place, whole: f32| {
        let near = whole - z / depth;
        let shift = near - whole;
        [x + eye_x * shift, y + eye_y * shift, near]
    };
    let lean = Lean::new([
        seen(turned([1.0, 0.0, 0.0]), 0.0),
        seen(turned([0.0, 1.0, 0.0]), 0.0),
        seen(corner, 1.0),
    ]);
    let lean = in_pixels(call, &lean);
    plan(call, lean, call.number(0), Border::of(call.number(1)))
}

/// Straightens a photo. If the size is kept, it is enlarged until nothing is left empty.
pub fn straighten<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let angle = call.float(0).clamp(-45.0, 45.0) * core::f32::consts::PI / 180.0;
    let (sin, cos) = (libm::sinf(angle), libm::cosf(angle));
    let area = call.area(0)?;
    if angle == 0.0 || area.left.is_infinite() || area.is_empty() {
        return Ok(Plan::new(area, move |cells| call.pixels(0, cells)));
    }
    let (wide, high) = (area.right - area.left, area.bottom - area.top);
    let keeps_size = call.is_on(1);
    let by = match keeps_size {
        true => cos + sin.abs() * (wide / high).max(high / wide),
        false => 1.0,
    };
    let (sin, cos) = (sin * by, cos * by);
    let (x, y) = (
        (area.left + area.right) / 2.0,
        (area.top + area.bottom) / 2.0,
    );
    let matrix = [
        cos,
        sin,
        -sin,
        cos,
        x - x * cos + y * sin,
        y - x * sin - y * cos,
    ];
    let lean = Lean::flat(&matrix);
    let how = call.number(2);
    if !keeps_size {
        return plan(call, lean, how, Border::Soft);
    }
    Ok(Plan::new(area, move |cells| {
        leaned(call, &lean, cells, how, Border::Hard)
    }))
}

/// A crop. If the edge is soft, a pixel it falls partway through is partly seen.
pub fn crop<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let rect = call.rect(0);
    let is_soft = Border::of(call.number(1)) == Border::Soft;
    let bounds = rect.map(rounded).within(&call.area(0)?);
    Ok(Plan::new(bounds, move |cells| {
        let mut picture = call.pixels(0, cells)?;
        if is_soft {
            let inside = |low: f32, high: f32, at: i32| {
                let at = at as f32;
                (high.min(at + 1.0) - low.max(at)).clamp(0.0, 1.0)
            };
            let width = cells.width().max(1);
            for (at, pixel) in picture.data.iter_mut().enumerate() {
                let x = inside(rect.left, rect.right, cells.left + (at % width) as i32);
                let y = inside(rect.top, rect.bottom, cells.top + (at / width) as i32);
                *pixel = scaled(*pixel, x * y);
            }
        }
        Ok(picture)
    }))
}

/// A piece of a large image, taken to the corner.
pub fn atlas<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let rect = call.rect(0).map(rounded);
    let inside = rect.within(&call.area(0)?);
    let (x, y) = (rect.left.max(-1e6), rect.top.max(-1e6));
    Ok(Plan::new(inside.moved(-x, -y), move |cells| {
        let (x, y) = (x as i32, y as i32);
        let mut picture = call.pixels(0, cells.moved(x, y))?;
        picture.area = cells;
        Ok(picture)
    }))
}

/// An image in which each column and each row comes from another.
fn repeated(
    call: &Call,
    cells: Cells,
    across: impl Fn(i32) -> i32,
    along: impl Fn(i32) -> i32,
) -> Result<Picture, i32> {
    let columns: Vec<i32> = (cells.left..cells.right).map(across).collect();
    let rows: Vec<i32> = (cells.top..cells.bottom).map(along).collect();
    let ends = |all: &[i32]| {
        let first = all.iter().min().copied().unwrap_or(0);
        (first, all.iter().max().map_or(0, |last| last + 1))
    };
    let ((left, right), (top, bottom)) = (ends(&columns), ends(&rows));
    let source = call.pixels(0, Cells::new(left, top, right, bottom))?;
    let mut data: Vec<Pixel> = Vec::with_capacity(columns.len() * rows.len());
    for y in rows {
        data.extend(columns.iter().map(|x| source.at(*x, y)));
    }
    Ok(Picture { area: cells, data })
}

/// Repeats a rectangle everywhere.
pub fn tile<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let rect = outer(&call.rect(0).map(rounded));
    // It fails just the same even if nothing is going to be seen.
    call.area(0)?;
    if rect.is_empty() {
        return Ok(Plan::nothing());
    }
    Ok(Plan::new(Rect::INFINITE, move |cells| {
        let (wide, high) = (rect.width() as i32, rect.height() as i32);
        let across = |x: i32| rect.left + (x - rect.left).rem_euclid(wide);
        let along = |y: i32| rect.top + (y - rect.top).rem_euclid(high);
        repeated(call, cells, across, along)
    }))
}

/// What is outside is the last pixel, the image repeated or the image mirrored.
pub fn border<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let area = outer(&call.area(0)?);
    if area.is_empty() {
        return Ok(Plan::nothing());
    }
    let modes = [call.number(0), call.number(1)];
    Ok(Plan::new(Rect::INFINITE, move |cells| {
        let from = |mode: u32, first: i32, last: i32, at: i32| {
            let size = last - first;
            match mode {
                0 => at.clamp(first, last - 1),
                1 => first + (at - first).rem_euclid(size),
                _ => {
                    let place = (at - first).rem_euclid(size * 2);
                    first + place.min(size * 2 - 1 - place)
                }
            }
        };
        let across = |x| from(modes[0], area.left, area.right, x);
        let along = |y| from(modes[1], area.top, area.bottom, y);
        repeated(call, cells, across, along)
    }))
}
