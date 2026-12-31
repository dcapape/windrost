//! `dbghelp`: walking the stack and naming addresses. There are no symbol files to read, so the
//! names are those of the functions each DLL exports, and nothing is known about line numbers,
//! which is what Windows says when it does not find them.

use crate::memory::VirtualQuery;
use crate::module::{GetModuleFileNameW, GetModuleHandleW};
use crate::text::{copy_text, to_wide, wide};
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Context, MemoryBasicInformation, memory};
use comun::user::Lock;
use core::ffi::CStr;
use core::mem::offset_of;
use core::sync::atomic::{AtomicU32, Ordering};

const INVALID_ADDRESS: u32 = 487;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, history: u64) -> *const [u32; 3];
    fn RtlVirtualUnwind(
        kind: u32,
        base: u64,
        pc: u64,
        function: *const [u32; 3],
        context: *mut Context,
        data: *mut u64,
        frame: *mut u64,
        pointers: u64,
    ) -> u64;
    fn RtlPcToFileHeader(pc: u64, base: *mut u64) -> u64;
}

// --- Preparing the search ---

static OPTIONS: AtomicU32 = AtomicU32::new(0);
/// Where to look for symbol files. It is only remembered.
static SEARCH_PATH: Lock<Vec<u16>> = Lock::new(Vec::new());

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymInitializeW(_process: u64, path: *const u16, _all: Bool) -> Bool {
    if !path.is_null() {
        *SEARCH_PATH.lock() = unsafe { wide(path) }.to_vec();
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymInitialize(process: u64, path: *const u8, all: Bool) -> Bool {
    unsafe { SymInitializeW(process, crate::text::pointer(&to_wide(path)), all) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SymCleanup(_process: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SymRefreshModuleList(_process: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SymSetOptions(options: u32) -> u32 {
    OPTIONS.store(options, Ordering::Relaxed);
    options
}

#[unsafe(no_mangle)]
pub extern "system" fn SymGetOptions() -> u32 {
    OPTIONS.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymSetSearchPathW(process: u64, path: *const u16) -> Bool {
    unsafe { SymInitializeW(process, path, FALSE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymGetSearchPathW(
    _process: u64,
    target: *mut u16,
    size: u32,
) -> Bool {
    let path = SEARCH_PATH.lock().clone();
    if target.is_null() || size == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let count = path.len().min(size as usize - 1);
    unsafe { copy_text(&path[..count], target, size) };
    TRUE
}

/// The modules are already known: gives the one that starts there.
#[unsafe(no_mangle)]
pub extern "system" fn SymLoadModuleExW(
    _process: u64,
    _file: u64,
    _image: *const u16,
    _name: *const u16,
    base: u64,
    _size: u32,
    _data: u64,
    _flags: u32,
) -> u64 {
    base
}

// --- Nombres ---

/// `SYMBOL_INFO`; the character type varies. The name continues behind.
#[repr(C)]
pub struct Symbol<T> {
    struct_size: u32,
    kind: u32,
    reserved: [u64; 2],
    index: u32,
    size: u32,
    module: u64,
    flags: u32,
    value: u64,
    address: u64,
    register: u32,
    scope: u32,
    tag: u32,
    length: u32,
    capacity: u32,
    name: [T; 1],
}

unsafe fn at<T: Copy>(base: u64, offset: u32) -> T {
    unsafe { ((base + offset as u64) as *const T).read_unaligned() }
}

/// Where the header of an image is and where the requested part of its directory is.
unsafe fn directory(base: u64, index: u32) -> (u32, u32) {
    const HEADER_AT: u32 = 0x3C;
    const DIRECTORY_AT: u32 = 0x88;
    unsafe {
        let header: u32 = at(base, HEADER_AT);
        at(base, header + DIRECTORY_AT + index * 8)
    }
}

fn module_of(address: u64) -> Option<u64> {
    let mut base = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { RtlPcToFileHeader(address, &mut base) };
    (base != 0).then_some(base)
}

/// The exported function that starts closest, below the address: where it is and what it is called.
/// It cannot lie before the start of the function that contains the address, if that is known: that
/// one has no name.
fn nearest(base: u64, address: u64) -> Option<(u64, &'static CStr)> {
    let wanted = (address - base) as u32;
    // SAFETY: the image is loaded and the loader has checked its table.
    unsafe {
        let (offset, _) = directory(base, 0);
        if offset == 0 {
            return None;
        }
        let count: u32 = at(base, offset + 24);
        let functions: u32 = at(base, offset + 28);
        let names: u32 = at(base, offset + 32);
        let ordinals: u32 = at(base, offset + 36);
        let start = |index: u32| -> u32 {
            let ordinal: u16 = at(base, ordinals + index * 2);
            at(base, functions + ordinal as u32 * 4)
        };
        let candidates = (0..count).map(|index| (start(index), index));
        let (found, index) = candidates.filter(|&(start, _)| start <= wanted).max()?;
        let mut image = 0;
        let function = RtlLookupFunctionEntry(address, &mut image, 0);
        if !function.is_null() && found < (*function)[0] {
            return None;
        }
        let name: u32 = at(base, names + index * 4);
        let name = CStr::from_ptr((base + name as u64) as *const _);
        Some((base + found as u64, name))
    }
}

unsafe fn describe<T: Copy + Default>(
    address: u64,
    distance: *mut u64,
    target: *mut Symbol<T>,
    convert: impl Fn(u8) -> T,
) -> Bool {
    const EXPORTED: u32 = 0x200;
    const PUBLIC_SYMBOL: u32 = 10;
    let found = module_of(address).and_then(|base| Some((base, nearest(base, address)?)));
    let Some((base, (start, name))) = found else {
        return fail(INVALID_ADDRESS);
    };
    let name: Vec<T> = name.to_bytes().iter().map(|&c| convert(c)).collect();
    unsafe {
        if !distance.is_null() {
            *distance = address - start;
        }
        let capacity = (*target).capacity;
        (&raw mut (*target).kind).write(0);
        (*target).size = 0;
        (*target).module = base;
        (*target).flags = EXPORTED;
        (*target).value = 0;
        (*target).address = start;
        (*target).tag = PUBLIC_SYMBOL;
        (*target).length = name.len() as u32;
        if capacity > 0 {
            let count = name.len().min(capacity as usize - 1);
            let text = target.cast::<u8>().add(offset_of!(Symbol<T>, name)).cast();
            copy_text(&name[..count], text, capacity);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymFromAddr(
    _process: u64,
    address: u64,
    distance: *mut u64,
    target: *mut Symbol<u8>,
) -> Bool {
    unsafe { describe(address, distance, target, |c| c) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymFromAddrW(
    _process: u64,
    address: u64,
    distance: *mut u64,
    target: *mut Symbol<u16>,
) -> Bool {
    unsafe { describe(address, distance, target, |c| c as u16) }
}

macro_rules! no_lines {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(
            _process: u64,
            _address: u64,
            _distance: *mut u32,
            _line: u64,
        ) -> Bool {
            fail(INVALID_ADDRESS)
        }
    )* };
}

no_lines! { SymGetLineFromAddr64 SymGetLineFromAddrW64 }

/// With nobody to decode it, the name stays as it is: that is also what Windows does with the ones
/// it does not recognize.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnDecorateSymbolName(
    name: *const u8,
    target: *mut u8,
    size: u32,
    _flags: u32,
) -> u32 {
    if name.is_null() || target.is_null() || size == 0 {
        return fail(error::INVALID_PARAMETER) as u32;
    }
    let name = unsafe { CStr::from_ptr(name.cast()) }.to_bytes();
    let count = name.len().min(size as usize - 1);
    unsafe { copy_text(&name[..count], target, size) }
}

// --- Modules ---

/// `IMAGEHLP_MODULE64`, up to where its first version reached.
#[repr(C)]
pub struct Module {
    struct_size: u32,
    base: u64,
    size: u32,
    timestamp: u32,
    checksum: u32,
    symbols: u32,
    kind: u32,
    name: [u8; 32],
    image: [u8; 256],
    loaded_image: [u8; 256],
}

#[unsafe(no_mangle)]
pub extern "system" fn SymGetModuleBase64(_process: u64, address: u64) -> u64 {
    match module_of(address) {
        Some(base) => base,
        None => fail(INVALID_ADDRESS) as u64,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymGetModuleInfo64(
    _process: u64,
    address: u64,
    target: *mut Module,
) -> Bool {
    const EXPORT_SYMBOLS: u32 = 4;
    let Some(base) = module_of(address) else {
        return fail(INVALID_ADDRESS);
    };
    if (unsafe { (*target).struct_size } as usize) < offset_of!(Module, image) {
        return fail(error::INVALID_PARAMETER);
    }
    let mut path = [0; 260];
    unsafe {
        let length = GetModuleFileNameW(base, path.as_mut_ptr(), path.len() as u32);
        let path = String::from_utf16_lossy(&path[..length as usize]);
        let file = path.rsplit('\\').next().unwrap_or_default();
        let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
        let given = (*target).struct_size;
        let header: u32 = at(base, 0x3C);
        let mut module = Module {
            struct_size: given,
            base,
            size: at(base, header + 0x50),
            timestamp: at(base, header + 8),
            checksum: at(base, header + 0x58),
            symbols: 0,
            kind: EXPORT_SYMBOLS,
            name: [0; 32],
            image: [0; 256],
            loaded_image: [0; 256],
        };
        for (text, place) in [
            (name, &mut module.name[..]),
            (&path, &mut module.image[..]),
            (&path, &mut module.loaded_image[..]),
        ] {
            let count = text.floor_char_boundary(place.len() - 1);
            place[..count].copy_from_slice(&text.as_bytes()[..count]);
        }
        // What follows, if the structure is longer, is symbol data.
        let count = (given as usize).min(size_of::<Module>());
        target.cast::<u8>().write_bytes(0, given as usize);
        let source = (&raw const module).cast::<u8>();
        target.cast::<u8>().copy_from_nonoverlapping(source, count);
    }
    TRUE
}

// --- The stack ---

#[unsafe(no_mangle)]
pub extern "system" fn SymFunctionTableAccess64(_process: u64, address: u64) -> *const [u32; 3] {
    let mut base = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { RtlLookupFunctionEntry(address, &mut base, 0) }
}

/// `ADDRESS64`.
#[repr(C)]
#[derive(Default)]
struct Address {
    offset: u64,
    segment: u16,
    mode: u32,
}

impl Address {
    fn flat(offset: u64) -> Self {
        const FLAT: u32 = 3;
        Self {
            offset,
            segment: 0,
            mode: FLAT,
        }
    }
}

/// `STACKFRAME64`, up to what is used.
#[repr(C)]
pub struct Frame {
    pc: Address,
    returns_to: Address,
    frame: Address,
    stack: Address,
    backing: Address,
    function: *const [u32; 3],
    parameters: [u64; 4],
    is_far: Bool,
    is_virtual: Bool,
    reserved: [u64; 3],
}

fn is_readable(address: u64) -> bool {
    // SAFETY: it is a structure of integers.
    let mut found: MemoryBasicInformation = unsafe { core::mem::zeroed() };
    let size = size_of_val(&found);
    // SAFETY: the pointer is valid during the call.
    let known = unsafe { VirtualQuery(address, &mut found, size) } != 0;
    known && found.state == memory::COMMIT && found.protection & 0xFF > memory::NO_ACCESS
}

/// Moves `context` to the function that called its own.
unsafe fn unwind(context: &mut Context) -> bool {
    let stack = context.registers[Context::RSP];
    if !stack.is_multiple_of(8) || !is_readable(stack) {
        return false;
    }
    let (mut base, mut data, mut frame) = (0, 0, 0);
    unsafe {
        let function = RtlLookupFunctionEntry(context.rip, &mut base, 0);
        if function.is_null() {
            // It does not call anyone or touch the stack: at the top is where it returns to.
            context.rip = *(stack as *const u64);
            context.registers[Context::RSP] += 8;
        } else {
            RtlVirtualUnwind(
                0,
                base,
                context.rip,
                function,
                context,
                &mut data,
                &mut frame,
                0,
            );
        }
    }
    context.rip != 0
}

/// The first time it gives the function the context is in, and then each of the ones that called
/// it. Only for threads of this program: those of another cannot be read from here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StackWalk64(
    machine: u32,
    process: u64,
    _thread: u64,
    frame: *mut Frame,
    context: *mut Context,
    _read: u64,
    _functions: u64,
    _modules: u64,
    _translate: u64,
) -> Bool {
    const AMD64: u32 = 0x8664;
    let own = crate::process::GetCurrentProcessId();
    if machine != AMD64 || crate::process::GetProcessId(process) != own {
        return fail(error::NOT_SUPPORTED);
    }
    unsafe {
        let (frame, context) = (&mut *frame, &mut *context);
        if frame.is_virtual != FALSE && !unwind(context) {
            return FALSE;
        }
        let mut caller = *context;
        let returns_to = if unwind(&mut caller) { caller.rip } else { 0 };
        let stack = context.registers[Context::RSP];
        let mut base = 0;
        *frame = Frame {
            pc: Address::flat(context.rip),
            returns_to: Address::flat(returns_to),
            // Where this function's part of the stack ends.
            frame: Address::flat(caller.registers[Context::RSP].saturating_sub(16)),
            stack: Address::flat(stack),
            backing: Address::default(),
            function: RtlLookupFunctionEntry(context.rip, &mut base, 0),
            parameters: [0; 4],
            is_far: FALSE,
            is_virtual: TRUE,
            reserved: [0; 3],
        };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StackWalkEx(
    machine: u32,
    process: u64,
    thread: u64,
    frame: *mut Frame,
    context: *mut Context,
    read: u64,
    functions: u64,
    modules: u64,
    translate: u64,
    _flags: u32,
) -> Bool {
    unsafe {
        StackWalk64(
            machine, process, thread, frame, context, read, functions, modules, translate,
        )
    }
}

// --- The rest ---

/// A part of an image: where it is and how much it takes up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageDirectoryEntryToData(
    base: u64,
    _is_loaded: u8,
    index: u16,
    size: *mut u32,
) -> u64 {
    let base = if base == 0 {
        // SAFETY: without a name it gives the program.
        unsafe { GetModuleHandleW(core::ptr::null()) }
    } else {
        base
    };
    unsafe {
        let (offset, length) = directory(base, index as u32);
        *size = length;
        if offset == 0 { 0 } else { base + offset as u64 }
    }
}

/// `API_VERSION`: 4.0.5, the usual one.
#[unsafe(no_mangle)]
pub extern "system" fn ImagehlpApiVersion() -> *const [u16; 4] {
    static VERSION: [u16; 4] = [4, 0, 5, 0];
    &VERSION
}

#[unsafe(no_mangle)]
pub extern "system" fn ImagehlpApiVersionEx(_wanted: u64) -> *const [u16; 4] {
    ImagehlpApiVersion()
}

/// Creates the missing folders up to the last slash.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MakeSureDirectoryPathExists(path: *const u8) -> Bool {
    const ALREADY_EXISTS: u32 = 183;
    let path = unsafe { to_wide(path) };
    let is_break = |at: &usize| path[*at] == b'\\' as u16 || path[*at] == b'/' as u16;
    // The first one is the drive's.
    for end in (0..path.len()).filter(is_break).skip(1) {
        let mut folder = path[..end].to_vec();
        folder.push(0);
        // SAFETY: the path ends in a null.
        let made = unsafe { crate::file::CreateDirectoryW(folder.as_ptr(), core::ptr::null()) };
        if made == FALSE && crate::GetLastError() != ALREADY_EXISTS {
            return FALSE;
        }
    }
    TRUE
}
