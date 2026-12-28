//! `IImageList`: una lista de imágenes como objeto. El número de cada lista es también la
//! dirección de su objeto, como en Windows, y quien lo tiene lo usa de las dos formas.

use crate::Bool;
use crate::drag::*;
use crate::images::*;
use crate::native::*;
use crate::object::{Table, guid, query};
use alloc::boxed::Box;
use core::sync::atomic::{AtomicU32, Ordering::AcqRel, Ordering::Relaxed};

const IMAGE_LIST: u128 = 0x46EB5926_582E_4017_9FDF_E8998DAA0950;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

/// Lo que hay en la dirección de una lista.
#[repr(C)]
struct Face {
    table: *const (),
    references: AtomicU32,
}

/// Una dirección nueva para una lista, con una referencia.
pub fn new_handle() -> u64 {
    Box::into_raw(Box::new(Face {
        table: (&raw const TABLE).cast(),
        references: AtomicU32::new(1),
    })) as u64
}

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[IMAGE_LIST]) }
}

unsafe extern "system" fn add_reference(this: u64) -> u32 {
    unsafe { &*(this as *const Face) }
        .references
        .fetch_add(1, Relaxed)
        + 1
}

/// Suelta una referencia a una lista que existe. Con la última desaparecen sus imágenes.
pub unsafe extern "system" fn release(this: u64) -> u32 {
    let face = this as *mut Face;
    let left = unsafe { &*face }.references.fetch_sub(1, AcqRel) - 1;
    if left == 0 {
        forget(this);
        drop(unsafe { Box::from_raw(face) });
    }
    left
}

fn result(done: Bool) -> i32 {
    if done != 0 { S_OK } else { E_FAIL }
}

/// Deja un número, que es -1 si ha fallado.
unsafe fn give(target: *mut i32, number: i32) -> i32 {
    unsafe {
        if !target.is_null() {
            *target = number;
        }
    }
    if number == -1 { E_FAIL } else { S_OK }
}

unsafe extern "system" fn add(this: u64, image: u64, mask: u64, at: *mut i32) -> i32 {
    unsafe { give(at, ImageList_Add(this, image, mask)) }
}

unsafe extern "system" fn replace_icon(this: u64, at: i32, icon: u64, new: *mut i32) -> i32 {
    unsafe { give(new, ImageList_ReplaceIcon(this, at, icon)) }
}

extern "system" fn set_overlay(this: u64, image: i32, overlay: i32) -> i32 {
    result(ImageList_SetOverlayImage(this, image, overlay))
}

extern "system" fn replace(this: u64, at: i32, image: u64, mask: u64) -> i32 {
    result(ImageList_Replace(this, at, image, mask))
}

unsafe extern "system" fn add_masked(this: u64, image: u64, color: u32, at: *mut i32) -> i32 {
    unsafe { give(at, ImageList_AddMasked(this, image, color)) }
}

/// Lo que se dibuja es de esta lista, diga lo que diga la estructura.
unsafe extern "system" fn draw_one(this: u64, asked: *const Drawing) -> i32 {
    match asked.is_null() {
        true => E_INVALIDARG,
        false => result(unsafe { draw_from(this, asked) }),
    }
}

extern "system" fn remove(this: u64, at: i32) -> i32 {
    result(ImageList_Remove(this, at))
}

unsafe extern "system" fn icon(this: u64, at: i32, flags: u32, target: *mut u64) -> i32 {
    let icon = ImageList_GetIcon(this, at, flags);
    unsafe { *target = icon };
    if icon != 0 { S_OK } else { E_FAIL }
}

unsafe extern "system" fn information(this: u64, at: i32, target: *mut ImageInfo) -> i32 {
    result(unsafe { ImageList_GetImageInfo(this, at, target) })
}

extern "system" fn copy(this: u64, to: i32, source: u64, from: i32, flags: u32) -> i32 {
    result(ImageList_Copy(this, to, source, from, flags))
}

