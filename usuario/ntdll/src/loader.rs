//! Cargador de DLL. El núcleo mapea el programa y `ntdll`, y empieza aquí: hay
//! que cargar las demás DLL, enlazar las importaciones y saltar al programa.
//!
//! Las imágenes ya están validadas y en su sitio, así que se leen directamente.

use crate::strings::AnsiString;
use crate::sync::{CriticalSection, Lock};
use crate::syscalls::*;
use crate::{heap, path, peb, thread};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::libraries::STAND_INS;
use comun::nt::{
    CURRENT_PROCESS, IoStatus, ObjectAttributes, Peb, RuntimeFunction, Status, UnicodeString, file,
    memory,
};
use core::ffi::{CStr, c_char};
use core::mem::{offset_of, transmute};
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const DIRECTORY_EXPORTS: usize = 0;
const DIRECTORY_IMPORTS: usize = 1;
const DIRECTORY_EXCEPTIONS: usize = 3;
const DIRECTORY_LATE_IMPORTS: usize = 13;
const DIRECTORY_TLS: usize = 9;
const BY_ORDINAL: u64 = 1 << 63;
const PROCESS_DETACH: u32 = 0;
const PROCESS_ATTACH: u32 = 1;
pub const THREAD_ATTACH: u32 = 2;
pub const THREAD_DETACH: u32 = 3;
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
    flags: AtomicU32,
    /// Funciones de aviso de la tabla de TLS, acabadas en cero. Puede ser nulo.
    tls_callbacks: *const u64,
}

/// Bits de `Module::flags`, con los valores de Windows.
const NO_THREAD_CALLS: u32 = 0x4_0000;
const ATTACHED: u32 = 0x8_0000;

const _: () = assert!(offset_of!(Module, base) == 0x30 && offset_of!(Module, base_name) == 0x58);

/// Protege las cargas enteras. Quien lo tiene puede repetir: una DLL puede cargar
/// otras al iniciarse.
static LOADER: CriticalSection = CriticalSection::new();

/// Los módulos, en el orden en que se han apuntado. Su cerrojo se toma solo un
/// momento, para poder consultarlos al repartir una excepción.
static MODULES: Lock<Vec<&'static Module>> = Lock::new(Vec::new());
/// En el orden en que se han iniciado.
static STARTED: Lock<Vec<&'static Module>> = Lock::new(Vec::new());

fn program() -> &'static Module {
    MODULES.lock()[0]
}

struct Locked;

