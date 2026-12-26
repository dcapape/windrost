//! Texto. De momento todas las fuentes son la de la consola, estirada: aquí se
//! cambiará por fuentes de verdad.

use crate::objects::{Object, table};
use crate::{Bool, FALSE, INVALID_HANDLE, Point, TRUE, fail, wide};
use alloc::vec::Vec;
use comun::font::glyph;
use comun::window::Rect;

/// `LOGFONTW` y, con otro tipo de carácter, `LOGFONTA`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AnyLogFont<T> {
    height: i32,
    width: i32,
    escapement: i32,
    orientation: i32,
    weight: i32,
    italic: u8,
    underline: u8,
    strike_out: u8,
    charset: u8,
    out_precision: u8,
    clip_precision: u8,
    quality: u8,
    pitch: u8,
    face: [T; 32],
}

pub type LogFont = AnyLogFont<u16>;

impl<T: Copy + Default> AnyLogFont<T> {
    fn with_face<U>(&self, face: [U; 32]) -> AnyLogFont<U> {
        AnyLogFont {
            height: self.height,
            width: self.width,
            escapement: self.escapement,
            orientation: self.orientation,
            weight: self.weight,
            italic: self.italic,
            underline: self.underline,
            strike_out: self.strike_out,
            charset: self.charset,
            out_precision: self.out_precision,
            clip_precision: self.clip_precision,
            quality: self.quality,
            pitch: self.pitch,
            face,
        }
    }
}

impl LogFont {
    pub fn stock(height: i32, name: &str) -> Self {
        let mut face = [0; 32];
        for (target, unit) in face.iter_mut().zip(name.encode_utf16()) {
            *target = unit;
        }
        Self {
            height,
            width: 0,
            escapement: 0,
            orientation: 0,
            weight: 400,
            italic: 0,
            underline: 0,
            strike_out: 0,
            charset: 0,
            out_precision: 0,
            clip_precision: 0,
            quality: 0,
            pitch: 0,
            face,
        }
    }

    /// La misma con el nombre en UTF-8.
    pub fn narrow(&self) -> AnyLogFont<u8> {
        let mut face = [0; 32];
        let mut at = 0;
        let units = self.face.iter().copied().take_while(|&unit| unit != 0);
        for c in char::decode_utf16(units) {
            let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
            if at + c.len_utf8() >= face.len() {
                break;
            }
            at += c.encode_utf8(&mut face[at..]).len();
        }
        self.with_face(face)
    }
}

pub struct Font {
    pub log: LogFont,
    /// Medios píxeles de pantalla por cada punto de ancho del dibujo. De alto son
    /// el doble, como en la consola.
    scale: i32,
    fixed: bool,
    bold: bool,
}

/// Puntos de ancho de cada dibujo, con el hueco que lo separa del siguiente.
const FULL: i32 = 8;

impl Font {
    pub fn new(log: LogFont) -> Self {
        const FIXED_PITCH: u8 = 1;
        const FAMILY: u8 = 0xF0;
        const MODERN: u8 = 0x30;
        let size = if log.height == 0 {
            16
        } else {
            log.height.abs()
        };
        let units = log.face.iter().take_while(|&&unit| unit != 0);
        let name: Vec<u8> = units.map(|&u| (u as u8).to_ascii_lowercase()).collect();
        let monospaced = ["consol", "courier", "mono", "terminal", "fixed"];
        let named = |part: &&str| name.windows(part.len()).any(|w| w == part.as_bytes());
        Self {
            log,
            // Con 16 píxeles o menos sale el tamaño de la consola: más pequeño no
            // se leería.
            scale: ((size + 4) / 8).clamp(2, 64),
            fixed: log.pitch & 3 == FIXED_PITCH
                || log.pitch & FAMILY == MODERN
                || monospaced.iter().any(named),
            bold: log.weight >= 600,
        }
    }

    pub fn height(&self) -> i32 {
        FULL * self.scale
    }

    pub fn ascent(&self) -> i32 {
        self.height() * 7 / 8
    }

    /// Primer punto con dibujo de una letra y cuántos ocupa con su separación.
    fn columns(&self, c: char) -> (i32, i32) {
        if self.fixed || c.is_ascii_digit() || !matches!(c, ' '..='\u{24FF}') {
            return (0, FULL);
        }
        let used = glyph(c).iter().fold(0, |all, row| all | row);
        if used == 0 {
            return (0, FULL / 2);
        }
        let first = used.trailing_zeros() as i32;
        let last = FULL - used.leading_zeros() as i32;
        (first, last - first + 1)
    }

