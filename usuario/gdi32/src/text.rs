//! Texto: medidas y dibujo de las letras de `face`.

use crate::face::{Sized, UNITS};
use crate::objects::{Object, table};
use crate::{Bool, FALSE, INVALID_HANDLE, Point, TRUE, fail, wide};
use alloc::vec::Vec;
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
    letters: Sized,
}

impl Font {
    pub fn new(log: LogFont) -> Self {
        const FIXED_PITCH: u8 = 1;
        const FAMILY: u8 = 0xF0;
        const MODERN: u8 = 0x30;
        let units = log.face.iter().take_while(|&&unit| unit != 0);
        let name: Vec<u8> = units.map(|&u| (u as u8).to_ascii_lowercase()).collect();
        let monospaced = ["consol", "courier", "cousine", "mono", "terminal", "fixed"];
        let named = |part: &&str| name.windows(part.len()).any(|w| w == part.as_bytes());
        let fixed = log.pitch & 3 == FIXED_PITCH
            || log.pitch & FAMILY == MODERN
            || monospaced.iter().any(named);
        Self {
            log,
            letters: Sized::new(fixed, log.weight >= 600, log.height),
        }
    }

    fn advance(&self, c: char) -> i32 {
        match is_invisible(c) {
            true => 0,
            false => self.letters.advance(c),
        }
    }
}

