//! The entry point (`ID2D1Factory1`): creates figures and the places to draw on.

use crate::device;
use crate::object::{Object, Table, method, query};
use crate::owned::{Owned, Part, part_query};
use crate::state::{Drawing, new_block};
use crate::stroke::{self, Properties};
use crate::target::{self, Kind};
use crate::types::{
    Ellipse, FACTORY, FACTORY_1, Format, MULTITHREAD, Matrix, NEWER_FACTORIES, Pixels, Rect,
    Rounded, TargetProperties,
};
use crate::{E_INVALIDARG, S_OK, bitmap, effect, error, geometry, hand_over, not_done};

type Factory = Object<()>;

static TABLE: Table<32> = Table([
    query_factory as *const (),
    Factory::add_reference as *const (),
    Factory::release as *const (),
    reload as *const (),
    desktop_dpi as *const (),
    rectangle as *const (),
    rounded as *const (),
    ellipse as *const (),
    group as *const (),
    transformed as *const (),
    path as *const (),
    stroke_style as *const (),
    block as *const (),
    wic_target as *const (),
    window_target as *const (),
    surface_target as *const (),
    device_target as *const (),
    // ID2D1Factory1
    device::from_factory as *const (),
    stroke_style_1 as *const (),
    path as *const (),
    whole_block as *const (),
    metafile as *const (),
    not_done as *const (), // RegisterEffectFromStream
    not_done as *const (),
    unregister as *const (),
    effect::registered as *const (),
    effect::properties as *const (),
    // From ID2D1Factory2 to ID2D1Factory6, which only give a newer device.
    device::from_factory as *const (),
    device::from_factory as *const (),
    device::from_factory as *const (),
    device::from_factory as *const (),
    device::from_factory as *const (),
]);

/// `ID2D1Multithread`: each object has its own lock, so this one is not needed for anything.
static THREADS_TABLE: Table<6> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    is_protected as *const (),
    enter as *const (),
    enter as *const (),
]);

extern "system" fn is_protected(_: u64) -> i32 {
    1
}

extern "system" fn enter(_: u64) {}

/// Gives nothing, and says why.
pub unsafe fn nothing(target: *mut u64, status: i32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    status
}

pub unsafe extern "system" fn create_factory(
    _kind: u32,
    id: *const u8,
    _options: *const u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        if target.is_null() || id.is_null() {
            return E_INVALIDARG;
        }
        hand_over(Factory::create(&TABLE, ()), id, target)
    }
}

unsafe extern "system" fn query_factory(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        if !target.is_null() && crate::object::guid(id) == MULTITHREAD {
            *target = Part::create(&THREADS_TABLE, own(this));
            return S_OK;
        }
        let [a, b, c, d, e] = NEWER_FACTORIES;
        query(this, id, target, &[FACTORY, FACTORY_1, a, b, c, d, e])
    }
}

unsafe fn own(this: u64) -> Owned {
    // SAFETY: the caller has a reference.
    unsafe { Owned::new(this) }
}

extern "system" fn reload(_: u64) -> i32 {
    S_OK
}

unsafe extern "system" fn desktop_dpi(_: u64, x: *mut f32, y: *mut f32) {
    unsafe { (*x, *y) = (96.0, 96.0) };
}

unsafe extern "system" fn rectangle(this: u64, rect: *const Rect, target: *mut u64) -> i32 {
    unsafe { *target = geometry::new_rectangle(&own(this), &*rect) };
    S_OK
}

unsafe extern "system" fn rounded(this: u64, rounded: *const Rounded, target: *mut u64) -> i32 {
    unsafe { *target = geometry::new_rounded(&own(this), &*rounded) };
    S_OK
}

unsafe extern "system" fn ellipse(this: u64, ellipse: *const Ellipse, target: *mut u64) -> i32 {
    unsafe { *target = geometry::new_ellipse(&own(this), &*ellipse) };
    S_OK
}

unsafe extern "system" fn group(
    this: u64,
    mode: u32,
    sources: *const u64,
    count: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let sources = (0..count as usize).map(|at| *sources.add(at));
        let sources: alloc::vec::Vec<u64> = sources.collect();
        if sources.contains(&0) {
            return E_INVALIDARG;
        }
        let sources = sources.into_iter().map(|source| Owned::new(source));
        *target = geometry::new_group(&own(this), mode == 1, sources.collect());
    }
    S_OK
}

unsafe extern "system" fn transformed(
    this: u64,
    source: u64,
    matrix: *const Matrix,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if source == 0 {
            return E_INVALIDARG;
        }
        *target = geometry::new_transformed(&own(this), Owned::new(source), &*matrix);
    }
    S_OK
}

