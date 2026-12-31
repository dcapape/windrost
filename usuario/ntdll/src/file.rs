//! File queries that do not need a kernel call of their own.

use crate::syscalls::{
    NtClose, NtCreateFile, NtFlushBuffersFile, NtOpenFile, NtQueryDirectoryFile,
    NtQueryInformationFile,
};
use alloc::format;
use comun::nt::{
    FileBasicInformation, FileStandardInformation, IoStatus, ObjectAttributes, Status,
    UnicodeString, file, link,
};
use core::ptr;
use core::sync::atomic::{AtomicI8, Ordering};

/// Whoever has it open can do anything with it in the meantime.
const ALL: u32 = file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE;
/// `FileStatInformation`.
const STAT: u32 = 68;

/// `FILE_STAT_INFORMATION`.
#[repr(C)]
struct Stat {
    identity: u64,
    created: i64,
    accessed: i64,
    written: i64,
    changed: i64,
    allocated: i64,
    size: i64,
    attributes: u32,
    reparse_tag: u32,
    links: u32,
    /// What can be done with it: here, always everything.
    access: u32,
}

/// The times and the attributes, the sizes and the number that identifies it. For a link, those of
/// the link itself.
unsafe fn look(
    attributes: *const ObjectAttributes,
) -> Result<(FileBasicInformation, FileStandardInformation, u64), Status> {
    let mut handle = 0;
    let mut state = IoStatus::default();
    let access = file::READ_ATTRIBUTES | file::SYNCHRONIZE;
    let options = file::OPEN_REPARSE_POINT;
    // SAFETY: the pointers are the caller's or from here, and are valid during each call.
    unsafe { NtOpenFile(&mut handle, access, attributes, &mut state, ALL, options) }.ok()?;
    let query = |target: *mut u8, size: usize, class| {
        let mut state = IoStatus::default();
        // SAFETY: the same.
        unsafe { NtQueryInformationFile(handle, &mut state, target, size as u32, class) }.ok()
    };
    let mut basic = FileBasicInformation::default();
    let mut standard = FileStandardInformation::default();
    let mut identity = 0_u64;
    let (size, class) = (size_of_val(&basic), file::BASIC_INFORMATION);
    let result = query((&raw mut basic).cast(), size, class)
        .and_then(|_| {
            let (size, class) = (size_of_val(&standard), file::STANDARD_INFORMATION);
            query((&raw mut standard).cast(), size, class)
        })
        .and_then(|_| query((&raw mut identity).cast(), 8, file::IDENTITY_INFORMATION));
    // SAFETY: it is the one from before.
    unsafe { NtClose(handle) };
    result.map(|_| (basic, standard, identity))
}

/// Data of a file by its name, without the program opening it. Only `Stat`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryInformationByName(
    attributes: *const ObjectAttributes,
    io: *mut IoStatus,
    buffer: *mut u8,
    length: u32,
    class: u32,
) -> Status {
    const FULL_ACCESS: u32 = 0x1F_01FF;
    if class != STAT {
        return Status::INVALID_INFO_CLASS;
    }
    if (length as usize) < size_of::<Stat>() {
        return Status::INFO_LENGTH_MISMATCH;
    }
    unsafe {
        let (basic, standard, identity) = match look(attributes) {
            Ok(found) => found,
            Err(status) => return status,
        };
        buffer.cast::<Stat>().write_unaligned(Stat {
            identity,
            created: basic.creation_time,
            accessed: basic.last_access_time,
            written: basic.last_write_time,
            changed: basic.change_time,
            allocated: standard.allocation_size,
            size: standard.end_of_file,
            attributes: basic.attributes,
            reparse_tag: match basic.attributes & file::ATTRIBUTE_REPARSE_POINT {
                0 => 0,
                _ => link::TAG,
            },
            links: standard.links,
            access: FULL_ACCESS,
        });
        *io = IoStatus {
            status: 0,
            information: size_of::<Stat>() as u64,
        };
    }
    Status::SUCCESS
}

/// `FILE_NETWORK_OPEN_INFORMATION`.
#[repr(C)]
pub struct Full {
    created: i64,
    accessed: i64,
    written: i64,
    changed: i64,
    allocated: i64,
    size: i64,
    attributes: u32,
    unused: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryFullAttributesFile(
    attributes: *const ObjectAttributes,
    target: *mut Full,
) -> Status {
    let (basic, standard, _) = match unsafe { look(attributes) } {
        Ok(found) => found,
        Err(status) => return status,
    };
    let full = Full {
        created: basic.creation_time,
        accessed: basic.last_access_time,
        written: basic.last_write_time,
        changed: basic.change_time,
        allocated: standard.allocation_size,
        size: standard.end_of_file,
        attributes: basic.attributes,
        unused: 0,
    };
    unsafe { *target = full };
    Status::SUCCESS
}

/// It is deleted when closed. Of a link, the link itself.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDeleteFile(attributes: *const ObjectAttributes) -> Status {
    let (mut handle, mut io) = (0, IoStatus::default());
    let options = file::DELETE_ON_CLOSE | file::OPEN_REPARSE_POINT;
    unsafe {
        let status = NtOpenFile(&mut handle, file::DELETE, attributes, &mut io, ALL, options);
        match status.is_success() {
            true => NtClose(handle),
            false => status,
        }
    }
}

