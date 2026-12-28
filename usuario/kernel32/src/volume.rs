//! Copying, moving and describing files, and disk data.

use crate::file::{CloseHandle, CreateFileW, Request, open, open_existing, query, set};
use crate::native::*;
use crate::overlapped::{Overlapped, ReadFile};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, error, fail, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    FileBasicInformation, FileRenameInformation, FileStandardInformation, IoStatus, Status,
    UnicodeString, VOLUME_DEVICE, VolumeSizeInformation, file,
};
use core::ptr;

/// Serial numbers given to the only volume.
const SERIAL: u32 = 0x4D49_4F53;
const MAX_NAME: usize = 1024;

/// Path of an open file, without the drive.
fn name(handle: u64) -> Result<Vec<u16>, Status> {
    #[repr(C)]
    struct Name {
        length: u32,
        text: [u16; MAX_NAME],
    }
    let mut answer = Name {
        length: 0,
        text: [0; MAX_NAME],
    };
    let mut io = IoStatus::default();
    let (buffer, size) = ((&raw mut answer).cast(), size_of::<Name>() as u32);
    // SAFETY: the pointers are valid during the call.
    unsafe { NtQueryInformationFile(handle, &mut io, buffer, size, file::NAME_INFORMATION) }
        .ok()?;
    Ok(answer.text[..answer.length as usize / 2].to_vec())
}

fn halves(value: i64) -> [u32; 2] {
    [value as u32, (value >> 32) as u32]
}

/// `BY_HANDLE_FILE_INFORMATION`.
#[repr(C)]
pub struct HandleInformation {
    attributes: u32,
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    volume: u32,
    size_high: u32,
    size_low: u32,
    links: u32,
    index_high: u32,
    index_low: u32,
}

