//! `runas`: opens a program as another user (`/user`), or one that can do less than the others
//! (`/trustlevel`). The kernel makes sure of
//! it (see `security.rs`), for that program and for all those it opens.

use crate::{Result, failure, say};
use std::ffi::c_void;
use std::io::Error;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::{env, fs};

/// The levels, as Windows numbers them, and what each one is here.
const LEVELS: [(u32, u32, &str); 3] = [
    (
        0x4_0000,
        0x3000,
        "Administrador: solo desde un programa que ya lo sea (ver sudo)",
    ),
    (
        0x2_0000,
        0x2000,
        "Usuario básico: como cualquier programa que no pide permiso",
    ),
    (
        0x1_0000,
        0x1000,
        "Confinado: solo escribe en AppData\\LocalLow y en Temp\\Low",
    ),
];
const CONFINED: u32 = 0x1000;

type Handle = *mut c_void;

/// `STARTUPINFOW`: only its size is given.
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
    fn CreateProcessWithLogonW(
        name: *const u16,
        domain: *const u16,
        password: *const u16,
        how: u32,
        program: *const u16,
        line: *mut u16,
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
    fn SetTokenInformation(token: Handle, class: u32, data: *const c_void, size: u32) -> i32;
}

struct Token(Handle);

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: it belongs to this object.
        unsafe { CloseHandle(self.0) };
    }
}

fn check(done: i32) -> Result<()> {
    match done {
        0 => Err(format!("ERROR: {}", Error::last_os_error()).into()),
        _ => Ok(()),
    }
}

/// Credentials like those of this program, but with that integrity level.
fn lowered(level: u32) -> Result<Token> {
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
        let own = Token(own);
        check(DuplicateTokenEx(
            own.0,
            EVERYTHING,
            null(),
            IMPERSONATION,
            PRIMARY,
            &mut copy,
        ))?;
        let copy = Token(copy);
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

/// It could not write in the usual temporary folder.
fn use_own_folder() -> Result<()> {
    let profile = env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\usuario".into());
    let temporary = format!(r"{profile}\AppData\Local\Temp\Low");
    fs::create_dir_all(&temporary)?;
    fs::create_dir_all(format!(r"{profile}\AppData\LocalLow"))?;
    for name in ["TEMP", "TMP"] {
        // SAFETY: this program has a single thread.
        unsafe { env::set_var(name, &temporary) };
    }
    Ok(())
}

/// Opens it as someone else, in its own console and with its own folders and variables.
fn as_user(name: &str, line: &str) -> Result<()> {
    const WITH_PROFILE: u32 = 1;
    let question = format!("Contraseña de {name}: ");
    let password = crate::secret::ask(&question)?.ok_or_else(|| {
        let text = "ERROR: no hay una consola en la que preguntar la contraseña";
        failure(1, text)
    })?;
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (name, domain, password, mut line) = (wide(name), wide("."), wide(&password), wide(line));
    let mut startup = Startup([0; 13]);
    startup.0[0] = size_of::<Startup>() as u64;
    let mut created = Created {
        process: null_mut(),
        thread: null_mut(),
        process_id: 0,
        thread_id: 0,
    };
    // SAFETY: the texts end in a null, and the handles are closed.
    unsafe {
        check(CreateProcessWithLogonW(
            name.as_ptr(),
            domain.as_ptr(),
            password.as_ptr(),
            WITH_PROFILE,
            null(),
            line.as_mut_ptr(),
            0,
            null(),
            null(),
            &startup,
            &mut created,
        ))?;
        CloseHandle(created.process);
        CloseHandle(created.thread);
    }
    Ok(())
}

pub fn run(arguments: &[String]) -> Result<()> {
    const NEW_CONSOLE: u32 = 0x10;
    let usage = "Uso: runas /user:<usuario> <programa>\r\n     runas /trustlevel:<nivel> <programa>\r\n     \
                 runas /showtrustlevels";
    let Some((option, program)) = arguments.split_first() else {
        return Err(failure(1, usage));
    };
    let option = option.to_lowercase();
    if option == "/showtrustlevels" {
        say!("Con estos niveles se puede abrir un programa:\r\n");
        for (number, _, description) in LEVELS {
            say!("{number:#x} ({description})");
        }
        return Ok(());
    }
    if let Some(name) = option.strip_prefix("/user:") {
        if name.is_empty() || program.is_empty() {
            return Err(failure(1, usage));
        }
        return as_user(name, &program.join(" "));
    }
    let Some(number) = option.strip_prefix("/trustlevel:") else {
        return Err(failure(1, usage));
    };
    let number = match number.strip_prefix("0x") {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => number.parse(),
    };
    let found = LEVELS.iter().find(|level| number == Ok(level.0));
    let Some((_, level, _)) = found else {
        let text = "ERROR: ese nivel no existe. Los que hay: runas /showtrustlevels";
        return Err(failure(1, text));
    };
    if program.is_empty() {
        return Err(failure(1, usage));
    }
    // As on Windows, the program goes with its arguments, between quotes if it has any.
    let line = program.join(" ");
    let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
    let token = lowered(*level)?;
    if *level == CONFINED {
        use_own_folder()?;
    }
    let mut startup = Startup([0; 13]);
    startup.0[0] = size_of::<Startup>() as u64;
    let mut created = Created {
        process: null_mut(),
        thread: null_mut(),
        process_id: 0,
        thread_id: 0,
    };
    // Its own console: in this one it could read what is typed for the others.
    // SAFETY: the pointers are valid during the call, and the handles are closed.
    unsafe {
        check(CreateProcessAsUserW(
            token.0,
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            NEW_CONSOLE,
            null(),
            null(),
            &startup,
            &mut created,
        ))?;
        CloseHandle(created.process);
        CloseHandle(created.thread);
    }
    Ok(())
}