/// The options leave out part of the work. Everything is done.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtFlushBuffersFileEx(
    file: u64,
    flags: u32,
    _parameters: u64,
    size: u32,
    io: *mut IoStatus,
) -> Status {
    const KNOWN: u32 = 0xF;
    if flags & !KNOWN != 0 || size != 0 {
        return Status::INVALID_PARAMETER;
    }
    unsafe { NtFlushBuffersFile(file, io) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryDirectoryFileEx(
    file: u64,
    event: u64,
    routine: u64,
    context: u64,
    io: *mut IoStatus,
    buffer: *mut u8,
    length: u32,
    class: u32,
    flags: u32,
    pattern: *const UnicodeString,
) -> Status {
    const RESTART: u32 = 1;
    const SINGLE: u32 = 2;
    let (single, restart) = (flags & SINGLE != 0, flags & RESTART != 0);
    unsafe {
        NtQueryDirectoryFile(
            file,
            event,
            routine,
            context,
            io,
            buffer,
            length,
            class,
            single as u8,
            pattern,
            restart as u8,
        )
    }
}

/// The folder where Windows keeps what belongs to the disk, in its root.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateSystemVolumeInformationFolder(
    root: *const UnicodeString,
) -> Status {
    const HIDDEN_AND_SYSTEM: u32 = 6;
    const SEPARATOR: u16 = b'\\' as u16;
    let mut path = unsafe { crate::path::units(&*root) }.to_vec();
    if path.is_empty() {
        return Status::INVALID_PARAMETER;
    }
    if path.last() != Some(&SEPARATOR) {
        path.push(SEPARATOR);
    }
    path.extend("System Volume Information\0".encode_utf16());
    let name = crate::path::unicode(&path);
    let attributes = named(&name);
    let (mut handle, mut io) = (0, IoStatus::default());
    let access = file::READ_ATTRIBUTES | file::SYNCHRONIZE;
    unsafe {
        let status = NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut io,
            ptr::null(),
            HIDDEN_AND_SYSTEM,
            ALL,
            file::OPEN_IF,
            file::DIRECTORY_FILE,
            0,
            0,
        );
        match status.is_success() {
            true => NtClose(handle),
            false => status,
        }
    }
}

/// `OBJECT_ATTRIBUTES` of a whole name, without distinguishing case.
pub fn named(name: &UnicodeString) -> ObjectAttributes {
    const CASE_INSENSITIVE: u32 = 0x40;
    ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: name,
        attributes: CASE_INSENSITIVE,
        security_descriptor: 0,
        security_quality_of_service: 0,
    }
}

// --- Files that are in the cloud ---

const RECALL_ON_OPEN: u32 = 0x4_0000;
const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

/// `IO_REPARSE_TAG_CLOUD` and its variants, which change four bits.
#[unsafe(no_mangle)]
pub extern "system" fn RtlIsCloudFilesPlaceholder(attributes: u32, tag: u32) -> u8 {
    const CLOUD: u32 = 0x9000_001A;
    const VARIANT: u32 = 0xF000;
    let is_point = attributes & file::ATTRIBUTE_REPARSE_POINT != 0;
    (is_point && tag & !VARIANT == CLOUD) as u8
}

/// Whether part of it still has to be brought.
#[unsafe(no_mangle)]
pub extern "system" fn RtlIsPartialPlaceholder(attributes: u32, tag: u32) -> u8 {
    let is_missing = attributes & (RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0;
    is_missing as u8 & RtlIsCloudFilesPlaceholder(attributes, tag)
}

/// Those that `NtQueryDirectoryFile` and `NtQueryInformationFile` give with the type of link.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsPartialPlaceholderFileInfo(
    information: *const u8,
    class: u32,
    result: *mut u8,
) -> Status {
    // Where the attributes and the type of link are.
    let (attributes, tag) = match class {
        2 | 3 | 37 | 38 => (56, 64),
        60 | 63 => (56, 68),
        35 => (0, 4),
        STAT => (56, 60),
        _ => return Status::INVALID_PARAMETER,
    };
    unsafe {
        let number = |at| information.add(at).cast::<u32>().read_unaligned();
        *result = RtlIsPartialPlaceholder(number(attributes), number(tag));
    }
    Status::SUCCESS
}

/// The disks of windrost only have links to other places.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsPartialPlaceholderFileHandle(
    handle: u64,
    result: *mut u8,
) -> Status {
    let (mut basic, mut io) = (FileBasicInformation::default(), IoStatus::default());
    let (size, class) = (size_of_val(&basic) as u32, file::BASIC_INFORMATION);
    unsafe {
        let target = (&raw mut basic).cast();
        let status = NtQueryInformationFile(handle, &mut io, target, size, class);
        if status.is_success() {
            *result = RtlIsPartialPlaceholder(basic.attributes, link::TAG);
        }
        status
    }
}

