//! What is needed from the system.

use ordenes::line::wide;
use ordenes::manager::Answer;
use std::ffi::c_void;
use std::io::Error;
use std::ptr::{null, null_mut};
use std::time::Duration;

type Handle = *mut c_void;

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

/// `TOKEN_MANDATORY_LABEL`.
#[repr(C)]
struct Label {
    sid: *const u8,
    attributes: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: Handle) -> i32;
    fn ExpandEnvironmentStringsW(text: *const u16, target: *mut u16, size: u32) -> u32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn GetProcessId(process: Handle) -> u32;
    fn ResumeThread(thread: Handle) -> u32;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
    fn WaitForSingleObject(object: Handle, ms: u32) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CreateProcessAsUserW(
        token: Handle,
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
    fn DuplicateTokenEx(
        token: Handle,
        access: u32,
        security: *const c_void,
        level: u32,
        kind: u32,
        copy: *mut Handle,
    ) -> i32;
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn CheckTokenCapability(token: Handle, capability: *const u8, has_it: *mut i32) -> i32;
    fn SetTokenInformation(token: Handle, class: u32, data: *const c_void, size: u32) -> i32;
}

struct Owned(Handle);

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

fn check(done: i32) -> Answer {
    match done {
        0 => Err(Error::last_os_error().raw_os_error().unwrap_or(0) as u32),
        _ => Ok(()),
    }
}

/// The credentials of this program, with less.
fn lowered(level: u32) -> Answer<Owned> {
    const THIS_PROCESS: Handle = -1_isize as Handle;
    const DUPLICATE: u32 = 2;
    const EVERYTHING: u32 = 0xF_01FF;
    const IMPERSONATION: u32 = 2;
    const PRIMARY: u32 = 1;
    const INTEGRITY: u32 = 25;
    let mut sid = [1, 1, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0];
    sid[8..].copy_from_slice(&level.to_le_bytes());
    // SAFETY: the pointers are valid during the calls, and each handle is closed when dropped.
    unsafe {
        let (mut own, mut copy) = (null_mut(), null_mut());
        check(OpenProcessToken(THIS_PROCESS, DUPLICATE, &mut own))?;
        let own = Owned(own);
        check(DuplicateTokenEx(
            own.0,
            EVERYTHING,
            null(),
            IMPERSONATION,
            PRIMARY,
            &mut copy,
        ))?;
        let copy = Owned(copy);
        let label = Label {
            sid: sid.as_ptr(),
            attributes: 0x20,
        };
        let size = size_of::<Label>() as u32;
        check(SetTokenInformation(
            copy.0,
            INTEGRITY,
            (&raw const label).cast(),
            size,
        ))?;
        Ok(copy)
    }
}

/// The credentials of whoever has signed in, with that level if they can have it.
fn of_session(level: u32) -> Answer<Owned> {
    const PROCEDURE_NOT_FOUND: u32 = 127;
    let get = ordenes::line::function(c"kernel32.dll", c"MiosSessionToken");
    let get = get.ok_or(PROCEDURE_NOT_FOUND)?;
    // SAFETY: it is of that type.
    let token = unsafe {
        let get: extern "system" fn(u32) -> u64 = std::mem::transmute(get);
        get(level)
    };
    check((token != 0) as i32)?;
    Ok(Owned(token as Handle))
}

/// Those with which a program of someone else starts.
struct Variables(*mut u16);

#[link(name = "userenv")]
unsafe extern "system" {
    fn CreateEnvironmentBlock(target: *mut *mut u16, token: Handle, inherit: i32) -> i32;
    fn DestroyEnvironmentBlock(block: *mut u16) -> i32;
}

impl Variables {
    fn of(token: &Owned) -> Answer<Self> {
        let mut block = null_mut();
        // SAFETY: the pointer is valid during the call.
        check(unsafe { CreateEnvironmentBlock(&mut block, token.0, 0) })?;
        Ok(Self(block))
    }
}

impl Drop for Variables {
    fn drop(&mut self) {
        // SAFETY: it belongs to this object.
        unsafe { DestroyEnvironmentBlock(self.0) };
    }
}

/// A program that has been opened from here.
pub struct Process {
    handle: Owned,
    /// Its first thread, until it is let go.
    thread: Owned,
    pub id: u32,
}

/// What its window is like, if it has one.
#[derive(Clone, Copy, PartialEq)]
pub enum Console {
    None,
    New,
}

impl Process {
    /// Opens a command line with that level. It does nothing until `go`.
    pub fn open(line: &str, folder: Option<&str>, level: u32, console: Console) -> Answer<Self> {
        Self::open_as(None, line, folder, level, console)
    }

    /// As a user, who has to be the one that has signed in.
    pub fn open_as(
        user: Option<&[u8]>,
        line: &str,
        folder: Option<&str>,
        level: u32,
        console: Console,
    ) -> Answer<Self> {
        const SUSPENDED: u32 = 4;
        const NEW_CONSOLE: u32 = 0x10;
        const NO_WINDOW: u32 = 0x800_0000;
        const UNICODE_VARIABLES: u32 = 0x400;
        // This program is of the one that windrost comes with, and has its variables.
        let other = user.filter(|user| *user != comun::access::USER);
        let token = match other {
            Some(_) => of_session(level)?,
            None => lowered(level)?,
        };
        let variables = other.map(|_| Variables::of(&token)).transpose()?;
        let mut line = wide(line);
        let folder = folder.map(wide);
        let mut startup = Startup([0; 13]);
        startup.0[0] = size_of::<Startup>() as u64;
        let mut created = Created {
            process: null_mut(),
            thread: null_mut(),
            process_id: 0,
            thread_id: 0,
        };
        let console = match console {
            Console::None => NO_WINDOW,
            Console::New => NEW_CONSOLE,
        };
        // SAFETY: the pointers are valid during the call, and the handles are closed when dropped.
        unsafe {
            check(CreateProcessAsUserW(
                token.0,
                null(),
                line.as_mut_ptr(),
                null(),
                null(),
                0,
                SUSPENDED | console | UNICODE_VARIABLES,
                variables.as_ref().map_or(null(), |own| own.0.cast()),
                folder.as_ref().map_or(null(), |folder| folder.as_ptr()),
                &startup,
                &mut created,
            ))?;
        }
        Ok(Self {
            handle: Owned(created.process),
            thread: Owned(created.thread),
            id: created.process_id,
        })
    }