/// Da una lista nueva con la interfaz que se pida.
unsafe fn hand_over(list: u64, id: *const u8, target: *mut u64) -> i32 {
    if list == 0 {
        unsafe { *target = 0 };
        return E_FAIL;
    }
    unsafe {
        let status = query_interface(list, id, target);
        release(list);
        status
    }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn merge(
    this: u64,
    at: i32,
    other: u64,
    other_at: i32,
    x: i32,
    y: i32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe { hand_over(ImageList_Merge(this, at, other, other_at, x, y), id, target) }
}

unsafe extern "system" fn duplicate(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { hand_over(ImageList_Duplicate(this), id, target) }
}

unsafe extern "system" fn image_area(this: u64, at: i32, target: *mut Rect) -> i32 {
    result(unsafe { ImageList_GetImageRect(this, at, target) })
}

unsafe extern "system" fn icon_size(this: u64, width: *mut i32, height: *mut i32) -> i32 {
    result(unsafe { ImageList_GetIconSize(this, width, height) })
}

extern "system" fn set_icon_size(this: u64, width: i32, height: i32) -> i32 {
    result(ImageList_SetIconSize(this, width, height))
}

unsafe extern "system" fn image_count(this: u64, target: *mut i32) -> i32 {
    unsafe { *target = ImageList_GetImageCount(this) };
    S_OK
}

extern "system" fn set_image_count(this: u64, count: u32) -> i32 {
    result(ImageList_SetImageCount(this, count))
}

unsafe extern "system" fn set_back(this: u64, color: u32, old: *mut u32) -> i32 {
    let color = ImageList_SetBkColor(this, color);
    unsafe {
        if !old.is_null() {
            *old = color;
        }
    }
    S_OK
}

unsafe extern "system" fn back(this: u64, target: *mut u32) -> i32 {
    unsafe { *target = ImageList_GetBkColor(this) };
    S_OK
}

extern "system" fn begin_drag(this: u64, at: i32, x: i32, y: i32) -> i32 {
    result(ImageList_BeginDrag(this, at, x, y))
}

extern "system" fn end_drag(_: u64) -> i32 {
    ImageList_EndDrag();
    S_OK
}

extern "system" fn drag_enter(_: u64, window: u64, x: i32, y: i32) -> i32 {
    result(ImageList_DragEnter(window, x, y))
}

extern "system" fn drag_leave(_: u64, window: u64) -> i32 {
    result(ImageList_DragLeave(window))
}

extern "system" fn drag_move(_: u64, x: i32, y: i32) -> i32 {
    result(ImageList_DragMove(x, y))
}

extern "system" fn set_drag_image(_: u64, list: u64, at: i32, x: i32, y: i32) -> i32 {
    result(ImageList_SetDragCursorImage(list, at, x, y))
}

extern "system" fn show_drag(_: u64, show: Bool) -> i32 {
    result(ImageList_DragShowNolock(show))
}

unsafe extern "system" fn drag_image(
    _: u64,
    place: *mut Point,
    hot: *mut Point,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let list = ImageList_GetDragImage(place, hot);
        match list {
            0 => E_FAIL,
            list => query_interface(list, id, target),
        }
    }
}

/// `ILIF_ALPHA`: las imágenes llevan su opacidad.
unsafe extern "system" fn image_flags(this: u64, at: i32, target: *mut u32) -> i32 {
    const ALPHA: u32 = 1;
    if !(0..ImageList_GetImageCount(this)).contains(&at) {
        return E_INVALIDARG;
    }
    unsafe { *target = ALPHA };
    S_OK
}

unsafe extern "system" fn overlay(this: u64, overlay: i32, target: *mut i32) -> i32 {
    match overlay_of(this, overlay) {
        Some(image) => {
            unsafe { *target = image };
            if image >= 0 { S_OK } else { S_FALSE }
        }
        None => E_INVALIDARG,
    }
}

static TABLE: Table<32> = Table([
    query_interface as *const (),
    add_reference as *const (),
    release as *const (),
    add as *const (),
    replace_icon as *const (),
    set_overlay as *const (),
    replace as *const (),
    add_masked as *const (),
    draw_one as *const (),
    remove as *const (),
    icon as *const (),
    information as *const (),
    copy as *const (),
    merge as *const (),
    duplicate as *const (),
    image_area as *const (),
    icon_size as *const (),
    set_icon_size as *const (),
    image_count as *const (),
    set_image_count as *const (),
    set_back as *const (),
    back as *const (),
    begin_drag as *const (),
    end_drag as *const (),
    drag_enter as *const (),
    drag_leave as *const (),
    drag_move as *const (),
    set_drag_image as *const (),
    show_drag as *const (),
    drag_image as *const (),
    image_flags as *const (),
    overlay as *const (),
]);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HIMAGELIST_QueryInterface(
    list: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() || size_of_images(list).is_none() {
        return E_INVALIDARG;
    }
    unsafe { query_interface(list, id, target) }
}

/// Una lista vacía, que en Windows se prepara con `IImageList2`. Aquí es de iconos pequeños,
/// y el tamaño se cambia con `SetIconSize`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_CoCreateInstance(
    class: *const u8,
    outer: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const CLASS: u128 = 0x7C476BA2_02B1_48F4_8048_B24619DDC058;
    const NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;
    const NO_AGGREGATION: i32 = 0x8004_0110_u32 as i32;
    const SIDE: i32 = 16;
    const COLORS_AND_MASK: u32 = 0x21;
    if class.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if guid(class) != CLASS {
            return NOT_AVAILABLE;
        }
        if outer != 0 {
            return NO_AGGREGATION;
        }
        hand_over(
            ImageList_Create(SIDE, SIDE, COLORS_AND_MASK, 0, 0),
            id,
            target,
        )
    }
}
