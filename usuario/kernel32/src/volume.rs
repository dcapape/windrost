//! Copying, moving and describing files, and disk data.

use crate::file::{
    CloseHandle, CreateFileW, DeleteFileW, GetCurrentDirectoryW, GetFileAttributesW, Request, open,
    open_existing, query, reach, set,
};
use crate::native::*;
use crate::overlapped::{Overlapped, ReadFile};
use crate::permissions;
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, error, fail, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::access;
use comun::nt::{
    CURRENT_PROCESS, DriveMap, FileBasicInformation, FileRenameInformation,
    FileStandardInformation, IoStatus, Status, UnicodeString, VOLUME_DEVICE, VolumeAttributes,
    VolumeInformation, VolumeSizeInformation, file, process,
};
use core::mem::offset_of;
use core::ptr;

const MAX_NAME: usize = 1024;

/// Path of an open file, without the drive.
fn name(handle: u64) -> Result<Vec<u16>, Status> {
    text_of(handle, file::NAME_INFORMATION)
}

/// The device of the drive of an open file.
fn device_of(handle: u64) -> Result<Vec<u16>, Status> {
    text_of(handle, file::VOLUME_NAME_INFORMATION)
}

fn text_of(handle: u64, class: u32) -> Result<Vec<u16>, Status> {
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
    unsafe { NtQueryInformationFile(handle, &mut io, buffer, size, class) }.ok()?;
    Ok(answer.text[..answer.length as usize / 2].to_vec())
}

/// The letter of a drive, from its device. That of a shared folder has it inside.
fn letter_of(device: &[u16]) -> u16 {
    let mut pairs = device.windows(3);
    match pairs.find(|part| part[0] == b';' as u16 && part[2] == COLON) {
        Some(part) => part[1],
        None if VOLUME_DEVICE.encode_utf16().eq(device.iter().copied()) => b'C' as u16,
        // One that has been plugged in.
        None => {
            let is_it = |&letter: &u16| drive_device(letter).is_ok_and(|other| other == device);
            // Asking those of the network could take long, and they have already been ruled out.
            let is_near = |&letter: &u16| kind_of(letter) != Some(DriveMap::REMOTE as u32);
            letters().filter(is_near).find(is_it).unwrap_or(b'C' as u16)
        }
    }
}

const COLON: u16 = b':' as u16;
const BACKSLASH: u16 = b'\\' as u16;

/// How paths start: with the letter of the drive, or with the folder of another computer, without
/// a letter. They have no backslash at the end.
fn prefix_of(device: &[u16]) -> Vec<u16> {
    const NETWORK: &str = r"\Device\Mup\";
    let start: Vec<u16> = NETWORK.encode_utf16().collect();
    match device.strip_prefix(&start[..]) {
        Some(folder) => r"\\?\UNC\"
            .encode_utf16()
            .chain(folder.iter().copied())
            .collect(),
        None => {
            let prefix = r"\\?\".encode_utf16();
            prefix.chain([letter_of(device), COLON]).collect()
        }
    }
}

/// `\\server\share` and `\\?\UNC\server\share`, up to there, with a backslash.
fn network_root(path: &[u16]) -> Option<Vec<u16>> {
    let long: Vec<u16> = r"\\?\UNC\".encode_utf16().collect();
    let is_long = path.len() >= long.len()
        && path.iter().zip(&long).all(|(&a, &b)| {
            let upper = |unit: u16| char::from_u32(unit.into()).map(|c| c.to_ascii_uppercase());
            upper(a) == upper(b)
        });
    let start = match path {
        _ if is_long => long.len(),
        [BACKSLASH, BACKSLASH, 0x3F | 0x2E, BACKSLASH, ..] => return None,
        [BACKSLASH, BACKSLASH, ..] => 2,
        _ => return None,
    };
    let mut parts = path[start..].split(|&unit| unit == BACKSLASH);
    let (server, share) = (parts.next()?, parts.next()?);
    if server.is_empty() || share.is_empty() {
        return None;
    }
    let size = start + server.len() + 1 + share.len();
    Some([&path[..size], &[BACKSLASH]].concat())
}

