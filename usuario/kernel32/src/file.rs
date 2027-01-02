use crate::native::*;
use crate::sync::{Security, descriptor, inherits};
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

const FLAG_OVERLAPPED: u32 = 0x4000_0000;
const FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
const FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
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

/// Parameters of `NtCreateFile` that change from one function to another.
#[derive(Clone, Copy)]
pub struct Request {
    pub access: u32,
    pub attributes: u32,
    pub share: u32,
    pub disposition: u32,
    pub options: u32,
}

/// Handle that is closed when dropped.
pub struct Handle(pub u64);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is from here.
        unsafe { NtClose(self.0) };
    }
}

/// Opens a Win32 path. The number tells what has happened: opened, created…
pub unsafe fn open(path: *const u16, request: &Request) -> Result<(Handle, u64), Status> {
    let request = Request {
        access: request.access | file::SYNCHRONIZE | file::READ_ATTRIBUTES,
        ..*request
    };
    unsafe { open_as(path, &request, file::SYNCHRONOUS, 0) }
}

/// Like `open`, but it is chosen whether the user of the handle will wait. The kernel only makes a
/// difference in pipes: in files it always waits. If it is created, it has those permissions.
unsafe fn open_as(
    path: *const u16,
    request: &Request,
    waiting: u32,
    descriptor: u64,
) -> Result<(Handle, u64), Status> {
    let mut name = UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: ptr::null_mut(),
    };
    let text = unsafe { wide(path) };
    // Device names are valid in any folder.
    let name_of = match text {
        [92, 92, 46 | 63, 92, rest @ ..] => rest,
        _ => text,
    };
    let device = ["CONIN$", "CONOUT$", "CON", "NUL", "NUL:"]
        .into_iter()
        .find(|device| {
            let upper = |&c: &u16| char::from_u32(c as u32).map(|c| c.to_ascii_uppercase());
            name_of.iter().map(upper).eq(device.chars().map(Some))
        });
    let device = device.map(|device| match device {
        "CON" if request.access & file::GENERIC_WRITE != 0 => "CONOUT$",
        "CON" => "CONIN$",
        "NUL:" => "NUL",
        device => device,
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
        security_descriptor: descriptor,
        security_quality_of_service: 0,
    };
    let mut handle = 0;
    let mut io = IoStatus::default();
    // SAFETY: all the pointers are valid during the call.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            request.access,
            &attributes,
            &mut io,
            ptr::null(),
            request.attributes,
            request.share,
            request.disposition,
            request.options | waiting,
            0,
            0,
        )
    };
    if device.is_none() {
        // SAFETY: the string comes from `RtlDosPathNameToNtPathName_U`.
        unsafe { RtlFreeUnicodeString(&mut name) };
    }
    status.ok()?;
    Ok((Handle(handle), io.information))
}

pub fn query<T: Copy>(handle: u64, class: u32) -> Result<T, Status> {
    let mut io = IoStatus::default();
    let mut value = MaybeUninit::<T>::zeroed();
    let (buffer, size) = (value.as_mut_ptr().cast(), size_of::<T>() as u32);
    // SAFETY: it is only used with the structures of each class, made of integers.
    unsafe {
        NtQueryInformationFile(handle, &mut io, buffer, size, class).ok()?;
        Ok(value.assume_init())
    }
}

pub fn set<T: Copy>(handle: u64, class: u32, value: T) -> Result<(), Status> {
    let mut io = IoStatus::default();
    let (data, size) = ((&raw const value).cast(), size_of::<T>() as u32);
    // SAFETY: the pointers are valid during the call.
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
        access: access | file::SYNCHRONIZE | file::READ_ATTRIBUTES,
        attributes: flags & ATTRIBUTES_MASK,
        share,
        disposition,
        options: 0,
    };
    if flags & FLAG_BACKUP_SEMANTICS == 0 {
        request.options |= file::NON_DIRECTORY_FILE;
    }
    if flags & FLAG_OPEN_REPARSE_POINT != 0 {
        request.options |= file::OPEN_REPARSE_POINT;
    }
    if flags & FLAG_DELETE_ON_CLOSE != 0 {
        request.options |= file::DELETE_ON_CLOSE;
        request.access |= file::DELETE;
    }
    let waiting = match flags & FLAG_OVERLAPPED {
        0 => file::SYNCHRONOUS,
        _ => 0,
    };
    match unsafe { open_as(path, &request, waiting, descriptor(security)) } {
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
                // SAFETY: the handle has just been created.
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
    crate::processes::closed(handle);
    crate::pool::closed(handle);
    // SAFETY: if it is not valid, the kernel rejects it.
    check(unsafe { NtClose(handle) })
}

