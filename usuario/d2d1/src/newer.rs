//! What the newer contexts have in addition (`ID2D1DeviceContext2` to `ID2D1DeviceContext5`): ink,
//! gradient meshes, image sources, sprite batches, texts with their palette and SVG drawings.

use crate::context;
use crate::factory::nothing;
use crate::object::{Object, Table, query};
use crate::owned::Owned;
use crate::paint::{Figure, Op};
use crate::svg;
use crate::target::{own_factory, state, take};
use crate::types::{Area, Color, Matrix, Point, RESOURCE, Rect, SAME, multiplied};
use crate::{
    E_INVALIDARG, S_OK, brush, device, extend, give, ink, lookup, not_done, patches, source, text,
};
use alloc::vec::Vec;
use comun::user::Lock;

pub static TABLE: Table<119> = extend(
    context::TABLE.0,
    [
        // ID2D1DeviceContext2
        ink::create as *const (),
        ink::create_style as *const (),
        patches::create as *const (),
        source::from_wic as *const (),
        lookup::create as *const (),
        source::from_surfaces as *const (),
        mesh_bounds as *const (),
        draw_ink as *const (),
        draw_mesh as *const (),
        draw_metafile as *const (),
        source::turn as *const (),
        // ID2D1DeviceContext3
        create_batch as *const (),
        draw_batch as *const (),
        // ID2D1DeviceContext4
        create_style as *const (),
        draw_text as *const (),
        draw_layout as *const (),
        // No font gives glyphs with those formats.
        ignored as *const (),
        ignored as *const (),
        not_done as *const (),
        not_done as *const (),
        // ID2D1DeviceContext5
        svg::create as *const (),
        svg::draw as *const (),
        colors_from_space as *const (),
        simple_colors as *const (),
    ],
);

extern "system" fn ignored() {}

// --- Ink, gradient meshes and metafiles ---

unsafe extern "system" fn draw_ink(this: u64, ink: u64, brush: u64, style: u64) {
    unsafe {
        let figure = Figure::Ink(Owned::new(ink), Owned::new(style));
        take(this, Op::Fill(figure, Owned::new(brush), Owned(0)));
    }
}

unsafe extern "system" fn draw_mesh(this: u64, mesh: u64) {
    unsafe { take(this, Op::Gradients(Owned::new(mesh))) }
}

unsafe extern "system" fn mesh_bounds(this: u64, mesh: u64, target: *mut Rect) -> i32 {
    unsafe {
        let Some(patches) = patches::of(mesh) else {
            return E_INVALIDARG;
        };
        *target = patches::bounds(patches, &state(this).drawing.matrix);
    }
    S_OK
}

unsafe extern "system" fn draw_metafile(
    this: u64,
    file: u64,
    area: *const Rect,
    part: *const Rect,
) {
    unsafe {
        let op = Op::Metafile {
            file: Owned::new(file),
            at: None,
            area: area.as_ref().copied(),
            part: part.as_ref().copied(),
        };
        take(this, op);
    }
}

// --- Colors ---

unsafe extern "system" fn colors_from_space(this: u64, space: u32, target: *mut u64) -> i32 {
    /// The last `DXGI_COLOR_SPACE_TYPE`.
    const LAST: u32 = 24;
    unsafe {
        if space > LAST {
            return nothing(target, E_INVALIDARG);
        }
        *target = device::colors_from_space(own_factory(this), space);
    }
    S_OK
}

unsafe extern "system" fn simple_colors(
    this: u64,
    given: *const device::Simple,
    target: *mut u64,
) -> i32 {
    unsafe {
        match given.as_ref() {
            Some(given) => *target = device::simple_colors(own_factory(this), *given),
            None => return nothing(target, E_INVALIDARG),
        }
    }
    S_OK
}

// --- Sprite batches ---

/// A piece of an image, and where it is put.
#[derive(Clone, Copy)]
struct Sprite {
    area: Rect,
    /// In pixels. If there is none, it is the whole image.
    part: Option<Area>,
    color: Color,
    matrix: Matrix,
}

const WHITE: Color = [1.0; 4];

impl Default for Sprite {
    fn default() -> Self {
        Self {
            area: Rect::default(),
            part: None,
            color: WHITE,
            matrix: SAME,
        }
    }
}

type Batch = Object<(Owned, Lock<Vec<Sprite>>)>;

const BATCH: u128 = 0x4DC583BF_3A10_438A_8722_E9765224F1F1;

static BATCH_TABLE: Table<9> = Table([
    query_batch as *const (),
    Batch::add_reference as *const (),
    Batch::release as *const (),
    batch_factory as *const (),
    add as *const (),
    set as *const (),
    get as *const (),
    count as *const (),
    clear as *const (),
]);

