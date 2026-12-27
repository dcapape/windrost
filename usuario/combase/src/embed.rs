//! Objetos dentro de documentos y archivos con carpetas dentro (`IStorage`). Ni una cosa ni
//! la otra están: no hay programas registrados que pongan objetos en los documentos de
//! otros, y contesta eso. Sí se puede trabajar con los objetos que haga el propio programa.

use crate::block::Statistics;
use crate::object::{interface, method, release};
use crate::thread::ask;
use crate::{E_INVALIDARG, Guid, REGDB_E_CLASSNOTREG, S_FALSE, S_OK};

const STG_E_UNIMPLEMENTEDFUNCTION: i32 = 0x8003_00FE_u32 as i32;
const STG_E_FILENOTFOUND: i32 = 0x8003_0002_u32 as i32;
const STG_E_READFAULT: i32 = 0x8003_001E_u32 as i32;

/// Las que darían un objeto en su último argumento, que se deja vacío.
macro_rules! no_objects {
    ($status:expr; $($name:ident($($argument:ident),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($argument: u64,)* target: *mut u64) -> i32 {
            if target.is_null() {
                return E_INVALIDARG;
            }
            unsafe { *target = 0 };
            $status
        }
    )* };
}

no_objects! { REGDB_E_CLASSNOTREG;
    OleCreate(_class, _id, _render, _format, _site, _storage);
    OleCreateFromData(_data, _id, _render, _format, _site, _storage);
    OleCreateFromFile(_class, _file, _id, _render, _format, _site, _storage);
    OleCreateLink(_name, _id, _render, _format, _site, _storage);
    OleCreateLinkFromData(_data, _id, _render, _format, _site, _storage);
    OleCreateLinkToFile(_file, _id, _render, _format, _site, _storage);
    OleCreateStaticFromData(_data, _id, _render, _format, _site, _storage);
    OleCreateDefaultHandler(_class, _outer, _id);
    OleLoad(_storage, _id, _site);
    OleRegGetUserType(_class, _form);
}

no_objects! { STG_E_UNIMPLEMENTEDFUNCTION;
    StgCreateDocfile(_name, _mode, _reserved);
    StgCreateDocfileOnILockBytes(_bytes, _mode, _reserved);
    StgOpenStorageOnILockBytes(_bytes, _priority, _mode, _exclude, _reserved);
}

#[unsafe(no_mangle)]
pub extern "system" fn OleRegEnumVerbs(_class: *const Guid, target: *mut u64) -> i32 {
    const OLEOBJ_E_NOVERBS: i32 = 0x8004_0180_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    OLEOBJ_E_NOVERBS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleRegGetMiscStatus(
    _class: *const Guid,
    _aspect: u32,
    target: *mut u32,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = 0 };
    REGDB_E_CLASSNOTREG
}

#[unsafe(no_mangle)]
pub extern "system" fn OleGetIconOfClass(_class: *const Guid, _label: *const u16, _: i32) -> u64 {
    0
}

