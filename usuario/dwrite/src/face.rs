//! A font with its style (`IDWriteFontFace4`), the reference for creating it and the file it comes
//! from.

use crate::bold;
use crate::files;
use crate::fonts::Font;
use crate::object::{self, Object, Table, query};
use crate::raster::{self, SLANT};
use crate::{
    E_INVALIDARG, NO_ROOM, S_OK, colors, features, names, nothing, outline, remote, strings,
};
use alloc::vec::Vec;
use core::slice;
use ttf_parser::{Tag, name_id};

const FACES: [u128; 5] = [
    0x5F49804D_7024_4D43_BFA9_D25984F53849,
    0xA71EFDB4_9FDB_4838_AD90_CFC3BE8C3DAF,
    0xD8B768FF_64BC_4E66_982B_EC8E87F693F7,
    0xD37D7598_09BE_4222_A236_2081341CC1F2,
    0x27F2A904_4EB8_441D_9678_0563F53E3E2F,
];
const REFERENCE: u128 = 0x5E7FA7CA_DDE3_424C_89F0_9FCD6FED58CD;

const TRUE: i32 = 1;
/// `DWRITE_FONT_SIMULATIONS`.
const FATTENED: u32 = 1;
const SLANTED: u32 = 2;

/// `DWRITE_FONT_METRICS`.
#[repr(C)]
pub struct Metrics {
    units: u16,
    ascent: u16,
    descent: u16,
    line_gap: i16,
    capital: u16,
    small: u16,
    underline: i16,
    underline_width: u16,
    strike: i16,
    strike_width: u16,
}

/// `DWRITE_FONT_METRICS1`.
#[repr(C)]
pub struct MoreMetrics {
    base: Metrics,
    /// What the largest of the glyphs takes up: left, top, right and bottom.
    glyphs: [i16; 4],
    /// Position and size of the subscripts and superscripts.
    subscript: [i16; 4],
    superscript: [i16; 4],
    is_typographic: i32,
}

/// `DWRITE_GLYPH_METRICS`.
#[repr(C)]
pub struct GlyphMetrics {
    pub left: i32,
    pub width: u32,
    pub right: i32,
    pub top: i32,
    pub height: u32,
    pub bottom: i32,
    pub base: i32,
}

type Face = Object<&'static Font>;

static FACE_TABLE: Table<53> = Table([
    query_face as *const (),
    Face::add_reference as *const (),
    Face::release as *const (),
    kind as *const (),
    files as *const (),
    index as *const (),
    simulations as *const (),
    is_symbol as *const (),
    face_metrics as *const (),
    glyph_count as *const (),
    glyph_metrics as *const (),
    glyph_indices as *const (),
    table as *const (),
    nothing as *const (), // ReleaseFontTable: it is the one from the file itself
    outline::run_outline as *const (),
    rendering_mode as *const (),
    gdi_metrics as *const (),
    gdi_glyph_metrics as *const (),
    // IDWriteFontFace1
    more_metrics as *const (),
    more_gdi_metrics as *const (),
    caret as *const (),
    ranges as *const (),
    is_monospaced as *const (),
    advances as *const (),
    gdi_advances as *const (),
    kerning as *const (),
    has_kerning as *const (),
    rendering_mode_1 as *const (),
    upright_variants as *const (),
    has_upright_variants as *const (),
    // IDWriteFontFace2
    colors::is_colored as *const (),
    colors::palette_count as *const (),
    colors::entry_count as *const (),
    colors::entries as *const (),
    rendering_mode_2 as *const (),
    // IDWriteFontFace3
    own_reference as *const (),
    panose as *const (),
    weight as *const (),
    stretch as *const (),
    style as *const (),
    family_names as *const (),
    face_names as *const (),
    told as *const (),
    has_character as *const (),
    rendering_mode_2 as *const (),
    is_local as *const (),
    is_local as *const (),
    are_local as *const (),
    are_local as *const (),
    // IDWriteFontFace4
    colors::glyph_formats as *const (),
    face_formats as *const (),
    colors::glyph_picture as *const (),
    nothing as *const (), // ReleaseGlyphImageData: it is the one from the file itself
]);