fn is_invisible(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{FEFF}')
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
    let (height, ascent) = (font.letters.height(), font.letters.ascent());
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
    let mut changed = Rect::sized(x, y, width, height);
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
            ((over * covered + under * (255 - covered) + 127) / 255) << shift
        };
        part(16) | part(8) | part(0)
    };
    let mut pen = x;
    for (c, advance) in letters {
        let start = pen;
        pen += advance;
        if is_invisible(c) || c == ' ' {
            continue;
        }
        let shape = font.letters.shape(c);
        let cell = Rect::sized(
            start + shape.left,
            y + ascent + shape.top,
            shape.width,
            shape.height,
        );
        changed = changed.union(&cell);
        for part in &visible {
            let part = part.intersect(&cell);
            for y in part.top..part.bottom {
                for x in part.left..part.right {
                    let index = (y - cell.top) * cell.width() + x - cell.left;
                    let covered = shape.pixels[index as usize] as u32;
                    if covered != 0 {
                        surface.write(x, y, blend(surface.read(x, y), covered));
                    }
                }
            }
        }
    }
    let size = font.letters.size;
    let thickness = (size / 14).max(1);
    if font.log.underline != 0 {
        fill(
            &Rect::sized(x, y + ascent + size / 12, width, thickness),
            state.text_color,
        );
    }
    if font.log.strike_out != 0 {
        fill(
            &Rect::sized(x, y + ascent - size * 3 / 10, width, thickness),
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
        y: font.letters.height(),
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
    // Con un máximo negativo caben todos.
    let maximum = if maximum < 0 { i32::MAX } else { maximum };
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
    let letters = font.letters;
    let (height, ascent) = (letters.height(), letters.ascent());
    let scaled = |units: i32| (units * letters.size + UNITS / 2) / UNITS;
    Metrics {
        height,
        ascent,
        descent: height - ascent,
        internal_leading: (height - letters.size).max(0),
        external_leading: 0,
        average_width: scaled(letters.face().average),
        maximum_width: scaled(letters.face().widest),
        weight: if letters.is_bold() { 700 } else { 400 },
        overhang: 0,
        aspect: [96, 96],
        first,
        last,
        default,
        word_break,
        italic: font.log.italic,
        underlined: font.log.underline,
        struck_out: font.log.strike_out,
        pitch: if letters.is_fixed() {
            0x30
        } else {
            0x20 | VARIABLE
        },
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

/// Las posiciones y los que caben van en bytes, como el texto.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentExPointA(
    context: u64,
    bytes: *const u8,
    count: i32,
    maximum: i32,
    fitting: *mut i32,
    widths: *mut i32,
    size: *mut Point,
) -> Bool {
    let bytes = match bytes.is_null() || count <= 0 {
        true => &[][..],
        false => unsafe { core::slice::from_raw_parts(bytes, count as usize) },
    };
    let units = unsafe { wide(bytes.as_ptr(), bytes.len()) };
    // El ancho hasta el final de cada byte.
    let ends = with_font(context, |font, extra| {
        let (mut width, mut ends) = (0, Vec::with_capacity(bytes.len()));
        for chunk in bytes.utf8_chunks() {
            for c in chunk.valid().chars() {
                width += font.advance(c) + extra;
                ends.resize(ends.len() + c.len_utf8(), width);
            }
            if !chunk.invalid().is_empty() {
                width += font.advance(char::REPLACEMENT_CHARACTER) + extra;
                ends.resize(ends.len() + chunk.invalid().len(), width);
            }
        }
        ends
    });
    let Some(ends) = ends else {
        return fail(INVALID_HANDLE);
    };
    let mut fit = ends.len();
    // Con un máximo negativo caben todos.
    if maximum >= 0 {
        fit = ends.iter().take_while(|&&end| end <= maximum).count();
    }
    unsafe {
        if !fitting.is_null() {
            *fitting = fit as i32;
        } else {
            fit = ends.len();
        }
        if !widths.is_null() {
            widths.copy_from_nonoverlapping(ends.as_ptr(), fit);
        }
        GetTextExtentPoint32W(context, units.as_ptr(), units.len() as i32, size)
    }
}

/// `ENUMLOGFONTEXW`.
#[repr(C)]
pub struct Listed {
    font: LogFont,
    full_name: [u16; 64],
    style: [u16; 32],
    script: [u16; 32],
}

/// `NEWTEXTMETRICEXW`.
#[repr(C)]
pub struct ListedMetrics {
    metrics: Metrics<u16>,
    flags: u32,
    units: u32,
    cell_height: u32,
    average_width: u32,
    signature: [u32; 6],
}

const _: () = assert!(size_of::<Listed>() == 348 && size_of::<ListedMetrics>() == 100);

type Lister = unsafe extern "system" fn(*const Listed, *const ListedMetrics, u32, i64) -> i32;

/// Las familias que hay: las dos de verdad y las de Windows cuyas medidas tienen. Con
/// cualquier otro nombre se dibuja también con una de ellas, pero no se dice que esté.
const FAMILIES: [&str; 4] = ["Courier New", "Cousine", "Segoe UI", "Selawik"];

fn named<const N: usize>(text: &str) -> [u16; N] {
    let mut name = [0; N];
    name.iter_mut()
        .zip(text.encode_utf16())
        .for_each(|(target, unit)| *target = unit);
    name
}

/// Cuenta a `lister` las letras de una familia, o una de cada familia si no se pide
/// ninguna. Devuelve lo último que haya dicho, que si es cero la detiene.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumFontFamiliesExW(
    context: u64,
    wanted: *const LogFont,
    lister: Lister,
    parameter: i64,
    _flags: u32,
) -> i32 {
    const DEFAULT_CHARSET: u8 = 1;
    const TRUE_TYPE: u32 = 4;
    const REGULAR: u32 = 0x40;
    const BOLD: u32 = 0x20;
    /// El tamaño con el que se miden.
    const SIZE: i32 = -32;
    if table().context(context).is_none() {
        return fail(INVALID_HANDLE);
    }
    let wanted = unsafe { wanted.read_unaligned() };
    let name = wanted.face.iter().take_while(|&&unit| unit != 0);
    let name = char::decode_utf16(name.copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
    let name: alloc::string::String = name.collect();
    let mut result = 1;
    if !matches!(wanted.charset, 0 | DEFAULT_CHARSET) {
        return result;
    }
    for family in FAMILIES {
        if !name.is_empty() && !name.eq_ignore_ascii_case(family) {
            continue;
        }
        let styles = [(400, "Regular", REGULAR), (700, "Bold", BOLD)];
        let count = if name.is_empty() { 1 } else { styles.len() };
        for &(weight, style, flags) in &styles[..count] {
            let mut log = LogFont::stock(SIZE, family);
            log.weight = weight;
            let font = Font::new(log);
            let metrics = metrics(&font, [' ' as u16, 0xFFFC, 0x1F, ' ' as u16]);
            log.height = metrics.height;
            log.width = metrics.average_width;
            log.pitch = if font.letters.is_fixed() { 0x31 } else { 0x22 };
            (log.out_precision, log.clip_precision, log.quality) = (3, 2, 1);
            let full_name = match weight {
                700 => alloc::format!("{family} {style}"),
                _ => family.into(),
            };
            let listed = Listed {
                font: log,
                full_name: named(&full_name),
                style: named(style),
                script: named("Western"),
            };
            let face = font.letters.face();
            let metrics = ListedMetrics {
                metrics,
                flags,
                units: UNITS as u32,
                cell_height: (face.ascent + face.descent) as u32,
                average_width: face.average as u32,
                signature: [0, 0, 0, 0, 1, 0],
            };
            // SAFETY: la función es del programa. No se tiene ningún cerrojo.
            result = unsafe { lister(&listed, &metrics, TRUE_TYPE, parameter) };
            if result == 0 {
                return 0;
            }
        }
    }
    result
}