fn describe(handle: u64) -> Result<HandleInformation, Status> {
    let basic: FileBasicInformation = query(handle, file::BASIC_INFORMATION)?;
    let standard: FileStandardInformation = query(handle, file::STANDARD_INFORMATION)?;
    let identity: u64 = query(handle, file::IDENTITY_INFORMATION)?;
    Ok(HandleInformation {
        attributes: basic.attributes,
        created: halves(basic.creation_time),
        accessed: halves(basic.last_access_time),
        written: halves(basic.last_write_time),
        volume: SERIAL,
        size_high: (standard.end_of_file >> 32) as u32,
        size_low: standard.end_of_file as u32,
        links: 1,
        index_high: (identity >> 32) as u32,
        index_low: identity as u32,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileInformationByHandle(
    handle: u64,
    target: *mut HandleInformation,
) -> Bool {
    finish(describe(handle).map(|information| unsafe { *target = information }))
}

/// Space is handed out in chunks of this size.
const CLUSTER: i64 = 4096;

// Classes of the next two functions, different from those of the kernel.
const BASIC: u32 = 0;
const STANDARD: u32 = 1;
const NAME: u32 = 2;
const RENAME: u32 = 3;
const DISPOSITION: u32 = 4;
const ALLOCATION: u32 = 5;
const END_OF_FILE: u32 = 6;
const ATTRIBUTE_TAG: u32 = 9;
const BOTH_DIRECTORY: u32 = 10;
const BOTH_DIRECTORY_RESTART: u32 = 11;
const FULL_DIRECTORY: u32 = 14;
const FULL_DIRECTORY_RESTART: u32 = 15;
const IDENTITY: u32 = 18;
const DISPOSITION_EXTENDED: u32 = 21;
const RENAME_EXTENDED: u32 = 22;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileInformationByHandleEx(
    handle: u64,
    class: u32,
    buffer: *mut u8,
    size: u32,
) -> Bool {
    /// Writes the result if it fits.
    unsafe fn put<T>(value: Result<T, Status>, buffer: *mut u8, size: u32) -> Bool {
        if (size as usize) < size_of::<T>() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        finish(value.map(|value| unsafe { buffer.cast::<T>().write_unaligned(value) }))
    }
    unsafe {
        match class {
            BASIC => put(
                query::<FileBasicInformation>(handle, file::BASIC_INFORMATION),
                buffer,
                size,
            ),
            STANDARD => {
                let class = file::STANDARD_INFORMATION;
                put(
                    query::<FileStandardInformation>(handle, class),
                    buffer,
                    size,
                )
            }
            ATTRIBUTE_TAG => put(
                describe(handle).map(|i| [i.attributes, crate::link::tag(i.attributes)]),
                buffer,
                size,
            ),
            IDENTITY => put(
                describe(handle).map(|i| [SERIAL, 0, i.index_low, i.index_high, 0, 0]),
                buffer,
                size,
            ),
            NAME => match name(handle) {
                Ok(text) if size as usize >= 4 + 2 * text.len() => {
                    buffer.cast::<u32>().write(text.len() as u32 * 2);
                    let target = buffer.add(4).cast::<u16>();
                    target.copy_from_nonoverlapping(text.as_ptr(), text.len());
                    TRUE
                }
                Ok(_) => fail(234), // ERROR_MORE_DATA
                Err(status) => finish(Err(status)),
            },
            BOTH_DIRECTORY | BOTH_DIRECTORY_RESTART | FULL_DIRECTORY | FULL_DIRECTORY_RESTART => {
                // One at a time, which is valid even if more fit.
                let gap = if class <= BOTH_DIRECTORY_RESTART {
                    40
                } else {
                    4
                };
                match crate::search::next(handle, None, class & 1 != 0) {
                    Ok(found) => {
                        let entry = found.to_entry(gap);
                        if entry.len() > size as usize {
                            return fail(error::INSUFFICIENT_BUFFER);
                        }
                        buffer.copy_from_nonoverlapping(entry.as_ptr(), entry.len());
                        TRUE
                    }
                    Err(status) => finish(Err(status)),
                }
            }
            _ => fail(error::INVALID_PARAMETER),
        }
    }
}

/// Changes the path of an open file.
fn rename(handle: u64, path: &[u16], replace: bool) -> Result<(), Status> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut target = UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: ptr::null_mut(),
    };
    // SAFETY: the path ends in a null, and the resulting string is freed here.
    unsafe {
        if RtlDosPathNameToNtPathName_U(path.as_ptr(), &mut target, ptr::null_mut(), 0) == 0 {
            return Err(Status::OBJECT_PATH_NOT_FOUND);
        }
        let size = FileRenameInformation::NAME + target.length as usize;
        let mut request = alloc::vec![0_u64; size.div_ceil(8) + 1];
        request
            .as_mut_ptr()
            .cast::<FileRenameInformation>()
            .write(FileRenameInformation {
                replace: replace as u32,
                reserved: 0,
                root: 0,
                name_length: target.length as u32,
            });
        let text = request
            .as_mut_ptr()
            .cast::<u8>()
            .add(FileRenameInformation::NAME);
        text.copy_from_nonoverlapping(target.buffer.cast(), target.length as usize);
        RtlFreeUnicodeString(&mut target);
        let mut io = IoStatus::default();
        let (data, class) = (request.as_ptr().cast(), file::RENAME_INFORMATION);
        NtSetInformationFile(handle, &mut io, data, size as u32, class).ok()?;
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileInformationByHandle(
    handle: u64,
    class: u32,
    buffer: *const u8,
    _size: u32,
) -> Bool {
    finish(unsafe {
        match class {
            BASIC => {
                let information: FileBasicInformation =
                    buffer.cast::<FileBasicInformation>().read();
                set(handle, file::BASIC_INFORMATION, information)
            }
            DISPOSITION => set(handle, file::DISPOSITION_INFORMATION, *buffer),
            DISPOSITION_EXTENDED => set(handle, file::DISPOSITION_INFORMATION, *buffer & 1),
            // Reserving too much goes unnoticed, but too little truncates the file. Rust programs
            // empty it this way when overwriting it.
            ALLOCATION => {
                let size = buffer.cast::<i64>().read_unaligned();
                let size = size.saturating_add(CLUSTER - 1) / CLUSTER * CLUSTER;
                // `nul` and the other devices have no size.
                match query::<FileStandardInformation>(handle, file::STANDARD_INFORMATION) {
                    Ok(now) if size < now.end_of_file => {
                        set(handle, file::END_OF_FILE_INFORMATION, size)
                    }
                    _ => Ok(()),
                }
            }
            END_OF_FILE => {
                let size = buffer.cast::<i64>().read_unaligned();
                set(handle, file::END_OF_FILE_INFORMATION, size)
            }
            RENAME | RENAME_EXTENDED => {
                let header = buffer.cast::<FileRenameInformation>().read_unaligned();
                let text = buffer.add(FileRenameInformation::NAME).cast::<u16>();
                let length = header.name_length as usize / 2;
                let path = core::slice::from_raw_parts(text, length);
                rename(handle, path, header.replace & 1 != 0)
            }
            _ => Err(Status::INVALID_PARAMETER),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileTime(
    handle: u64,
    created: *const i64,
    accessed: *const i64,
    written: *const i64,
) -> Bool {
    let read = |time: *const i64| {
        if time.is_null() {
            0
        } else {
            unsafe { time.read_unaligned() }
        }
    };
    let information = FileBasicInformation {
        creation_time: read(created),
        last_access_time: read(accessed),
        last_write_time: read(written),
        ..Default::default()
    };
    finish(set(handle, file::BASIC_INFORMATION, information))
}

/// `WIN32_FILE_ATTRIBUTE_DATA`.
#[repr(C)]
pub struct AttributeData {
    attributes: u32,
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    size: [u32; 2],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileAttributesExW(
    path: *const u16,
    _level: u32,
    target: *mut AttributeData,
) -> Bool {
    let handle = unsafe { open_existing(path, file::READ_ATTRIBUTES, file::OPEN_REPARSE_POINT) };
    finish(
        handle
            .and_then(|handle| describe(handle.0))
            .map(|found| unsafe {
                *target = AttributeData {
                    attributes: found.attributes,
                    created: found.created,
                    accessed: found.accessed,
                    written: found.written,
                    size: [found.size_high, found.size_low],
                }
            }),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileAttributesExA(
    path: *const u8,
    level: u32,
    target: *mut AttributeData,
) -> Bool {
    unsafe { GetFileAttributesExW(pointer(&to_wide(path)), level, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFinalPathNameByHandleW(
    handle: u64,
    buffer: *mut u16,
    size: u32,
    flags: u32,
) -> u32 {
    const NO_VOLUME: u32 = 4;
    match name(handle) {
        Ok(path) => {
            let prefix = if flags & NO_VOLUME != 0 {
                ""
            } else {
                r"\\?\C:"
            };
            let text: Vec<u16> = prefix.encode_utf16().chain(path).collect();
            unsafe { copy_text(&text, buffer, size) }
        }
        Err(status) => finish(Err(status)) as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> Bool {
    const REPLACE: u32 = 1;
    if to.is_null() {
        return fail(error::NOT_SUPPORTED); // delete it on restart
    }
    let handle = unsafe { open_existing(from, file::DELETE, file::OPEN_REPARSE_POINT) };
    let to = unsafe { wide(to) };
    finish(handle.and_then(|handle| rename(handle.0, to, flags & REPLACE != 0)))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileW(from: *const u16, to: *const u16) -> Bool {
    unsafe { MoveFileExW(from, to, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileExA(from: *const u8, to: *const u8, flags: u32) -> Bool {
    unsafe { MoveFileExW(pointer(&to_wide(from)), pointer(&to_wide(to)), flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileA(from: *const u8, to: *const u8) -> Bool {
    unsafe { MoveFileExA(from, to, 0) }
}

/// Puts a file in the place of another, which becomes the backup if requested. The new one keeps
/// the creation date and the attributes of the old one.
unsafe fn replace(old: *const u16, new: *const u16, backup: *const u16) -> Result<(), u32> {
    const CANNOT_REMOVE: u32 = 1175; // ERROR_UNABLE_TO_REMOVE_REPLACED
    const CANNOT_MOVE: u32 = 1176; // ERROR_UNABLE_TO_MOVE_REPLACEMENT
    // SAFETY: it has no requirements.
    let code = |status| unsafe { RtlNtStatusToDosError(status) };
    let find = |path| {
        let access = file::DELETE | file::READ_ATTRIBUTES | file::WRITE_ATTRIBUTES;
        let options = file::NON_DIRECTORY_FILE | file::OPEN_REPARSE_POINT;
        // SAFETY: the path is valid; the caller guarantees it.
        let handle = unsafe { open_existing(path, access, options) }.map_err(code)?;
        let basic = query::<FileBasicInformation>(handle.0, file::BASIC_INFORMATION);
        let basic = basic.map_err(code)?;
        if basic.attributes & file::ATTRIBUTE_READ_ONLY != 0 {
            return Err(error::ACCESS_DENIED);
        }
        Ok((handle, basic))
    };
    let (replaced, basic) = find(old)?;
    let (replacement, _) = find(new)?;
    if name(replaced.0).map_err(code)? == name(replacement.0).map_err(code)? {
        return Err(code(Status::SHARING_VIOLATION));
    }
    let kept = FileBasicInformation {
        creation_time: basic.creation_time,
        attributes: match basic.attributes {
            0 => file::ATTRIBUTE_NORMAL,
            attributes => attributes,
        },
        ..Default::default()
    };
    set(replacement.0, file::BASIC_INFORMATION, kept).map_err(code)?;
    // SAFETY: they are texts ending in a null; the caller guarantees it.
    let (old, backup) = unsafe { (wide(old), (!backup.is_null()).then(|| wide(backup))) };
    let Some(backup) = backup else {
        drop(replaced);
        return rename(replacement.0, old, true).map_err(code);
    };
    rename(replaced.0, backup, true).map_err(|_| CANNOT_REMOVE)?;
    rename(replacement.0, old, false).map_err(|_| {
        // Neither of the two may be missing.
        let _ = rename(replaced.0, old, false);
        CANNOT_MOVE
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReplaceFileW(
    replaced: *const u16,
    replacement: *const u16,
    backup: *const u16,
    _flags: u32,
    _exclude: u64,
    _reserved: u64,
) -> Bool {
    if replaced.is_null() || replacement.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    match unsafe { replace(replaced, replacement, backup) } {
        Ok(()) => TRUE,
        Err(code) => fail(code),
    }
}

fn copy(from: *const u16, to: *const u16, keep_existing: bool) -> Result<(), Status> {
    const CHUNK: usize = 64 * 1024;
    // SAFETY: the paths are valid; the caller guarantees it.
    unsafe {
        let source = open_existing(from, file::GENERIC_READ, file::NON_DIRECTORY_FILE)?;
        let basic: FileBasicInformation = query(source.0, file::BASIC_INFORMATION)?;
        let request = Request {
            access: file::GENERIC_WRITE | file::DELETE,
            attributes: basic.attributes,
            share: 0,
            disposition: if keep_existing {
                file::CREATE
            } else {
                file::OVERWRITE_IF
            },
            options: file::NON_DIRECTORY_FILE,
        };
        let (target, _) = open(to, &request)?;
        let mut buffer = alloc::vec![0; CHUNK];
        let mut position = 0;
        loop {
            let mut count = 0;
            let mut at = Overlapped::at(position);
            ReadFile(
                source.0,
                buffer.as_mut_ptr(),
                CHUNK as u32,
                &mut count,
                &mut at,
            );
            if count == 0 {
                break;
            }
            let mut io = IoStatus::default();
            let written = NtWriteFile(
                target.0,
                0,
                0,
                0,
                &mut io,
                buffer.as_ptr(),
                count,
                &position,
                ptr::null(),
            );
            if !written.is_success() {
                set(target.0, file::DISPOSITION_INFORMATION, 1_u8)?;
                return Err(written);
            }
            position += count as i64;
        }
        // The copy keeps the modification date, but not the creation date.
        let times = FileBasicInformation {
            last_write_time: basic.last_write_time,
            ..Default::default()
        };
        set(target.0, file::BASIC_INFORMATION, times)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CopyFileW(from: *const u16, to: *const u16, keep_existing: Bool) -> Bool {
    let keep = keep_existing != FALSE;
    match copy(from, to, keep) {
        Err(Status::OBJECT_NAME_COLLISION) if keep => fail(error::FILE_EXISTS),
        result => finish(result),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyFileA(
    from: *const u8,
    to: *const u8,
    keep_existing: Bool,
) -> Bool {
    let (from, to) = unsafe { (to_wide(from), to_wide(to)) };
    CopyFileW(pointer(&from), pointer(&to), keep_existing)
}

#[unsafe(no_mangle)]
pub extern "system" fn CopyFileExW(
    from: *const u16,
    to: *const u16,
    progress: Option<Progress>,
    data: u64,
    _cancel: u64,
    flags: u32,
) -> Bool {
    let done = CopyFileW(from, to, (flags & 1) as Bool);
    if let (TRUE, Some(progress)) = (done, progress) {
        // It notifies only once, at the end.
        const CHUNK_FINISHED: u32 = 0;
        // SAFETY: the path is valid; the caller guarantees it.
        let size = unsafe { open_existing(to, file::READ_ATTRIBUTES, 0) }
            .and_then(|file| describe(file.0))
            .map_or(0, |i| (i.size_high as i64) << 32 | i.size_low as i64);
        progress(size, size, size, size, 1, CHUNK_FINISHED, 0, 0, data);
    }
    done
}

/// `COPYFILE2_EXTENDED_PARAMETERS`.
#[repr(C)]
pub struct CopyOptions {
    size: u32,
    flags: u32,
    /// If it points to something other than zero, it is not copied.
    cancel: *const Bool,
    progress: u64,
    context: u64,
}

/// Copies in one go and returns an `HRESULT`. It does not call the notification function.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyFile2(
    from: *const u16,
    to: *const u16,
    options: *const CopyOptions,
) -> i32 {
    const CANCELLED: u32 = 1223;
    let (mut flags, mut is_cancelled) = (0, false);
    // SAFETY: the caller guarantees it.
    unsafe {
        if let Some(options) = options.as_ref() {
            flags = options.flags;
            is_cancelled = options.cancel.as_ref().is_some_and(|&cancel| cancel != 0);
        }
    }
    let error = if is_cancelled {
        CANCELLED
    } else if CopyFileW(from, to, (flags & 1) as Bool) == 0 {
        crate::GetLastError()
    } else {
        return 0;
    };
    (0x8007_0000 | error) as i32
}

/// `LPPROGRESS_ROUTINE`.
pub type Progress = extern "system" fn(i64, i64, i64, i64, u32, u32, u64, u64, u64) -> u32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTempPathW(size: u32, buffer: *mut u16) -> u32 {
    let mut path = ["TMP", "TEMP"]
        .into_iter()
        .find_map(|name| crate::environment::find(&name.encode_utf16().collect::<Vec<_>>()))
        .unwrap_or_else(|| "C:\\Windows".encode_utf16().collect());
    if path.last() != Some(&(b'\\' as u16)) {
        path.push(b'\\' as u16);
    }
    unsafe { copy_text(&path, buffer, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTempPathA(size: u32, buffer: *mut u8) -> u32 {
    match crate::text::collect(|size, buffer| unsafe { GetTempPathW(size, buffer) }) {
        Some(path) => unsafe { copy_text(path.as_bytes(), buffer, size) },
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTempFileNameW(
    folder: *const u16,
    prefix: *const u16,
    unique: u32,
    buffer: *mut u16,
) -> u32 {
    let folder = String::from_utf16_lossy(unsafe { wide(folder) });
    let prefix: String = String::from_utf16_lossy(unsafe { wide(prefix) })
        .chars()
        .take(3)
        .collect();
    let first = if unique & 0xFFFF != 0 {
        unique
    } else {
        crate::time::uptime() as u32
    };
    for number in (first & 0xFFFF).max(1)..=0xFFFF {
        let path = alloc::format!("{}\\{prefix}{number:X}.tmp", folder.trim_end_matches('\\'));
        let mut path: Vec<u16> = path.encode_utf16().collect();
        path.push(0);
        if unique & 0xFFFF == 0 {
            const CREATE_NEW: u32 = 1;
            let access = file::GENERIC_WRITE;
            let handle =
                unsafe { CreateFileW(path.as_ptr(), access, 0, ptr::null(), CREATE_NEW, 0, 0) };
            if handle == INVALID_HANDLE {
                if crate::GetLastError() == error::FILE_EXISTS {
                    continue;
                }
                return 0;
            }
            CloseHandle(handle);
        }
        unsafe { buffer.copy_from_nonoverlapping(path.as_ptr(), path.len()) };
        return number;
    }
    fail(error::FILE_EXISTS) as u32
}

/// What the device of a drive is called or, without a name, which drives there are. They are lists
/// of texts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryDosDeviceW(
    name: *const u16,
    target: *mut u16,
    size: u32,
) -> u32 {
    let text = match unsafe { wide(name) } {
        [] => "C:",
        [0x43 | 0x63, 0x3A] => VOLUME_DEVICE,
        _ => return fail(error::FILE_NOT_FOUND) as u32,
    };
    let list: Vec<u16> = text.encode_utf16().chain([0, 0]).collect();
    if target.is_null() || (size as usize) < list.len() {
        return fail(error::INSUFFICIENT_BUFFER) as u32;
    }
    unsafe { target.copy_from(list.as_ptr(), list.len()) };
    list.len() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTempFileNameA(
    folder: *const u8,
    prefix: *const u8,
    unique: u32,
    buffer: *mut u8,
) -> u32 {
    /// The size `buffer` must have.
    const MAX_PATH: usize = 260;
    let (folder, prefix) = unsafe { (to_wide(folder), to_wide(prefix)) };
    let mut path = [0; MAX_NAME];
    let number =
        unsafe { GetTempFileNameW(folder.as_ptr(), prefix.as_ptr(), unique, path.as_mut_ptr()) };
    if number != 0 {
        let path = String::from_utf16_lossy(unsafe { wide(path.as_ptr()) });
        unsafe { copy_text(path.as_bytes(), buffer, MAX_PATH as u32) };
    }
    number
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLogicalDrives() -> u32 {
    1 << 2 // only C:
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDriveTypeW(root: *const u16) -> u32 {
    const NO_ROOT: u32 = 1;
    const FIXED: u32 = 3;
    match unsafe { wide(root) } {
        [] | [0x43 | 0x63, 0x3A, ..] => FIXED,
        volume if VOLUME.encode_utf16().eq(volume.iter().copied()) => FIXED,
        _ => NO_ROOT,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDriveTypeA(root: *const u8) -> u32 {
    unsafe { GetDriveTypeW(pointer(&to_wide(root))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceExW(
    _folder: *const u16,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> Bool {
    let root = [0x43, 0x3A, 0x5C, 0];
    let handle = unsafe { open_existing(root.as_ptr(), file::READ_ATTRIBUTES, 0) };
    finish(handle.and_then(|handle| {
        let mut io = IoStatus::default();
        let mut size = VolumeSizeInformation::default();
        let buffer = (&raw mut size).cast();
        let length = size_of::<VolumeSizeInformation>() as u32;
        let class = file::SIZE_INFORMATION;
        unsafe { NtQueryVolumeInformationFile(handle.0, &mut io, buffer, length, class) }.ok()?;
        let unit = size.sectors_per_unit as u64 * size.sector_size as u64;
        for (target, units) in [
            (available, size.free),
            (total, size.total),
            (free, size.free),
        ] {
            if !target.is_null() {
                unsafe { *target = units as u64 * unit };
            }
        }
        Ok(())
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeInformationW(
    _root: *const u16,
    label: *mut u16,
    label_size: u32,
    serial: *mut u32,
    maximum_name: *mut u32,
    flags: *mut u32,
    system: *mut u16,
    system_size: u32,
) -> Bool {
    unsafe {
        if !label.is_null() {
            copy_text(
                &"MI-OS".encode_utf16().collect::<Vec<_>>(),
                label,
                label_size,
            );
        }
        if !system.is_null() {
            copy_text(
                &"FAT32".encode_utf16().collect::<Vec<_>>(),
                system,
                system_size,
            );
        }
        for (target, value) in [(serial, SERIAL), (maximum_name, 255), (flags, 6)] {
            if !target.is_null() {
                *target = value;
            }
        }
    }
    TRUE
}

/// Partial locks would only matter to other processes: they are simply accepted.
#[unsafe(no_mangle)]
pub extern "system" fn LockFile(_: u64, _: u32, _: u32, _: u32, _: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn LockFileEx(_: u64, _: u32, _: u32, _: u32, _: u32, _: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn UnlockFile(_: u64, _: u32, _: u32, _: u32, _: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn UnlockFileEx(_: u64, _: u32, _: u32, _: u32, _: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn AreFileApisANSI() -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceW(
    root: *const u16,
    sectors_per_unit: *mut u32,
    sector: *mut u32,
    free: *mut u32,
    total: *mut u32,
) -> Bool {
    const SECTOR: u64 = 512;
    const SECTORS: u64 = 8;
    let (mut all, mut left) = (0, 0);
    if unsafe { GetDiskFreeSpaceExW(root, ptr::null_mut(), &mut all, &mut left) } == FALSE {
        return FALSE;
    }
    let units = |bytes: u64| (bytes / (SECTORS * SECTOR)).min(u32::MAX as u64);
    for (target, value) in [
        (sectors_per_unit, SECTORS),
        (sector, SECTOR),
        (free, units(left)),
        (total, units(all)),
    ] {
        if !target.is_null() {
            unsafe { *target = value as u32 };
        }
    }
    TRUE
}

/// Nothing is stored compressed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCompressedFileSizeW(path: *const u16, high: *mut u32) -> u32 {
    const INVALID_SIZE: u32 = u32::MAX;
    let mut data = core::mem::MaybeUninit::uninit();
    if unsafe { GetFileAttributesExW(path, 0, data.as_mut_ptr()) } == FALSE {
        return INVALID_SIZE;
    }
    // SAFETY: the previous call has filled it in.
    let size = unsafe { data.assume_init() }.size;
    if !high.is_null() {
        unsafe { *high = size[0] };
    }
    crate::SetLastError(0);
    size[1]
}

/// Says whether a program is 32-bit or 64-bit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBinaryTypeW(path: *const u16, kind: *mut u32) -> Bool {
    const FOR_32: u32 = 0;
    const FOR_64: u32 = 6;
    let handle = match unsafe { open_existing(path, file::READ_DATA, 0) } {
        Ok(handle) => handle,
        Err(status) => return finish(Err(status)),
    };
    let mut data = [0u8; 4096];
    let mut read = 0;
    // SAFETY: the pointers are valid during the call.
    unsafe {
        ReadFile(
            handle.0,
            data.as_mut_ptr(),
            data.len() as u32,
            &mut read,
            ptr::null_mut(),
        )
    };
    let bytes = |at: usize, count: usize| data.get(at..at.checked_add(count)?);
    let header = bytes(0x3C, 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let found = match (bytes(0, 2), bytes(header as usize, 6)) {
        (Some(b"MZ"), Some(b"PE\0\0\x64\x86")) => FOR_64,
        (Some(b"MZ"), Some(b"PE\0\0\x4C\x01")) => FOR_32,
        _ => return fail(error::BAD_EXE_FORMAT),
    };
    unsafe { *kind = found };
    TRUE
}

// --- The only volume ---

const ROOT: &str = "C:\\";
const VOLUME: &str = r"\\?\Volume{4d494f53-0000-0000-0000-000000000000}\";

/// Copies a whole text or reports that it does not fit.
unsafe fn give(text: &str, target: *mut u16, size: u32) -> Bool {
    let text: Vec<u16> = text.encode_utf16().collect();
    if unsafe { copy_text(&text, target, size) } > text.len() as u32 {
        return fail(error::MORE_DATA);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumePathNameW(
    _path: *const u16,
    target: *mut u16,
    size: u32,
) -> Bool {
    unsafe { give(ROOT, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeNameForVolumeMountPointW(
    _path: *const u16,
    target: *mut u16,
    size: u32,
) -> Bool {
    unsafe { give(VOLUME, target, size) }
}

/// List of paths ending in an empty text.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumePathNamesForVolumeNameW(
    _volume: *const u16,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe {
        if !needed.is_null() {
            *needed = ROOT.len() as u32 + 2;
        }
        give(&alloc::format!("{ROOT}\0"), target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstVolumeW(target: *mut u16, size: u32) -> u64 {
    unsafe {
        if give(VOLUME, target, size) == FALSE {
            return INVALID_HANDLE;
        }
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn FindNextVolumeW(_search: u64, _target: *mut u16, _size: u32) -> Bool {
    fail(error::NO_MORE_FILES)
}

#[unsafe(no_mangle)]
pub extern "system" fn FindVolumeClose(_search: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeInformationByHandleW(
    _file: u64,
    label: *mut u16,
    label_size: u32,
    serial: *mut u32,
    maximum_name: *mut u32,
    flags: *mut u32,
    system: *mut u16,
    system_size: u32,
) -> Bool {
    unsafe {
        GetVolumeInformationW(
            ptr::null(),
            label,
            label_size,
            serial,
            maximum_name,
            flags,
            system,
            system_size,
        )
    }
}

/// List of the drives, ending in an empty text.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLogicalDriveStringsW(size: u32, target: *mut u16) -> u32 {
    let list: Vec<u16> = ROOT.encode_utf16().chain([0]).collect();
    unsafe { copy_text(&list, target, size) }
}
