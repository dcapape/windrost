//! For the tests that check what the programs opened by the desktop can do, which do not have the
//! rights of an administrator. The ones that the system opens on its own do.

#![allow(dead_code)]

use std::ptr::null;
use std::{env, io};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetExitCodeProcess(process: usize, code: *mut u32) -> i32;
    fn WaitForSingleObject(handle: usize, ms: u32) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CreateProcessAsUserW(
        token: usize,
        program: *const u16,
        line: *mut u16,
        process_security: usize,
        thread_security: usize,
        inherit: i32,
        flags: u32,
        environment: usize,
        folder: *const u16,
        startup: *const [usize; 13],
        created: *mut [usize; 3],
    ) -> i32;
    fn DuplicateTokenEx(
        token: usize,
        access: u32,
        security: usize,
        level: u32,
        kind: u32,
        copy: *mut usize,
    ) -> i32;
    fn OpenProcessToken(process: usize, access: u32, token: *mut usize) -> i32;
    fn SetTokenInformation(token: usize, class: u32, data: *const usize, size: u32) -> i32;
}

/// Opens this same program with the argument `user`, as the desktop opens the others.
pub fn open_as_user() -> io::Result<usize> {
    const EVERYTHING: u32 = 0xF_01FF;
    const MEDIUM: u32 = 0x2000;
    const INTEGRITY: u32 = 25;
    let mut sid = [1u8, 1, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0];
    sid[8..].copy_from_slice(&MEDIUM.to_le_bytes());
    let label = [sid.as_ptr() as usize, 0x20];
    let program = env::current_exe().unwrap();
    let line = format!("\"{}\" user\0", program.display());
    let mut line: Vec<u16> = line.encode_utf16().collect();
    let (mut own, mut token, mut created) = (0, 0, [0; 3]);
    let mut startup = [0; 13];
    startup[0] = 104;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        OpenProcessToken(usize::MAX, EVERYTHING, &mut own);
        DuplicateTokenEx(own, EVERYTHING, 0, 2, 1, &mut token);
        SetTokenInformation(token, INTEGRITY, label.as_ptr(), 16);
        let (line, none) = (line.as_mut_ptr(), null());
        let created_data = &mut created;
        let done = CreateProcessAsUserW(
            token,
            none,
            line,
            0,
            0,
            1,
            0,
            0,
            none,
            &startup,
            created_data,
        );
        match done {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(created[0]),
        }
    }
}

/// The same, and waits for it. Returns its code.
pub fn run_as_user() -> u32 {
    let mut code = 99;
    match open_as_user() {
        // SAFETY: the handle and the pointer are valid during the calls.
        Ok(process) => unsafe {
            WaitForSingleObject(process, u32::MAX);
            GetExitCodeProcess(process, &mut code);
        },
        Err(error) => println!("WRONG: it does not open: {error}"),
    }
    code
}
