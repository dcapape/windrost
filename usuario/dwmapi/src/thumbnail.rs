//! A window seen inside another one, reduced and always up to date, as in the taskbar. The kernel
//! draws it: the program never gets what is seen in it.

use crate::{E_INVALIDARG, S_OK, request};
use comun::window::{Rect, ThumbnailChange, operation};

/// `DWM_THUMBNAIL_PROPERTIES`.
#[repr(C, packed)]
pub struct Properties {
    which: u32,
    place: Rect,
    part: Rect,
    opacity: u8,
    is_visible: i32,
    only_client: i32,
}

const _: () = assert!(size_of::<Properties>() == 45);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmRegisterThumbnail(
    target: u64,
    source: u64,
    thumbnail: *mut u64,
) -> i32 {
    if thumbnail.is_null() {
        return E_INVALIDARG;
    }
    let mut id = 0u64;
    let asked = [source, &raw mut id as u64, 0, 0];
    let done = request(operation::ADD_THUMBNAIL, target, asked, E_INVALIDARG);
    // SAFETY: the caller guarantees it.
    unsafe { thumbnail.write(id) };
    done
}

#[unsafe(no_mangle)]
pub extern "system" fn DwmUnregisterThumbnail(thumbnail: u64) -> i32 {
    request(
        operation::REMOVE_THUMBNAIL,
        0,
        [thumbnail, 0, 0, 0],
        E_INVALIDARG,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmQueryThumbnailSourceSize(
    thumbnail: u64,
    size: *mut [i32; 2],
) -> i32 {
    if size.is_null() {
        return E_INVALIDARG;
    }
    let mut found = [0i32; 2];
    let asked = [thumbnail, &raw mut found as u64, 0, 0];
    let done = request(operation::THUMBNAIL_SIZE, 0, asked, E_INVALIDARG);
    if done == S_OK {
        // SAFETY: the caller guarantees it.
        unsafe { size.write(found) };
    }
    done
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmUpdateThumbnailProperties(
    thumbnail: u64,
    properties: *const Properties,
) -> i32 {
    if properties.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    let given = unsafe { properties.read_unaligned() };
    let change = ThumbnailChange {
        which: given.which,
        place: given.place,
        part: given.part,
        opacity: given.opacity as u32,
        is_visible: (given.is_visible != 0) as u32,
        only_client: (given.only_client != 0) as u32,
    };
    let asked = [thumbnail, &raw const change as u64, 0, 0];
    request(operation::SET_THUMBNAIL, 0, asked, E_INVALIDARG)
}
