//! What device contexts have in addition (`ID2D1DeviceContext1`): they are told where to draw, and
//! what is drawn can be a list or the output of an effect.

use crate::bitmap::{self, Whole};
use crate::brush::{self, BitmapProperties, ImageProperties, Mixing, Stop};
use crate::factory::nothing;
use crate::image::{Image, Scene};
use crate::object::{Object, Table, method, query};
use crate::owned::Owned;
use crate::paint::{Figure, Op, around};
use crate::shape::Shape;
use crate::target::{COMMON, Kind, Target, own_factory, push_layer, state, take};
use crate::types::{BrushProperties, Pixels, Point, REALIZATION, RESOURCE, Rect};
use crate::{
    E_INVALIDARG, S_OK, blocks, device, effect, extend, formats, geometry, give, list, stroke, text,
};
use alloc::vec::Vec;

pub static TABLE: Table<95> = extend(
    COMMON,
    [
        create_bitmap as *const (),
        create_from_wic as *const (),
        create_colors as *const (),
        colors_from_file as *const (),
        colors_from_wic as *const (),
        create_from_surface as *const (),
        effect::create as *const (),
        create_stops as *const (),
        create_image_brush as *const (),
        create_bitmap_brush as *const (),
        create_list as *const (),
        is_format as *const (),
        is_precision as *const (),
        local_bounds as *const (),
        world_bounds as *const (),
        glyph_bounds as *const (),
        device as *const (),
        set_target as *const (),
        target as *const (),
        set_controls as *const (),
        controls as *const (),
        set_blend as *const (),
        blend as *const (),
        set_unit as *const (),
        unit as *const (),
        text::draw_described as *const (),
        draw_image as *const (),
        draw_metafile as *const (),
        draw_bitmap as *const (),
        push_layer as *const (),
        invalidate as *const (),
        invalid_count as *const (),
        invalid as *const (),
        required as *const (),
        fill_opacity_mask as *const (),
        // ID2D1DeviceContext1
        fill_realization as *const (),
        stroke_realization as *const (),
        draw_realization as *const (),
    ],
);

// --- What is created ---

unsafe extern "system" fn create_bitmap(
    this: u64,
    size: Pixels,
    data: *const u8,
    pitch: u32,
    given: *const Whole,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        match given.as_ref() {
            Some(given) => bitmap::create(own_factory(this), size, data, pitch, given, target),
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn create_from_wic(
    this: u64,
    source: u64,
    given: *const Whole,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if source == 0 {
            return E_INVALIDARG;
        }
        bitmap::from_wic(own_factory(this), source, given.as_ref(), target)
    }
}

unsafe extern "system" fn create_colors(
    this: u64,
    space: u32,
    profile: *const u8,
    size: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        // With a known one no profile is given, and with a custom one it is required.
        if space > 2 || (space == 0) != (!profile.is_null() && size != 0) {
            return E_INVALIDARG;
        }
        let profile = match space {
            0 => core::slice::from_raw_parts(profile, size as usize).to_vec(),
            _ => Vec::new(),
        };
        *target = device::new_colors(own_factory(this), space, profile);
    }
    S_OK
}

