//! Asking for the rights of an administrator from a command. Only windrost lets a program do it in the
//! console where it already is.

use crate::line::{function, wide};
use crate::{Result, failure};
use std::ffi::c_void;
use std::io::{self, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

pub const NEEDED: &str = "La operación solicitada requiere permisos de administrador. Abre la \
                          consola como administrador, o pon «sudo» delante.";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
}

/// Whether this program already has them. Outside windrost it is not known, and it is said that it
/// does: whatever it wants to do says whether it could.
pub fn is_elevated() -> bool {
    type IsElevated = unsafe extern "system" fn() -> i32;
    function(c"kernel32.dll", c"MiosIsElevated").is_none_or(|found| {
        // SAFETY: it is the signature of that function.
        unsafe { std::mem::transmute::<*const c_void, IsElevated>(found)() != 0 }
    })
}

/// For the commands that only do their work with them.
pub fn need() -> Result {
    match is_elevated() {
        true => Ok(()),
        false => Err(failure(1, NEEDED)),
    }
}

/// Opens what a command line says, if the user agrees. In this console it can write, but not read:
/// any program can type in it.
pub fn open(line: &str, in_this_console: bool) -> io::Result<OwnedHandle> {
    type Elevate =
        unsafe extern "system" fn(*const u16, *const u16, *const u16, i32, i32) -> *mut c_void;
    const NORMAL: i32 = 1;
    let _ = io::stdout().flush();
    let found = function(c"kernel32.dll", c"MiosElevate");
    let found = found.ok_or(io::ErrorKind::Unsupported)?;
    let (line, none) = (wide(line), [0]);
    // SAFETY: it is the signature of that function, and the texts end in a null.
    unsafe {
        let elevate = std::mem::transmute::<*const c_void, Elevate>(found);
        let (none, line) = (none.as_ptr(), line.as_ptr());
        match elevate(none, line, none, NORMAL, in_this_console as i32) {
            process if process.is_null() => Err(io::Error::last_os_error()),
            process => Ok(OwnedHandle::from_raw_handle(process)),
        }
    }
}

/// Seeing and changing what is noted about the files and the keys.
pub const AUDIT: &str = "SeSecurityPrivilege";
/// Giving the keys to another.
pub const RESTORE: &str = "SeRestorePrivilege";
/// Taking them from another.
pub const TAKE: &str = "SeTakeOwnershipPrivilege";

/// Turns on a privilege of this program, which it has if it is of an administrator.
pub fn turn_on(privilege: &str) -> io::Result<()> {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn AdjustTokenPrivileges(
            token: *mut c_void,
            disable_all: i32,
            new: *const [u32; 4],
            size: u32,
            old: *mut c_void,
            needed: *mut u32,
        ) -> i32;
        fn LookupPrivilegeValueW(system: *const u16, name: *const u16, id: *mut u32) -> i32;
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetLastError(code: u32);
    }
    const ADJUST: u32 = 0x20;
    const CURRENT: isize = -1;
    const ENABLED: u32 = 2;
    let (none, mut token) = (std::ptr::null_mut(), std::ptr::null_mut());
    // One: its number, which takes two, and what is done with it.
    let mut new = [1, 0, 0, ENABLED];
    // SAFETY: the pointers are valid during the calls, and the handle is closed once.
    unsafe {
        let name = wide(privilege);
        if LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut new[1]) == 0
            || OpenProcessToken(CURRENT as *mut c_void, ADJUST, &mut token) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let _token = OwnedHandle::from_raw_handle(token);
        // It also works when it does not have it, and only the error says so.
        SetLastError(0);
        AdjustTokenPrivileges(token, 0, &new, 0, none, std::ptr::null_mut());
        match io::Error::last_os_error() {
            error if error.raw_os_error() == Some(0) => Ok(()),
            error => Err(error),
        }
    }
}

/// Waits for it to end, and returns its code.
pub fn wait(process: &OwnedHandle) -> u32 {
    let mut code = 1;
    // SAFETY: the handle is valid during the calls.
    unsafe {
        WaitForSingleObject(process.as_raw_handle(), u32::MAX);
        GetExitCodeProcess(process.as_raw_handle(), &mut code);
    }
    code
}

/// An argument as it has to be in a command line.
pub fn quoted(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.into();
    }
    let mut result = String::from('"');
    let mut slashes = 0;
    for letter in argument.chars() {
        // The slashes only count double when a quote follows them.
        if letter == '"' {
            result.extend(std::iter::repeat_n('\\', slashes + 1));
        }
        slashes = if letter == '\\' { slashes + 1 } else { 0 };
        result.push(letter);
    }
    result.extend(std::iter::repeat_n('\\', slashes));
    result.push('"');
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes() {
        assert_eq!(quoted("plain"), "plain");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted(r"C:\My folder\"), r#""C:\My folder\\""#);
        assert_eq!(quoted(r#"say "hi""#), r#""say \"hi\"""#);
    }
}
