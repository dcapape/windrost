//! Image sources (`ID2D1ImageSource`): images that come from somewhere else and are drawn whole,
//! without looking at their dots per inch. Here they are read as soon as they are created.

use crate::bitmap::{self, Bitmap, Properties, Whole};
use crate::error::{UNSUPPORTED, UNSUPPORTED_OPERATION};
use crate::factory::nothing;
use crate::object::{Object, Table, guid, method, query};
use crate::owned::Owned;
use crate::target::own_factory;
use crate::types::{
    Area, Format, IMAGE, IMAGE_SOURCE, IMAGE_SOURCE_FROM_WIC, Pixels, RESOURCE,
    TRANSFORMED_IMAGE_SOURCE,
};
use crate::{E_INVALIDARG, E_NOTIMPL, S_OK, give};
use alloc::vec::Vec;

struct Data {
    factory: Owned,
    bitmap: Owned,
    /// Where it came from, if it is kept.
    origin: Owned,
    options: u32,
}

type Source = Object<Data>;

/// `D2D1_IMAGE_SOURCE_LOADING_OPTIONS`.
const RELEASES_ORIGIN: u32 = 1;
const CACHES_ON_DEMAND: u32 = 2;

static FROM_WIC: Table<9> = Table([
    query_from_wic as *const (),
    Source::add_reference as *const (),
    Source::release as *const (),
    factory as *const (),
    offer as *const (),
    reclaim as *const (),
    ensure as *const (),
    ensure as *const (),
    origin as *const (),
]);

static FROM_SURFACE: Table<6> = Table([
    query_from_surface as *const (),
    Source::add_reference as *const (),
    Source::release as *const (),
    factory as *const (),
    offer as *const (),
    reclaim as *const (),
]);

/// `D2D1_TRANSFORMED_IMAGE_SOURCE_PROPERTIES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Turn {
    orientation: u32,
    scale: [f32; 2],
    how: u32,
    options: u32,
}

/// The factory, the bitmap already turned, where it came from and how it was asked for.
type Turned = Object<(Owned, Owned, Owned, Turn)>;

static TURNED: Table<6> = Table([
    query_turned as *const (),
    Turned::add_reference as *const (),
    Turned::release as *const (),
    turned_factory as *const (),
    turned_source as *const (),
    turned_properties as *const (),
]);

/// The bitmap of one of these objects.
pub unsafe fn bitmap_of<'a>(object: u64) -> Option<&'a bitmap::Data> {
    // SAFETY: the caller guarantees it, and the object keeps its bitmap.
    unsafe {
        let bitmap = if Source::is(object, &FROM_WIC) || Source::is(object, &FROM_SURFACE) {
            &Source::at(object).data.bitmap
        } else if Turned::is(object, &TURNED) {
            &Turned::at(object).data.1
        } else {
            return None;
        };
        Some(&Bitmap::at(bitmap.0).data)
    }
}

fn plain(kind: u32, alpha: u32) -> Whole {
    Whole::from(Properties {
        format: Format { kind, alpha },
        dpi: [96.0; 2],
    })
}

/// The pixels of an `IWICBitmapSource` whose opacity has not been multiplied yet.
unsafe fn load_straight(factory: &Owned, source: u64, given: &Whole, target: *mut u64) -> i32 {
    type GetSize = unsafe extern "system" fn(u64, *mut u32, *mut u32) -> i32;
    type Copy = unsafe extern "system" fn(u64, u64, u32, u32, *mut u8) -> i32;
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut size = Pixels::default();
        let status = method::<GetSize>(source, 3)(source, &mut size.width, &mut size.height);
        if status < 0 {
            return status;
        }
        if size.width > bitmap::MOST || size.height > bitmap::MOST {
            return UNSUPPORTED;
        }
        let pitch = size.width * 4;
        let mut data = alloc::vec![0_u8; pitch as usize * size.height as usize];
        let bytes = data.len() as u32;
        let status = method::<Copy>(source, 7)(source, 0, pitch, bytes, data.as_mut_ptr());
        if status < 0 {
            return status;
        }
        if given.plain.format.alpha == Format::PREMULTIPLIED {
            for [blue, green, red, alpha] in data.as_chunks_mut::<4>().0 {
                for part in [blue, green, red] {
                    *part = ((*part as u32 * *alpha as u32 + 127) / 255) as u8;
                }
            }
        }
        bitmap::create(factory, size, data.as_ptr(), pitch, given, target)
    }
}

pub unsafe extern "system" fn from_wic(
    this: u64,
    source: u64,
    options: u32,
    alpha: u32,
    target: *mut u64,
) -> i32 {
    /// `GUID_WICPixelFormat32bppBGRA`.
    const STRAIGHT: u128 = 0x6FDDC324_4E03_4BFE_B185_3D77768DC90F;
    type GetFormat = unsafe extern "system" fn(u64, *mut [u8; 16]) -> i32;
    unsafe {
        if source == 0 || options > RELEASES_ORIGIN | CACHES_ON_DEMAND {
            return nothing(target, E_INVALIDARG);
        }
        let mut id = [0; 16];
        let status = method::<GetFormat>(source, 4)(source, &mut id);
        if status < 0 {
            return nothing(target, status);
        }
        let factory = own_factory(this);
        let mut made = 0;
        let status = if guid(id.as_ptr()) == STRAIGHT {
            match alpha {
                Format::PREMULTIPLIED | Format::IGNORED => {
                    load_straight(factory, source, &plain(Format::BGRA, alpha), &mut made)
                }
                _ => UNSUPPORTED,
            }
        } else {
            bitmap::from_wic(factory, source, Some(&plain(0, alpha)), &mut made)
        };
        if status < 0 {
            return nothing(target, status);
        }
        let is_kept = options & RELEASES_ORIGIN == 0;
        let data = Data {
            factory: factory.clone(),
            bitmap: Owned(made),
            origin: Owned::new(if is_kept { source } else { 0 }),
            options,
        };
        *target = Source::create(&FROM_WIC, data);
    }
    S_OK
}

