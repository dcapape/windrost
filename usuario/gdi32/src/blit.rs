//! Copias de imágenes: del mismo tamaño, estiradas, transparentes y mezcladas.

use crate::bitmap::{InfoHeader, Surface, dib};
use crate::context::image_copied;
use crate::draw::rop_of;
use crate::objects::{BrushKind, Table, table};
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, TRUE, fail, swap};
use alloc::vec::Vec;
use comun::window::Rect;

const SRCCOPY: u32 = 0x00CC_0020;
const HALFTONE: i32 = 4;

/// Aplica una operación entre el pincel, el origen y el destino. El byte dice el
/// resultado para cada combinación de un bit de cada uno.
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

/// ¿Depende del origen, o del pincel?
fn uses(rop: u8) -> (bool, bool) {
    let source = (rop >> 2 & 0x33) != rop & 0x33;
    let pattern = rop >> 4 != rop & 0xF;
    (source, pattern)
}

/// Colores de un pincel según el píxel, en coordenadas del mapa de bits.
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

/// Un origen ya preparado: sus píxeles y qué parte se copia.
struct Source {
    surface: Surface,
    /// Puede tener el ancho o el alto negativo, para darle la vuelta.
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    /// Colores que dan los de un bit.
    colors: [u32; 2],
    /// Color que se convierte en un uno al copiar en uno de un bit.
    back: u32,
}

/// Recorre los píxeles del destino que se ven y el que les toca del origen.
/// `mix` recibe la posición, el origen y el destino.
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
    let origin = target.origin();
    // Con el tamaño negativo, la posición es la del último píxel.
    let first = |at: i32, size: i32| if size < 0 { at + size + 1 } else { at };
    let whole = Rect::sized(
        first(x + origin.0, width),
        first(y + origin.1, height),
        width.abs(),
        height.abs(),
    );
    let areas = target.visible();
    target.mark(&whole.intersect(&target.area));
    let bitmap = target.bitmap;
    let Some(target) = table.bitmap(bitmap) else {
        return TRUE; // la pantalla entera: no se dibuja en ella
    };
    // Si uno de los dos va al revés, se copia dado la vuelta.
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
    // Para copiar de un mapa de bits en sí mismo, primero se aparta.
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
    // Primer píxel y siguiente al último del origen que tocan a uno del destino.
    let average = average && (whole.width() < from.width() || whole.height() < from.height());
    let span = |at: i32, to: i32, from: i32, flip: bool| {
        let (at, from, to) = (at as i64, from as i64, to as i64);
        if !average {
            // El que cae en el centro.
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
                        // Se compara también el byte que sobra, como hace Windows.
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

/// Copia directa, cuando no hay nada que convertir. Devuelve si ha podido.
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
    let origin = target.origin();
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
            // SAFETY: la zona cabe en los dos y no son la misma memoria.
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

/// El origen que hay en otro contexto.
fn source_of(
    table: &mut Table,
    target: u64,
    context: u64,
    (x, y, width, height): (i32, i32, i32, i32),
) -> Option<Source> {
    let colors = table.context(target)?;
    let colors = [colors.state.text_color, colors.state.back_color];
    let context = table.context(context)?;
    let (left, top) = context.origin();
    let (bitmap, back) = (context.bitmap, context.state.back_color);
    Some(Source {
        surface: (**table.bitmap(bitmap)?).clone(),
        left: x + left,
        top: y + top,
        width,
        height,
        colors,
        back,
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
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let (left, top) = target.origin();
    let area = Rect::sized(
        x + left + width.min(0),
        y + top + height.min(0),
        width.abs(),
        height.abs(),
    );
    crate::draw::fill(&mut table, context, &[area], (rop >> 16) as u8)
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
    // No importa que haya ventanas por capas: cada una tiene sus píxeles.
    const CAPTURE: u32 = 0x4000_0000;
    let rop = rop & !CAPTURE;
    if !uses((rop >> 16) as u8).0 {
        return PatBlt(context, x, y, width, height, rop);
    }
    let result = {
        let mut table = table();
        let from = (source_x, source_y, width, height);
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
    let result = {
        let mut table = table();
        let from = (source_x, source_y, source_width, source_height);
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
        // Las filas se cuentan desde abajo, también si la primera es la de arriba.
        top: surface.height - source_y - source_height,
        left: source_x,
        width: source_width,
        height: source_height,
        colors: [0, 0xFF_FFFF],
        back: 0xFF_FFFF,
        surface,
    };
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
    // En memoria solo están `count` líneas desde `start`, contadas desde abajo.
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
    };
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

/// `AlphaBlend` de `msimg32`. La mezcla llega como cuatro bytes en un entero.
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
    // Divide entre 255 redondeando.
    let divide = |product: u32| {
        let product = product + 128;
        (product + (product >> 8)) >> 8
    };
    let result = {
        let mut table = table();
        let from = (source_x, source_y, source_width, source_height);
        let Some(source) = source_of(&mut table, context, source, from) else {
            return fail(INVALID_HANDLE);
        };
        let target = (x, y, width, height);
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
    let transparent = swap(transparent);
    let result = {
        let mut table = table();
        let from = (source_x, source_y, source_width, source_height);
        let Some(source) = source_of(&mut table, context, source, from) else {
            return fail(INVALID_HANDLE);
        };
        let target = (x, y, width, height);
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
    /// Rojo, verde, azul y opacidad, de 16 bits.
    color: [u16; 4],
}

/// Solo rectángulos: en horizontal (0) o en vertical (1).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GdiGradientFill(
    context: u64,
    vertices: *const Vertex,
    count: u32,
    mesh: *const [u32; 2],
    meshes: u32,
    mode: u32,
) -> Bool {
    if mode > 1 {
        return fail(INVALID_PARAMETER);
    }
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let (left, top) = target.origin();
    let areas = target.visible();
    let bitmap = target.bitmap;
    for index in 0..meshes as usize {
        let pair = unsafe { *mesh.add(index) };
        if pair.iter().any(|&vertex| vertex >= count) {
            return FALSE;
        }
        let [mut a, mut b] = pair.map(|vertex| unsafe { *vertices.add(vertex as usize) });
        if [a.x, a.y][mode as usize] > [b.x, b.y][mode as usize] {
            (a, b) = (b, a);
        }
        let area = Rect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
        let whole = area.offset(left, top);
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
                        // Lo que cambia en cada píxel se redondea hacia abajo.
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
    let (left, top) = target.origin();
    let (x, y) = (x + left, y + top);
    let colors = [target.state.text_color, target.state.back_color];
    let visible = target.visible().iter().any(|area| area.contains(x, y));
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
    let mut table = table();
    let Some(target) = table.context(context) else {
        return INVALID_COLOR;
    };
    let (left, top) = target.origin();
    let (x, y) = (x + left, y + top);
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