/// The object of a font, with a reference for whoever asks for it.
pub fn face(font: &'static Font) -> u64 {
    let font = font.plain();
    let mut object = font.object.lock();
    if *object == 0 {
        *object = Face::create(&FACE_TABLE, font);
    }
    // SAFETY: the first reference is never released.
    unsafe { object::add_reference(*object) };
    *object
}

/// The font of an `IDWriteFontFace` given by the program. It can only be one of the ones from here.
pub unsafe fn font_of(face: u64) -> &'static Font {
    unsafe { Face::at(face).data }
}

unsafe extern "system" fn query_face(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &FACES) }
}

unsafe extern "system" fn kind(this: u64) -> u32 {
    files::kinds(unsafe { font_of(this) }.file.data).1
}

unsafe extern "system" fn files(this: u64, count: *mut u32, target: *mut u64) -> i32 {
    unsafe {
        if !target.is_null() {
            if *count == 0 {
                return NO_ROOM;
            }
            *target = files::file(font_of(this).file);
        }
        *count = 1;
    }
    S_OK
}

unsafe extern "system" fn index(this: u64) -> u32 {
    unsafe { font_of(this) }.index
}

pub fn simulated(font: &Font) -> u32 {
    let fat = if font.is_bold_simulated { FATTENED } else { 0 };
    fat | if font.is_simulated { SLANTED } else { 0 }
}

/// What has to be simulated: bold and slanted. `None` with a number that is not valid.
pub fn wanted(simulations: u32) -> Option<[bool; 2]> {
    let known = simulations & !(FATTENED | SLANTED) == 0;
    known.then_some([FATTENED, SLANTED].map(|one| simulations & one != 0))
}

unsafe extern "system" fn simulations(this: u64) -> u32 {
    simulated(unsafe { font_of(this) })
}

pub fn metrics(font: &Font) -> Metrics {
    let face = &font.face;
    let (ascent, descent, line_gap) = font.line();
    let lines = |metrics: Option<ttf_parser::LineMetrics>| {
        metrics.map_or((0, 0), |line| (line.position, line.thickness as u16))
    };
    let (underline, underline_width) = lines(face.underline_metrics());
    let (strike, strike_width) = lines(face.strikeout_metrics());
    Metrics {
        units: face.units_per_em(),
        ascent,
        descent,
        line_gap,
        capital: face.capital_height().unwrap_or(0) as u16,
        small: face.x_height().unwrap_or(0) as u16,
        underline,
        underline_width,
        strike,
        strike_width,
    }
}

unsafe extern "system" fn is_symbol(this: u64) -> i32 {
    unsafe { font_of(this) }.is_symbol() as i32
}

unsafe extern "system" fn face_metrics(this: u64, target: *mut Metrics) {
    unsafe { target.write(metrics(font_of(this))) }
}

unsafe extern "system" fn more_metrics(this: u64, target: *mut MoreMetrics) {
    unsafe { more_metrics_of(font_of(this), target) }
}

pub unsafe fn more_metrics_of(font: &Font, target: *mut MoreMetrics) {
    unsafe {
        let face = &font.face;
        let area = face.global_bounding_box();
        let small = |metrics: Option<ttf_parser::ScriptMetrics>| {
            metrics.map_or([0; 4], |m| [m.x_offset, m.y_offset, m.x_size, m.y_size])
        };
        let is_typographic = face
            .tables()
            .os2
            .is_some_and(|os2| os2.use_typographic_metrics());
        target.write(MoreMetrics {
            base: metrics(font),
            glyphs: [area.x_min, area.y_max, area.x_max, area.y_min],
            subscript: {
                // In the file it goes downwards, and here everything goes upwards.
                let [x, y, width, height] = small(face.subscript_metrics());
                [x, -y, width, height]
            },
            superscript: small(face.superscript_metrics()),
            is_typographic: is_typographic as i32,
        });
    }
}

unsafe extern "system" fn glyph_count(this: u64) -> u16 {
    unsafe { font_of(this) }.face.number_of_glyphs()
}

