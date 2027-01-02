//! Image copies: at the same size, stretched, transparent and blended.

use crate::bitmap::{Bitmap, InfoHeader, Surface, dib};
use crate::context::{image_copied, screen_pixels};
use crate::draw::rop_of;
use crate::matrix::Matrix;
use crate::objects::{BrushKind, Table, table};
use crate::record::{self, Image};
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, Point, TRUE, fail, swap};
use alloc::vec::Vec;
use comun::window::Rect;

const SRCCOPY: u32 = 0x00CC_0020;
const HALFTONE: i32 = 4;

/// Applies an operation between the brush, the source and the destination. The byte gives the
/// result for each combination of one bit of each.
pub fn combine(rop: u8, pattern: u32, source: u32, target: u32) -> u32 {
    match rop {
        0xCC => source,
        0xF0 => pattern,
        0x00 => 0,
        0xFF => u32::MAX,
        0x55 => !target,
        0x5A => pattern ^ target,
        0x66 => source ^ target,
        0x88 => source & target,
        0xEE => source | target,
        _ => (0..8)
            .filter(|bit| rop >> bit & 1 != 0)
            .fold(0, |all, bit| {
                let pick = |value: u32, on: u8| if bit & on != 0 { value } else { !value };
                all | pick(pattern, 4) & pick(source, 2) & pick(target, 1)
            }),
    }
}

/// Does it depend on the source, or on the brush?
fn uses(rop: u8) -> (bool, bool) {
    let source = (rop >> 2 & 0x33) != rop & 0x33;
    let pattern = rop >> 4 != rop & 0xF;
    (source, pattern)
}

/// Colors of a brush by pixel, in bitmap coordinates.
pub fn pattern(
    table: &mut Table,
    context: u64,
) -> Option<impl Fn(i32, i32) -> Option<u32> + use<>> {
    let context = table.context(context)?;
    let state = context.state.clone();
    let (left, top) = (
        context.area.left + state.brush_origin.x,
        context.area.top + state.brush_origin.y,
    );
    let brush = table.brush(state.brush)?;
    Some(move |x: i32, y: i32| match &brush.kind {
        BrushKind::Solid(color) => Some(*color),
        BrushKind::Context => Some(state.brush_color),
        BrushKind::Null => None,
        BrushKind::Hatch(color, rows) => {
            let row = rows[(y - top).rem_euclid(8) as usize];
            match row >> (x - left).rem_euclid(8) & 1 {
                0 if state.transparent => None,
                0 => Some(state.back_color),
                _ => Some(*color),
            }
        }
        BrushKind::Pattern {
            width,
            height,
            pixels,
            mono,
        } => {
            let (x, y) = ((x - left).rem_euclid(*width), (y - top).rem_euclid(*height));
            let pixel = pixels[(y * width + x) as usize];
            Some(match (mono, pixel) {
                (false, _) => pixel,
                (true, 0) => state.text_color,
                (true, _) => state.back_color,
            })
        }
    })
}

/// A source already prepared: its pixels and which part is copied.
struct Source {
    surface: Surface,
    /// Its width or height may be negative, to flip it.
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    /// Colors given by the one-bit ones.
    colors: [u32; 2],
    /// Color that becomes a one when copying to a one-bit one.
    back: u32,
    /// Keeps the pixels of `surface` if they are a copy of the screen.
    _copy: Option<Bitmap>,
}

impl Source {
    /// The pixels that are copied, for a metafile. What falls outside is black.
    fn image(&self, target: (i32, i32, i32, i32)) -> Image {
        let (width, height) = (self.width.abs(), self.height.abs());
        let (left, top) = (
            self.left.min(self.left + self.width),
            self.top.min(self.top + self.height),
        );
        let inside = self.surface.bounds();
        let mono = self.surface.is_mono();
        let read = |x: i32, y: i32| match inside.contains(left + x, top + y) {
            false => 0,
            true => match (self.surface.read(left + x, top + y), mono) {
                (bit, true) => self.colors[bit as usize & 1],
                (color, false) => color,
            },
        };
        let rows = 0..height;
        Image {
            target,
            width,
            height,
            pixels: rows
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|(x, y)| read(x, y))
                .collect(),
        }
    }
}

