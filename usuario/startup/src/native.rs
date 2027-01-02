//! What is needed from the system.

use comun::nt::{Status, integrity, process, token};
use ordenes::line::{function, wide};
use std::ffi::c_void;
use std::io::{Error, Result};
use std::ptr::{null, null_mut};

pub type Handle = *mut c_void;

/// `UNICODE_STRING`.
#[repr(C)]
pub struct Text {
    length: u16,
    room: u16,
    units: *const u16,
}

impl Text {
    pub fn of(units: &[u16]) -> Self {
        let size = units.len() as u16 * 2;
        Self {
            length: size,
            room: size,
            units: units.as_ptr(),
        }
    }
}

/// `OBJECT_ATTRIBUTES`.
#[repr(C)]
struct Attributes {
    length: u32,
    root: Handle,
    name: *const Text,
    attributes: u32,
    security: *const c_void,
    quality: *const c_void,
}

/// `STARTUPINFOW`: only its size and its desktop are given, which is the usual one.
#[repr(C)]
struct Startup([u64; 13]);

#[repr(C)]
struct Created {
    process: Handle,
    thread: Handle,
    process_id: u32,
    thread_id: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        process_security: *const c_void,
        thread_security: *const c_void,
        inherit: i32,
        flags: u32,
        environment: *const c_void,
        folder: *const u16,
        startup: *const Startup,
        created: *mut Created,
    ) -> i32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
    fn ResumeThread(thread: Handle) -> u32;
    fn SetConsoleCtrlHandler(handler: unsafe extern "system" fn(u32) -> i32, add: i32) -> i32;
    fn WaitForMultipleObjects(count: u32, objects: *const Handle, all: i32, ms: u32) -> u32;
    fn WaitForSingleObject(object: Handle, ms: u32) -> u32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreatePagingFile(
        path: *const Text,
        smallest: *const i64,
        largest: *const i64,
        priority: u32,
    ) -> Status;
    fn NtCreateSymbolicLinkObject(
        link: *mut Handle,
        access: u32,
        attributes: *const Attributes,
        target: *const Text,
    ) -> Status;
    fn NtQueryInformationProcess(
        process: Handle,
        class: u32,
        data: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> Status;
    fn NtSetInformationProcess(
        process: Handle,
        class: u32,
        data: *const c_void,
        size: u32,
    ) -> Status;
    fn RtlNtStatusToDosError(status: Status) -> u32;
}

pub const THIS_PROCESS: Handle = -1_isize as Handle;

pub fn finish(status: Status) -> Result<()> {
    match status.is_success() {
        true => Ok(()),
        // SAFETY: it only looks at the number.
        false => Err(Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        )),
    }
}

fn done(result: i32) -> Result<()> {
    match result {
        0 => Err(Error::last_os_error()),
        _ => Ok(()),
    }
}

pub struct Owned(pub Handle);

// SAFETY: a handle can be used from any thread.
unsafe impl Send for Owned {}
// SAFETY: the same.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: it belongs to this object.
        unsafe { CloseHandle(self.0) };
    }
}

fn token_control(operation: u32, object: u64, a: u64, b: u64) -> Result<()> {
    type Control = unsafe extern "system" fn(u32, u64, u64, u64) -> Status;
    let control = function(c"ntdll.dll", c"NtTokenControl").ok_or(std::io::ErrorKind::NotFound)?;
    // SAFETY: it is of that type, and whoever calls says what each operation needs.
    finish(unsafe { std::mem::transmute::<_, Control>(control)(operation, object, a, b) })
}

/// Tells the kernel how turning on goes: one of `comun::nt::boot`.
pub fn say(what: u32, value: u32) {
    if let Err(error) = token_control(token::BOOT, what as u64, value as u64, 0) {
        println!("boot: {error}");
    }
}

/// The desktop is nobody's until someone signs in.
pub fn nobody_in() {
    _ = token_control(token::SET_SESSION, 0, 0, 0);
}