/// The metrics of a glyph as it comes in the file, with whatever has to be simulated.
pub fn design(font: &Font, glyph: u16) -> GlyphMetrics {
    // A simulated bold grows upwards and to the right.
    let growth = bold::growth(font) as i32;
    let width = font.advance(glyph) as i32;
    let [height, base] = font.heights(glyph);
    let area = font.bounds(glyph);
    let [mut left, mut right, mut top, bottom] = area.map_or([0; 4], |a| {
        [a.x_min, a.x_max, a.y_max, a.y_min].map(i32::from)
    });
    if area.is_some() {
        (right, top) = (right + growth, top + growth);
    }
    if font.is_simulated {
        left = raster::floor(left as f32 + bottom as f32 * SLANT);
        right = raster::floor(right as f32 + top as f32 * SLANT);
    }
    GlyphMetrics {
        left,
        width: width as u32,
        right: width - right,
        top: base - top,
        height: height as u32,
        bottom: bottom + height - base,
        base,
    }
}

unsafe extern "system" fn glyph_metrics(
    this: u64,
    glyphs: *const u16,
    count: u32,
    target: *mut GlyphMetrics,
    _is_sideways: i32,
) -> i32 {
    unsafe {
        let font = font_of(this);
        for at in 0..count as usize {
            let glyph = *glyphs.add(at);
            if glyph >= font.face.number_of_glyphs() {
                return E_INVALIDARG;
            }
            target.add(at).write(design(font, glyph));
        }
    }
    S_OK
}

pub unsafe extern "system" fn advances(
    this: u64,
    count: u32,
    glyphs: *const u16,
    target: *mut i32,
    is_sideways: i32,
) -> i32 {
    unsafe {
        let font = font_of(this);
        for at in 0..count as usize {
            let glyph = *glyphs.add(at);
            *target.add(at) = match is_sideways {
                0 => font.advance(glyph) as i32,
                _ => font.heights(glyph)[0],
            };
        }
    }
    S_OK
}

// --- The way GDI measures them: in whole pixels ---

/// How many pixels one unit of the file is.
fn gdi_scale(font: &Font, size: f32, density: f32, matrix: *const [f32; 6]) -> f32 {
    // SAFETY: if it is not null, the program answers for it.
    let stretch = unsafe { matrix.as_ref() }.map_or(1.0, |matrix| matrix[3]);
    size * density * stretch / font.units()
}

/// A measurement, as if it had been drawn with whole pixels.
fn snapped(value: i32, scale: f32) -> i32 {
    if value < 0 {
        return -snapped(-value, scale);
    }
    let pixels = raster::floor(value as f32 * scale + 0.5);
    raster::floor(pixels as f32 / scale + 0.5)
}

fn gdi_metrics_of(font: &Font, scale: f32) -> Metrics {
    let own = metrics(font);
    let snap = |value: i32| snapped(value, scale);
    Metrics {
        units: own.units,
        ascent: snap(own.ascent as i32) as u16,
        descent: snap(own.descent as i32) as u16,
        line_gap: snap(own.line_gap as i32) as i16,
        capital: snap(own.capital as i32) as u16,
        small: snap(own.small as i32) as u16,
        underline: snap(own.underline as i32) as i16,
        underline_width: snap(own.underline_width as i32) as u16,
        strike: snap(own.strike as i32) as i16,
        strike_width: snap(own.strike_width as i32) as u16,
    }
}

unsafe extern "system" fn gdi_metrics(
    this: u64,
    size: f32,
    density: f32,
    matrix: *const [f32; 6],
    target: *mut Metrics,
) -> i32 {
    unsafe {
        let font = font_of(this);
        let scale = gdi_scale(font, size, density, matrix);
        if scale <= 0.0 {
            return E_INVALIDARG;
        }
        target.write(gdi_metrics_of(font, scale));
    }
    S_OK
}

unsafe extern "system" fn more_gdi_metrics(
    this: u64,
    size: f32,
    density: f32,
    matrix: *const [f32; 6],
    target: *mut MoreMetrics,
) -> i32 {
    unsafe {
        let font = font_of(this);
        let scale = gdi_scale(font, size, density, matrix);
        if scale <= 0.0 {
            return E_INVALIDARG;
        }
        more_metrics(this, target);
        (*target).base = gdi_metrics_of(font, scale);
        let snap = |value: &mut i16| *value = snapped(*value as i32, scale) as i16;
        (*target).glyphs.iter_mut().for_each(snap);
        (*target).subscript.iter_mut().for_each(snap);
        (*target).superscript.iter_mut().for_each(snap);
    }
    S_OK
}

