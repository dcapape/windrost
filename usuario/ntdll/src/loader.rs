//! Cargador de DLL. El núcleo mapea el programa y `ntdll`, y empieza aquí: hay
//! que cargar las demás DLL, enlazar las importaciones y saltar al programa.
//!
//! Las imágenes ya están validadas y en su sitio, así que se leen directamente.

use crate::syscalls::*;
use crate::{heap, path, peb, rtl};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    CURRENT_PROCESS, IoStatus, ObjectAttributes, Peb, Status, UnicodeString, file, memory,
};
use core::ffi::{CStr, c_char};
use core::mem::{offset_of, transmute};
use core::ptr;

const DIRECTORY_EXPORTS: usize = 0;
const DIRECTORY_IMPORTS: usize = 1;
const DIRECTORY_TLS: usize = 9;
const BY_ORDINAL: u64 = 1 << 63;
const PROCESS_ATTACH: u32 = 1;
const CASE_INSENSITIVE: u32 = 0x40;

type Result<T = ()> = core::result::Result<T, Status>;

unsafe extern "C" {
    /// Inicio de `ntdll` en memoria; lo define el enlazador.
    #[link_name = "__ImageBase"]
    static OWN_BASE: u8;
}

#[repr(C)]
struct ListEntry {
    next: *mut ListEntry,
    previous: *mut ListEntry,
}

/// `PEB_LDR_DATA`: las listas de módulos, que algunos programas recorren.
#[repr(C)]
struct LoaderData {
    length: u32,
    initialized: u32,
    handle: u64,
    load_order: ListEntry,
    memory_order: ListEntry,
    initialization_order: ListEntry,
}

/// `LDR_DATA_TABLE_ENTRY`.
#[repr(C)]
struct Module {
    load_order: ListEntry,
    memory_order: ListEntry,
    initialization_order: ListEntry,
    base: u64,
    entry: u64,
    size: u32,
    full_name: UnicodeString,
    base_name: UnicodeString,
}

const _: () = assert!(offset_of!(Module, base) == 0x30 && offset_of!(Module, base_name) == 0x58);

static mut MODULES: Vec<*mut Module> = Vec::new();

fn modules() -> &'static mut Vec<*mut Module> {
    // SAFETY: el proceso tiene un solo hilo, y nadie guarda la referencia.
    let modules = &raw mut MODULES;
    unsafe { &mut *modules }
}

#[repr(C)]
struct ImportDescriptor {
    names: u32,
    timestamp: u32,
    forwarder: u32,
    library: u32,
    addresses: u32,
}

#[repr(C)]
struct ExportDirectory {
    flags: u32,
    timestamp: u32,
    version: u32,
    name: u32,
    ordinal_base: u32,
    function_count: u32,
    name_count: u32,
    functions: u32,
    names: u32,
    ordinals: u32,
}

/// Función buscada: por nombre o por número.
#[derive(Clone, Copy)]
enum Symbol<'a> {
    Name(&'a CStr),
    Ordinal(u32),
}

unsafe fn at<T>(base: u64, offset: u32) -> *const T {
    (base + offset as u64) as *const T
}

/// Cabecera opcional de una imagen mapeada.
unsafe fn optional_header(base: u64) -> u64 {
    unsafe { base + *at::<u32>(base, 0x3C) as u64 + 24 }
}

/// Posición y tamaño de una de las tablas de la imagen.
unsafe fn directory(base: u64, index: usize) -> Option<(u32, u32)> {
    unsafe {
        let header = optional_header(base);
        if index as u32 >= *at::<u32>(header, 108) {
            return None;
        }
        let (offset, size) = *at::<(u32, u32)>(header, 112 + 8 * index as u32);
        (offset != 0).then_some((offset, size))
    }
}

fn find_export(base: u64, symbol: Symbol) -> Result<u64> {
    const NOT_FOUND: Status = Status::ENTRYPOINT_NOT_FOUND;
    // SAFETY: la tabla de exportaciones es de una imagen ya validada.
    unsafe {
        let (offset, size) = directory(base, DIRECTORY_EXPORTS).ok_or(NOT_FOUND)?;
        let exports = &*at::<ExportDirectory>(base, offset);
        let index = match symbol {
            Symbol::Ordinal(ordinal) => ordinal.wrapping_sub(exports.ordinal_base),
            Symbol::Name(name) => {
                let names = at::<u32>(base, exports.names);
                let position = (0..exports.name_count as usize)
                    .find(|&i| CStr::from_ptr(at::<c_char>(base, *names.add(i))) == name)
                    .ok_or(NOT_FOUND)?;
                *at::<u16>(base, exports.ordinals).add(position) as u32
            }
        };
        if index >= exports.function_count {
            return Err(NOT_FOUND);
        }
        let function = *at::<u32>(base, exports.functions).add(index as usize);
        // Dentro de la propia tabla no habría código, sino el nombre de una
        // función de otra DLL; las de mi-os no usan ese mecanismo.
        if function == 0 || (offset..offset + size).contains(&function) {
            return Err(NOT_FOUND);
        }
        Ok(base + function as u64)
    }
}

