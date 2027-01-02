//! What is needed from the system.

use comun::nt::Status;
use comun::redirector::{MOST_DATA, Plain, Request, control};
use ordenes::line::{function, wide};
use ordenes::manager::{Answer, Parts, Reader};
use ordenes::who::Who;
use std::ffi::c_void;
use std::io::Error;
use std::ptr::{null, null_mut};
use std::slice;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetComputerNameW(name: *mut u16, size: *mut u32) -> i32;
    fn LocalFree(block: *mut c_void) -> *mut c_void;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlNtStatusToDosError(status: u32) -> u32;
}

pub fn last_error() -> u32 {
    Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

/// The same error for the programs.
pub fn error_of(status: Status) -> u32 {
    const NETWORK_NAME_GONE: u32 = 64;
    match status {
        // Without the network, which is what it is about here.
        Status::IO_TIMEOUT => NETWORK_NAME_GONE,
        // SAFETY: it only looks at the number.
        status => unsafe { RtlNtStatusToDosError(status.0) },
    }
}

pub fn computer_name() -> String {
    let mut name = [0; 64];
    let mut size = name.len() as u32;
    // SAFETY: the size is that of the text.
    match unsafe { GetComputerNameW(name.as_mut_ptr(), &mut size) } {
        0 => String::new(),
        _ => String::from_utf16_lossy(&name[..size as usize]),
    }
}

// --- What the kernel asks for ---

type Control = unsafe extern "system" fn(u32, u64, u64, u64, u64) -> Status;

/// `NtRedirectorControl`, which only windrost has.
#[derive(Clone, Copy)]
pub struct Kernel(Control);

impl Kernel {
    pub fn find() -> Option<Self> {
        let found = function(c"ntdll.dll", c"NtRedirectorControl")?;
        // SAFETY: it is of that type.
        Some(Self(unsafe {
            std::mem::transmute::<*const c_void, Control>(found)
        }))
    }

    /// Waits for the next request. `room` is always the same block.
    pub fn next(self, room: &mut Vec<u8>) -> Result<(Request, &[u8]), Status> {
        room.resize(size_of::<Request>() + MOST_DATA, 0);
        let mut needed = 0u64;
        let (at, size) = (room.as_mut_ptr() as u64, room.len() as u64);
        // SAFETY: the size is that of the block, and the pointers are valid during the call.
        unsafe { (self.0)(control::NEXT, at, size, (&raw mut needed) as u64, 0) }.ok()?;
        let (request, data) = Request::split(room).ok_or(Status::INVALID_PARAMETER)?;
        let data = data.get(..request.size as usize);
        Ok((request, data.ok_or(Status::INVALID_PARAMETER)?))
    }

    /// Fails if nobody is waiting for it any more.
    pub fn reply(self, number: u64, answer: Result<Vec<u8>, Status>) -> Result<(), Status> {
        let (status, data) = match answer {
            Ok(data) => (Status::SUCCESS, data),
            Err(status) => (status, Vec::new()),
        };
        let (at, size) = (data.as_ptr() as u64, data.len() as u64);
        // SAFETY: the size is that of the data.
        unsafe { (self.0)(control::REPLY, number, status.0 as u64, at, size) }
            .ok()
            .map(drop)
    }

    /// Gives a letter, or none, to what is `server\share`.
    pub fn attach(self, letter: Option<char>, root: u32, name: &str) -> Result<(), Status> {
        let name = wide(name);
        let size = (name.len() * 2) as u16;
        let text = comun::nt::UnicodeString {
            length: size - 2,
            maximum_length: size,
            buffer: name.as_ptr().cast_mut(),
        };
        let letter = letter.map_or(0, |letter| letter as u64);
        // SAFETY: the text lasts until the end of the call.
        unsafe {
            (self.0)(
                control::ATTACH,
                letter,
                root.into(),
                (&raw const text) as u64,
                0,
            )
        }
        .ok()
        .map(drop)
    }

    pub fn detach(self, letter: Option<char>, root: u32, force: bool) -> Result<(), Status> {
        let letter = letter.map_or(0, |letter| letter as u64);
        // SAFETY: there are no pointers.
        unsafe { (self.0)(control::DETACH, letter, root.into(), force.into(), 0) }
            .ok()
            .map(drop)
    }
}

// --- What the programs ask for ---

/// Whoever asks: its level is all that matters.
pub type Attend = fn(by: &Who, operation: u64, request: &mut Reader) -> Answer<Parts>;

type Give = unsafe extern "system" fn(*mut c_void, *const u8, usize);
type Serve =
    unsafe extern "system" fn(usize, u32, *const u16, *const u8, usize, Give, *mut c_void) -> u32;

static ATTEND: std::sync::OnceLock<Attend> = std::sync::OnceLock::new();

/// What `kernel32.dll` calls with each request, each one in its own thread.
unsafe extern "system" fn serve_one(
    process: usize,
    level: u32,
    _path: *const u16,
    request: *const u8,
    size: usize,
    give: Give,
    target: *mut c_void,
) -> u32 {
    const NOT_SUPPORTED: u32 = 50;
    // SAFETY: it is what `kernel32.dll` gives, and it lasts until this returns.
    let mut request = Reader(unsafe { slice::from_raw_parts(request, size) });
    let answer = request.number().and_then(|operation| {
        let attend = ATTEND.get().ok_or(NOT_SUPPORTED)?;
        attend(&Who::of_process(process, level), operation, &mut request)
    });
    match answer {
        Ok(Parts(answer)) => {
            // SAFETY: the same.
            unsafe { give(target, answer.as_ptr(), answer.len()) };
            0
        }
        Err(error) => error,
    }
}

/// Attends to the programs. There can only be one in each process.
pub fn serve(pipe: &'static str, attend: Attend) {
    if ATTEND.set(attend).is_err() {
        return;
    }
    let Some(start) = function(c"kernel32.dll", c"MiosServePipe") else {
        return;
    };
    let start = start as usize;
    std::thread::spawn(move || {
        let start = start as *const c_void;
        let name = wide(pipe);
        // SAFETY: it is of that type, and the name ends in a null.
        unsafe {
            let start: unsafe extern "system" fn(*const u16, Serve) = std::mem::transmute(start);
            start(name.as_ptr(), serve_one);
        }
    });
}

// --- Secrets ---

/// `DATA_BLOB`.
#[repr(C)]
struct Blob {
    size: u32,
    data: *mut u8,
}

type Protect = unsafe extern "system" fn(
    *const Blob,
    *const u16,
    *const Blob,
    *const c_void,
    *const c_void,
    u32,
    *mut Blob,
) -> i32;

/// Encrypts something with the key of the machine, or the other way round.
fn convert(name: &std::ffi::CStr, data: &[u8]) -> Answer<Vec<u8>> {
    const OF_MACHINE: u32 = 4;
    const PROCEDURE_NOT_FOUND: u32 = 127;
    let act = function(c"crypt32.dll", name).ok_or(PROCEDURE_NOT_FOUND)?;
    let given = Blob {
        size: data.len() as u32,
        data: data.as_ptr().cast_mut(),
    };
    let mut target = Blob {
        size: 0,
        data: null_mut(),
    };
    // SAFETY: both functions are of that type, and what they give is freed with `LocalFree`.
    unsafe {
        let act: Protect = std::mem::transmute(act);
        if act(
            &given,
            null(),
            null(),
            null(),
            null(),
            OF_MACHINE,
            &mut target,
        ) == 0
        {
            return Err(last_error());
        }
        let copy = slice::from_raw_parts(target.data, target.size as usize).to_vec();
        LocalFree(target.data.cast());
        Ok(copy)
    }
}

pub fn protect(data: &[u8]) -> Answer<Vec<u8>> {
    convert(c"CryptProtectData", data)
}

pub fn unprotect(data: &[u8]) -> Answer<Vec<u8>> {
    convert(c"CryptUnprotectData", data)
}

/// Only the system and the administrators can read a folder and what is inside it.
pub fn close_folder(path: &std::path::Path) -> Answer {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn SetFileSecurityW(name: *const u16, parts: u32, descriptor: *const u8) -> i32;
    }
    const RULES: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
    let name = wide(&path.to_string_lossy());
    let new = ordenes::descriptor::from_text(RULES).map_err(|_| last_error())?;
    // SAFETY: the name ends in a null and the descriptor is whole.
    match unsafe { SetFileSecurityW(name.as_ptr(), comun::access::LIST_PART, new.as_ptr()) } {
        0 => Err(last_error()),
        _ => Ok(()),
    }
}

