//! Una letra con su estilo (`IDWriteFontFace4`), la referencia para crearla y el archivo
//! del que sale.

use crate::fonts::{File, Font};
use crate::object::{self, Object, Table, query};
use crate::{E_INVALIDARG, NO_ROOM, S_OK, not_done, nothing, strings};
use alloc::string::ToString;
use alloc::vec::Vec;
use core::slice;
use ttf_parser::{GlyphId, Tag};

const FACES: [u128; 5] = [
    0x5F49804D_7024_4D43_BFA9_D25984F53849,
    0xA71EFDB4_9FDB_4838_AD90_CFC3BE8C3DAF,
    0xD8B768FF_64BC_4E66_982B_EC8E87F693F7,
    0xD37D7598_09BE_4222_A236_2081341CC1F2,
    0x27F2A904_4EB8_441D_9678_0563F53E3E2F,
];
const REFERENCE: u128 = 0x5E7FA7CA_DDE3_424C_89F0_9FCD6FED58CD;
const FILE: u128 = 0x739D886A_CEF5_47DC_8769_1A8B41BEBBB0;

const TRUE: i32 = 1;
/// `DWRITE_FONT_STRETCH_NORMAL`.
pub const NORMAL_WIDTH: u32 = 5;
/// `DWRITE_FONT_SIMULATIONS_OBLIQUE`.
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
struct MoreMetrics {
    base: Metrics,
    /// Lo que ocupa la mayor de las letras: izquierda, arriba, derecha y abajo.
    glyphs: [i16; 4],
    /// Sitio y tamaño de los subíndices y de los superíndices.
    subscript: [i16; 4],
    superscript: [i16; 4],
    is_typographic: i32,
}

/// `DWRITE_GLYPH_METRICS`.
#[repr(C)]
struct GlyphMetrics {
    left: i32,
    width: u32,
    right: i32,
    top: i32,
    height: u32,
    bottom: i32,
    base: i32,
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
    nothing as *const (), // IsSymbolFont
    face_metrics as *const (),
    glyph_count as *const (),
    glyph_metrics as *const (),
    glyph_indices as *const (),
    table as *const (),
    nothing as *const (), // ReleaseFontTable: es la del propio archivo
    not_done as *const (),
    rendering_mode as *const (),
    not_done as *const (),
    not_done as *const (),
    // IDWriteFontFace1
    more_metrics as *const (),
    not_done as *const (),
    caret as *const (),
    ranges as *const (),
    is_monospaced as *const (),
    advances as *const (),
    not_done as *const (),
    not_done as *const (),
    nothing as *const (), // HasKerningPairs: habla de una tabla antigua que no llevan
    rendering_mode_1 as *const (),
    not_done as *const (),
    nothing as *const (),
    // IDWriteFontFace2
    nothing as *const (), // IsColorFont
    nothing as *const (),
    nothing as *const (),
    not_done as *const (),
    rendering_mode_2 as *const (),
    // IDWriteFontFace3
    own_reference as *const (),
    panose as *const (),
    weight as *const (),
    stretch as *const (),
    style as *const (),
    family_names as *const (),
    face_names as *const (),
    no_strings as *const (),
    has_character as *const (),
    rendering_mode_2 as *const (),
    is_local as *const (),
    is_local as *const (),
    are_local as *const (),
    are_local as *const (),
    // IDWriteFontFace4
    not_done as *const (),
    nothing as *const (),
    not_done as *const (),
    nothing as *const (),
]);

/// El objeto de una letra, con una referencia para quien lo pide.
pub fn face(font: &'static Font) -> u64 {
    let mut object = font.object.lock();
    if *object == 0 {
        *object = Face::create(&FACE_TABLE, font);
    }
    // SAFETY: la primera referencia no se suelta nunca.
    unsafe { object::add_reference(*object) };
    *object
}

/// La letra de un `IDWriteFontFace` que da el programa. Solo pueden ser de los de aquí.
pub unsafe fn font_of(face: u64) -> &'static Font {
    unsafe { Face::at(face).data }
}

unsafe extern "system" fn query_face(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &FACES) }
}

extern "system" fn kind(_: u64) -> u32 {
    const TRUE_TYPE: u32 = 1;
    TRUE_TYPE
}