/// If the destination is a metafile, records the image in it.
fn keep(
    context: u64,
    source: u64,
    from: (i32, i32, i32, i32),
    to: (i32, i32, i32, i32),
    kind: u32,
    how: u32,
) -> Option<Bool> {
    if !record::is_recording(context) {
        return None;
    }
    let image = source_of(&mut table(), context, source, from).map(|source| source.image(to));
    Some(match image {
        Some(image) => {
            record::image(context, kind, how, &image);
            TRUE
        }
        None => fail(INVALID_HANDLE),
    })
}

/// Where an image falls, with a negative size if it is flipped, or `None` if it ends up rotated.
fn stretched(
    context: &crate::context::Context,
    (x, y, width, height): (i32, i32, i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    if let Some((left, top)) = context.plain() {
        return Some((x.wrapping_add(left), y.wrapping_add(top), width, height));
    }
    let matrix = context.matrix();
    if !matrix.is_straight() {
        return None;
    }
    let at = |x: i32, y: i32| matrix.point(Point { x, y });
    let (from, to) = (at(x, y), at(x.wrapping_add(width), y.wrapping_add(height)));
    let (mut left, mut top) = (from.x, from.y);
    let (width, height) = (to.x - from.x, to.y - from.y);
    // With a negative size, the position is that of the pixel after it.
    if width < 0 {
        left -= 1;
    }
    if height < 0 {
        top -= 1;
    }
    Some((left, top, width, height))
}

/// Copies an image into a parallelogram: `place` maps the unit square to it.
fn skewed(
    table: &mut Table,
    context: u64,
    place: &Matrix,
    source: Source,
    // With the column and row of the source, from its corner.
    allowed: impl Fn(i32, i32) -> bool,
    mix: impl Fn(i32, i32, u32, u32) -> Option<u32>,
) -> Bool {
    let Some(back) = place.inverse() else {
        return TRUE;
    };
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|at| place.apply(at));
    let region = crate::path::fill([&corners[..]].into_iter(), true, &target.area);
    target.mark(&region.bounds());
    let region = region.intersect(&crate::region::Region(target.visible()));
    let bitmap = target.bitmap;
    let Some(target) = table.bitmap(bitmap) else {
        return TRUE;
    };
    let surface = &source.surface;
    let pixels = surface.read_all();
    let (mono, to_mono) = (surface.is_mono(), target.is_mono());
    for area in &region.0 {
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                let (across, down) = back.apply((x as f64 + 0.01, y as f64 + 0.01));
                let column = source.left + libm::floor(across * source.width as f64) as i32;
                let row = source.top + libm::floor(down * source.height as f64) as i32;
                if !surface.bounds().contains(column, row)
                    || !allowed(column - source.left, row - source.top)
                {
                    continue;
                }
                let raw = pixels[(row * surface.width + column) as usize];
                let color = match (mono, to_mono) {
                    (true, false) => source.colors[raw as usize & 1],
                    (true, true) => raw.wrapping_neg(),
                    (false, true) => ((raw == source.back) as u32).wrapping_neg(),
                    (false, false) => raw,
                };
                if let Some(color) = mix(x, y, color, target.read(x, y)) {
                    target.write(x, y, color);
                }
            }
        }
    }
    TRUE
}