/// Only with a single surface: those with several have video colors.
pub unsafe extern "system" fn from_surfaces(
    this: u64,
    surfaces: *const u64,
    count: u32,
    _colors: u32,
    options: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        if surfaces.is_null() || count == 0 || options > 1 {
            return nothing(target, E_INVALIDARG);
        }
        if count > 1 {
            return nothing(target, E_NOTIMPL);
        }
        let factory = own_factory(this);
        let (mut made, given) = (0, plain(0, 0));
        let status = bitmap::from_surface(factory, *surfaces, Some(&given), &mut made);
        if status < 0 {
            return nothing(target, status);
        }
        let data = Data {
            factory: factory.clone(),
            bitmap: Owned(made),
            origin: Owned(0),
            options: 0,
        };
        *target = Source::create(&FROM_SURFACE, data);
    }
    S_OK
}

unsafe extern "system" fn query_from_wic(this: u64, id: *const u8, target: *mut u64) -> i32 {
    let own = [RESOURCE, IMAGE, IMAGE_SOURCE, IMAGE_SOURCE_FROM_WIC];
    unsafe { query(this, id, target, &own) }
}

unsafe extern "system" fn query_from_surface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, IMAGE, IMAGE_SOURCE]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Source::at(this).data.factory, target) }
}

/// The memory is never taken away.
extern "system" fn offer(_: u64) -> i32 {
    S_OK
}

unsafe extern "system" fn reclaim(_: u64, was_lost: *mut u32) -> i32 {
    if !was_lost.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *was_lost = 0 };
    }
    S_OK
}

/// `EnsureCached` and `TrimCache`: everything is always there.
unsafe extern "system" fn ensure(this: u64, _area: *const Area) -> i32 {
    match unsafe { Source::at(this) }.data.options & CACHES_ON_DEMAND {
        0 => UNSUPPORTED_OPERATION,
        _ => S_OK,
    }
}

unsafe extern "system" fn origin(this: u64, target: *mut u64) {
    unsafe { give(&Source::at(this).data.origin, target) }
}

// --- Turned ---

/// Which pixel of the image goes in each place (`D2D1_ORIENTATION`, which are those of Exif).
fn place(orientation: u32, (x, y): (usize, usize), (width, height): (usize, usize)) -> usize {
    let (right, down) = (width - 1, height - 1);
    let (x, y) = match orientation {
        2 => (right - x, y),
        3 => (right - x, down - y),
        4 => (x, down - y),
        5 => (y, x),
        6 => (right - y, x),
        7 => (right - y, down - x),
        8 => (y, down - x),
        _ => (x, y),
    };
    y * width + x
}

pub unsafe extern "system" fn turn(
    this: u64,
    source: u64,
    given: *const Turn,
    target: *mut u64,
) -> i32 {
    unsafe {
        let (Some(own), Some(&given)) = (bitmap_of(source), given.as_ref()) else {
            return nothing(target, E_INVALIDARG);
        };
        own.refresh();
        let factory = own_factory(this);
        let is_lying = matches!(given.orientation, 5..=8);
        let size = match is_lying {
            true => Pixels {
                width: own.size.height,
                height: own.size.width,
            },
            false => own.size,
        };
        let made = match bitmap::empty(size) {
            Ok(made) => made,
            Err(status) => return nothing(target, status),
        };
        // With one that does not exist, nothing is seen.
        if matches!(given.orientation, 1..=8) && size.width != 0 && size.height != 0 {
            let pixels = own.pixels.lock();
            let pixels: Vec<[u8; 4]> = pixels.data().as_chunks::<4>().0.to_vec();
            let whole = (own.size.width as usize, own.size.height as usize);
            let mut made = made.lock();
            let targets = made.data_mut().as_chunks_mut::<4>().0.iter_mut();
            for (at, target) in targets.enumerate() {
                let (x, y) = (at % size.width as usize, at / size.width as usize);
                *target = pixels[place(given.orientation, (x, y), whole)];
            }
        }
        // Being larger is the same as having fewer dots per inch.
        let dpi = [0, 1].map(|at| own.dpi[at] / given.scale[at].max(1e-3));
        let format = Format {
            kind: Format::BGRA,
            alpha: Format::PREMULTIPLIED,
        };
        let bitmap = Owned(bitmap::wrap(factory, made, size, format, dpi));
        let data = (factory.clone(), bitmap, Owned::new(source), given);
        *target = Turned::create(&TURNED, data);
    }
    S_OK
}

unsafe extern "system" fn query_turned(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        query(
            this,
            id,
            target,
            &[RESOURCE, IMAGE, TRANSFORMED_IMAGE_SOURCE],
        )
    }
}

unsafe extern "system" fn turned_factory(this: u64, target: *mut u64) {
    unsafe { give(&Turned::at(this).data.0, target) }
}

unsafe extern "system" fn turned_source(this: u64, target: *mut u64) {
    unsafe { give(&Turned::at(this).data.2, target) }
}

unsafe extern "system" fn turned_properties(this: u64, target: *mut Turn) {
    unsafe { *target = Turned::at(this).data.3 }
}