unsafe extern "system" fn files(this: u64, count: *mut u32, target: *mut u64) -> i32 {
    unsafe {
        if !target.is_null() {
            if *count == 0 {
                return NO_ROOM;
            }
            *target = file(font_of(this).file);
        }
        *count = 1;
    }
    S_OK
}

unsafe extern "system" fn index(this: u64) -> u32 {
    unsafe { font_of(this) }.index
}

pub fn simulated(font: &Font) -> u32 {
    if font.is_simulated { SLANTED } else { 0 }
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

unsafe extern "system" fn face_metrics(this: u64, target: *mut Metrics) {
    unsafe { target.write(metrics(font_of(this))) }
}

unsafe extern "system" fn more_metrics(this: u64, target: *mut MoreMetrics) {
    unsafe {
        let font = font_of(this);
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
                // En el archivo va hacia abajo, y aquí todo va hacia arriba.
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

unsafe extern "system" fn glyph_metrics(
    this: u64,
    glyphs: *const u16,
    count: u32,
    target: *mut GlyphMetrics,
    _is_sideways: i32,
) -> i32 {
    unsafe {
        let font = font_of(this);
        // A lo alto cuentan las medidas de imprenta, no las de la línea.
        let os2 = font.face.tables().os2;
        let (ascent, descent) = os2.map_or((0, 0), |os2| {
            let descent = -os2.typographic_descender() as i32;
            (os2.typographic_ascender() as i32, descent)
        });
        let height = ascent + descent;
        for at in 0..count as usize {
            let glyph = *glyphs.add(at);
            if glyph >= font.face.number_of_glyphs() {
                return E_INVALIDARG;
            }
            let width = font.advance(glyph) as i32;
            let area = font.face.glyph_bounding_box(GlyphId(glyph));
            let [left, right, top, bottom] = area.map_or([0; 4], |a| {
                [a.x_min, a.x_max, a.y_max, a.y_min].map(i32::from)
            });
            target.add(at).write(GlyphMetrics {
                left,
                width: width as u32,
                right: width - right,
                top: ascent - top,
                height: height as u32,
                bottom: bottom - (ascent - height),
                base: ascent,
            });
        }
    }
    S_OK
}

unsafe extern "system" fn advances(
    this: u64,
    count: u32,
    glyphs: *const u16,
    target: *mut i32,
    _is_sideways: i32,
) -> i32 {
    unsafe {
        let font = font_of(this);
        for at in 0..count as usize {
            *target.add(at) = font.advance(*glyphs.add(at)) as i32;
        }
    }
    S_OK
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

/// `DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC`: suavizada a lo ancho y a lo alto. No hay otra.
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
    /// Las letras no se ajustan a los píxeles.
    const NOT_FITTED: u32 = 1;
    unsafe {
        *mode = SMOOTH;
        *fit = NOT_FITTED;
    }
    S_OK
}

unsafe extern "system" fn caret(this: u64, target: *mut [i16; 3]) {
    let is_italic = unsafe { font_of(this) }.is_italic;
    // Sube tanto y se corre tanto: recto, o un tercio.
    unsafe { *target = if is_italic { [3, 1, 0] } else { [1, 0, 0] } }
}

unsafe extern "system" fn ranges(
    this: u64,
    room: u32,
    target: *mut [u32; 2],
    count: *mut u32,
) -> i32 {
    let mut characters = Vec::new();
    if let Some(map) = unsafe { font_of(this) }.face.tables().cmap {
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
    const AT: usize = 32;
    unsafe {
        let table = font_of(this)
            .face
            .raw_face()
            .table(Tag::from_bytes(b"OS/2"));
        let found = table.and_then(|table| table.get(AT..AT + 10)?.try_into().ok());
        *target = found.unwrap_or_default();
    }
}

unsafe extern "system" fn weight(this: u64) -> u32 {
    unsafe { font_of(this) }.weight
}

extern "system" fn stretch(_: u64) -> u32 {
    NORMAL_WIDTH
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

unsafe extern "system" fn family_names(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = strings::create(font_of(this).family.clone()) };
    S_OK
}

pub fn style_name(font: &Font) -> &'static str {
    match (font.weight > 550, font.is_italic) {
        (false, false) => "Regular",
        (false, true) => "Italic",
        (true, false) => "Bold",
        (true, true) => "Bold Italic",
    }
}

unsafe extern "system" fn face_names(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = strings::create(style_name(font_of(this)).to_string()) };
    S_OK
}

/// Los datos del autor y la licencia no se dan: se dice que el archivo no los lleva.
pub unsafe extern "system" fn no_strings(
    _: u64,
    _which: u32,
    target: *mut u64,
    exists: *mut i32,
) -> i32 {
    unsafe {
        *target = 0;
        *exists = 0;
    }
    S_OK
}

unsafe extern "system" fn has_character(this: u64, c: u32) -> i32 {
    (unsafe { font_of(this) }.glyph(c) != 0) as i32
}

/// Ninguna se baja de Internet.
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
    no_time as *const (),
    locality as *const (),
    crate::accepted as *const (),
    crate::accepted as *const (),
    crate::accepted as *const (),
    crate::accepted as *const (),
]);

