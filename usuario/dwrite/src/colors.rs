//! Color glyphs. There are three kinds: the ones painted in layers, each in a color of the palette;
//! the ones that are an SVG drawing, and the ones that are an image.

use crate::analysis::GlyphRun;
use crate::collection::member_font;
use crate::face::{self, font_of};
use crate::fonts::Font;
use crate::object::{Object, Table, query};
use crate::{E_INVALIDARG, NO_COLOR, Reference, S_OK};
use alloc::vec::Vec;
use comun::user::Lock;
use core::{mem, ptr, slice};
use libm::roundf;
use ttf_parser::{GlyphId, RasterGlyphImage, RasterImageFormat, Tag};

// `DWRITE_GLYPH_IMAGE_FORMATS`.
const OUTLINES: u32 = 1 | 2;
const LAYERS: u32 = 4;
const SVG: u32 = 8;
const PNG: u32 = 0x10;
const PIXELS: u32 = 0x80;
/// The kinds that are requested one at a time.
const IMAGES: [u32; 5] = [SVG, PNG, 0x20, 0x40, PIXELS];

/// The color of the text ink, instead of one from the palette.
const INK: u16 = 0xFFFF;
/// `ERROR_INVALID_STATE` as `HRESULT`.
const FINISHED: i32 = 0x8007_139F_u32 as i32;

/// `DWRITE_COLOR_F`.
type Color = [f32; 4];

fn table(font: &Font, name: &[u8; 4]) -> Option<&'static [u8]> {
    font.face.raw_face().table(Tag::from_bytes(name))
}

fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn long(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// The layers of a glyph, from bottom to top: which glyph is drawn and in what color.
fn layers(font: &Font, glyph: u16) -> Option<impl Iterator<Item = (u16, u16)>> {
    const ENTRY: usize = 6;
    let data = table(font, b"COLR")?;
    let count = word(data, 2)? as usize;
    let start = long(data, 4)?;
    let entries = data.get(start..start + count * ENTRY)?;
    let (entries, _) = entries.as_chunks::<ENTRY>();
    let at = entries
        .binary_search_by_key(&glyph, |entry| u16::from_be_bytes([entry[0], entry[1]]))
        .ok()?;
    let first = word(&entries[at], 2)? as usize;
    let count = word(&entries[at], 4)? as usize;
    let start = long(data, 8)? + first * 4;
    let entries = data.get(start..start + count * 4)?;
    let pair = |entry: &[u8; 4]| {
        let [a, b, c, d] = *entry;
        (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))
    };
    Some(entries.as_chunks().0.iter().map(pair))
}

/// How many palettes there are, and how many colors in each one.
fn palettes(font: &Font) -> [u32; 2] {
    let (Some(_), Some(data)) = (table(font, b"COLR"), table(font, b"CPAL")) else {
        return [0; 2];
    };
    [4, 2].map(|at| word(data, at).unwrap_or(0) as u32)
}

fn color(font: &Font, palette: u16, entry: u16) -> Option<Color> {
    if entry as u32 >= palettes(font)[1] {
        return None;
    }
    let data = table(font, b"CPAL")?;
    let at = word(data, 12 + palette as usize * 2)? as usize + entry as usize;
    let [blue, green, red, alpha] = long(data, long(data, 8)? + at * 4)?.to_be_bytes()[4..] else {
        return None;
    };
    Some([red, green, blue, alpha].map(|part| part as f32 / 255.0))
}

/// The image of a glyph: the smallest that reaches that size or, if there is none, the largest.
fn image(font: &Font, glyph: u16, size: u32) -> Option<RasterGlyphImage<'static>> {
    let size = size.clamp(1, u16::MAX as u32) as u16;
    let tables = font.face.tables();
    if let Some(table) = tables.sbix {
        let own = table.strikes.into_iter();
        let own = own.filter_map(|strike| strike.get(GlyphId(glyph)));
        return own.min_by_key(|image| {
            let own = image.pixels_per_em;
            (own < size, if own < size { u16::MAX - own } else { own })
        });
    }
    tables.cbdt?.get(GlyphId(glyph), size)
}

fn format(image: &RasterGlyphImage) -> u32 {
    match image.format {
        RasterImageFormat::PNG => PNG,
        RasterImageFormat::BitmapPremulBgra32 => PIXELS,
        _ => 0,
    }
}

fn drawing(font: &Font, glyph: u16) -> Option<&'static [u8]> {
    let found = font.face.tables().svg?.documents.find(GlyphId(glyph))?;
    Some(found.data)
}

