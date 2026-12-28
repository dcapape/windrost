//! Just enough to use COM objects: storing them and calling their functions by number.

use super::Result;
use std::ffi::c_void;
use std::ptr;

/// Calls function number `index` of an object, with the type of each parameter.
macro_rules! call {
    ($object:expr, $index:expr, ($($value:expr => $kind:ty),* $(,)?) $(-> $result:ty)?) => {{
        let object: &$crate::com::Object = &$object;
        let method = std::mem::transmute::<
            *const std::ffi::c_void,
            unsafe extern "system" fn(*mut std::ffi::c_void, $($kind),*) $(-> $result)?,
        >(object.method($index));
        method(object.raw(), $($value),*)
    }};
}
pub(crate) use call;

/// An object, which releases itself.
pub struct Object(*mut c_void);

impl Object {
    /// What a function that creates objects returns: a result and a pointer.
    pub unsafe fn create(what: &str, create: impl FnOnce(*mut *mut c_void) -> i32) -> Result<Self> {
        let mut object = ptr::null_mut();
        check(what, create(&mut object))?;
        match object.is_null() {
            true => Err(format!("{what}: no hay objeto").into()),
            false => Ok(Self(object)),
        }
    }

    pub fn raw(&self) -> *mut c_void {
        self.0
    }

    /// The address of one of its functions.
    pub unsafe fn method(&self, index: usize) -> *const c_void {
        unsafe { *(*self.0.cast::<*const *const c_void>()).add(index) }
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: the third function of every object is `Release`.
        unsafe { call!(self, 2, () -> u32) };
    }
}

pub fn check(what: &str, result: i32) -> Result {
    match result {
        0.. => Ok(()),
        _ => Err(format!("{what} da el error {result:#x}").into()),
    }
}