pub fn reference(font: &'static Font) -> u64 {
    FaceReference::create(&REFERENCE_TABLE, font)
}

/// La letra de una referencia que da el programa.
pub unsafe fn referred(reference: u64) -> &'static Font {
    unsafe { FaceReference::at(reference).data }
}

unsafe extern "system" fn query_reference(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[REFERENCE]) }
}

unsafe extern "system" fn create_face(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = face(referred(this)) };
    S_OK
}

/// Lo fingido es siempre lo del estilo elegido.
unsafe extern "system" fn create_simulated(this: u64, _: u32, target: *mut u64) -> i32 {
    unsafe { create_face(this, target) }
}

unsafe extern "system" fn is_equal(this: u64, other: u64) -> i32 {
    unsafe {
        let (a, b) = (referred(this), referred(other));
        (a.file.key == b.file.key && a.index == b.index && a.is_simulated == b.is_simulated) as i32
    }
}

unsafe extern "system" fn reference_file(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = file(referred(this).file) };
    S_OK
}

unsafe extern "system" fn file_size(this: u64) -> u64 {
    unsafe { referred(this) }.file.data.len() as u64
}

unsafe extern "system" fn no_time(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    S_OK
}

extern "system" fn locality(_: u64) -> u32 {
    const LOCAL: u32 = 3;
    LOCAL
}

// --- Archivo ---

type FontFile = Object<&'static File>;

static FILE_TABLE: Table<6> = Table([
    query_file as *const (),
    FontFile::add_reference as *const (),
    FontFile::release as *const (),
    key as *const (),
    not_done as *const (), // GetLoader
    analyze as *const (),
]);

pub fn file(file: &'static File) -> u64 {
    FontFile::create(&FILE_TABLE, file)
}

pub unsafe fn file_of(object: u64) -> &'static File {
    unsafe { FontFile::at(object).data }
}

unsafe extern "system" fn query_file(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[FILE]) }
}

unsafe extern "system" fn key(this: u64, target: *mut *const u8, size: *mut u32) -> i32 {
    unsafe {
        let key = &file_of(this).key;
        *target = key.as_ptr();
        *size = key.len() as u32;
    }
    S_OK
}

unsafe extern "system" fn analyze(
    this: u64,
    is_supported: *mut i32,
    file_kind: *mut u32,
    face_kind: *mut u32,
    count: *mut u32,
) -> i32 {
    const TRUE_TYPE: u32 = 2;
    const UNKNOWN_FACE: u32 = 6;
    unsafe {
        let fonts = Font::all(file_of(this));
        let known = !fonts.is_empty();
        *is_supported = known as i32;
        *file_kind = if known { TRUE_TYPE } else { 0 };
        if !face_kind.is_null() {
            *face_kind = if known { kind(0) } else { UNKNOWN_FACE };
        }
        *count = fonts.iter().map(|font| font.index + 1).max().unwrap_or(0);
    }
    S_OK
}

pub unsafe fn bytes<'a>(data: *const u8, size: u32) -> &'a [u8] {
    if data.is_null() {
        return &[];
    }
    unsafe { slice::from_raw_parts(data, size as usize) }
}
