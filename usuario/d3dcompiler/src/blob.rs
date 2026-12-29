//! `ID3DBlob`: a piece of memory with a reference count, which is how everything is given.

use crate::object::{self, Object, Table};
use crate::{E_INVALIDARG, S_OK};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// `IID_ID3D10Blob`.
const BLOB: u128 = 0x8BA5FB08_5195_40E2_AC58_0D989C3A0102;

struct Blob(*mut [u8]);

impl Drop for Blob {
    fn drop(&mut self) {
        // SAFETY: it came from a `Box` in `create`.
        drop(unsafe { Box::from_raw(self.0) });
    }
}

static TABLE: Table<5> = Table([
    query as *const (),
    Object::<Blob>::add_reference as *const (),
    Object::<Blob>::release as *const (),
    pointer as *const (),
    size as *const (),
]);

pub fn create(bytes: Vec<u8>) -> u64 {
    Object::create(&TABLE, Blob(Box::into_raw(bytes.into_boxed_slice())))
}

/// Leaves it in `target`, if there is one.
pub unsafe fn give(target: *mut u64, bytes: Vec<u8>) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees the pointer.
    unsafe { *target = create(bytes) };
    S_OK
}

unsafe extern "system" fn query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { object::query(this, id, target, &[BLOB]) }
}

unsafe extern "system" fn pointer(this: u64) -> *mut u8 {
    // SAFETY: only our own objects get here.
    unsafe { Object::<Blob>::at(this) }.data.0.cast()
}

unsafe extern "system" fn size(this: u64) -> usize {
    // SAFETY: only our own objects get here.
    unsafe { Object::<Blob>::at(this) }.data.0.len()
}