/// In files it waits for the disk, and in pipes, for the other side to read everything. The rest is
/// delivered immediately.
#[unsafe(no_mangle)]
pub extern "system" fn FlushFileBuffers(handle: u64) -> Bool {
    let result = device_type(handle).and_then(|kind| {
        if kind != file::DEVICE_DISK && kind != file::DEVICE_PIPE {
            return Ok(());
        }
        // SAFETY: the status is valid during the call.
        unsafe { NtFlushBuffersFile(handle, &mut IoStatus::default()) }
            .ok()
            .map(drop)
    });
    finish(result)
}

pub fn device_type(handle: u64) -> Result<u32, Status> {
    let mut io = IoStatus::default();
    let mut device = DeviceInformation::default();
    let (buffer, size) = (
        (&raw mut device).cast(),
        size_of::<DeviceInformation>() as u32,
    );
    let class = file::DEVICE_INFORMATION;
    // SAFETY: the pointers are valid during the call.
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

/// Moves the position and returns the new one, or the Win32 error.
fn seek(handle: u64, distance: i64, method: u32) -> Result<i64, u32> {
    // SAFETY: it has no requirements.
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
        // Without room for the high part, the result could not be expressed.
        Ok(position) if high.is_null() && position > u32::MAX as i64 => {
            fail(error::INVALID_PARAMETER);
            u32::MAX
        }
        Ok(position) => {
            if !high.is_null() {
                unsafe { *high = (position >> 32) as i32 };
            }
            // This value also indicates an error: they have to be told apart.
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
                // `FILETIME` is only aligned to four bytes.
                unsafe { target.write_unaligned(value) };
            }
        }
    }))
}

/// Opens something that already exists, be it a file or a folder. With `OPEN_REPARSE_POINT`, also a
/// link.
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

/// The same without asking for the right to wait for it, which some lists do not give. It is enough
/// for looking at its attributes and for deleting it, which are what its folder can let, and for its
/// permissions.
pub unsafe fn reach(path: *const u16, access: u32, options: u32) -> Result<Handle, Status> {
    let request = Request {
        access,
        attributes: 0,
        share: SHARE_ALL,
        disposition: file::OPEN,
        options,
    };
    unsafe { open_as(path, &request, 0, 0) }.map(|(handle, _)| handle)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileAttributesW(path: *const u16) -> u32 {
    let result = unsafe { reach(path, file::READ_ATTRIBUTES, file::OPEN_REPARSE_POINT) }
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
    let handle = unsafe { open_existing(path, file::WRITE_ATTRIBUTES, file::OPEN_REPARSE_POINT) };
    finish(handle.and_then(|handle| {
        let information = FileBasicInformation {
            // With zero nothing would be changed: "normal" is having none.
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

unsafe fn delete(path: *const u16, access: u32, options: u32) -> Bool {
    let options = options | file::OPEN_REPARSE_POINT;
    let handle = unsafe { reach(path, access | file::READ_ATTRIBUTES, options) };
    finish(handle.and_then(|handle| set(handle.0, file::DISPOSITION_INFORMATION, 1_u8)))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteFileW(path: *const u16) -> Bool {
    unsafe { delete(path, file::DELETE, file::NON_DIRECTORY_FILE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteFileA(path: *const u8) -> Bool {
    unsafe { DeleteFileW(pointer(&to_wide(path))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveDirectoryW(path: *const u16) -> Bool {
    // As in Windows, and unlike a file, its folder is not enough if its own rules let nothing.
    let access = file::DELETE | file::SYNCHRONIZE;
    unsafe { delete(path, access, file::DIRECTORY_FILE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveDirectoryA(path: *const u8) -> Bool {
    unsafe { RemoveDirectoryW(pointer(&to_wide(path))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDirectoryW(
    path: *const u16,
    security: *const Security,
) -> Bool {
    let request = Request {
        access: file::READ_ATTRIBUTES | file::SYNCHRONIZE,
        attributes: file::ATTRIBUTE_NORMAL,
        share: SHARE_ALL,
        disposition: file::CREATE,
        options: file::DIRECTORY_FILE,
    };
    let opened = unsafe { open_as(path, &request, file::SYNCHRONOUS, descriptor(security)) };
    finish(opened.map(drop))
}

/// What would be copied from the other folder are its streams, which do not exist here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDirectoryExW(
    like: *const u16,
    path: *const u16,
    security: *const Security,
) -> Bool {
    if unsafe { GetFileAttributesW(like) } == u32::MAX {
        return FALSE;
    }
    unsafe { CreateDirectoryW(path, security) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDirectoryA(path: *const u8, security: *const Security) -> Bool {
    unsafe { CreateDirectoryW(pointer(&to_wide(path)), security) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFullPathNameW(
    path: *const u16,
    size: u32,
    buffer: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    // `ntdll` counts in bytes.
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
    // It has to be checked that the folder exists.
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
