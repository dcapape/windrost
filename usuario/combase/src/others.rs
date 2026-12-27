//! Lo que casi ningún programa llega a usar: objetos de otros equipos, versiones, tipos de
//! documento guardados dentro de un archivo (MS-OLEDS) y las funciones de intermediarios
//! entre programas, que aquí no hay.

use crate::create::{CoCreateInstance, CoGetClassObject};
use crate::object::{method, release};
use crate::{
    CoTaskMemAlloc, E_INVALIDARG, Guid, REGDB_E_CLASSNOTREG, S_FALSE, S_OK, lazy::lazy,
    moniker::text,
};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FreeLibrary(module: u64) -> i32;
    fn LoadLibraryExW(name: *const u16, file: u64, flags: u32) -> u64;
}

/// Las de los errores son de `oleaut32`.
mod errors {
    crate::lazy::lazy! { c"oleaut32.dll":
        fn CreateErrorInfo(target: *mut u64) -> i32;
        fn SetErrorInfo(reserved: u32, error: u64) -> i32;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateErrorInfo(target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { errors::CreateErrorInfo(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetErrorInfo(reserved: u32, error: u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { errors::SetErrorInfo(reserved, error) }
}

/// `MULTI_QI`: una interfaz que se pide de un objeto.
#[repr(C)]
pub struct Asked {
    id: *const Guid,
    object: u64,
    status: i32,
}

type Query = unsafe extern "system" fn(u64, *const Guid, *mut u64) -> i32;

/// Varias interfaces de una vez. En otro equipo no se crea nada.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateInstanceEx(
    class: *const Guid,
    outer: u64,
    context: u32,
    server: *const u64,
    count: u32,
    asked: *mut Asked,
) -> i32 {
    const SERVER_UNAVAILABLE: i32 = 0x8007_06BA_u32 as i32;
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    const NOT_ALL: i32 = 0x0008_0012;
    if count == 0 || asked.is_null() {
        return E_INVALIDARG;
    }
    let unknown = Guid::from(crate::object::UNKNOWN);
    // SAFETY: lo garantiza quien llama. El nombre del equipo va en el octavo byte.
    unsafe {
        let asked = core::slice::from_raw_parts_mut(asked, count as usize);
        let mut object = 0;
        let status = match server.as_ref() {
            Some(server) if *ptr::from_ref(server).add(1) != 0 => SERVER_UNAVAILABLE,
            _ => CoCreateInstance(class, outer, context, &unknown, &mut object),
        };
        if status != S_OK {
            for one in asked {
                (one.object, one.status) = (0, status);
            }
            return status;
        }
        let mut found = 0;
        for one in asked.iter_mut() {
            one.object = 0;
            one.status = method::<Query>(object, 0)(object, one.id, &mut one.object);
            found += (one.status == S_OK) as u32;
        }
        release(object);
        match found {
            0 => E_NOINTERFACE,
            found if found == count => S_OK,
            _ => NOT_ALL,
        }
    }
}

/// Solo las clases del propio sistema y del programa, como en cualquier otro caso.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateInstanceFromApp(
    class: *const Guid,
    outer: u64,
    context: u32,
    server: *const u64,
    count: u32,
    asked: *mut Asked,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { CoCreateInstanceEx(class, outer, context, server, count, asked) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoLoadLibrary(name: *const u16, _free: i32) -> u64 {
    /// Lo que necesite se busca también en su carpeta.
    const FROM_ITS_FOLDER: u32 = 8;
    // SAFETY: lo garantiza quien llama.
    unsafe { LoadLibraryExW(name, 0, FROM_ITS_FOLDER) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoFreeLibrary(module: u64) {
    // SAFETY: lo garantiza quien llama.
    unsafe { FreeLibrary(module) };
}

#[unsafe(no_mangle)]
pub extern "system" fn CoFreeUnusedLibrariesEx(_ms: u32, _reserved: u32) {}

/// La versión de la biblioteca de OLE, que no cambia desde hace mucho: 23.639.
const VERSION: u32 = 23 << 16 | 639;

#[unsafe(no_mangle)]
pub extern "system" fn CoBuildVersion() -> u32 {
    VERSION
}

#[unsafe(no_mangle)]
pub extern "system" fn OleBuildVersion() -> u32 {
    VERSION
}

// --- Clases ---

/// Ninguna tiene nombre.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProgIDFromCLSID(class: *const Guid, target: *mut u64) -> i32 {
    if class.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    REGDB_E_CLASSNOTREG
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CLSIDFromProgIDEx(name: *const u16, target: *mut Guid) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::class::CLSIDFromProgID(name, target) }
}

/// La misma: ninguna hace de otra.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetTreatAsClass(old: *const Guid, new: *mut Guid) -> i32 {
    if old.is_null() || new.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *new = *old };
    S_FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn CoIsOle1Class(_class: u64) -> i32 {
    0
}

/// Quién entiende los mensajes de una interfaz entre programas. Se acepta, y no hace falta.
#[unsafe(no_mangle)]
pub extern "system" fn CoRegisterPSClsid(_interface: u64, _class: u64) -> i32 {
    S_OK
}

/// Con qué programa se abre un archivo guardado por otro.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassFile(_name: *const u16, target: *mut Guid) -> i32 {
    const BAD_EXTENSION: i32 = 0x8004_01E6_u32 as i32;
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = Guid::from(0) };
    BAD_EXTENSION
}

/// Nadie está atendiendo una llamada de otro programa.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetCallContext(_id: u64, target: *mut u64) -> i32 {
    const CALL_COMPLETE: i32 = 0x8001_0117_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    CALL_COMPLETE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetCallerTID(target: *mut u32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetInterceptor(_: u64, _: u64, _: u64, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// Dejar que otro cree los objetos de un proceso: no hay quien los pida desde fuera.
#[unsafe(no_mangle)]
pub extern "system" fn CoRegisterSurrogate(_object: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoRegisterActivationFilter(_filter: u64) -> i32 {
    S_OK
}

/// La fábrica de una clase, y con ella el objeto. Vale para `CreateClassMoniker`.
pub unsafe fn factory(class: &Guid, id: *const u8, target: *mut u64) -> i32 {
    const ANYWHERE: u32 = 0x15;
    // SAFETY: lo garantiza quien llama.
    unsafe { CoGetClassObject(class, ANYWHERE, 0, id.cast(), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoWaitForMultipleObjects(
    flags: u32,
    ms: u32,
    count: u32,
    handles: *const u64,
    index: *mut u32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::apartment::CoWaitForMultipleHandles(flags, ms, count, handles, index) }
}

// --- Documentos guardados dentro de otros ---

type OpenStream = unsafe extern "system" fn(u64, *const u16, u64, u32, u32, *mut u64) -> i32;
type CreateStream = unsafe extern "system" fn(u64, *const u16, u32, u32, u32, *mut u64) -> i32;
type Transfer = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;

const EXCLUSIVE: u32 = 0x10;
const READ_FAULT: i32 = 0x8003_001E_u32 as i32;

/// Una de las partes de un documento, entera.
unsafe fn read_part(storage: u64, name: &str) -> Result<Vec<u8>, i32> {
    /// Con esto sobra para las que se leen aquí.
    const LARGEST: usize = 0x1_0000;
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut stream = 0;
        let open = method::<OpenStream>(storage, 4);
        let status = open(storage, name.as_ptr(), 0, EXCLUSIVE, 0, &mut stream);
        if status < 0 {
            return Err(status);
        }
        let mut data = alloc::vec![0; LARGEST];
        let mut done = 0;
        let size = LARGEST as u32;
        let status = method::<Transfer>(stream, 3)(stream, data.as_mut_ptr(), size, &mut done);
        release(stream);
        if status < 0 {
            return Err(status);
        }
        data.truncate(done as usize);
        Ok(data)
    }
}

unsafe fn write_part(storage: u64, name: &str, mut data: Vec<u8>) -> i32 {
    /// Nueva aunque ya estuviera, y para escribir.
    const MODE: u32 = 0x1000 | EXCLUSIVE | 1;
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut stream = 0;
        let create = method::<CreateStream>(storage, 3);
        let status = create(storage, name.as_ptr(), MODE, 0, 0, &mut stream);
        if status < 0 {
            return status;
        }
        let mut done = 0;
        let size = data.len() as u32;
        let status = method::<Transfer>(stream, 4)(stream, data.as_mut_ptr(), size, &mut done);
        release(stream);
        status.min(S_OK)
    }
}

const DESCRIPTION: &str = "\u{1}CompObj";
/// Lo que separa los textos de un byte de los de dos.
const WIDE_MARK: u32 = 0x71B2_39F4;

lazy! { c"user32.dll":
    fn GetClipboardFormatNameW(format: u32, target: *mut u16, size: i32) -> i32;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
}

/// Cómo se llama el tipo del documento y en qué formato está.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteFmtUserTypeStg(
    storage: u64,
    format: u16,
    name: *const u16,
) -> i32 {
    /// Los que pone cada programa empiezan aquí.
    const FIRST_NAMED: u16 = 0xC000;
    const STANDARD: u32 = u32::MAX;
    type Status = unsafe extern "system" fn(u64, *mut [u64; 10], u32) -> i32;
    if storage == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let name = String::from_utf16_lossy(&text(name));
        let mut own = [0u16; 256];
        let length = match format >= FIRST_NAMED {
            true => GetClipboardFormatNameW(format as u32, own.as_mut_ptr(), own.len() as i32),
            false => 0,
        };
        let own = String::from_utf16_lossy(&own[..length.max(0) as usize]);
        // `STATSTG`: la clase va casi al final.
        let mut status = [0u64; 10];
        const WITHOUT_NAME: u32 = 1;
        method::<Status>(storage, 17)(storage, &mut status, WITHOUT_NAME);
        let mut data = Vec::new();
        for number in [0xFFFE_0001u32, 0xA03, STANDARD] {
            data.extend(number.to_le_bytes());
        }
        data.extend(status[7..9].iter().flat_map(|part| part.to_ne_bytes()));
        for is_wide in [false, true] {
            let encode = |text: &str| -> (u32, Vec<u8>) {
                let text = alloc::format!("{text}\0");
                match is_wide {
                    false => (text.len() as u32, text.into_bytes()),
                    true => {
                        let units: Vec<u16> = text.encode_utf16().collect();
                        let bytes = units.iter().flat_map(|unit| unit.to_le_bytes());
                        (units.len() as u32, bytes.collect())
                    }
                }
            };
            if is_wide {
                data.extend(WIDE_MARK.to_le_bytes());
            }
            let mut add = |(count, bytes): (u32, Vec<u8>)| {
                data.extend(count.to_le_bytes());
                data.extend(bytes);
            };
            add(encode(&name));
            match (format, own.is_empty()) {
                (0, _) => add((0, Vec::new())),
                (_, false) => add(encode(&own)),
                _ => add((STANDARD, (format as u32).to_le_bytes().to_vec())),
            }
            // El nombre con el que se crea, que aquí no se sabe.
            add((0, Vec::new()));
        }
        write_part(storage, DESCRIPTION, data)
    }
}

struct Pieces<'a>(&'a [u8]);

impl<'a> Pieces<'a> {
    fn take(&mut self, size: usize) -> Option<&'a [u8]> {
        let (piece, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;
        Some(piece)
    }

    fn number(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    /// Un texto, con su tamaño delante y su nulo detrás.
    fn text(&mut self, is_wide: bool) -> Option<String> {
        let count = self.number()? as usize;
        self.text_of(count, is_wide)
    }

    fn text_of(&mut self, count: usize, is_wide: bool) -> Option<String> {
        let text = match is_wide {
            false => String::from_utf8_lossy(self.take(count)?).into_owned(),
            true => {
                let units = self.take(count.checked_mul(2)?)?.as_chunks().0.iter();
                let units: Vec<u16> = units.map(|&unit| u16::from_le_bytes(unit)).collect();
                String::from_utf16_lossy(&units)
            }
        };
        Some(text.trim_end_matches('\0').into())
    }

    /// El formato: ninguno, uno de los de Windows o uno con nombre.
    unsafe fn format(&mut self, is_wide: bool) -> Option<u16> {
        match self.number()? {
            0 => Some(0),
            u32::MAX | 0xFFFF_FFFE => Some(self.number()? as u16),
            count => {
                let name = self.text_of(count as usize, is_wide)?;
                let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
                // SAFETY: el nombre acaba en nulo.
                Some(unsafe { RegisterClipboardFormatW(name.as_ptr()) } as u16)
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadFmtUserTypeStg(
    storage: u64,
    format: *mut u16,
    name: *mut *mut u16,
) -> i32 {
    const HEADER: usize = 28;
    if storage == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let data = match read_part(storage, DESCRIPTION) {
            Ok(data) => data,
            Err(status) => return status,
        };
        let mut pieces = Pieces(&data);
        let mut read = || {
            pieces.take(HEADER)?;
            let mut found = (pieces.text(false)?, pieces.format(false)?);
            // Los de dos bytes por letra no siempre están; si están, son mejores.
            let mut wide = || {
                pieces.text(false)?;
                (pieces.number()? == WIDE_MARK).then_some(())?;
                Some((pieces.text(true)?, pieces.format(true)?))
            };
            if let Some(better) = wide() {
                found = better;
            }
            Some(found)
        };
        let Some((found, own)) = read() else {
            return READ_FAULT;
        };
        if !format.is_null() {
            *format = own;
        }
        if !name.is_null() {
            let units: Vec<u16> = found.encode_utf16().chain([0]).collect();
            let copy = CoTaskMemAlloc(units.len() * 2).cast::<u16>();
            *name = copy;
            if !copy.is_null() {
                copy.copy_from_nonoverlapping(units.as_ptr(), units.len());
            }
        }
    }
    S_OK
}

const FLAGS_PART: &str = "\u{1}Ole";
/// El documento es de otra clase, y hay que convertirlo.
const CONVERT: u32 = 4;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConvertStg(storage: u64, convert: i32) -> i32 {
    const VERSION: u32 = 0x0200_0001;
    const SIZE: usize = 20;
    if storage == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let old = read_part(storage, FLAGS_PART).unwrap_or_default();
        let mut data = match old.len() {
            SIZE.. => old,
            _ => {
                let mut new = VERSION.to_le_bytes().to_vec();
                new.resize(SIZE, 0);
                new
            }
        };
        match convert {
            0 => data[4] &= !(CONVERT as u8),
            _ => data[4] |= CONVERT as u8,
        }
        write_part(storage, FLAGS_PART, data)
    }
}

/// `S_OK` si hay que convertirlo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConvertStg(storage: u64) -> i32 {
    if storage == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    match unsafe { read_part(storage, FLAGS_PART) } {
        Ok(data) if data.get(4).is_some_and(|flags| flags & CONVERT as u8 != 0) => S_OK,
        Ok(_) => S_FALSE,
        Err(status) => status,
    }
}

/// Ninguna clase tiene otra a la que pasar.
#[unsafe(no_mangle)]
pub extern "system" fn OleDoAutoConvert(_storage: u64, _new: u64) -> i32 {
    const KEY_MISSING: i32 = 0x8004_0152_u32 as i32;
    KEY_MISSING
}

#[unsafe(no_mangle)]
pub extern "system" fn OleNoteObjectVisible(_object: u64, _is_visible: i32) -> i32 {
    S_OK
}

/// Lo de los archivos con carpetas dentro, que aquí no se abren.
macro_rules! no_storages {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            const NOT_FOUND: i32 = 0x8003_0002_u32 as i32;
            NOT_FOUND
        }
    )* };
}

no_storages! { StgSetTimes }

/// Los documentos de OLE 1, los vínculos y sus iconos.
macro_rules! not_done {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            E_NOTIMPL
        }
    )* };
}

