use crate::native::*;
use crate::sync::{Security, inherits};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, FALSE, INVALID_HANDLE, SetLastError, TRUE, check, error, fail, finish};
use alloc::vec::Vec;
use comun::nt::{
    DeviceInformation, FileBasicInformation, FileStandardInformation, IoStatus, ObjectAttributes,
    Status, UnicodeString, file,
};
use core::mem::{self, MaybeUninit};
use core::ptr;

const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const OPEN_ALWAYS: u32 = 4;
const TRUNCATE_EXISTING: u32 = 5;

const FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
const FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const ATTRIBUTES_MASK: u32 = 0x7FB7;

const TYPE_PIPE: u32 = 3;
const TYPE_UNKNOWN: u32 = 0;
const TYPE_DISK: u32 = 1;
pub const TYPE_CHARACTER: u32 = 2;

const FILE_BEGIN: u32 = 0;
const FILE_CURRENT: u32 = 1;
const FILE_END: u32 = 2;

const INVALID_ATTRIBUTES: u32 = u32::MAX;
const INVALID_SIZE: u32 = u32::MAX;

const SHARE_ALL: u32 = file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE;
const CASE_INSENSITIVE: u32 = 0x40;

#[repr(C)]
pub struct Overlapped {
    internal: u64,
    transferred: u64,
    offset: i64,
    event: u64,
}

impl Overlapped {
    pub fn at(offset: i64) -> Self {
        Self {
            internal: 0,
            transferred: 0,
            offset,
            event: 0,
        }
    }
}

/// Parámetros de `NtCreateFile` que cambian de una función a otra.
pub struct Request {
    pub access: u32,
    pub attributes: u32,
    pub share: u32,
    pub disposition: u32,
    pub options: u32,
}

/// Identificador que se cierra al soltarlo.
pub struct Handle(pub u64);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: el identificador es de aquí.
        unsafe { NtClose(self.0) };
    }
}

/// Abre una ruta de Win32. El número indica qué ha pasado: abierto, creado…
pub unsafe fn open(path: *const u16, request: &Request) -> Result<(Handle, u64), Status> {
    let mut name = UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: ptr::null_mut(),
    };
    let text = unsafe { wide(path) };
    // Los nombres de la consola valen en cualquier carpeta.
    let device = ["CONIN$", "CONOUT$"].into_iter().find(|device| {
        let upper = |&c: &u16| char::from_u32(c as u32).map(|c| c.to_ascii_uppercase());
        text.iter().map(upper).eq(device.chars().map(Some))
    });
    let mut console: Vec<u16>;
    if let Some(device) = device {
        console = [r"\??\", device].concat().encode_utf16().collect();
        name.length = console.len() as u16 * 2;
        name.maximum_length = name.length;
        name.buffer = console.as_mut_ptr();
    } else if unsafe { RtlDosPathNameToNtPathName_U(path, &mut name, ptr::null_mut(), 0) } == 0 {
        return Err(Status::OBJECT_PATH_NOT_FOUND);
    }
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: &name,
        attributes: CASE_INSENSITIVE,
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    let mut handle = 0;
    let mut io = IoStatus::default();
    // SAFETY: todos los punteros son válidos durante la llamada.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            request.access | file::SYNCHRONIZE | file::READ_ATTRIBUTES,
            &attributes,
            &mut io,
            ptr::null(),
            request.attributes,
            request.share,
            request.disposition,
            request.options | file::SYNCHRONOUS,
            0,
            0,
        )
    };
    if device.is_none() {
        // SAFETY: la cadena es de `RtlDosPathNameToNtPathName_U`.
        unsafe { RtlFreeUnicodeString(&mut name) };
    }
    status.ok()?;
    Ok((Handle(handle), io.information))
}

pub fn query<T: Copy>(handle: u64, class: u32) -> Result<T, Status> {
    let mut io = IoStatus::default();
    let mut value = MaybeUninit::<T>::zeroed();
    let (buffer, size) = (value.as_mut_ptr().cast(), size_of::<T>() as u32);
    // SAFETY: solo se usa con las estructuras de cada clase, hechas de enteros.
    unsafe {
        NtQueryInformationFile(handle, &mut io, buffer, size, class).ok()?;
        Ok(value.assume_init())
    }
}

