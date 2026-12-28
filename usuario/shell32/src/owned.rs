//! References to objects that release themselves, and the parts of an object with several
//! interfaces: each one is another object, kept by the main one, that forwards `QueryInterface` to
//! it.

use crate::S_OK;
use crate::object::{Object, add_reference, method, release};

/// An object, or zero, with a reference of ours.
pub struct Owned(pub u64);

impl Owned {
    /// With another reference.
    pub unsafe fn new(object: u64) -> Self {
        if object != 0 {
            unsafe { add_reference(object) };
        }
        Self(object)
    }
}

impl Clone for Owned {
    fn clone(&self) -> Self {
        // SAFETY: the object is still alive because of the existing reference.
        unsafe { Self::new(self.0) }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the reference is ours.
        unsafe { release(self.0) };
    }
}

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;

/// An interface of an object, as it is laid out in memory.
pub fn id_bytes(id: u128) -> [u8; 16] {
    let mut bytes = id.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

/// Another interface of an object, if it has it.
pub unsafe fn ask(object: u64, id: u128) -> Option<Owned> {
    if object == 0 {
        return None;
    }
    let mut found = 0;
    let status = unsafe { method::<Query>(object, 0)(object, id_bytes(id).as_ptr(), &mut found) };
    (status == S_OK && found != 0).then_some(Owned(found))
}

/// A part of another object.
pub type Part = Object<Owned>;

pub unsafe extern "system" fn part_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let whole = Part::at(this).data.0;
        method::<Query>(whole, 0)(whole, id, target)
    }
}