    pub fn go(&self) {
        // SAFETY: the handle is its own.
        unsafe { ResumeThread(self.thread.0) };
    }

    /// Whether it has ended before that time, or whenever it does.
    pub fn wait(&self, limit: Option<Duration>) -> bool {
        const FOREVER: u32 = u32::MAX;
        let ms = limit.map_or(FOREVER, |limit| {
            (limit.as_millis() as u64).min(FOREVER as u64 - 1) as u32
        });
        // SAFETY: the handle is its own.
        unsafe { WaitForSingleObject(self.handle.0, ms) == 0 }
    }

    pub fn code(&self) -> u32 {
        let mut code = 0;
        // SAFETY: the pointer is valid during the call.
        unsafe { GetExitCodeProcess(self.handle.0, &mut code) };
        code
    }

    pub fn kill(&self, code: u32) {
        // SAFETY: the handle is its own.
        unsafe { TerminateProcess(self.handle.0, code) };
    }
}

/// The number of a process that somebody else has open.
pub fn id_of(process: usize) -> u32 {
    // SAFETY: it fails if it is not a process.
    unsafe { GetProcessId(process as Handle) }
}

/// Whose a program is, if it has not ended.
pub fn who_of(id: u32, level: u32) -> Option<ordenes::who::Who> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
    }
    const QUERY_LIMITED: u32 = 0x1000;
    // SAFETY: it only takes numbers.
    let process = unsafe { OpenProcess(QUERY_LIMITED, 0, id) };
    if process.is_null() {
        return None;
    }
    let process = Owned(process);
    let who = ordenes::who::Who::of_process(process.0 as usize, level);
    ordenes::who::is_account(&who.user).then_some(who)
}

/// Whether a process that somebody else has open has any of those capabilities. One that is not
/// confined has them all.
pub fn has_any(process: usize, capabilities: &[&[u8]]) -> bool {
    const QUERY: u32 = 8;
    let mut token = std::ptr::null_mut();
    // SAFETY: the pointers are valid during each call, and the capabilities are identifiers.
    unsafe {
        if OpenProcessToken(process as Handle, QUERY, &mut token) == 0 {
            return false;
        }
        let token = Owned(token);
        capabilities.iter().any(|one| {
            let mut has_it = 0;
            CheckTokenCapability(token.0, one.as_ptr(), &mut has_it) != 0 && has_it != 0
        })
    }
}

/// With the variables of this program, which are those of the system.
pub fn expand(text: &str) -> String {
    let text = wide(text);
    let mut target = vec![0; 32768];
    // SAFETY: the size is that of the target.
    let size = unsafe {
        ExpandEnvironmentStringsW(text.as_ptr(), target.as_mut_ptr(), target.len() as u32)
    };
    target.truncate((size as usize).saturating_sub(1));
    String::from_utf16_lossy(&target)
}

/// Who can read a file, besides the system and the administrators.
#[derive(Clone, Copy, PartialEq)]
pub enum Readers<'a> {
    /// What its folder gives.
    All,
    Only(&'a [u8]),
    Nobody,
}

pub fn protect_file(path: &std::path::Path, who: Readers) -> std::io::Result<()> {
    use comun::access::{LIST_PART, PROTECTED};
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn GetFileSecurityW(
            name: *const u16,
            parts: u32,
            target: *mut u8,
            size: u32,
            needed: *mut u32,
        ) -> i32;
        fn SetFileSecurityW(name: *const u16, parts: u32, descriptor: *const u8) -> i32;
    }
    let name = wide(&path.to_string_lossy());
    let (mut data, mut needed) = (vec![0u8; 0x1_0000], 0);
    // SAFETY: the name ends in a null and the size is that of the data.
    unsafe {
        let size = data.len() as u32;
        if GetFileSecurityW(
            name.as_ptr(),
            LIST_PART,
            data.as_mut_ptr(),
            size,
            &mut needed,
        ) == 0
        {
            return Err(Error::last_os_error());
        }
    }
    let was_closed = u16::from_le_bytes([data[2], data[3]]) & PROTECTED != 0;
    if !was_closed && who == Readers::All {
        return Ok(());
    }
    const CLOSED: &str = "D:P(A;;FA;;;SY)(A;;FA;;;BA)";
    let rules = match who {
        Readers::All => "D:AI".into(),
        Readers::Nobody => CLOSED.into(),
        Readers::Only(user) => format!("{CLOSED}(A;;FR;;;{})", ordenes::who::sid_text(user)),
    };
    let new = ordenes::descriptor::from_text(&rules)?;
    // SAFETY: the name ends in a null and the descriptor is whole.
    match unsafe { SetFileSecurityW(name.as_ptr(), LIST_PART, new.as_ptr()) } {
        0 => Err(Error::last_os_error()),
        _ => Ok(()),
    }
}
