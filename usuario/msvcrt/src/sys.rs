//! What is used from `kernel32`.

use crate::strings::{Unit, slice};
use alloc::vec::Vec;
use comun::nt::ExceptionRecord;

pub const INVALID_HANDLE: u64 = u64::MAX;
pub const CP_ACP: u32 = 0;
pub const CP_UTF8: u32 = 65001;
pub const INFINITE: u32 = u32::MAX;

pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;

/// `CRITICAL_SECTION`; its internals are up to `ntdll`.
#[repr(C, align(8))]
pub struct CriticalSection(pub [u8; 40]);

/// `SECURITY_ATTRIBUTES`.
#[repr(C)]
pub struct Security {
    pub length: u32,
    pub descriptor: u64,
    pub inherit: i32,
}

/// `BY_HANDLE_FILE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileInformation {
    pub attributes: u32,
    pub created: [u32; 2],
    pub accessed: [u32; 2],
    pub written: [u32; 2],
    pub volume: u32,
    pub size_high: u32,
    pub size_low: u32,
    pub links: u32,
    pub index: [u32; 2],
}

/// `WIN32_FIND_DATAW`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FindData {
    pub attributes: u32,
    pub created: [u32; 2],
    pub accessed: [u32; 2],
    pub written: [u32; 2],
    pub size_high: u32,
    pub size_low: u32,
    pub reserved: [u32; 2],
    pub name: [u16; 260],
    pub short_name: [u16; 14],
}

/// `STARTUPINFOW`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct StartupInfo {
    pub size: u32,
    pub texts: [u64; 3],
    pub window: [u32; 7],
    pub flags: u32,
    pub show: [u16; 2],
    pub reserved: u64,
    pub standard: [u64; 3],
}

/// `PROCESS_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessInformation {
    pub process: u64,
    pub thread: u64,
    pub ids: [u32; 2],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetLogicalDrives() -> u32;
    pub fn CloseHandle(handle: u64) -> i32;
    pub fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    pub fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const Security,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    pub fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        process_security: u64,
        thread_security: u64,
        inherit: i32,
        flags: u32,
        environment: *const u16,
        directory: *const u16,
        startup: *const StartupInfo,
        information: *mut ProcessInformation,
    ) -> i32;
    pub fn CreateThread(
        security: u64,
        stack: usize,
        start: extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    pub fn DeleteFileW(path: *const u16) -> i32;
    pub fn DuplicateHandle(
        source_process: u64,
        source: u64,
        target_process: u64,
        target: *mut u64,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    pub fn DeleteCriticalSection(section: *mut CriticalSection);
    pub fn EnterCriticalSection(section: *mut CriticalSection);
    pub fn ExitProcess(code: u32) -> !;
    pub fn ExitThread(code: u32) -> !;
    pub fn FindClose(search: u64) -> i32;
    pub fn FindFirstFileW(path: *const u16, data: *mut FindData) -> u64;
    pub fn FindNextFileW(search: u64, data: *mut FindData) -> i32;
    pub fn FlsAlloc(callback: extern "system" fn(u64)) -> u32;
    pub fn FlsGetValue(index: u32) -> u64;
    pub fn FlsSetValue(index: u32, value: u64) -> i32;
    pub fn FlushFileBuffers(file: u64) -> i32;
    pub fn GetCommandLineA() -> *const u8;
    pub fn GetCommandLineW() -> *const u16;
    pub fn GetCurrentDirectoryW(size: u32, buffer: *mut u16) -> u32;
    pub fn GetCurrentProcess() -> u64;
    pub fn GetCurrentProcessId() -> u32;
    pub fn GetEnvironmentStringsW() -> *mut u16;
    pub fn GetExitCodeProcess(process: u64, code: *mut u32) -> i32;
    pub fn GetFileAttributesW(path: *const u16) -> u32;
    pub fn GetFileInformationByHandle(file: u64, information: *mut FileInformation) -> i32;
    pub fn GetFileType(file: u64) -> u32;
    pub fn GetFullPathNameW(p: *const u16, size: u32, buffer: *mut u16, part: *mut u64) -> u32;
    pub fn GetLastError() -> u32;
    pub fn GetModuleFileNameW(module: u64, buffer: *mut u16, size: u32) -> u32;
    pub fn GetStdHandle(which: u32) -> u64;
    pub fn GetSystemTimeAsFileTime(time: *mut i64);
    pub fn GetTempPathW(size: u32, buffer: *mut u16) -> u32;
    pub fn GetTimeZoneInformation(zone: *mut comun::zone::ZoneInformation) -> u32;
    pub fn HeapSize(heap: u64, flags: u32, block: *const u8) -> usize;
    pub fn InitializeCriticalSection(section: *mut CriticalSection);
    pub fn LeaveCriticalSection(section: *mut CriticalSection);
    pub fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        text: *const u8,
        size: i32,
        target: *mut u16,
        room: i32,
    ) -> i32;
    pub fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    pub fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    pub fn RemoveDirectoryW(path: *const u16) -> i32;
    pub fn ResumeThread(thread: u64) -> u32;
    pub fn RtlUnwindEx(
        frame: u64,
        target: u64,
        record: *mut ExceptionRecord,
        value: u64,
        context: *mut u8,
        history: u64,
    );
    pub fn SetCurrentDirectoryW(path: *const u16) -> i32;
    pub fn SetEndOfFile(file: u64) -> i32;
    pub fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    pub fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    pub fn SetFilePointerEx(file: u64, distance: i64, new: *mut i64, method: u32) -> i32;
    pub fn SetFileTime(file: u64, created: u64, accessed: *const i64, written: *const i64) -> i32;
    pub fn SetStdHandle(which: u32, handle: u64) -> i32;
    pub fn Sleep(ms: u32);
    pub fn WaitForSingleObject(object: u64, ms: u32) -> u32;
    pub fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        text: *const u16,
        size: i32,
        target: *mut u8,
        room: i32,
        default: u64,
        used_default: u64,
    ) -> i32;
    pub fn WriteConsoleW(handle: u64, text: *const u16, n: u32, done: *mut u32, zero: u64) -> i32;
    pub fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64)
    -> i32;
}

