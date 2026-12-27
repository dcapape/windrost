//! Crear objetos. No hay componentes instalados: solo están los de las DLL de mi-os.

use crate::object::{guid, interface, method, release};
use crate::{CO_E_NOTINITIALIZED, E_INVALIDARG, Guid, REGDB_E_CLASSNOTREG, state};
use core::ffi::{CStr, c_char};

/// `IID_IClassFactory`.
const FACTORY: u128 = interface(1);

/// Cada clase y la DLL que la hace, que es la misma que en Windows.
const CLASSES: [(u128, &CStr); 2] = [
    // Los cuadros de abrir y de guardar.
    (0xDC1C5A9C_E88A_4DDE_A5A1_60F82A20AEF7, c"comdlg32.dll"),
    (0xC0B4E2F3_BA21_4773_8DBA_335EC946EB8B, c"comdlg32.dll"),
];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: u64, name: *const c_char) -> u64;
    fn LoadLibraryA(name: *const c_char) -> u64;
}

type GetClass = unsafe extern "system" fn(*const Guid, *const Guid, *mut u64) -> i32;
type Create = unsafe extern "system" fn(u64, u64, *const Guid, *mut u64) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetClassObject(
    class: *const Guid,
    _context: u32,
    _server: u64,
    id: *const Guid,
    object: *mut u64,
) -> i32 {
    if object.is_null() || class.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama; `DllGetClassObject` es la de una DLL de mi-os.
    unsafe {
        *object = 0;
        if state() == 0 {
            return CO_E_NOTINITIALIZED;
        }
        let wanted = guid(class.cast());
        let Some((_, library)) = CLASSES.iter().find(|(known, _)| *known == wanted) else {
            return REGDB_E_CLASSNOTREG;
        };
        let library = LoadLibraryA(library.as_ptr());
        let get = GetProcAddress(library, c"DllGetClassObject".as_ptr());
        if get == 0 {
            return REGDB_E_CLASSNOTREG;
        }
        core::mem::transmute::<u64, GetClass>(get)(class, id, object)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateInstance(
    class: *const Guid,
    outer: u64,
    context: u32,
    id: *const Guid,
    object: *mut u64,
) -> i32 {
    if object.is_null() {
        return E_INVALIDARG;
    }
    let factory_id = Guid {
        first: (FACTORY >> 96) as u32,
        second: 0,
        third: 0,
        rest: (FACTORY as u64).to_be_bytes(),
    };
    // SAFETY: lo garantiza quien llama; la fábrica vive hasta que se suelta.
    unsafe {
        *object = 0;
        let mut factory = 0;
        let status = CoGetClassObject(class, context, 0, &factory_id, &mut factory);
        if status != 0 {
            return status;
        }
        let status = method::<Create>(factory, 3)(factory, outer, id, object);
        release(factory);
        status
    }
}