/// The kinds the whole font has, without those of its outlines.
pub fn formats(font: &Font) -> u32 {
    let tables = font.face.tables();
    let mut formats = 0;
    if palettes(font)[0] > 0 {
        formats |= LAYERS;
    }
    if tables.svg.is_some() {
        formats |= SVG;
    }
    if tables.sbix.is_some() || tables.cbdt.is_some() {
        formats |= PNG;
    }
    formats
}

pub unsafe extern "system" fn is_colored(this: u64) -> i32 {
    (formats(unsafe { font_of(this) }) != 0) as i32
}

pub unsafe extern "system" fn is_member_colored(this: u64) -> i32 {
    (formats(unsafe { member_font(this) }) != 0) as i32
}

pub unsafe extern "system" fn palette_count(this: u64) -> u32 {
    palettes(unsafe { font_of(this) })[0]
}

pub unsafe extern "system" fn entry_count(this: u64) -> u32 {
    palettes(unsafe { font_of(this) })[1]
}

pub unsafe extern "system" fn entries(
    this: u64,
    palette: u32,
    first: u32,
    count: u32,
    target: *mut Color,
) -> i32 {
    unsafe {
        let font = font_of(this);
        let [all, each] = palettes(font);
        if palette >= all {
            return NO_COLOR;
        }
        if first.checked_add(count).is_none_or(|end| end > each) {
            return E_INVALIDARG;
        }
        for at in 0..count {
            let own = color(font, palette as u16, (first + at) as u16);
            *target.add(at as usize) = own.unwrap_or_default();
        }
    }
    S_OK
}

/// For each glyph only the drawings and the images of those sizes are counted.
pub unsafe extern "system" fn glyph_formats(
    this: u64,
    glyph: u16,
    first_size: u32,
    last_size: u32,
    target: *mut u32,
) -> i32 {
    unsafe {
        let font = font_of(this);
        if glyph >= font.face.number_of_glyphs() {
            return E_INVALIDARG;
        }
        *target = drawing(font, glyph).map_or(0, |_| SVG);
        if let Some(image) = image(font, glyph, first_size)
            && (first_size..=last_size).contains(&(image.pixels_per_em as u32))
        {
            *target |= format(&image);
        }
    }
    S_OK
}

/// `DWRITE_GLYPH_IMAGE_DATA`. The positions are those of the pen within the image: on the left, on
/// the right, at the top and at the bottom.
#[repr(C)]
#[derive(Default)]
pub struct Picture {
    data: usize,
    size: u32,
    id: u32,
    density: u32,
    pixels: [u32; 2],
    places: [[i32; 2]; 4],
}

/// The data is that of the file itself, so there is nothing to release later.
pub unsafe extern "system" fn glyph_picture(
    this: u64,
    glyph: u16,
    size: u32,
    wanted: u32,
    target: *mut Picture,
    context: *mut u64,
) -> i32 {
    unsafe {
        *context = 0;
        *target = Picture::default();
        let font = font_of(this);
        if !IMAGES.contains(&wanted) || glyph >= font.face.number_of_glyphs() {
            return E_INVALIDARG;
        }
        let units = font.units();
        let found = if wanted == SVG {
            drawing(font, glyph).map(|data| (data, units as u32, [0; 2], [0; 2]))
        } else {
            let image = image(font, glyph, size).filter(|image| format(image) == wanted);
            image.map(|image| {
                // The base, from the top of the image.
                let base = image.height as i32 + image.y as i32;
                let pixels = [image.width as u32, image.height as u32];
                let pen = [-(image.x as i32), base];
                (image.data, image.pixels_per_em as u32, pixels, pen)
            })
        };
        let Some((data, density, pixels, [left, base])) = found else {
            return S_OK;
        };
        let scale = density as f32 / units;
        let scaled = |value: i32| roundf(value as f32 * scale) as i32;
        let advance = font.advance(glyph) as i32;
        let [height, origin] = font.heights(glyph);
        let middle = scaled(advance / 2);
        let start = font.file.data.as_ptr().addr();
        *target = Picture {
            data: data.as_ptr().addr(),
            size: data.len() as u32,
            id: data.as_ptr().addr().wrapping_sub(start) as u32,
            density,
            pixels,
            places: [
                [left, base],
                [left + scaled(advance), base],
                [middle, base - scaled(origin)],
                [middle, base + scaled(height - origin)],
            ],
        };
    }
    S_OK
}