/// Windows text (paths, environment, commands) from a byte text.
pub fn widen(text: &[u8]) -> Vec<u16> {
    let size = text.len() as i32;
    if size == 0 {
        return Vec::new();
    }
    let mut result = alloc::vec![0; text.len()];
    // SAFETY: each byte gives at most one unit.
    let count =
        unsafe { MultiByteToWideChar(CP_ACP, 0, text.as_ptr(), size, result.as_mut_ptr(), size) };
    result.truncate(count.max(0) as usize);
    result
}

pub fn narrow(text: &[u16]) -> Vec<u8> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut result = alloc::vec![0; text.len() * 3];
    let (size, room) = (text.len() as i32, result.len() as i32);
    // SAFETY: each unit gives at most three bytes.
    let count = unsafe {
        WideCharToMultiByte(
            CP_ACP,
            0,
            text.as_ptr(),
            size,
            result.as_mut_ptr(),
            room,
            0,
            0,
        )
    };
    result.truncate(count.max(0) as usize);
    result
}

/// Text unit that can be converted to the Windows one and back.
pub trait Text: Unit {
    fn to_wide(text: &[Self]) -> Vec<u16>;
    fn from_wide(text: &[u16]) -> Vec<Self>;
}

impl Text for u8 {
    fn to_wide(text: &[u8]) -> Vec<u16> {
        widen(text)
    }

    fn from_wide(text: &[u16]) -> Vec<u8> {
        narrow(text)
    }
}

impl Text for u16 {
    fn to_wide(text: &[u16]) -> Vec<u16> {
        text.to_vec()
    }

    fn from_wide(text: &[u16]) -> Vec<u16> {
        text.to_vec()
    }
}

/// Windows text with the final null.
pub unsafe fn path<T: Text>(text: *const T) -> Vec<u16> {
    let mut result = T::to_wide(unsafe { slice(text) });
    result.push(0);
    result
}

/// Calls a Windows function that writes a text and returns its size.
pub fn read_text(mut call: impl FnMut(u32, *mut u16) -> u32) -> Vec<u16> {
    let mut buffer = alloc::vec![0; 260];
    loop {
        let count = call(buffer.len() as u32, buffer.as_mut_ptr()) as usize;
        if count < buffer.len() {
            buffer.truncate(count);
            return buffer;
        }
        buffer.resize(count.max(buffer.len() * 2), 0);
    }
}