/// Goes through the visible pixels of the destination and the source one that corresponds to each.
/// `mix` receives the position, the source and the destination.
fn transfer(
    table: &mut Table,
    context: u64,
    (x, y, width, height): (i32, i32, i32, i32),
    source: Source,
    average: bool,
    mix: impl Fn(i32, i32, u32, u32) -> Option<u32>,
) -> Bool {
    if width == 0 || height == 0 || source.width == 0 || source.height == 0 {
        return TRUE;
    }
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let Some((x, y, width, height)) = stretched(target, (x, y, width, height)) else {
        // Rotated: each destination pixel looks up its own.
        let across = Matrix::scale(width as f64, height as f64);
        let place = across
            .then(&Matrix::shift(x as f64, y as f64))
            .then(&target.matrix());
        return skewed(table, context, &place, source, |_, _| true, mix);
    };
    if width == 0 || height == 0 {
        return TRUE;
    }
    // With a negative size, the position is that of the last pixel.
    let first = |at: i32, size: i32| if size < 0 { at + size + 1 } else { at };
    let whole = Rect::sized(first(x, width), first(y, height), width.abs(), height.abs());
    let areas = target.visible();
    target.mark(&whole.intersect(&target.area));
    let bitmap = target.bitmap;
    let Some(target) = table.bitmap(bitmap) else {
        return TRUE; // the whole screen: it is not drawn on
    };
    // If one of the two is reversed, it is copied flipped.
    let flip = (
        (width < 0) != (source.width < 0),
        (height < 0) != (source.height < 0),
    );
    let from = Rect::sized(
        first(source.left, source.width),
        first(source.top, source.height),
        source.width.abs(),
        source.height.abs(),
    );
    let surface = &source.surface;
    let inside = surface.bounds();
    // To copy from a bitmap onto itself, it is first set aside.
    let same = surface.pixels() == target.pixels();
    let common = from.intersect(&inside);
    let saved: Option<Vec<u32>> = same.then(|| {
        let rows = common.top..common.bottom;
        rows.flat_map(|y| (common.left..common.right).map(move |x| (x, y)))
            .map(|(x, y)| surface.read(x, y))
            .collect()
    });
    let mono = surface.is_mono();
    let read = |x: i32, y: i32| {
        let raw = match &saved {
            Some(saved) => {
                let at = (y - common.top) * common.width() + x - common.left;
                saved[at as usize]
            }
            None => surface.read(x, y),
        };
        if mono {
            source.colors[raw as usize & 1]
        } else {
            raw
        }
    };
    let to_mono = target.is_mono();
    // First pixel, and the one after the last, of the source that touch one of the destination.
    let average = average && (whole.width() < from.width() || whole.height() < from.height());
    let span = |at: i32, to: i32, from: i32, flip: bool| {
        let (at, from, to) = (at as i64, from as i64, to as i64);
        if !average {
            // The one that falls in the center.
            let middle = (2 * at + 1) * from / (2 * to);
            let middle = if flip { from - 1 - middle } else { middle } as i32;
            return (middle, middle + 1);
        }
        let at = if flip { to - 1 - at } else { at };
        let first = at * from / to;
        let next = ((at + 1) * from / to).max(first + 1);
        (first as i32, next as i32)
    };
    for area in areas {
        let area = area.intersect(&whole);
        for y in area.top..area.bottom {
            let (row, row_end) = span(y - whole.top, whole.height(), from.height(), flip.1);
            let (row, row_end) = (row + from.top, row_end + from.top);
            if !(inside.top..inside.bottom).contains(&row) {
                continue;
            }
            for x in area.left..area.right {
                let (column, end) = span(x - whole.left, whole.width(), from.width(), flip.0);
                let (column, end) = (column + from.left, end + from.left);
                if !(inside.left..inside.right).contains(&column) {
                    continue;
                }
                let mut color = read(column, row);
                if average {
                    let mut sums = [0u32; 4];
                    let mut count = 0;
                    for y in row..row_end.min(inside.bottom) {
                        for x in column..end.min(inside.right) {
                            let bytes = read(x, y).to_le_bytes();
                            for (sum, byte) in sums.iter_mut().zip(bytes) {
                                *sum += byte as u32;
                            }
                            count += 1;
                        }
                    }
                    color = u32::from_le_bytes(sums.map(|sum| (sum / count) as u8));
                }
                if to_mono {
                    color = if mono {
                        surface.read(column, row)
                    } else {
                        // The spare byte is compared too, as Windows does.
                        (color == source.back) as u32
                    };
                    color = color.wrapping_neg();
                }
                if let Some(color) = mix(x, y, color, target.read(x, y)) {
                    target.write(x, y, color);
                }
            }
        }
    }
    TRUE
}

