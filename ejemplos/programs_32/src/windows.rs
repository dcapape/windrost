//! What it uses of Windows, as a 32-bit program sees it.

use core::ffi::{c_char, c_void};

pub type Handle = *mut c_void;
pub type Procedure = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

#[repr(C)]
#[derive(Default)]
pub struct SystemInfo {
    pub architecture: u16,
    pub reserved: u16,
    pub page: u32,
    pub lowest: u32,
    pub highest: u32,
    pub rest: [u32; 5],
}

/// `MEMORY_BASIC_INFORMATION`.
#[repr(C)]
#[derive(Default)]
pub struct Region {
    pub base: u32,
    pub allocation: u32,
    pub allowed: u32,
    pub size: u32,
    pub state: u32,
    pub protection: u32,
    pub kind: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct Overlapped {
    pub status: u32,
    pub count: u32,
    pub offset: [u32; 2],
    pub event: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct StartupInfo {
    pub size: u32,
    pub rest: [u32; 16],
}

#[repr(C)]
#[derive(Default)]
pub struct ProcessInformation {
    pub process: u32,
    pub thread: u32,
    pub ids: [u32; 2],
}

/// `EXCEPTION_RECORD`.
#[repr(C)]
pub struct Exception {
    pub code: u32,
    pub flags: u32,
    pub next: u32,
    pub address: u32,
    pub count: u32,
    pub values: [u32; 15],
}

#[repr(C)]
pub struct ExceptionPointers {
    pub record: *const Exception,
    pub context: *mut u32,
}

#[repr(C)]
pub struct WindowClass {
    pub size: u32,
    pub style: u32,
    pub procedure: Procedure,
    pub extra: [u32; 2],
    pub instance: Handle,
    pub images: [u32; 3],
    pub menu: u32,
    pub name: *const u16,
    pub small: u32,
}

/// `LVITEMW`.
#[repr(C)]
#[derive(Default)]
pub struct Item {
    pub mask: u32,
    pub index: i32,
    pub column: i32,
    pub state: [u32; 2],
    pub text: u32,
    pub room: i32,
    pub image: i32,
    pub value: i32,
    pub rest: [u32; 6],
}

const _: () = assert!(size_of::<Region>() == 28 && size_of::<StartupInfo>() == 68);
const _: () = assert!(size_of::<Exception>() == 80 && size_of::<Item>() == 60);
const _: () = assert!(size_of::<WindowClass>() == 48);

#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    pub fn ExitProcess(code: u32) -> !;
    pub fn GetStdHandle(which: i32) -> Handle;
    pub fn GetLastError() -> u32;
    pub fn GetCommandLineA() -> *const c_char;
    pub fn GetModuleHandleA(name: *const c_char) -> Handle;
    pub fn LoadLibraryA(name: *const c_char) -> Handle;
    pub fn GetProcAddress(module: Handle, name: *const c_char) -> Handle;
    pub fn GetCurrentProcess() -> Handle;
    pub fn GetCurrentThreadId() -> u32;
    pub fn IsWow64Process(process: Handle, result: *mut i32) -> i32;
    pub fn GetSystemInfo(target: *mut SystemInfo);
    pub fn VirtualQuery(address: *const c_void, target: *mut Region, size: u32) -> u32;
    pub fn VirtualAlloc(address: Handle, size: u32, kind: u32, protection: u32) -> Handle;
    pub fn CreateFileA(
        name: *const c_char,
        access: u32,
        share: u32,
        security: Handle,
        how: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    pub fn WriteFile(
        file: Handle,
        data: *const u8,
        size: u32,
        written: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    pub fn ReadFile(
        file: Handle,
        data: *mut u8,
        size: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    pub fn SetFilePointerEx(file: Handle, to: i64, now: *mut i64, from: u32) -> i32;
    pub fn GetFileSizeEx(file: Handle, size: *mut i64) -> i32;
    pub fn DeleteFileA(name: *const c_char) -> i32;
    pub fn CloseHandle(object: Handle) -> i32;
    pub fn CreateThread(
        security: Handle,
        stack: u32,
        start: unsafe extern "system" fn(Handle) -> u32,
        argument: Handle,
        flags: u32,
        id: *mut u32,
    ) -> Handle;
    pub fn WaitForSingleObject(object: Handle, ms: u32) -> u32;
    pub fn WaitForMultipleObjects(count: u32, all: *const Handle, every: i32, ms: u32) -> u32;
    pub fn GetExitCodeThread(thread: Handle, code: *mut u32) -> i32;
    pub fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    pub fn Sleep(ms: u32);
    pub fn TlsAlloc() -> u32;
    pub fn TlsSetValue(index: u32, value: Handle) -> i32;
    pub fn TlsGetValue(index: u32) -> Handle;
    pub fn InitializeCriticalSection(section: *mut [u32; 6]);
    pub fn EnterCriticalSection(section: *mut [u32; 6]);
    pub fn LeaveCriticalSection(section: *mut [u32; 6]);
    pub fn RaiseException(code: u32, flags: u32, count: u32, values: *const u32);
    pub fn AddVectoredExceptionHandler(
        first: u32,
        handler: unsafe extern "system" fn(*const ExceptionPointers) -> i32,
    ) -> Handle;
    pub fn RemoveVectoredExceptionHandler(handler: Handle) -> u32;
    pub fn CreateNamedPipeA(
        name: *const c_char,
        access: u32,
        mode: u32,
        instances: u32,
        out: u32,
        into: u32,
        ms: u32,
        security: Handle,
    ) -> Handle;
    pub fn CreateIoCompletionPort(file: Handle, port: Handle, key: usize, threads: u32) -> Handle;
    pub fn GetQueuedCompletionStatus(
        port: Handle,
        count: *mut u32,
        key: *mut usize,
        overlapped: *mut *mut Overlapped,
        ms: u32,
    ) -> i32;
    pub fn CreateProcessA(
        program: *const c_char,
        line: *mut u8,
        process: Handle,
        thread: Handle,
        inherits: i32,
        flags: u32,
        environment: Handle,
        folder: *const c_char,
        start: *const StartupInfo,
        result: *mut ProcessInformation,
    ) -> i32;
}

#[link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    pub fn RegisterClassExW(class: *const WindowClass) -> u16;
    pub fn CreateWindowExW(
        style_more: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        value: Handle,
    ) -> Handle;
    pub fn DefWindowProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn SendMessageW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn CallWindowProcW(
        procedure: isize,
        window: Handle,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
    pub fn SetWindowLongW(window: Handle, index: i32, value: isize) -> isize;
    pub fn GetWindowLongW(window: Handle, index: i32) -> isize;
    pub fn DestroyWindow(window: Handle) -> i32;
}

#[link(
    name = "comctl32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    pub fn InitCommonControls();
}

#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    pub fn sprintf(target: *mut u8, pattern: *const c_char, ...) -> i32;
    pub fn sscanf(text: *const c_char, pattern: *const c_char, ...) -> i32;
    pub fn qsort(
        list: *mut i32,
        count: u32,
        size: u32,
        compare: unsafe extern "C" fn(*const i32, *const i32) -> i32,
    );
    pub fn pow(base: f64, exponent: f64) -> f64;
    pub fn llabs(value: i64) -> i64;
}