/// If a folder with that type of link can have something inside: a bit of the type says so.
#[unsafe(no_mangle)]
pub extern "system" fn RtlIsNonEmptyDirectoryReparsePointAllowed(tag: u32) -> u8 {
    const IS_DIRECTORY: u32 = 0x1000_0000;
    (tag & IS_DIRECTORY != 0) as u8
}

// Whether the program wants to see those files as they are. It is remembered, but there are none.
const HIGHEST_MODE: i8 = 2;
const INVALID_MODE: i8 = -1;
static MODE: AtomicI8 = AtomicI8::new(0);

fn thread_mode() -> &'static AtomicI8 {
    /// The place that Windows uses in the thread block.
    const PLACE: usize = 0x280;
    // SAFETY: the block lasts as long as the thread, which is the only one to use it.
    unsafe { &*crate::teb().byte_add(PLACE).cast::<AtomicI8>() }
}

fn set_mode(place: &AtomicI8, mode: i8) -> i8 {
    match mode {
        0..=HIGHEST_MODE => place.swap(mode, Ordering::Relaxed),
        _ => INVALID_MODE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlQueryProcessPlaceholderCompatibilityMode() -> i8 {
    MODE.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetProcessPlaceholderCompatibilityMode(mode: i8) -> i8 {
    set_mode(&MODE, mode)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlQueryThreadPlaceholderCompatibilityMode() -> i8 {
    thread_mode().load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetThreadPlaceholderCompatibilityMode(mode: i8) -> i8 {
    set_mode(thread_mode(), mode)
}

// --- Short names ---

/// `GENERATE_NAME_CONTEXT`.
#[repr(C)]
pub struct ShortName {
    checksum: u16,
    has_checksum: u8,
    length: u8,
    name: [u16; 8],
    extension_length: u32,
    extension: [u16; 4],
    last: u32,
}

/// `LONGNA~1.TXT`, with the next number on each call with the same name. From the fifth on, part of
/// the name changes for a summary of the whole.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGenerate8dot3Name(
    name: *const UnicodeString,
    extended: u8,
    state: *mut ShortName,
    target: *mut UnicodeString,
) -> Status {
    const LIMITATION: Status = Status(0xC000_0427);
    const DOT: u16 = b'.' as u16;
    const HIGHEST: u32 = 1_000_000;
    let valid = |&unit: &u16| match u8::try_from(unit) {
        Ok(b':' | b';' | b',' | b'+' | b'=' | b'[' | b']') => Some(b'_' as u16),
        Ok(b' ' | b'.' | b'"' | b'*' | b'/' | b'<' | b'>' | b'?' | b'\\' | b'|') => None,
        Ok(0..0x20 | 0x7F) => None,
        Ok(0x20..0x7F) => Some(crate::strings::upper(unit)),
        _ => (extended != 0).then(|| crate::strings::upper(unit)),
    };
    unsafe {
        let whole = crate::path::units(&*name);
        let state = &mut *state;
        if state.last == 0 {
            let start = whole.iter().take_while(|&&unit| unit == DOT).count();
            let visible = &whole[start..];
            let dot = visible.iter().rposition(|&unit| unit == DOT);
            let (base, extension) = visible.split_at(dot.unwrap_or(visible.len()));
            (state.length, state.extension_length) = (0, 0);
            for (at, unit) in base.iter().filter_map(valid).take(6).enumerate() {
                state.name[at] = unit;
                state.length += 1;
            }
            for (at, unit) in extension.iter().filter_map(valid).take(3).enumerate() {
                state.extension[at] = unit;
                state.extension_length += 1;
            }
            state.has_checksum = 0;
            state.checksum = whole
                .iter()
                .fold(0, |sum: u16, &unit| sum.rotate_right(1).wrapping_add(unit));
        }
        if state.last >= HIGHEST {
            return LIMITATION;
        }
        state.last += 1;
        // With hardly any letters of its own, or with many alike, the summary goes in.
        if state.has_checksum == 0 && (state.last > 4 || state.length <= 2) {
            let start = state.length.min(2) as usize;
            for (at, digit) in format!("{:04X}", state.checksum).bytes().enumerate() {
                state.name[start + at] = digit.into();
            }
            state.length = start as u8 + 4;
            state.has_checksum = 1;
            state.last = 1;
        }
        let number = format!("~{}", state.last);
        let room = (state.length as usize).min(8 - number.len());
        let extension = &state.extension[..state.extension_length as usize];
        let dot = (!extension.is_empty()).then_some(DOT);
        let short = state.name[..room].iter().copied();
        let short = short.chain(number.encode_utf16()).chain(dot);
        let target = &mut *target;
        let mut length = 0;
        for unit in short.chain(extension.iter().copied()) {
            target.buffer.add(length).write(unit);
            length += 1;
        }
        target.length = length as u16 * 2;
    }
    Status::SUCCESS
}

/// Nothing about objects is reported yet.
#[unsafe(no_mangle)]
pub extern "system" fn NtQueryObject(_: u64, _: u32, _: u64, _: u32, _: u64) -> Status {
    Status::INVALID_INFO_CLASS
}