/// What the drawing takes up, already slanted if that has to be simulated: left, bottom, right and
/// top.
struct Ink([f32; 4]);

impl Ink {
    fn of(font: &Font, glyph: u16) -> Option<[f32; 4]> {
        let area = font.bounds(glyph)?;
        if !font.is_simulated {
            return Some([area.x_min, area.y_min, area.x_max, area.y_max].map(f32::from));
        }
        let mut ink = Self([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
        font.face
            .outline_glyph(ttf_parser::GlyphId(glyph), &mut ink);
        Some(ink.0)
    }

    fn add(&mut self, x: f32, y: f32) {
        let [left, bottom, right, top] = self.0;
        let x = x + y * SLANT;
        self.0 = [left.min(x), bottom.min(y), right.max(x), top.max(y)];
    }
}

impl ttf_parser::OutlineBuilder for Ink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.add(x1, y1);
        self.add(x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.add(x1, y1);
        self.quad_to(x2, y2, x, y);
    }

    fn close(&mut self) {}
}

/// The metrics of a glyph fitted to the pixels, as in GDI. Sideways or rotated, they also fall on
/// whole pixels horizontally.
pub fn in_pixels(font: &Font, glyph: u16, scale: f32, is_turned: bool) -> GlyphMetrics {
    // Horizontally, each color of a pixel counts separately, and at half steps.
    let parts = if is_turned { 1.0 } else { 6.0 };
    let round = |value: f32| raster::floor(value + 0.5);
    let units = |pixels: f32| round(pixels / scale);
    let growth = bold::pixels(font, scale);
    let own = bold::growth(font) as i32;
    let one = design(font, glyph);
    let height = round((one.height as i32 - own) as f32 * scale);
    let base = round((one.base - own) as f32 * scale);
    let width = round((one.width as i32 - own).max(0) as f32 * scale);
    let grown = if one.width == 0 { 0 } else { growth };
    match Ink::of(font, glyph) {
        None => GlyphMetrics {
            left: 0,
            width: units((width + grown) as f32) as u32,
            right: units((width + grown) as f32),
            top: units(base as f32),
            height: units((height + growth) as f32) as u32,
            bottom: units((height + growth - base) as f32),
            base: units(base as f32),
        },
        Some([left, bottom, right, top]) => {
            // Measurements are stored in 64ths of a pixel.
            let fine = |value: f32| round(value * scale * 64.0) as f32 / 64.0;
            let part = |value: f32| round(fine(value) * parts) as f32 / parts;
            let [bottom, top] = [bottom, top].map(|value| round(value * scale));
            GlyphMetrics {
                left: units(part(left)),
                width: units((width + grown) as f32) as u32,
                right: units(width as f32 - part(right)),
                top: units((base - top) as f32),
                height: units((height + growth) as f32) as u32,
                bottom: units((bottom + height + growth - base) as f32),
                base: units(base as f32),
            }
        }
    }
}

unsafe extern "system" fn gdi_glyph_metrics(
    this: u64,
    size: f32,
    density: f32,
    matrix: *const [f32; 6],
    _is_natural: i32,
    glyphs: *const u16,
    count: u32,
    target: *mut GlyphMetrics,
    is_sideways: i32,
) -> i32 {
    unsafe {
        let font = font_of(this);
        let scale = gdi_scale(font, size, density, matrix);
        if scale <= 0.0 {
            return E_INVALIDARG;
        }
        for at in 0..count as usize {
            let glyph = *glyphs.add(at);
            if glyph >= font.face.number_of_glyphs() {
                return E_INVALIDARG;
            }
            target
                .add(at)
                .write(in_pixels(font, glyph, scale, is_sideways != 0));
        }
    }
    S_OK
}

pub unsafe extern "system" fn gdi_advances(
    this: u64,
    size: f32,
    density: f32,
    matrix: *const [f32; 6],
    _is_natural: i32,
    is_sideways: i32,
    count: u32,
    glyphs: *const u16,
    target: *mut i32,
) -> i32 {
    unsafe {
        let font = font_of(this);
        let scale = gdi_scale(font, size, density, matrix);
        if scale <= 0.0 {
            return E_INVALIDARG;
        }
        let (growth, own) = (bold::pixels(font, scale), bold::growth(font) as i32);
        advances(this, count, glyphs, target, is_sideways);
        for at in 0..count as usize {
            let advance = &mut *target.add(at);
            if *advance != 0 {
                let pixels = raster::floor((*advance - own) as f32 * scale + 0.5) + growth;
                *advance = raster::floor(pixels as f32 / scale + 0.5);
            }
        }
    }
    S_OK
}

/// How much pairs move closer according to the old `kern` table, the only one it talks about.
unsafe extern "system" fn kerning(
    this: u64,
    count: u32,
    glyphs: *const u16,
    target: *mut i32,
) -> i32 {
    unsafe {
        let pairs = kerning_table(font_of(this));
        for at in 0..count as usize {
            let next = if at + 1 < count as usize { at + 1 } else { at };
            let pair = [at, next].map(|at| ttf_parser::GlyphId(*glyphs.add(at)));
            let found = pairs.filter(|_| next > at).and_then(|pairs| {
                let mut tables = pairs.subtables.into_iter();
                tables.find_map(|table| table.glyphs_kerning(pair[0], pair[1]))
            });
            *target.add(at) = found.unwrap_or(0) as i32;
        }
    }
    S_OK
}

fn kerning_table(font: &Font) -> Option<ttf_parser::kern::Table<'static>> {
    let table = font.face.raw_face().table(Tag::from_bytes(b"kern"))?;
    ttf_parser::kern::Table::parse(table)
}