impl Locked {
    fn new() -> Self {
        LOADER.enter();
        Self
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        LOADER.leave();
    }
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

/// Resultado de buscar una función: su dirección o el texto `DLL.función` de aquella
/// a la que remite.
enum Export {
    Address(u64),
    Forward(&'static CStr),
}

fn find_export(base: u64, symbol: Symbol) -> Result<Export> {
    const NOT_FOUND: Status = Status::ENTRYPOINT_NOT_FOUND;
    // SAFETY: la tabla de exportaciones es de una imagen ya validada.
    unsafe {
        let (offset, size) = directory(base, DIRECTORY_EXPORTS).ok_or(NOT_FOUND)?;
        let exports = &*at::<ExportDirectory>(base, offset);
        let index = match symbol {
            Symbol::Ordinal(ordinal) => ordinal.wrapping_sub(exports.ordinal_base),
            Symbol::Name(name) => {
                let names = at::<u32>(base, exports.names);
                let names = core::slice::from_raw_parts(names, exports.name_count as usize);
                // El formato exige que estén ordenados.
                let position = names
                    .binary_search_by(|&offset| {
                        CStr::from_ptr(at::<c_char>(base, offset)).cmp(name)
                    })
                    .map_err(|_| NOT_FOUND)?;
                *at::<u16>(base, exports.ordinals).add(position) as u32
            }
        };
        if index >= exports.function_count {
            return Err(NOT_FOUND);
        }
        let function = *at::<u32>(base, exports.functions).add(index as usize);
        if function == 0 {
            return Err(NOT_FOUND);
        }
        // Dentro de la propia tabla no hay código, sino el nombre de otra función.
        if (offset..offset + size).contains(&function) {
            return Ok(Export::Forward(CStr::from_ptr(at(base, function))));
        }
        Ok(Export::Address(base + function as u64))
    }
}

/// Las funciones que tienen dos nombres: las de C que usan las DLL de Windows, `_o_malloc`, y
/// las llamadas al núcleo, `ZwClose`.
fn other_name(name: &CStr) -> Option<&CStr> {
    let bytes = name.to_bytes_with_nul();
    if let Some(rest) = bytes.strip_prefix(b"_o_") {
        return CStr::from_bytes_with_nul(rest).ok();
    }
    let rest = bytes.strip_prefix(b"Zw")?;
    let known: Vec<u8> = [b"Nt", rest].concat();
    // Se buscan pocas, y siempre las mismas.
    CStr::from_bytes_with_nul(known.leak()).ok()
}

/// Dirección de una función, siguiendo las que remiten a otra DLL.
fn resolve(base: u64, symbol: Symbol, pending: &mut Vec<&'static Module>) -> Result<u64> {
    let mut found = find_export(base, symbol).or_else(|status| match symbol {
        Symbol::Name(name) => find_export(base, Symbol::Name(other_name(name).ok_or(status)?)),
        Symbol::Ordinal(_) => Err(status),
    })?;
    for _ in 0..8 {
        let text = match found {
            Export::Address(address) => return Ok(address),
            Export::Forward(text) => text.to_bytes(),
        };
        let dot = text.iter().rposition(|&c| c == b'.');
        let (library, name) = text.split_at(dot.ok_or(Status::ENTRYPOINT_NOT_FOUND)?);
        let library: Vec<u16> = library.iter().map(|&b| b as u16).collect();
        let module = load(&library, pending)?;
        let name: Vec<u8> = name[1..].iter().copied().chain([0]).collect();
        let name = CStr::from_bytes_with_nul(&name).map_err(|_| Status::ENTRYPOINT_NOT_FOUND)?;
        found = match name.to_bytes().strip_prefix(b"#") {
            Some(number) => {
                let digits = number.iter().fold(0, |n, &c| n * 10 + (c as u32 - 48));
                find_export(module.base, Symbol::Ordinal(digits))?
            }
            None => find_export(module.base, Symbol::Name(name))?,
        };
    }
    Err(Status::ENTRYPOINT_NOT_FOUND)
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

fn find_module(name: &[u16]) -> Option<&'static Module> {
    let modules = MODULES.lock();
    let mut modules = modules.iter().copied();
    modules.find(|module| same_name(path::units(&module.base_name), name))
}

/// Tabla de funciones de la imagen que contiene una dirección: el inicio de la
/// imagen, la tabla y cuántas hay.
pub fn function_table(pc: u64) -> Option<(u64, *const RuntimeFunction, usize)> {
    let module = module_at(pc)?;
    // SAFETY: es una imagen ya validada.
    let (offset, size) = unsafe { directory(module.base, DIRECTORY_EXCEPTIONS)? };
    let table = (module.base + offset as u64) as *const RuntimeFunction;
    Some((
        module.base,
        table,
        size as usize / size_of::<RuntimeFunction>(),
    ))
}

fn module_at(address: u64) -> Option<&'static Module> {
    let modules = MODULES.lock();
    let mut modules = modules.iter().copied();
    modules.find(|m| (m.base..m.base + m.size as u64).contains(&address))
}

/// Una función de `kernel32`, que siempre está cargada, o cero.
pub fn from_kernel32(name: &CStr) -> u64 {
    let library: Vec<u16> = "kernel32.dll".encode_utf16().collect();
    let module = find_module(&library);
    let found = module.map(|module| resolve(module.base, Symbol::Name(name), &mut Vec::new()));
    found.and_then(Result::ok).unwrap_or(0)
}

/// Nombre real de las DLL que en Windows solo son otro nombre de una del sistema.
fn real_name(name: &[u16]) -> Option<&'static str> {
    let starts = |prefix: &str| {
        let prefix: Vec<u16> = prefix.encode_utf16().collect();
        name.len() > prefix.len() && same_name(&name[..prefix.len()], &prefix)
    };
    let is = |other: &str| same_name(name, &other.encode_utf16().collect::<Vec<_>>());
    let any = |prefixes: &[&str]| prefixes.iter().any(|prefix| starts(prefix));
    if is("ole32.dll")
        || any(&[
            "api-ms-win-core-winrt-",
            "api-ms-win-core-com-",
            "api-ms-win-ro-typeresolution-",
            "api-ms-win-downlevel-ole32-",
        ])
    {
        Some("combase.dll")
    } else if any(&[
        "api-ms-win-shcore-scaling-",
        "api-ms-win-ntuser-",
        "api-ms-win-rtcore-ntuser-",
        "api-ms-win-core-string-l2-",
        "api-ms-win-downlevel-user32-",
        "ext-ms-win-ntuser-",
        "ext-ms-win-rtcore-ntuser-",
    ]) {
        Some("user32.dll")
    } else if any(&[
        "ext-ms-win-gdi-",
        "ext-ms-win-rtcore-gdi-",
        "api-ms-win-gdi-",
    ]) {
        Some("gdi32.dll")
    } else if any(&[
        "api-ms-win-shcore-",
        "api-ms-win-core-shlwapi-",
        "api-ms-win-downlevel-shlwapi-",
        "api-ms-win-downlevel-shell32-",
        "api-ms-win-shell-",
    ]) {
        Some("shell32.dll")
    } else if starts("api-ms-win-core-version-") || starts("api-ms-win-downlevel-version-") {
        Some("version.dll")
    } else if starts("api-ms-win-mm-") {
        Some("winmm.dll")
    } else if is("propsys.dll") {
        Some("oleaut32.dll")
    } else if is("shlwapi.dll") {
        Some("shell32.dll")
    } else if is("bcrypt.dll") {
        Some("crypt32.dll")
    } else if is("sspicli.dll") || is("security.dll") {
        Some("secur32.dll")
    } else if starts("api-ms-win-crt-") || is("ucrtbase.dll") || is("vcruntime140.dll") {
        Some("msvcrt.dll")
    } else if starts("api-ms-win-")
        || [
            "kernelbase.dll",
            "advapi32.dll",
            "userenv.dll",
            "bcryptprimitives.dll",
            // Los procesos y los contadores que piden los monitores del sistema.
            "psapi.dll",
            "pdh.dll",
            "powrprof.dll",
            "setupapi.dll",
            "cfgmgr32.dll",
            "netapi32.dll",
        ]
        .into_iter()
        .any(is)
    {
        Some("kernel32.dll")
    } else {
        None
    }
}

