//! Lo justo para usar objetos COM: guardarlos y llamar a sus funciones por su número.

use super::Result;
use std::ffi::c_void;
use std::ptr;

/// Llama a la función número `index` de un objeto, con el tipo de cada parámetro.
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

/// Un objeto, que se suelta solo.
pub struct Object(*mut c_void);

impl Object {
    /// Lo que devuelve una función que crea objetos: un resultado y un puntero.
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

    /// La dirección de una de sus funciones.
    pub unsafe fn method(&self, index: usize) -> *const c_void {
        unsafe { *(*self.0.cast::<*const *const c_void>()).add(index) }
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: la tercera función de todos los objetos es `Release`.
        unsafe { call!(self, 2, () -> u32) };
    }
}

pub fn check(what: &str, result: i32) -> Result {
    match result {
        0.. => Ok(()),
        _ => Err(format!("{what} da el error {result:#x}").into()),
    }
}