unsafe extern "system" fn colors_from_file(this: u64, name: *const u16, target: *mut u64) -> i32 {
    unsafe {
        if name.is_null() {
            return nothing(target, E_INVALIDARG);
        }
        match read_file(name) {
            Ok(profile) if profile.is_empty() => nothing(target, E_INVALIDARG),
            Ok(profile) => {
                *target = device::new_colors(own_factory(this), 0, profile);
                S_OK
            }
            Err(status) => nothing(target, status),
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: u64,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut u64) -> i32;
    fn ReadFile(file: u64, target: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn CloseHandle(file: u64) -> i32;
    fn GetLastError() -> u32;
}

/// A whole file, which must not be large.
unsafe fn read_file(name: *const u16) -> Result<Vec<u8>, i32> {
    const GENERIC_READ: u32 = 1 << 31;
    const SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    const NO_FILE: u64 = u64::MAX;
    const MOST: u64 = 1 << 26;
    // SAFETY: the caller guarantees the name, and the rest is ours.
    unsafe {
        let failure = || (GetLastError() & 0xFFFF | 0x8007_0000) as i32;
        let file = CreateFileW(name, GENERIC_READ, SHARE_READ, 0, OPEN_EXISTING, 0, 0);
        if file == NO_FILE {
            return Err(failure());
        }
        let (mut size, mut count, mut data) = (0, 0, Vec::new());
        let mut is_read = GetFileSizeEx(file, &mut size) != 0;
        if is_read {
            data.resize(size.min(MOST) as usize, 0);
            is_read = ReadFile(file, data.as_mut_ptr(), data.len() as u32, &mut count, 0) != 0;
        }
        let status = failure();
        CloseHandle(file);
        data.truncate(count as usize);
        if is_read { Ok(data) } else { Err(status) }
    }
}

/// Those of an `IWICColorContext`: the profile, or the Exif number that says it is sRGB.
unsafe extern "system" fn colors_from_wic(this: u64, source: u64, target: *mut u64) -> i32 {
    type GetProfile = unsafe extern "system" fn(u64, u32, *mut u8, *mut u32) -> i32;
    const PROFILE: usize = 7;
    unsafe {
        *target = 0;
        if source == 0 {
            return E_INVALIDARG;
        }
        let (read, mut size) = (method::<GetProfile>(source, PROFILE), 0);
        let mut profile = Vec::new();
        if read(source, 0, core::ptr::null_mut(), &mut size) >= 0 && size != 0 {
            profile = alloc::vec![0; size as usize];
            let status = read(source, size, profile.as_mut_ptr(), &mut size);
            if status < 0 {
                return status;
            }
        }
        let space = if profile.is_empty() { 1 } else { 0 };
        *target = device::new_colors(own_factory(this), space, profile);
    }
    S_OK
}

unsafe extern "system" fn create_from_surface(
    this: u64,
    surface: u64,
    given: *const Whole,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        bitmap::from_surface(own_factory(this), surface, given.as_ref(), target)
    }
}

unsafe extern "system" fn create_stops(
    this: u64,
    stops: *const Stop,
    count: u32,
    before: u32,
    after: u32,
    precision: u32,
    extend: u32,
    is_multiplied: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let known = 1..=2;
        if !known.contains(&before) || !known.contains(&after) || precision == 0 || precision > 5 {
            return E_INVALIDARG;
        }
        let mixing = Mixing {
            by_light: 0,
            before,
            after,
            precision,
            is_multiplied,
        };
        brush::new_stops(own_factory(this), stops, count, mixing, extend, target)
    }
}

unsafe extern "system" fn create_image_brush(
    this: u64,
    image: u64,
    own: *const ImageProperties,
    properties: *const BrushProperties,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let Some(own) = own.as_ref() else {
            return E_INVALIDARG;
        };
        let image = Owned::new(image);
        *target = brush::new_image(own_factory(this), image, own, properties);
    }
    S_OK
}

unsafe extern "system" fn create_bitmap_brush(
    this: u64,
    bitmap: u64,
    own: *const BitmapProperties,
    properties: *const BrushProperties,
    target: *mut u64,
) -> i32 {
    unsafe {
        let bitmap = Owned::new(bitmap);
        *target = brush::new_bitmap(own_factory(this), bitmap, own.as_ref(), properties);
    }
    S_OK
}

unsafe extern "system" fn create_list(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = list::new(own_factory(this)) };
    S_OK
}

extern "system" fn is_format(_: u64, kind: u32) -> i32 {
    (formats::size_of(kind).is_some() || blocks::size_of(kind).is_some()) as i32
}

/// `D2D1_BUFFER_PRECISION`, without the one that says nothing.
extern "system" fn is_precision(_: u64, precision: u32) -> i32 {
    matches!(precision, 1..=5) as i32
}

// --- What things take up ---

