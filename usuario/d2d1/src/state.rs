//! The drawing state, saved so as to return to it (`ID2D1DrawingStateBlock`), and the layer
//! (`ID2D1Layer`), which keeps nothing here: the memory is provided by whoever draws.

use crate::give;
use crate::object::{Object, Table, query};
use crate::owned::Owned;
use crate::types::{LAYER, Matrix, RESOURCE, SAME, STATE, STATE_1, Size};
use comun::user::Lock;

/// `D2D1_DRAWING_STATE_DESCRIPTION1`. The old one ends at the matrix.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Drawing {
    /// 0 if the edges are smoothed, and 1 if not.
    pub is_rough: u32,
    pub text_mode: u32,
    pub tags: [u64; 2],
    pub matrix: Matrix,
    /// `D2D1_PRIMITIVE_BLEND`.
    pub blend: u32,
    /// 0 if the program talks in units, and 1 if in pixels.
    pub in_pixels: u32,
}

/// What the old description takes up.
const SHORT: usize = core::mem::offset_of!(Drawing, blend);

pub const USUAL: Drawing = Drawing {
    is_rough: 0,
    text_mode: 0,
    tags: [0; 2],
    matrix: SAME,
    blend: 0,
    in_pixels: 0,
};

pub type Block = Object<(Owned, Lock<(Drawing, Owned)>)>;

static TABLE: Table<10> = Table([
    query_block as *const (),
    Block::add_reference as *const (),
    Block::release as *const (),
    factory as *const (),
    description as *const (),
    set_description as *const (),
    set_params as *const (),
    params as *const (),
    whole_description as *const (),
    set_whole_description as *const (),
]);

/// Copies a description, whole or one of the old ones.
unsafe fn copy(from: *const Drawing, to: *mut Drawing, size: usize) {
    // SAFETY: the caller guarantees it.
    unsafe { core::ptr::copy_nonoverlapping(from.cast::<u8>(), to.cast::<u8>(), size) }
}

pub unsafe fn new_block(
    factory: &Owned,
    given: *const Drawing,
    is_whole: bool,
    params: u64,
) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut drawing = USUAL;
        if !given.is_null() {
            let size = if is_whole {
                size_of::<Drawing>()
            } else {
                SHORT
            };
            copy(given, &mut drawing, size);
        }
        let state = Lock::new((drawing, Owned::new(params)));
        Block::create(&TABLE, (factory.clone(), state))
    }
}

unsafe extern "system" fn query_block(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, STATE, STATE_1]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Block::at(this).data.0, target) }
}

unsafe extern "system" fn description(this: u64, target: *mut Drawing) {
    unsafe { copy(&Block::at(this).data.1.lock().0, target, SHORT) }
}

unsafe extern "system" fn whole_description(this: u64, target: *mut Drawing) {
    unsafe { *target = Block::at(this).data.1.lock().0 }
}

unsafe extern "system" fn set_description(this: u64, drawing: *const Drawing) {
    unsafe { copy(drawing, &mut Block::at(this).data.1.lock().0, SHORT) }
}

unsafe extern "system" fn set_whole_description(this: u64, drawing: *const Drawing) {
    unsafe { Block::at(this).data.1.lock().0 = *drawing }
}

unsafe extern "system" fn set_params(this: u64, params: u64) {
    unsafe { Block::at(this).data.1.lock().1 = Owned::new(params) }
}

unsafe extern "system" fn params(this: u64, target: *mut u64) {
    unsafe { give(&Block::at(this).data.1.lock().1, target) }
}

type Layer = Object<(Owned, Size)>;

static LAYER_TABLE: Table<5> = Table([
    query_layer as *const (),
    Layer::add_reference as *const (),
    Layer::release as *const (),
    layer_factory as *const (),
    layer_size as *const (),
]);

pub fn new_layer(factory: &Owned, size: Size) -> u64 {
    Layer::create(&LAYER_TABLE, (factory.clone(), size))
}

unsafe extern "system" fn query_layer(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, LAYER]) }
}

unsafe extern "system" fn layer_factory(this: u64, target: *mut u64) {
    unsafe { give(&Layer::at(this).data.0, target) }
}

unsafe extern "system" fn layer_size(this: u64, target: *mut Size) -> *mut Size {
    unsafe { *target = Layer::at(this).data.1 };
    target
}