fn lowercase(c: u16) -> u16 {
    if (0x41..=0x5A).contains(&c) {
        c + 0x20
    } else {
        c
    }
}

fn same_name(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| lowercase(x) == lowercase(y))
}

fn file_name(path: &[u16]) -> &[u16] {
    path.rsplit(|&c| c == b'\\' as u16 || c == b'/' as u16)
        .next()
        .unwrap_or(path)
}

fn find_module(name: &[u16]) -> Option<*mut Module> {
    // SAFETY: los módulos registrados no se liberan nunca.
    let matches =
        |&module: &*mut Module| same_name(path::units(unsafe { &(*module).base_name }), name);
    modules().iter().copied().find(matches)
}

/// Apunta una imagen en las listas de módulos.
fn register(base: u64, full_path: &[u16]) -> *mut Module {
    unsafe fn append(list: *mut ListEntry, entry: *mut ListEntry) {
        unsafe {
            let last = (*list).previous;
            entry.write(ListEntry {
                next: list,
                previous: last,
            });
            (*last).next = entry;
            (*list).previous = entry;
        }
    }

    let mut text = full_path.to_vec();
    text.push(0);
    let text: &'static [u16] = text.leak();
    let name_start = full_path.len() - file_name(full_path).len();
    let empty = || ListEntry {
        next: ptr::null_mut(),
        previous: ptr::null_mut(),
    };
    // SAFETY: la imagen es válida, y las listas se preparan en `start`.
    unsafe {
        let header = optional_header(base);
        let entry = *at::<u32>(header, 16);
        let module = Box::into_raw(Box::new(Module {
            load_order: empty(),
            memory_order: empty(),
            initialization_order: empty(),
            base,
            entry: if entry == 0 { 0 } else { base + entry as u64 },
            size: *at::<u32>(header, 56),
            full_name: path::unicode(text),
            base_name: path::unicode(&text[name_start..]),
        }));
        let data = (*peb()).loader_data as *mut LoaderData;
        append(&raw mut (*data).load_order, &raw mut (*module).load_order);
        append(
            &raw mut (*data).memory_order,
            &raw mut (*module).memory_order,
        );
        modules().push(module);
        module
    }
}

/// Mapea una DLL desde el disco.
fn map_file(dos_path: &[u16]) -> Result<u64> {
    let nt_path = path::to_nt(dos_path);
    let name = path::unicode(&nt_path);
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: &name,
        attributes: CASE_INSENSITIVE,
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    let mut io = IoStatus::default();
    let (mut handle, mut section, mut base, mut size) = (0, 0, 0, 0);
    // SAFETY: todos los punteros son válidos durante cada llamada.
    unsafe {
        NtOpenFile(
            &mut handle,
            file::READ_DATA | file::SYNCHRONIZE,
            &attributes,
            &mut io,
            file::SHARE_READ,
            file::NON_DIRECTORY_FILE | file::SYNCHRONOUS,
        )
        .ok()?;
        let status = NtCreateSection(
            &mut section,
            0,
            ptr::null(),
            ptr::null(),
            memory::EXECUTE_READ,
            memory::SEC_IMAGE,
            handle,
        );
        NtClose(handle);
        status.ok()?;
        let status = NtMapViewOfSection(
            section,
            CURRENT_PROCESS,
            &mut base,
            0,
            0,
            ptr::null_mut(),
            &mut size,
            1,
            0,
            memory::EXECUTE_READ,
        );
        NtClose(section);
        status.ok()?;
    }
    Ok(base)
}