unsafe extern "system" fn local_bounds(this: u64, image: u64, target: *mut Rect) -> i32 {
    unsafe {
        let scale = state(this).scale();
        let Some(image) = Image::of(image) else {
            return E_INVALIDARG;
        };
        match image.bounds(&Scene::new(scale)) {
            // What never ends in an effect reaches as far as pixels fit.
            Ok(bounds) if matches!(image, Image::Effect(_)) => {
                const FAR: f32 = 2_147_483_648.0;
                let [x, y] = scale.map(|scale| FAR / scale);
                *target = Rect {
                    left: bounds.left.max(-x),
                    top: bounds.top.max(-y),
                    right: bounds.right.min(x),
                    bottom: bounds.bottom.min(y),
                };
            }
            Ok(bounds) => *target = bounds,
            Err(status) => return status,
        }
    }
    S_OK
}

unsafe extern "system" fn world_bounds(this: u64, image: u64, target: *mut Rect) -> i32 {
    unsafe {
        let mut own = Rect::default();
        let status = local_bounds(this, image, &mut own);
        if status < 0 {
            return status;
        }
        *target = match state(this).drawing.matrix {
            // Without touching what never ends.
            crate::types::SAME => own,
            matrix => around(&own, &matrix),
        };
    }
    S_OK
}

unsafe extern "system" fn glyph_bounds(
    this: u64,
    origin: Point,
    run: *const text::GlyphRun,
    measuring: u32,
    target: *mut Rect,
) -> i32 {
    unsafe {
        let Some(run) = run.as_ref().and_then(|run| text::Run::new(run, measuring)) else {
            return E_INVALIDARG;
        };
        let own = run.outline().and_then(|shape: Shape| shape.bounds());
        let own = own.unwrap_or_default().moved(origin.x, origin.y);
        *target = around(&own, &state(this).drawing.matrix);
    }
    S_OK
}

// --- Where and how to draw ---

unsafe extern "system" fn device(this: u64, target: *mut u64) {
    unsafe {
        let own = &Target::at(this).data;
        match own.device.0 {
            // Those that did not come from any give one for making more contexts.
            0 => *target = device::new(&own.factory, Owned(0)),
            _ => give(&own.device, target),
        }
    }
}

unsafe extern "system" fn set_target(this: u64, image: u64) {
    unsafe { state(this).bind(image) }
}

unsafe extern "system" fn target(this: u64, target: *mut u64) {
    unsafe {
        let state = state(this);
        *target = match &state.kind {
            Kind::Bound(bound) => {
                give(bound, target);
                return;
            }
            _ => bitmap::wrap(
                own_factory(this),
                state.pixels.clone(),
                state.size,
                state.format,
                state.dpi,
            ),
        };
    }
}

unsafe extern "system" fn set_controls(this: u64, controls: *const [u32; 3]) {
    unsafe { state(this).controls = *controls }
}

unsafe extern "system" fn controls(this: u64, target: *mut [u32; 3]) {
    unsafe { *target = state(this).controls }
}

unsafe extern "system" fn set_blend(this: u64, blend: u32) {
    unsafe { state(this).drawing.blend = blend }
}

unsafe extern "system" fn blend(this: u64) -> u32 {
    unsafe { state(this).drawing.blend }
}

unsafe extern "system" fn set_unit(this: u64, unit: u32) {
    unsafe { state(this).drawing.in_pixels = unit }
}

unsafe extern "system" fn unit(this: u64) -> u32 {
    unsafe { state(this).drawing.in_pixels }
}

// --- Dibujar ---

unsafe extern "system" fn draw_image(
    this: u64,
    image: u64,
    at: *const Point,
    part: *const Rect,
    how: u32,
    mode: u32,
) {
    unsafe {
        let op = Op::Image {
            image: Owned::new(image),
            at: at.as_ref().copied(),
            part: part.as_ref().copied(),
            how,
            mode,
        };
        take(this, op);
    }
}

unsafe extern "system" fn draw_metafile(this: u64, file: u64, at: *const Point) {
    unsafe {
        let op = Op::Metafile {
            file: Owned::new(file),
            at: at.as_ref().copied(),
            area: None,
            part: None,
        };
        take(this, op);
    }
}

