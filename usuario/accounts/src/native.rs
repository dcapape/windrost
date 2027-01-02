//! What is needed from the system.

use accounts::{Answer, Parts, Reader, error};
use comun::nt::{CURRENT_PROCESS, Status, token};
use ordenes::line::{function, wide};
use std::ffi::c_void;
use std::io::Error;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::slice;
use std::sync::OnceLock;

type Handle = *mut c_void;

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
    fn DuplicateHandle(
        from: Handle,
        handle: Handle,
        to: Handle,
        copy: *mut Handle,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    fn GetComputerNameW(name: *mut u16, size: *mut u32) -> i32;
    fn LocalFree(block: *mut c_void) -> *mut c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertSidToStringSidW(sid: *const u8, text: *mut *mut u16) -> i32;
    fn CreateProcessAsUserW(
        token: Handle,
        program: *const u16,
        line: *mut u16,
        process_security: *const c_void,
        thread_security: *const c_void,
        inherit: i32,
        flags: u32,
        environment: *const u16,
        folder: *const u16,
        startup: *const Startup,
        created: *mut Created,
    ) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        target: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn ImpersonateLoggedOnUser(token: Handle) -> i32;
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn RevertToSelf() -> i32;
    fn SetFileSecurityW(name: *const u16, parts: u32, descriptor: *const u8) -> i32;
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(algorithm: Handle, target: *mut u8, size: u32, flags: u32) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlNtStatusToDosError(status: u32) -> u32;
}