unsafe extern "system" fn has_kerning(this: u64) -> i32 {
    kerning_table(unsafe { font_of(this) }).is_some() as i32
}

/// The glyphs used upright when writing from top to bottom, with what changes them.
unsafe extern "system" fn upright_variants(
    this: u64,
    count: u32,
    glyphs: *const u16,
    target: *mut u16,
) -> i32 {
    unsafe {
        let font = font_of(this);
        for at in 0..count as usize {
            let glyph = *glyphs.add(at);
            *target.add(at) = features::upright(font, glyph).unwrap_or(glyph);
        }
    }
    S_OK
}

unsafe extern "system" fn has_upright_variants(this: u64) -> i32 {
    features::has_upright(unsafe { font_of(this) }) as i32
}

/// What its glyphs are made with.
unsafe extern "system" fn face_formats(this: u64) -> u32 {
    let font = unsafe { font_of(this) };
    colors::outline(font) | colors::formats(font)
}

unsafe extern "system" fn glyph_indices(
    this: u64,
    characters: *const u32,
    count: u32,
    target: *mut u16,
) -> i32 {
    unsafe {
        let font = font_of(this);
        for at in 0..count as usize {
            *target.add(at) = font.glyph(*characters.add(at));
        }
    }
    S_OK
}

unsafe extern "system" fn table(
    this: u64,
    name: u32,
    data: *mut *const u8,
    size: *mut u32,
    context: *mut u64,
    exists: *mut i32,
) -> i32 {
    unsafe {
        let name = Tag::from_bytes(&name.to_le_bytes());
        let found = font_of(this).face.raw_face().table(name);
        *exists = found.is_some() as i32;
        *data = found.map_or(core::ptr::null(), |table| table.as_ptr());
        *size = found.map_or(0, |table| table.len() as u32);
        *context = 0;
    }
    S_OK
}

/// `DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC`: smoothed horizontally and vertically. There is no
/// other.
const SMOOTH: u32 = 5;

unsafe extern "system" fn rendering_mode(
    _: u64,
    _size: f32,
    _scale: f32,
    _measuring: u32,
    _parameters: u64,
    mode: *mut u32,
) -> i32 {
    unsafe { *mode = SMOOTH };
    S_OK
}

unsafe extern "system" fn rendering_mode_1(
    _: u64,
    _size: f32,
    _horizontal: f32,
    _vertical: f32,
    _transform: u64,
    _is_sideways: i32,
    _threshold: u32,
    _measuring: u32,
    mode: *mut u32,
) -> i32 {
    unsafe { *mode = SMOOTH };
    S_OK
}

unsafe extern "system" fn rendering_mode_2(
    _: u64,
    _size: f32,
    _horizontal: f32,
    _vertical: f32,
    _transform: u64,
    _is_sideways: i32,
    _threshold: u32,
    _measuring: u32,
    _parameters: u64,
    mode: *mut u32,
    fit: *mut u32,
) -> i32 {
    /// Glyphs are not fitted to the pixels.
    const NOT_FITTED: u32 = 1;
    unsafe {
        *mode = SMOOTH;
        *fit = NOT_FITTED;
    }
    S_OK
}

