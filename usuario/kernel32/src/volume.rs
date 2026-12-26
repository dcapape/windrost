//! Copiar, mover y describir archivos, y datos del disco.

use crate::file::{
    CloseHandle, CreateFileW, Overlapped, ReadFile, Request, open, open_existing, query, set,
};
use crate::native::*;
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, check, error, fail, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    FileBasicInformation, FileRenameInformation, FileStandardInformation, IoStatus, Status,
    UnicodeString, VolumeSizeInformation, file,
};
use core::ptr;

/// Números de serie que se dan al único volumen.
const SERIAL: u32 = 0x4D49_4F53;
const MAX_NAME: usize = 1024;

/// Ruta de un archivo abierto, sin la unidad.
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
    // SAFETY: los punteros son válidos durante la llamada.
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

// Clases de las dos funciones siguientes, distintas de las del núcleo.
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
    /// Escribe el resultado si cabe.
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
            ATTRIBUTE_TAG => put(describe(handle).map(|i| [i.attributes, 0]), buffer, size),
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
                // De una en una, que es válido aunque quepan más.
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

/// Cambia la ruta de un archivo abierto.
fn rename(handle: u64, path: &[u16], replace: bool) -> Result<(), Status> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut target = UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: ptr::null_mut(),
    };
    // SAFETY: la ruta acaba en nulo, y la cadena resultante se libera aquí.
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
            ALLOCATION => Ok(()),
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
    let handle = unsafe { open_existing(path, file::READ_ATTRIBUTES, 0) };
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
        return fail(error::NOT_SUPPORTED); // borrarlo al reiniciar
    }
    let handle = unsafe { open_existing(from, file::DELETE, 0) };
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

fn copy(from: *const u16, to: *const u16, keep_existing: bool) -> Result<(), Status> {
    const CHUNK: usize = 64 * 1024;
    // SAFETY: las rutas son válidas; lo garantiza quien llama.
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
        // La copia conserva la fecha de modificación, pero no la de creación.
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
        // Se avisa una sola vez, al terminar.
        const CHUNK_FINISHED: u32 = 0;
        // SAFETY: la ruta es válida; lo garantiza quien llama.
        let size = unsafe { open_existing(to, file::READ_ATTRIBUTES, 0) }
            .and_then(|file| describe(file.0))
            .map_or(0, |i| (i.size_high as i64) << 32 | i.size_low as i64);
        progress(size, size, size, size, 1, CHUNK_FINISHED, 0, 0, data);
    }
    done
}

/// `LPPROGRESS_ROUTINE`.
type Progress = extern "system" fn(i64, i64, i64, i64, u32, u32, u64, u64, u64) -> u32;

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

#[unsafe(no_mangle)]
pub extern "system" fn GetLogicalDrives() -> u32 {
    1 << 2 // solo C:
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDriveTypeW(root: *const u16) -> u32 {
    const NO_ROOT: u32 = 1;
    const FIXED: u32 = 3;
    match unsafe { wide(root) } {
        [] | [0x43 | 0x63, 0x3A, ..] => FIXED,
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

/// Los bloqueos parciales solo importarían a otros procesos: se aceptan sin más.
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

/// Toda operación acaba antes de volver, así que el resultado ya está.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOverlappedResult(
    _handle: u64,
    overlapped: *const u64,
    transferred: *mut u32,
    _wait: Bool,
) -> Bool {
    unsafe { *transferred = *overlapped.add(1) as u32 };
    check(Status::SUCCESS)
}

#[unsafe(no_mangle)]
pub extern "system" fn AreFileApisANSI() -> Bool {
    TRUE
}