/// `DWRITE_COLOR_GLYPH_RUN1`.
#[repr(C)]
struct Layer {
    run: GlyphRun,
    description: u64,
    origin: [f32; 2],
    color: Color,
    /// Up to where `DWRITE_COLOR_GLYPH_RUN` ends.
    palette: [u16; 4],
    format: u32,
    measuring: u32,
}

/// The glyphs of a run, with the memory it points to.
struct Part {
    glyphs: Vec<u16>,
    advances: Vec<f32>,
    offsets: Vec<[f32; 2]>,
    start: f32,
    color: Color,
    palette: u16,
    format: u32,
    measuring: u32,
}

struct Data {
    /// The runs, and the one given at the start.
    layers: Vec<Layer>,
    given: Layer,
    /// What the runs point to.
    _parts: Vec<Part>,
    /// The next one due.
    next: Lock<usize>,
    _face: Reference,
}

// SAFETY: the addresses are those of `_parts`, which does not change.
unsafe impl Send for Data {}
// SAFETY: and they are only read.
unsafe impl Sync for Data {}

type Layers = Object<Data>;

const LAYERS_ID: u128 = 0xD31FBE17_F157_41A2_8D24_CB779E0560E8;
const LAYERS_1: u128 = 0x7C5F86DA_C7A1_4F05_B8E1_55A179FE5A35;

static TABLE: Table<6> = Table([
    query_layers as *const (),
    Layers::add_reference as *const (),
    Layers::release as *const (),
    advance as *const (),
    current as *const (),
    current as *const (),
]);

unsafe extern "system" fn query_layers(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[LAYERS_ID, LAYERS_1]) }
}

unsafe extern "system" fn advance(this: u64, has_more: *mut i32) -> i32 {
    unsafe {
        let data = &Layers::at(this).data;
        let mut next = data.next.lock();
        *next = (*next + 1).min(data.layers.len() + 1);
        *has_more = (*next <= data.layers.len()) as i32;
    }
    S_OK
}

/// The first version of the interface only looks at the start of each run.
unsafe extern "system" fn current(this: u64, target: *mut *const Layer) -> i32 {
    unsafe {
        let data = &Layers::at(this).data;
        let next = *data.next.lock();
        let layer = match next.checked_sub(1) {
            None => Some(&data.given),
            Some(at) => data.layers.get(at),
        };
        *target = layer.map_or(ptr::null(), ptr::from_ref);
        if layer.is_some() { S_OK } else { FINISHED }
    }
}

/// A glyph without a drawing, which is put where a color one goes.
fn blank(font: &Font) -> u16 {
    let all = 1..font.face.number_of_glyphs();
    let is_blank = |glyph: &u16| font.bounds(*glyph).is_none();
    all.clone().find(is_blank).unwrap_or(0)
}

