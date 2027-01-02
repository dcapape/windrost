//! DLL loader. The kernel maps the program and `ntdll`, and starts here: the other DLLs have to be
//! loaded, the imports linked, and then it jumps to the program.
//!
//! The images are already validated and in place, so they are read directly.

use crate::strings::AnsiString;
use crate::sync::{CriticalSection, Lock};
use crate::syscalls::*;
use crate::{heap, path, peb, thread};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::libraries::{ELSEWHERE, STAND_INS};
use comun::nt::{
    CURRENT_PROCESS, IoStatus, ObjectAttributes, Peb, RuntimeFunction, Status, UnicodeString, file,
    memory,
};
use core::ffi::{CStr, c_char};
use core::mem::{offset_of, transmute};
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub mod translated;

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
pub const CASE_INSENSITIVE: u32 = 0x40;

type Result<T = ()> = core::result::Result<T, Status>;

unsafe extern "C" {
    /// Start of `ntdll` in memory; the linker defines it.
    #[link_name = "__ImageBase"]
    static OWN_BASE: u8;
}

#[repr(C)]
pub struct ListEntry {
    pub next: *mut ListEntry,
    pub previous: *mut ListEntry,
}

/// `PEB_LDR_DATA`: the module lists, which some programs walk.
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
    /// Notification functions of the TLS table, ending in zero. It can be null.
    tls_callbacks: *const u64,
}

/// Bits of `Module::flags`, with the Windows values.
const NO_THREAD_CALLS: u32 = 0x4_0000;
const ATTACHED: u32 = 0x8_0000;
/// Specific to windrost: it is only there to be read. Neither its imports are filled in nor its code
/// is run.
const ONLY_TO_READ: u32 = 0x8000_0000;

const _: () = assert!(offset_of!(Module, base) == 0x30 && offset_of!(Module, base_name) == 0x58);

/// Protects whole loads. Its holder can take it again: a DLL can load others while initializing.
static LOADER: CriticalSection = CriticalSection::new();

/// The modules, in the order they were registered. Its lock is only taken for a moment, so that
/// they can be queried when dispatching an exception.
static MODULES: Lock<Vec<&'static Module>> = Lock::new(Vec::new());
/// In the order they were initialized.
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

/// Function being looked for: by name or by number.
#[derive(Clone, Copy)]
enum Symbol<'a> {
    Name(&'a CStr),
    Ordinal(u32),
}

unsafe fn at<T>(base: u64, offset: u32) -> *const T {
    (base + offset as u64) as *const T
}

/// Optional header of a mapped image.
unsafe fn optional_header(base: u64) -> u64 {
    unsafe { base + *at::<u32>(base, 0x3C) as u64 + 24 }
}

/// Whether a mapped image has 32-bit code.
pub fn is_32(base: u64) -> bool {
    const MAGIC_32: u16 = 0x10B;
    // SAFETY: the image is already validated.
    unsafe { *(optional_header(base) as *const u16) == MAGIC_32 }
}

/// Whether a mapped image is a DLL, and not a program.
fn is_dll(base: u64) -> bool {
    const DLL: u16 = 0x2000;
    // SAFETY: the image is already validated. The characteristics go right before the optional
    // header.
    unsafe { *((optional_header(base) - 2) as *const u16) & DLL != 0 }
}

/// Position and size of one of the image's tables.
unsafe fn directory(base: u64, index: usize) -> Option<(u32, u32)> {
    unsafe {
        let header = optional_header(base);
        // In an image of 32-bit code, some of the fields before are smaller.
        let tables = if is_32(base) { 96 } else { 112 };
        if index as u32 >= *at::<u32>(header, tables - 4) {
            return None;
        }
        let (offset, size) = *at::<(u32, u32)>(header, tables + 8 * index as u32);
        (offset != 0).then_some((offset, size))
    }
}