/// Carga una DLL y todas las que necesite, si no lo estaban ya. Las nuevas se
/// añaden a `pending`, detrás de aquellas de las que dependen.
fn load(name: &[u16], pending: &mut Vec<*mut Module>) -> Result<*mut Module> {
    let mut name = name.to_vec();
    if !file_name(&name).contains(&(b'.' as u16)) {
        name.extend(".dll".encode_utf16());
    }
    if let Some(module) = find_module(file_name(&name)) {
        return Ok(module);
    }

    let mut candidates: Vec<Vec<u16>> = Vec::new();
    if file_name(&name).len() != name.len() {
        candidates.push(name);
    } else {
        // Primero junto al programa y luego en la carpeta del sistema, salvo
        // `kernel32`, que siempre es la del sistema.
        // SAFETY: el primer módulo es el programa.
        let program = path::units(unsafe { &(*modules()[0]).full_name });
        let folder = &program[..program.len() - file_name(program).len()];
        if !same_name(&name, &"kernel32.dll".encode_utf16().collect::<Vec<_>>()) {
            candidates.push([folder, &name].concat());
        }
        let system: Vec<u16> = r"C:\Windows\System32\".encode_utf16().collect();
        candidates.push([system, name].concat());
    }

    for candidate in candidates {
        match map_file(&candidate) {
            Ok(base) => {
                let module = register(base, &candidate);
                link_imports(base, pending)?;
                pending.push(module);
                return Ok(module);
            }
            Err(Status::OBJECT_NAME_NOT_FOUND | Status::OBJECT_PATH_NOT_FOUND) => {}
            Err(error) => return Err(error),
        }
    }
    Err(Status::DLL_NOT_FOUND)
}

/// Escribe en la imagen las direcciones de las funciones que importa.
fn link_imports(base: u64, pending: &mut Vec<*mut Module>) -> Result {
    // SAFETY: las tablas son de una imagen ya validada.
    unsafe {
        if directory(base, DIRECTORY_TLS).is_some() {
            report("usa memoria local de hilo (TLS), que aún no está disponible");
            return Err(Status::NOT_SUPPORTED);
        }
        let Some((offset, _)) = directory(base, DIRECTORY_IMPORTS) else {
            return Ok(());
        };
        let mut descriptor = at::<ImportDescriptor>(base, offset);
        while (*descriptor).library != 0 {
            let library = CStr::from_ptr(at::<c_char>(base, (*descriptor).library));
            let name: Vec<u16> = library.to_bytes().iter().map(|&b| b as u16).collect();
            let module = load(&name, pending).inspect_err(|&status| {
                if status == Status::DLL_NOT_FOUND {
                    report(&alloc::format!(
                        "no se encuentra {}",
                        library.to_string_lossy()
                    ));
                }
            })?;

            let addresses = at::<u64>(base, (*descriptor).addresses).cast_mut();
            // Algunos enlazadores solo rellenan la segunda tabla.
            let names = match (*descriptor).names {
                0 => addresses.cast_const(),
                names => at::<u64>(base, names),
            };
            let count = (0..).find(|&i| *names.add(i) == 0).unwrap_or(0);
            let old = protect(addresses as u64, count, memory::READ_WRITE)?;
            for i in 0..count {
                let value = *names.add(i);
                let symbol = if value & BY_ORDINAL != 0 {
                    Symbol::Ordinal(value as u32 & 0xFFFF)
                } else {
                    // Delante del nombre va una pista de dos bytes.
                    Symbol::Name(CStr::from_ptr(at::<c_char>(base, value as u32 + 2)))
                };
                let address = find_export((*module).base, symbol).inspect_err(|_| {
                    let library = library.to_string_lossy();
                    match symbol {
                        Symbol::Name(name) => report(&alloc::format!(
                            "no se encuentra {} en {library}",
                            name.to_string_lossy()
                        )),
                        Symbol::Ordinal(n) => {
                            report(&alloc::format!("no se encuentra el n.º {n} en {library}"))
                        }
                    }
                })?;
                *addresses.add(i) = address;
            }
            protect(addresses as u64, count, old)?;
            descriptor = descriptor.add(1);
        }
    }
    Ok(())
}

/// Cambia la protección de una tabla de direcciones y devuelve la anterior.
fn protect(table: u64, count: usize, protection: u32) -> Result<u32> {
    let (mut base, mut size, mut old) = (table, (count as u64 * 8).max(1), 0);
    // SAFETY: los punteros son válidos; solo se toca la tabla.
    unsafe {
        NtProtectVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, protection, &mut old).ok()?;
    }
    Ok(old)
}

/// Llama a la función de inicio de cada DLL nueva.
fn initialize(pending: Vec<*mut Module>) -> Result {
    for module in pending {
        // SAFETY: es el punto de entrada de una DLL, que tiene esta forma.
        unsafe {
            if (*module).entry != 0 {
                let main: extern "system" fn(u64, u32, u64) -> i32 = transmute((*module).entry);
                if main((*module).base, PROCESS_ATTACH, 0) == 0 {
                    return Err(Status::DLL_INIT_FAILED);
                }
            }
        }
    }
    Ok(())
}

