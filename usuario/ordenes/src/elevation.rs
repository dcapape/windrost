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
