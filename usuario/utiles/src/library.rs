//! What `rundll32` and `regsvr32` share: opening DLLs and saying what goes wrong.

use ordenes::line::{explain, function, wide};
use std::ffi::{CString, c_char, c_void};
use std::io::{self, Write};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn GetProcAddress(module: usize, name: *const c_char) -> *const c_void;
    fn GetStdHandle(which: u32) -> usize;
}

/// Loads a DLL, with those it needs from its own folder.
pub fn load(path: &str) -> Result<usize, String> {
    const FROM_ITS_FOLDER: u32 = 8;
    // That only works with whole paths.
    let is_path = path.contains(['\\', '/']);
    let path = if is_path {
        ordenes::words::full(path)
    } else {
        path.to_owned()
    };
    // SAFETY: the text ends in a null.
    match unsafe {
        LoadLibraryExW(
            wide(&path).as_ptr(),
            0,
            if is_path { FROM_ITS_FOLDER } else { 0 },
        )
    } {
        0 => {
            let error = io::Error::last_os_error();
            Err(match error.raw_os_error() {
                Some(126 | 2 | 3) => "The specified module could not be found.".to_owned(),
                Some(193) => "The module is not a valid 64-bit DLL.".to_owned(),
                _ => explain(&error),
            })
        }
        module => Ok(module),
    }
}

/// A function of a DLL, by its name or, as `#5`, by its number.
pub fn procedure(module: usize, name: &str) -> Option<*const c_void> {
    let number = name
        .strip_prefix('#')
        .and_then(|number| number.parse::<u16>().ok());
    let text = CString::new(name).ok()?;
    let name = match number {
        Some(number) => number as usize as *const c_char,
        None => text.as_ptr(),
    };
    // SAFETY: the name ends in a null, or is a number.
    let found = unsafe { GetProcAddress(module, name) };
    (!found.is_null()).then_some(found)
}

/// Writes it where the errors go or, if whoever opened this has no such place, in a window.
pub fn complain(title: &str, text: &str) {
    type Show = unsafe extern "system" fn(usize, *const u16, *const u16, u32) -> i32;
    const ERRORS: u32 = -12_i32 as u32;
    const STOP: u32 = 0x10;
    // SAFETY: it has no requirements.
    let place = unsafe { GetStdHandle(ERRORS) };
    if place != 0 && place != usize::MAX && write!(io::stderr(), "{text}\r\n").is_ok() {
        return;
    }
    if let Some(show) = function(c"user32.dll", c"MessageBoxW") {
        // SAFETY: it is the signature of that function, and the texts last until the end.
        unsafe {
            let show = std::mem::transmute::<*const c_void, Show>(show);
            show(0, wide(text).as_ptr(), wide(title).as_ptr(), STOP);
        }
    }
}