// --- With less than what this program can do ---

type Handle = *mut c_void;

/// The credentials of whoever uses the computer without being an administrator.
#[derive(Clone, Copy)]
pub struct Lowered(usize);

/// They last as long as the program.
pub fn lowered() -> Answer<Lowered> {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn DuplicateTokenEx(
            token: Handle,
            access: u32,
            security: *const c_void,
            level: u32,
            kind: u32,
            copy: *mut Handle,
        ) -> i32;
        fn SetTokenInformation(token: Handle, class: u32, data: *const c_void, size: u32) -> i32;
    }
    const THIS_PROCESS: Handle = -1_isize as Handle;
    const DUPLICATE: u32 = 2;
    const EVERYTHING: u32 = 0xF_01FF;
    const IMPERSONATION: u32 = 2;
    const INTEGRITY: u32 = 25;
    /// `TOKEN_MANDATORY_LABEL`.
    #[repr(C)]
    struct Label {
        sid: *const u8,
        attributes: u32,
    }
    let sid = comun::access::level_sid(comun::nt::integrity::MEDIUM);
    let label = Label {
        sid: sid.as_ptr(),
        attributes: 0x20,
    };
    let (mut own, mut copy) = (null_mut(), null_mut());
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        if OpenProcessToken(THIS_PROCESS, DUPLICATE, &mut own) == 0
            || DuplicateTokenEx(
                own,
                EVERYTHING,
                null(),
                IMPERSONATION,
                IMPERSONATION,
                &mut copy,
            ) == 0
            || SetTokenInformation(
                copy,
                INTEGRITY,
                (&raw const label).cast(),
                size_of::<Label>() as u32,
            ) == 0
        {
            return Err(last_error());
        }
    }
    Ok(Lowered(copy as usize))
}

impl Lowered {
    /// From here on, this thread cannot do more than that.
    pub fn wear(self) {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn SetThreadToken(thread: *const Handle, token: Handle) -> i32;
        }
        // SAFETY: the handle is open for as long as the program lasts.
        if unsafe { SetThreadToken(null(), self.0 as Handle) } == 0 {
            // It would give others what only an administrator can read.
            std::process::abort();
        }
    }
}

/// `C:\folder` as it is, or an error if it is not one that can be shared.
pub fn own_folder(path: &str) -> Answer<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const NO_FOLDER: u32 = 2116;
    const REMOTE: u32 = 4;
    let path = std::path::absolute(path).map_err(|_| NO_FOLDER)?;
    let text = path.to_string_lossy().into_owned();
    let has_letter = text.as_bytes().get(1..3) == Some(br":\");
    // SAFETY: the text ends in a null.
    if !has_letter || unsafe { GetDriveTypeW(wide(&text[..3]).as_ptr()) } == REMOTE {
        return Err(NO_FOLDER);
    }
    match std::fs::metadata(&path) {
        Ok(data) if data.is_dir() => Ok(text),
        _ => Err(NO_FOLDER),
    }
}