pub fn set<T: Copy>(handle: u64, class: u32, value: T) -> Result<(), Status> {
    let mut io = IoStatus::default();
    let (data, size) = ((&raw const value).cast(), size_of::<T>() as u32);
    // SAFETY: los punteros son válidos durante la llamada.
    let status = unsafe { NtSetInformationFile(handle, &mut io, data, size, class) };
    status.ok().map(drop)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileW(
    path: *const u16,
    access: u32,
    share: u32,
    security: *const Security,
    creation: u32,
    flags: u32,
    _template: u64,
) -> u64 {
    let disposition = match creation {
        CREATE_NEW => file::CREATE,
        CREATE_ALWAYS => file::OVERWRITE_IF,
        OPEN_EXISTING => file::OPEN,
        OPEN_ALWAYS => file::OPEN_IF,
        TRUNCATE_EXISTING if access & (file::GENERIC_WRITE | file::GENERIC_ALL) != 0 => {
            file::OVERWRITE
        }
        _ => {
            fail(error::INVALID_PARAMETER);
            return INVALID_HANDLE;
        }
    };
    let mut request = Request {
        access,
        attributes: flags & ATTRIBUTES_MASK,
        share,
        disposition,
        options: 0,
    };
    if flags & FLAG_BACKUP_SEMANTICS == 0 {
        request.options |= file::NON_DIRECTORY_FILE;
    }
    if flags & FLAG_DELETE_ON_CLOSE != 0 {
        request.options |= file::DELETE_ON_CLOSE;
        request.access |= file::DELETE;
    }
    match unsafe { open(path, &request) } {
        Ok((handle, information)) => {
            let existed = information != file::CREATED;
            let reported = matches!(creation, CREATE_ALWAYS | OPEN_ALWAYS);
            SetLastError(if existed && reported {
                error::ALREADY_EXISTS
            } else {
                0
            });
            let value = handle.0;
            mem::forget(handle);
            if unsafe { inherits(security) } {
                // SAFETY: el identificador se acaba de crear.
                unsafe { NtSetHandleInherit(value, 1, ptr::null_mut()) };
            }
            value
        }
        Err(Status::OBJECT_NAME_COLLISION) => {
            fail(error::FILE_EXISTS);
            INVALID_HANDLE
        }
        Err(status) => {
            finish(Err(status));
            INVALID_HANDLE
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileA(
    path: *const u8,
    access: u32,
    share: u32,
    security: *const Security,
    creation: u32,
    flags: u32,
    template: u64,
) -> u64 {
    let path = unsafe { to_wide(path) };
    unsafe {
        CreateFileW(
            pointer(&path),
            access,
            share,
            security,
            creation,
            flags,
            template,
        )
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseHandle(handle: u64) -> Bool {
    crate::mapping::closed(handle);
    // SAFETY: si no es válido, el núcleo lo rechaza.
    check(unsafe { NtClose(handle) })
}

/// Posición de una operación, si se pide una concreta.
unsafe fn offset_of(overlapped: *mut Overlapped) -> *const i64 {
    if overlapped.is_null() {
        ptr::null()
    } else {
        unsafe { &raw const (*overlapped).offset }
    }
}

unsafe fn store_transferred(count: u64, output: *mut u32, overlapped: *mut Overlapped) {
    unsafe {
        if !output.is_null() {
            *output = count as u32;
        }
        if !overlapped.is_null() {
            (*overlapped).internal = 0;
            (*overlapped).transferred = count;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteFile(
    handle: u64,
    buffer: *const u8,
    length: u32,
    written: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let mut io = IoStatus::default();
    unsafe {
        store_transferred(0, written, ptr::null_mut());
        let offset = offset_of(overlapped);
        let key = ptr::null();
        let status = NtWriteFile(handle, 0, 0, 0, &mut io, buffer, length, offset, key);
        if status.is_success() {
            store_transferred(io.information, written, overlapped);
        }
        check(status)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadFile(
    handle: u64,
    buffer: *mut u8,
    length: u32,
    read: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let mut io = IoStatus::default();
    unsafe {
        store_transferred(0, read, ptr::null_mut());
        let offset = offset_of(overlapped);
        let key = ptr::null();
        let status = NtReadFile(handle, 0, 0, 0, &mut io, buffer, length, offset, key);
        // El final del archivo no es un error: se leen cero bytes.
        if status == Status::END_OF_FILE && overlapped.is_null() {
            return TRUE;
        }
        if status.is_success() {
            store_transferred(io.information, read, overlapped);
        }
        check(status)
    }
}

/// Lo escrito ya está en el disco cuando vuelve `WriteFile`.
#[unsafe(no_mangle)]
pub extern "system" fn FlushFileBuffers(handle: u64) -> Bool {
    finish(device_type(handle).map(drop))
}

pub fn device_type(handle: u64) -> Result<u32, Status> {
    let mut io = IoStatus::default();
    let mut device = DeviceInformation::default();
    let (buffer, size) = (
        (&raw mut device).cast(),
        size_of::<DeviceInformation>() as u32,
    );
    let class = file::DEVICE_INFORMATION;
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe { NtQueryVolumeInformationFile(handle, &mut io, buffer, size, class) }.ok()?;
    Ok(device.device_type)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFileType(handle: u64) -> u32 {
    match device_type(handle) {
        Ok(file::DEVICE_DISK) => TYPE_DISK,
        Ok(file::DEVICE_PIPE) => TYPE_PIPE,
        Ok(_) => TYPE_CHARACTER,
        Err(status) => {
            finish(Err(status));
            TYPE_UNKNOWN
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSizeEx(handle: u64, size: *mut i64) -> Bool {
    let result = query::<FileStandardInformation>(handle, file::STANDARD_INFORMATION);
    finish(result.map(|information| unsafe { *size = information.end_of_file }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSize(handle: u64, high: *mut u32) -> u32 {
    let mut size = 0;
    if unsafe { GetFileSizeEx(handle, &mut size) } == FALSE {
        return INVALID_SIZE;
    }
    if !high.is_null() {
        unsafe { *high = (size >> 32) as u32 };
    }
    size as u32
}

/// Mueve la posición y devuelve la nueva, o el error de Win32.
fn seek(handle: u64, distance: i64, method: u32) -> Result<i64, u32> {
    // SAFETY: no tiene requisitos.
    let convert = |status| unsafe { RtlNtStatusToDosError(status) };
    let start = match method {
        FILE_BEGIN => 0,
        FILE_CURRENT => query(handle, file::POSITION_INFORMATION).map_err(convert)?,
        FILE_END => {
            let information = query::<FileStandardInformation>(handle, file::STANDARD_INFORMATION);
            information.map_err(convert)?.end_of_file
        }
        _ => return Err(error::INVALID_PARAMETER),
    };
    let target = start
        .checked_add(distance)
        .ok_or(error::INVALID_PARAMETER)?;
    if target < 0 {
        return Err(error::NEGATIVE_SEEK);
    }
    set(handle, file::POSITION_INFORMATION, target).map_err(convert)?;
    Ok(target)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFilePointerEx(
    handle: u64,
    distance: i64,
    new: *mut i64,
    method: u32,
) -> Bool {
    match seek(handle, distance, method) {
        Ok(position) => {
            if !new.is_null() {
                unsafe { *new = position };
            }
            TRUE
        }
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFilePointer(
    handle: u64,
    low: i32,
    high: *mut i32,
    method: u32,
) -> u32 {
    let distance = if high.is_null() {
        low as i64
    } else {
        (unsafe { *high } as i64) << 32 | low as u32 as i64
    };
    match seek(handle, distance, method) {
        // Sin sitio para la parte alta, el resultado no se podría expresar.
        Ok(position) if high.is_null() && position > u32::MAX as i64 => {
            fail(error::INVALID_PARAMETER);
            u32::MAX
        }
        Ok(position) => {
            if !high.is_null() {
                unsafe { *high = (position >> 32) as i32 };
            }
            // Este valor también indica error: hay que distinguirlos.
            if position as u32 == u32::MAX {
                SetLastError(0);
            }
            position as u32
        }
        Err(error) => {
            fail(error);
            u32::MAX
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetEndOfFile(handle: u64) -> Bool {
    let position = query::<i64>(handle, file::POSITION_INFORMATION);
    finish(position.and_then(|p| set(handle, file::END_OF_FILE_INFORMATION, p)))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileTime(
    handle: u64,
    created: *mut i64,
    accessed: *mut i64,
    written: *mut i64,
) -> Bool {
    let result = query::<FileBasicInformation>(handle, file::BASIC_INFORMATION);
    finish(result.map(|information| {
        for (target, value) in [
            (created, information.creation_time),
            (accessed, information.last_access_time),
            (written, information.last_write_time),
        ] {
            if !target.is_null() {
                // `FILETIME` solo está alineado a cuatro bytes.
                unsafe { target.write_unaligned(value) };
            }
        }
    }))
}

/// Abre algo que ya existe, sea archivo o carpeta.
pub unsafe fn open_existing(path: *const u16, access: u32, options: u32) -> Result<Handle, Status> {
    let request = Request {
        access,
        attributes: 0,
        share: SHARE_ALL,
        disposition: file::OPEN,
        options,
    };
    unsafe { open(path, &request) }.map(|(handle, _)| handle)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileAttributesW(path: *const u16) -> u32 {
    let result = unsafe { open_existing(path, file::READ_ATTRIBUTES, 0) }
        .and_then(|handle| query::<FileBasicInformation>(handle.0, file::BASIC_INFORMATION));
    match result {
        Ok(information) => information.attributes,
        Err(status) => {
            finish(Err(status));
            INVALID_ATTRIBUTES
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileAttributesA(path: *const u8) -> u32 {
    unsafe { GetFileAttributesW(pointer(&to_wide(path))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileAttributesW(path: *const u16, attributes: u32) -> Bool {
    let handle = unsafe { open_existing(path, file::WRITE_ATTRIBUTES, 0) };
    finish(handle.and_then(|handle| {
        let information = FileBasicInformation {
            // Con cero no se cambiaría nada: «normal» es no tener ninguno.
            attributes: match attributes & ATTRIBUTES_MASK {
                0 => file::ATTRIBUTE_NORMAL,
                attributes => attributes,
            },
            ..Default::default()
        };
        set(handle.0, file::BASIC_INFORMATION, information)
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileAttributesA(path: *const u8, attributes: u32) -> Bool {
    unsafe { SetFileAttributesW(pointer(&to_wide(path)), attributes) }
}

unsafe fn delete(path: *const u16, options: u32) -> Bool {
    let handle = unsafe { open_existing(path, file::DELETE, options) };
    finish(handle.and_then(|handle| set(handle.0, file::DISPOSITION_INFORMATION, 1_u8)))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteFileW(path: *const u16) -> Bool {
    unsafe { delete(path, file::NON_DIRECTORY_FILE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteFileA(path: *const u8) -> Bool {
    unsafe { DeleteFileW(pointer(&to_wide(path))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveDirectoryW(path: *const u16) -> Bool {
    unsafe { delete(path, file::DIRECTORY_FILE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveDirectoryA(path: *const u8) -> Bool {
    unsafe { RemoveDirectoryW(pointer(&to_wide(path))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDirectoryW(path: *const u16, _security: u64) -> Bool {
    let request = Request {
        access: file::READ_ATTRIBUTES,
        attributes: file::ATTRIBUTE_NORMAL,
        share: SHARE_ALL,
        disposition: file::CREATE,
        options: file::DIRECTORY_FILE,
    };
    finish(unsafe { open(path, &request) }.map(drop))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDirectoryA(path: *const u8, security: u64) -> Bool {
    unsafe { CreateDirectoryW(pointer(&to_wide(path)), security) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFullPathNameW(
    path: *const u16,
    size: u32,
    buffer: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    // `ntdll` cuenta en bytes.
    let bytes = size.saturating_mul(2);
    let length = unsafe { RtlGetFullPathName_U(path, bytes, buffer, file_part) } / 2;
    if length == 0 {
        SetLastError(error::INVALID_NAME);
    }
    length
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentDirectoryW(size: u32, buffer: *mut u16) -> u32 {
    unsafe { RtlGetCurrentDirectory_U(size.saturating_mul(2), buffer) / 2 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentDirectoryA(size: u32, buffer: *mut u8) -> u32 {
    let get = |size, buffer| unsafe { GetCurrentDirectoryW(size, buffer) };
    match crate::text::collect(get) {
        Some(directory) => unsafe { copy_text(directory.as_bytes(), buffer, size) },
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetCurrentDirectoryW(path: *const u16) -> Bool {
    // Hay que comprobar que la carpeta existe.
    let options = file::DIRECTORY_FILE;
    let result = unsafe { open_existing(path, file::READ_ATTRIBUTES, options) };
    finish(result.and_then(|_| {
        let text = unsafe { wide(path) };
        let string = UnicodeString {
            length: text.len() as u16 * 2,
            maximum_length: text.len() as u16 * 2,
            buffer: path.cast_mut(),
        };
        unsafe { RtlSetCurrentDirectory_U(&string) }.ok().map(drop)
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetCurrentDirectoryA(path: *const u8) -> Bool {
    unsafe { SetCurrentDirectoryW(pointer(&to_wide(path))) }
}
