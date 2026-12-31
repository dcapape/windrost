//! `rundll32`: calls a function of a DLL. Many programs open pages and panels with it.
//!
//! It has no console, as on Windows. What goes wrong is written where the errors go and, if there
//! is no such place, in a window.

#![windows_subsystem = "windows"]

mod library;

use library::{complain, load, procedure};
use ordenes::line::{function, wide};
use std::ffi::c_void;
use std::process::ExitCode;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
}

type Entry = unsafe extern "system" fn(usize, usize, *const c_void, i32);
const SHOW: i32 = 1;

/// What comes after the name of the program, as it was written.
fn line() -> String {
    // SAFETY: the system gives it, and it ends in a null.
    let line = unsafe {
        let start = GetCommandLineW();
        let length = (0..).take_while(|&at| *start.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(start, length))
    };
    let rest = match line.strip_prefix('"') {
        Some(inside) => inside.split_once('"').map_or("", |(_, rest)| rest),
        None => line.split_once(' ').map_or("", |(_, rest)| rest),
    };
    rest.trim_start().to_owned()
}

/// The DLL, the function and what is given to it: `a.dll,Function text` or `"a b.dll",Function`.
fn split(line: &str) -> Option<(&str, &str, &str)> {
    let (library, rest) = match line.strip_prefix('"') {
        Some(inside) => inside.split_once('"')?,
        None => line.split_at(line.find([',', ' '])?),
    };
    let rest = rest.trim_start_matches([',', ' ']);
    let (name, text) = rest.split_once(' ').unwrap_or((rest, ""));
    (!library.is_empty() && !name.is_empty()).then(|| (library, name, text.trim_start()))
}

/// `url.dll` is not in windrost. All it does is open addresses.
fn opens_address(library: &str, name: &str) -> bool {
    let file = library
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(library)
        .to_lowercase();
    file.trim_end_matches(".dll") == "url"
        && ["fileprotocolhandler", "openurl"].contains(&name.to_lowercase().as_str())
}

fn open_address(address: &str) -> bool {
    type Open = unsafe extern "system" fn(
        usize,
        *const u16,
        *const u16,
        *const u16,
        *const u16,
        i32,
    ) -> usize;
    let Some(open) = function(c"shell32.dll", c"ShellExecuteW") else {
        return false;
    };
    let address = wide(address.trim_matches('"'));
    let none = std::ptr::null();
    // SAFETY: it is the signature of that function, and the text lasts until the end of the call.
    unsafe {
        let open = std::mem::transmute::<*const c_void, Open>(open);
        open(0, none, address.as_ptr(), none, none, SHOW) > 32
    }
}

fn main() -> ExitCode {
    let line = line();
    if line == "/?" && ordenes::help::show("rundll32") {
        return ExitCode::SUCCESS;
    }
    let Some((library, name, text)) = split(&line) else {
        // Windows' does not say anything either.
        return ExitCode::FAILURE;
    };
    if opens_address(library, name) {
        return (!open_address(text) as u8).into();
    }
    let module = match load(library) {
        Ok(module) => module,
        Err(error) => {
            complain(
                "RunDLL",
                &format!("There was a problem starting {library}\r\n\r\n{error}"),
            );
            return ExitCode::FAILURE;
        }
    };
    // The one with wide text comes first, and the one that does not say is the narrow one.
    let is_wide = procedure(module, &format!("{name}W"));
    let narrow = || procedure(module, &format!("{name}A")).or_else(|| procedure(module, name));
    let (entry, data) = match is_wide {
        Some(entry) => (
            entry,
            wide(text)
                .iter()
                .flat_map(|unit| unit.to_le_bytes())
                .collect(),
        ),
        None => match narrow() {
            Some(entry) => (entry, [text.as_bytes(), &[0]].concat()),
            None => {
                complain(
                    "RunDLL",
                    &format!("Error in {library}\r\nMissing entry: {name}"),
                );
                return ExitCode::FAILURE;
            }
        },
    };
    // The text has to be aligned for the wide one.
    let mut aligned = vec![0_u64; data.len() / 8 + 1];
    // SAFETY: there is room for it. The function is the one asked for: that it has this signature is
    // up to whoever asks.
    unsafe {
        std::ptr::copy_nonoverlapping(data.as_ptr(), aligned.as_mut_ptr().cast::<u8>(), data.len());
        let entry = std::mem::transmute::<*const c_void, Entry>(entry);
        entry(0, module, aligned.as_ptr().cast(), SHOW);
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_called() {
        assert_eq!(split("a.dll,Do it now"), Some(("a.dll", "Do", "it now")));
        assert_eq!(
            split("\"C:\\a b\\c.dll\",#5"),
            Some(("C:\\a b\\c.dll", "#5", ""))
        );
        assert_eq!(split("a.dll Do"), Some(("a.dll", "Do", "")));
        assert_eq!(split("a.dll"), None);
        assert!(opens_address(
            r"C:\Windows\System32\url.dll",
            "FileProtocolHandler"
        ));
        assert!(!opens_address("curl.dll", "OpenURL"));
    }
}
