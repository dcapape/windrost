//! Text: measuring and drawing the letters of `face`.

use crate::context::State;
use crate::face::{Glyph, Sized};
use crate::matrix::Matrix;
use crate::objects::{Object, table};
use crate::path::{Path, capture};
use crate::region::Region;
use crate::{Bool, FALSE, INVALID_HANDLE, Point, TRUE, fail, wide};
use alloc::vec::Vec;
use comun::window::Rect;

/// `LOGFONTW` and, with another character type, `LOGFONTA`.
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
    pub fn script(&self) -> u8 {
        self.charset
    }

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

impl AnyLogFont<u8> {
    /// With its null, if it has one.
    pub fn name(&self) -> &[u8] {
        &self.face
    }
}

impl<T> Metrics<T> {
    pub fn average(&self) -> i32 {
        self.average_width
    }
}

impl LogFont {
    pub fn name(&self) -> &[u16] {
        let end = self.face.iter().position(|&unit| unit == 0);
        &self.face[..end.unwrap_or(self.face.len())]
    }

    /// One of those available, for enumerating it.
    pub fn listed(height: i32, name: &str, weight: i32, italic: bool, charset: u8) -> Self {
        Self {
            weight,
            italic: if italic { 255 } else { 0 },
            charset,
            ..Self::stock(height, name)
        }
    }