/// The root of the drive of a path (that of the current folder if there is none), with its null.
fn root_of(path: *const u16) -> Vec<u16> {
    let path = match path.is_null() {
        true => &[][..],
        // SAFETY: whoever calls has been given a text by the program.
        false => unsafe { wide(path) },
    };
    if let Some(mut root) = network_root(path) {
        root.push(0);
        return root;
    }
    let path = match path {
        [BACKSLASH, BACKSLASH, 0x3F | 0x2E, BACKSLASH, rest @ ..] => rest,
        path => path,
    };
    let letter = match path {
        &[letter, COLON, ..] => letter,
        _ => {
            let mut current = alloc::vec![0; MAX_NAME];
            // SAFETY: it says how much fits.
            let size = unsafe { GetCurrentDirectoryW(MAX_NAME as u32, current.as_mut_ptr()) };
            if let Some(mut root) = network_root(&current[..size as usize]) {
                root.push(0);
                return root;
            }
            match current[1] {
                COLON => current[0],
                _ => b'C' as u16,
            }
        }
    };
    [letter, COLON, BACKSLASH, 0].into()
}

/// The drives there are.
pub fn drives() -> DriveMap {
    let mut map = DriveMap::default();
    // SAFETY: it says how much fits.
    unsafe {
        let size = size_of::<DriveMap>() as u32;
        let target = (&raw mut map).cast();
        NtQueryInformationProcess(
            CURRENT_PROCESS,
            process::DRIVES,
            target,
            size,
            ptr::null_mut(),
        );
    }
    map
}

/// The kind of the drive with that letter, if there is one.
fn kind_of(letter: u16) -> Option<u32> {
    let letter = u8::try_from(letter).ok()?.to_ascii_uppercase();
    let at = letter.checked_sub(b'A').filter(|&at| at < 26)?;
    let map = drives();
    (map.present >> at & 1 != 0).then(|| map.kinds[at as usize] as u32)
}

/// Something about the volume of an open file.
fn query_volume<T: Default + Copy>(handle: u64, class: u32) -> Result<T, Status> {
    let mut io = IoStatus::default();
    let mut value = T::default();
    let (buffer, size) = ((&raw mut value).cast(), size_of::<T>() as u32);
    // SAFETY: it says how much fits. It is only used with structures of integers.
    unsafe { NtQueryVolumeInformationFile(handle, &mut io, buffer, size, class) }.ok()?;
    Ok(value)
}

/// What there is before a text, and the text.
#[repr(C)]
#[derive(Clone, Copy)]
struct Labelled([u16; 300]);

impl Default for Labelled {
    fn default() -> Self {
        Self([0; 300])
    }
}

impl Labelled {
    fn number(&self, at: usize) -> u32 {
        self.0[at / 2] as u32 | (self.0[at / 2 + 1] as u32) << 16
    }

    /// The text at some byte, whose length in bytes is at another.
    fn text(&self, at: usize, length_at: usize) -> &[u16] {
        let text = &self.0[at / 2..];
        &text[..(self.number(length_at) as usize / 2).min(text.len())]
    }
}

