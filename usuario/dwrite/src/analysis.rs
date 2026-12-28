//! The pixels covered by a glyph run (`IDWriteGlyphRunAnalysis`).

use crate::object::{Object, Table, query};
use crate::raster::SLANT;
use crate::raster::{Outline, SAME};
use crate::{E_INVALIDARG, NO_ROOM, S_OK, bold, face, parameters};
use alloc::vec::Vec;
use core::slice;

const ANALYSIS: u128 = 0x7D97DBF7_E085_42D4_81E3_6A883BDED118;

/// `DWRITE_TEXTURE_CLEARTYPE_3x1`: red, green and blue of each pixel separately.
const THREE: u32 = 1;

/// `DWRITE_GLYPH_RUN`.
#[repr(C)]
pub struct GlyphRun {
    pub face: u64,
    pub size: f32,
    pub count: u32,
    pub glyphs: *const u16,
    /// How far the pen advances with each one. If it is null, whatever the font says.
    pub advances: *const f32,
    /// How far each one is moved from the pen, forwards and upwards. It can be null.
    pub offsets: *const [f32; 2],
    pub is_sideways: i32,
    /// If it is odd, writing goes to the left.
    pub level: u32,
}

type Analysis = Object<Outline>;

static TABLE: Table<6> = Table([
    query_analysis as *const (),
    Analysis::add_reference as *const (),
    Analysis::release as *const (),
    bounds as *const (),
    texture as *const (),
    blending as *const (),
]);

/// Where each glyph goes and which one it is, with the size already applied. Sideways, the pen goes
/// along the middle of the glyph's width, and advances by its height.
pub unsafe fn places(run: &GlyphRun, origin: (f32, f32), mut place: impl FnMut(u16, (f32, f32))) {
    unsafe {
        let font = face::font_of(run.face);
        let scale = run.size / font.units();
        let mut x = origin.0;
        for at in 0..run.count as usize {
            let glyph = *run.glyphs.add(at);
            let width = font.advance(glyph) as f32 * scale;
            let (own, start, down) = match run.is_sideways {
                0 => (width, 0.0, 0.0),
                _ => {
                    let [height, origin] = font.heights(glyph).map(|side| side as f32 * scale);
                    // Simulated italics turn about the middle of the glyph.
                    let half = font.advance(glyph) as f32 / 2.0;
                    let moved = if font.is_simulated {
                        (half * SLANT) as i32
                    } else {
                        0
                    };
                    (height, origin - moved as f32 * scale, half * scale)
                }
            };
            let advance = match run.advances.is_null() {
                true => own,
                false => *run.advances.add(at),
            };
            let [along, up] = match run.offsets.is_null() {
                true => [0.0; 2],
                false => *run.offsets.add(at),
            };
            // To the left, each glyph ends where the pen is.
            if run.level % 2 == 1 {
                place(glyph, (x - own + start - along, origin.1 + down - up));
                x -= advance;
            } else {
                place(glyph, (x + start + along, origin.1 + down - up));
                x += advance;
            }
        }
    }
}

/// The outline of the whole run, in pixels.
pub unsafe fn outline(
    run: &GlyphRun,
    ratio: f32,
    matrix: &[f32; 6],
    origin: (f32, f32),
) -> Result<Outline, i32> {
    if run.face == 0 {
        return Err(E_INVALIDARG);
    }
    unsafe {
        let font = face::font_of(run.face);
        let matrix = matrix.map(|part| part * ratio);
        let scale = run.size / font.units();
        let mut outline = Outline::new(scale, font.is_simulated, run.is_sideways != 0, matrix);
        places(run, origin, |glyph, pen| {
            outline.start_at(pen);
            bold::outline(font, glyph, &mut outline);
        });
        Ok(outline)
    }
}

pub unsafe fn create(
    run: *const GlyphRun,
    scale: f32,
    matrix: *const [f32; 6],
    origin: (f32, f32),
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let [m11, m12, m21, m22, dx, dy] = matrix.as_ref().copied().unwrap_or(SAME);
        // What the matrix moves is already in pixels.
        let matrix = [m11, m12, m21, m22, dx / scale, dy / scale];
        match outline(&*run, scale, &matrix, origin) {
            Ok(outline) => *target = Analysis::create(&TABLE, outline),
            Err(status) => return status,
        }
    }
    S_OK
}

/// How much of the red, green and blue of each pixel is covered.
pub fn colors(outline: &Outline, [left, top, right, bottom]: [i32; 4]) -> Vec<[f32; 3]> {
    // One more pixel on each side, so that each color takes its neighbors into account: that way
    // the glyph does not come out with colored edges.
    let covered = outline.cover([left - 1, top, right + 1, bottom], 3);
    let width = (right - left) as usize;
    let rows = covered.chunks_exact(width * 3 + 6);
    let pixels = rows.flat_map(|row| {
        (0..width).map(|x| {
            [0, 1, 2].map(|color| {
                let at = x * 3 + color + 2;
                row[at..at + 3].iter().sum::<f32>() / 3.0
            })
        })
    });
    pixels.collect()
}

unsafe extern "system" fn query_analysis(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[ANALYSIS]) }
}

unsafe extern "system" fn bounds(this: u64, kind: u32, target: *mut [i32; 4]) -> i32 {
    unsafe {
        let mut area = Analysis::at(this).data.bounds();
        // When spreading the colors, the pixels at the sides are touched too.
        if kind == THREE && area != [0; 4] {
            area[0] -= 1;
            area[2] += 1;
        }
        *target = area;
    }
    S_OK
}

unsafe extern "system" fn texture(
    this: u64,
    kind: u32,
    area: *const [i32; 4],
    target: *mut u8,
    size: u32,
) -> i32 {
    unsafe {
        let outline = &Analysis::at(this).data;
        let [left, top, right, bottom] = *area;
        if right < left || bottom < top {
            return E_INVALIDARG;
        }
        let across = if kind == THREE { 3 } else { 1 };
        let length = (right - left) as usize * (bottom - top) as usize * across;
        if (size as usize) < length {
            return NO_ROOM;
        }
        if length == 0 {
            return S_OK;
        }
        let target = slice::from_raw_parts_mut(target, length);
        let byte = |covered: f32| (covered * 255.0 + 0.5) as u8;
        if kind != THREE {
            let covered = outline.cover(*area, 1);
            for (byte_at, covered) in target.iter_mut().zip(covered) {
                *byte_at = byte(covered);
            }
            return S_OK;
        }
        let colors = colors(outline, *area);
        for (to, covered) in target.iter_mut().zip(colors.as_flattened()) {
            *to = byte(*covered);
        }
    }
    S_OK
}

/// How much the colors have to be corrected when painting, according to the given settings.
unsafe extern "system" fn blending(
    _: u64,
    parameters: u64,
    gamma: *mut f32,
    contrast: *mut f32,
    color_level: *mut f32,
) -> i32 {
    if parameters == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let values = parameters::values(parameters);
        *gamma = values.gamma;
        *contrast = values.contrast;
        *color_level = values.color;
    }
    S_OK
}