unsafe extern "system" fn draw_bitmap(
    this: u64,
    bitmap: u64,
    area: *const Rect,
    opacity: f32,
    how: u32,
    part: *const Rect,
    lean: *const [f32; 16],
) {
    unsafe {
        let op = Op::Bitmap {
            bitmap: Owned::new(bitmap),
            area: area.as_ref().copied(),
            opacity,
            how,
            part: part.as_ref().copied(),
            lean: lean.as_ref().copied(),
        };
        take(this, op);
    }
}

unsafe extern "system" fn fill_opacity_mask(
    this: u64,
    mask: u64,
    brush: u64,
    area: *const Rect,
    part: *const Rect,
) {
    unsafe {
        let (area, part) = (area.as_ref().copied(), part.as_ref().copied());
        let op = Op::Mask(Owned::new(mask), Owned::new(brush), area, part);
        take(this, op);
    }
}

// --- What has to be redrawn: always everything, because nothing is kept ---

extern "system" fn invalidate(_: u64, _effect: u64, _input: u32, _area: u64) -> i32 {
    S_OK
}

unsafe extern "system" fn invalid_count(_: u64, _effect: u64, target: *mut u32) -> i32 {
    unsafe { *target = 0 };
    S_OK
}

extern "system" fn invalid(_: u64, _effect: u64, _target: u64, count: u32) -> i32 {
    if count == 0 { S_OK } else { E_INVALIDARG }
}

/// `D2D1_EFFECT_INPUT_DESCRIPTION`.
#[repr(C)]
struct Input {
    effect: u64,
    index: u32,
    area: Rect,
}

/// What is needed of each input: what it takes up.
unsafe extern "system" fn required(
    this: u64,
    _effect: u64,
    _area: *const Rect,
    inputs: *const Input,
    target: *mut Rect,
    count: u32,
) -> i32 {
    unsafe {
        let scene = Scene::new(state(this).scale());
        for at in 0..count as usize {
            let input = &*inputs.add(at);
            let bounds = effect::input_bounds(input.effect, input.index, &scene);
            match bounds {
                Ok(bounds) => *target.add(at) = bounds.within(&input.area),
                Err(status) => return status,
            }
        }
    }
    S_OK
}

// --- Prepared figures (`ID2D1GeometryRealization`) ---

/// The factory and the figure, already with its width if it is an outline.
type Realization = Object<(Owned, Figure)>;

static REALIZATION_TABLE: Table<4> = Table([
    query_realization as *const (),
    Realization::add_reference as *const (),
    Realization::release as *const (),
    realization_factory as *const (),
]);

unsafe extern "system" fn query_realization(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, REALIZATION]) }
}

unsafe extern "system" fn realization_factory(this: u64, target: *mut u64) {
    unsafe { give(&Realization::at(this).data.0, target) }
}

unsafe fn realized(this: u64, shape: Result<Shape, i32>, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        match shape {
            Ok(shape) => {
                let factory = own_factory(this);
                let figure = Figure::Geometry(Owned(geometry::from_shape(factory, shape)));
                *target = Realization::create(&REALIZATION_TABLE, (factory.clone(), figure));
                S_OK
            }
            Err(status) => status,
        }
    }
}

unsafe extern "system" fn fill_realization(
    this: u64,
    geometry: u64,
    _tolerance: f32,
    target: *mut u64,
) -> i32 {
    unsafe { realized(this, geometry::shape(geometry), target) }
}

unsafe extern "system" fn stroke_realization(
    this: u64,
    geometry: u64,
    tolerance: f32,
    width: f32,
    style: u64,
    target: *mut u64,
) -> i32 {
    unsafe {
        let style = stroke::of(style);
        let scale = 0.25 / tolerance.max(0.001);
        let shape = geometry::shape(geometry).map(|shape| shape.widened(width, style, scale));
        realized(this, shape, target)
    }
}

unsafe extern "system" fn draw_realization(this: u64, realization: u64, brush: u64) {
    unsafe {
        if Realization::is(realization, &REALIZATION_TABLE) {
            let figure = Realization::at(realization).data.1.clone();
            take(this, Op::Fill(figure, Owned::new(brush), Owned(0)));
        }
    }
}