not_done! { OleConvertIStorageToOLESTREAM OleConvertIStorageToOLESTREAMEx
OleConvertOLESTREAMToIStorage OleCreateEmbeddingHelper OleCreateLinkEx OleRegEnumFormatEtc
CreateDataCache }

#[unsafe(no_mangle)]
pub extern "system" fn OleGetIconOfFile(_name: u64, _with_label: i32) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn OleMetafilePictFromIconAndLabel(
    _icon: u64,
    _label: u64,
    _file: u64,
    _index: u32,
) -> u64 {
    0
}

// --- Entre programas ---

/// Las rellena la tabla de cada intermediario, que solo hace falta con otros programas.
macro_rules! no_proxies {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(_this: u64) -> i32 {
            E_NOTIMPL
        }
    )* };
}

no_proxies! { ObjectStublessClient3 ObjectStublessClient4 ObjectStublessClient5
ObjectStublessClient6 ObjectStublessClient7 ObjectStublessClient8 ObjectStublessClient9
ObjectStublessClient10 ObjectStublessClient11 ObjectStublessClient12 ObjectStublessClient13
ObjectStublessClient14 ObjectStublessClient15 ObjectStublessClient16 ObjectStublessClient17
ObjectStublessClient18 ObjectStublessClient19 ObjectStublessClient20 ObjectStublessClient21
ObjectStublessClient22 ObjectStublessClient23 ObjectStublessClient24 ObjectStublessClient25
ObjectStublessClient26 ObjectStublessClient27 ObjectStublessClient28 ObjectStublessClient29
ObjectStublessClient30 ObjectStublessClient31 NdrProxyForwardingFunction3
NdrProxyForwardingFunction4 NdrProxyForwardingFunction5 NdrProxyForwardingFunction6
NdrProxyForwardingFunction7 }

