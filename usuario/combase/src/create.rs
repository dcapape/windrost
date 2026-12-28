//! Crear objetos. No hay componentes instalados: solo están los de las DLL de mi-os y los que
//! pone cada programa para sí mismo.

use crate::object::{add_reference, guid, interface, method, release};
use crate::{CO_E_NOTINITIALIZED, E_INVALIDARG, Guid, REGDB_E_CLASSNOTREG, S_OK, state};
use alloc::vec::Vec;
use comun::user::Lock;
use core::ffi::{CStr, c_char};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `IID_IClassFactory`.
const FACTORY: u128 = interface(1);

/// Cada clase y la DLL que la hace, que es la misma que en Windows menos en los gestos.
const CLASSES: [(u128, &CStr); 8] = [
    // Los accesos directos.
    (0x00021401_0000_0000_C000_000000000046, c"shell32.dll"),
    // La imagen de lo que se arrastra.
    (0x4657278A_411B_11D2_839A_00C04FD918D0, c"shell32.dll"),
    // Copiar, mover y borrar archivos.
    (0x3AD05575_8857_4850_9277_11B85BDB8E09, c"shell32.dll"),
    // Los gestos de un panel táctil.
    (0x54E211B6_3650_4F75_8334_FA359598E1C5, c"shell32.dll"),
    // El cuadro de «Abrir con».
    (0xE44E9428_BDBC_4987_A099_40DC8FD255E7, c"shell32.dll"),
    // El explorador que se mete en una ventana.
    (0x71F96385_DDD6_48D3_A0C1_AE06E8B055FB, c"shell32.dll"),
    // Los cuadros de abrir y de guardar.
    (0xDC1C5A9C_E88A_4DDE_A5A1_60F82A20AEF7, c"comdlg32.dll"),
    (0xC0B4E2F3_BA21_4773_8DBA_335EC946EB8B, c"comdlg32.dll"),
];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: u64, name: *const c_char) -> u64;
    fn LoadLibraryA(name: *const c_char) -> u64;
}

/// Las que ha puesto este programa: cuál, su fábrica y con qué número se quita.
static REGISTERED: Lock<Vec<(u128, u64, u32)>> = Lock::new(Vec::new());

/// Pone una clase del programa, para él mismo: otros no pueden pedírsela.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoRegisterClassObject(
    class: *const Guid,
    factory: u64,
    _context: u32,
    _flags: u32,
    cookie: *mut u32,
) -> i32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if class.is_null() || factory == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    if state() == 0 {
        return CO_E_NOTINITIALIZED;
    }
    let number = NEXT.fetch_add(1, Relaxed);
    // SAFETY: lo garantiza quien llama.
    unsafe {
        add_reference(factory);
        REGISTERED
            .lock()
            .push((guid(class.cast()), factory, number));
        *cookie = number;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoRevokeClassObject(cookie: u32) -> i32 {
    let mut classes = REGISTERED.lock();
    let Some(at) = classes.iter().position(|class| class.2 == cookie) else {
        return E_INVALIDARG;
    };
    let (_, factory, _) = classes.remove(at);
    // Puede llamar al programa.
    drop(classes);
    // SAFETY: es la referencia que se guardó.
    unsafe { release(factory) };
    S_OK
}

/// La fábrica de una clase puesta por el programa, con una referencia más.
fn own_factory(wanted: u128) -> Option<u64> {
    let classes = REGISTERED.lock();
    let factory = classes.iter().find(|class| class.0 == wanted)?.1;
    // SAFETY: sigue puesta, así que vive.
    unsafe { add_reference(factory) };
    Some(factory)
}

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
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
        if let Some(factory) = own_factory(wanted) {
            let status = method::<Query>(factory, 0)(factory, id.cast(), object);
            release(factory);
            return status;
        }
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
