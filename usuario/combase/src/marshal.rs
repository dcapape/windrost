//! Pasar un objeto a otro hilo del mismo programa. Todos ven la misma memoria, así que lo
//! que se guarda es el propio objeto, con una referencia más. No hay hilo que haga de
//! intermediario: quien lo recibe lo llama directamente. A otro programa no se puede pasar.

use crate::object::{Object, Table, add_reference, method, query, release};
use crate::{E_INVALIDARG, S_OK};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
/// Leer y escribir de un `IStream` son iguales: datos, tamaño y cuánto se ha hecho.
type Transfer = unsafe extern "system" fn(u64, *mut Packet, u32, *mut u32) -> i32;

/// Lo que se escribe: algo para reconocerlo, el programa que lo hizo y el objeto.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Packet {
    mark: u64,
    process: u64,
    object: u64,
}

const MARK: u64 = u64::from_le_bytes(*b"mi-osCOM");

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoMarshalInterface(
    stream: u64,
    id: *const u8,
    object: u64,
    context: u32,
    _destination: u64,
    _flags: u32,
) -> i32 {
    /// Para otro hilo de este programa.
    const IN_PROCESS: u32 = 3;
    const WRITE: usize = 4;
    if stream == 0 || object == 0 || id.is_null() {
        return E_INVALIDARG;
    }
    if context != IN_PROCESS {
        return E_NOTIMPL;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut own = 0;
        let status = method::<Query>(object, 0)(object, id, &mut own);
        if status != S_OK {
            return status;
        }
        let mut packet = Packet {
            mark: MARK,
            process: GetCurrentProcessId() as u64,
            object: own,
        };
        let (size, mut done) = (size_of::<Packet>() as u32, 0);
        let status = method::<Transfer>(stream, WRITE)(stream, &mut packet, size, &mut done);
        if status != S_OK {
            release(own);
        }
        status
    }
}

/// Saca el objeto guardado, con la referencia que tenía.
unsafe fn take(stream: u64) -> Result<u64, i32> {
    const READ: usize = 3;
    if stream == 0 {
        return Err(E_INVALIDARG);
    }
    let mut packet = Packet::default();
    let (size, mut done) = (size_of::<Packet>() as u32, 0);
    // SAFETY: lo garantiza quien llama.
    let status = unsafe { method::<Transfer>(stream, READ)(stream, &mut packet, size, &mut done) };
    if status < 0 {
        return Err(status);
    }
    // SAFETY: no tiene requisitos.
    let process = unsafe { GetCurrentProcessId() } as u64;
    match done == size && packet.mark == MARK && packet.process == process {
        true => Ok(packet.object),
        false => Err(E_UNEXPECTED),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoUnmarshalInterface(
    stream: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        match take(stream) {
            Ok(object) => {
                let status = method::<Query>(object, 0)(object, id, target);
                release(object);
                status
            }
            Err(status) => status,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoReleaseMarshalData(stream: u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    match unsafe { take(stream) } {
        Ok(object) => {
            // SAFETY: esa referencia ya no la usa nadie.
            unsafe { release(object) };
            S_OK
        }
        Err(status) => status,
    }
}

// --- `IAgileReference` ---

const AGILE_REFERENCE: u128 = 0xC03F6A43_65A4_9818_987E_E0B810D2A6F2;

/// El objeto guardado, que se suelta con la referencia.
struct Kept(u64);

impl Drop for Kept {
    fn drop(&mut self) {
        // SAFETY: esta referencia es suya.
        unsafe { release(self.0) };
    }
}

static TABLE: Table<4> = Table([
    reference_query as *const (),
    Object::<Kept>::add_reference as *const (),
    Object::<Kept>::release as *const (),
    reference_resolve as *const (),
]);

unsafe extern "system" fn reference_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[AGILE_REFERENCE]) }
}

unsafe extern "system" fn reference_resolve(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let object = Object::<Kept>::at(this).data.0;
        method::<Query>(object, 0)(object, id, target)
    }
}

/// Una referencia a un objeto que puede usar cualquier hilo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetAgileReference(
    _options: i32,
    _id: *const u8,
    object: u64,
    target: *mut u64,
) -> i32 {
    if object == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        add_reference(object);
        *target = Object::create(&TABLE, Kept(object));
    }
    S_OK
}