/// Una ventana o un formato del portapapeles son un número: se escriben con una marca.
const NUMBER_MARK: u32 = u32::from_le_bytes(*b"WdtH");
const NUMBER_SIZE: u32 = 8;

fn aligned(place: *mut u8) -> *mut u8 {
    place.wrapping_add(place.align_offset(4))
}

macro_rules! numbers {
    ($($type:ty: $size:ident $write:ident $read:ident $free:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $size(_flags: u64, start: u32, _value: *const $type) -> u32 {
            start.next_multiple_of(4) + NUMBER_SIZE
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $write(
            _flags: u64,
            target: *mut u8,
            value: *const $type,
        ) -> *mut u8 {
            // SAFETY: quien llama ha reservado lo que se le dijo.
            unsafe {
                let target = aligned(target);
                target.cast::<[u32; 2]>().write([NUMBER_MARK, *value as u32]);
                target.add(NUMBER_SIZE as usize)
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $read(
            _flags: u64,
            source: *mut u8,
            value: *mut $type,
        ) -> *mut u8 {
            // SAFETY: lo garantiza quien llama.
            unsafe {
                let source = aligned(source);
                *value = source.cast::<[u32; 2]>().read()[1] as $type;
                source.add(NUMBER_SIZE as usize)
            }
        }

        #[unsafe(no_mangle)]
        pub extern "system" fn $free(_flags: u64, _value: *mut $type) {}
    )* };
}

numbers! {
    u64: HWND_UserSize HWND_UserMarshal HWND_UserUnmarshal HWND_UserFree;
    u64: HWND_UserSize64 HWND_UserMarshal64 HWND_UserUnmarshal64 HWND_UserFree64;
    u16: CLIPFORMAT_UserSize CLIPFORMAT_UserMarshal CLIPFORMAT_UserUnmarshal CLIPFORMAT_UserFree;
}
