//! Documented functions that only the odd program asks for. Almost all of them ask about parts of
//! Windows that windrost does not have, and answer that they are not there.

use crate::locale::Locale;
use crate::mapping::OpenFileMappingW;
use crate::memory::VirtualQuery;
use crate::permissions::AccessCheck;
use crate::text::{copy_text, wide};
use crate::{Bool, FALSE, SetLastError, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{MemoryBasicInformation, Status};
use core::ptr;

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

// --- Permisos ---

/// Like `AccessCheck`: the rules for only one kind of object are not looked at.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AccessCheckByType(
    descriptor: *const u8,
    _own: u64,
    token: u64,
    wanted: u32,
    _types: u64,
    _type_count: u32,
    mapping: *const [u32; 4],
    privileges: u64,
    privileges_size: *mut u32,
    granted: *mut u32,
    result: *mut Bool,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        AccessCheck(
            descriptor,
            token,
            wanted,
            mapping,
            privileges,
            privileges_size,
            granted,
            result,
        )
    }
}

/// Two lists, of one identifier each. Everything is freed with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeriveCapabilitySidsFromName(
    name: *const u16,
    groups: *mut *mut u64,
    group_count: *mut u32,
    sids: *mut *mut u64,
    sid_count: *mut u32,
) -> Bool {
    const LONGEST: usize = 48;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlDeriveCapabilitySidsFromName(
            name: *const comun::nt::UnicodeString,
            group: *mut u8,
            capability: *mut u8,
        ) -> Status;
    }
    if name.is_null() || groups.is_null() || sids.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let new = |size| crate::memory::LocalAlloc(0, size);
    unsafe {
        let name = crate::text::wide(name);
        let name = comun::nt::UnicodeString {
            length: name.len() as u16 * 2,
            maximum_length: name.len() as u16 * 2,
            buffer: name.as_ptr().cast_mut(),
        };
        let blocks = [new(LONGEST), new(LONGEST), new(8), new(8)];
        if blocks.iter().any(|block| block.is_null()) {
            for block in blocks {
                crate::memory::LocalFree(block);
            }
            return fail(error::NOT_ENOUGH_MEMORY);
        }
        let [group, sid, group_list, sid_list] = blocks;
        *group_list.cast::<u64>() = group as u64;
        *sid_list.cast::<u64>() = sid as u64;
        (*groups, *sids) = (group_list.cast(), sid_list.cast());
        (*group_count, *sid_count) = (1, 1);
        crate::check(RtlDeriveCapabilitySidsFromName(&name, group, sid))
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaLookupOpenLocalPolicy(
    _attributes: u64,
    _access: u32,
    _target: u64,
) -> Status {
    Status::NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaLookupGetDomainInfo(_policy: u64, _class: u32, _target: u64) -> Status {
    Status::INVALID_HANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaLookupClose(_policy: u64) -> Status {
    Status::INVALID_HANDLE
}

/// None has been given that needs freeing.
#[unsafe(no_mangle)]
pub extern "system" fn LsaLookupFreeMemory(_block: u64) -> Status {
    Status::SUCCESS
}

// --- The inside of the graphics card, which cannot be seen in windrost ---

macro_rules! no_adapter {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(_asked: u64) -> Status {
            Status::INVALID_PARAMETER
        }
    )* };
}

no_adapter! { D3DKMTOpenAdapterFromLuid D3DKMTQueryAdapterInfo D3DKMTEscape D3DKMTCloseAdapter }

/// `DdQueryDisplaySettingsUniqueness`: a number that changes with the display settings, and here
/// they are always the same.
#[unsafe(no_mangle)]
pub extern "system" fn GdiEntry13() -> u32 {
    1
}

// --- Packages, devices and notifications ---

/// There are no packages to depend on.
#[unsafe(no_mangle)]
pub extern "system" fn TryCreatePackageDependency(
    _user: u64,
    _family: *const u16,
    _version: u64,
    _processors: u32,
    _lifetime: u32,
    _artifact: *const u16,
    _options: u32,
    _target: *mut *mut u16,
) -> i32 {
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub extern "system" fn DeletePackageDependency(_id: *const u16) -> i32 {
    E_INVALIDARG
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DevCreateObjectQuery(
    _kind: u32,
    _flags: u32,
    _property_count: u32,
    _properties: u64,
    _filter_count: u32,
    _filters: u64,
    _callback: u64,
    _context: u64,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub extern "system" fn DevCloseObjectQuery(_query: u64) {}

/// Devices made by a program. Creating them requires privileges.
#[unsafe(no_mangle)]
pub extern "system" fn SwDeviceCreate(
    _enumerator: *const u16,
    _parent: *const u16,
    _information: u64,
    _property_count: u32,
    _properties: u64,
    _callback: u64,
    _context: u64,
    _target: u64,
) -> i32 {
    const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;
    E_ACCESSDENIED
}

#[unsafe(no_mangle)]
pub extern "system" fn SwDeviceSetLifetime(_device: u64, _lifetime: i32) -> i32 {
    E_INVALIDARG
}

#[unsafe(no_mangle)]
pub extern "system" fn SwDeviceClose(_device: u64) {}

/// The new features that Windows turns on little by little: nothing is known about any of them, and
/// the program uses its built-in default.
#[unsafe(no_mangle)]
pub extern "system" fn GetFeatureEnabledState(_feature: u32, _when: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFeatureVariant(
    _feature: u32,
    _when: u32,
    _payload: *mut u32,
    has_notification: *mut Bool,
) -> u32 {
    if !has_notification.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *has_notification = FALSE };
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RecordFeatureUsage(_feature: u32, _kind: u32, _more: u32, _origin: u64) {}

#[unsafe(no_mangle)]
pub extern "system" fn RecordFeatureError(_feature: u32, _error: u64) {}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SubscribeFeatureStateChangeNotification(
    subscription: *mut u64,
    _callback: u64,
    _context: u64,
) {
    if !subscription.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *subscription = 0 };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnsubscribeFeatureStateChangeNotification(_subscription: u64) {}

#[unsafe(no_mangle)]
pub extern "system" fn IsDeveloperModeEnabled() -> Bool {
    FALSE
}

/// A program that is not from the store is not suspended: the notification would never arrive.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterAppStateChangeNotification(
    _callback: u64,
    _context: u64,
    target: *mut u64,
) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 1 };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterAppStateChangeNotification(_registration: u64) {}

/// On registering it reports the current state, and after that it does not change.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PowerRegisterForEffectivePowerModeNotifications(
    _version: u32,
    callback: Option<extern "system" fn(u32, u64)>,
    context: u64,
    target: *mut u64,
) -> i32 {
    const BALANCED: u32 = 2;
    let Some(callback) = callback.filter(|_| !target.is_null()) else {
        return E_INVALIDARG;
    };
    // SAFETY: the caller guarantees it.
    unsafe { *target = 1 };
    callback(BALANCED, context);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerUnregisterFromEffectivePowerModeNotifications(_id: u64) -> i32 {
    0
}

/// There are no services, so the handle cannot belong to one.
#[unsafe(no_mangle)]
pub extern "system" fn WaitServiceState(
    _service: u64,
    _state: u32,
    _timeout: u32,
    _cancel: u64,
) -> u32 {
    error::INVALID_HANDLE
}

// --- Memoria ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenFileMappingFromApp(
    access: u32,
    inherit: Bool,
    name: *const u16,
) -> u64 {
    unsafe { OpenFileMappingW(access, inherit, name) }
}

/// `WIN32_MEMORY_REGION_INFORMATION`: the whole region that was reserved at once.
#[repr(C)]
pub struct Region {
    base: u64,
    protection: u32,
    flags: u32,
    size: u64,
    committed: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryVirtualMemoryInformation(
    process: u64,
    address: u64,
    class: u32,
    target: *mut Region,
    size: usize,
    returned: *mut usize,
) -> Bool {
    const CURRENT_PROCESS: u64 = u64::MAX;
    const REGION: u32 = 0;
    const COMMITTED: u32 = 0x1000;
    const FREE: u32 = 0x1_0000;
    const PRIVATE: u32 = 0x2_0000;
    const MAPPED: u32 = 0x4_0000;
    const IMAGE: u32 = 0x100_0000;
    if class != REGION || process != CURRENT_PROCESS {
        return fail(error::NOT_SUPPORTED);
    }
    if size < size_of::<Region>() || target.is_null() {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    let query = |address| {
        let mut found = MemoryBasicInformation::default();
        // SAFETY: what is stated fits.
        let size = unsafe { VirtualQuery(address, &mut found, size_of_val(&found)) };
        (size != 0 && found.state != FREE).then_some(found)
    };
    let Some(first) = query(address) else {
        return fail(error::INVALID_ADDRESS);
    };
    let mut region = Region {
        base: first.allocation_base,
        protection: first.allocation_protection,
        flags: match first.kind {
            PRIVATE => 1,
            MAPPED => 2,
            IMAGE => 4,
            _ => 0,
        },
        size: 0,
        committed: 0,
    };
    while let Some(part) = query(region.base + region.size)
        && part.allocation_base == region.base
    {
        region.size += part.size;
        if part.state == COMMITTED {
            region.committed += part.size;
        }
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        target.write(region);
        if !returned.is_null() {
            *returned = size_of::<Region>();
        }
    }
    TRUE
}

/// Ends the program because it was unable to reserve `size` bytes.
#[unsafe(no_mangle)]
pub extern "system" fn TerminateProcessOnMemoryExhaustion(_size: usize) {
    const NO_MEMORY: u32 = 0xC000_0017;
    crate::process::TerminateProcess(u64::MAX, NO_MEMORY);
}

// --- Escrituras ---

/// Which script a character belongs to (ISO 15924). Those common to several do not count.
fn script(c: char) -> &'static str {
    const RANGES: [(u32, u32, &str); 24] = [
        (0x0041, 0x005A, "Latn"),
        (0x0061, 0x007A, "Latn"),
        (0x00AA, 0x00AA, "Latn"),
        (0x00BA, 0x00BA, "Latn"),
        (0x00C0, 0x00D6, "Latn"),
        (0x00D8, 0x00F6, "Latn"),
        (0x00F8, 0x02B8, "Latn"),
        (0x0300, 0x036F, "Zinh"),
        (0x0370, 0x03FF, "Grek"),
        (0x0400, 0x052F, "Cyrl"),
        (0x0531, 0x058A, "Armn"),
        (0x0591, 0x05F4, "Hebr"),
        (0x0600, 0x06FF, "Arab"),
        (0x0900, 0x097F, "Deva"),
        (0x0E01, 0x0E5B, "Thai"),
        (0x10A0, 0x10FF, "Geor"),
        (0x1E00, 0x1EFF, "Latn"),
        (0x1F00, 0x1FFE, "Grek"),
        (0x3041, 0x309F, "Hira"),
        (0x30A1, 0x30FF, "Kana"),
        (0x3400, 0x4DBF, "Hani"),
        (0x4E00, 0x9FFF, "Hani"),
        (0xAC00, 0xD7A3, "Hang"),
        (0x2_0000, 0x3_FFFF, "Hani"),
    ];
    let code = c as u32;
    let found = RANGES
        .iter()
        .find(|(first, last, _)| (first..=last).contains(&&code));
    found.map_or("Zyyy", |(_, _, name)| name)
}

unsafe fn letters<'a>(text: *const u16, length: i32) -> &'a [u16] {
    // SAFETY: the caller guarantees it.
    unsafe {
        match usize::try_from(length) {
            Ok(length) => core::slice::from_raw_parts(text, length),
            Err(_) => wide(text),
        }
    }
}

/// The scripts of a text in alphabetical order, each followed by a semicolon.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStringScripts(
    flags: u32,
    text: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    const WITH_COMMON: u32 = 1;
    if text.is_null() || length < -1 || size < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let text = unsafe { letters(text, length) };
    let letters = char::decode_utf16(text.iter().copied());
    let scripts = letters.map(|c| c.map_or("Zyyy", script));
    let mut names: Vec<&str> = scripts
        .filter(|&name| flags & WITH_COMMON != 0 || !matches!(name, "Zyyy" | "Zinh"))
        .collect();
    names.sort_unstable();
    names.dedup();
    let list: String = names.iter().flat_map(|name| [name, ";"]).collect();
    let list: Vec<u16> = list.encode_utf16().collect();
    let needed = list.len() as i32 + 1;
    if size == 0 {
        return needed;
    }
    if target.is_null() || size < needed {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    // SAFETY: it has just been checked that it fits.
    unsafe { copy_text(&list, target, size as u32) };
    needed
}

/// Are all the scripts of `tested` in `known`?
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerifyScripts(
    flags: u32,
    known: *const u16,
    known_length: i32,
    tested: *const u16,
    tested_length: i32,
) -> Bool {
    /// Latin letters are valid even if they are not in the list.
    const LATIN_TOO: u32 = 1;
    if known.is_null() || tested.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let [known, tested] = unsafe { [letters(known, known_length), letters(tested, tested_length)] }
        .map(String::from_utf16_lossy);
    let is_known = |name: &str| {
        flags & LATIN_TOO != 0 && name == "Latn" || known.split(';').any(|other| other == name)
    };
    SetLastError(0);
    let mut names = tested.split(';').filter(|name| !name.is_empty());
    names.all(is_known) as Bool
}

// --- Durations, dates and times ---

/// Writes a duration in units of 100 ns. The first unit of the format takes everything that does
/// not fit in the others.
fn duration_text(duration: u64, pattern: &[u16]) -> String {
    const SECOND: u64 = 10_000_000;
    let pattern = String::from_utf16_lossy(pattern);
    let mut letters = pattern.chars().peekable();
    let has = |unit: char| {
        let mut quoted = false;
        pattern.chars().any(|c| {
            quoted ^= c == '\'';
            !quoted && c == unit
        })
    };
    let units = [('d', 86_400), ('h', 3600), ('m', 60), ('s', 1)];
    let mut result = String::new();
    while let Some(c) = letters.next() {
        if c == '\'' {
            while let Some(c) = letters.next() {
                if c != '\'' {
                    result.push(c);
                } else if letters.next_if_eq(&'\'').is_some() {
                    result.push('\'');
                } else {
                    break;
                }
            }
            continue;
        }
        let mut count = 1;
        while matches!(c, 'd' | 'h' | 'H' | 'm' | 's' | 'f') && letters.next_if_eq(&c).is_some() {
            count += 1;
        }
        if c == 'f' {
            let digits = alloc::format!("{:07}00", duration % SECOND);
            result.push_str(&digits[..count.min(9)]);
            continue;
        }
        let Some(at) = units
            .iter()
            .position(|(unit, _)| *unit == c.to_ascii_lowercase())
        else {
            result.push(c);
            continue;
        };
        let above = units[..at].iter().rev().find(|(unit, _)| has(*unit));
        let mut seconds = duration / SECOND;
        if let Some((_, size)) = above {
            seconds %= size;
        }
        result.push_str(&alloc::format!("{:0count$}", seconds / units[at].1));
    }
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDurationFormatEx(
    _locale: *const u16,
    _flags: u32,
    time: *const [u16; 8],
    duration: u64,
    pattern: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    const USUAL: &str = "h:mm:ss";
    // SAFETY: the caller guarantees it.
    unsafe {
        let duration = match time.as_ref() {
            // Of a time only its parts count, without the date.
            Some(&[_, _, _, _, hour, minute, second, thousandths]) => {
                let seconds = hour as u64 * 3600 + minute as u64 * 60 + second as u64;
                (seconds * 1000 + thousandths as u64) * 10_000
            }
            None => duration,
        };
        let usual: Vec<u16> = USUAL.encode_utf16().collect();
        let pattern = if pattern.is_null() {
            &usual[..]
        } else {
            wide(pattern)
        };
        let text: Vec<u16> = duration_text(duration, pattern).encode_utf16().collect();
        let needed = text.len() as i32 + 1;
        if size == 0 {
            return needed;
        }
        if target.is_null() || size < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        copy_text(&text, target, size as u32);
        needed
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDurationFormat(
    _locale: u32,
    flags: u32,
    time: *const [u16; 8],
    duration: u64,
    pattern: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe { GetDurationFormatEx(ptr::null(), flags, time, duration, pattern, target, size) }
}

/// The formats, the usual one first. `callback` says whether it wants more.
fn offer(patterns: &[&str], mut callback: impl FnMut(*mut u16) -> Bool) {
    for pattern in patterns {
        let mut pattern: Vec<u16> = pattern.encode_utf16().chain([0]).collect();
        if callback(pattern.as_mut_ptr()) == FALSE {
            break;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDateFormatsExEx(
    callback: Option<extern "system" fn(*mut u16, u32, u64) -> Bool>,
    locale: *const u16,
    flags: u32,
    context: u64,
) -> Bool {
    const GREGORIAN: u32 = 1;
    let Some(locale) = (unsafe { Locale::by_name(locale) }) else {
        return fail(error::INVALID_PARAMETER);
    };
    let Some(patterns) = locale.language.date_formats(flags) else {
        return fail(error::INVALID_FLAGS);
    };
    let Some(callback) = callback else {
        return fail(error::INVALID_PARAMETER);
    };
    offer(&patterns, |pattern| callback(pattern, GREGORIAN, context));
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumTimeFormatsEx(
    callback: Option<extern "system" fn(*mut u16, u64) -> Bool>,
    locale: *const u16,
    flags: u32,
    context: u64,
) -> Bool {
    let Some(locale) = (unsafe { Locale::by_name(locale) }) else {
        return fail(error::INVALID_PARAMETER);
    };
    let Some(patterns) = locale.language.time_formats(flags) else {
        return fail(error::INVALID_FLAGS);
    };
    let Some(callback) = callback else {
        return fail(error::INVALID_PARAMETER);
    };
    offer(&patterns, |pattern| callback(pattern, context));
    TRUE
}

// --- `dbghelp` ---

/// Reads from an executable its date and size, which are used to look it up on a symbol server.
#[repr(C)]
pub struct IndexInfo<T> {
    size: u32,
    file: [T; 261],
    stripped: Bool,
    timestamp: u32,
    image_size: u32,
    debug_file: [T; 261],
    debug_id: [u8; 16],
    signature: u32,
    age: u32,
}

unsafe fn index<T: Copy + Default>(
    path: &[u16],
    target: *mut IndexInfo<T>,
    convert: impl Fn(&[u16]) -> Vec<T>,
) -> Bool {
    const NEEDED: usize = 1024;
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if (*target).size as usize != size_of::<IndexInfo<T>>() {
            return fail(error::INVALID_PARAMETER);
        }
        let Some(start) = crate::profile::start_of(path, NEEDED) else {
            return FALSE;
        };
        let word = |at: usize| Some(u32::from_le_bytes(*start.get(at..)?.first_chunk()?));
        let found = (|| {
            let header = word(0x3C)? as usize;
            let is_program =
                start.starts_with(b"MZ") && start.get(header..)?.starts_with(b"PE\0\0");
            // The date, and how much the image takes up in memory.
            is_program.then_some(())?;
            Some((word(header + 8)?, word(header + 24 + 56)?))
        })();
        let Some((timestamp, image_size)) = found else {
            const BAD_FORMAT: u32 = 11;
            return fail(BAD_FORMAT);
        };
        let is_separator = |&c: &u16| c == b'\\' as u16 || c == b'/' as u16;
        let name = path.iter().rposition(is_separator).map_or(0, |at| at + 1);
        let name = convert(&path[name..]);
        let target = &mut *target;
        target.file = [T::default(); 261];
        target.debug_file = [T::default(); 261];
        let count = name.len().min(260);
        target.file[..count].copy_from_slice(&name[..count]);
        (target.timestamp, target.image_size) = (timestamp, image_size);
        (target.stripped, target.signature, target.age) = (FALSE, 0, 0);
        target.debug_id = [0; 16];
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymSrvGetFileIndexInfoW(
    path: *const u16,
    target: *mut IndexInfo<u16>,
    _flags: u32,
) -> Bool {
    unsafe { index(wide(path), target, <[u16]>::to_vec) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymSrvGetFileIndexInfo(
    path: *const u8,
    target: *mut IndexInfo<u8>,
    _flags: u32,
) -> Bool {
    let narrow = |text: &[u16]| String::from_utf16_lossy(text).into_bytes();
    unsafe {
        let path = crate::text::to_wide(path);
        index(path.strip_suffix(&[0]).unwrap_or(&path), target, narrow)
    }
}

/// Another way to reach a file that is already open, with its own permissions.
#[unsafe(no_mangle)]
pub extern "system" fn ReOpenFile(file: u64, access: u32, sharing: u32, flags: u32) -> u64 {
    const OPEN_EXISTING: u32 = 3;
    let mut path = [0; 1024];
    // SAFETY: how much fits is stated, and the text ends in a null.
    unsafe {
        let room = path.len() as u32;
        let length = crate::volume::GetFinalPathNameByHandleW(file, path.as_mut_ptr(), room, 0);
        if length == 0 || length >= room {
            return crate::INVALID_HANDLE;
        }
        let none = core::ptr::null();
        crate::file::CreateFileW(
            path.as_ptr(),
            access,
            sharing,
            none,
            OPEN_EXISTING,
            flags,
            0,
        )
    }
}