/// Does something with the rights of an administrator, which are fewer than those of the system:
/// what the registry asks for has been written by one of them, who cannot get more out of it.
pub fn as_administrator<T>(act: impl FnOnce() -> T) -> Result<T> {
    const THIS_THREAD: u64 = -2_i64 as u64;
    const EVERYTHING: u64 = 0xF_01FF;
    let mut copy = 0_u64;
    let place = &raw mut copy as u64;
    token_control(token::DUPLICATE, token::OF_PROCESS, EVERYTHING, place)?;
    let copy = Owned(copy as Handle);
    token_control(token::SET_LEVEL, copy.0 as u64, integrity::HIGH as u64, 0)?;
    token_control(token::SET_THREAD, THIS_THREAD, copy.0 as u64, 0)?;
    let result = act();
    stop_impersonating();
    Ok(result)
}

/// This thread is the system again. If it cannot be, it must not go on.
pub fn stop_impersonating() {
    const THIS_THREAD: u64 = -2_i64 as u64;
    if token_control(token::SET_THREAD, THIS_THREAD, 0, 0).is_err() {
        std::process::abort();
    }
}

fn set<T>(process: Handle, class: u32, value: &T) -> Result<()> {
    let (data, size) = (std::ptr::from_ref(value).cast(), size_of::<T>() as u32);
    // SAFETY: the pointer is valid during the call, and the size is its own.
    finish(unsafe { NtSetInformationProcess(process, class, data, size) })
}

/// The computer cannot go on without that program.
pub fn set_critical(process: Handle) -> Result<()> {
    set(process, process::BREAK_ON_TERMINATION, &1_u32)
}

pub fn set_shutdown(process: Handle, order: [u32; 2]) -> Result<()> {
    set(process, process::SHUTDOWN, &order)
}

/// What is pressed in the console is for whoever uses it, and not for this program, which also stays
/// until the end when the computer is turned off.
pub fn ignore_console() {
    unsafe extern "system" fn ignore(_event: u32) -> i32 {
        1
    }
    // SAFETY: the function lasts as long as the program.
    unsafe { SetConsoleCtrlHandler(ignore, 1) };
}

/// A program of the system that has been opened from here.
pub struct Program {
    pub handle: Owned,
}

/// The level of whoever this thread is acting as.
pub fn level_of_thread() -> Result<u32> {
    let mut level = 0_u32;
    token_control(token::GET_LEVEL, token::OF_THREAD, &raw mut level as u64, 0)?;
    Ok(level)
}

/// Whether whoever this thread is acting as has that privilege, and has turned it on.
pub fn has_privilege(which: u32) -> bool {
    let mut both = [0_u64; 2];
    let done = token_control(token::PRIVILEGES, token::OF_THREAD, &raw mut both as u64, 0);
    done.is_ok() && both[1] >> which & 1 != 0
}

/// Opens the program with that number.
pub fn open_process(id: u32) -> Result<Owned> {
    const SET_INFORMATION: u32 = 0x200;
    const QUERY_LIMITED: u32 = 0x1000;
    // SAFETY: it has no requirements.
    let process = unsafe { OpenProcess(SET_INFORMATION | QUERY_LIMITED, 0, id) };
    match process.is_null() {
        true => Err(Error::last_os_error()),
        false => Ok(Owned(process)),
    }
}

/// When that program is told that the computer is being turned off.
pub fn shutdown_of(process: Handle) -> Result<[u32; 2]> {
    let mut order = [0_u32; 2];
    let size = size_of_val(&order) as u32;
    let place = (&raw mut order).cast();
    // SAFETY: there is room for that much.
    finish(unsafe {
        NtQueryInformationProcess(process, process::SHUTDOWN, place, size, null_mut())
    })?;
    Ok(order)
}

/// Signs out, restarts or turns the computer off, asking its programs: the options are those of
/// `ExitWindowsEx`.
pub fn end(options: u32) -> Result<()> {
    #[link(name = "user32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn ExitWindowsEx(options: u32, reason: u32) -> i32;
    }
    // SAFETY: it has no requirements.
    done(unsafe { ExitWindowsEx(options, 0) })
}