/// Explica en la consola por qué no se puede cargar algo.
fn report(message: &str) {
    // SAFETY: el primer módulo es el programa.
    let program = path::units(unsafe { &(*modules()[0]).base_name });
    let text = alloc::format!("{}: {message}\r\n", String::from_utf16_lossy(program));
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: la cadena es válida durante la llamada.
    unsafe { NtDisplayString(&path::unicode(&text)) };
}

fn start(peb: &mut Peb) -> Result {
    let data = Box::into_raw(Box::new(LoaderData {
        length: size_of::<LoaderData>() as u32,
        initialized: 1,
        handle: 0,
        load_order: ListEntry {
            next: ptr::null_mut(),
            previous: ptr::null_mut(),
        },
        memory_order: ListEntry {
            next: ptr::null_mut(),
            previous: ptr::null_mut(),
        },
        initialization_order: ListEntry {
            next: ptr::null_mut(),
            previous: ptr::null_mut(),
        },
    }));
    // SAFETY: una lista vacía apunta a sí misma.
    unsafe {
        for list in [
            &raw mut (*data).load_order,
            &raw mut (*data).memory_order,
            &raw mut (*data).initialization_order,
        ] {
            (*list).next = list;
            (*list).previous = list;
        }
    }
    peb.loader_data = data as u64;
    peb.process_heap = heap::handle();

    // SAFETY: el núcleo rellena los parámetros del proceso.
    let program = path::units(unsafe { &(*peb.parameters).image_path });
    register(peb.image_base, program);
    let own_path: Vec<u16> = r"C:\Windows\System32\ntdll.dll".encode_utf16().collect();
    register(&raw const OWN_BASE as u64, &own_path);

    let mut pending = Vec::new();
    link_imports(peb.image_base, &mut pending)?;
    initialize(pending)
}

/// Primer código de usuario de cada proceso. Recibe del núcleo el punto de
/// entrada del programa y el bloque de entorno.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrInitializeThunk(
    entry: extern "system" fn(*mut Peb) -> u32,
    peb: *mut Peb,
) -> ! {
    // SAFETY: todavía no hay nadie más usando el bloque.
    let status = match start(unsafe { &mut *peb }) {
        Ok(()) => entry(peb),
        Err(status) => status.0,
    };
    unsafe { rtl::RtlExitUserProcess(status) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrLoadDll(
    _search_path: *const u16,
    _flags: *const u32,
    name: *const UnicodeString,
    base: *mut u64,
) -> Status {
    let mut pending = Vec::new();
    let result = load(path::units(unsafe { &*name }), &mut pending)
        .and_then(|module| initialize(pending).map(|()| module));
    match result {
        Ok(module) => {
            unsafe { *base = (*module).base };
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetDllHandle(
    _search_path: *const u16,
    _flags: *const u32,
    name: *const UnicodeString,
    base: *mut u64,
) -> Status {
    let mut name = file_name(path::units(unsafe { &*name })).to_vec();
    if !name.contains(&(b'.' as u16)) {
        name.extend(".dll".encode_utf16());
    }
    match find_module(&name) {
        Some(module) => {
            unsafe { *base = (*module).base };
            Status::SUCCESS
        }
        None => Status::DLL_NOT_FOUND,
    }
}

/// `ANSI_STRING`.
#[repr(C)]
pub struct AnsiString {
    length: u16,
    maximum_length: u16,
    buffer: *const u8,
}

/// Si `name` es nulo, busca por número.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetProcedureAddress(
    base: u64,
    name: *const AnsiString,
    ordinal: u32,
    address: *mut u64,
) -> Status {
    // SAFETY: los módulos registrados no se liberan nunca.
    if !modules()
        .iter()
        .any(|&module| unsafe { (*module).base } == base)
    {
        return Status::DLL_NOT_FOUND;
    }
    let mut text;
    let symbol = if name.is_null() {
        Symbol::Ordinal(ordinal)
    } else {
        let bytes = unsafe { core::slice::from_raw_parts((*name).buffer, (*name).length as usize) };
        text = bytes.to_vec();
        text.push(0);
        match CStr::from_bytes_with_nul(&text) {
            Ok(name) => Symbol::Name(name),
            Err(_) => return Status::ENTRYPOINT_NOT_FOUND,
        }
    };
    match find_export(base, symbol) {
        Ok(found) => {
            unsafe { *address = found };
            Status::SUCCESS
        }
        Err(status) => status,
    }
}