    pub fn measured<T>(self, metrics: &Metrics<T>) -> Self {
        Self {
            height: metrics.height,
            width: metrics.average_width,
            pitch: metrics.pitch & 0xF0 | if metrics.pitch & 1 != 0 { 2 } else { 1 },
            ..self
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

    /// The same one with the name in UTF-8.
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
    pub letters: Sized,
    /// The drawing is already italic.
    italic: bool,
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
        let full = crate::fonts::lower(log.name());
        if let Some((letters, italic)) =
            Sized::added(&full, log.weight >= 600, log.italic != 0, log.height)
                .or_else(|| Sized::named(&full, log.weight >= 600, log.italic != 0, log.height))
                .or_else(|| Sized::other(&full, log.weight >= 600, log.italic != 0, log.height))
        {
            return Self {
                log,
                letters,
                italic,
            };
        }
        let icons = ["segoe fluent icons", "segoe mdl2 assets"];
        let letters = match icons.iter().any(|icons| name == icons.as_bytes()) {
            true => Sized::icons(log.height),
            false => Sized::new(fixed, log.weight >= 600, log.height),
        };
        Self {
            log,
            letters,
            italic: false,
        }
    }

    pub fn advance(&self, glyph: Glyph) -> i32 {
        match glyph {
            Glyph::Letter(c) if is_invisible(c) => 0,
            _ => self.letters.advance(glyph),
        }
    }

    /// It has to be slanted, because the font has no italic.
    pub fn slants(&self) -> bool {
        self.log.italic != 0 && !self.italic
    }
}

fn is_invisible(c: char) -> bool {
    c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{FEFF}')
}

pub fn characters(units: &[u16]) -> impl Iterator<Item = char> + '_ {
    char::decode_utf16(units.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
}

fn width_of(font: &Font, units: &[u16], state: &State) -> i32 {
    let mut spare = Spare::new(state);
    characters(units)
        .map(Glyph::Letter)
        .map(|glyph| font.advance(glyph) + state.extra + spare.next(glyph))
        .sum()
}

pub unsafe fn text<'a>(units: *const u16, count: i32) -> &'a [u16] {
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

/// The two versions of `CreateFont`, which only differ in the name.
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

const PAIRS: u32 = 0x2000;

/// What a text takes up and where each letter goes, unrotated: zero is the point given by the
/// program.
struct Layout {
    /// Each letter, where it is put and how far it goes up.
    letters: Vec<(Glyph, i32, i32)>,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    base: i32,
}

/// Places the letters. `spacing` is how much each one advances, if the program says so.
unsafe fn arrange(
    font: &Font,
    state: &State,
    units: &[u16],
    options: u32,
    spacing: *const i32,
) -> Layout {
    const RIGHT: u32 = 2;
    const CENTER: u32 = 6;
    const BOTTOM: u32 = 8;
    const BASELINE: u32 = 24;
    let (height, ascent) = (font.letters.height(), font.letters.ascent());
    let mut spare = Spare::new(state);
    let (mut at, mut x, mut y) = (0, 0, 0);
    let mut place = |glyph: Glyph, length: usize| {
        let here = (glyph, x, y);
        // SAFETY: there is one for each character, or two with `ETO_PDY`.
        unsafe {
            match (spacing.is_null(), options & PAIRS != 0) {
                (true, _) => x += font.advance(glyph) + state.extra + spare.next(glyph),
                (false, false) => {
                    let all = (at..at + length).map(|at| spacing.add(at).read_unaligned());
                    x += all.sum::<i32>();
                }
                (false, true) => {
                    x += spacing.add(at * 2).read_unaligned();
                    y -= spacing.add(at * 2 + 1).read_unaligned();
                }
            }
        }
        at += length;
        here
    };
    let letters: Vec<_> = match options & GLYPH_INDEX {
        0 => characters(units)
            .map(|c| place(Glyph::Letter(c), c.len_utf16()))
            .collect(),
        _ => units
            .iter()
            .map(|&index| place(Glyph::Index(index), 1))
            .collect(),
    };
    let width = x;
    let top = match state.align & BASELINE {
        BASELINE => -ascent,
        BOTTOM => -height,
        _ => 0,
    };
    Layout {
        letters,
        left: match state.align & CENTER {
            CENTER => -(width / 2),
            RIGHT => -width,
            _ => 0,
        },
        top,
        width,
        height,
        base: top + ascent,
    }
}

/// Distributes among the spaces what `SetTextJustification` asked for.
struct Spare {
    left: i32,
    breaks: i32,
}

impl Spare {
    fn new(state: &State) -> Self {
        let (left, breaks) = state.justified;
        Self { left, breaks }
    }

    fn next(&mut self, glyph: Glyph) -> i32 {
        if self.breaks <= 0 || glyph != Glyph::Letter(' ') {
            return 0;
        }
        let part = self.left / self.breaks;
        self.left -= part;
        self.breaks -= 1;
        part
    }
}

/// The lines of an underlined or struck out text: where they start and their thickness.
fn strokes(font: &Font) -> impl Iterator<Item = (i32, i32)> {
    let size = font.letters.size;
    let thickness = (size / 14).max(1);
    let under = (font.log.underline != 0).then_some((size / 12, thickness));
    let across = (font.log.strike_out != 0).then_some((-(size * 3 / 10), thickness));
    under.into_iter().chain(across)
}

/// The outline of a text, unrotated.
fn outline(font: &Font, layout: &Layout) -> Path {
    let mut whole = Path::default();
    for &(glyph, x, y) in &layout.letters {
        if matches!(glyph, Glyph::Letter(c) if is_invisible(c) || c == ' ') {
            continue;
        }
        let place = Matrix::shift((layout.left + x) as f64, (layout.base + y) as f64);
        let one = font.letters.outline(glyph, font.slants());
        whole.add(one.moved(&place));
    }
    for (down, thickness) in strokes(font) {
        let area = Rect::sized(layout.left, layout.base + down, layout.width, thickness);
        whole.add(Path::rectangle(&area));
    }
    whole
}

/// Blends the color of the letters with what is underneath.
fn blend(over: u32, under: u32, covered: u32) -> u32 {
    let part = |shift: u32| {
        let (over, under) = (over >> shift & 0xFF, under >> shift & 0xFF);
        ((over * covered + under * (255 - covered) + 127) / 255) << shift
    };
    part(16) | part(8) | part(0)
}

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
    let units = unsafe { text(units, count as i32) };
    let area = unsafe { area.as_ref() };
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let state = target.state.clone();
    let (matrix, inner, plain) = (target.matrix(), state.mapping.matrix(), target.plain());
    let mut visible = target.visible();
    let (bitmap, whole) = (target.bitmap, target.area);
    let in_path = target.in_path;
    let has_recorder = target.recorder.is_some();
    let area = area.map(|area| (area, target.place_region(area)));
    if let Some((_, region)) = &area
        && options & CLIPPED != 0
    {
        visible = Region(visible).intersect(region).0;
    }
    let Some(font) = table.font(state.font) else {
        return FALSE;
    };
    let layout = unsafe { arrange(font, &state, units, options, spacing) };
    let from = match state.align & UPDATE_POSITION {
        0 => Point { x, y },
        _ => state.position,
    };
    // First it rotates the text and then places it where the program asks.
    let turned = font.log.escapement % 3600 != 0;
    let turn = match turned {
        true => Matrix::turn(font.log.escapement as f64 / 10.0),
        false => Matrix::SAME,
    };
    let place = turn.then(&Matrix::shift(from.x as f64, from.y as f64));
    let end = place.point(Point {
        x: layout.width,
        y: 0,
    });
    if has_recorder {
        // The distances, so that it looks the same when repeated even if the font changes.
        let mut advances = Vec::with_capacity(units.len());
        for (index, &(glyph, x, _)) in layout.letters.iter().enumerate() {
            let next = layout
                .letters
                .get(index + 1)
                .map_or(layout.width, |next| next.1);
            advances.push(next - x);
            if matches!(glyph, Glyph::Letter(c) if c.len_utf16() == 2) {
                advances.push(0);
            }
        }
        let edge = area.as_ref().map(|(area, _)| **area);
        drop(table);
        let options = options & !PAIRS;
        crate::record::text(context, from, options, edge.as_ref(), units, &advances);
        if let Some(target) = crate::objects::table().context(context)
            && state.align & UPDATE_POSITION != 0
        {
            target.state.position = end;
        }
        return TRUE;
    }
    if in_path {
        let path = outline(font, &layout).moved(&place.then(&inner));
        capture(&mut table, context, |_| path);
        if let Some(target) = table.context(context)
            && state.align & UPDATE_POSITION != 0
        {
            target.state.position = end;
        }
        return TRUE;
    }
    let Some(surface) = table.bitmap(bitmap) else {
        return TRUE;
    };
    let mut changed = Rect::default();
    let fill = |region: &Region, color: u32| {
        for part in &region.intersect(&Region(visible.clone())).0 {
            for y in part.top..part.bottom {
                (part.left..part.right).for_each(|x| surface.write(x, y, color));
            }
        }
    };
    let cell = Rect::sized(layout.left, layout.top, layout.width, layout.height);
    if options & OPAQUE != 0
        && let Some((_, region)) = &area
    {
        fill(region, state.back_color);
        changed = region.bounds();
    } else if !state.transparent {
        let region = match plain {
            Some((left, top)) if !turned => {
                Region::rectangle(cell.offset(from.x + left, from.y + top))
            }
            _ => Path::rectangle(&cell)
                .moved(&place.then(&matrix))
                .region(true, &whole),
        };
        fill(&region, state.back_color);
        changed = region.bounds();
    }
    match plain {
        Some((left, top)) if !turned && font.letters.size <= 1000 => {
            let (x, y) = (from.x + left + layout.left, from.y + top + layout.base);
            changed = changed.union(&cell.offset(from.x + left, from.y + top));
            for &(glyph, across, down) in &layout.letters {
                if matches!(glyph, Glyph::Letter(c) if is_invisible(c) || c == ' ') {
                    continue;
                }
                let shape = match font.slants() {
                    false => font.letters.shape(glyph),
                    true => font.letters.shape(glyph).slanted(),
                };
                let cell = Rect::sized(
                    x + across + shape.left,
                    y + down + shape.top,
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
                                let under = surface.read(x, y);
                                surface.write(x, y, blend(state.text_color, under, covered));
                            }
                        }
                    }
                }
            }
            for (down, thickness) in strokes(font) {
                let area = Rect::sized(x, y + down, layout.width, thickness);
                fill(&Region::rectangle(area), state.text_color);
            }
        }
        _ => {
            // Rotated or at another scale: by the outline.
            let lines = outline(font, &layout).moved(&place.then(&matrix)).flat();
            let inside = crate::raster::bounds(&lines).intersect(&Region(visible.clone()).bounds());
            let covered = crate::raster::cover(&lines, &inside);
            changed = changed.union(&inside);
            for part in &visible {
                let part = part.intersect(&inside);
                for y in part.top..part.bottom {
                    for x in part.left..part.right {
                        let index = (y - inside.top) * inside.width() + x - inside.left;
                        let covered = (covered[index as usize] * 255.0 + 0.5) as u32;
                        if covered != 0 {
                            let under = surface.read(x, y);
                            surface.write(x, y, blend(state.text_color, under, covered));
                        }
                    }
                }
            }
        }
    }
    if let Some(target) = table.context(context) {
        target.mark(&changed.intersect(&target.area));
        if state.align & UPDATE_POSITION != 0 {
            target.state.position = end;
        }
    }
    TRUE
}

