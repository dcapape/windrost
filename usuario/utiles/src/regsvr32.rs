//! `regsvr32`: asks a DLL to put its classes in the registry, or to remove them. As `rundll32`, it
//! has no console.

#![windows_subsystem = "windows"]

mod library;

use library::{complain, load, procedure};
use ordenes::line::{Line, function, wide};
use ordenes::{failure, help};
use std::ffi::c_void;

// What Windows' ends with.
const BAD_ARGUMENTS: i32 = 1;
const NOT_LOADED: i32 = 3;
const NO_ENTRY: i32 = 4;
const FAILED: i32 = 5;

type Register = unsafe extern "system" fn() -> i32;
type Install = unsafe extern "system" fn(i32, *const u16) -> i32;
/// One of those two, with what it needs.
type Call = Box<dyn Fn(*const c_void) -> i32>;

fn run() -> i32 {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|one| one.to_string_lossy().into_owned())
        .collect();
    if arguments.iter().any(|one| one == "/?") && help::show("regsvr32") {
        return 0;
    }
    let bad = |argument: &str| failure(1, format!("Unrecognized flag: {argument}"));
    let line = match Line::parse(&arguments, &["s", "u", "n", "i:", "e"], true, bad) {
        Ok(line) => line,
        Err(failure) => {
            complain("RegSvr32", &failure.text);
            return BAD_ARGUMENTS;
        }
    };
    let quiet = line.has("s");
    let tell = |text: String| {
        if !quiet {
            complain("RegSvr32", &text);
        }
    };
    if line.rest.is_empty() || line.has("n") && !line.has("i") {
        tell("To register a module, you must provide a binary name.".to_owned());
        return BAD_ARGUMENTS;
    }
    // The DLLs expect it to have been done.
    if let Some(start) = function(c"ole32.dll", c"OleInitialize") {
        // SAFETY: it is the signature of that function.
        unsafe {
            let start = std::mem::transmute::<*const c_void, unsafe extern "system" fn(usize) -> i32>(
                start,
            );
            start(0);
        }
    }
    let is_removal = line.has("u");
    let entry = if is_removal {
        "DllUnregisterServer"
    } else {
        "DllRegisterServer"
    };
    let mut code = 0;
    for path in &line.rest {
        let module = match load(path) {
            Ok(module) => module,
            Err(error) => {
                tell(format!(
                    "The module \"{path}\" failed to load.\r\n\r\n{error}"
                ));
                code = NOT_LOADED;
                continue;
            }
        };
        let mut calls: Vec<(&str, Call)> = Vec::new();
        if !line.has("n") {
            // SAFETY: it is the signature that function has in every DLL.
            let call = |found| unsafe { std::mem::transmute::<*const c_void, Register>(found)() };
            calls.push((entry, Box::new(call)));
        }
        if line.has("i") {
            let text = wide(line.value("i").unwrap_or_default());
            // SAFETY: as above, and the text lasts until the end of the call.
            let call = move |found| unsafe {
                let install = std::mem::transmute::<*const c_void, Install>(found);
                install(!is_removal as i32, text.as_ptr())
            };
            calls.push(("DllInstall", Box::new(call)));
        }
        for (name, call) in calls {
            let Some(found) = procedure(module, name) else {
                tell(format!(
                    "The module \"{path}\" was loaded but the entry-point {name} was not found."
                ));
                code = NO_ENTRY;
                continue;
            };
            match call(found) {
                result if result < 0 => {
                    tell(format!(
                        "The module \"{path}\" was loaded but the call to {name} failed with error \
                         code {result:#010x}."
                    ));
                    code = FAILED;
                }
                _ => tell(format!("{name} in {path} succeeded.")),
            }
        }
    }
    code
}

fn main() {
    std::process::exit(run());
}
