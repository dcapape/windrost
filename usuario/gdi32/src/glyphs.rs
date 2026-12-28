//! Lo que se pregunta de una fuente: sus tablas, sus medidas y el contorno de cada letra.

use crate::face::{File, Glyph, name_of};
use crate::matrix::Matrix;
use crate::path::Line;
use crate::text::{Font, Metrics, characters, metrics, text, with_font};
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, Point, TRUE, fail, wide};
use alloc::vec::Vec;
use comun::window::Rect;

const GDI_ERROR: u32 = u32::MAX;

/// Un trozo de una tabla de la fuente, o de todo el archivo si no se dice cuál.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFontData(
    context: u64,
    table: u32,
    offset: u32,
    target: *mut u8,
    size: u32,
) -> u32 {
    /// `ttcf`: la colección entera.
    const COLLECTION: u32 = u32::from_le_bytes(*b"ttcf");
    let given = with_font(context, |font, _| {
        let file = font.letters.file()?;
        let data = match table {
            0 | COLLECTION => file.data,
            _ => find_table(file, table.to_le_bytes())?,
        };
        let data = data.get(offset as usize..)?;
        if target.is_null() || size == 0 {
            return Some(data.len() as u32);
        }
        let count = data.len().min(size as usize);
        // SAFETY: quien llama garantiza el tamaño.
        unsafe { target.copy_from_nonoverlapping(data.as_ptr(), count) };
        Some(count as u32)
    });
    given.flatten().unwrap_or(GDI_ERROR)
}

fn find_table(file: &File, name: [u8; 4]) -> Option<&'static [u8]> {
    let tag = ttf_parser::Tag::from_bytes(&name);
    file.parsed.raw_face().table(tag)
}

/// Un número de 16 bits de una tabla.
fn short(table: Option<&[u8]>, at: usize) -> i32 {
    let bytes = table.and_then(|table| table.get(at..at + 2));
    bytes.map_or(0, |b| i16::from_be_bytes([b[0], b[1]]) as i32)
}