/// Lo que haya en el portapapeles no se puede poner como objeto.
#[unsafe(no_mangle)]
pub extern "system" fn OleQueryCreateFromData(_data: u64) -> i32 {
    S_FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn OleQueryLinkFromData(_data: u64) -> i32 {
    S_FALSE
}

/// Usar los objetos de una clase como si fueran de otra se apunta en el registro, donde no
/// hay clases.
#[unsafe(no_mangle)]
pub extern "system" fn CoTreatAsClass(_old: *const Guid, _new: *const Guid) -> i32 {
    REGDB_E_CLASSNOTREG
}

// --- `IStorage` ---

/// Si es un archivo de esos, por cómo empieza.
fn is_storage(start: &[u8]) -> i32 {
    match start == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] {
        true => S_OK,
        false => S_FALSE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgIsStorageFile(name: *const u16) -> i32 {
    const READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CloseHandle(handle: u64) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            sharing: u32,
            security: u64,
            how: u32,
            flags: u32,
            template: u64,
        ) -> u64;
        fn ReadFile(file: u64, target: *mut u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    }
    if name.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let file = CreateFileW(name, READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return STG_E_FILENOTFOUND;
        }
        let (mut start, mut done) = ([0; 8], 0);
        let read = ReadFile(file, start.as_mut_ptr(), 8, &mut done, 0);
        CloseHandle(file);
        match read {
            0 => STG_E_READFAULT,
            _ => is_storage(&start[..done as usize]),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgIsStorageILockBytes(bytes: u64) -> i32 {
    type ReadAt = unsafe extern "system" fn(u64, u64, *mut u8, u32, *mut u32) -> i32;
    if bytes == 0 {
        return E_INVALIDARG;
    }
    let (mut start, mut done) = ([0; 8], 0);
    unsafe {
        let read = method::<ReadAt>(bytes, 3);
        match read(bytes, 0, start.as_mut_ptr(), 8, &mut done) {
            S_OK => is_storage(&start[..(done as usize).min(8)]),
            status => status,
        }
    }
}

/// Si no se puede abrir, dice al menos si no está o no es de esos.
unsafe fn cannot_open(name: *const u16) -> i32 {
    const STG_E_FILEALREADYEXISTS: i32 = 0x8003_0050_u32 as i32;
    match unsafe { StgIsStorageFile(name) } {
        S_OK => STG_E_UNIMPLEMENTEDFUNCTION,
        S_FALSE => STG_E_FILEALREADYEXISTS,
        status => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgOpenStorage(
    name: *const u16,
    _priority: u64,
    _mode: u32,
    _exclude: u64,
    _reserved: u32,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        cannot_open(name)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgOpenStorageEx(
    name: *const u16,
    _mode: u32,
    _format: u32,
    _attributes: u32,
    _options: u64,
    _reserved: u64,
    _id: *const Guid,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        cannot_open(name)
    }
}

type GetClass = unsafe extern "system" fn(u64, *mut Guid) -> i32;
type SetClass = unsafe extern "system" fn(u64, *const Guid) -> i32;
type Transfer = unsafe extern "system" fn(u64, *mut Guid, u32, *mut u32) -> i32;
type Stat = unsafe extern "system" fn(u64, *mut Statistics, u32) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteClassStg(storage: u64, class: *const Guid) -> i32 {
    if storage == 0 || class.is_null() {
        return E_INVALIDARG;
    }
    unsafe { method::<SetClass>(storage, 15)(storage, class) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadClassStg(storage: u64, target: *mut [u8; 16]) -> i32 {
    const NO_NAME: u32 = 1;
    if storage == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    let mut found = Statistics::EMPTY;
    unsafe {
        let status = method::<Stat>(storage, 17)(storage, &mut found, NO_NAME);
        *target = found.class;
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteClassStm(stream: u64, class: *const Guid) -> i32 {
    if stream == 0 || class.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let mut class = *class;
        method::<Transfer>(stream, 4)(stream, &mut class, 16, core::ptr::null_mut())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadClassStm(stream: u64, target: *mut Guid) -> i32 {
    if stream == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    let mut done = 0;
    unsafe {
        *target = Guid::from(0);
        let status = method::<Transfer>(stream, 3)(stream, target, 16, &mut done);
        match done {
            16 => S_OK,
            _ if status < 0 => status,
            _ => STG_E_READFAULT,
        }
    }
}

/// Guarda un objeto detrás de su clase.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleSaveToStream(object: u64, stream: u64) -> i32 {
    type Save = unsafe extern "system" fn(u64, u64, i32) -> i32;
    if object == 0 || stream == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let mut class = Guid::from(0);
        let mut status = method::<GetClass>(object, 3)(object, &mut class);
        if status == S_OK {
            status = WriteClassStm(stream, &class);
        }
        if status == S_OK {
            status = method::<Save>(object, 6)(object, stream, 1);
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleLoadFromStream(
    stream: u64,
    id: *const Guid,
    target: *mut u64,
) -> i32 {
    const PERSIST_STREAM: u32 = 0x109;
    const ANYWHERE: u32 = 0x17;
    type Load = unsafe extern "system" fn(u64, u64) -> i32;
    type Query = unsafe extern "system" fn(u64, *const Guid, *mut u64) -> i32;
    if stream == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut class = Guid::from(0);
        let status = ReadClassStm(stream, &mut class);
        if status != S_OK {
            return status;
        }
        let kind = Guid::from(interface(PERSIST_STREAM));
        let mut object = 0;
        let mut status = crate::create::CoCreateInstance(&class, 0, ANYWHERE, &kind, &mut object);
        if status != S_OK {
            return status;
        }
        status = method::<Load>(object, 5)(object, stream);
        if status == S_OK {
            status = method::<Query>(object, 0)(object, id, target);
        }
        release(object);
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleSave(object: u64, storage: u64, same: i32) -> i32 {
    type Save = unsafe extern "system" fn(u64, u64, i32) -> i32;
    if object == 0 || storage == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let mut class = Guid::from(0);
        let mut status = method::<GetClass>(object, 3)(object, &mut class);
        if status == S_OK {
            status = WriteClassStg(storage, &class);
        }
        if status == S_OK {
            status = method::<Save>(object, 6)(object, storage, same);
        }
        status
    }
}

// --- Objetos en marcha ---

/// Llama a `IRunnableObject`, si el objeto la tiene. Si no, está siempre en marcha.
unsafe fn runnable(object: u64, otherwise: i32, call: impl FnOnce(u64) -> i32) -> i32 {
    const RUNNABLE: u32 = 0x126;
    if object == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let mut found = 0;
        if ask(object, interface(RUNNABLE), &mut found) < 0 {
            return otherwise;
        }
        let answer = call(found);
        release(found);
        answer
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleRun(object: u64) -> i32 {
    type Run = unsafe extern "system" fn(u64, u64) -> i32;
    unsafe { runnable(object, S_OK, |object| method::<Run>(object, 4)(object, 0)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleIsRunning(object: u64) -> i32 {
    type IsRunning = unsafe extern "system" fn(u64) -> i32;
    if object == 0 {
        return 0;
    }
    unsafe { runnable(object, 1, |object| method::<IsRunning>(object, 5)(object)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleLockRunning(object: u64, keep: i32, last: i32) -> i32 {
    type LockRunning = unsafe extern "system" fn(u64, i32, i32) -> i32;
    unsafe {
        runnable(object, S_OK, |object| {
            method::<LockRunning>(object, 6)(object, keep, last)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleSetContainedObject(object: u64, contained: i32) -> i32 {
    type SetContained = unsafe extern "system" fn(u64, i32) -> i32;
    unsafe {
        runnable(object, S_OK, |object| {
            method::<SetContained>(object, 7)(object, contained)
        })
    }
}

/// Dibuja un objeto en un rectángulo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleDraw(
    object: u64,
    aspect: u32,
    context: u64,
    place: *const [i32; 4],
) -> i32 {
    const VIEW: u32 = 0x10D;
    const DV_E_NOIVIEWOBJECT: i32 = 0x8004_006D_u32 as i32;
    type Draw = unsafe extern "system" fn(
        u64,
        u32,
        i32,
        u64,
        u64,
        u64,
        u64,
        *const [i32; 4],
        u64,
        u64,
        u64,
    ) -> i32;
    if object == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let mut view = 0;
        if ask(object, interface(VIEW), &mut view) < 0 {
            return DV_E_NOIVIEWOBJECT;
        }
        let draw = method::<Draw>(view, 3);
        let status = draw(view, aspect, -1, 0, 0, 0, context, place, 0, 0, 0);
        release(view);
        status
    }
}

// --- Menús y teclas de un objeto abierto dentro de una ventana ---

#[unsafe(no_mangle)]
pub extern "system" fn OleCreateMenuDescriptor(_menu: u64, _widths: *const i32) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn OleDestroyMenuDescriptor(_descriptor: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn OleSetMenuDescriptor(
    _descriptor: u64,
    _frame: u64,
    _active: u64,
    _place: u64,
    _object: u64,
) -> i32 {
    S_OK
}

/// Ninguna tecla es para él.
#[unsafe(no_mangle)]
pub extern "system" fn OleTranslateAccelerator(_frame: u64, _info: u64, _message: u64) -> i32 {
    S_FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsAccelerator(
    _table: u64,
    _count: i32,
    _message: u64,
    _command: *mut u16,
) -> i32 {
    0
}