unsafe extern "system" fn caret(this: u64, target: *mut [i16; 3]) {
    let is_italic = unsafe { font_of(this) }.is_italic;
    // It rises this much and shifts this much: straight, or a third.
    unsafe { *target = if is_italic { [3, 1, 0] } else { [1, 0, 0] } }
}

unsafe extern "system" fn ranges(
    this: u64,
    room: u32,
    target: *mut [u32; 2],
    count: *mut u32,
) -> i32 {
    unsafe { ranges_of(font_of(this), room, target, count) }
}

pub unsafe fn ranges_of(font: &Font, room: u32, target: *mut [u32; 2], count: *mut u32) -> i32 {
    let mut characters = Vec::new();
    if let Some(map) = font.face.tables().cmap {
        for table in map.subtables.into_iter().filter(|t| t.is_unicode()) {
            table.codepoints(|c| {
                if table.glyph_index(c).is_some_and(|glyph| glyph.0 != 0) {
                    characters.push(c);
                }
            });
        }
    }
    characters.sort_unstable();
    let mut ranges: Vec<[u32; 2]> = Vec::new();
    for c in characters {
        match ranges.last_mut() {
            Some([_, last]) if c <= *last + 1 => *last = c,
            _ => ranges.push([c, c]),
        }
    }
    unsafe {
        *count = ranges.len() as u32;
        let shown = ranges.len().min(room as usize);
        if shown > 0 {
            target.copy_from_nonoverlapping(ranges.as_ptr(), shown);
        }
    }
    if ranges.len() > room as usize {
        return NO_ROOM;
    }
    S_OK
}

unsafe extern "system" fn is_monospaced(this: u64) -> i32 {
    unsafe { font_of(this) }.face.is_monospaced() as i32
}

unsafe extern "system" fn own_reference(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = reference(font_of(this)) };
    S_OK
}

unsafe extern "system" fn panose(this: u64, target: *mut [u8; 10]) {
    unsafe { *target = panose_of(font_of(this)) };
}

pub fn panose_of(font: &Font) -> [u8; 10] {
    const AT: usize = 32;
    let table = font.face.raw_face().table(Tag::from_bytes(b"OS/2"));
    let found = table.and_then(|table| table.get(AT..AT + 10)?.try_into().ok());
    found.unwrap_or_default()
}

unsafe extern "system" fn weight(this: u64) -> u32 {
    unsafe { font_of(this) }.weight
}

unsafe extern "system" fn stretch(this: u64) -> u32 {
    unsafe { font_of(this) }.width
}

pub fn style_of(font: &Font) -> u32 {
    const OBLIQUE: u32 = 1;
    const ITALIC: u32 = 2;
    match (font.is_italic, font.is_simulated) {
        (true, true) => OBLIQUE,
        (true, false) => ITALIC,
        _ => 0,
    }
}

unsafe extern "system" fn style(this: u64) -> u32 {
    style_of(unsafe { font_of(this) })
}

pub fn family_names_of(font: &Font) -> Vec<strings::Named> {
    let mut names = names::all(&font.face, name_id::TYPOGRAPHIC_FAMILY);
    if names.is_empty() {
        names = names::all(&font.face, name_id::FAMILY);
    }
    match font.is_renamed || names.is_empty() {
        true => strings::english(&font.family),
        false => names,
    }
}

pub fn face_names_of(font: &Font) -> Vec<strings::Named> {
    let mut names = names::all(&font.face, name_id::TYPOGRAPHIC_SUBFAMILY);
    if names.is_empty() {
        names = names::all(&font.face, name_id::SUBFAMILY);
    }
    match font.is_simulated || font.is_bold_simulated || names.is_empty() {
        true => strings::english(&font.style_name()),
        false => names,
    }
}

unsafe extern "system" fn family_names(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = strings::create(family_names_of(font_of(this))) };
    S_OK
}

unsafe extern "system" fn face_names(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = strings::create(face_names_of(font_of(this))) };
    S_OK
}

unsafe extern "system" fn told(this: u64, which: u32, target: *mut u64, exists: *mut i32) -> i32 {
    unsafe { told_of(font_of(this), which, target, exists) }
}