unsafe extern "system" fn create_batch(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let data = (own_factory(this).clone(), Lock::new(Vec::new()));
        *target = Batch::create(&BATCH_TABLE, data);
    }
    S_OK
}

unsafe extern "system" fn query_batch(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, BATCH]) }
}

unsafe extern "system" fn batch_factory(this: u64, target: *mut u64) {
    unsafe { give(&Batch::at(this).data.0, target) }
}

/// Element number `index` of a list whose elements are `stride` bytes apart.
unsafe fn at<T: Copy>(list: *const T, stride: u32, index: usize) -> Option<T> {
    // SAFETY: the caller guarantees it.
    (!list.is_null()).then(|| unsafe { list.byte_add(stride as usize * index).read_unaligned() })
}

unsafe extern "system" fn add(
    this: u64,
    count: u32,
    areas: *const Rect,
    parts: *const Area,
    colors: *const Color,
    matrices: *const Matrix,
    area_stride: u32,
    part_stride: u32,
    color_stride: u32,
    matrix_stride: u32,
) -> i32 {
    if areas.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let mut all = Batch::at(this).data.1.lock();
        for index in 0..count as usize {
            let usual = Sprite::default();
            all.push(Sprite {
                area: at(areas, area_stride, index).unwrap_or_default(),
                part: at(parts, part_stride, index),
                color: at(colors, color_stride, index).unwrap_or(usual.color),
                matrix: at(matrices, matrix_stride, index).unwrap_or(usual.matrix),
            });
        }
    }
    S_OK
}

/// What is not given stays as it was.
unsafe extern "system" fn set(
    this: u64,
    start: u32,
    count: u32,
    areas: *const Rect,
    parts: *const Area,
    colors: *const Color,
    matrices: *const Matrix,
    area_stride: u32,
    part_stride: u32,
    color_stride: u32,
    matrix_stride: u32,
) -> i32 {
    unsafe {
        let mut all = Batch::at(this).data.1.lock();
        let (start, count) = (start as usize, count as usize);
        let Some(wanted) = all.get_mut(start..start.saturating_add(count)) else {
            return E_INVALIDARG;
        };
        for (index, sprite) in wanted.iter_mut().enumerate() {
            sprite.area = at(areas, area_stride, index).unwrap_or(sprite.area);
            sprite.part = at(parts, part_stride, index).or(sprite.part);
            sprite.color = at(colors, color_stride, index).unwrap_or(sprite.color);
            sprite.matrix = at(matrices, matrix_stride, index).unwrap_or(sprite.matrix);
        }
    }
    S_OK
}

unsafe extern "system" fn get(
    this: u64,
    start: u32,
    count: u32,
    areas: *mut Rect,
    parts: *mut Area,
    colors: *mut Color,
    matrices: *mut Matrix,
) -> i32 {
    unsafe {
        let all = Batch::at(this).data.1.lock();
        let (start, count) = (start as usize, count as usize);
        let Some(wanted) = all.get(start..start.saturating_add(count)) else {
            return E_INVALIDARG;
        };
        let whole = Area {
            left: 0,
            top: 0,
            right: u32::MAX,
            bottom: u32::MAX,
        };
        for (index, sprite) in wanted.iter().enumerate() {
            if !areas.is_null() {
                *areas.add(index) = sprite.area;
            }
            if !parts.is_null() {
                *parts.add(index) = sprite.part.unwrap_or(whole);
            }
            if !colors.is_null() {
                *colors.add(index) = sprite.color;
            }
            if !matrices.is_null() {
                *matrices.add(index) = sprite.matrix;
            }
        }
    }
    S_OK
}

unsafe extern "system" fn count(this: u64) -> u32 {
    unsafe { Batch::at(this) }.data.1.lock().len() as u32
}

unsafe extern "system" fn clear(this: u64) {
    unsafe { Batch::at(this) }.data.1.lock().clear();
}