/// La DLL que tiene las pocas funciones de otra que hay en mi-os. Solo vale para los
/// programas que dicen en su archivo cuáles van a usar, al arrancar o más tarde: a quien la
/// busca por su cuenta para ver qué tiene le conviene más que no esté. Si el programa trae la
/// suya, se usa esa.
fn stand_in(name: &[u16]) -> Option<&'static str> {
    let is = |other: &str| same_name(name, &other.encode_utf16().collect::<Vec<_>>());
    let found = STAND_INS.into_iter().find(|(asked, _)| is(asked));
    found.map(|(_, real)| real)
}

/// ¿Dice algún módulo cargado que pedirá esta DLL cuando le haga falta?
fn is_expected_later(name: &[u16]) -> bool {
    /// Principio de `IMAGE_DELAYLOAD_DESCRIPTOR`.
    #[repr(C)]
    struct Descriptor {
        attributes: u32,
        library: u32,
        rest: [u32; 6],
    }
    /// Los números son distancias desde el principio de la imagen.
    const RELATIVE: u32 = 1;
    let modules = MODULES.lock();
    let mut modules = modules.iter();
    modules.any(|module| {
        // SAFETY: las tablas son de una imagen ya validada, y acaban en un hueco vacío.
        unsafe {
            let Some((offset, _)) = directory(module.base, DIRECTORY_LATE_IMPORTS) else {
                return false;
            };
            let first = at::<Descriptor>(module.base, offset);
            let descriptors = (0..).map(|index| &*first.add(index));
            let mut descriptors = descriptors.take_while(|descriptor| descriptor.library != 0);
            descriptors.any(|descriptor| {
                let library = || CStr::from_ptr(at::<c_char>(module.base, descriptor.library));
                descriptor.attributes & RELATIVE != 0
                    && library()
                        .to_bytes()
                        .iter()
                        .map(|&b| b as u16)
                        .eq(name.iter().copied())
            })
        }
    })
}