/// The author, the license and whatever else it has written in it.
pub unsafe fn told_of(font: &Font, which: u32, target: *mut u64, exists: *mut i32) -> i32 {
    let names = font.told(which);
    unsafe {
        *exists = !names.is_empty() as i32;
        *target = match names.is_empty() {
            true => 0,
            false => strings::create(names),
        };
    }
    S_OK
}

unsafe extern "system" fn has_character(this: u64, c: u32) -> i32 {
    (unsafe { font_of(this) }.glyph(c) != 0) as i32
}

/// None is downloaded from the Internet.
extern "system" fn is_local(_: u64, _which: u32) -> i32 {
    TRUE
}

unsafe extern "system" fn are_local(
    _: u64,
    _which: u64,
    _count: u32,
    _ask: i32,
    target: *mut i32,
) -> i32 {
    unsafe { *target = TRUE };
    S_OK
}

// --- Referencia ---

type FaceReference = Object<&'static Font>;

static REFERENCE_TABLE: Table<17> = Table([
    query_reference as *const (),
    FaceReference::add_reference as *const (),
    FaceReference::release as *const (),
    create_face as *const (),
    create_simulated as *const (),
    is_equal as *const (),
    index as *const (),
    simulations as *const (),
    reference_file as *const (),
    file_size as *const (),
    file_size as *const (),
    file_time as *const (),
    reference_locality as *const (),
    enqueue as *const (),
    enqueue as *const (),
    enqueue as *const (),
    enqueue as *const (),
]);

pub fn reference(font: &'static Font) -> u64 {
    FaceReference::create(&REFERENCE_TABLE, font)
}

/// The font of a reference given by the program.
pub unsafe fn referred(reference: u64) -> &'static Font {
    unsafe { FaceReference::at(reference).data }
}

unsafe extern "system" fn query_reference(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[REFERENCE]) }
}

unsafe extern "system" fn create_face(this: u64, target: *mut u64) -> i32 {
    unsafe { give(referred(this).now(), target) }
}

/// Its object, or why there is none.
pub unsafe fn give(font: Result<&'static Font, i32>, target: *mut u64) -> i32 {
    unsafe { *target = font.map_or(0, face) };
    font.err().unwrap_or(S_OK)
}

unsafe extern "system" fn create_simulated(this: u64, how: u32, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let Some(how) = wanted(how) else {
            return E_INVALIDARG;
        };
        let own = match referred(this).now() {
            Ok(font) => font,
            Err(status) => return status,
        };
        match Font::one(own.file, own.index, how, own.alias()) {
            Some(font) => *target = face(font),
            None => return crate::BAD_FILE,
        }
    }
    S_OK
}

unsafe extern "system" fn is_equal(this: u64, other: u64) -> i32 {
    unsafe {
        let (a, b) = (referred(this), referred(other));
        is_like(a, b) as i32
    }
}

/// The same font from the same file, with the same things simulated.
pub fn is_like(a: &Font, b: &Font) -> bool {
    a.file.is_same(b.file) && a.index == b.index && simulated(a) == simulated(b)
}

unsafe extern "system" fn reference_file(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = files::file(referred(this).file) };
    S_OK
}

unsafe extern "system" fn file_size(this: u64) -> u64 {
    let file = unsafe { referred(this) }.file.arrived();
    file.map_or(0, |file| file.data.len() as u64)
}

unsafe extern "system" fn file_time(this: u64, target: *mut u64) -> i32 {
    let file = unsafe { referred(this) }.file.arrived();
    unsafe { *target = file.map_or(0, files::File::time) };
    if file.is_some() { S_OK } else { remote::REMOTE }
}

unsafe extern "system" fn reference_locality(this: u64) -> u32 {
    place_of(unsafe { referred(this) })
}

pub fn place_of(font: &'static Font) -> u32 {
    remote::place(font.file.arrived().is_some())
}

/// Downloading it whole works for any piece that is requested.
unsafe extern "system" fn enqueue(this: u64) -> i32 {
    let _ = unsafe { referred(this) }.now();
    S_OK
}

pub unsafe fn bytes<'a>(data: *const u8, size: u32) -> &'a [u8] {
    if data.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(data, size as usize) }
}