/// With a color, the image only says where it is painted: it is what glyphs are drawn with, which
/// are white.
unsafe extern "system" fn draw_batch(
    this: u64,
    batch: u64,
    start: u32,
    count: u32,
    bitmap: u64,
    how: u32,
    _options: u32,
) {
    if batch == 0 || bitmap == 0 {
        return;
    }
    unsafe {
        let all = Batch::at(batch).data.1.lock().clone();
        let before = state(this).drawing.matrix;
        let wanted = all.iter().skip(start as usize).take(count as usize);
        let dpi = crate::bitmap::Bitmap::at(bitmap).data.dpi;
        for sprite in wanted {
            state(this).drawing.matrix = multiplied(&sprite.matrix, &before);
            // Images are measured in units.
            let part = sprite.part.filter(|part| part.right != u32::MAX);
            let part = part.map(|part| Rect {
                left: part.left as f32 * 96.0 / dpi[0],
                top: part.top as f32 * 96.0 / dpi[1],
                right: part.right as f32 * 96.0 / dpi[0],
                bottom: part.bottom as f32 * 96.0 / dpi[1],
            });
            let [red, green, blue, opacity] = sprite.color;
            let op = if [red, green, blue] == [1.0; 3] {
                Op::Bitmap {
                    bitmap: Owned::new(bitmap),
                    area: Some(sprite.area),
                    opacity,
                    how,
                    part,
                    lean: None,
                }
            } else {
                let brush = brush::new_solid(own_factory(this), sprite.color, core::ptr::null());
                Op::Mask(Owned::new(bitmap), Owned(brush), Some(sprite.area), part)
            };
            take(this, op);
        }
        state(this).drawing.matrix = before;
    }
}

// --- Texts ---

unsafe extern "system" fn draw_text(
    this: u64,
    content: *const u16,
    length: u32,
    format: u64,
    area: *const Rect,
    brush: u64,
    _style: u64,
    _palette: u32,
    options: u32,
    measuring: u32,
) {
    unsafe {
        text::draw_text(
            this, content, length, format, area, brush, options, measuring,
        )
    }
}

unsafe extern "system" fn draw_layout(
    this: u64,
    origin: Point,
    layout: u64,
    brush: u64,
    _style: u64,
    _palette: u32,
    options: u32,
) {
    unsafe { text::draw_layout(this, origin, layout, brush, options) }
}

/// What the SVG glyphs that do not say it are painted with (`ID2D1SvgGlyphStyle`).
#[derive(Clone)]
struct Look {
    fill: Owned,
    stroke: Owned,
    width: f32,
    dashes: Vec<f32>,
    offset: f32,
}

type Style = Object<(Owned, Lock<Look>)>;

const STYLE: u128 = 0xAF671749_D241_4DB8_8E41_DCC2E5C1A438;

static STYLE_TABLE: Table<9> = Table([
    query_style as *const (),
    Style::add_reference as *const (),
    Style::release as *const (),
    style_factory as *const (),
    set_fill as *const (),
    fill as *const (),
    set_stroke as *const (),
    dash_count as *const (),
    stroke as *const (),
]);

unsafe extern "system" fn create_style(this: u64, target: *mut u64) -> i32 {
    let look = Look {
        fill: Owned(0),
        stroke: Owned(0),
        width: 1.0,
        dashes: Vec::new(),
        offset: 0.0,
    };
    unsafe {
        let data = (own_factory(this).clone(), Lock::new(look));
        *target = Style::create(&STYLE_TABLE, data);
    }
    S_OK
}

unsafe extern "system" fn query_style(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, STYLE]) }
}

unsafe extern "system" fn style_factory(this: u64, target: *mut u64) {
    unsafe { give(&Style::at(this).data.0, target) }
}

unsafe extern "system" fn set_fill(this: u64, brush: u64) -> i32 {
    unsafe { Style::at(this).data.1.lock().fill = Owned::new(brush) };
    S_OK
}

unsafe extern "system" fn fill(this: u64, target: *mut u64) {
    unsafe { give(&Style::at(this).data.1.lock().fill, target) }
}

unsafe extern "system" fn set_stroke(
    this: u64,
    brush: u64,
    width: f32,
    dashes: *const f32,
    count: u32,
    offset: f32,
) -> i32 {
    if dashes.is_null() && count != 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let mut look = Style::at(this).data.1.lock();
        look.dashes = match count {
            0 => Vec::new(),
            _ => core::slice::from_raw_parts(dashes, count as usize).to_vec(),
        };
        look.stroke = Owned::new(brush);
        (look.width, look.offset) = (width, offset);
    }
    S_OK
}

unsafe extern "system" fn dash_count(this: u64) -> u32 {
    unsafe { Style::at(this) }.data.1.lock().dashes.len() as u32
}

unsafe extern "system" fn stroke(
    this: u64,
    brush: *mut u64,
    width: *mut f32,
    dashes: *mut f32,
    count: u32,
    offset: *mut f32,
) {
    unsafe {
        let look = Style::at(this).data.1.lock().clone();
        give(&look.stroke, brush);
        if !width.is_null() {
            *width = look.width;
        }
        if !offset.is_null() {
            *offset = look.offset;
        }
        if !dashes.is_null() {
            let count = look.dashes.len().min(count as usize);
            core::ptr::copy_nonoverlapping(look.dashes.as_ptr(), dashes, count);
        }
    }
}