    fn advance(&self, c: char) -> i32 {
        if c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{FEFF}') {
            return 0;
        }
        (self.columns(c).1 * self.scale + 1) / 2 + self.bold as i32
    }

    /// Cuánto tapa la letra un píxel, de 0 a 4.
    fn coverage(&self, rows: &[u8; 8], first: i32, x: i32, y: i32) -> u32 {
        let mut covered = 0;
        for half_y in 0..2 {
            let row = (y * 2 + half_y) / (self.scale * 2);
            let Some(row) = rows.get(row as usize) else {
                continue;
            };
            for half_x in 0..2 {
                let column = (x * 2 + half_x).div_euclid(self.scale) + first;
                covered += ((0..FULL).contains(&column) && row >> column & 1 != 0) as u32;
            }
        }
        covered
    }
}

fn characters(units: &[u16]) -> impl Iterator<Item = char> + '_ {
    char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
}

fn width_of(font: &Font, units: &[u16], extra: i32) -> i32 {
    characters(units).map(|c| font.advance(c) + extra).sum()
}

unsafe fn text<'a>(units: *const u16, count: i32) -> &'a [u16] {
    if units.is_null() || count <= 0 {
        return &[];
    }
    unsafe { core::slice::from_raw_parts(units, count as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontIndirectW(font: *const LogFont) -> u64 {
    let font = Font::new(unsafe { font.read_unaligned() });
    table().add(Object::Font(font))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontIndirectA(font: *const AnyLogFont<u8>) -> u64 {
    let font = unsafe { font.read_unaligned() };
    let length = font.face.iter().position(|&byte| byte == 0).unwrap_or(32);
    let units = unsafe { wide(font.face.as_ptr(), length) };
    let mut face = [0; 32];
    face.iter_mut()
        .take(31)
        .zip(units)
        .for_each(|(target, unit)| *target = unit);
    unsafe { CreateFontIndirectW(&font.with_face(face)) }
}

/// Las dos versiones de `CreateFont`, que solo cambian en el nombre.
macro_rules! create_font {
    ($name:ident, $unit:ty, $indirect:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            height: i32,
            width: i32,
            escapement: i32,
            orientation: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strike_out: u32,
            charset: u32,
            out_precision: u32,
            clip_precision: u32,
            quality: u32,
            pitch: u32,
            name: *const $unit,
        ) -> u64 {
            let mut face = [0; 32];
            for (index, target) in face.iter_mut().take(31).enumerate() {
                let unit = if name.is_null() {
                    0
                } else {
                    unsafe { *name.add(index) }
                };
                if unit == 0 {
                    break;
                }
                *target = unit;
            }
            let font = AnyLogFont {
                height,
                width,
                escapement,
                orientation,
                weight,
                italic: (italic != 0) as u8,
                underline: (underline != 0) as u8,
                strike_out: (strike_out != 0) as u8,
                charset: charset as u8,
                out_precision: out_precision as u8,
                clip_precision: clip_precision as u8,
                quality: quality as u8,
                pitch: pitch as u8,
                face,
            };
            unsafe { $indirect(&font) }
        }
    };
}

create_font!(CreateFontW, u16, CreateFontIndirectW);
create_font!(CreateFontA, u8, CreateFontIndirectA);

const OPAQUE: u32 = 2;
const CLIPPED: u32 = 4;
const GLYPH_INDEX: u32 = 0x10;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtTextOutW(
    context: u64,
    x: i32,
    y: i32,
    options: u32,
    area: *const Rect,
    units: *const u16,
    count: u32,
    spacing: *const i32,
) -> Bool {
    const UPDATE_POSITION: u32 = 1;
    const RIGHT: u32 = 2;
    const CENTER: u32 = 6;
    const BOTTOM: u32 = 8;
    const BASELINE: u32 = 24;
    let units = unsafe { text(units, count as i32) };
    if options & GLYPH_INDEX != 0 {
        return FALSE;
    }
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let (left, top) = target.origin();
    let state = target.state.clone();
    let mut visible = target.visible();
    let bitmap = target.bitmap;
    let area = unsafe { area.as_ref() }.map(|area| area.offset(left, top));
    if let Some(area) = &area
        && options & CLIPPED != 0
    {
        visible = visible.iter().map(|part| part.intersect(area)).collect();
        visible.retain(|part| !part.is_empty());
    }
    let Some(font) = table.font(state.font) else {
        return FALSE;
    };
    let (height, ascent) = (font.height(), font.ascent());
    // Cada letra con lo que avanza.
    let mut letters = Vec::with_capacity(units.len());
    let mut at = 0;
    for c in characters(units) {
        let advance = match spacing.is_null() {
            true => font.advance(c) + state.extra,
            false => unsafe { *spacing.add(at) },
        };
        letters.push((c, advance));
        at += c.len_utf16();
    }
    let width: i32 = letters.iter().map(|letter| letter.1).sum();
    let (mut x, mut y) = match state.align & UPDATE_POSITION {
        0 => (x, y),
        _ => (state.position.x, state.position.y),
    };
    let end = x + width;
    x += left;
    y += top;
    match state.align & CENTER {
        CENTER => x -= width / 2,
        RIGHT => x -= width,
        _ => {}
    }
    match state.align & BASELINE {
        BASELINE => y -= ascent,
        BOTTOM => y -= height,
        _ => {}
    }
    let written = Rect::sized(x, y, width + font.scale, height);
    let mut changed = written;
    let Some(surface) = table.bitmap(bitmap) else {
        return TRUE;
    };
    let fill = |area: &Rect, color: u32| {
        for part in &visible {
            let part = part.intersect(area);
            for y in part.top..part.bottom {
                (part.left..part.right).for_each(|x| surface.write(x, y, color));
            }
        }
    };
    if options & OPAQUE != 0
        && let Some(area) = &area
    {
        fill(area, state.back_color);
        changed = changed.union(area);
    } else if !state.transparent {
        fill(&Rect::sized(x, y, width, height), state.back_color);
    }
    let blend = |under: u32, covered: u32| {
        let part = |shift: u32| {
            let (over, under) = (state.text_color >> shift & 0xFF, under >> shift & 0xFF);
            ((over * covered + under * (4 - covered) + 2) / 4) << shift
        };
        part(16) | part(8) | part(0)
    };
    let mut pen = x;
    for (c, advance) in letters {
        let start = pen;
        pen += advance;
        if font.advance(c) == 0 || c == ' ' {
            continue;
        }
        let rows = glyph(c);
        let (first, _) = font.columns(c);
        let cell = Rect::sized(
            start,
            y,
            (FULL * font.scale + 1) / 2 + font.bold as i32,
            height,
        );
        for part in &visible {
            let part = part.intersect(&cell);
            for y in part.top..part.bottom {
                for x in part.left..part.right {
                    let (column, row) = (x - cell.left, y - cell.top);
                    let mut covered = font.coverage(&rows, first, column, row);
                    if font.bold && column > 0 {
                        covered = covered.max(font.coverage(&rows, first, column - 1, row));
                    }
                    if covered != 0 {
                        surface.write(x, y, blend(surface.read(x, y), covered));
                    }
                }
            }
        }
    }
    let thickness = (font.scale / 2).max(1);
    if font.log.underline != 0 {
        fill(
            &Rect::sized(x, y + ascent, width, thickness),
            state.text_color,
        );
    }
    if font.log.strike_out != 0 {
        fill(
            &Rect::sized(x, y + height / 2, width, thickness),
            state.text_color,
        );
    }
    if let Some(target) = table.context(context) {
        target.mark(&changed.intersect(&target.area));
        if state.align & UPDATE_POSITION != 0 {
            target.state.position.x = end;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtTextOutA(
    context: u64,
    x: i32,
    y: i32,
    options: u32,
    area: *const Rect,
    bytes: *const u8,
    count: u32,
    _: *const i32,
) -> Bool {
    let units = unsafe { wide(bytes, count as usize) };
    let (units, count) = (units.as_ptr(), units.len() as u32);
    unsafe {
        ExtTextOutW(
            context,
            x,
            y,
            options,
            area,
            units,
            count,
            core::ptr::null(),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TextOutW(
    context: u64,
    x: i32,
    y: i32,
    units: *const u16,
    count: i32,
) -> Bool {
    let (none, spacing) = (core::ptr::null(), core::ptr::null());
    unsafe { ExtTextOutW(context, x, y, 0, none, units, count.max(0) as u32, spacing) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TextOutA(
    context: u64,
    x: i32,
    y: i32,
    bytes: *const u8,
    count: i32,
) -> Bool {
    let units = unsafe { wide(bytes, count.max(0) as usize) };
    unsafe { TextOutW(context, x, y, units.as_ptr(), units.len() as i32) }
}

/// Hace algo con la fuente de un contexto y la separación extra entre letras.
fn with_font<T>(context: u64, action: impl FnOnce(&Font, i32) -> T) -> Option<T> {
    let mut table = table();
    let state = &table.context(context)?.state;
    let (font, extra) = (state.font, state.extra);
    table.font(font).map(|font| action(font, extra))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPoint32W(
    context: u64,
    units: *const u16,
    count: i32,
    size: *mut Point,
) -> Bool {
    let units = unsafe { text(units, count) };
    let measure = |font: &Font, extra| Point {
        x: width_of(font, units, extra),
        y: font.height(),
    };
    match with_font(context, measure) {
        Some(measured) => {
            unsafe { *size = measured };
            TRUE
        }
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPointW(
    context: u64,
    units: *const u16,
    count: i32,
    size: *mut Point,
) -> Bool {
    unsafe { GetTextExtentPoint32W(context, units, count, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPoint32A(
    context: u64,
    bytes: *const u8,
    count: i32,
    size: *mut Point,
) -> Bool {
    let units = unsafe { wide(bytes, count.max(0) as usize) };
    unsafe { GetTextExtentPoint32W(context, units.as_ptr(), units.len() as i32, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentExPointW(
    context: u64,
    units: *const u16,
    count: i32,
    maximum: i32,
    fitting: *mut i32,
    widths: *mut i32,
    size: *mut Point,
) -> Bool {
    let all = unsafe { text(units, count) };
    let done = with_font(context, |font, extra| {
        let (mut width, mut at, mut fit) = (0, 0, 0);
        for c in characters(all) {
            width += font.advance(c) + extra;
            for _ in 0..c.len_utf16() {
                if !widths.is_null() && (fitting.is_null() || width <= maximum) {
                    unsafe { *widths.add(at) = width };
                }
                at += 1;
            }
            if width <= maximum {
                fit = at as i32;
            }
        }
        if !fitting.is_null() {
            unsafe { *fitting = fit };
        }
    });
    match done {
        Some(()) => unsafe { GetTextExtentPoint32W(context, units, count, size) },
        None => fail(INVALID_HANDLE),
    }
}

/// `TEXTMETRICW` y, con otro tipo de carácter, `TEXTMETRICA`.
#[repr(C)]
pub struct Metrics<T> {
    height: i32,
    ascent: i32,
    descent: i32,
    internal_leading: i32,
    external_leading: i32,
    average_width: i32,
    maximum_width: i32,
    weight: i32,
    overhang: i32,
    aspect: [i32; 2],
    first: T,
    last: T,
    default: T,
    word_break: T,
    italic: u8,
    underlined: u8,
    struck_out: u8,
    pitch: u8,
    charset: u8,
}

fn metrics<T>(font: &Font, [first, last, default, word_break]: [T; 4]) -> Metrics<T> {
    // En Windows, ese bit a uno significa que no todas miden lo mismo.
    const VARIABLE: u8 = 1;
    Metrics {
        height: font.height(),
        ascent: font.ascent(),
        descent: font.height() - font.ascent(),
        internal_leading: 0,
        external_leading: 0,
        average_width: font.advance('x'),
        maximum_width: font.advance('0'),
        weight: if font.bold { 700 } else { 400 },
        overhang: 0,
        aspect: [96, 96],
        first,
        last,
        default,
        word_break,
        italic: font.log.italic,
        underlined: font.log.underline,
        struck_out: font.log.strike_out,
        pitch: if font.fixed { 0x30 } else { 0x20 | VARIABLE },
        charset: font.log.charset,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextMetricsW(context: u64, target: *mut Metrics<u16>) -> Bool {
    let limits = [' ' as u16, 0xFFFC, 0x1F, ' ' as u16];
    match with_font(context, |font, _| metrics(font, limits)) {
        Some(found) => {
            unsafe { target.write(found) };
            TRUE
        }
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextMetricsA(context: u64, target: *mut Metrics<u8>) -> Bool {
    match with_font(context, |font, _| metrics(font, [b' ', 255, 0x1F, b' '])) {
        Some(found) => {
            unsafe { target.write(found) };
            TRUE
        }
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextFaceW(context: u64, count: i32, name: *mut u16) -> i32 {
    let Some(face) = with_font(context, |font, _| font.log.face) else {
        return 0;
    };
    let length = face.iter().position(|&unit| unit == 0).unwrap_or(31) + 1;
    if name.is_null() {
        return length as i32;
    }
    let count = length.min(count.max(0) as usize);
    if count > 0 {
        unsafe {
            core::ptr::copy_nonoverlapping(face.as_ptr(), name, count);
            *name.add(count - 1) = 0;
        }
    }
    count as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharWidth32W(
    context: u64,
    first: u32,
    last: u32,
    widths: *mut i32,
) -> Bool {
    let done = with_font(context, |font, _| {
        for (index, code) in (first..=last).enumerate() {
            let c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
            unsafe { *widths.add(index) = font.advance(c) };
        }
    });
    done.is_some() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharWidthW(
    context: u64,
    first: u32,
    last: u32,
    widths: *mut i32,
) -> Bool {
    unsafe { GetCharWidth32W(context, first, last, widths) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCharABCWidthsW(
    context: u64,
    first: u32,
    last: u32,
    widths: *mut [i32; 3],
) -> Bool {
    let done = with_font(context, |font, _| {
        for (index, code) in (first..=last).enumerate() {
            let c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
            unsafe { *widths.add(index) = [0, font.advance(c), 0] };
        }
    });
    done.is_some() as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn AddFontResourceExW(_: u64, _: u32, _: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveFontResourceExW(_: u64, _: u32, _: u64) -> Bool {
    FALSE
}
