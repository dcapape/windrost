//! Funciones de `shlwapi` y `shell32` que se conocen más por su número que por su nombre:
//! casi todas llaman a un método de un objeto que da el programa.

use crate::items::SHParseDisplayName;
use crate::object::{UNKNOWN, add_reference, guid, method, release};
use crate::text::{MAX_PATH, free, put, units};
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, S_OK};
use alloc::vec::Vec;
use core::ptr;

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;

comun::numbered! {
    ConnectToConnectionPoint: ConnectToConnectionPoint = 168;
    IUnknown_AtomicRelease: IUnknown_AtomicRelease = 169;
    PathCleanupSpec: PathCleanupSpec = 171;
    IUnknown_GetWindow: IUnknown_GetWindow = 172;
    IUnknown_SetSite: IUnknown_SetSite = 174;
    IUnknown_QueryService: IUnknown_QueryService = 176;
    IStream_Read: IStream_Read = 184;
    ILCreateFromPathW: ILCreateFromPathW = 190;
    SHFree: SHFree = 195;
    IStream_Write: IStream_Write = 212;
    IStream_Reset: IStream_Reset = 213;
    IStream_Size: IStream_Size = 214;
    QISearch: QISearch = 219;
    SHCreateShellFolderView: SHCreateShellFolderView = 256;
}

/// Una interfaz de un objeto y a qué distancia de su principio está.
#[repr(C)]
pub struct Offered {
    id: *const u8,
    offset: u32,
}

/// Lo que hace el `QueryInterface` de un objeto que tenga una tabla con las suyas. La
/// primera es también la de `IUnknown`, y la última lleva un nulo.
unsafe extern "system" fn QISearch(
    object: u64,
    mut offered: *const Offered,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: lo garantiza quien llama, aquí y en las demás.
    unsafe {
        *target = 0;
        let wanted = guid(id);
        while !(*offered).id.is_null() {
            if wanted == UNKNOWN || guid((*offered).id) == wanted {
                let found = object + (*offered).offset as u64;
                add_reference(found);
                *target = found;
                return S_OK;
            }
            offered = offered.add(1);
        }
    }
    E_NOINTERFACE
}

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;

/// Otra interfaz de un objeto, que puede ser nulo.
unsafe fn ask(object: u64, id: u128) -> Result<u64, i32> {
    if object == 0 {
        return Err(E_FAIL);
    }
    let (id, mut found) = (id.to_le_bytes(), 0);
    unsafe {
        match method::<Query>(object, 0)(object, id.as_ptr(), &mut found) {
            S_OK => Ok(found),
            status => Err(status),
        }
    }
}

/// Un `GUID` como lo compara `object::guid`.
const fn id(a: u32, b: u16, c: u16, d: [u8; 8]) -> u128 {
    a as u128 | (b as u128) << 32 | (c as u128) << 48 | (u64::from_le_bytes(d) as u128) << 64
}

unsafe extern "system" fn IUnknown_QueryService(
    object: u64,
    service: *const u8,
    wanted: *const u8,
    target: *mut u64,
) -> i32 {
    const PROVIDER: u128 = id(
        0x6D5140C1,
        0x7436,
        0x11CE,
        [0x80, 0x34, 0, 0xAA, 0, 0x60, 9, 0xFA],
    );
    type QueryService = unsafe extern "system" fn(u64, *const u8, *const u8, *mut u64) -> i32;
    unsafe {
        *target = 0;
        match ask(object, PROVIDER) {
            Ok(provider) => {
                let query = method::<QueryService>(provider, 3);
                let status = query(provider, service, wanted, target);
                release(provider);
                status
            }
            Err(status) => status,
        }
    }
}

/// Suelta un objeto y deja su sitio vacío.
unsafe extern "system" fn IUnknown_AtomicRelease(place: *mut u64) {
    unsafe {
        if !place.is_null() {
            release(place.replace(0));
        }
    }
}