fn long(table: Option<&[u8]>, at: usize) -> u32 {
    let bytes = table.and_then(|table| table.get(at..at + 4));
    bytes.map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// `OUTLINETEXTMETRIC`. Los nombres van detrás, y en su sitio está dónde.
#[repr(C)]
struct Outline<T> {
    size: u32,
    metrics: Metrics<T>,
    filler: u8,
    panose: [u8; 10],
    selection: u32,
    kind: u32,
    slope_rise: i32,
    slope_run: i32,
    italic_angle: i32,
    em_square: u32,
    ascent: i32,
    descent: i32,
    line_gap: u32,
    cap_height: u32,
    x_height: u32,
    bounds: Rect,
    mac_ascent: i32,
    mac_descent: i32,
    mac_line_gap: u32,
    minimum: u32,
    subscript: [Point; 2],
    superscript: [Point; 2],
    strikeout_size: u32,
    strikeout_position: i32,
    underscore_size: i32,
    underscore_position: i32,
    names: [u64; 4],
}

fn outline_of<T>(font: &Font, limits: [T; 4]) -> Option<(Outline<T>, [Vec<u16>; 4])> {
    use ttf_parser::name_id::{FAMILY, FULL_NAME, SUBFAMILY, UNIQUE_ID};
    let file = font.letters.file()?;
    let scaled = |units: i32| font.letters.scaled(units);
    let (os2, head) = (find_table(file, *b"OS/2"), find_table(file, *b"head"));
    let (hhea, post) = (find_table(file, *b"hhea"), find_table(file, *b"post"));
    let mut panose = [0; 10];
    if let Some(found) = os2.and_then(|table| table.get(32..42)) {
        panose.copy_from_slice(found);
    }
    let pair = |at: usize| {
        [
            Point {
                x: scaled(short(os2, at)),
                y: scaled(short(os2, at + 2)),
            },
            Point {
                x: scaled(short(os2, at + 4)),
                y: scaled(short(os2, at + 6)),
            },
        ]
    };
    let family = String16::from(font.log.name());
    let own = |which| name_of(&file.parsed, which).unwrap_or_default();
    let family = match family.is_empty() {
        true => own(FAMILY),
        false => family,
    };
    let names = [family, own(FULL_NAME), own(SUBFAMILY), own(UNIQUE_ID)];
    let found = Outline {
        size: 0,
        metrics: metrics(font, limits),
        filler: 0,
        panose,
        selection: short(os2, 62) as u16 as u32,
        kind: short(os2, 8) as u16 as u32,
        slope_rise: short(hhea, 18),
        slope_run: short(hhea, 20),
        // En décimas de grado; en la fuente, con 16 bits de decimales.
        italic_angle: ((long(post, 4) as i32 as i64 * 10) >> 16) as i32,
        em_square: font.letters.face().units as u32,
        ascent: scaled(short(os2, 68)),
        descent: scaled(short(os2, 70)),
        line_gap: scaled(short(os2, 72)) as u32,
        cap_height: scaled(short(os2, 88)) as u32,
        x_height: scaled(short(os2, 86)) as u32,
        bounds: Rect::new(
            scaled(short(head, 36)),
            scaled(short(head, 42)),
            scaled(short(head, 40)),
            scaled(short(head, 38)),
        ),
        mac_ascent: scaled(short(hhea, 4)),
        mac_descent: scaled(short(hhea, 6)),
        mac_line_gap: scaled(short(hhea, 8)) as u32,
        minimum: short(head, 46) as u32,
        subscript: pair(10),
        superscript: pair(18),
        strikeout_size: scaled(short(os2, 26)).max(1) as u32,
        strikeout_position: scaled(short(os2, 28)),
        underscore_size: scaled(short(post, 10)).max(1),
        underscore_position: scaled(short(post, 8)),
        names: [0; 4],
    };
    Some((found, names))
}

type String16 = Vec<u16>;

/// Escribe la estructura y los nombres, ya en el tipo de carácter que toca.
unsafe fn give_outline<T: Copy>(
    size: u32,
    target: *mut u8,
    mut outline: Outline<T>,
    names: [Vec<T>; 4],
) -> u32 {
    let fixed = size_of::<Outline<T>>();
    let mut at = fixed;
    for (place, name) in outline.names.iter_mut().zip(&names) {
        *place = at as u64;
        at += name.len() * size_of::<T>();
    }
    outline.size = at as u32;
    if target.is_null() {
        return at as u32;
    }
    if (size as usize) < fixed {
        return 0;
    }
    // Si no caben los nombres, se da lo demás.
    let fits = size as usize >= at;
    if !fits {
        outline.names = [0; 4];
        outline.size = fixed as u32;
    }
    // SAFETY: cabe, y quien llama garantiza el tamaño.
    unsafe {
        let starts = outline.names;
        target.cast::<Outline<T>>().write_unaligned(outline);
        if fits {
            for (start, name) in starts.into_iter().zip(&names) {
                let place = target.add(start as usize).cast::<T>();
                place.copy_from_nonoverlapping(name.as_ptr(), name.len());
            }
        }
    }
    if fits { at as u32 } else { fixed as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOutlineTextMetricsW(
    context: u64,
    size: u32,
    target: *mut u8,
) -> u32 {
    let limits = [' ' as u16, 0xFFFC, 0x1F, ' ' as u16];
    let found = with_font(context, |font, _| outline_of(font, limits)).flatten();
    let Some((outline, names)) = found else {
        return fail(INVALID_HANDLE) as u32;
    };
    let names = names.map(|mut name| {
        name.push(0);
        name
    });
    unsafe { give_outline(size, target, outline, names) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOutlineTextMetricsA(
    context: u64,
    size: u32,
    target: *mut u8,
) -> u32 {
    let limits = [b' ', 255, 0x1F, b' '];
    let found = with_font(context, |font, _| outline_of(font, limits)).flatten();
    let Some((outline, names)) = found else {
        return fail(INVALID_HANDLE) as u32;
    };
    let names = names.map(|name| {
        let mut bytes = alloc::string::String::from_utf16_lossy(&name).into_bytes();
        bytes.push(0);
        bytes
    });
    unsafe { give_outline(size, target, outline, names) }
}

/// `GLYPHMETRICS`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GlyphMetrics {
    width: u32,
    height: u32,
    origin: Point,
    advance: [i16; 2],
}

/// `MAT2`: cuatro números con 16 bits de decimales.
unsafe fn small_matrix(matrix: *const [u32; 4]) -> Matrix {
    if matrix.is_null() {
        return Matrix::SAME;
    }
    // SAFETY: lo garantiza quien llama.
    let [a, b, c, d] = unsafe { matrix.read_unaligned() }.map(|part| part as i32 as f64 / 65536.0);
    // Está pensada con el eje vertical hacia arriba.
    Matrix {
        a,
        b: -b,
        c: -c,
        d,
        e: 0.0,
        f: 0.0,
    }
}

const GRAY2: u32 = 4;
const GRAY4: u32 = 5;
const GRAY8: u32 = 6;

/// La imagen de una letra, con las filas alineadas a cuatro bytes.
fn bitmap_of(lines: &[Line], area: &Rect, format: u32) -> Vec<u8> {
    let covered = crate::raster::cover(lines, area);
    let (width, height) = (area.width() as usize, area.height() as usize);
    let stride = match format {
        1 => width.div_ceil(32) * 4,
        _ => width.div_ceil(4) * 4,
    };
    let levels = match format {
        GRAY2 => 4.0,
        GRAY4 => 16.0,
        _ => 64.0,
    };
    let mut data = alloc::vec![0u8; stride * height];
    for (index, covered) in covered.into_iter().enumerate() {
        let (row, column) = (index / width.max(1), index % width.max(1));
        match format {
            1 if covered >= 0.5 => data[row * stride + column / 8] |= 0x80 >> (column % 8),
            1 => {}
            _ => data[row * stride + column] = (covered * levels + 0.5) as u8,
        }
    }
    data
}

/// El contorno como `TTPOLYGONHEADER` y sus curvas, con puntos de 16 bits de decimales y el
/// eje vertical hacia arriba.
fn native_of(path: &crate::path::Path) -> Vec<u8> {
    const LINE: u16 = 1;
    const CUBIC: u16 = 3;
    const POLYGON: u32 = 24;
    let mut data: Vec<u8> = Vec::new();
    let mut start = 0;
    let fixed = |value: f64| (crate::matrix::round(value * 65536.0) as u32).to_le_bytes();
    let point = |data: &mut Vec<u8>, at: crate::matrix::Spot| {
        data.extend(fixed(at.0));
        data.extend(fixed(-at.1));
    };
    // Dónde está el número de puntos del último tramo, y de qué es.
    let mut run: Option<(usize, u16)> = None;
    let finish = |data: &mut Vec<u8>, start: usize| {
        let length = (data.len() - start) as u32;
        if length > 0 {
            data[start..start + 4].copy_from_slice(&length.to_le_bytes());
        }
    };
    for &(at, kind) in &path.points {
        let kind = kind & !1;
        if kind == 6 {
            finish(&mut data, start);
            start = data.len();
            data.extend([0; 4]);
            data.extend(POLYGON.to_le_bytes());
            point(&mut data, at);
            run = None;
            continue;
        }
        let kind = if kind == 4 { CUBIC } else { LINE };
        let place = match run {
            Some((place, same)) if same == kind => place,
            _ => {
                data.extend(kind.to_le_bytes());
                data.extend([0; 2]);
                run = Some((data.len() - 2, kind));
                data.len() - 2
            }
        };
        let count = u16::from_le_bytes([data[place], data[place + 1]]) + 1;
        data[place..place + 2].copy_from_slice(&count.to_le_bytes());
        point(&mut data, at);
    }
    finish(&mut data, start);
    data
}

unsafe fn glyph_outline(
    context: u64,
    glyph: Glyph,
    format: u32,
    target: *mut GlyphMetrics,
    size: u32,
    buffer: *mut u8,
    matrix: *const [u32; 4],
) -> u32 {
    let change = unsafe { small_matrix(matrix) };
    let found = with_font(context, |font, _| {
        let path = font.letters.outline(glyph, font.slants()).moved(&change);
        (path, font.advance(glyph))
    });
    let Some((path, advance)) = found else {
        fail(INVALID_HANDLE);
        return GDI_ERROR;
    };
    let lines = path.flat();
    let area = crate::raster::bounds(&lines);
    // Lo que avanza la pluma también se transforma.
    let step = change.point(Point { x: advance, y: 0 });
    let found = GlyphMetrics {
        width: area.width().max(1) as u32,
        height: area.height().max(1) as u32,
        origin: Point {
            x: area.left,
            y: -area.top,
        },
        advance: [step.x as i16, -step.y as i16],
    };
    if !target.is_null() {
        // SAFETY: lo garantiza quien llama.
        unsafe { target.write_unaligned(found) };
    }
    let data = match format {
        0 => return 0, // GGO_METRICS
        1 | GRAY2 | GRAY4 | GRAY8 => bitmap_of(&lines, &area, format),
        // GGO_NATIVE solo tiene curvas de segundo grado: se da con rectas.
        2 => {
            let flat = lines.into_iter().map(|line| line.points);
            let mut path = crate::path::Path::default();
            flat.for_each(|points| path.add(crate::path::Path::lines(points, true)));
            native_of(&path)
        }
        3 => native_of(&path), // GGO_BEZIER
        _ => {
            fail(INVALID_PARAMETER);
            return GDI_ERROR;
        }
    };
    if buffer.is_null() || size == 0 {
        return data.len() as u32;
    }
    if (size as usize) < data.len() {
        fail(INVALID_PARAMETER);
        return GDI_ERROR;
    }
    // SAFETY: cabe entera.
    unsafe { buffer.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    data.len() as u32
}

/// `GGO_GLYPH_INDEX`: la letra es el número de su dibujo.
const BY_INDEX: u32 = 0x80;
const UNHINTED: u32 = 0x100;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGlyphOutlineW(
    context: u64,
    letter: u32,
    format: u32,
    target: *mut GlyphMetrics,
    size: u32,
    buffer: *mut u8,
    matrix: *const [u32; 4],
) -> u32 {
    let glyph = match format & BY_INDEX {
        0 => Glyph::Letter(char::from_u32(letter).unwrap_or(char::REPLACEMENT_CHARACTER)),
        _ => Glyph::Index(letter as u16),
    };
    let format = format & !(BY_INDEX | UNHINTED);
    unsafe { glyph_outline(context, glyph, format, target, size, buffer, matrix) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGlyphOutlineA(
    context: u64,
    letter: u32,
    format: u32,
    target: *mut GlyphMetrics,
    size: u32,
    buffer: *mut u8,
    matrix: *const [u32; 4],
) -> u32 {
    // De los de un byte, solo el inglés es igual en UTF-8.
    unsafe { GetGlyphOutlineW(context, letter, format, target, size, buffer, matrix) }
}

/// Los números de los dibujos de un texto. Los que no hay son cero, o `0xFFFF` si se pide.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGlyphIndicesW(
    context: u64,
    units: *const u16,
    count: i32,
    target: *mut u16,
    flags: u32,
) -> u32 {
    const MARK_MISSING: u32 = 1;
    let units = unsafe { text(units, count) };
    let missing = if flags & MARK_MISSING != 0 { 0xFFFF } else { 0 };
    let found = with_font(context, |font, _| {
        for (index, &unit) in units.iter().enumerate() {
            let glyph = char::from_u32(unit as u32).and_then(|c| font.letters.glyph_of(c));
            if !target.is_null() {
                // SAFETY: hay uno por cada carácter.
                unsafe { *target.add(index) = glyph.unwrap_or(missing) };
            }
        }
    });
    match found {
        Some(()) => units.len() as u32,
        None => {
            fail(INVALID_HANDLE);
            GDI_ERROR
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGlyphIndicesA(
    context: u64,
    bytes: *const u8,
    count: i32,
    target: *mut u16,
    flags: u32,
) -> u32 {
    let units = unsafe { wide(bytes, count.max(0) as usize) };
    unsafe { GetGlyphIndicesW(context, units.as_ptr(), units.len() as i32, target, flags) }
}

/// Qué letras tiene la fuente (`GLYPHSET`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFontUnicodeRanges(context: u64, target: *mut u32) -> u32 {
    let ranges = with_font(context, |font, _| {
        let mut ranges: Vec<(u16, u16)> = Vec::new();
        for unit in 0x20..0xFFFEu16 {
            let has =
                char::from_u32(unit as u32).is_some_and(|c| font.letters.glyph_of(c).is_some());
            match ranges.last_mut() {
                _ if !has => {}
                Some((first, count)) if *first as u32 + *count as u32 == unit as u32 => *count += 1,
                _ => ranges.push((unit, 1)),
            }
        }
        ranges
    });
    let Some(ranges) = ranges else {
        return fail(INVALID_HANDLE) as u32;
    };
    let size = 16 + 4 * ranges.len() as u32;
    if !target.is_null() {
        let total = ranges.iter().map(|range| range.1 as u32).sum();
        // SAFETY: quien llama ha preguntado antes cuánto ocupa.
        unsafe {
            target
                .cast::<[u32; 4]>()
                .write_unaligned([size, 0, total, ranges.len() as u32]);
            for (index, (first, count)) in ranges.iter().enumerate() {
                let range = *first as u32 | (*count as u32) << 16;
                target.add(4 + index).write_unaligned(range);
            }
        }
    }
    size
}

/// Lo que mide cada letra: lo que deja antes, su dibujo y lo que deja después.
fn abc(font: &Font, glyph: Glyph) -> [i32; 3] {
    let advance = font.advance(glyph);
    let [left, _, width, _] = font.letters.cell(glyph);
    match width {
        0 => [0, advance, 0],
        _ => [left, width, advance - left - width],
    }
}

/// Aplica algo a cada letra de un tramo, o a cada número de una lista.
fn each<T>(
    context: u64,
    glyphs: impl Iterator<Item = Glyph>,
    target: *mut T,
    measure: impl Fn(&Font, Glyph) -> T,
) -> Bool {
    let done = with_font(context, |font, _| {
        for (index, glyph) in glyphs.enumerate() {
            // SAFETY: quien llama garantiza que hay sitio para todas.
            unsafe { target.add(index).write_unaligned(measure(font, glyph)) };
        }
    });
    match done {
        Some(()) => TRUE,
        None => fail(INVALID_HANDLE),
    }
}

fn letters(first: u32, last: u32) -> impl Iterator<Item = Glyph> {
    (first..=last)
        .map(|code| char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
        .map(Glyph::Letter)
}

/// Los números de una lista o, sin ella, los que siguen al primero.
unsafe fn indices(first: u32, count: u32, list: *const u16) -> impl Iterator<Item = Glyph> {
    (0..count).map(move |at| {
        Glyph::Index(match list.is_null() {
            true => (first + at) as u16,
            // SAFETY: quien llama garantiza que hay `count`.
            false => unsafe { list.add(at as usize).read_unaligned() },
        })
    })
}

/// Las medidas de un tramo de letras, cada una con el tipo de lo que da.
macro_rules! by_letter {
    ($($name:ident: $kind:ty = $measure:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(
            context: u64,
            first: u32,
            last: u32,
            target: *mut $kind,
        ) -> Bool {
            each(context, letters(first, last), target, $measure)
        }
    )* };
}

fn exact(font: &Font, glyph: Glyph) -> f32 {
    font.letters.exact_advance(glyph)
}

fn exact_abc(font: &Font, glyph: Glyph) -> [f32; 3] {
    let [left, _, width, _] = font.letters.cell(glyph).map(|size| size as f32);
    [left, width, exact(font, glyph) - left - width]
}

by_letter! {
    GetCharABCWidthsW: [i32; 3] = abc;
    GetCharABCWidthsA: [i32; 3] = abc;
    GetCharABCWidthsFloatW: [f32; 3] = exact_abc;
    GetCharABCWidthsFloatA: [f32; 3] = exact_abc;
    GetCharWidthA: i32 = |font, glyph| font.advance(glyph);
    GetCharWidth32A: i32 = |font, glyph| font.advance(glyph);
    // En dieciseisavos.
    GetCharWidthFloatW: f32 = |font, glyph| exact(font, glyph) / 16.0;
    GetCharWidthFloatA: f32 = |font, glyph| exact(font, glyph) / 16.0;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharABCWidthsI(
    context: u64,
    first: u32,
    count: u32,
    list: *const u16,
    target: *mut [i32; 3],
) -> Bool {
    each(context, unsafe { indices(first, count, list) }, target, abc)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharWidthI(
    context: u64,
    first: u32,
    count: u32,
    list: *const u16,
    target: *mut i32,
) -> Bool {
    let glyphs = unsafe { indices(first, count, list) };
    each(context, glyphs, target, |font, glyph| font.advance(glyph))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPointI(
    context: u64,
    list: *const u16,
    count: i32,
    size: *mut Point,
) -> Bool {
    let none = core::ptr::null_mut();
    unsafe { GetTextExtentExPointI(context, list, count, -1, none, none, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentExPointI(
    context: u64,
    list: *const u16,
    count: i32,
    maximum: i32,
    fitting: *mut i32,
    widths: *mut i32,
    size: *mut Point,
) -> Bool {
    let list = unsafe { text(list, count) };
    let maximum = if maximum < 0 { i32::MAX } else { maximum };
    let whole = with_font(context, |font, state| {
        let (mut width, mut fit) = (0, 0);
        for (index, &glyph) in list.iter().enumerate() {
            width += font.advance(Glyph::Index(glyph)) + state.extra;
            if width <= maximum {
                fit = index as i32 + 1;
            }
            if !widths.is_null() && (fitting.is_null() || width <= maximum) {
                // SAFETY: hay uno por cada letra.
                unsafe { *widths.add(index) = width };
            }
        }
        (width, fit, font.letters.height())
    });
    let Some((x, fit, y)) = whole else {
        return fail(INVALID_HANDLE);
    };
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if !fitting.is_null() {
            *fitting = fit;
        }
        *size = Point { x, y };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPointA(
    context: u64,
    bytes: *const u8,
    count: i32,
    size: *mut Point,
) -> Bool {
    unsafe { crate::text::GetTextExtentPoint32A(context, bytes, count, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextFaceA(context: u64, count: i32, name: *mut u8) -> i32 {
    let Some(face) = with_font(context, |font, _| font.log.narrow()) else {
        return 0;
    };
    let face = face.name();
    let length = face.iter().position(|&byte| byte == 0).unwrap_or(31) + 1;
    if name.is_null() {
        return length as i32;
    }
    let count = length.min(count.max(0) as usize);
    if count > 0 {
        // SAFETY: caben `count`.
        unsafe {
            name.copy_from_nonoverlapping(face.as_ptr(), count);
            *name.add(count - 1) = 0;
        }
    }
    count as i32
}

/// Cuánto se acercan algunas parejas de letras. Las tablas modernas (`GPOS`) no se dan aquí,
/// tampoco en Windows: solo la antigua `kern`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKerningPairsW(
    context: u64,
    count: u32,
    target: *mut (u16, u16, i32),
) -> u32 {
    let pairs = with_font(context, |font, _| {
        let file = font.letters.file()?;
        let tables = file.parsed.tables().kern?;
        // De qué letra es cada dibujo.
        let mut owners: Vec<(u16, u16)> = (0x20..0xFFFEu16)
            .filter_map(|unit| {
                let c = char::from_u32(unit as u32)?;
                Some((font.letters.glyph_of(c)?, unit))
            })
            .collect();
        owners.sort_unstable();
        owners.dedup_by_key(|owner| owner.0);
        let owner = |glyph: u16| {
            let at = owners.binary_search_by_key(&glyph, |owner| owner.0).ok()?;
            Some(owners[at].1)
        };
        let mut pairs = Vec::new();
        for table in tables.subtables {
            let ttf_parser::kern::Format::Format0(table) = table.format else {
                continue;
            };
            for pair in table.pairs {
                let value = font.letters.scaled(pair.value as i32);
                let ends = (owner(pair.left().0), owner(pair.right().0));
                if let (Some(left), Some(right)) = ends
                    && value != 0
                {
                    pairs.push((left, right, value));
                }
            }
        }
        Some(pairs)
    });
    let pairs = pairs.flatten().unwrap_or_default();
    if target.is_null() {
        return pairs.len() as u32;
    }
    let given = pairs.len().min(count as usize);
    for (index, pair) in pairs[..given].iter().enumerate() {
        // SAFETY: caben `count`.
        unsafe { target.add(index).write_unaligned(*pair) };
    }
    given as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKerningPairsA(
    context: u64,
    count: u32,
    target: *mut (u16, u16, i32),
) -> u32 {
    unsafe { GetKerningPairsW(context, count, target) }
}

/// `GCP_RESULTSW`.
#[repr(C)]
pub struct Placement {
    size: u32,
    text: *mut u16,
    order: *mut u32,
    widths: *mut i32,
    carets: *mut i32,
    classes: *mut u8,
    glyphs: *mut u16,
    count: u32,
    fitting: i32,
}

/// Dónde va cada letra. El texto solo va de izquierda a derecha.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharacterPlacementW(
    context: u64,
    units: *const u16,
    count: i32,
    maximum: i32,
    results: *mut Placement,
    flags: u32,
) -> u32 {
    const LIMITED: u32 = 0x10_0000; // GCP_MAXEXTENT
    const NEUTRAL: u8 = 1;
    let units = unsafe { text(units, count) };
    let results = unsafe { results.as_mut() };
    let placed = with_font(context, |font, state| {
        let mut width = 0;
        let mut places = Vec::with_capacity(units.len());
        for c in characters(units) {
            let step = font.advance(Glyph::Letter(c)) + state.extra;
            if flags & LIMITED != 0 && width + step > maximum {
                break;
            }
            let glyph = font.letters.glyph_of(c).unwrap_or(0);
            places.push((glyph, step, width));
            // La segunda mitad de una letra de las de dos no ocupa nada.
            if c.len_utf16() == 2 {
                places.push((glyph, 0, width + step));
            }
            width += step;
        }
        (places, width, font.letters.height())
    });
    let Some((mut places, width, height)) = placed else {
        return fail(INVALID_HANDLE) as u32;
    };
    if let Some(results) = results {
        places.truncate(results.count as usize);
        for (index, &(glyph, step, start)) in places.iter().enumerate() {
            // SAFETY: cada lista que no sea nula tiene sitio para `count`.
            unsafe {
                if !results.text.is_null() {
                    *results.text.add(index) = units[index];
                }
                if !results.order.is_null() {
                    *results.order.add(index) = index as u32;
                }
                if !results.widths.is_null() {
                    *results.widths.add(index) = step;
                }
                if !results.carets.is_null() {
                    *results.carets.add(index) = start;
                }
                if !results.classes.is_null() {
                    *results.classes.add(index) = NEUTRAL;
                }
                if !results.glyphs.is_null() {
                    *results.glyphs.add(index) = glyph;
                }
            }
        }
        (results.count, results.fitting) = (places.len() as u32, places.len() as i32);
    }
    (width as u32 & 0xFFFF) | (height as u32) << 16
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharacterPlacementA(
    context: u64,
    bytes: *const u8,
    count: i32,
    maximum: i32,
    results: *mut Placement,
    flags: u32,
) -> u32 {
    let units = unsafe { wide(bytes, count.max(0) as usize) };
    // El texto que se devuelve va en bytes: se escribe aparte.
    let mut text = alloc::vec![0; units.len()];
    let own = match unsafe { results.as_mut() } {
        Some(results) if !results.text.is_null() => {
            Some(core::mem::replace(&mut results.text, text.as_mut_ptr()))
        }
        _ => None,
    };
    let (start, length) = (units.as_ptr(), units.len() as i32);
    let size = unsafe { GetCharacterPlacementW(context, start, length, maximum, results, flags) };
    if let Some(own) = own {
        // SAFETY: `results` no es nulo, y el sitio que dio era para el texto en bytes.
        unsafe {
            (*results).text = own;
            let given = (*results).count.min(count.max(0) as u32) as usize;
            own.cast::<u8>().copy_from_nonoverlapping(bytes, given);
        }
    }
    size
}

/// Ninguna de las fuentes pide un trato especial.
#[unsafe(no_mangle)]
pub extern "system" fn GetFontLanguageInfo(context: u64) -> u32 {
    match with_font(context, |_, _| ()) {
        Some(()) => 0,
        None => GDI_ERROR,
    }
}

/// `RASTERIZER_STATUS`: hay letras de contorno.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRasterizerCaps(target: *mut [u16; 3], size: u32) -> Bool {
    const AVAILABLE: u16 = 3;
    const SPANISH: u16 = 0x0C0A;
    if target.is_null() || size < 6 {
        return FALSE;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { target.write_unaligned([6, AVAILABLE, SPANISH]) };
    TRUE
}

/// `CHARSETINFO`: el alfabeto, su página de códigos y sus firmas.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CharsetInfo {
    charset: u32,
    page: u32,
    signature: [u32; 6],
}

/// Los de Windows, con el bit de cada uno.
const CHARSETS: [(u32, u32, u32); 16] = [
    (0, 1252, 0),
    (238, 1250, 1),
    (204, 1251, 2),
    (161, 1253, 3),
    (162, 1254, 4),
    (177, 1255, 5),
    (178, 1256, 6),
    (186, 1257, 7),
    (163, 1258, 8),
    (222, 874, 16),
    (128, 932, 17),
    (134, 936, 18),
    (129, 949, 19),
    (136, 950, 20),
    (130, 1361, 21),
    (2, 42, 31),
];

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateCharsetInfo(
    source: *const u32,
    target: *mut CharsetInfo,
    flags: u32,
) -> Bool {
    let wanted = source as usize as u32;
    let found = match flags {
        1 => CHARSETS.iter().find(|entry| entry.0 == wanted),
        2 => CHARSETS.iter().find(|entry| entry.1 == wanted),
        3 if !source.is_null() => {
            // Es una firma: vale el primer bit que tenga.
            // SAFETY: lo garantiza quien llama.
            let bits = unsafe { source.add(4).read_unaligned() };
            CHARSETS.iter().find(|entry| bits >> entry.2 & 1 != 0)
        }
        0x1000 => {
            // Un idioma: el alfabeto con el que se escribe.
            let page = match wanted & 0x3FF {
                0x01 | 0x20 | 0x29 => 1256,
                0x02 | 0x19 | 0x22 | 0x23 | 0x2F | 0x3F => 1251,
                0x05 | 0x0E | 0x15 | 0x18 | 0x1A | 0x1B | 0x1C | 0x24 => 1250,
                0x04 if matches!(wanted, 0x0404 | 0x0C04 | 0x1404) => 950,
                0x04 => 936,
                0x08 => 1253,
                0x0D => 1255,
                0x11 => 932,
                0x12 => 949,
                0x1E => 874,
                0x1F | 0x2C => 1254,
                0x25..=0x27 => 1257,
                0x2A => 1258,
                _ => 1252,
            };
            CHARSETS.iter().find(|entry| entry.1 == page)
        }
        _ => None,
    };
    let Some(&(charset, page, bit)) = found else {
        return fail(INVALID_PARAMETER);
    };
    if !target.is_null() {
        let info = CharsetInfo {
            charset,
            page,
            signature: [0, 0, 0, 0, 1 << bit, 0],
        };
        // SAFETY: lo garantiza quien llama.
        unsafe { target.write_unaligned(info) };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTextCharset(context: u64) -> i32 {
    unsafe { GetTextCharsetInfo(context, core::ptr::null_mut(), 0) }
}

/// También da qué letras tiene la fuente (`FONTSIGNATURE`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextCharsetInfo(
    context: u64,
    target: *mut [u32; 6],
    _flags: u32,
) -> i32 {
    const DEFAULT: i32 = 1;
    let found = with_font(context, |font, _| {
        let table = font
            .letters
            .file()
            .and_then(|file| find_table(file, *b"OS/2"));
        let parts = [42, 46, 50, 54, 78, 82].map(|at| long(table, at));
        (font.log.script(), parts)
    });
    let Some((charset, signature)) = found else {
        fail(INVALID_HANDLE);
        return DEFAULT;
    };
    if !target.is_null() {
        // SAFETY: lo garantiza quien llama.
        unsafe { target.write_unaligned(signature) };
    }
    // Uno sin decidir es el occidental.
    if charset as i32 == DEFAULT {
        0
    } else {
        charset as i32
    }
}

// Las fuentes que traen los programas. Solo las ve quien las añade.

/// Las que vienen de un archivo se recuerdan por su ruta.
static FILES: comun::user::Lock<Vec<(Vec<u16>, usize)>> = comun::user::Lock::new(Vec::new());

unsafe fn path_of(name: *const u16) -> Vec<u16> {
    if name.is_null() {
        return alloc::vec![0];
    }
    // SAFETY: acaba en nulo.
    unsafe {
        let length = (0..).take_while(|&at| *name.add(at) != 0).count();
        core::slice::from_raw_parts(name, length + 1).to_vec()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontResourceExW(name: *const u16, _: u32, _: u64) -> i32 {
    let path = unsafe { path_of(name) };
    let Some(data) = crate::face::read_path(&path) else {
        return 0;
    };
    let owner = crate::face::new_owner();
    let count = crate::face::install(data, owner);
    if count != 0 {
        FILES.lock().push((path, owner));
    }
    count as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveFontResourceExW(name: *const u16, _: u32, _: u64) -> Bool {
    let path = unsafe { path_of(name) };
    let mut files = FILES.lock();
    let Some(at) = files.iter().rposition(|file| file.0 == path) else {
        return FALSE;
    };
    let (_, owner) = files.remove(at);
    drop(files);
    (crate::face::uninstall(owner) != 0) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontResourceW(name: *const u16) -> i32 {
    unsafe { AddFontResourceExW(name, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveFontResourceW(name: *const u16) -> Bool {
    unsafe { RemoveFontResourceExW(name, 0, 0) }
}

/// La ruta de una función acabada en `A`.
unsafe fn wide_path(name: *const u8) -> Vec<u16> {
    if name.is_null() {
        return alloc::vec![0];
    }
    // SAFETY: acaba en nulo.
    let mut path = unsafe { wide(name, core::ffi::CStr::from_ptr(name.cast()).count_bytes()) };
    path.push(0);
    path
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontResourceExA(name: *const u8, flags: u32, _: u64) -> i32 {
    unsafe { AddFontResourceExW(wide_path(name).as_ptr(), flags, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveFontResourceExA(name: *const u8, flags: u32, _: u64) -> Bool {
    unsafe { RemoveFontResourceExW(wide_path(name).as_ptr(), flags, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontResourceA(name: *const u8) -> i32 {
    unsafe { AddFontResourceExA(name, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveFontResourceA(name: *const u8) -> Bool {
    unsafe { RemoveFontResourceExA(name, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddFontMemResourceEx(
    data: *const u8,
    size: u32,
    _reserved: u64,
    count: *mut u32,
) -> u64 {
    if data.is_null() || size == 0 || count.is_null() {
        return fail(INVALID_PARAMETER) as u64;
    }
    // SAFETY: quien llama garantiza el tamaño. Se copia: puede soltarlo al volver.
    let data = unsafe { core::slice::from_raw_parts(data, size as usize) }.to_vec();
    let owner = crate::face::new_owner();
    let added = crate::face::install(data, owner);
    // SAFETY: lo garantiza quien llama.
    unsafe { *count = added as u32 };
    match added {
        0 => fail(INVALID_PARAMETER) as u64,
        _ => owner as u64,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveFontMemResourceEx(owner: u64) -> Bool {
    match crate::face::uninstall(owner as usize) {
        0 => fail(INVALID_PARAMETER),
        _ => TRUE,
    }
}

/// Los `.fot` son de cuando las fuentes de contorno iban aparte. Ya no se hacen.
#[unsafe(no_mangle)]
pub extern "system" fn CreateScalableFontResourceW(_: u32, _: u64, _: u64, _: u64) -> Bool {
    fail(INVALID_PARAMETER)
}