unsafe extern "system" fn path(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = geometry::new_path(&own(this)) };
    S_OK
}

unsafe extern "system" fn stroke_style(
    this: u64,
    properties: *const Properties,
    dashes: *const f32,
    count: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        // It is shorter: the last part is missing.
        let mut whole = stroke::PLAIN.properties;
        let size = core::mem::offset_of!(Properties, scaling);
        core::ptr::copy_nonoverlapping(
            properties.cast::<u8>(),
            (&raw mut whole).cast::<u8>(),
            size,
        );
        stroke::create(own(this), whole, dashes, count, target)
    }
}

unsafe extern "system" fn stroke_style_1(
    this: u64,
    properties: *const Properties,
    dashes: *const f32,
    count: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        stroke::create(own(this), *properties, dashes, count, target)
    }
}

unsafe extern "system" fn block(
    this: u64,
    drawing: *const Drawing,
    params: u64,
    target: *mut u64,
) -> i32 {
    unsafe { *target = new_block(&own(this), drawing, false, params) };
    S_OK
}

unsafe extern "system" fn whole_block(
    this: u64,
    drawing: *const Drawing,
    params: u64,
    target: *mut u64,
) -> i32 {
    unsafe { *target = new_block(&own(this), drawing, true, params) };
    S_OK
}

unsafe extern "system" fn wic_target(
    this: u64,
    bitmap: u64,
    properties: *const TargetProperties,
    target: *mut u64,
) -> i32 {
    type GetSize = unsafe extern "system" fn(u64, *mut u32, *mut u32) -> i32;
    type GetFormat = unsafe extern "system" fn(u64, *mut [u8; 16]) -> i32;
    unsafe {
        *target = 0;
        if bitmap == 0 {
            return E_INVALIDARG;
        }
        let (mut size, mut id) = (Pixels::default(), [0; 16]);
        let status = method::<GetSize>(bitmap, 3)(bitmap, &mut size.width, &mut size.height);
        if status < 0 {
            return status;
        }
        let status = method::<GetFormat>(bitmap, 4)(bitmap, &mut id);
        if status < 0 {
            return status;
        }
        let format = bitmap::wic_format(&id).filter(|format| format.kind == Format::BGRA);
        let Some(format) = format else {
            return error::UNSUPPORTED;
        };
        let given = TargetProperties {
            format,
            ..*properties
        };
        let kind = Kind::Wic(Owned::new(bitmap));
        target::create(&own(this), kind, size, &given, target)
    }
}

/// `D2D1_HWND_RENDER_TARGET_PROPERTIES`.
#[repr(C)]
struct WindowProperties {
    window: u64,
    size: Pixels,
    options: u32,
}

unsafe extern "system" fn window_target(
    this: u64,
    properties: *const TargetProperties,
    window: *const WindowProperties,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let window = &*window;
        if !target::is_window(window.window) {
            return E_INVALIDARG;
        }
        let size = match window.size {
            Pixels {
                width: 0,
                height: 0,
            } => target::inside(window.window),
            size => size,
        };
        let kind = Kind::Window(window.window);
        target::create(&own(this), kind, size, &*properties, target)
    }
}

unsafe extern "system" fn surface_target(
    this: u64,
    surface: u64,
    properties: *const TargetProperties,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let given = &*properties;
        let whole = bitmap::Whole {
            plain: bitmap::Properties {
                format: given.format,
                dpi: given.dpi,
            },
            options: bitmap::TARGET | bitmap::CANNOT_DRAW,
            color: 0,
        };
        let mut bitmap = 0;
        let status = bitmap::from_surface(&own(this), surface, Some(&whole), &mut bitmap);
        if status < 0 {
            return status;
        }
        let bitmap = Owned(bitmap);
        *target = target::on_bitmap(&own(this), bitmap.0, given);
    }
    S_OK
}

unsafe extern "system" fn device_target(
    this: u64,
    properties: *const TargetProperties,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let properties = &*properties;
        // Here the format has to be stated, and only one is valid.
        if properties.format.kind != Format::BGRA || properties.format.alpha == 0 {
            return error::UNSUPPORTED;
        }
        let kind = Kind::Device(None);
        target::create(&own(this), kind, Pixels::default(), properties, target)
    }
}

unsafe extern "system" fn metafile(this: u64, stream: u64, target: *mut u64) -> i32 {
    unsafe { crate::metafile::create(&own(this), stream, target) }
}

extern "system" fn unregister(_: u64, _id: u64) -> i32 {
    error::NOT_REGISTERED
}