/// The serial number and the label of the volume of an open file.
fn label_of(handle: u64) -> Result<(u32, Vec<u16>), Status> {
    let found: Labelled = query_volume(handle, file::VOLUME_INFORMATION)?;
    let label = found.text(
        VolumeInformation::LABEL,
        offset_of!(VolumeInformation, label_length),
    );
    let serial = found.number(offset_of!(VolumeInformation, serial));
    Ok((serial, label.to_vec()))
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
        volume: 0,
        size_high: (standard.end_of_file >> 32) as u32,
        size_low: standard.end_of_file as u32,
        links: standard.links,
        index_high: (identity >> 32) as u32,
        index_low: identity as u32,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileInformationByHandle(
    handle: u64,
    target: *mut HandleInformation,
) -> Bool {
    finish(describe(handle).and_then(|mut information| {
        information.volume = label_of(handle)?.0;
        // SAFETY: the caller guarantees it.
        unsafe { *target = information };
        Ok(())
    }))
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
                describe(handle)
                    .and_then(|i| Ok([label_of(handle)?.0, 0, i.index_low, i.index_high, 0, 0])),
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
    set_path(handle, path, replace, file::RENAME_INFORMATION)
}

/// Gives a path to an open file: a new one, or one more.
fn set_path(handle: u64, path: &[u16], replace: bool, class: u32) -> Result<(), Status> {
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
        NtSetInformationFile(handle, &mut io, request.as_ptr().cast(), size as u32, class).ok()?;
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
    let handle = unsafe { reach(path, file::READ_ATTRIBUTES, file::OPEN_REPARSE_POINT) };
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
    let both = name(handle).and_then(|name| Ok((name, device_of(handle)?)));
    match both {
        Ok((path, device)) => {
            let prefix = if flags & NO_VOLUME != 0 {
                Vec::new()
            } else {
                prefix_of(&device)
            };
            let text = [prefix, path].concat();
            unsafe { copy_text(&text, buffer, size) }
        }
        Err(status) => finish(Err(status)) as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> Bool {
    const REPLACE: u32 = 1;
    const COPY_ALLOWED: u32 = 2;
    const DELAY_UNTIL_REBOOT: u32 = 4;
    let replaces = flags & REPLACE != 0;
    if flags & DELAY_UNTIL_REBOOT != 0 {
        // It cannot be copied then.
        if flags & COPY_ALLOWED != 0 || from.is_null() {
            return fail(error::INVALID_PARAMETER);
        }
        let (from, to) = unsafe { (wide(from), (!to.is_null()).then(|| wide(to))) };
        return match crate::csr::move_later(from, to, replaces) {
            Ok(()) => TRUE,
            Err(code) => fail(code),
        };
    }
    if to.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let handle = unsafe { open_existing(from, file::DELETE, file::OPEN_REPARSE_POINT) };
    let done = handle.and_then(|handle| rename(handle.0, unsafe { wide(to) }, replaces));
    if done == Err(Status::NOT_SAME_DEVICE) && flags & COPY_ALLOWED != 0 {
        let is_folder = unsafe { GetFileAttributesW(from) };
        let is_folder = is_folder & file::ATTRIBUTE_DIRECTORY != 0;
        // Not even Windows takes folders to another drive.
        if !is_folder {
            return unsafe {
                (CopyFileW(from, to, !replaces as Bool) != FALSE && DeleteFileW(from) != FALSE)
                    as Bool
            };
        }
    }
    finish(done)
}

/// Gives a file one more name, in the same drive.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateHardLinkW(
    link: *const u16,
    existing: *const u16,
    _security: u64,
) -> Bool {
    // The link itself, if it is one.
    let options = file::OPEN_REPARSE_POINT;
    finish(unsafe {
        open_existing(existing, file::WRITE_ATTRIBUTES, options)
            .and_then(|handle| set_path(handle.0, wide(link), false, file::LINK_INFORMATION))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateHardLinkA(
    link: *const u8,
    existing: *const u8,
    security: u64,
) -> Bool {
    unsafe {
        CreateHardLinkW(
            pointer(&to_wide(link)),
            pointer(&to_wide(existing)),
            security,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileW(from: *const u16, to: *const u16) -> Bool {
    const COPY_ALLOWED: u32 = 2;
    unsafe { MoveFileExW(from, to, COPY_ALLOWED) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileExA(from: *const u8, to: *const u8, flags: u32) -> Bool {
    unsafe { MoveFileExW(pointer(&to_wide(from)), pointer(&to_wide(to)), flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileA(from: *const u8, to: *const u8) -> Bool {
    unsafe { MoveFileW(pointer(&to_wide(from)), pointer(&to_wide(to))) }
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
    // It also keeps its permissions, and not those that the new one brings.
    let permissions = unsafe { reach(old, file::READ_CONTROL, 0) };
    let permissions = permissions.ok().and_then(|old| permissions::of(old.0));
    let place = old;
    // Whoever can replace it may not be able to change them: then it has those of its folder.
    let keep = || {
        if let Some(permissions) = permissions {
            let given = access::LIST_PART | access::AS_IT_IS;
            // SAFETY: the caller guarantees the path.
            let new = unsafe { reach(place, file::WRITE_DAC, 0) };
            let _ = new.and_then(|new| permissions::write(new.0, given, permissions.as_ptr()));
        }
    };
    // SAFETY: they are texts ending in a null; the caller guarantees it.
    let (old, backup) = unsafe { (wide(old), (!backup.is_null()).then(|| wide(backup))) };
    let Some(backup) = backup else {
        drop(replaced);
        rename(replacement.0, old, true).map_err(code)?;
        keep();
        return Ok(());
    };
    rename(replaced.0, backup, true).map_err(|_| CANNOT_REMOVE)?;
    rename(replacement.0, old, false).map_err(|_| {
        // Neither of the two may be missing.
        let _ = rename(replaced.0, old, false);
        CANNOT_MOVE
    })?;
    keep();
    Ok(())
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
        let request = |access| Request {
            access,
            attributes: basic.attributes,
            share: 0,
            disposition: if keep_existing {
                file::CREATE
            } else {
                file::OVERWRITE_IF
            },
            options: file::NON_DIRECTORY_FILE,
        };
        // Being able to delete it is only for not leaving half a copy: to change what one that exists
        // has, writing is enough.
        let (target, _) = match open(to, &request(file::GENERIC_WRITE | file::DELETE)) {
            Err(Status::ACCESS_DENIED) => open(to, &request(file::GENERIC_WRITE))?,
            opened => opened?,
        };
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
                let _ = set(target.0, file::DISPOSITION_INFORMATION, 1_u8);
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

/// The device of the drive with that letter.
pub fn drive_device(letter: u16) -> Result<Vec<u16>, Status> {
    let root = [letter, COLON, b'\\' as u16, 0];
    // SAFETY: the text ends in a null.
    let handle = unsafe { open_existing(root.as_ptr(), file::READ_ATTRIBUTES, 0) }?;
    device_of(handle.0)
}

/// The letters of the drives there are.
pub fn letters() -> impl Iterator<Item = u16> {
    let present = drives().present;
    (0..26u16)
        .filter(move |at| present >> at & 1 != 0)
        .map(|at| b'A' as u16 + at)
}

/// What the device of a drive is called or, without a name, which drives there are. They are lists
/// of texts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryDosDeviceW(
    name: *const u16,
    target: *mut u16,
    size: u32,
) -> u32 {
    let mut list = Vec::new();
    match unsafe { wide(name) } {
        [] => {
            for letter in letters() {
                list.extend([letter, COLON, 0]);
            }
        }
        name => match crate::csr::device_of(name) {
            Ok(device) => {
                list = device;
                list.push(0);
            }
            Err(_) => return fail(error::FILE_NOT_FOUND) as u32,
        },
    }
    list.push(0);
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
    drives().present
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDriveTypeW(root: *const u16) -> u32 {
    const NO_ROOT: u32 = 1;
    let text = match root.is_null() {
        true => &[][..],
        false => unsafe { wide(root) },
    };
    match text {
        [] | [_, COLON, ..] => match root_of(root)[..] {
            [BACKSLASH, ..] => DriveMap::REMOTE as u32,
            ref root => kind_of(root[0]).unwrap_or(NO_ROOT),
        },
        volume if VOLUME.encode_utf16().eq(volume.iter().copied()) => DriveMap::FIXED as u32,
        // Without asking whether it is there, as in Windows.
        folder if network_root(folder).is_some() => DriveMap::REMOTE as u32,
        _ => NO_ROOT,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDriveTypeA(root: *const u8) -> u32 {
    unsafe { GetDriveTypeW(pointer(&to_wide(root))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskFreeSpaceExW(
    folder: *const u16,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> Bool {
    let root = root_of(folder);
    let handle = unsafe { open_existing(root.as_ptr(), file::READ_ATTRIBUTES, 0) };
    finish(handle.and_then(|handle| {
        let size: VolumeSizeInformation = query_volume(handle.0, file::SIZE_INFORMATION)?;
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
    root: *const u16,
    label: *mut u16,
    label_size: u32,
    serial: *mut u32,
    maximum_name: *mut u32,
    flags: *mut u32,
    system: *mut u16,
    system_size: u32,
) -> Bool {
    let root = root_of(root);
    unsafe {
        match open_existing(root.as_ptr(), file::READ_ATTRIBUTES, 0) {
            Ok(handle) => GetVolumeInformationByHandleW(
                handle.0,
                label,
                label_size,
                serial,
                maximum_name,
                flags,
                system,
                system_size,
            ),
            Err(status) => finish(Err(status)),
        }
    }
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

// --- Volumes: only `C:` has a name of its own ---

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
    path: *const u16,
    target: *mut u16,
    size: u32,
) -> Bool {
    let root = root_of(path);
    unsafe {
        give(
            &String::from_utf16_lossy(&root[..root.len() - 1]),
            target,
            size,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeNameForVolumeMountPointW(
    path: *const u16,
    target: *mut u16,
    size: u32,
) -> Bool {
    // Only that one has a name of its own.
    if !matches!(u8::try_from(root_of(path)[0]), Ok(b'C' | b'c')) {
        return fail(error::INVALID_PARAMETER);
    }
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
    file: u64,
    label: *mut u16,
    label_size: u32,
    serial: *mut u32,
    maximum_name: *mut u32,
    flags: *mut u32,
    system: *mut u16,
    system_size: u32,
) -> Bool {
    let both = label_of(file).and_then(|label| {
        let attributes: Labelled = query_volume(file, file::ATTRIBUTE_INFORMATION)?;
        Ok((label, attributes))
    });
    let ((number, own), attributes) = match both {
        Ok(both) => both,
        Err(status) => return finish(Err(status)),
    };
    let name = attributes.text(
        size_of::<VolumeAttributes>(),
        offset_of!(VolumeAttributes, name_length),
    );
    let numbers = [
        (serial, number),
        (
            maximum_name,
            attributes.number(offset_of!(VolumeAttributes, maximum_name)),
        ),
        (
            flags,
            attributes.number(offset_of!(VolumeAttributes, attributes)),
        ),
    ];
    // SAFETY: the caller guarantees that each pointer is null or valid.
    unsafe {
        if !label.is_null() {
            copy_text(&own, label, label_size);
        }
        if !system.is_null() {
            copy_text(name, system, system_size);
        }
        for (target, value) in numbers {
            if !target.is_null() {
                *target = value;
            }
        }
    }
    TRUE
}

/// List of the drives, ending in an empty text.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLogicalDriveStringsW(size: u32, target: *mut u16) -> u32 {
    let list = letters().flat_map(|letter| [letter, COLON, b'\\' as u16, 0]);
    unsafe { copy_text(&list.collect::<Vec<u16>>(), target, size) }
}

/// Gives a name to a volume, or takes it away. Without a path, to that of the current folder.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetVolumeLabelW(root: *const u16, label: *const u16) -> Bool {
    const LABEL_INFORMATION: u32 = 2;
    const LONGEST: usize = 256;
    let root = match root.is_null() {
        true => alloc::vec![BACKSLASH],
        // SAFETY: the caller guarantees it.
        false => unsafe { wide(root) }.to_vec(),
    };
    let label = match label.is_null() {
        true => &[][..],
        // SAFETY: the caller guarantees it.
        false => unsafe { wide(label) },
    };
    if !matches!(root.last(), Some(&last) if last == BACKSLASH || last == b'/' as u16) {
        return fail(error::INVALID_NAME);
    }
    if label.len() > LONGEST {
        return fail(error::LABEL_TOO_LONG);
    }
    let mut data = (label.len() as u32 * 2).to_le_bytes().to_vec();
    data.extend(label.iter().flat_map(|unit| unit.to_le_bytes()));
    let mut path = root;
    path.push(0);
    let request = Request {
        access: file::WRITE_DATA,
        attributes: 0,
        share: file::SHARE_READ | file::SHARE_WRITE | file::DELETE,
        disposition: file::OPEN,
        options: file::DIRECTORY_FILE,
    };
    // SAFETY: the pointers are valid during each call.
    let result = unsafe { open(path.as_ptr(), &request) }.and_then(|(root, _)| {
        let mut io = IoStatus::default();
        let (at, size) = (data.as_ptr(), data.len() as u32);
        // SAFETY: likewise.
        let status =
            unsafe { NtSetVolumeInformationFile(root.0, &mut io, at, size, LABEL_INFORMATION) };
        status.ok()
    });
    finish(result.map(drop))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetVolumeLabelA(root: *const u8, label: *const u8) -> Bool {
    // SAFETY: the caller guarantees that they are texts or null.
    unsafe { SetVolumeLabelW(pointer(&to_wide(root)), pointer(&to_wide(label))) }
}