/// Result of looking for a function: its address or the text `DLL.función` of the one it forwards
/// to.
enum Export {
    Address(u64),
    Forward(&'static CStr),
}

fn find_export(base: u64, symbol: Symbol) -> Result<Export> {
    const NOT_FOUND: Status = Status::ENTRYPOINT_NOT_FOUND;
    // SAFETY: the export table is from an already validated image.
    unsafe {
        let (offset, size) = directory(base, DIRECTORY_EXPORTS).ok_or(NOT_FOUND)?;
        let exports = &*at::<ExportDirectory>(base, offset);
        let index = match symbol {
            Symbol::Ordinal(ordinal) => ordinal.wrapping_sub(exports.ordinal_base),
            Symbol::Name(name) => {
                let names = at::<u32>(base, exports.names);
                let names = core::slice::from_raw_parts(names, exports.name_count as usize);
                // The format requires them to be sorted.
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
        // Inside the table itself there is no code, but the name of another function.
        if (offset..offset + size).contains(&function) {
            return Ok(Export::Forward(CStr::from_ptr(at(base, function))));
        }
        Ok(Export::Address(base + function as u64))
    }
}

/// The functions that have two names: the C ones used by Windows DLLs, `_o_malloc`, and the kernel
/// calls, `ZwClose`.
fn other_name(name: &CStr) -> Option<&CStr> {
    let bytes = name.to_bytes_with_nul();
    if let Some(rest) = bytes.strip_prefix(b"_o_") {
        return CStr::from_bytes_with_nul(rest).ok();
    }
    let rest = bytes.strip_prefix(b"Zw")?;
    let known: Vec<u8> = [b"Nt", rest].concat();
    // Few are looked for, and always the same ones.
    CStr::from_bytes_with_nul(known.leak()).ok()
}

fn find_by_any_name(base: u64, symbol: Symbol) -> Result<Export> {
    find_export(base, symbol).or_else(|status| match symbol {
        Symbol::Name(name) => find_export(base, Symbol::Name(other_name(name).ok_or(status)?)),
        Symbol::Ordinal(_) => Err(status),
    })
}

/// The DLL that has the functions that a loaded one lacks.
fn elsewhere(base: u64) -> Option<&'static str> {
    let modules = MODULES.lock();
    let module = modules.iter().find(|module| module.base == base)?;
    let name = path::units(&module.base_name);
    let is = |other: &str| same_name(name, &other.encode_utf16().collect::<Vec<_>>());
    let found = ELSEWHERE.into_iter().find(|(asked, _)| is(asked));
    found.map(|(_, other)| other)
}

/// Address of a function, following those that forward to another DLL.
fn resolve(base: u64, symbol: Symbol, pending: &mut Vec<&'static Module>) -> Result<u64> {
    let mut found = find_by_any_name(base, symbol).or_else(|status| {
        let (Symbol::Name(_), Some(other)) = (symbol, elsewhere(base)) else {
            return Err(status);
        };
        let other: Vec<u16> = other.encode_utf16().collect();
        find_by_any_name(load(&other, pending)?.base, symbol)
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

/// Function table of the image that contains an address: the start of the image, the table and how
/// many there are.
pub fn function_table(pc: u64) -> Option<(u64, *const RuntimeFunction, usize)> {
    let module = module_at(pc)?;
    // SAFETY: it is an already validated image.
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

/// A function of `kernel32`, which is always loaded, or zero.
pub fn from_kernel32(name: &CStr) -> u64 {
    from_loaded("kernel32.dll", name)
}

/// A function of a DLL that may not be loaded: then, zero.
pub fn from_loaded(library: &str, name: &CStr) -> u64 {
    let library: Vec<u16> = library.encode_utf16().collect();
    let module = find_module(&library);
    let found = module.map(|module| resolve(module.base, Symbol::Name(name), &mut Vec::new()));
    found.and_then(Result::ok).unwrap_or(0)
}

/// Where each module is, how much it takes up and what it is called.
pub fn each_module(mut visit: impl FnMut(u64, u32, &[u16])) {
    let modules = MODULES.lock().clone();
    for module in modules {
        visit(module.base, module.size, path::units(&module.full_name));
    }
}

/// Many programs look for functions in it without loading it, because on Windows it always is.
const KERNEL_BASE: &str = "kernelbase.dll";
const CPP_LIBRARY: &str = "msvcp140.dll";
const SYSTEM: &str = r"C:\Windows\System32\";

/// Real name of the DLLs that on Windows are just another name for a system one.
fn real_name(name: &[u16]) -> Option<&'static str> {
    let starts = |prefix: &str| {
        let prefix: Vec<u16> = prefix.encode_utf16().collect();
        name.len() > prefix.len() && same_name(&name[..prefix.len()], &prefix)
    };
    let is = |other: &str| same_name(name, &other.encode_utf16().collect::<Vec<_>>());
    let any = |prefixes: &[&str]| prefixes.iter().any(|prefix| starts(prefix));
    // The functions that are in `kernelbase.dll` and not in `kernel32.dll`.
    if is(KERNEL_BASE) || starts("api-ms-win-core-synch-l1-2-") {
        Some(KERNEL_BASE)
    } else if is("ole32.dll")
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
    } else if starts("ext-ms-win-shell32-") {
        Some("shell32.dll")
    } else if starts("api-ms-win-core-version-") || starts("api-ms-win-downlevel-version-") {
        Some("version.dll")
    } else if starts("api-ms-win-mm-") {
        Some("winmm.dll")
    } else if [
        "xaudio2_7.dll",
        "xaudio2_8.dll",
        "xaudio2_9redist.dll",
        "x3daudio1_7.dll",
        "xapofx1_5.dll",
    ]
    .into_iter()
    .any(is)
    {
        // The same functions, with the same arguments.
        Some("xaudio2_9.dll")
    } else if is("ddraw.dll") || is("d3d9.dll") {
        Some("user32.dll")
    } else if is("riched20.dll") || is("riched32.dll") {
        // The older versions of the same control, which has the classes of all of them.
        Some("msftedit.dll")
    } else if is("propsys.dll") {
        Some("oleaut32.dll")
    } else if is("shlwapi.dll") || is("shcore.dll") || is("winhttp.dll") || is("shfolder.dll") {
        Some("shell32.dll")
    } else if is("bcrypt.dll") || is("ncrypt.dll") || is("cryptui.dll") {
        Some("crypt32.dll")
    } else if is("sspicli.dll") || is("security.dll") {
        Some("secur32.dll")
    } else if is("dhcpcsvc.dll") || is("dhcpcsvc6.dll") || is("wlanapi.dll") {
        Some("iphlpapi.dll")
    } else if is("dnsapi.dll") || is("qwave.dll") {
        Some("ws2_32.dll")
    } else if [
        "mf.dll",
        "mfcore.dll",
        "mfmediaengine.dll",
        "mfplay.dll",
        "mfreadwrite.dll",
        "evr.dll",
        // Its decoders and what goes from one format to another.
        "colorcnv.dll",
        "mp3dmod.dll",
        "msauddecmft.dll",
        "msmpeg2adec.dll",
        "msmpeg2vdec.dll",
        "msvproc.dll",
        "resampledmo.dll",
    ]
    .into_iter()
    .any(is)
    {
        Some("mfplat.dll")
    } else if starts("api-ms-win-crt-")
        || [
            "ucrtbase.dll",
            "vcruntime140.dll",
            // Only `__CxxFrameHandler4`.
            "vcruntime140_1.dll",
        ]
        .into_iter()
        .any(is)
    {
        Some("msvcrt.dll")
    } else if [
        "msvcp140_1.dll",
        "msvcp140_2.dll",
        "msvcp140_atomic_wait.dll",
        "msvcp140_codecvt_ids.dll",
    ]
    .into_iter()
    .any(is)
    {
        Some(CPP_LIBRARY)
    } else if starts("api-ms-win-")
        || starts("ext-ms-win-advapi32-")
        || [
            "advapi32.dll",
            "userenv.dll",
            "bcryptprimitives.dll",
            // The processes and the counters that system monitors ask for.
            "psapi.dll",
            "pdh.dll",
            "powrprof.dll",
            "setupapi.dll",
            "cfgmgr32.dll",
            "netapi32.dll",
            "newdev.dll",
            "hid.dll",
            "winusb.dll",
            "authz.dll",
            "avrt.dll",
            "bluetoothapis.dll",
            "bthprops.cpl",
            "credui.dll",
            "cryptsp.dll",
            "imagehlp.dll",
            "mpr.dll",
            "normaliz.dll",
            "winscard.dll",
        ]
        .into_iter()
        .any(is)
    {
        Some("kernel32.dll")
    } else {
        None
    }
}

/// The DLL that has the few functions of another one that exist in windrost. It is only valid for
/// programs that say in their file which ones they are going to use, at startup or later: for one
/// that looks for it on its own to see what it has, it is better that it is missing. If the program
/// brings its own, that one is used.
fn stand_in(name: &[u16]) -> Option<&'static str> {
    let is = |other: &str| same_name(name, &other.encode_utf16().collect::<Vec<_>>());
    let found = STAND_INS.into_iter().find(|(asked, _)| is(asked));
    found.map(|(_, real)| real)
}

/// Does any loaded module say that it will ask for this DLL when it needs it?
fn is_expected_later(name: &[u16]) -> bool {
    /// Start of `IMAGE_DELAYLOAD_DESCRIPTOR`.
    #[repr(C)]
    struct Descriptor {
        attributes: u32,
        library: u32,
        rest: [u32; 6],
    }
    /// The numbers are distances from the start of the image.
    const RELATIVE: u32 = 1;
    let modules = MODULES.lock();
    let mut modules = modules.iter();
    modules.any(|module| {
        // SAFETY: the tables are from an already validated image, and end in an empty slot.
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

/// Windows DLLs that windrost may not have. A program that asks for them starts anyway, and only ends
/// if it gets to use one of their functions.
const OPTIONAL: [&str; 24] = [
    "cabinet",
    "cfgmgr32",
    "comctl32",
    "comdlg32",
    "crypt32",
    "dbghelp",
    "dwrite",
    "gdi32",
    "iphlpapi",
    "msi",
    "mswsock",
    "oleaut32",
    "opengl32",
    "propsys",
    "secur32",
    "sensapi",
    "shell32",
    "shlwapi",
    "uiautomationcore",
    "user32",
    "wininet",
    "wintrust",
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

/// Registers an image in the module lists.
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
    // SAFETY: the image is valid, and the lists are prepared in `start`.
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

/// The folders to look for DLLs in that the program adds.
struct Folders {
    /// The one from `SetDllDirectory`, which goes before the system ones.
    first: Option<Vec<u16>>,
    /// Those from `AddDllDirectory`, with the number used to remove them.
    more: Vec<(u64, Vec<u16>)>,
    /// Those of the DLLs being loaded by their path: what they need may be next to them.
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

/// Without text, as at the beginning.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrSetDllDirectory(folder: *const UnicodeString) -> Status {
    let folder = path::units(unsafe { &*folder }).to_vec();
    FOLDERS.lock().first = (!folder.is_empty()).then_some(folder);
    Status::SUCCESS
}

/// Copies the text if it fits. The structure always comes out with its length.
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

/// Maps a DLL from disk.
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
    // SAFETY: all the pointers are valid during each call.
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
        // A debugger looks there for the name of what is mapped.
        let place = crate::teb()
            .cast::<u8>()
            .add(comun::nt::Teb::ARBITRARY as usize);
        let place = place.cast::<*const u16>();
        let path: Vec<u16> = dos_path.iter().copied().chain([0]).collect();
        let before = place.replace(path.as_ptr());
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
        *place = before;
        NtClose(section);
        status.ok()?;
    }
    Ok(base)
}

/// Loads a DLL and all those it needs, if they were not loaded already. The new ones are added to
/// `pending`, after the ones they depend on.
fn load(name: &[u16], pending: &mut Vec<&'static Module>) -> Result<&'static Module> {
    let module = find_or_map(name)?;
    // Programs stay as they are, as on Windows: their entry point is not a `DllMain`, and calling
    // it would start them inside this process.
    if module.flags.load(Ordering::Relaxed) & ONLY_TO_READ != 0 && is_dll(module.base) {
        module.flags.fetch_and(!ONLY_TO_READ, Ordering::Relaxed);
        link_imports(module, pending)?;
        pending.push(module);
    }
    Ok(module)
}

/// The module with that name. If it was not there, it is mapped, only to be read.
fn find_or_map(name: &[u16]) -> Result<&'static Module> {
    let mut name = name.to_vec();
    if !file_name(&name).contains(&(b'.' as u16)) {
        name.extend(".dll".encode_utf16());
    }
    let mut candidates: Vec<Vec<u16>> = Vec::new();
    let mut last = None;
    if let Some(module) = translated::find(&name)? {
        return Ok(module);
    }
    if let Some(real) = real_name(file_name(&name)) {
        let wide: Vec<u16> = real.encode_utf16().collect();
        // The companions of the C++ library are inside the one of windrost, but not inside that of
        // Microsoft: a program that brings it also brings them, like Zoom.
        if real == CPP_LIBRARY && !same_name(file_name(&name), &wide) {
            let library = find_or_map(&wide)?;
            if is_incomplete(library) {
                return Ok(library);
            }
            name = file_name(&name).to_vec();
            last = Some([SYSTEM, real].concat().encode_utf16().collect());
        } else {
            name = wide;
        }
    }
    if let Some(module) = find_module(file_name(&name)) {
        return Ok(module);
    }

    if file_name(&name).len() != name.len() {
        candidates.push(name);
    } else {
        // First next to the program and then in the system folder, except `kernel32` and
        // `kernelbase`, which are always the system ones.
        let program = path::units(&program().full_name);
        let folder = &program[..program.len() - file_name(program).len()];
        let is = |other: &str| same_name(&name, &other.encode_utf16().collect::<Vec<_>>());
        if !is("kernel32.dll") && !is(KERNEL_BASE) {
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
        let system: Vec<u16> = SYSTEM.encode_utf16().collect();
        candidates.push([&system[..], &name].concat());
        candidates.extend(folders.more.iter().map(|(_, folder)| inside(folder)));
        drop(folders);
        // Finally, the folders of `PATH`, as on Windows.
        let folders = path::search_path();
        let folders = folders.split(|&c| c == b';' as u16);
        for folder in folders.filter(|folder| !folder.is_empty()) {
            candidates.push([folder, &[b'\\' as u16], &name].concat());
        }
    }

    let candidates: Vec<Vec<u16>> = candidates.into_iter().chain(last).collect();
    map_first(&candidates, |base, path| {
        // The 64-bit ones of others do not know that a program can be of 32 bits.
        !translated::is_active() || is_32(base) || is_of_system(path)
    })?
    .ok_or(Status::DLL_NOT_FOUND)
}

/// Maps the first of those files that exists and is valid, only to be read.
fn map_first(
    candidates: &[Vec<u16>],
    is_valid: impl Fn(u64, &[u16]) -> bool,
) -> Result<Option<&'static Module>> {
    let mut is_wrong = false;
    for candidate in candidates {
        match map_file(candidate) {
            Ok(base) if is_valid(base, candidate) => {
                let module = register(base, candidate);
                module.flags.fetch_or(ONLY_TO_READ, Ordering::Relaxed);
                return Ok(Some(module));
            }
            Ok(base) => {
                is_wrong = true;
                // SAFETY: nobody knows that it is there.
                unsafe { NtUnmapViewOfSection(CURRENT_PROCESS, base) };
            }
            Err(Status::OBJECT_NAME_NOT_FOUND | Status::OBJECT_PATH_NOT_FOUND) => {}
            Err(error) => return Err(error),
        }
    }
    match is_wrong {
        true => Err(Status::INVALID_IMAGE_FORMAT),
        false => Ok(None),
    }
}

/// Writes in the image the addresses of the functions it imports.
fn link_imports(module: &'static Module, pending: &mut Vec<&'static Module>) -> Result {
    let base = module.base;
    // SAFETY: the tables are from an already validated image.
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

            let addresses = base + (*descriptor).addresses as u64;
            // Some linkers only fill in the second table.
            let names = match (*descriptor).names {
                0 => addresses,
                names => base + names as u64,
            };
            let is_32 = is_32(base);
            let size = if is_32 { 4 } else { 8 };
            let value_at = |i: usize| match is_32 {
                true => {
                    let value = *((names + i as u64 * 4) as *const u32) as u64;
                    value & 0x7FFF_FFFF | (value >> 31) << 63
                }
                false => *((names + i as u64 * 8) as *const u64),
            };
            let count = (0..).find(|&i| value_at(i) == 0).unwrap_or(0);
            let old = protect(addresses, count * size, memory::READ_WRITE)?;
            for i in 0..count {
                let value = value_at(i);
                let symbol = if value & BY_ORDINAL != 0 {
                    Symbol::Ordinal(value as u32 & 0xFFFF)
                } else {
                    // The name is preceded by a two-byte hint.
                    Symbol::Name(CStr::from_ptr(at::<c_char>(base, value as u32 + 2)))
                };
                let found = match module {
                    Some(module) => resolve(module.base, symbol, pending),
                    None => Err(Status::ENTRYPOINT_NOT_FOUND),
                };
                let found = match (is_32, module) {
                    (true, Some(module)) => translated::link(module.base, symbol, found),
                    _ => found,
                };
                let address = found.or_else(|status| {
                    let library = library.to_string_lossy();
                    let missing = match symbol {
                        Symbol::Name(name) => {
                            alloc::format!("{} en {library}", name.to_string_lossy())
                        }
                        Symbol::Ordinal(n) => alloc::format!("el n.º {n} en {library}"),
                    };
                    if module.is_none_or(is_incomplete) {
                        let stub = stub(missing);
                        return Ok(if is_32 { translated::plain(stub) } else { stub });
                    }
                    report(&alloc::format!("no se encuentra {missing}"));
                    Err(status)
                })?;
                match is_32 {
                    true => *((addresses + i as u64 * 4) as *mut u32) = address as u32,
                    false => *((addresses + i as u64 * 8) as *mut u64) = address,
                }
            }
            protect(addresses, count * size, old)?;
            descriptor = descriptor.add(1);
        }
    }
    Ok(())
}

/// Is it a windrost DLL that may lack functions of the Windows one? The missing ones only count as an
/// error if the program gets to use them.
fn is_incomplete(module: &Module) -> bool {
    is_of_system(path::units(&module.full_name)) && !is_32(module.base)
}

fn is_of_system(path: &[u16]) -> bool {
    let system: Vec<u16> = SYSTEM.encode_utf16().collect();
    path.len() > system.len() && same_name(&path[..system.len()], &system)
}

/// Creates a function that, when called, explains what is missing and terminates the process.
fn stub(missing: String) -> u64 {
    /// `mov rcx, texto; mov rax, función; sub rsp, 40; call rax`.
    const CODE: usize = 32;
    static FREE: Lock<(u64, usize)> = Lock::new((0, 0));

    extern "system" fn explain(missing: &String) -> ! {
        report(&alloc::format!(
            "falta {missing}, que windrost aún no tiene"
        ));
        // SAFETY: it has no requirements.
        unsafe { crate::thread::RtlExitUserProcess(Status::ENTRYPOINT_NOT_FOUND.0) }
    }

    let mut free = FREE.lock();
    if free.1 < CODE {
        let (mut base, mut size) = (0, 0x1_0000);
        // SAFETY: the pointers are valid during the call.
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
    // SAFETY: it is own memory, with room for the code.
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

/// Gives a module its thread-local storage index, if it uses it.
unsafe fn prepare_tls(module: &Module) {
    unsafe {
        let Some((offset, _)) = directory(module.base, DIRECTORY_TLS) else {
            return;
        };
        if is_32(module.base) {
            let callbacks = translated::add_tls(module.base + offset as u64);
            (&raw const module.tls_callbacks)
                .cast_mut()
                .write(callbacks);
            return;
        }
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

/// Notifies a module that the process or a thread starts or ends.
unsafe fn call(module: &Module, reason: u32, reserved: u64) -> bool {
    unsafe {
        if is_32(module.base) {
            // The program's entry point is not a `DllMain`.
            let is_program = ptr::eq(module, program());
            let entry = if is_program { 0 } else { module.entry };
            let callbacks = module.tls_callbacks as u64;
            return translated::notify(module.base, entry, callbacks, reason, reserved);
        }
        let mut callback = module.tls_callbacks;
        while !callback.is_null() && *callback != 0 {
            // SAFETY: the functions of the TLS table have this form.
            let function: extern "system" fn(u64, u32, u64) = transmute(*callback);
            function(module.base, reason, reserved);
            callback = callback.add(1);
        }
        // The program's entry point is not a `DllMain`.
        if module.entry == 0 || ptr::eq(module, program()) {
            return true;
        }
        // SAFETY: it is the entry point of a DLL, which has this form.
        let main: extern "system" fn(u64, u32, u64) -> i32 = transmute(module.entry);
        main(module.base, reason, reserved) != 0
    }
}

/// Notifies all modules that the current thread starts or ends.
pub fn notify(reason: u32) {
    let _locked = Locked::new();
    let mut started = STARTED.lock().clone();
    if reason == THREAD_DETACH {
        started.reverse();
    }
    for module in started {
        if module.flags.load(Ordering::Relaxed) & NO_THREAD_CALLS == 0 {
            // SAFETY: the module is initialized.
            unsafe { call(module, reason, 0) };
        }
    }
}

static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

/// Whether the DLLs are being notified that the program is ending.
#[unsafe(no_mangle)]
pub extern "system" fn RtlDllShutdownInProgress() -> u8 {
    SHUTTING_DOWN.load(Ordering::Relaxed) as u8
}

/// Notifies the end of the process, in the reverse order of initialization.
pub fn shut_down() {
    let _locked = Locked::new();
    SHUTTING_DOWN.store(true, Ordering::Relaxed);
    let started = STARTED.lock().clone();
    for module in started.into_iter().rev() {
        // SAFETY: the module is initialized.
        unsafe { call(module, PROCESS_DETACH, 1) };
    }
}

/// Changes the protection of an address table and returns the previous one.
fn protect(table: u64, size: usize, protection: u32) -> Result<u32> {
    let (mut base, mut size, mut old) = (table, (size as u64).max(1), 0);
    // SAFETY: the pointers are valid; only the table is touched.
    unsafe {
        NtProtectVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, protection, &mut old).ok()?;
    }
    Ok(old)
}

/// Calls the initialization function of each new module.
fn initialize(pending: Vec<&'static Module>) -> Result {
    for module in pending {
        if module.flags.fetch_or(ATTACHED, Ordering::Relaxed) & ATTACHED != 0 {
            continue;
        }
        STARTED.lock().push(module);
        tell_watchers(module);
        // SAFETY: the DLLs it depends on are already linked.
        if !unsafe { call(module, PROCESS_ATTACH, 0) } {
            return Err(Status::DLL_INIT_FAILED);
        }
    }
    Ok(())
}

/// Those that want to know which DLLs are loaded. None is ever unloaded.
static WATCHERS: Lock<Vec<Watcher>> = Lock::new(Vec::new());

/// `LDR_DLL_LOADED_NOTIFICATION_DATA`.
#[repr(C)]
struct Loaded {
    flags: u32,
    full_name: *const UnicodeString,
    base_name: *const UnicodeString,
    base: u64,
    size: u32,
}

#[derive(Clone, Copy)]
struct Watcher {
    cookie: u64,
    call: unsafe extern "system" fn(u32, *const Loaded, u64),
    context: u64,
}

fn tell_watchers(module: &'static Module) {
    const LOADED: u32 = 1;
    let data = Loaded {
        flags: 0,
        full_name: &module.full_name,
        base_name: &module.base_name,
        base: module.base,
        size: module.size,
    };
    // They can register others or remove themselves.
    let watchers = WATCHERS.lock().clone();
    for one in watchers {
        // SAFETY: the program guarantees its function.
        unsafe { (one.call)(LOADED, &data, one.context) };
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn LdrRegisterDllNotification(
    flags: u32,
    call: unsafe extern "system" fn(u32, *const Loaded, u64),
    context: u64,
    cookie: *mut u64,
) -> Status {
    static LAST: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
    if flags != 0 || cookie.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let new = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    WATCHERS.lock().push(Watcher {
        cookie: new,
        call,
        context,
    });
    unsafe { *cookie = new };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
extern "system" fn LdrUnregisterDllNotification(cookie: u64) -> Status {
    let _locked = Locked::new();
    let mut watchers = WATCHERS.lock();
    let before = watchers.len();
    watchers.retain(|one| one.cookie != cookie);
    match watchers.len() < before {
        true => Status::SUCCESS,
        false => Status::DLL_NOT_FOUND,
    }
}

/// Explains on the console why something cannot be loaded.
fn report(message: &str) {
    let program = String::from_utf16_lossy(path::units(&program().base_name));
    let text = alloc::format!("{program}: {message}\r\n");
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the string is valid during the call.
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
    // SAFETY: an empty list points to itself.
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

    // SAFETY: the kernel fills in the process parameters.
    let program = path::units(unsafe { &(*peb.parameters).image_path });
    let _locked = Locked::new();
    let program = register(peb.image_base, program);
    let own_path: Vec<u16> = r"C:\Windows\System32\ntdll.dll".encode_utf16().collect();
    register(&raw const OWN_BASE as u64, &own_path);

    if is_32(program.base) {
        translated::start()?;
    }
    let mut pending = Vec::new();
    link_imports(program, &mut pending)?;
    pending.push(program);
    if crate::debug::is_being_debugged() {
        // Everything is in its place, and nothing has started yet.
        crate::debugger::stop();
    }
    initialize(pending)
}

/// Whether the program has been prepared: not yet, someone is on it or yes.
static PREPARED: AtomicU32 = AtomicU32::new(0);
static HAS_MAIN: AtomicBool = AtomicBool::new(false);

pub fn has_main_thread() -> bool {
    HAS_MAIN.load(Ordering::Relaxed)
}

/// The first thread to arrive prepares the program. It is almost always its own, but another
/// program can put one there before that one starts.
pub fn start_if_needed() -> Result {
    const READY: u32 = 2;
    let first = PREPARED.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
    if first.is_ok() {
        // SAFETY: nobody else is using the block yet.
        start(unsafe { &mut *crate::peb() })?;
        PREPARED.store(READY, Ordering::Release);
    }
    Ok(())
}

/// First user code of each process. It receives from the kernel the program's entry point and the
/// environment block.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrInitializeThunk(
    entry: extern "system" fn(*mut Peb) -> u32,
    peb: *mut Peb,
) -> ! {
    thread::attach();
    HAS_MAIN.store(true, Ordering::Relaxed);
    let result = start_if_needed();
    while result.is_ok() && PREPARED.load(Ordering::Acquire) == 1 {
        // Another one is still on it.
        const SHORT: i64 = -10_000;
        unsafe { crate::syscalls::NtDelayExecution(0, &SHORT) };
    }
    let status = match result {
        Ok(()) if translated::is_active() => translated::run(entry as usize as u64),
        Ok(()) => entry(peb),
        Err(status) => status.0,
    };
    unsafe { thread::RtlExitUserThread(status) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrLoadDll(
    _search_path: *const u16,
    flags: *const u32,
    name: *const UnicodeString,
    base: *mut u64,
) -> Status {
    /// `IMAGE_FILE_EXECUTABLE_IMAGE`, which is how `DONT_RESOLVE_DLL_REFERENCES` arrives.
    const AS_A_PROGRAM: u32 = 2;
    let only_to_read = !flags.is_null() && unsafe { *flags } & AS_A_PROGRAM != 0;
    let _locked = Locked::new();
    let mut pending = Vec::new();
    let name = path::units(unsafe { &*name });
    let folder = &name[..name.len() - file_name(name).len()];
    if !folder.is_empty() {
        FOLDERS.lock().loading.push(folder.to_vec());
    }
    let mut get = |name: &[u16]| match only_to_read {
        true => find_or_map(name),
        false => load(name, &mut pending),
    };
    let loaded = get(name).or_else(|status| match stand_in(name) {
        Some(real)
            if status == Status::DLL_NOT_FOUND
                && (is_expected_later(name) || translated::has_stand_in(name)) =>
        {
            get(&real.encode_utf16().collect::<Vec<_>>())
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
    // The companions that the program brings have their own name.
    if let Some(real) = real_name(&name).filter(|_| find_module(&name).is_none()) {
        name = real.encode_utf16().collect();
    }
    if let Some(module) = find_module(&name) {
        unsafe { *base = module.base };
        return Status::SUCCESS;
    }
    if !same_name(&name, &KERNEL_BASE.encode_utf16().collect::<Vec<_>>()) {
        return Status::DLL_NOT_FOUND;
    }
    // It is loaded the first time that someone asks for it.
    let _locked = Locked::new();
    let mut pending = Vec::new();
    let loaded = load(&name, &mut pending);
    match loaded.and_then(|module| initialize(pending).map(|()| module)) {
        Ok(module) => {
            unsafe { *base = module.base };
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

/// If `name` is null, looks up by number.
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
            let found = match symbol {
                Symbol::Name(name) => translated::export(base, name, found),
                Symbol::Ordinal(_) => found,
            };
            unsafe { *address = found };
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

/// Start of the image that contains an address, or zero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPcToFileHeader(pc: u64, base: *mut u64) -> u64 {
    let found = module_at(pc).map_or(0, |module| module.base);
    unsafe { *base = found };
    found
}

/// The DLL does not want to know when threads start and end.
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

/// So that nobody loads anything in the meantime. Gives a number with which it is later released.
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

/// The DLLs are never unloaded: it is enough that it exists.
fn exists(base: u64) -> Status {
    match MODULES.lock().iter().any(|module| module.base == base) {
        true => Status::SUCCESS,
        false => Status::DLL_NOT_FOUND,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrAddRefDll(_flags: u32, base: u64) -> Status {
    exists(base)
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrUnloadDll(base: u64) -> Status {
    exists(base)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetDllHandleEx(
    _flags: u32,
    search_path: *const u16,
    options: *const u32,
    name: *const UnicodeString,
    base: *mut u64,
) -> Status {
    let mut found = 0;
    let status = unsafe { LdrGetDllHandle(search_path, options, name, &mut found) };
    if status.is_success() && !base.is_null() {
        unsafe { *base = found };
    }
    status
}

/// Zero is the program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetDllFullName(base: u64, target: *mut UnicodeString) -> Status {
    let module = {
        let modules = MODULES.lock();
        let mut all = modules.iter().copied();
        all.find(|module| base == 0 || module.base == base)
    };
    match module {
        Some(module) => {
            let name = path::units(&module.full_name);
            unsafe {
                let target = &mut *target;
                let room = target.maximum_length as usize / 2;
                let fits = name.len().min(room);
                let buffer = target.buffer;
                buffer.copy_from_nonoverlapping(name.as_ptr(), fits);
                if fits < room {
                    *buffer.add(fits) = 0;
                }
                target.length = fits as u16 * 2;
            }
            match name.len() * 2 > unsafe { (*target).maximum_length } as usize {
                true => Status(0xC000_0023),
                false => Status::SUCCESS,
            }
        }
        None => Status::DLL_NOT_FOUND,
    }
}

/// The entry of `LDR_DATA_TABLE_ENTRY` of the image that contains an address.
#[unsafe(no_mangle)]
unsafe extern "system" fn LdrFindEntryForAddress(
    address: u64,
    target: *mut *const Module,
) -> Status {
    match module_at(address) {
        Some(module) => {
            unsafe { *target = module };
            Status::SUCCESS
        }
        None => Status(0x8000_001A), // STATUS_NO_MORE_ENTRIES
    }
}

/// Until the function says to stop.
#[unsafe(no_mangle)]
unsafe extern "system" fn LdrEnumerateLoadedModules(
    reserved: u64,
    call: Option<unsafe extern "system" fn(*const Module, u64, *mut u8)>,
    context: u64,
) -> Status {
    let (0, Some(call)) = (reserved, call) else {
        return Status::INVALID_PARAMETER;
    };
    let _locked = Locked::new();
    let modules = MODULES.lock().clone();
    for module in modules {
        let mut stop = 0;
        unsafe { call(module, context, &mut stop) };
        if stop != 0 {
            break;
        }
    }
    Status::SUCCESS
}