/// DLL de Windows que mi-os puede no tener. Un programa que las pide arranca igual, y
/// solo termina si llega a usar una de sus funciones.
const OPTIONAL: [&str; 35] = [
    "cabinet",
    "cfgmgr32",
    "comctl32",
    "comdlg32",
    "credui",
    "crypt32",
    "d2d1",
    "dbghelp",
    "dnsapi",
    "dwrite",
    "gdi32",
    "iphlpapi",
    "mpr",
    "msi",
    "msvcp140",
    "mswsock",
    "ncrypt",
    "normaliz",
    "oleaut32",
    "opengl32",
    "propsys",
    "rpcrt4",
    "secur32",
    "sensapi",
    "shell32",
    "shlwapi",
    "uiautomationcore",
    "user32",
    "vcruntime140_1",
    "winhttp",
    "wininet",
    "wintrust",
    "wlanapi",
    "ws2_32",
    "wtsapi32",
];

fn is_optional(name: &[u16]) -> bool {
    let is = |other: &str| {
        let other: Vec<u16> = other.encode_utf16().chain(".dll".encode_utf16()).collect();
        same_name(name, &other)
    };
    OPTIONAL.into_iter().any(is)
}

/// Apunta una imagen en las listas de módulos.
fn register(base: u64, full_path: &[u16]) -> &'static Module {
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
            flags: AtomicU32::new(0),
            tls_callbacks: ptr::null(),
        }));
        let data = (*peb()).loader_data as *mut LoaderData;
        append(&raw mut (*data).load_order, &raw mut (*module).load_order);
        append(
            &raw mut (*data).memory_order,
            &raw mut (*module).memory_order,
        );
        let module = &*module;
        MODULES.lock().push(module);
        module
    }
}

/// Las carpetas donde buscar DLL que añade el programa.
struct Folders {
    /// La de `SetDllDirectory`, que va antes que las del sistema.
    first: Option<Vec<u16>>,
    /// Las de `AddDllDirectory`, con el número con el que se quitan.
    more: Vec<(u64, Vec<u16>)>,
    /// Las de las DLL que se están cargando por su ruta: lo que necesiten puede estar a su
    /// lado.
    loading: Vec<Vec<u16>>,
}

static FOLDERS: Lock<Folders> = Lock::new(Folders {
    first: None,
    more: Vec::new(),
    loading: Vec::new(),
});

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrAddDllDirectory(
    folder: *const UnicodeString,
    cookie: *mut u64,
) -> Status {
    static NEXT: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(1);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = path::units(unsafe { &*folder }).to_vec();
    FOLDERS.lock().more.push((number, folder));
    unsafe { *cookie = number };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrRemoveDllDirectory(cookie: u64) -> Status {
    let mut folders = FOLDERS.lock();
    let before = folders.more.len();
    folders.more.retain(|(number, _)| *number != cookie);
    match folders.more.len() < before {
        true => Status::SUCCESS,
        false => Status::INVALID_PARAMETER,
    }
}

/// Sin texto, como al principio.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrSetDllDirectory(folder: *const UnicodeString) -> Status {
    let folder = path::units(unsafe { &*folder }).to_vec();
    FOLDERS.lock().first = (!folder.is_empty()).then_some(folder);
    Status::SUCCESS
}

