//! The last functions of this DLL: paths, messages, resources, security and what only makes sense
//! with parts of Windows that windrost does not have.

use crate::bridge::{
    NtCreateKey, NtDeleteKey, NtEnumerateKey, NtOpenKey, NtSetValueKey, as_status, read_value,
    status_of, terminated,
};
use crate::path::{from_pointer, units};
use crate::rtl::{RtlGetLastWin32Error, RtlSetLastWin32Error};
use crate::strings::upper;
use crate::syscalls::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::{ClientId, IoStatus, ObjectAttributes, Status, UnicodeString};
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

const THIS_PROCESS: u64 = u64::MAX;
const BUFFER_TOO_SMALL: Status = Status(0xC000_0023);
const NOT_FOUND: Status = Status(0xC000_0225);

fn process_heap() -> u64 {
    comun::user::process_heap()
}

unsafe fn new_block(size: usize) -> *mut u8 {
    unsafe { crate::heap::RtlAllocateHeap(process_heap(), 0, size) }
}

/// A new text, with its null, in the memory of the program.
unsafe fn give_text(text: &[u16], target: *mut *mut u16) -> Status {
    unsafe {
        let block = new_block((text.len() + 1) * 2).cast::<u16>();
        if block.is_null() {
            return Status::NO_MEMORY;
        }
        block.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *block.add(text.len()) = 0;
        *target = block;
    }
    Status::SUCCESS
}

/// Several at once that do nothing, or that return nothing.
macro_rules! nothing {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            0
        }
    )* };
}

// --- Paths ---

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn folder_of(path: &[u16]) -> &[u16] {
    let bar = path.iter().rposition(|&c| c == b'\\' as u16);
    // That of the root of a drive keeps its bar.
    bar.map_or(&[], |at| &path[..if at == 2 { 3 } else { at }])
}

fn program_folder() -> Vec<u16> {
    // SAFETY: the parameters of the process are always there.
    let path = unsafe { (*(*crate::peb()).parameters).image_path };
    folder_of(units(&path)).to_vec()
}

fn windows_folder() -> Vec<u16> {
    let ask = kernel32!("GetSystemWindowsDirectoryW" as fn(*mut u16, u32) -> u32);
    let mut found = [0; 260];
    // SAFETY: it is told how much fits.
    let length = unsafe { ask(found.as_mut_ptr(), found.len() as u32) };
    found[..(length as usize).min(found.len())].to_vec()
}

fn system_folder() -> Vec<u16> {
    [windows_folder(), wide(r"\System32")].concat()
}

/// Without the empty ones, separated by semicolons.
fn joined(folders: &[Vec<u16>]) -> Vec<u16> {
    let folders: Vec<&[u16]> = folders.iter().map(|one| &one[..]).collect();
    let folders: Vec<&[u16]> = folders.into_iter().filter(|one| !one.is_empty()).collect();
    folders.join(&(b';' as u16))
}

/// The usual places, with the current folder where it corresponds.
fn usual(with_current: bool) -> Vec<u16> {
    let current = if with_current { wide(".") } else { Vec::new() };
    joined(&[
        program_folder(),
        current,
        system_folder(),
        windows_folder(),
        crate::path::search_path(),
    ])
}

/// Where a program is looked for. It is given back with `RtlReleasePath`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetExePath(name: *const u16, target: *mut *mut u16) -> Status {
    let needs = kernel32!("NeedCurrentDirectoryForExePathW" as fn(*const u16) -> i32);
    unsafe { give_text(&usual(needs(name) != 0), target) }
}

/// Where `SearchPathW` looks.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetSearchPath(target: *mut *mut u16) -> Status {
    unsafe { give_text(&usual(true), target) }
}