/// Direct copy, when there is nothing to convert. Returns whether it was possible.
fn copy(
    table: &mut Table,
    context: u64,
    (x, y): (i32, i32),
    (width, height): (i32, i32),
    source: &Source,
) -> bool {
    if (width, height) != (source.width, source.height) || width <= 0 || height <= 0 {
        return false;
    }
    let Some(target) = table.context(context) else {
        return false;
    };
    // If it is stretched, it is not a direct copy.
    let Some(origin) = target.plain() else {
        return false;
    };
    let whole = Rect::sized(x + origin.0, y + origin.1, width, height);
    let areas = target.visible();
    target.mark(&whole.intersect(&target.area));
    let bitmap = target.bitmap;
    let Some(target) = table.bitmap(bitmap) else {
        return false;
    };
    let from = &source.surface;
    if target.pixels() == from.pixels()
        || target.direct(0).is_none()
        || from.direct(0).is_none()
        || from.height <= 0
    {
        return false;
    }
    let (dx, dy) = (source.left - whole.left, source.top - whole.top);
    let available = whole.intersect(&from.bounds().offset(-dx, -dy));
    for area in areas {
        let area = area.intersect(&available);
        for y in area.top..area.bottom {
            let (Some(to), Some(from)) = (target.direct(y), from.direct(y + dy)) else {
                return false;
            };
            // SAFETY: the area fits in both and they are not the same memory.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    from.add((area.left + dx) as usize),
                    to.add(area.left as usize),
                    area.width() as usize,
                )
            };
        }
    }
    true
}

fn blit(
    table: &mut Table,
    context: u64,
    target: (i32, i32, i32, i32),
    source: Source,
    rop: u32,
) -> Bool {
    let (x, y, width, height) = target;
    if rop == SRCCOPY && copy(table, context, (x, y), (width, height), &source) {
        return TRUE;
    }
    let rop = (rop >> 16) as u8;
    let average = table
        .context(context)
        .is_some_and(|context| context.state.stretch == HALFTONE);
    let brush = uses(rop).1.then(|| pattern(table, context)).flatten();
    transfer(
        table,
        context,
        target,
        source,
        average,
        |x, y, source, target| {
            let pattern = brush.as_ref().and_then(|brush| brush(x, y)).unwrap_or(0);
            Some(combine(rop, pattern, source, target))
        },
    )
}