/// The distances of a text in bytes, for the same one in UTF-16.
unsafe fn wide_spacing(
    bytes: *const u8,
    count: usize,
    options: u32,
    spacing: *const i32,
) -> Vec<i32> {
    if spacing.is_null() {
        return Vec::new();
    }
    let per = if options & PAIRS != 0 { 2 } else { 1 };
    let bytes = unsafe { core::slice::from_raw_parts(bytes, count) };
    let (mut at, mut all) = (0, Vec::with_capacity(count * per));
    let mut add = |length: usize, units: usize| {
        // The advance of a character is the sum of those of its bytes, in its first unit.
        for part in 0..per {
            let parts = (at..at + length).map(|at| unsafe { *spacing.add(at * per + part) });
            all.push(parts.sum());
        }
        all.resize(all.len() + (units - 1) * per, 0);
        at += length;
    };
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            add(c.len_utf8(), c.len_utf16());
        }
        if !chunk.invalid().is_empty() {
            add(chunk.invalid().len(), 1);
        }
    }
    all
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
    spacing: *const i32,
) -> Bool {
    if options & GLYPH_INDEX != 0 {
        // It is not text, but the 16-bit glyph numbers.
        let units = bytes.cast();
        return unsafe { ExtTextOutW(context, x, y, options, area, units, count, spacing) };
    }
    let count = if bytes.is_null() { 0 } else { count as usize };
    let bytes = if count == 0 { [].as_ptr() } else { bytes };
    let units = unsafe { wide(bytes, count) };
    let spacing = unsafe { wide_spacing(bytes, count, options, spacing) };
    let spacing = match spacing.is_empty() {
        true => core::ptr::null(),
        false => spacing.as_ptr(),
    };
    let (units, count) = (units.as_ptr(), units.len() as u32);
    unsafe { ExtTextOutW(context, x, y, options, area, units, count, spacing) }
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

/// Does something with the font of a context and the rest of what changes how the text is placed.
pub fn with_font<T>(context: u64, action: impl FnOnce(&Font, &State) -> T) -> Option<T> {
    let mut table = table();
    let state = table.context(context)?.state.clone();
    table.font(state.font).map(|font| action(font, &state))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTextExtentPoint32W(
    context: u64,
    units: *const u16,
    count: i32,
    size: *mut Point,
) -> Bool {
    let units = unsafe { text(units, count) };
    let measure = |font: &Font, state: &State| Point {
        x: width_of(font, units, state),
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
    // With a negative maximum they all fit.
    let maximum = if maximum < 0 { i32::MAX } else { maximum };
    let done = with_font(context, |font, state| {
        let (mut width, mut at, mut fit) = (0, 0, 0);
        let mut spare = Spare::new(state);
        for c in characters(all) {
            let glyph = Glyph::Letter(c);
            width += font.advance(glyph) + state.extra + spare.next(glyph);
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

/// `TEXTMETRICW` and, with another character type, `TEXTMETRICA`.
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

pub fn metrics<T>(font: &Font, [first, last, default, word_break]: [T; 4]) -> Metrics<T> {
    // In Windows, that bit set to one means that they do not all measure the same.
    const VARIABLE: u8 = 1;
    let letters = &font.letters;
    let (height, ascent) = (letters.height(), letters.ascent());
    let scaled = |units: i32| letters.scaled(units);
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
            unsafe { *widths.add(index) = font.advance(Glyph::Letter(c)) };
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

/// The positions and how many fit are in bytes, like the text.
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
    // The width up to the end of each byte.
    let ends = with_font(context, |font, state| {
        let (mut width, mut ends) = (0, Vec::with_capacity(bytes.len()));
        let mut spare = Spare::new(state);
        let mut wide = |c: char| {
            let glyph = Glyph::Letter(c);
            font.advance(glyph) + state.extra + spare.next(glyph)
        };
        for chunk in bytes.utf8_chunks() {
            for c in chunk.valid().chars() {
                width += wide(c);
                ends.resize(ends.len() + c.len_utf8(), width);
            }
            if !chunk.invalid().is_empty() {
                width += wide(char::REPLACEMENT_CHARACTER);
                ends.resize(ends.len() + chunk.invalid().len(), width);
            }
        }
        ends
    });
    let Some(ends) = ends else {
        return fail(INVALID_HANDLE);
    };
    let mut fit = ends.len();
    // With a negative maximum they all fit.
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