unsafe extern "system" fn IUnknown_GetWindow(object: u64, target: *mut u64) -> i32 {
    const OLE_WINDOW: u128 = id(0x114, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    type GetWindow = unsafe extern "system" fn(u64, *mut u64) -> i32;
    unsafe {
        *target = 0;
        match ask(object, OLE_WINDOW) {
            Ok(window) => {
                let status = method::<GetWindow>(window, 3)(window, target);
                release(window);
                status
            }
            Err(status) => status,
        }
    }
}

unsafe extern "system" fn IUnknown_SetSite(object: u64, site: u64) -> i32 {
    const WITH_SITE: u128 = id(
        0xFC4801A3,
        0x2BA9,
        0x11CF,
        [0xA2, 0x29, 0, 0xAA, 0, 0x3D, 0x73, 0x52],
    );
    type SetSite = unsafe extern "system" fn(u64, u64) -> i32;
    unsafe {
        match ask(object, WITH_SITE) {
            Ok(own) => {
                let status = method::<SetSite>(own, 3)(own, site);
                release(own);
                status
            }
            Err(status) => status,
        }
    }
}

/// Se apunta a los avisos de un objeto, o se quita con el número que se le dio.
unsafe extern "system" fn ConnectToConnectionPoint(
    listener: u64,
    events: *const u8,
    connect: i32,
    object: u64,
    cookie: *mut u32,
    target: *mut u64,
) -> i32 {
    const CONTAINER: u128 = id(
        0xB196B284,
        0xBAB4,
        0x101A,
        [0xB6, 0x9C, 0, 0xAA, 0, 0x34, 0x1D, 7],
    );
    type Find = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    type Advise = unsafe extern "system" fn(u64, u64, *mut u32) -> i32;
    type Unadvise = unsafe extern "system" fn(u64, u32) -> i32;
    unsafe {
        if !target.is_null() {
            *target = 0;
        }
        let container = match ask(object, CONTAINER) {
            Ok(container) => container,
            Err(status) => return status,
        };
        let mut point = 0;
        let mut status = method::<Find>(container, 4)(container, events, &mut point);
        release(container);
        if status != S_OK {
            return status;
        }
        status = match connect {
            0 => method::<Unadvise>(point, 6)(point, *cookie),
            _ => method::<Advise>(point, 5)(point, listener, cookie),
        };
        if status == S_OK && !target.is_null() {
            *target = point;
        } else {
            release(point);
        }
        status
    }
}

// --- `IStream` ---

type Transfer = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;

/// Todo o nada.
unsafe fn transfer(stream: u64, which: usize, data: *mut u8, size: u32) -> i32 {
    let mut done = 0;
    unsafe {
        match method::<Transfer>(stream, which)(stream, data, size, &mut done) {
            status if status < 0 => status,
            _ if done == size => S_OK,
            _ => E_FAIL,
        }
    }
}

unsafe extern "system" fn IStream_Read(stream: u64, target: *mut u8, size: u32) -> i32 {
    unsafe { transfer(stream, 3, target, size) }
}

unsafe extern "system" fn IStream_Write(stream: u64, source: *mut u8, size: u32) -> i32 {
    unsafe { transfer(stream, 4, source, size) }
}

unsafe extern "system" fn IStream_Reset(stream: u64) -> i32 {
    type Seek = unsafe extern "system" fn(u64, i64, u32, *mut u64) -> i32;
    unsafe { method::<Seek>(stream, 5)(stream, 0, 0, ptr::null_mut()) }
}

unsafe extern "system" fn IStream_Size(stream: u64, target: *mut u64) -> i32 {
    type Describe = unsafe extern "system" fn(u64, *mut [u64; 10], u32) -> i32;
    const WITHOUT_NAME: u32 = 1;
    // `STATSTG`: el nombre, el tipo y el tamaño.
    let mut found = [0; 10];
    unsafe {
        let status = method::<Describe>(stream, 12)(stream, &mut found, WITHOUT_NAME);
        *target = found[2];
        status
    }
}

/// Los flujos de Windows Runtime no están.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRandomAccessStreamOnFile(
    _path: *const u16,
    _mode: u32,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = 0 };
    E_NOINTERFACE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRandomAccessStreamOverStream(
    _source: u64,
    _options: u32,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = 0 };
    E_NOINTERFACE
}

/// Un `IStream` sobre uno de Windows Runtime, que no hay.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateStreamOverRandomAccessStream(
    _source: u64,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = 0 };
    E_NOINTERFACE
}

// --- De `shell32` ---

/// La lista de una ruta, o nulo. Se suelta con `ILFree`.
unsafe extern "system" fn ILCreateFromPathW(path: *const u16) -> *mut u8 {
    let mut list = ptr::null_mut();
    unsafe { SHParseDisplayName(path, 0, &mut list, 0, ptr::null_mut()) };
    list
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ILCreateFromPathA(path: *const u8) -> *mut u8 {
    if path.is_null() {
        return ptr::null_mut();
    }
    let path = unsafe { core::ffi::CStr::from_ptr(path.cast()) }.to_string_lossy();
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    unsafe { ILCreateFromPathW(path.as_ptr()) }
}

unsafe extern "system" fn SHFree(block: *mut u8) {
    unsafe { free(block) };
}

/// Cambia lo que no puede llevar un nombre de archivo. Dice qué ha hecho.
unsafe extern "system" fn PathCleanupSpec(folder: *const u16, name: *mut u16) -> i32 {
    const REPLACED: u32 = 1;
    const TOO_LONG: u32 = 8;
    const FATAL: u32 = 0x8000_0000;
    const FORBIDDEN: &[u8] = b"\\/:*?\"<>|";
    if name.is_null() {
        return FATAL as i32;
    }
    unsafe {
        let mut text = units(name).to_vec();
        let mut done = 0;
        for unit in &mut text {
            let is_bad = u8::try_from(*unit).is_ok_and(|c| c < b' ' || FORBIDDEN.contains(&c));
            if is_bad {
                (*unit, done) = (b'-' as u16, REPLACED);
            }
        }
        put(name, &text);
        let before = if folder.is_null() {
            0
        } else {
            units(folder).len() + 1
        };
        if before + text.len() >= MAX_PATH {
            done |= TOO_LONG | FATAL;
        }
        done as i32
    }
}

/// El Explorador metido en la ventana de otro programa.
unsafe extern "system" fn SHCreateShellFolderView(_request: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = 0 };
    E_NOTIMPL
}