/// Splits a run into others of a single color each, with the kinds the program accepts.
unsafe fn split(
    run: &GlyphRun,
    origin: [f32; 2],
    wanted: u32,
    measuring: u32,
    matrix: *const [f32; 6],
    palette: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let font = font_of(run.face);
        let own = formats(font) & wanted;
        if own == 0 || run.count == 0 || own & LAYERS != 0 && palette >= palettes(font)[0] {
            return NO_COLOR;
        }
        let palette = palette as u16;
        let count = run.count as usize;
        let glyphs = slice::from_raw_parts(run.glyphs, count);
        let advances: Vec<f32> = match run.advances.is_null() {
            true => {
                let scale = run.size / font.units();
                let mut own = alloc::vec![0; count];
                let target = own.as_mut_ptr();
                let (count, glyphs, turned) = (run.count, run.glyphs, run.is_sideways);
                // The other ways of measuring are the GDI ones, in whole pixels.
                match measuring {
                    0 => face::advances(run.face, count, glyphs, target, turned),
                    _ => face::gdi_advances(
                        run.face, run.size, 1.0, matrix, 0, turned, count, glyphs, target,
                    ),
                };
                own.into_iter().map(|own| own as f32 * scale).collect()
            }
            false => slice::from_raw_parts(run.advances, count).to_vec(),
        };
        let offsets = match run.offsets.is_null() {
            true => &[],
            false => slice::from_raw_parts(run.offsets, count),
        };
        let way = if run.level % 2 == 1 { -1.0 } else { 1.0 };
        let mut parts: Vec<Part> = Vec::new();
        let mut plain = glyphs.to_vec();
        let mut empty = None;
        let mut x = origin[0];
        for (at, &glyph) in glyphs.iter().enumerate() {
            let offset = offsets.get(at).copied();
            let start = x;
            let part = |glyph, format| Part {
                glyphs: alloc::vec![glyph],
                advances: alloc::vec![advances[at]],
                offsets: offset.into_iter().collect(),
                start,
                color: Color::default(),
                palette: INK,
                format,
                measuring: 0,
            };
            x += advances[at] * way;
            let image_format = |glyph| {
                if own & SVG != 0 && drawing(font, glyph).is_some() {
                    return Some(SVG);
                }
                let found = (own & PNG != 0).then(|| image(font, glyph, 0)).flatten()?;
                Some(format(&found)).filter(|format| format & wanted != 0)
            };
            let layers = (own & LAYERS != 0).then(|| layers(font, glyph)).flatten();
            if let Some(layers) = layers {
                parts.extend(layers.map(|(glyph, entry)| Part {
                    palette: entry,
                    color: color(font, palette, entry).unwrap_or_default(),
                    measuring,
                    ..part(glyph, wanted & (LAYERS | outline(font)))
                }));
            } else if let Some(format) = image_format(glyph) {
                // Images go together: the missing ones in between are skipped by advancing.
                match parts.last_mut() {
                    Some(last) if last.format == format => {
                        let end = last.start + last.advances.iter().sum::<f32>() * way;
                        if let Some(advance) = last.advances.last_mut() {
                            *advance += (start - end) * way;
                        }
                        last.glyphs.push(glyph);
                        last.advances.push(advances[at]);
                        last.offsets.extend(offset);
                    }
                    _ => parts.push(part(glyph, format)),
                }
            } else {
                continue;
            }
            plain[at] = *empty.get_or_insert_with(|| blank(font));
        }
        if parts.is_empty() {
            return NO_COLOR;
        }
        // In those with a single glyph, Windows puts the advance of the very first one. It does not
        // matter, since none comes after it.
        for part in parts.iter_mut().filter(|part| part.glyphs.len() == 1) {
            part.advances[0] = advances[0];
        }
        if empty.is_some_and(|empty| plain.iter().any(|glyph| *glyph != empty)) {
            let whole = Part {
                glyphs: plain,
                advances: advances.clone(),
                offsets: offsets.to_vec(),
                start: origin[0],
                color: Color::default(),
                palette: INK,
                format: wanted & outline(font),
                measuring,
            };
            parts.insert(0, whole);
        }
        let layer = |part: &Part| Layer {
            run: GlyphRun {
                count: part.glyphs.len() as u32,
                glyphs: part.glyphs.as_ptr(),
                advances: part.advances.as_ptr(),
                offsets: match part.offsets.is_empty() {
                    true => ptr::null(),
                    false => part.offsets.as_ptr(),
                },
                ..*run
            },
            description: 0,
            origin: [part.start, origin[1]],
            color: part.color,
            palette: [part.palette, 0, 0, 0],
            format: part.format,
            measuring: part.measuring,
        };
        let layers = parts.iter().map(layer).collect::<Vec<_>>();
        let given = Part {
            glyphs: glyphs.to_vec(),
            advances,
            offsets: offsets.to_vec(),
            start: origin[0],
            color: Color::default(),
            palette: INK,
            format: wanted & outline(font),
            measuring,
        };
        let first = layer(&given);
        parts.push(given);
        *target = Layers::create(
            &TABLE,
            Data {
                layers,
                given: first,
                _parts: parts,
                next: Lock::new(0),
                _face: Reference::new(run.face),
            },
        );
    }
    S_OK
}

/// The kind of its outlines.
pub fn outline(font: &Font) -> u32 {
    if font.face.tables().cff.is_some() {
        2
    } else {
        1
    }
}

/// `IDWriteFactory2::TranslateColorGlyphRun`: it only knows layered glyphs.
pub unsafe extern "system" fn translate(
    _: u64,
    x: f32,
    y: f32,
    run: *const GlyphRun,
    _description: u64,
    measuring: u32,
    matrix: *const [f32; 6],
    palette: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        let wanted = LAYERS | OUTLINES;
        split(&*run, [x, y], wanted, measuring, matrix, palette, target)
    }
}

/// The `IDWriteFactory4` one.
pub unsafe extern "system" fn translate_all(
    _: u64,
    origin: u64,
    run: *const GlyphRun,
    _description: u64,
    wanted: u32,
    measuring: u32,
    matrix: *const [f32; 6],
    palette: u32,
    target: *mut u64,
) -> i32 {
    // The two numbers arrive together in one register.
    let origin = [origin as u32, (origin >> 32) as u32].map(f32::from_bits);
    unsafe { split(&*run, origin, wanted, measuring, matrix, palette, target) }
}

const _: () = assert!(mem::offset_of!(Layer, format) == 0x58);
