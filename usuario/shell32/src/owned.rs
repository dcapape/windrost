//! Referencias a objetos que se sueltan solas, y las partes de un objeto con varias
//! interfaces: cada una es otro objeto que guarda el principal y le pasa `QueryInterface`.

use crate::S_OK;
use crate::object::{Object, add_reference, method, release};

/// Un objeto, o cero, con una referencia nuestra.
pub struct Owned(pub u64);

impl Owned {
    /// Con otra referencia.
    pub unsafe fn new(object: u64) -> Self {
        if object != 0 {
            unsafe { add_reference(object) };
        }
        Self(object)
    }
}

impl Clone for Owned {
    fn clone(&self) -> Self {
        // SAFETY: el objeto sigue vivo por la referencia que hay.
        unsafe { Self::new(self.0) }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: la referencia es nuestra.
        unsafe { release(self.0) };
    }
}

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;

/// Una interfaz de un objeto, como la lleva escrita la memoria.
pub fn id_bytes(id: u128) -> [u8; 16] {
    let mut bytes = id.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

/// Otra interfaz de un objeto, si la tiene.
pub unsafe fn ask(object: u64, id: u128) -> Option<Owned> {
    if object == 0 {
        return None;
    }
    let mut found = 0;
    let status = unsafe { method::<Query>(object, 0)(object, id_bytes(id).as_ptr(), &mut found) };
    (status == S_OK && found != 0).then_some(Owned(found))
}

/// Una parte de otro objeto.
pub type Part = Object<Owned>;

pub unsafe extern "system" fn part_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let whole = Part::at(this).data.0;
        method::<Query>(whole, 0)(whole, id, target)
    }
}
