//! What is inside an image, whether loaded or as it is in its file: headers, sections, exports,
//! relocations and resources.

use crate::bridge::as_status;
use crate::rtl::{RtlGetLastWin32Error, RtlSetLastWin32Error};
use comun::nt::Status;
use core::ffi::CStr;
use core::ptr;

const NOT_FOUND: Status = Status(0xC000_0225);
const HEADERS_32: u16 = 0x10B;
const HEADERS_64: u16 = 0x20B;

/// `IMAGE_SECTION_HEADER`.
#[repr(C)]
pub struct Section {
    name: [u8; 8],
    virtual_size: u32,
    address: u32,
    file_size: u32,
    file_offset: u32,
    relocations: [u32; 3],
    flags: u32,
}

unsafe fn read<T: Copy>(address: u64) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

/// The low bits of a base say how the image is loaded.
fn clean(base: u64) -> u64 {
    base & !3
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlImageNtHeader(base: u64) -> u64 {
    const MZ: u16 = 0x5A4D;
    const PE: u32 = 0x4550;
    if base == 0 || base == u64::MAX || unsafe { read::<u16>(base) } != MZ {
        return 0;
    }
    let offset = unsafe { read::<u32>(base + 0x3C) };
    if offset > 0x1000_0000 || unsafe { read::<u32>(base + offset as u64) } != PE {
        return 0;
    }
    base + offset as u64
}

unsafe fn sections<'a>(headers: u64) -> &'a [Section] {
    unsafe {
        let count = read::<u16>(headers + 6) as usize;
        let start = headers + 24 + read::<u16>(headers + 20) as u64;
        core::slice::from_raw_parts(start as *const Section, count)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlImageRvaToSection(
    headers: u64,
    _base: u64,
    address: u32,
) -> *const Section {
    let mut all = unsafe { sections(headers) }.iter();
    let holds = |one: &&Section| {
        let size = one.file_size.max(one.virtual_size);
        address >= one.address && address - one.address < size
    };
    all.find(holds).map_or(ptr::null(), ptr::from_ref)
}

/// Where something is in an image that is as in its file. `hint` keeps the section for the next
/// time.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlImageRvaToVa(
    headers: u64,
    base: u64,
    address: u32,
    hint: *mut *const Section,
) -> u64 {
    let section = unsafe { RtlImageRvaToSection(headers, base, address) };
    if section.is_null() {
        return 0;
    }
    unsafe {
        if !hint.is_null() {
            *hint = section;
        }
        let inside = address - (*section).address;
        if inside >= (*section).file_size {
            return 0;
        }
        base + (*section).file_offset as u64 + inside as u64
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddressInSectionTable(
    headers: u64,
    base: u64,
    address: u32,
) -> u64 {
    unsafe { RtlImageRvaToVa(headers, base, address, ptr::null_mut()) }
}

/// A directory of the image: exports, resources, relocations…
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlImageDirectoryEntryToData(
    base: u64,
    is_loaded: u8,
    directory: u16,
    size: *mut u32,
) -> u64 {
    // A base that is not aligned is that of an image opened only to read it.
    let is_loaded = is_loaded != 0 && base & 1 == 0;
    let base = clean(base);
    unsafe {
        *size = 0;
        let headers = RtlImageNtHeader(base);
        if headers == 0 {
            return 0;
        }
        let optional = headers + 24;
        let count_at = match read::<u16>(optional) {
            HEADERS_64 => optional + 108,
            HEADERS_32 => optional + 92,
            _ => return 0,
        };
        if directory as u32 >= read::<u32>(count_at) {
            return 0;
        }
        let entry = count_at + 4 + directory as u64 * 8;
        let address = read::<u32>(entry);
        if address == 0 {
            return 0;
        }
        *size = read(entry + 4);
        let headers_size = read::<u32>(optional + 60);
        match is_loaded || address < headers_size {
            true => base + address as u64,
            false => RtlImageRvaToVa(headers, base, address, ptr::null_mut()),
        }
    }
}

/// An export of a loaded image. One that another DLL has is not followed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindExportedRoutineByName(base: u64, name: *const i8) -> u64 {
    const EXPORTS: u16 = 0;
    unsafe {
        let mut size = 0;
        let table = RtlImageDirectoryEntryToData(base, 1, EXPORTS, &mut size);
        if table == 0 {
            return 0;
        }
        let base = clean(base);
        let wanted = CStr::from_ptr(name);
        let functions = base + read::<u32>(table + 28) as u64;
        let names = base + read::<u32>(table + 32) as u64;
        let ordinals = base + read::<u32>(table + 36) as u64;
        for at in 0..read::<u32>(table + 24) as u64 {
            let name = base + read::<u32>(names + at * 4) as u64;
            if CStr::from_ptr(name as *const i8) == wanted {
                let ordinal = read::<u16>(ordinals + at * 2) as u64;
                let found = base + read::<u32>(functions + ordinal * 4) as u64;
                let is_elsewhere = (table..table + size as u64).contains(&found);
                return if is_elsewhere { 0 } else { found };
            }
        }
        0
    }
}

/// Applies the relocations of a page and gives where the next ones are.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrProcessRelocationBlock(
    page: u64,
    count: u32,
    mut entries: *const u16,
    delta: i64,
) -> *const u16 {
    for _ in 0..count {
        unsafe {
            let entry = entries.read_unaligned();
            let at = page + (entry & 0xFFF) as u64;
            match entry >> 12 {
                0 => {}
                1 => {
                    let new = read::<u16>(at).wrapping_add((delta >> 16) as u16);
                    (at as *mut u16).write_unaligned(new);
                }
                2 => {
                    let new = read::<u16>(at).wrapping_add(delta as u16);
                    (at as *mut u16).write_unaligned(new);
                }
                3 => {
                    let new = read::<u32>(at).wrapping_add(delta as u32);
                    (at as *mut u32).write_unaligned(new);
                }
                10 => {
                    let new = read::<i64>(at).wrapping_add(delta);
                    (at as *mut i64).write_unaligned(new);
                }
                _ => return ptr::null(),
            }
            entries = entries.add(1);
        }
    }
    entries
}

/// The usual CRC-32, which can be continued from another.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlComputeCrc32(start: u32, data: *const u8, length: i32) -> u32 {
    let data = match length {
        ..=0 => &[],
        _ => unsafe { core::slice::from_raw_parts(data, length as usize) },
    };
    !data.iter().fold(!start, |mut sum, &byte| {
        sum ^= byte as u32;
        for _ in 0..8 {
            sum = sum >> 1 ^ if sum & 1 != 0 { 0xEDB8_8320 } else { 0 };
        }
        sum
    })
}

/// `LDR_RESOURCE_INFO`: type, name and language.
#[repr(C)]
pub struct Wanted {
    kind: u64,
    name: u64,
    language: u64,
}

/// The description of a resource. With fewer than the three levels, what is found is a folder, and
/// those are not given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrFindResource_U(
    base: u64,
    wanted: *const Wanted,
    level: u32,
    target: *mut u64,
) -> Status {
    const LEVELS: u32 = 3;
    if level != LEVELS || wanted.is_null() {
        return Status::NOT_SUPPORTED;
    }
    let look = kernel32!("FindResourceExW" as fn(u64, u64, u64, u16) -> u64);
    let before = RtlGetLastWin32Error();
    let found = unsafe {
        let wanted = &*wanted;
        look(base, wanted.kind, wanted.name, wanted.language as u16)
    };
    let error = RtlGetLastWin32Error();
    RtlSetLastWin32Error(before);
    if found == 0 {
        return match error {
            1812 => Status(0xC000_0089), // STATUS_RESOURCE_DATA_NOT_FOUND
            1813 => Status(0xC000_008A), // STATUS_RESOURCE_TYPE_NOT_FOUND
            1814 => Status(0xC000_008B), // STATUS_RESOURCE_NAME_NOT_FOUND
            1815 => Status(0xC000_0204), // STATUS_RESOURCE_LANG_NOT_FOUND
            _ => NOT_FOUND,
        };
    }
    unsafe { *target = found };
    Status::SUCCESS
}

/// Where the data that a description tells of is, and how much there is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrAccessResource(
    base: u64,
    entry: u64,
    data: *mut u64,
    size: *mut u32,
) -> Status {
    if entry == 0 {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        if !data.is_null() {
            *data = kernel32!("LoadResource" as fn(u64, u64) -> u64)(base, entry);
        }
        if !size.is_null() {
            *size = read(entry + 4);
        }
    }
    Status::SUCCESS
}

same! {
    LdrSetDefaultDllDirectories = "SetDefaultDllDirectories"(flags: u32);
}

renamed! {
    LdrResolveDelayLoadedAPI = "ResolveDelayLoadedAPI"(base: u64, table: u64, hook: u64,
        system_hook: u64, thunk: u64, flags: u32) -> u64;
}
