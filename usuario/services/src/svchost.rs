//! `svchost.exe`: runs the services that are a DLL. `-k group` says which ones it can have, which are
//! in `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Svchost`, and `-s name`, that it is only for
//! one of them. The DLL of each one is in the `ServiceDll` of its `Parameters`.

#![windows_subsystem = "windows"]

use ordenes::registry::{self, Key, Path, READ};
use std::ffi::{CString, c_char, c_void};
use std::process::ExitCode;
use std::{env, io, ptr};

const GROUPS: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Svchost";
const SERVICES: &str = r"HKLM\SYSTEM\CurrentControlSet\Services";
const FILE_NOT_FOUND: u32 = 2;
const PROCEDURE_NOT_FOUND: u32 = 127;

type Main = unsafe extern "system" fn(count: u32, arguments: *const *const u16);

/// `SERVICE_TABLE_ENTRYW`.
#[repr(C)]
struct Entry {
    name: *const u16,
    main: Option<Main>,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn StartServiceCtrlDispatcherW(table: *const Entry) -> i32;
    fn RegisterServiceCtrlHandlerW(
        name: *const u16,
        handler: unsafe extern "system" fn(u32),
    ) -> *mut c_void;
    fn SetServiceStatus(service: *mut c_void, status: *const [u32; 7]) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ExpandEnvironmentStringsW(text: *const u16, target: *mut u16, size: u32) -> u32;
    fn LoadLibraryExW(name: *const u16, file: *const c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> Option<Main>;
}

fn expand(text: &str) -> String {
    let text = registry::wide(text);
    // SAFETY: the pointers and the sizes are those of the texts.
    unsafe {
        let size = ExpandEnvironmentStringsW(text.as_ptr(), ptr::null_mut(), 0);
        let mut target = vec![0; size as usize];
        ExpandEnvironmentStringsW(text.as_ptr(), target.as_mut_ptr(), size);
        registry::until_null(&target)
    }
}

fn text_in(key: &Key, name: &str) -> Option<String> {
    let value = key.value(name).ok()?;
    let is_text = registry::is_text(value.kind);
    is_text.then(|| registry::until_null(&registry::units(&value.data)))
}

fn open(path: &str) -> Option<Key> {
    Path::parse(path)?.open(READ).ok()
}

/// Where the DLL of a service is, and which one of its functions it is.
fn dll_of(service: &str) -> Option<(String, String)> {
    let own = format!(r"{SERVICES}\{service}");
    // Windows also looks for it in the service itself.
    let keys = [format!(r"{own}\Parameters"), own];
    keys.iter().filter_map(|path| open(path)).find_map(|key| {
        let dll = expand(&text_in(&key, "ServiceDll")?);
        let main = text_in(&key, "ServiceMain").unwrap_or("ServiceMain".into());
        Some((dll, main))
    })
}

fn load(service: &str) -> Result<Main, u32> {
    /// What the DLL needs is looked for in its folder too.
    const WITH_ITS_FOLDER: u32 = 8;
    let last = || io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
    let (dll, main) = dll_of(service).ok_or(FILE_NOT_FOUND)?;
    let main = CString::new(main).map_err(|_| PROCEDURE_NOT_FOUND)?;
    let dll = registry::wide(&dll);
    // SAFETY: the texts end in a null. It is never unloaded.
    unsafe {
        let module = LoadLibraryExW(dll.as_ptr(), ptr::null(), WITH_ITS_FOLDER);
        if module.is_null() {
            return Err(last());
        }
        GetProcAddress(module, main.as_ptr()).ok_or(PROCEDURE_NOT_FOUND)
    }
}

unsafe extern "system" fn ignore(_code: u32) {}

/// The start of any of them.
unsafe extern "system" fn run(count: u32, arguments: *const *const u16) {
    const SHARED: u32 = 0x20;
    const STOPPED: u32 = 1;
    // SAFETY: the first one is always the name, and `run` is given what the system gives.
    unsafe {
        let name = *arguments;
        let length = (0..).take_while(|&at| *name.add(at) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(name, length));
        match load(&text) {
            Ok(main) => main(count, arguments),
            Err(error) => {
                let service = RegisterServiceCtrlHandlerW(name, ignore);
                SetServiceStatus(service, &[SHARED, STOPPED, 0, error, 0, 0, 0]);
            }
        }
    }
}

/// The group and, if it is only for one, its service.
fn options() -> Option<(String, Option<String>)> {
    let (mut group, mut only) = (None, None);
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.to_lowercase().as_str() {
            "-k" => group = arguments.next(),
            "-s" => only = arguments.next(),
            // With `-p` it has some protections in Windows.
            _ => {}
        }
    }
    Some((group?, only))
}

fn main() -> ExitCode {
    let Some((group, only)) = options() else {
        return ExitCode::from(87);
    };
    let names = match only {
        Some(name) => vec![name],
        None => {
            let value = open(GROUPS).and_then(|key| key.value(&group).ok());
            value.map_or(Vec::new(), |value| registry::multi_texts(&value.data))
        }
    };
    let names: Vec<Vec<u16>> = names.iter().map(|name| registry::wide(name)).collect();
    let entries = names.iter().map(|name| Entry {
        name: name.as_ptr(),
        main: Some(run),
    });
    let end = Entry {
        name: ptr::null(),
        main: None,
    };
    let table: Vec<Entry> = entries.chain([end]).collect();
    // SAFETY: the table and its names live until it returns, when all of them have stopped.
    match unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } {
        0 => ExitCode::FAILURE,
        _ => ExitCode::SUCCESS,
    }
}