/// What a program of the system is opened with.
#[derive(Clone, Copy)]
pub struct Opening {
    pub session: u32,
    pub is_critical: bool,
    /// It uses the console of the kernel. Without this, it has none.
    pub has_console: bool,
}

impl Program {
    /// Opens one of `System32`, with the same rights as this one.
    pub fn open(name: &str, arguments: &str, how: Opening) -> Result<Self> {
        const SUSPENDED: u32 = 4;
        const NO_WINDOW: u32 = 0x800_0000;
        let path = format!(r"C:\Windows\System32\{name}");
        let mut line = wide(format!("\"{path}\" {arguments}").trim_end());
        let (path, folder) = (wide(&path), wide(r"C:\Windows\System32"));
        let mut startup = Startup([0; 13]);
        startup.0[0] = size_of::<Startup>() as u64;
        let mut created = Created {
            process: null_mut(),
            thread: null_mut(),
            process_id: 0,
            thread_id: 0,
        };
        let console = if how.has_console { 0 } else { NO_WINDOW };
        // SAFETY: the texts end in a null, and everything lasts until the end of the call.
        unsafe {
            done(CreateProcessW(
                path.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                SUSPENDED | console,
                null(),
                folder.as_ptr(),
                &startup,
                &mut created,
            ))?;
        }
        let (handle, thread) = (Owned(created.process), Owned(created.thread));
        set(handle.0, process::SESSION, &how.session)?;
        if how.is_critical {
            set_critical(handle.0)?;
        }
        // SAFETY: the handle is its own.
        unsafe { ResumeThread(thread.0) };
        Ok(Self { handle })
    }

    /// Waits until it ends, or that long.
    pub fn wait(&self, ms: u32) -> bool {
        // SAFETY: the handle is its own.
        unsafe { WaitForSingleObject(self.handle.0, ms) == 0 }
    }

    pub fn code(&self) -> u32 {
        let mut code = 0;
        // SAFETY: the pointer is valid during the call.
        unsafe { GetExitCodeProcess(self.handle.0, &mut code) };
        code
    }
}

/// Waits until one of them ends, and says which.
pub fn first_to_end(programs: &[&Program]) -> usize {
    const FOREVER: u32 = u32::MAX;
    let handles: Vec<Handle> = programs.iter().map(|one| one.handle.0).collect();
    // SAFETY: there are as many as it is told.
    let which =
        unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, FOREVER) };
    which as usize
}

/// Gives a name of `\GLOBAL??` to something else. It lasts as long as the handle. They are kept in
/// capital letters, which is how the kernel looks for them.
pub fn link(name: &str, target: &str) -> Result<Owned> {
    const EVERYTHING: u32 = 0xF_0001;
    const ANY_CASE: u32 = 0x40;
    let path: Vec<u16> = format!(r"\GLOBAL??\{}", name.to_ascii_uppercase())
        .encode_utf16()
        .collect();
    let target: Vec<u16> = target.encode_utf16().collect();
    let (path, target) = (Text::of(&path), Text::of(&target));
    let attributes = Attributes {
        length: size_of::<Attributes>() as u32,
        root: null_mut(),
        name: &path,
        attributes: ANY_CASE,
        security: null(),
        quality: null(),
    };
    let mut new = null_mut();
    // SAFETY: everything lasts until the end of the call.
    finish(unsafe { NtCreateSymbolicLinkObject(&mut new, EVERYTHING, &attributes, &target) })?;
    Ok(Owned(new))
}

/// The sizes, in megabytes.
pub fn create_page_file(path: &str, smallest: i64, largest: i64) -> Result<()> {
    let path: Vec<u16> = format!(r"\??\{path}").encode_utf16().collect();
    let sizes = [smallest, largest].map(|size| size << 20);
    // SAFETY: everything lasts until the end of the call.
    finish(unsafe { NtCreatePagingFile(&Text::of(&path), &sizes[0], &sizes[1], 0) })
}