/// Where a DLL is looked for, with the flags of `LoadLibraryEx`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrGetDllPath(
    name: *const u16,
    flags: u32,
    target: *mut *mut u16,
    unused: *mut *mut u16,
) -> Status {
    const ITS_FOLDER_FIRST: u32 = 8;
    const ITS_FOLDER: u32 = 0x100;
    const OF_THE_PROGRAM: u32 = 0x200;
    const ADDED: u32 = 0x400;
    const OF_THE_SYSTEM: u32 = 0x800;
    const USUAL: u32 = 0x1000;
    const CHOSEN: u32 = 0x1F00;
    let folder = folder_of(unsafe { from_pointer(name) }).to_vec();
    let needs_folder = flags & (ITS_FOLDER | ITS_FOLDER_FIRST) != 0;
    if needs_folder && folder.is_empty() || flags & ITS_FOLDER_FIRST != 0 && flags & CHOSEN != 0 {
        return Status::INVALID_PARAMETER;
    }
    let ask = kernel32!("GetDllDirectoryW" as fn(u32, *mut u16) -> u32);
    let mut own = [0; 0x400];
    // SAFETY: it is told how much fits.
    let length = unsafe { ask(own.len() as u32, own.as_mut_ptr()) } as usize;
    let own = own[..length.min(own.len())].to_vec();
    let path = if flags & CHOSEN != 0 {
        let when = |bits: u32, folder: Vec<u16>| {
            if flags & bits != 0 {
                folder
            } else {
                Vec::new()
            }
        };
        joined(&[
            when(ITS_FOLDER, folder),
            when(OF_THE_PROGRAM | USUAL, program_folder()),
            when(ADDED | USUAL, own),
            when(OF_THE_SYSTEM | USUAL, system_folder()),
        ])
    } else {
        joined(&[
            if flags & ITS_FOLDER_FIRST != 0 {
                folder
            } else {
                program_folder()
            },
            own,
            system_folder(),
            windows_folder(),
            wide("."),
            crate::path::search_path(),
        ])
    };
    unsafe {
        if !unused.is_null() {
            *unused = ptr::null_mut();
        }
        give_text(&path, target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReleasePath(path: *mut u16) {
    unsafe { crate::heap::RtlFreeHeap(process_heap(), 0, path.cast()) };
}

/// Sizes in bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetFullPathName_UEx(
    path: *const u16,
    size: u32,
    target: *mut u16,
    file_part: *mut *mut u16,
    needed: *mut u32,
) -> Status {
    let length = unsafe { crate::path::RtlGetFullPathName_U(path, size, target, file_part) };
    if !needed.is_null() {
        unsafe { *needed = length };
    }
    match length {
        0 => Status(0xC000_0033), // STATUS_OBJECT_NAME_INVALID
        length if length >= size => BUFFER_TOO_SMALL,
        _ => Status::SUCCESS,
    }
}

// --- Messages ---

/// The lines cannot be cut to a width.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFormatMessageEx(
    message: *const u16,
    width: u32,
    ignores: u8,
    is_narrow: u8,
    is_table: u8,
    arguments: u64,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
    flags: u32,
) -> Status {
    const FROM_TEXT: u32 = 0x400;
    const IGNORE: u32 = 0x200;
    const TABLE: u32 = 0x2000;
    if width != 0 || is_narrow != 0 || flags != 0 {
        return Status::NOT_SUPPORTED;
    }
    let format =
        kernel32!("FormatMessageW" as fn(u32, *const u16, u32, u32, *mut u16, u32, u64) -> u32);
    let mut what = FROM_TEXT;
    if ignores != 0 {
        what |= IGNORE;
    }
    if is_table != 0 {
        what |= TABLE;
    }
    let before = RtlGetLastWin32Error();
    RtlSetLastWin32Error(0);
    let length = unsafe { format(what, message, 0, 0, target, size / 2, arguments) };
    let error = RtlGetLastWin32Error();
    RtlSetLastWin32Error(before);
    match (length, error) {
        (0, 122) => return Status::BUFFER_OVERFLOW,
        (0, error) if error != 0 => return status_of(error),
        _ => {}
    }
    if !needed.is_null() {
        unsafe { *needed = (length + 1) * 2 };
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFormatMessage(
    message: *const u16,
    width: u32,
    ignores: u8,
    is_narrow: u8,
    is_table: u8,
    arguments: u64,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
) -> Status {
    unsafe {
        RtlFormatMessageEx(
            message, width, ignores, is_narrow, is_table, arguments, target, size, needed, 0,
        )
    }
}

unsafe fn read<T: Copy>(address: u64) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

/// Finds a message in the resources of a module: its length, whether it is wide, and its text.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindMessage(
    base: u64,
    kind: u32,
    language: u32,
    id: u32,
    target: *mut u64,
) -> Status {
    const MESSAGE_NOT_FOUND: Status = Status(0xC000_0109);
    unsafe {
        let look = kernel32!("FindResourceExW" as fn(u64, u64, u64, u16) -> u64);
        let mut table = 0;
        let status = as_status(|| {
            table = look(base, kind as u64, 1, language as u16);
            (table != 0) as i32
        });
        if !status.is_success() {
            return Status(0xC000_0089); // STATUS_RESOURCE_DATA_NOT_FOUND
        }
        let data = kernel32!("LoadResource" as fn(u64, u64) -> u64)(base, table);
        for block in 0..read::<u32>(data) as u64 {
            let [low, high, start] = read::<[u32; 3]>(data + 4 + block * 12);
            if !(low..=high).contains(&id) {
                continue;
            }
            let mut entry = data + start as u64;
            for _ in low..id {
                entry += read::<u16>(entry) as u64;
            }
            *target = entry;
            return Status::SUCCESS;
        }
    }
    MESSAGE_NOT_FOUND
}

// --- Resources and modules ---

/// The folder of a type, of a name or of the languages, depending on how many levels it goes down.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrFindResourceDirectory_U(
    base: u64,
    wanted: *const [u64; 3],
    level: u32,
    target: *mut u64,
) -> Status {
    const RESOURCES: u16 = 2;
    const IS_FOLDER: u32 = 1 << 31;
    const MISSING: [Status; 2] = [Status(0xC000_008A), Status(0xC000_008B)];
    if level as usize > MISSING.len() {
        return Status::INVALID_PARAMETER;
    }
    let mut size = 0;
    unsafe {
        let start = crate::image::RtlImageDirectoryEntryToData(base, 1, RESOURCES, &mut size);
        if start == 0 {
            return Status(0xC000_0089); // STATUS_RESOURCE_DATA_NOT_FOUND
        }
        let mut folder = start;
        for (at, missing) in MISSING.iter().enumerate().take(level as usize) {
            let wanted = (*wanted)[at];
            let count: u64 = read::<[u16; 2]>(folder + 12).map(u64::from).iter().sum();
            let entries = (0..count).map(|at| read::<[u32; 2]>(folder + 16 + at * 8));
            let is_wanted = |&[name, _]: &[u32; 2]| {
                if name & IS_FOLDER == 0 {
                    return name as u64 == wanted;
                }
                if wanted < 0x1_0000 {
                    return false;
                }
                let text = start + (name & !IS_FOLDER) as u64;
                let length = read::<u16>(text) as u64;
                let own = (0..length).map(|at| read::<u16>(text + 2 + at * 2));
                let given = from_pointer(wanted as *const u16).iter().copied();
                own.map(upper).eq(given.map(upper))
            };
            folder = match entries.into_iter().find(is_wanted) {
                Some([_, below]) if below & IS_FOLDER != 0 => start + (below & !IS_FOLDER) as u64,
                _ => return *missing,
            };
        }
        *target = folder;
    }
    Status::SUCCESS
}

/// `RTL_PROCESS_MODULES`: first how many there are and then each one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrQueryProcessModuleInformation(
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const HEADER: usize = 8;
    const ENTRY: usize = 0x128;
    const PATH: usize = 0x28;
    let mut data = alloc::vec![0; HEADER];
    let mut count = 0_u16;
    crate::loader::each_module(|base, size, path| {
        let path: Vec<u8> = path
            .iter()
            .map(|&c| u8::try_from(c).unwrap_or(b'?'))
            .collect();
        let path = &path[..path.len().min(ENTRY - PATH - 1)];
        let name = path
            .iter()
            .rposition(|&c| c == b'\\')
            .map_or(0, |at| at + 1);
        let start = data.len();
        data.resize(start + ENTRY, 0);
        let entry = &mut data[start..];
        entry[0x10..0x18].copy_from_slice(&base.to_le_bytes());
        entry[0x18..0x1C].copy_from_slice(&size.to_le_bytes());
        entry[0x20..0x22].copy_from_slice(&count.to_le_bytes());
        entry[0x22..0x24].copy_from_slice(&count.to_le_bytes());
        entry[0x24..0x26].copy_from_slice(&1_u16.to_le_bytes());
        entry[0x26..0x28].copy_from_slice(&(name as u16).to_le_bytes());
        entry[PATH..][..path.len()].copy_from_slice(path);
        count += 1;
    });
    data[..4].copy_from_slice(&(count as u32).to_le_bytes());
    unsafe {
        if !needed.is_null() {
            *needed = data.len() as u32;
        }
        if (size as usize) < data.len() {
            return Status::INFO_LENGTH_MISMATCH;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Status::SUCCESS
}

/// The options that the registry has for programs with that name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrQueryImageFileExecutionOptions(
    program: *const UnicodeString,
    value: *const u16,
    kind: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const PLACE: &str = r"\Registry\Machine\Software\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\";
    const READ: u32 = 0x2_0019;
    const TEXT: u32 = 1;
    const NUMBER: u32 = 4;
    let program = units(unsafe { &*program });
    let bar = program.iter().rposition(|&c| c == b'\\' as u16);
    let name = &program[bar.map_or(0, |at| at + 1)..];
    let path = [&wide(PLACE)[..], name, &[0]].concat();
    let path = crate::path::unicode(&path);
    let mut key = 0;
    let (found, data) = unsafe {
        let mut attributes: ObjectAttributes = core::mem::zeroed();
        attributes.length = size_of::<ObjectAttributes>() as u32;
        attributes.object_name = &path;
        attributes.attributes = crate::loader::CASE_INSENSITIVE;
        let status = NtOpenKey(&mut key, READ, &attributes);
        if !status.is_success() {
            return status;
        }
        let value = [from_pointer(value), &[0]].concat();
        let read = read_value(key, &crate::path::unicode(&value));
        NtClose(key);
        match read {
            Ok(read) => read,
            Err(status) => return status,
        }
    };
    // A number can be written as a text.
    let data = if kind == NUMBER && found == TEXT {
        let digits = data
            .as_chunks()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair));
        let digits: Vec<u16> = digits.take_while(|&c| c != 0).collect();
        let digits = alloc::string::String::from_utf16_lossy(&digits);
        let digits = digits.trim();
        let number = match digits.strip_prefix("0x").or(digits.strip_prefix("0X")) {
            Some(digits) => u32::from_str_radix(digits, 16),
            None => digits.parse(),
        };
        number.unwrap_or(0).to_le_bytes().to_vec()
    } else if found == kind {
        data
    } else {
        return Status(0xC000_0024); // STATUS_OBJECT_TYPE_MISMATCH
    };
    unsafe {
        if !needed.is_null() {
            *needed = data.len() as u32;
        }
        if (size as usize) < data.len() {
            return Status::BUFFER_OVERFLOW;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Status::SUCCESS
}

/// Whether a file has the sum that its headers say. Its imports are not told one by one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrVerifyImageMatchesChecksum(
    file: u64,
    each_import: u64,
    _context: u64,
    characteristics: *mut u16,
) -> Status {
    const READ_ONLY: u32 = 2;
    const COMMIT: u32 = 0x800_0000;
    const VIEW: u32 = 4;
    const ITS_OWN: u32 = 1;
    const MISMATCH: Status = Status(0xC000_0221);
    if each_import != 0 {
        return Status::NOT_SUPPORTED;
    }
    unsafe {
        let mut section = 0;
        let status = NtCreateSection(
            &mut section,
            VIEW,
            ptr::null(),
            ptr::null(),
            READ_ONLY,
            COMMIT,
            file,
        );
        if !status.is_success() {
            return status;
        }
        let (mut base, mut view, mut offset) = (0, 0, 0);
        let status = NtMapViewOfSection(
            section,
            THIS_PROCESS,
            &mut base,
            0,
            0,
            &mut offset,
            &mut view,
            ITS_OWN,
            0,
            READ_ONLY,
        );
        NtClose(section);
        if !status.is_success() {
            return status;
        }
        let mut information: [u64; 3] = [0; 3];
        let mut io: IoStatus = core::mem::zeroed();
        const STANDARD: u32 = 5;
        let status = NtQueryInformationFile(
            file,
            &mut io,
            information.as_mut_ptr().cast(),
            size_of_val(&information) as u32,
            STANDARD,
        );
        // Without the size, that of the view, which ends in zeros and adds up the same.
        let size = if status.is_success() {
            information[1]
        } else {
            view
        };
        let sum = kernel32!("CheckSumMappedFile" as fn(u64, u32, *mut u32, *mut u32) -> u64);
        let (mut stored, mut real) = (0, 0);
        let headers = sum(base, size as u32, &mut stored, &mut real);
        let result = match headers {
            0 => Status(0xC000_007B), // STATUS_INVALID_IMAGE_FORMAT
            _ if stored != real => MISMATCH,
            _ => Status::SUCCESS,
        };
        if headers != 0 && !characteristics.is_null() {
            *characteristics = read(headers + 22);
        }
        NtUnmapViewOfSection(THIS_PROCESS, base);
        result
    }
}