/// The source found in another context.
fn source_of(
    table: &mut Table,
    target: u64,
    context: u64,
    (x, y, width, height): (i32, i32, i32, i32),
) -> Option<Source> {
    let colors = table.context(target)?;
    let colors = [colors.state.text_color, colors.state.back_color];
    let context = table.context(context)?;
    let (x, y, width, height) = stretched(context, (x, y, width, height))?;
    let (bitmap, back) = (context.bitmap, context.state.back_color);
    let (mut left, mut top) = (x, y);
    let (surface, copy) = if context.screen {
        // With a negative size, the position is that of the last pixel.
        let first = |at: i32, size: i32| if size < 0 { at + size + 1 } else { at };
        let wanted = Rect::sized(first(x, width), first(y, height), width.abs(), height.abs());
        let mut area = wanted.intersect(&context.area);
        if area.is_empty() {
            // Nothing of it is on the screen: with one pixel, none of them is copied.
            area = Rect::new(0, 0, 1, 1);
        }
        let copy = screen_pixels(&area)?;
        (left, top) = (x - area.left, y - area.top);
        ((*copy).clone(), Some(copy))
    } else {
        ((**table.bitmap(bitmap)?).clone(), None)
    };
    Some(Source {
        surface,
        left,
        top,
        width,
        height,
        colors,
        back,
        _copy: copy,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn PatBlt(
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    rop: u32,
) -> Bool {
    if record::is_recording(context) {
        let image = Image {
            target: (x, y, width, height),
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
        record::image(context, record::BIT_BLT, rop, &image);
        return TRUE;
    }
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let area = Rect::sized(
        x.wrapping_add(width.min(0)),
        y.wrapping_add(height.min(0)),
        width.saturating_abs(),
        height.saturating_abs(),
    );
    let areas = target.place_region(&area).0;
    crate::draw::fill(&mut table, context, &areas, (rop >> 16) as u8)
}

#[unsafe(no_mangle)]
pub extern "system" fn BitBlt(
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: u64,
    source_x: i32,
    source_y: i32,
    rop: u32,
) -> Bool {
    // It does not matter if there are layered windows: each one has its own pixels.
    const CAPTURE: u32 = 0x4000_0000;
    let rop = rop & !CAPTURE;
    if !uses((rop >> 16) as u8).0 {
        return PatBlt(context, x, y, width, height, rop);
    }
    let from = (source_x, source_y, width, height);
    if let Some(done) = keep(
        context,
        source,
        from,
        (x, y, width, height),
        record::BIT_BLT,
        rop,
    ) {
        return done;
    }
    let result = {
        let mut table = table();
        match source_of(&mut table, context, source, from) {
            Some(source) => blit(&mut table, context, (x, y, width, height), source, rop),
            None => return fail(INVALID_HANDLE),
        }
    };
    image_copied(context);
    result
}

#[unsafe(no_mangle)]
pub extern "system" fn StretchBlt(
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: u64,
    source_x: i32,
    source_y: i32,
    source_width: i32,
    source_height: i32,
    rop: u32,
) -> Bool {
    if !uses((rop >> 16) as u8).0 {
        return PatBlt(context, x, y, width, height, rop);
    }
    let from = (source_x, source_y, source_width, source_height);
    let to = (x, y, width, height);
    if let Some(done) = keep(context, source, from, to, record::STRETCH_BLT, rop) {
        return done;
    }
    let result = {
        let mut table = table();
        match source_of(&mut table, context, source, from) {
            Some(source) => blit(&mut table, context, (x, y, width, height), source, rop),
            None => return fail(INVALID_HANDLE),
        }
    };
    image_copied(context);
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StretchDIBits(
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source_x: i32,
    source_y: i32,
    source_width: i32,
    source_height: i32,
    bits: *const u8,
    info: *const InfoHeader,
    _: u32,
    rop: u32,
) -> i32 {
    let Some(surface) = (unsafe { dib(info, bits) }) else {
        return fail(INVALID_PARAMETER);
    };
    let lines = surface.height;
    let source = Source {
        // Rows are counted from the bottom, even if the first one is the top one.
        top: surface.height - source_y - source_height,
        left: source_x,
        width: source_width,
        height: source_height,
        colors: [0, 0xFF_FFFF],
        back: 0xFF_FFFF,
        surface,
        _copy: None,
    };
    if record::is_recording(context) {
        record::dib(context, rop, &source.image((x, y, width, height)));
        return lines;
    }
    let result = blit(&mut table(), context, (x, y, width, height), source, rop);
    image_copied(context);
    if result != 0 { lines } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDIBitsToDevice(
    context: u64,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    source_x: i32,
    source_y: i32,
    start: u32,
    count: u32,
    bits: *const u8,
    info: *const InfoHeader,
    _: u32,
) -> i32 {
    let Some(mut surface) = (unsafe { dib(info, bits) }) else {
        return fail(INVALID_PARAMETER);
    };
    let (width, height) = (width as i32, height as i32);
    // Only `count` lines from `start` are in memory, counted from the bottom.
    let count = count.min(surface.height as u32) as i32;
    let above = surface.height - start as i32 - count;
    let top = surface.height - source_y - height - above;
    surface.height = count;
    let source = Source {
        surface,
        left: source_x,
        top,
        width,
        height,
        colors: [0, 0xFF_FFFF],
        back: 0xFF_FFFF,
        _copy: None,
    };
    if record::is_recording(context) {
        record::dib(context, SRCCOPY, &source.image((x, y, width, height)));
        return count;
    }
    let result = blit(
        &mut table(),
        context,
        (x, y, width, height),
        source,
        SRCCOPY,
    );
    image_copied(context);
    if result != 0 { count } else { 0 }
}

/// `AlphaBlend` from `msimg32`. The blend arrives as four bytes in an integer.
#[unsafe(no_mangle)]
pub extern "system" fn GdiAlphaBlend(
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: u64,
    source_x: i32,
    source_y: i32,
    source_width: i32,
    source_height: i32,
    function: u32,
) -> Bool {
    let [operation, _, opacity, format] = function.to_le_bytes();
    if operation != 0 || width < 0 || height < 0 || source_width < 0 || source_height < 0 {
        return fail(INVALID_PARAMETER);
    }
    let opacity = opacity as u32;
    let per_pixel = format & 1 != 0;
    let from = (source_x, source_y, source_width, source_height);
    let target = (x, y, width, height);
    if let Some(done) = keep(context, source, from, target, record::ALPHA_BLEND, function) {
        return done;
    }
    // Divide entre 255 redondeando.
    let divide = |product: u32| {
        let product = product + 128;
        (product + (product >> 8)) >> 8
    };
    let result = {
        let mut table = table();
        let Some(source) = source_of(&mut table, context, source, from) else {
            return fail(INVALID_HANDLE);
        };
        transfer(
            &mut table,
            context,
            target,
            source,
            false,
            |_, _, over, under| {
                let over = over.to_le_bytes().map(|part| part as u32 * opacity);
                let under = under.to_le_bytes().map(|part| part as u32);
                let mixed: [u8; 4] = core::array::from_fn(|part| {
                    if !per_pixel {
                        return divide(over[part] + under[part] * (255 - opacity)) as u8;
                    }
                    let rest = 255 - divide(over[3]);
                    (divide(over[part]) + divide(under[part] * rest)).min(255) as u8
                });
                Some(u32::from_le_bytes(mixed))
            },
        )
    };
    image_copied(context);
    result
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiTransparentBlt(
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: u64,
    source_x: i32,
    source_y: i32,
    source_width: i32,
    source_height: i32,
    transparent: u32,
) -> Bool {
    let from = (source_x, source_y, source_width, source_height);
    let target = (x, y, width, height);
    let kind = record::TRANSPARENT_BLT;
    if let Some(done) = keep(context, source, from, target, kind, transparent) {
        return done;
    }
    let transparent = swap(transparent);
    let result = {
        let mut table = table();
        let Some(source) = source_of(&mut table, context, source, from) else {
            return fail(INVALID_HANDLE);
        };
        transfer(
            &mut table,
            context,
            target,
            source,
            false,
            |_, _, over, _| (over & 0xFF_FFFF != transparent).then_some(over),
        )
    };
    image_copied(context);
    result
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Vertex {
    x: i32,
    y: i32,
    /// Red, green, blue and opacity, 16 bits each.
    color: [u16; 4],
}

const TRIANGLES: u32 = 2;

/// Blends the colors of the three corners.
fn triangle(table: &mut Table, context: u64, areas: &[Rect], corners: [Vertex; 3]) {
    let spots = corners.map(|corner| (corner.x as f64, corner.y as f64));
    let Some(target) = table.context(context) else {
        return;
    };
    let region = crate::path::fill([&spots[..]].into_iter(), true, &target.area);
    target.mark(&region.bounds().intersect(&target.area));
    let region = region.intersect(&crate::region::Region(areas.to_vec()));
    let bitmap = target.bitmap;
    let Some(target) = table.bitmap(bitmap) else {
        return;
    };
    let [a, b, c] = spots;
    let whole = (b.1 - c.1) * (a.0 - c.0) + (c.0 - b.0) * (a.1 - c.1);
    if whole == 0.0 {
        return;
    }
    for area in &region.0 {
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                // How much each corner weighs.
                let (dx, dy) = (x as f64 - c.0, y as f64 - c.1);
                let first = ((b.1 - c.1) * dx + (c.0 - b.0) * dy) / whole;
                let second = ((c.1 - a.1) * dx + (a.0 - c.0) * dy) / whole;
                let shares = [first, second, 1.0 - first - second];
                let part = |i: usize| {
                    let colors = corners.iter().zip(shares);
                    let level: f64 = colors.map(|(c, share)| c.color[i] as f64 * share).sum();
                    (level.clamp(0.0, 65535.0) as u32) >> 8
                };
                target.write(x, y, part(0) << 16 | part(1) << 8 | part(2));
            }
        }
    }
}

/// Rectangles, horizontally (0) or vertically (1), or triangles (2).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GdiGradientFill(
    context: u64,
    vertices: *const Vertex,
    count: u32,
    mesh: *const [u32; 2],
    meshes: u32,
    mode: u32,
) -> Bool {
    if mode > TRIANGLES {
        return fail(INVALID_PARAMETER);
    }
    if record::is_recording(context) {
        let corner = |index: usize| {
            // SAFETY: the caller guarantees that there are `count`.
            let vertex = unsafe { vertices.add(index).read_unaligned() };
            Point {
                x: vertex.x,
                y: vertex.y,
            }
        };
        let corners: Vec<Point> = (0..count as usize).map(corner).collect();
        let per = if mode == TRIANGLES { 3 } else { 2 };
        // SAFETY: the vertices are integers, and the shapes go in twos or in threes.
        unsafe {
            let size = count as usize * size_of::<Vertex>();
            let vertices = core::slice::from_raw_parts(vertices.cast::<u8>(), size);
            let mesh = core::slice::from_raw_parts(mesh.cast::<u32>(), meshes as usize * per);
            record::gradient(context, vertices, &corners, mesh, mode);
        }
        return TRUE;
    }
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let place = |target: &crate::context::Context, vertex: Vertex| {
        let at = target.place(Point {
            x: vertex.x,
            y: vertex.y,
        });
        Vertex {
            x: at.x,
            y: at.y,
            ..vertex
        }
    };
    let placed: Vec<Vertex> = (0..count as usize)
        // SAFETY: the caller guarantees that there are `count`.
        .map(|index| place(target, unsafe { vertices.add(index).read_unaligned() }))
        .collect();
    let areas = target.visible();
    let bitmap = target.bitmap;
    if mode == TRIANGLES {
        for index in 0..meshes as usize {
            // SAFETY: with this mode they are triples.
            let corners = unsafe { mesh.cast::<[u32; 3]>().add(index).read_unaligned() };
            if corners.iter().any(|&vertex| vertex >= count) {
                return FALSE;
            }
            let corners = corners.map(|vertex| placed[vertex as usize]);
            triangle(&mut table, context, &areas, corners);
        }
        return TRUE;
    }
    for index in 0..meshes as usize {
        let pair = unsafe { *mesh.add(index) };
        if pair.iter().any(|&vertex| vertex >= count) {
            return FALSE;
        }
        let [mut a, mut b] = pair.map(|vertex| placed[vertex as usize]);
        if [a.x, a.y][mode as usize] > [b.x, b.y][mode as usize] {
            (a, b) = (b, a);
        }
        let whole = Rect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
        let length = [whole.width(), whole.height()][mode as usize].max(1);
        if let Some(target) = table.context(context) {
            target.mark(&whole.intersect(&target.area));
        }
        let Some(target) = table.bitmap(bitmap) else {
            continue;
        };
        for area in &areas {
            let area = area.intersect(&whole);
            for y in area.top..area.bottom {
                for x in area.left..area.right {
                    let at = [x - whole.left, y - whole.top][mode as usize] as i64;
                    let part = |i: usize| {
                        let (from, to) = (a.color[i] as i64, b.color[i] as i64);
                        // What changes in each pixel is rounded down.
                        let step = ((to - from) << 8).div_euclid(length as i64);
                        (((from << 8) + step * at) >> 16) as u32
                    };
                    target.write(x, y, part(0) << 16 | part(1) << 8 | part(2));
                }
            }
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPixel(context: u64, x: i32, y: i32) -> u32 {
    const INVALID_COLOR: u32 = u32::MAX;
    let mut table = table();
    let Some(target) = table.context(context) else {
        return INVALID_COLOR;
    };
    let Point { x, y } = target.place(Point { x, y });
    let colors = [target.state.text_color, target.state.back_color];
    let visible = target.visible().iter().any(|area| area.contains(x, y));
    if target.screen {
        let pixel = Rect::sized(x, y, 1, 1);
        let pixel = visible.then(|| screen_pixels(&pixel)).flatten();
        return pixel.map_or(INVALID_COLOR, |pixel| swap(pixel.read(0, 0)));
    }
    let bitmap = target.bitmap;
    match table.bitmap(bitmap) {
        Some(bitmap) if visible => {
            let color = bitmap.read(x, y);
            match bitmap.is_mono() {
                true => swap(colors[color as usize & 1]),
                false => swap(color),
            }
        }
        _ => INVALID_COLOR,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetPixel(context: u64, x: i32, y: i32, color: u32) -> u32 {
    const INVALID_COLOR: u32 = u32::MAX;
    crate::record::pixel(context, x, y, color);
    let mut table = table();
    let Some(target) = table.context(context) else {
        return INVALID_COLOR;
    };
    let Point { x, y } = target.place(Point { x, y });
    if !target.visible().iter().any(|area| area.contains(x, y)) {
        return INVALID_COLOR;
    }
    target.mark(&Rect::sized(x, y, 1, 1));
    let (bitmap, rop) = (target.bitmap, rop_of(target.state.rop));
    let Some(bitmap) = table.bitmap(bitmap) else {
        return INVALID_COLOR;
    };
    let result = combine(rop, swap(color), 0, bitmap.read(x, y));
    bitmap.write(x, y, result);
    color & 0xFF_FFFF
}

#[unsafe(no_mangle)]
pub extern "system" fn SetPixelV(context: u64, x: i32, y: i32, color: u32) -> Bool {
    (SetPixel(context, x, y, color) != u32::MAX) as Bool
}

/// Where there is a one in a one-bit bitmap, counting from a point.
fn mask_of(table: &Table, mask: u64, x: i32, y: i32) -> Option<impl Fn(i32, i32) -> bool + use<>> {
    let mask: Surface = (**table.bitmap(mask)?).clone();
    if !mask.is_mono() {
        return None;
    }
    let pixels = mask.read_all();
    let bounds = mask.bounds();
    Some(move |column: i32, row: i32| {
        let (column, row) = (column + x, row + y);
        bounds.contains(column, row) && pixels[(row * bounds.right + column) as usize] != 0
    })
}

/// Two operations at once: one where the mask has a one, and another where it has a zero.
#[unsafe(no_mangle)]
pub extern "system" fn MaskBlt(
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source: u64,
    source_x: i32,
    source_y: i32,
    mask: u64,
    mask_x: i32,
    mask_y: i32,
    rop: u32,
) -> Bool {
    if mask == 0 {
        let rop = rop & 0xFF_FFFF;
        return BitBlt(
            context, x, y, width, height, source, source_x, source_y, rop,
        );
    }
    let result = {
        let mut table = table();
        let Some(mask) = mask_of(&table, mask, mask_x, mask_y) else {
            return fail(INVALID_PARAMETER);
        };
        let from = (source_x, source_y, width, height);
        let Some(source) = source_of(&mut table, context, source, from) else {
            return fail(INVALID_HANDLE);
        };
        let brush = pattern(&mut table, context);
        let origin = table
            .context(context)
            .map_or(Point::default(), |context| context.place(Point { x, y }));
        let target = (x, y, width, height);
        transfer(
            &mut table,
            context,
            target,
            source,
            false,
            |x, y, source, under| {
                let shift = if mask(x - origin.x, y - origin.y) {
                    16
                } else {
                    24
                };
                let pattern = brush.as_ref().and_then(|brush| brush(x, y)).unwrap_or(0);
                Some(combine((rop >> shift) as u8, pattern, source, under))
            },
        )
    };
    image_copied(context);
    result
}

/// Copies an image into a parallelogram, of which three corners are given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PlgBlt(
    context: u64,
    corners: *const [Point; 3],
    source: u64,
    source_x: i32,
    source_y: i32,
    width: i32,
    height: i32,
    mask: u64,
    mask_x: i32,
    mask_y: i32,
) -> Bool {
    if corners.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let [a, b, c] = unsafe { corners.read_unaligned() }.map(crate::matrix::spot);
    let result = {
        let mut table = table();
        let mask = match mask {
            0 => None,
            _ => match mask_of(&table, mask, mask_x, mask_y) {
                Some(mask) => Some(mask),
                None => return fail(INVALID_PARAMETER),
            },
        };
        let from = (source_x, source_y, width, height);
        let Some(source) = source_of(&mut table, context, source, from) else {
            return fail(INVALID_HANDLE);
        };
        let Some(target) = table.context(context) else {
            return fail(INVALID_HANDLE);
        };
        let square = Matrix {
            a: b.0 - a.0,
            b: b.1 - a.1,
            c: c.0 - a.0,
            d: c.1 - a.1,
            e: a.0,
            f: a.1,
        };
        let place = square.then(&target.matrix());
        let allowed = |x: i32, y: i32| mask.as_ref().is_none_or(|mask| mask(x, y));
        skewed(
            &mut table,
            context,
            &place,
            source,
            allowed,
            |_, _, over, _| Some(over),
        )
    };
    image_copied(context);
    result
}