fn last_error() -> u32 {
    Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

fn done(result: i32) -> Answer {
    match result {
        0 => Err(last_error()),
        _ => Ok(()),
    }
}

/// It is closed when it is dropped.
pub struct Owned(Handle);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: it belongs to this object.
        unsafe { CloseHandle(self.0) };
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

/// What nobody can guess. Without it there are no passwords.
pub fn random<const SIZE: usize>() -> Answer<[u8; SIZE]> {
    const OF_SYSTEM: u32 = 2;
    const GEN_FAILURE: u32 = 31;
    let mut data = [0; SIZE];
    // SAFETY: the size is that of the block.
    let status = unsafe { BCryptGenRandom(null_mut(), data.as_mut_ptr(), SIZE as u32, OF_SYSTEM) };
    match status {
        0 => Ok(data),
        _ => Err(GEN_FAILURE),
    }
}

/// An identifier as it is written: `S-1-5-21-0-0-0-1000`.
pub fn text_of(sid: &[u8]) -> Answer<String> {
    let mut text = null_mut();
    // SAFETY: the identifier is whole, and the text, which ends in a null, is freed here.
    unsafe {
        done(ConvertSidToStringSidW(sid.as_ptr(), &mut text))?;
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        let copy = String::from_utf16_lossy(slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(copy)
    }
}

/// Changes those parts of the security of a file.
pub fn set_security(path: &Path, parts: u32, descriptor: &str) -> Answer {
    let name = wide(&path.to_string_lossy());
    let new = ordenes::descriptor::from_text(descriptor).map_err(|_| last_error())?;
    // SAFETY: the name ends in a null and the descriptor is whole.
    done(unsafe { SetFileSecurityW(name.as_ptr(), parts, new.as_ptr()) })
}

// --- Credentials and programs ---

/// Those of an account, with the groups one after another.
pub fn token(user: &[u8], groups: &[u8], level: u32, rights: u64) -> Answer<Owned> {
    let wanted = token::Account {
        user: user.as_ptr() as u64,
        groups: groups.as_ptr() as u64,
        groups_size: groups.len() as u32,
        level,
        rights,
    };
    let mut new: Handle = null_mut();
    let place = &raw mut new as u64;
    control(token::CREATE, &raw const wanted as u64, 0, place)?;
    Ok(Owned(new))
}

/// Something about credentials. What the numbers are, which may be pointers that last until the end
/// of the call, is said by each operation.
fn control(operation: u32, object: u64, a: u64, b: u64) -> Answer {
    const PROCEDURE_NOT_FOUND: u32 = 127;
    type Control = unsafe extern "system" fn(u32, u64, u64, u64) -> Status;
    let control = function(c"ntdll.dll", c"NtTokenControl").ok_or(PROCEDURE_NOT_FOUND)?;
    // SAFETY: it is of that type, and whoever calls gives what the operation needs.
    let status = unsafe { std::mem::transmute::<_, Control>(control)(operation, object, a, b) };
    match status.ok() {
        Ok(_) => Ok(()),
        // SAFETY: it only looks at the number.
        Err(status) => Err(unsafe { RtlNtStatusToDosError(status.0) }),
    }
}

/// Whether some credentials of that session are still open.
pub fn is_open(logon: u64) -> bool {
    let mut is_open = 0_u32;
    _ = control(token::IS_OPEN, logon, &raw mut is_open as u64, 0);
    is_open != 0
}

/// The number of the session of some credentials (`TOKEN_STATISTICS`).
pub fn logon_of(token: &Owned) -> Answer<u64> {
    const STATISTICS: u32 = 10;
    let (mut data, mut needed) = ([0_u64; 7], 0);
    // SAFETY: the size is that of the block.
    done(unsafe {
        let (place, size) = (data.as_mut_ptr().cast(), size_of_val(&data) as u32);
        GetTokenInformation(token.0, STATISTICS, place, size, &mut needed)
    })?;
    Ok(data[1])
}

/// `STARTUPINFOW`.
#[repr(C)]
struct Startup {
    size: u32,
    texts: [usize; 3],
    place: [u32; 7],
    flags: u32,
    show: u16,
    more_size: u16,
    more: usize,
    handles: [usize; 3],
}

/// A program that has just been opened.
pub struct Opened {
    pub process: Owned,
    pub thread: Owned,
    pub process_id: u32,
    pub thread_id: u32,
}

/// Opens a program with those credentials: itself, its line and its folder. It gets nothing from this
/// one, and it has to be able to read it itself.
pub fn open(
    token: &Owned,
    [program, line, folder]: [&str; 3],
    environment: &[u16],
    options: u32,
    show: u16,
) -> Answer<Opened> {
    const SUSPENDED: u32 = 4;
    const NEW_CONSOLE: u32 = 0x10;
    const NEW_GROUP: u32 = 0x200;
    const UNICODE: u32 = 0x400;
    const NO_WINDOW: u32 = 0x800_0000;
    const USE_SHOW: u32 = 1;
    /// Those that change nothing in whose it is or in what it has.
    const KEPT: u32 = SUSPENDED | NEW_GROUP | NO_WINDOW;
    // The console of another user is not for it.
    let console = if options & NO_WINDOW == 0 {
        NEW_CONSOLE
    } else {
        0
    };
    let (program_text, mut line, folder) = (wide(program), wide(line), wide(folder));
    let program = match program {
        "" => null(),
        _ => program_text.as_ptr(),
    };
    let startup = Startup {
        size: size_of::<Startup>() as u32,
        texts: [0; 3],
        place: [0; 7],
        flags: USE_SHOW,
        show,
        more_size: 0,
        more: 0,
        handles: [0; 3],
    };
    let mut new = Created {
        process: null_mut(),
        thread: null_mut(),
        process_id: 0,
        thread_id: 0,
    };
    // SAFETY: the texts end in a null, the variables in two, and everything lasts until the end.
    let result = unsafe {
        done(ImpersonateLoggedOnUser(token.0))?;
        let result = done(CreateProcessAsUserW(
            token.0,
            program,
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            options & KEPT | console | UNICODE,
            environment.as_ptr(),
            folder.as_ptr(),
            &startup,
            &mut new,
        ));
        if RevertToSelf() == 0 {
            // This thread would go on as another one.
            std::process::abort();
        }
        result
    };
    result?;
    Ok(Opened {
        process: Owned(new.process),
        thread: Owned(new.thread),
        process_id: new.process_id,
        thread_id: new.thread_id,
    })
}

// --- What the programs ask for ---

/// Whoever asks for something.
pub struct Client {
    process: Handle,
    pub level: u32,
    /// The identifier of its user.
    pub user: Vec<u8>,
    /// The number of its session.
    pub logon: u64,
}

impl Client {
    fn of(process: Handle, level: u32) -> Answer<Self> {
        const QUERY: u32 = 8;
        const USER: u32 = 1;
        let mut token = null_mut();
        // An identifier, where it starts and what it takes.
        let (mut data, mut needed) = ([0u64; 16], 0);
        let logon;
        // SAFETY: the pointers are valid during the calls, and the size is that of the block.
        unsafe {
            done(OpenProcessToken(process, QUERY, &mut token))?;
            let token = Owned(token);
            logon = logon_of(&token)?;
            let size = size_of_val(&data) as u32;
            let target = data.as_mut_ptr().cast();
            done(GetTokenInformation(
                token.0,
                USER,
                target,
                size,
                &mut needed,
            ))?;
        }
        let sid = data[0] as *const u8;
        // SAFETY: it is inside the block, and it says how much it takes.
        let user = unsafe { slice::from_raw_parts(sid, 8 + *sid.add(1) as usize * 4) };
        Ok(Self {
            process,
            level,
            user: user.to_vec(),
            logon,
        })
    }

    /// Gives it a handle, with everything.
    pub fn give(&self, handle: &Owned) -> Answer<u64> {
        const SAME_ACCESS: u32 = 2;
        let mut copy = null_mut();
        // SAFETY: the pointer is valid during the call.
        done(unsafe {
            DuplicateHandle(
                CURRENT_PROCESS as Handle,
                handle.0,
                self.process,
                &mut copy,
                0,
                0,
                SAME_ACCESS,
            )
        })?;
        Ok(copy as u64)
    }
}

pub type Attend = fn(client: &Client, operation: u64, request: &mut Reader) -> Answer<Parts>;

type Give = unsafe extern "system" fn(*mut c_void, *const u8, usize);
type Serve =
    unsafe extern "system" fn(usize, u32, *const u16, *const u8, usize, Give, *mut c_void) -> u32;

static ATTEND: OnceLock<Attend> = OnceLock::new();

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
    // SAFETY: it is what `kernel32.dll` gives, and it lasts until this returns.
    let mut request = Reader(unsafe { slice::from_raw_parts(request, size) });
    let answer = request.number().and_then(|operation| {
        let attend = ATTEND.get().ok_or(error::INVALID_PARAMETER)?;
        let client = Client::of(process as Handle, level)?;
        attend(&client, operation, &mut request)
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

/// Attends to the programs. It only returns if it is not the one that the kernel has opened.
/// The password with which others come into the shared folders of this computer, or none if it is
/// empty. If who keeps it is not there, the one that there was is taken away: it would be good again
/// once it is.
pub fn set_network_password(password: &str) {
    const KEPT: &str = r"C:\Windows\System32\config\lanman\local";
    let password = wide(password);
    let is_done = function(c"kernel32.dll", c"MiosSetNetworkPassword").is_some_and(|set| {
        // SAFETY: it is of that type, and the text ends in a null.
        unsafe {
            let set: unsafe extern "system" fn(*const u16) -> u32 = std::mem::transmute(set);
            set(password.as_ptr()) == 0
        }
    });
    if !is_done {
        _ = std::fs::remove_file(KEPT);
    }
}

pub fn serve(attend: Attend) {
    let Some(start) = function(c"kernel32.dll", c"MiosServePipe") else {
        return;
    };
    ATTEND.get_or_init(|| attend);
    let name = wide(comun::keeper::ACCOUNTS);
    // SAFETY: it is of that type, and the name ends in a null.
    unsafe {
        let start: unsafe extern "system" fn(*const u16, Serve) = std::mem::transmute(start);
        start(name.as_ptr(), serve_one);
    }
}