/// `RTL_UNLOAD_EVENT_TRACE`: the last DLLs that left. In windrost none does, so they are all empty.
const UNLOADED: usize = 64;
const UNLOADED_SIZE: usize = 104;
static UNLOADS: [u64; UNLOADED * UNLOADED_SIZE / 8] = [0; UNLOADED * UNLOADED_SIZE / 8];

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetUnloadEventTrace() -> *const u64 {
    UNLOADS.as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetUnloadEventTraceEx(
    size: *mut *const u32,
    count: *mut *const u32,
    trace: *mut *const *const u64,
) {
    struct Address(*const u64);
    // SAFETY: it is never written.
    unsafe impl Sync for Address {}
    static SIZE: u32 = UNLOADED_SIZE as u32;
    static COUNT: u32 = UNLOADED as u32;
    static TRACE: Address = Address(UNLOADS.as_ptr());
    unsafe { (*size, *count, *trace) = (&SIZE, &COUNT, &TRACE.0) };
}

/// `PS_SYSTEM_DLL_INIT_BLOCK`: only its size, since the rest is for 32-bit programs.
#[unsafe(no_mangle)]
pub static LdrSystemDllInitBlock: [u64; 30] = {
    let mut block = [0; 30];
    block[0] = size_of_val(&block) as u64;
    block
};

// --- Registry ---

/// `OBJ_PERMANENT | OBJ_EXCLUSIVE`, which here do not count.
const LEFT_OUT: u32 = 0x30;

unsafe fn plain(attributes: *mut ObjectAttributes) {
    if let Some(attributes) = unsafe { attributes.as_mut() } {
        attributes.attributes &= !LEFT_OUT;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlpNtOpenKey(
    key: *mut u64,
    access: u32,
    attributes: *mut ObjectAttributes,
) -> Status {
    unsafe {
        plain(attributes);
        NtOpenKey(key, access, attributes)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlpNtCreateKey(
    key: *mut u64,
    access: u32,
    attributes: *mut ObjectAttributes,
    index: u32,
    class: *const UnicodeString,
    options: u32,
    result: *mut u32,
) -> Status {
    unsafe {
        plain(attributes);
        NtCreateKey(key, access, attributes, index, class, options, result)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlpNtMakeTemporaryKey(key: u64) -> Status {
    unsafe { NtDeleteKey(key) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlpNtEnumerateSubKey(
    key: u64,
    name: *mut UnicodeString,
    index: u32,
) -> Status {
    /// Its time, an index and how many bytes the name has.
    const HEADER: usize = 16;
    const BASIC: u32 = 0;
    let mut data = [0_u64; (HEADER + 256 * 2) / 8];
    let mut needed = 0;
    unsafe {
        let size = size_of_val(&data) as u32;
        let status = NtEnumerateKey(
            key,
            index,
            BASIC,
            data.as_mut_ptr().cast(),
            size,
            &mut needed,
        );
        if !status.is_success() {
            return status;
        }
        let length = *data.as_ptr().cast::<u32>().add(3) as usize;
        let name = &mut *name;
        if length > name.maximum_length as usize {
            return Status::BUFFER_OVERFLOW;
        }
        name.buffer
            .cast::<u8>()
            .copy_from(data.as_ptr().cast::<u8>().add(HEADER), length);
        name.length = length as u16;
    }
    Status::SUCCESS
}

/// The value without a name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlpNtQueryValueKey(
    key: u64,
    kind: *mut u32,
    target: *mut u8,
    size: *mut u32,
    _reserved: u64,
) -> Status {
    let (found, data) = match unsafe { read_value(key, &crate::path::unicode(&[0])) } {
        Ok(found) => found,
        Err(status) => return status,
    };
    unsafe {
        if !kind.is_null() {
            *kind = found;
        }
        let room = match size.is_null() {
            true => 0,
            false => size.replace(data.len() as u32) as usize,
        };
        if target.is_null() {
            return Status::SUCCESS;
        }
        if room < data.len() {
            return Status::BUFFER_OVERFLOW;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlpNtSetValueKey(
    key: u64,
    kind: u32,
    data: *const u8,
    size: u32,
) -> Status {
    unsafe { NtSetValueKey(key, &crate::path::unicode(&[0]), 0, kind, data, size) }
}

// --- Security ---

/// Copies the identifiers one after another, and says what is left over.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopySidAndAttributesArray(
    count: u32,
    source: *const [u64; 2],
    room: u32,
    target: *mut [u64; 2],
    sids: *mut u8,
    next: *mut *mut u8,
    left: *mut u32,
) -> Status {
    let length = kernel32!("GetLengthSid" as fn(u64) -> u32);
    let (mut sids, mut room) = (sids, room);
    unsafe {
        for at in 0..count as usize {
            let [sid, attributes] = *source.add(at);
            let size = length(sid);
            if size > room {
                return BUFFER_TOO_SMALL;
            }
            sids.copy_from_nonoverlapping(sid as *const u8, size as usize);
            *target.add(at) = [sids as u64, attributes as u32 as u64];
            (sids, room) = (sids.add(size as usize), room - size);
        }
        (*next, *left) = (sids, room);
    }
    Status::SUCCESS
}

/// Whether two credentials let the same things be done.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCompareTokens(one: u64, another: u64, target: *mut u8) -> Status {
    /// Who, groups and level, which is all that they have in windrost.
    const CLASSES: [u32; 3] = [1, 2, 25];
    let mut buffer = alloc::vec![0_u64; 0x400];
    let mut is_equal = one == another;
    if !is_equal {
        is_equal = true;
        for class in CLASSES {
            // In the same place, so that the addresses that are inside are also the same.
            let mut ask = |token| {
                buffer.fill(0);
                let mut needed = 0_u32;
                let size = size_of_val(&buffer[..]) as u32;
                let (data, needed) = (buffer.as_mut_ptr() as u64, (&raw mut needed) as u64);
                let query = crate::bridge::NtQueryInformationToken;
                let status = unsafe { query(token, class, data, size, needed) };
                status.ok().map(|_| buffer.clone())
            };
            match (ask(one), ask(another)) {
                (Ok(a), Ok(b)) => is_equal &= a == b,
                (Err(status), _) | (_, Err(status)) => return status,
            }
        }
    }
    unsafe { *target = is_equal as u8 };
    Status::SUCCESS
}

/// `SYSTEM_PROCESS_TRUST_LABEL_ACE`, which is only stored: no program is protected here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddProcessTrustLabelAce(
    list: *mut u8,
    revision: u32,
    flags: u32,
    sid: u64,
    kind: u32,
    rights: u32,
) -> Status {
    const TRUST_LABEL: u32 = 0x14;
    const LAST: u32 = u32::MAX;
    if kind != TRUST_LABEL {
        return Status::INVALID_PARAMETER;
    }
    let length = kernel32!("GetLengthSid" as fn(u64) -> u32);
    let add = kernel32!("AddAce" as fn(u64, u32, u32, u64, u32) -> i32);
    unsafe {
        let size = 8 + length(sid) as usize;
        let mut entry = alloc::vec![0_u32; size.div_ceil(4)];
        entry[0] = kind | (flags & 0xFF) << 8 | (size as u32) << 16;
        entry[1] = rights;
        entry
            .as_mut_ptr()
            .add(2)
            .cast::<u8>()
            .copy_from_nonoverlapping(sid as *const u8, size - 8);
        as_status(|| {
            add(
                list as u64,
                revision,
                LAST,
                entry.as_ptr() as u64,
                size as u32,
            )
        })
    }
}

/// What a pipe created without permissions has: everything for the system, for the administrators
/// and for its owner, and reading for everyone. It is freed by whoever asks for it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDefaultNpAcl(target: *mut u64) -> Status {
    const OWN_TOKEN: u64 = -4_i64 as u64;
    const OWNER: u32 = 4;
    const ALL: u32 = 0x1000_0000;
    const READ: u32 = 0x8000_0000;
    const REVISION: u32 = 2;
    const SIZE: u32 = 512;
    // Revision, how many numbers, the authority and the numbers.
    const SYSTEM: [u32; 3] = [0x101, 0x0500_0000, 18];
    const ADMINISTRATORS: [u32; 4] = [0x201, 0x0500_0000, 32, 544];
    const EVERYONE: [u32; 3] = [0x101, 0x0100_0000, 0];
    const ANONYMOUS: [u32; 3] = [0x101, 0x0500_0000, 7];
    let mut owner = [0_u64; 16];
    let mut needed = 0_u32;
    unsafe {
        let (data, size) = (owner.as_mut_ptr() as u64, size_of_val(&owner) as u32);
        let query = crate::bridge::NtQueryInformationToken;
        let status = query(OWN_TOKEN, OWNER, data, size, (&raw mut needed) as u64);
        if !status.is_success() {
            return status;
        }
        let list = new_block(SIZE as usize);
        if list.is_null() {
            return Status::NO_MEMORY;
        }
        let mut status = crate::bridge::RtlCreateAcl(list as u64, SIZE, REVISION);
        for (rights, sid) in [
            (ALL, SYSTEM.as_ptr() as u64),
            (ALL, ADMINISTRATORS.as_ptr() as u64),
            (ALL, owner[0]),
            (READ, EVERYONE.as_ptr() as u64),
            (READ, ANONYMOUS.as_ptr() as u64),
        ] {
            if status.is_success() {
                status = crate::bridge::RtlAddAccessAllowedAce(list as u64, REVISION, rights, sid);
            }
        }
        match status.is_success() {
            true => *target = list as u64,
            false => _ = crate::heap::RtlFreeHeap(process_heap(), 0, list),
        }
        status
    }
}

same! {
    RtlSetSearchPathMode = "SetSearchPathMode"(flags: u32);
    RtlConvertToAutoInheritSecurityObject = "ConvertToAutoInheritPrivateObjectSecurity"(
        parent: u64, current: u64, new: u64, kind: u64, is_folder: u8, mapping: u64);
    RtlZombifyActivationContext = "ZombifyActCtx"(handle: u64);
    RtlFindActivationContextSectionGuid = "FindActCtxSectionGuid"(flags: u32, extension: u64,
        section: u32, wanted: u64, target: u64);
    TpSetPoolStackInformation = "SetThreadpoolStackInformation"(pool: u64, sizes: u64);
    TpQueryPoolStackInformation = "QueryThreadpoolStackInformation"(pool: u64, sizes: u64);
}

renamed! {
    EtwTraceMessageVa = "TraceMessageVa"(session: u64, flags: u32, who: u64, number: u16,
        arguments: u64) -> u32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindActivationContextSectionString(
    flags: u32,
    extension: u64,
    section: u32,
    wanted: *const UnicodeString,
    target: u64,
) -> Status {
    let find = kernel32!("FindActCtxSectionStringW" as fn(u32, u64, u32, *const u16, u64) -> i32);
    unsafe {
        let wanted = terminated(wanted);
        as_status(|| find(flags, extension, section, wanted.as_ptr(), target))
    }
}

/// Whether it is the one the thread uses now. Those that wait below it are not looked at.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsActivationContextActive(handle: u64) -> u8 {
    let mut current = 0;
    unsafe {
        kernel32!("GetCurrentActCtx" as fn(*mut u64) -> i32)(&mut current);
        kernel32!("ReleaseActCtx" as fn(u64) -> ())(current);
    }
    (handle != 0 && handle == current) as u8
}

// --- Texts ---

/// The first byte is never the seed alone, so as not to give a zero away.
const FIRST: u8 = 0x43;

/// Hides a text from whoever looks at the memory in passing. It is no encryption.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunEncodeUnicodeString(seed: *mut u8, string: *mut UnicodeString) {
    unsafe {
        while *seed == 0 {
            let mut now = 0;
            NtQueryPerformanceCounter(&mut now, ptr::null_mut());
            *seed = now.to_le_bytes()[..3].iter().fold(0, |all, one| all ^ one);
        }
        let string = &*string;
        let mut before = FIRST;
        for at in 0..string.length as usize {
            let byte = string.buffer.cast::<u8>().add(at);
            *byte ^= *seed ^ before;
            before = *byte;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunDecodeUnicodeString(seed: u8, string: *mut UnicodeString) {
    unsafe {
        let string = &*string;
        let mut before = FIRST;
        for at in 0..string.length as usize {
            let byte = string.buffer.cast::<u8>().add(at);
            let hidden = *byte;
            *byte ^= seed ^ before;
            before = hidden;
        }
    }
}

/// As with the OEM page, and it also says if there are control characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlConsoleMultiByteToUnicodeN(
    target: *mut u16,
    size: u32,
    written: *mut u32,
    source: *const u8,
    length: u32,
    has_control: *mut u32,
) -> Status {
    unsafe {
        let status = crate::narrow::RtlOemToUnicodeN(target, size, written, source, length);
        if !has_control.is_null() {
            let source = core::slice::from_raw_parts(source, length as usize);
            *has_control = source.iter().any(|&c| c < b' ') as u32;
        }
        status
    }
}

/// `NLSTABLEINFO`: the OEM page, the ANSI one and the two case tables.
#[repr(C)]
pub struct Tables {
    oem: crate::narrow::CodePage,
    ansi: crate::narrow::CodePage,
    uppercase: *const u16,
    lowercase: *const u16,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitNlsTables(
    ansi: *const u16,
    oem: *const u16,
    cases: *const u16,
    target: *mut Tables,
) {
    unsafe {
        crate::narrow::RtlInitCodePageTable(ansi, &raw mut (*target).ansi);
        crate::narrow::RtlInitCodePageTable(oem, &raw mut (*target).oem);
        // The first one says how long it is, so that the second can be found.
        (*target).uppercase = cases.add(2);
        (*target).lowercase = cases.add(*cases.add(1) as usize + 2);
    }
}

// --- Memory of the program ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEnumProcessHeaps(
    visit: unsafe extern "system" fn(u64, u64) -> Status,
    context: u64,
) -> Status {
    let list = kernel32!("GetProcessHeaps" as fn(u32, *mut u64) -> u32);
    unsafe {
        let count = list(0, ptr::null_mut());
        let mut heaps = alloc::vec![0; count as usize];
        let found = list(count, heaps.as_mut_ptr());
        for &heap in heaps.iter().take(found as usize) {
            let status = visit(heap, context);
            if !status.is_success() {
                return status;
            }
        }
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlValidateProcessHeaps() -> u8 {
    unsafe extern "system" fn check(heap: u64, _: u64) -> Status {
        match unsafe { kernel32!("HeapValidate" as fn(u64, u32, u64) -> i32)(heap, 0, 0) } {
            0 => Status::UNSUCCESSFUL,
            _ => Status::SUCCESS,
        }
    }
    unsafe { RtlEnumProcessHeaps(check, 0) }.is_success() as u8
}

/// The blocks have neither a value nor marks of the program: they cannot be set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetUserInfoHeap(
    _heap: u64,
    _flags: u32,
    _block: u64,
    value: *mut u64,
    flags: *mut u32,
) -> u8 {
    unsafe {
        if !value.is_null() {
            *value = 0;
        }
        if !flags.is_null() {
            *flags = 0;
        }
    }
    1
}

nothing! { RtlSetUserValueHeap RtlSetUserFlagsHeap }

// --- Objects ---

/// They are given in pieces: this program numbers the rest itself.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAllocateUuids(
    time: *mut u64,
    range: *mut u32,
    sequence: *mut u32,
    node: *mut [u8; 6],
) -> Status {
    /// From 1582 to 1601, in units of 100 ns.
    const FROM_1582: u64 = 0x14_6BF3_3E42_C000;
    const RANGE: u64 = 1000;
    static LAST: AtomicU64 = AtomicU64::new(0);
    /// What makes this program different from the others.
    static OWN: AtomicU64 = AtomicU64::new(0);
    unsafe {
        if OWN.load(Relaxed) == 0 {
            let random = kernel32!("SystemFunction036" as fn(*mut u8, u32) -> u8);
            let mut new = 0_u64;
            if random((&raw mut new).cast(), size_of::<u64>() as u32) == 0 {
                return Status::UNSUCCESSFUL;
            }
            _ = OWN.compare_exchange(0, new | 1, Relaxed, Relaxed);
        }
        let mut now = 0;
        NtQuerySystemTime(&mut now);
        let now = now as u64 + FROM_1582;
        let next = |last: u64| Some(now.max(last + RANGE));
        let before = LAST.try_update(Relaxed, Relaxed, next).unwrap_or(0);
        let own = OWN.load(Relaxed).to_le_bytes();
        *time = now.max(before + RANGE);
        *range = RANGE as u32;
        *sequence = u16::from_le_bytes([own[6], own[7]]) as u32 & 0x3FFF;
        // With the bit of those that are not of a network card.
        *node = [own[0] | 1, own[1], own[2], own[3], own[4], own[5]];
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAreMappedFilesTheSame(one: u64, another: u64) -> Status {
    let ask = kernel32!("K32GetMappedFileNameW" as fn(u64, u64, *mut u16, u32) -> u32);
    let name = |address| {
        let mut name = alloc::vec![0; 0x400];
        let size = name.len() as u32;
        let mut length = 0;
        as_status(|| {
            length = unsafe { ask(THIS_PROCESS, address, name.as_mut_ptr(), size) };
            length as i32
        });
        name.truncate(length as usize);
        name
    };
    match (name(one), name(another)) {
        (a, b) if a.is_empty() || b.is_empty() => Status(0xC000_0141), // STATUS_INVALID_ADDRESS
        (a, b) if a == b => Status::SUCCESS,
        _ => Status(0xC000_00D4), // STATUS_NOT_SAME_DEVICE
    }
}

/// How many times it has been requested, and its name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryInformationAtom(
    atom: u16,
    class: u32,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
) -> Status {
    const HEADER: u32 = 6;
    /// It cannot be deleted.
    const PINNED: u16 = 1;
    if class != 0 {
        return Status::INVALID_INFO_CLASS;
    }
    let ask = kernel32!("GlobalGetAtomNameW" as fn(u16, *mut u16, i32) -> u32);
    let uses = kernel32!("MiOsGlobalAtomUses" as fn(u16) -> u32);
    let mut name = [0; 256];
    let mut length = 0;
    let status = as_status(|| {
        length = unsafe { ask(atom, name.as_mut_ptr(), name.len() as i32) };
        length as i32
    });
    if !status.is_success() {
        return status;
    }
    unsafe {
        let whole = HEADER + (length + 1) * 2;
        if !needed.is_null() {
            *needed = whole;
        }
        if size < whole {
            return match size < HEADER {
                true => Status::INFO_LENGTH_MISMATCH,
                false => BUFFER_TOO_SMALL,
            };
        }
        target.write(uses(atom).min(u16::MAX as u32) as u16);
        target.add(1).write(if atom < 0xC000 { PINNED } else { 0 });
        target.add(2).write(length as u16 * 2);
        target
            .add(3)
            .copy_from_nonoverlapping(name.as_ptr(), length as usize + 1);
    }
    Status::SUCCESS
}

/// Only what `GetLogicalProcessorInformationEx` tells.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQuerySystemInformationEx(
    class: u32,
    query: *const u32,
    query_size: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const PROCESSORS: u32 = 107;
    if class != PROCESSORS {
        return Status::INVALID_INFO_CLASS;
    }
    if query.is_null() || query_size < size_of::<u32>() as u32 {
        return Status::INVALID_PARAMETER;
    }
    let ask = kernel32!("GetLogicalProcessorInformationEx" as fn(u32, *mut u8, *mut u32) -> i32);
    let mut size = size;
    let status = as_status(|| unsafe { ask(*query, target, &mut size) });
    if !needed.is_null() {
        unsafe { *needed = size };
    }
    match status {
        BUFFER_TOO_SMALL => Status::INFO_LENGTH_MISMATCH,
        status => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetNativeSystemInformation(
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    unsafe { NtQuerySystemInformation(class, target, size, needed) }
}

/// It can shut down and restart, but not sleep.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtInitiatePowerAction(
    action: u32,
    _least: u32,
    _flags: u32,
    _asynchronous: u8,
) -> Status {
    let action = match action {
        0 => return Status::SUCCESS,
        4 => 0,
        5 => 1,
        6 => 2,
        2 | 3 | 7 => return Status::NOT_SUPPORTED,
        _ => return Status::INVALID_PARAMETER,
    };
    unsafe { NtShutdownSystem(action) }
}

/// The priority of the thread that waits does not change here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetEventBoostPriority(event: u64) -> Status {
    unsafe { NtSetEvent(event, ptr::null_mut()) }
}

/// With 32-bit handles.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtWaitForMultipleObjects32(
    count: u32,
    handles: *const i32,
    kind: u32,
    alertable: u8,
    timeout: *const i64,
) -> Status {
    const MOST: usize = 64;
    let count = count as usize;
    if !(1..=MOST).contains(&count) {
        return Status(0xC000_00EF); // STATUS_INVALID_PARAMETER_1
    }
    let mut wide = [0; MOST];
    for (at, handle) in wide.iter_mut().enumerate().take(count) {
        *handle = unsafe { *handles.add(at) } as i64 as u64;
    }
    unsafe { NtWaitForMultipleObjects(count as u32, wide.as_ptr(), kind, alertable, timeout) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlpQueryDefaultUILanguage(target: *mut u16, _flags: u32) -> Status {
    unsafe { crate::more::NtQueryDefaultUILanguage(target) }
}

// --- Windows ---

macro_rules! windows {
    ($($name:ident = $old:literal;)*) => { $(
        /// `user32` does it. Without it there are no windows either.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(window: u64, message: u32, a: u64, b: u64) -> u64 {
            match crate::loader::from_loaded("user32.dll", $old) {
                0 => 0,
                address => unsafe {
                    let act: unsafe extern "system" fn(u64, u32, u64, u64) -> u64 =
                        core::mem::transmute(address);
                    act(window, message, a, b)
                },
            }
        }
    )* };
}

windows! {
    NtdllDefWindowProc_A = c"DefWindowProcA";
    NtdllDefWindowProc_W = c"DefWindowProcW";
    NtdllDialogWndProc_A = c"DefDlgProcA";
    NtdllDialogWndProc_W = c"DefDlgProcW";
}

/// The functions of the windows of `user32`: wide, narrow and those of the messages.
static WINDOW_FUNCTIONS: crate::sync::Lock<Option<[Box<[u64]>; 3]>> = crate::sync::Lock::new(None);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeNtUserPfn(
    wide: *const u64,
    wide_size: u32,
    narrow: *const u64,
    narrow_size: u32,
    messages: *const u64,
    messages_size: u32,
) -> Status {
    let mut known = WINDOW_FUNCTIONS.lock();
    if known.is_some() {
        return Status::INVALID_PARAMETER;
    }
    let copy = |from: *const u64, size: u32| -> Box<[u64]> {
        unsafe { core::slice::from_raw_parts(from, size as usize / 8) }.into()
    };
    let sources = [
        (wide, wide_size),
        (narrow, narrow_size),
        (messages, messages_size),
    ];
    *known = Some(sources.map(|(from, size)| copy(from, size)));
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRetrieveNtUserPfn(
    wide: *mut *const u64,
    narrow: *mut *const u64,
    messages: *mut *const u64,
) -> Status {
    let known = WINDOW_FUNCTIONS.lock();
    let Some(known) = &*known else {
        return Status::INVALID_PARAMETER;
    };
    for (target, own) in [wide, narrow, messages].into_iter().zip(known) {
        unsafe { *target = own.as_ptr() };
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlResetNtUserPfn() -> Status {
    match WINDOW_FUNCTIONS.lock().take() {
        Some(_) => Status::SUCCESS,
        None => Status::INVALID_PARAMETER,
    }
}

// --- Files with the thread pool ---

type IoCallback = unsafe extern "system" fn(u64, u64, u64, *mut IoStatus, *const Io);

/// `TP_IO`: on top of that of `kernel32`, which gives the result in another way.
pub struct Io {
    own: AtomicU64,
    callback: IoCallback,
    context: u64,
}

unsafe extern "system" fn deliver(
    instance: u64,
    io: *const Io,
    operation: u64,
    error: u32,
    count: u64,
    _own: u64,
) {
    let mut result = IoStatus {
        status: status_of(error).0 as u64,
        information: count,
    };
    unsafe { ((*io).callback)(instance, (*io).context, operation, &mut result, io) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpAllocIoCompletion(
    target: *mut *const Io,
    file: u64,
    callback: IoCallback,
    context: u64,
    environment: u64,
) -> Status {
    let create = kernel32!("CreateThreadpoolIo" as fn(u64, u64, u64, u64) -> u64);
    let io = Box::into_raw(Box::new(Io {
        own: AtomicU64::new(0),
        callback,
        context,
    }));
    let deliver = deliver as *const () as u64;
    let status = as_status(|| unsafe {
        let own = create(file, deliver, io as u64, environment);
        (*io).own.store(own, Relaxed);
        (own != 0) as i32
    });
    unsafe {
        match status.is_success() {
            true => *target = io,
            // Nobody has got to know it.
            false => drop(Box::from_raw(io)),
        }
    }
    status
}

/// Some notification may still be on its way, so its memory, which is very little, is not freed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpReleaseIoCompletion(io: *const Io) {
    unsafe { kernel32!("CloseThreadpoolIo" as fn(u64) -> ())((*io).own.load(Relaxed)) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpStartAsyncIoOperation(io: *const Io) {
    unsafe { kernel32!("StartThreadpoolIo" as fn(u64) -> ())((*io).own.load(Relaxed)) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpCancelAsyncIoOperation(io: *const Io) {
    unsafe { kernel32!("CancelThreadpoolIo" as fn(u64) -> ())((*io).own.load(Relaxed)) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TpWaitForIoCompletion(io: *const Io, cancel: u8) {
    let wait = kernel32!("WaitForThreadpoolIoCallbacks" as fn(u64, i32) -> ());
    unsafe { wait((*io).own.load(Relaxed), (cancel != 0) as i32) };
}

// --- Debugging ---

/// `TEB.DbgSsReserved[1]`.
const DEBUG_OBJECT: usize = 0x16A8;

fn debug_object() -> *mut u64 {
    crate::teb().cast::<u8>().wrapping_add(DEBUG_OBJECT).cast()
}

#[unsafe(no_mangle)]
pub extern "system" fn DbgUiGetThreadDebugObject() -> u64 {
    // SAFETY: the environment block is always valid.
    unsafe { *debug_object() }
}

#[unsafe(no_mangle)]
pub extern "system" fn DbgUiSetThreadDebugObject(object: u64) {
    // SAFETY: only this thread looks at it.
    unsafe { *debug_object() = object };
}

/// The thread that a debugger creates to stop a program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiRemoteBreakin(_argument: u64) -> ! {
    unsafe {
        if (*crate::peb()).flags >> 16 & 0xFF != 0 {
            core::arch::asm!("int3");
        }
        crate::thread::RtlExitUserThread(0)
    }
}

/// `kernel32` cannot create threads in other programs yet, and then this one fails too. This DLL is
/// at the same address in all of them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiIssueRemoteBreakin(process: u64) -> Status {
    let start = DbgUiRemoteBreakin as *const () as u64;
    let (mut thread, mut who) = (
        0,
        ClientId {
            process: 0,
            thread: 0,
        },
    );
    unsafe {
        let status = crate::more::RtlCreateUserThread(
            process,
            0,
            0,
            0,
            0,
            0,
            start,
            0,
            &mut thread,
            &mut who,
        );
        if status.is_success() {
            NtClose(thread);
        }
        status
    }
}

/// From `DBGUI_WAIT_STATE_CHANGE` to `DEBUG_EVENT`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DbgUiConvertStateChangeStructure(
    change: *const u64,
    target: *mut u64,
) -> Status {
    const THREAD: u32 = 2;
    const PROCESS: u32 = 3;
    const THREAD_ENDS: u32 = 4;
    const PROCESS_ENDS: u32 = 5;
    const EXCEPTION: u32 = 6;
    const BREAKPOINT: u32 = 7;
    const STEP: u32 = 8;
    const DLL: u32 = 9;
    const DLL_LEAVES: u32 = 10;
    unsafe {
        let state = *change as u32;
        let (process, thread) = (*change.add(1), *change.add(2));
        let data = change.add(3);
        // Each event takes up at most 0xA0 bytes after its code and who it is about.
        let mut event = [0_u64; 20];
        let low = |value: u64| value & 0xFFFF_FFFF;
        let code = match state {
            // Thread; then its subsystem and its start. Where its block is, is not known.
            THREAD => {
                event[..3].copy_from_slice(&[*data, 0, *data.add(2)]);
                2
            }
            // Process and thread; then subsystem, file, base, debug information and start.
            PROCESS => {
                event[..5].copy_from_slice(&[
                    *data.add(3),
                    *data,
                    *data.add(1),
                    *data.add(4),
                    *data.add(5),
                ]);
                event[6] = *data.add(7);
                3
            }
            THREAD_ENDS => {
                event[0] = low(*data);
                4
            }
            PROCESS_ENDS => {
                event[0] = low(*data);
                5
            }
            // The record of the exception, and whether it is the first time.
            EXCEPTION | BREAKPOINT | STEP => {
                event.copy_from_slice(core::slice::from_raw_parts(data, 20));
                event[19] = low(event[19]);
                1
            }
            // File, base and debug information.
            DLL => {
                event[..4].copy_from_slice(&[*data, *data.add(1), *data.add(2), *data.add(3)]);
                event[4] = 1;
                6
            }
            DLL_LEAVES => {
                event[0] = *data;
                7
            }
            _ => return Status::UNSUCCESSFUL,
        };
        *target = code | low(process) << 32;
        *target.add(1) = low(thread);
        target
            .add(2)
            .copy_from_nonoverlapping(event.as_ptr(), event.len());
    }
    Status::SUCCESS
}

// --- Messages between programs ---

/// The attributes of an ALPC message, from the highest bit down, and what each one takes up:
/// security, view, context, handle, credentials, direct and on behalf of whom.
const ATTRIBUTES: [u32; 7] = [24, 32, 32, 24, 24, 8, 8];
const ATTRIBUTES_HEADER: u32 = 8;

fn chosen(flags: u32) -> impl Iterator<Item = (u32, u32)> {
    let all = ATTRIBUTES.iter().enumerate();
    all.map(|(at, &size)| (1 << (31 - at), size))
        .filter(move |(bit, _)| flags & bit != 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn AlpcGetHeaderSize(flags: u32) -> u32 {
    ATTRIBUTES_HEADER + chosen(flags).map(|(_, size)| size).sum::<u32>()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcInitializeMessageAttribute(
    flags: u32,
    target: *mut u32,
    size: u64,
    needed: *mut u64,
) -> Status {
    let whole = AlpcGetHeaderSize(flags) as u64;
    unsafe {
        *needed = whole;
        if size < whole {
            return BUFFER_TOO_SMALL;
        }
        // Which ones there is room for, and which ones are filled in.
        target.write(flags);
        target.add(1).write(0);
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcGetMessageAttribute(attributes: *mut u32, flag: u32) -> *mut u8 {
    let room = unsafe { *attributes };
    if !flag.is_power_of_two() || room & flag == 0 {
        return ptr::null_mut();
    }
    let before = chosen(room).take_while(|&(bit, _)| bit != flag);
    let start = ATTRIBUTES_HEADER + before.map(|(_, size)| size).sum::<u32>();
    attributes.cast::<u8>().wrapping_add(start as usize)
}

/// As in Windows, the memory is touched, and the program gets the failure if it cannot be.
unsafe fn probe(address: u64, count: u64, size: u64, alignment: u64, writes: bool) {
    const PAGE: u64 = 0x1000;
    let total = count * size;
    if total == 0 {
        return;
    }
    unsafe {
        if alignment != 0 && !address.is_multiple_of(alignment) {
            crate::exception::RtlRaiseStatus(Status::DATATYPE_MISALIGNMENT);
        }
        let mut at = address;
        while at < address + total {
            let byte = at as *mut u8;
            let value = byte.read_volatile();
            if writes {
                byte.write_volatile(value);
            }
            at = (at / PAGE + 1) * PAGE;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrProbeForRead(address: u64, size: u32, alignment: u32) {
    unsafe { probe(address, 1, size as u64, alignment as u64, false) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrProbeForWrite(address: u64, size: u32, alignment: u32) {
    unsafe { probe(address, 1, size as u64, alignment as u64, true) };
}

// --- 32-bit programs ---

/// None is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWow64GetSharedInfoProcess(
    _process: u64,
    is_one: *mut u8,
    information: *mut [u32; 4],
) -> Status {
    unsafe {
        *is_one = 0;
        if !information.is_null() {
            *information = [0; 4];
        }
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlOpenCrossProcessEmulatorWorkConnection(
    _process: u64,
    section: *mut u64,
    address: *mut u64,
) {
    unsafe { (*section, *address) = (0, 0) };
}

// --- Fixed answers ---

nothing! {
    // There is no other processor being imitated, nor lists of work for whoever imitates it.
    RtlIsEcCode RtlWow64PopAllCrossProcessWorkFromWorkList RtlWow64PopCrossProcessWorkFromFreeList
    RtlWow64PushCrossProcessWorkOntoFreeList RtlWow64PushCrossProcessWorkOntoWorkList
    RtlWow64RequestCrossProcessHeavyFlush
    // There is no `csrss` to send messages to, so nothing is prepared for it either.
    CsrAllocateCaptureBuffer CsrAllocateCapturePointer CsrAllocateMessagePointer
    CsrCaptureMessageBuffer CsrCaptureMessageString CsrCaptureTimeout CsrFreeCaptureBuffer
    CsrClientMaxMessage CsrClientSendMessage CsrpProcessCallbackRequest
    // Modules with the resources in another language: none is loaded.
    LdrLoadAlternateResourceModule LdrUnloadAlternateResourceModule
    LdrFlushAlternateResourceModules
    // They return nothing and here they have nothing to do.
    LdrSetDllManifestProber RtlDebugPrintTimes RtlDumpResource RtlProtectHeap
    RtlFreeActivationContextStack RtlFreeThreadActivationContextStack RtlResetRtlTranslations
    RtlSetUnicodeCallouts
    // The blocks do not have tags.
    RtlCreateTagHeap RtlQueryTagHeap
    // A length: that of no name.
    RtlGuidToPropertySetName
    // The streams that would be counted cannot be created.
    RtlReleaseMemoryStream RtlFinalReleaseOutOfProcessMemoryStream
}

/// `E_NOTIMPL`: these return an `HRESULT`.
const NOT_IMPLEMENTED: Status = Status(0x8000_4001);

answers! {
    NOT_IMPLEMENTED => {
        RtlQueryInterfaceMemoryStream RtlReadMemoryStream RtlReadOutOfProcessMemoryStream
        RtlRevertMemoryStream RtlWriteMemoryStream
    }
    Status::OBJECT_NAME_NOT_FOUND => {
        // There are no keyed events with a name, nor licences of Windows.
        NtOpenKeyedEvent NtQueryLicenseValue
    }
    // The compatibility database.
    NOT_FOUND => { NtApphelpCacheControl }
    // The machine starts with a BIOS, or as if it did.
    Status::NOT_IMPLEMENTED => { NtQuerySystemEnvironmentValue NtQuerySystemEnvironmentValueEx }
    // Only for administrators.
    Status::PRIVILEGE_NOT_HELD => { NtSetDefaultLocale NtSetDefaultUILanguage }
    Status::NOT_SUPPORTED => {
        CsrClientCallServer CsrClientConnectToServer CsrClientThreadConnect
        CsrIdentifyAlertableThread CsrNewThread CsrSetPriorityClass
        NtAcceptConnectPort NtCompleteConnectPort NtImpersonateClientOfPort NtListenPort
        NtReadRequestData NtRegisterThreadTerminatePort NtReplyPort NtReplyWaitReceivePort
        NtReplyWaitReceivePortEx NtRequestWaitReplyPort NtWriteRequestData
        // There are no debuggers.
        DbgUiConnectToDbg DbgUiContinue DbgUiDebugActiveProcess DbgUiStopDebugging
        DbgUiWaitStateChange
        LdrEnumResources LdrInitShimEngineDynamic LdrSetAppCompatDllRedirectionCallback
        NtAlertThread NtConvertBetweenAuxiliaryCounterAndPerformanceCounter NtCreateMailslotFile
        NtGetNlsSectionPtr NtInitializeNlsFiles RtlGetLocaleFileMappingAddress
        NtMapUserPhysicalPagesScatter NtOpenPrivateNamespace NtRaiseHardError
        NtSetIntervalProfile NtTraceControl NtTraceEvent NtWorkerFactoryWorkerReady
        // Those of before `NtCreateUserProcess` and `NtCreateThreadEx`.
        NtCreateProcessEx NtCreateThread
        // Changes to the registry that are all made or none.
        RtlAbortRXact RtlAddActionToRXact RtlAddAttributeActionToRXact RtlApplyRXact
        RtlApplyRXactNoFlush RtlInitializeRXact RtlStartRXact
        RtlClosePropertySet RtlCreatePropertySet RtlEnumerateProperties RtlFlushPropertySet
        RtlPropertySetNameToGuid RtlQueryProperties RtlQueryPropertyNames RtlQueryPropertySet
        RtlSetProperties RtlSetPropertyClassId RtlSetPropertyNames RtlSetPropertySetClassId
        RtlConvertUiListToApiList RtlCreateAndSetSD RtlCreateUserSecurityObject
        RtlNewInstanceSecurityObject RtlNewSecurityGrantedAccess
        RtlDeleteOwnersRanges RtlDeleteRange RtlFindRange
        RtlExtendHeap RtlUsageHeap RtlWalkHeap RtlZeroHeap
        RtlQueryProcessBackTraceInformation RtlQueryProcessHeapInformation
        RtlQueryProcessLockInformation
        RtlQueueApcWow64Thread RtlRegisterSecureMemoryCacheCallback RtlRemoteCall
        // The locks of here are not taken in halves.
        RtlpUnWaitCriticalSection RtlpWaitForCriticalSection
        RtlWow64GetCpuAreaInfo RtlWow64GetCurrentCpuArea RtlWow64GetThreadContext
        RtlWow64GetThreadSelectorEntry RtlWow64SetThreadContext RtlWow64SuspendThread
    }
}