/// Copia el texto si cabe. La estructura sale siempre con lo que mide.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetDllDirectory(target: *mut UnicodeString) -> Status {
    const BUFFER_TOO_SMALL: Status = Status(0xC000_0023);
    let folder = FOLDERS.lock().first.clone().unwrap_or_default();
    unsafe {
        (*target).length = folder.len() as u16 * 2;
        if ((*target).maximum_length as usize) < (folder.len() + 1) * 2 {
            return BUFFER_TOO_SMALL;
        }
        (*target)
            .buffer
            .copy_from_nonoverlapping(folder.as_ptr(), folder.len());
        *(*target).buffer.add(folder.len()) = 0;
    }
    Status::SUCCESS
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
fn load(name: &[u16], pending: &mut Vec<&'static Module>) -> Result<&'static Module> {
    let mut name = name.to_vec();
    if !file_name(&name).contains(&(b'.' as u16)) {
        name.extend(".dll".encode_utf16());
    }
    if let Some(real) = real_name(file_name(&name)) {
        name = real.encode_utf16().collect();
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
        let program = path::units(&program().full_name);
        let folder = &program[..program.len() - file_name(program).len()];
        if !same_name(&name, &"kernel32.dll".encode_utf16().collect::<Vec<_>>()) {
            candidates.push([folder, &name].concat());
        }
        let inside = |folder: &Vec<u16>| {
            let has_separator = folder.last() == Some(&(b'\\' as u16));
            let separator: &[u16] = if has_separator { &[] } else { &[b'\\' as u16] };
            [folder, separator, &name].concat()
        };
        let folders = FOLDERS.lock();
        candidates.extend(folders.loading.last().map(inside));
        candidates.extend(folders.first.as_ref().map(inside));
        let system: Vec<u16> = r"C:\Windows\System32\".encode_utf16().collect();
        candidates.push([&system[..], &name].concat());
        candidates.extend(folders.more.iter().map(|(_, folder)| inside(folder)));
        drop(folders);
        // Al final, las carpetas del `PATH`, como en Windows.
        let folders = path::search_path();
        let folders = folders.split(|&c| c == b';' as u16);
        for folder in folders.filter(|folder| !folder.is_empty()) {
            candidates.push([folder, &[b'\\' as u16], &name].concat());
        }
    }

    for candidate in candidates {
        match map_file(&candidate) {
            Ok(base) => {
                let module = register(base, &candidate);
                link_imports(module, pending)?;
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
fn link_imports(module: &'static Module, pending: &mut Vec<&'static Module>) -> Result {
    let base = module.base;
    // SAFETY: las tablas son de una imagen ya validada.
    unsafe {
        prepare_tls(module);
        let Some((offset, _)) = directory(base, DIRECTORY_IMPORTS) else {
            return Ok(());
        };
        let mut descriptor = at::<ImportDescriptor>(base, offset);
        while (*descriptor).library != 0 {
            let library = CStr::from_ptr(at::<c_char>(base, (*descriptor).library));
            let name: Vec<u16> = library.to_bytes().iter().map(|&b| b as u16).collect();
            let loaded = load(&name, pending).or_else(|status| match stand_in(&name) {
                Some(real) if status == Status::DLL_NOT_FOUND => {
                    load(&real.encode_utf16().collect::<Vec<_>>(), pending)
                }
                _ => Err(status),
            });
            let module = match loaded {
                Ok(module) => Some(module),
                Err(Status::DLL_NOT_FOUND) if is_optional(&name) => None,
                Err(status) => {
                    if status == Status::DLL_NOT_FOUND {
                        let library = library.to_string_lossy();
                        report(&alloc::format!("no se encuentra {library}"));
                    }
                    return Err(status);
                }
            };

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
                let found = match module {
                    Some(module) => resolve(module.base, symbol, pending),
                    None => Err(Status::ENTRYPOINT_NOT_FOUND),
                };
                *addresses.add(i) = found.or_else(|status| {
                    let library = library.to_string_lossy();
                    let missing = match symbol {
                        Symbol::Name(name) => {
                            alloc::format!("{} en {library}", name.to_string_lossy())
                        }
                        Symbol::Ordinal(n) => alloc::format!("el n.º {n} en {library}"),
                    };
                    if module.is_none_or(is_incomplete) {
                        return Ok(stub(missing));
                    }
                    report(&alloc::format!("no se encuentra {missing}"));
                    Err(status)
                })?;
            }
            protect(addresses as u64, count, old)?;
            descriptor = descriptor.add(1);
        }
    }
    Ok(())
}

/// ¿Es una DLL de mi-os a la que le pueden faltar funciones de la de Windows? Las
/// que faltan solo cuentan como error si el programa llega a usarlas.
fn is_incomplete(module: &Module) -> bool {
    let system: Vec<u16> = r"C:\Windows\System32\".encode_utf16().collect();
    let path = path::units(&module.full_name);
    path.len() > system.len() && same_name(&path[..system.len()], &system)
}

/// Crea una función que, al llamarla, explica qué falta y termina el proceso.
fn stub(missing: String) -> u64 {
    /// `mov rcx, texto; mov rax, función; sub rsp, 40; call rax`.
    const CODE: usize = 32;
    static FREE: Lock<(u64, usize)> = Lock::new((0, 0));

    extern "system" fn explain(missing: &String) -> ! {
        report(&alloc::format!("falta {missing}, que mi-os aún no tiene"));
        // SAFETY: no tiene requisitos.
        unsafe { crate::thread::RtlExitUserProcess(Status::ENTRYPOINT_NOT_FOUND.0) }
    }

    let mut free = FREE.lock();
    if free.1 < CODE {
        let (mut base, mut size) = (0, 0x1_0000);
        // SAFETY: los punteros son válidos durante la llamada.
        let status = unsafe {
            NtAllocateVirtualMemory(
                CURRENT_PROCESS,
                &mut base,
                0,
                &mut size,
                memory::RESERVE | memory::COMMIT,
                memory::EXECUTE_READ_WRITE,
            )
        };
        if !status.is_success() {
            return 0;
        }
        *free = (base, size as usize);
    }
    let address = free.0;
    *free = (free.0 + CODE as u64, free.1 - CODE);
    let text = Box::leak(Box::new(missing)) as *const String as u64;
    let mut code = Vec::with_capacity(CODE);
    code.extend([0x48, 0xB9]);
    code.extend(text.to_le_bytes());
    code.extend([0x48, 0xB8]);
    code.extend((explain as extern "system" fn(&String) -> ! as usize as u64).to_le_bytes());
    code.extend([0x48, 0x83, 0xEC, 0x28, 0xFF, 0xD0]);
    // SAFETY: es memoria propia, con sitio para el código.
    unsafe { (address as *mut u8).copy_from_nonoverlapping(code.as_ptr(), code.len()) };
    address
}

/// `IMAGE_TLS_DIRECTORY`.
#[repr(C)]
struct TlsDirectory {
    start: u64,
    end: u64,
    index: *mut u32,
    callbacks: *const u64,
    zero_fill: u32,
    characteristics: u32,
}

/// Da a un módulo su índice de memoria local de hilo, si la usa.
unsafe fn prepare_tls(module: &Module) {
    unsafe {
        let Some((offset, _)) = directory(module.base, DIRECTORY_TLS) else {
            return;
        };
        let tls = &*at::<TlsDirectory>(module.base, offset);
        let align = match tls.characteristics >> 20 & 15 {
            0 => 16,
            power => 1 << (power - 1),
        };
        *tls.index = thread::add_template(
            tls.start as *const u8,
            (tls.end - tls.start) as usize,
            tls.zero_fill as usize,
            align,
        );
        (&raw const module.tls_callbacks)
            .cast_mut()
            .write(tls.callbacks);
    }
}

/// Avisa a un módulo de que empieza o acaba el proceso o un hilo.
unsafe fn call(module: &Module, reason: u32, reserved: u64) -> bool {
    unsafe {
        let mut callback = module.tls_callbacks;
        while !callback.is_null() && *callback != 0 {
            // SAFETY: las funciones de la tabla de TLS tienen esta forma.
            let function: extern "system" fn(u64, u32, u64) = transmute(*callback);
            function(module.base, reason, reserved);
            callback = callback.add(1);
        }
        // La entrada del programa no es un `DllMain`.
        if module.entry == 0 || ptr::eq(module, program()) {
            return true;
        }
        // SAFETY: es el punto de entrada de una DLL, que tiene esta forma.
        let main: extern "system" fn(u64, u32, u64) -> i32 = transmute(module.entry);
        main(module.base, reason, reserved) != 0
    }
}

/// Avisa a todos los módulos de que empieza o acaba el hilo actual.
pub fn notify(reason: u32) {
    let _locked = Locked::new();
    let mut started = STARTED.lock().clone();
    if reason == THREAD_DETACH {
        started.reverse();
    }
    for module in started {
        if module.flags.load(Ordering::Relaxed) & NO_THREAD_CALLS == 0 {
            // SAFETY: el módulo está iniciado.
            unsafe { call(module, reason, 0) };
        }
    }
}

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

/// Si se está avisando a las DLL de que el programa acaba.
#[unsafe(no_mangle)]
pub extern "system" fn RtlDllShutdownInProgress() -> u8 {
    SHUTTING_DOWN.load(Ordering::Relaxed) as u8
}

/// Avisa del final del proceso, en orden inverso al de inicio.
pub fn shut_down() {
    let _locked = Locked::new();
    SHUTTING_DOWN.store(true, Ordering::Relaxed);
    let started = STARTED.lock().clone();
    for module in started.into_iter().rev() {
        // SAFETY: el módulo está iniciado.
        unsafe { call(module, PROCESS_DETACH, 1) };
    }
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

/// Llama a la función de inicio de cada módulo nuevo.
fn initialize(pending: Vec<&'static Module>) -> Result {
    for module in pending {
        if module.flags.fetch_or(ATTACHED, Ordering::Relaxed) & ATTACHED != 0 {
            continue;
        }
        STARTED.lock().push(module);
        // SAFETY: ya están enlazadas las DLL de las que depende.
        if !unsafe { call(module, PROCESS_ATTACH, 0) } {
            return Err(Status::DLL_INIT_FAILED);
        }
    }
    Ok(())
}

/// Explica en la consola por qué no se puede cargar algo.
fn report(message: &str) {
    let program = String::from_utf16_lossy(path::units(&program().base_name));
    let text = alloc::format!("{program}: {message}\r\n");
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
    let _locked = Locked::new();
    let program = register(peb.image_base, program);
    let own_path: Vec<u16> = r"C:\Windows\System32\ntdll.dll".encode_utf16().collect();
    register(&raw const OWN_BASE as u64, &own_path);

    let mut pending = Vec::new();
    link_imports(program, &mut pending)?;
    pending.push(program);
    initialize(pending)
}

/// Primer código de usuario de cada proceso. Recibe del núcleo el punto de
/// entrada del programa y el bloque de entorno.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrInitializeThunk(
    entry: extern "system" fn(*mut Peb) -> u32,
    peb: *mut Peb,
) -> ! {
    thread::attach();
    // SAFETY: todavía no hay nadie más usando el bloque.
    let status = match start(unsafe { &mut *peb }) {
        Ok(()) => entry(peb),
        Err(status) => status.0,
    };
    unsafe { thread::RtlExitUserThread(status) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrLoadDll(
    _search_path: *const u16,
    _flags: *const u32,
    name: *const UnicodeString,
    base: *mut u64,
) -> Status {
    let _locked = Locked::new();
    let mut pending = Vec::new();
    let name = path::units(unsafe { &*name });
    let folder = &name[..name.len() - file_name(name).len()];
    if !folder.is_empty() {
        FOLDERS.lock().loading.push(folder.to_vec());
    }
    let loaded = load(name, &mut pending).or_else(|status| match stand_in(name) {
        Some(real) if status == Status::DLL_NOT_FOUND && is_expected_later(name) => {
            load(&real.encode_utf16().collect::<Vec<_>>(), &mut pending)
        }
        _ => Err(status),
    });
    if !folder.is_empty() {
        FOLDERS.lock().loading.pop();
    }
    let result = loaded.and_then(|module| initialize(pending).map(|()| module));
    match result {
        Ok(module) => {
            unsafe { *base = module.base };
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
    if let Some(real) = real_name(&name) {
        name = real.encode_utf16().collect();
    }
    match find_module(&name) {
        Some(module) => {
            unsafe { *base = module.base };
            Status::SUCCESS
        }
        None => Status::DLL_NOT_FOUND,
    }
}

/// Si `name` es nulo, busca por número.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetProcedureAddress(
    base: u64,
    name: *const AnsiString,
    ordinal: u32,
    address: *mut u64,
) -> Status {
    if !MODULES.lock().iter().any(|module| module.base == base) {
        return Status::DLL_NOT_FOUND;
    }
    let _locked = Locked::new();
    let mut pending = Vec::new();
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
    let found = resolve(base, symbol, &mut pending);
    match initialize(pending).and(found) {
        Ok(found) => {
            unsafe { *address = found };
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

/// Inicio de la imagen que contiene una dirección, o cero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPcToFileHeader(pc: u64, base: *mut u64) -> u64 {
    let found = module_at(pc).map_or(0, |module| module.base);
    unsafe { *base = found };
    found
}

/// La DLL no quiere saber cuándo empiezan y acaban los hilos.
#[unsafe(no_mangle)]
pub extern "system" fn LdrDisableThreadCalloutsForDll(base: u64) -> Status {
    match module_at(base) {
        Some(module) => {
            module.flags.fetch_or(NO_THREAD_CALLS, Ordering::Relaxed);
            Status::SUCCESS
        }
        None => Status::DLL_NOT_FOUND,
    }
}

/// Que nadie cargue nada mientras tanto. Da un número con el que luego se suelta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrLockLoaderLock(
    _flags: u32,
    state: *mut u32,
    cookie: *mut u64,
) -> Status {
    const ACQUIRED: u32 = 1;
    LOADER.enter();
    unsafe {
        if !state.is_null() {
            *state = ACQUIRED;
        }
        *cookie = 1;
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrUnlockLoaderLock(_flags: u32, cookie: u64) -> Status {
    if cookie != 0 {
        LOADER.leave();
    }
    Status::SUCCESS
}
