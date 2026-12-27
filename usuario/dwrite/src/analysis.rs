//! Los píxeles que tapa un tramo de letras (`IDWriteGlyphRunAnalysis`).

use crate::object::{Object, Table, query};
use crate::raster::{Outline, SAME};
use crate::{E_INVALIDARG, NO_ROOM, S_OK, face, factory};
use core::slice;

const ANALYSIS: u128 = 0x7D97DBF7_E085_42D4_81E3_6A883BDED118;

/// `DWRITE_TEXTURE_CLEARTYPE_3x1`: rojo, verde y azul de cada píxel por separado.
const THREE: u32 = 1;

/// `DWRITE_GLYPH_RUN`.
#[repr(C)]
pub struct GlyphRun {
    pub face: u64,
    pub size: f32,
    pub count: u32,
    pub glyphs: *const u16,
    /// Lo que avanza la pluma con cada una. Si es nulo, lo que diga la letra.
    pub advances: *const f32,
    /// Lo que se aparta cada una de la pluma, hacia delante y hacia arriba. Puede ser nulo.
    pub offsets: *const [f32; 2],
    pub is_sideways: i32,
    /// Si es impar, se escribe hacia la izquierda.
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

pub unsafe fn create(
    run: *const GlyphRun,
    scale: f32,
    matrix: *const [f32; 6],
    origin: (f32, f32),
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let run = &*run;
        if run.face == 0 || run.is_sideways != 0 {
            return E_INVALIDARG;
        }
        let font = face::font_of(run.face);
        let [m11, m12, m21, m22, dx, dy] = matrix.as_ref().copied().unwrap_or(SAME);
        let matrix = [m11, m12, m21, m22].map(|part| part * scale);
        let [m11, m12, m21, m22] = matrix;
        let scale = run.size / font.units();
        let mut outline = Outline::new(scale, font.is_simulated, [m11, m12, m21, m22, dx, dy]);
        let mut x = origin.0;
        for at in 0..run.count as usize {
            let glyph = *run.glyphs.add(at);
            let advance = match run.advances.is_null() {
                true => font.advance(glyph) as f32 * scale,
                false => *run.advances.add(at),
            };
            let [along, up] = match run.offsets.is_null() {
                true => [0.0; 2],
                false => *run.offsets.add(at),
            };
            if run.level % 2 == 1 {
                x -= advance;
                outline.add(&font.face, glyph, (x - along, origin.1 - up));
            } else {
                outline.add(&font.face, glyph, (x + along, origin.1 - up));
                x += advance;
            }
        }
        *target = Analysis::create(&TABLE, outline);
    }
    S_OK
}

unsafe extern "system" fn query_analysis(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[ANALYSIS]) }
}

unsafe extern "system" fn bounds(this: u64, kind: u32, target: *mut [i32; 4]) -> i32 {
    unsafe {
        let mut area = Analysis::at(this).data.bounds();
        // Al repartir los colores se tocan también los píxeles de los lados.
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
        // Un píxel más a cada lado, para que cada color cuente a sus vecinos: así la letra
        // no sale con los bordes de colores.
        let covered = outline.cover([left - 1, top, right + 1, bottom], 3);
        let width = (right - left) as usize * 3;
        for (row, covered) in target
            .chunks_exact_mut(width)
            .zip(covered.chunks_exact(width + 6))
        {
            for (at, color) in row.iter_mut().enumerate() {
                let near = &covered[at + 2..at + 5];
                *color = byte(near.iter().sum::<f32>() / 3.0);
            }
        }
    }
    S_OK
}

/// Lo que hay que corregir los colores al pintar: lo normal en Windows.
unsafe extern "system" fn blending(
    _: u64,
    _parameters: u64,
    gamma: *mut f32,
    contrast: *mut f32,
    color_level: *mut f32,
) -> i32 {
    unsafe {
        *gamma = factory::GAMMA;
        *contrast = factory::CONTRAST;
        *color_level = 1.0;
    }
    S_OK
}
