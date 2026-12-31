//! Opening programs with `ShellExecute`, like the run dialog of a task manager.

use crate::{CloseHandle, GetLastError, Handle, check, wide};
use std::ffi::c_void;
use std::ptr::null;
use std::{env, fs};

const KEEP_PROCESS: u32 = 0x40;
/// Without this, if it does not know what to open something with, it opens a dialog to ask.
const SILENT: u32 = 0x400;
const FILE_NOT_FOUND: u32 = 2;
const NO_ASSOCIATION: u32 = 1155;

/// `SHELLEXECUTEINFOW`.
#[repr(C)]
struct Information {
    size: u32,
    mask: u32,
    window: Handle,
    verb: *const u16,
    file: *const u16,
    arguments: *const u16,
    folder: *const u16,
    show: i32,
    instance: usize,
    list: *const c_void,
    class: *const u16,
    key: Handle,
    hot_key: u32,
    icon: Handle,
    process: Handle,
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ShellExecuteExW(information: *mut Information) -> i32;
    fn ShellExecuteW(
        window: Handle,
        verb: *const u16,
        file: *const u16,
        arguments: *const u16,
        folder: *const u16,
        show: i32,
    ) -> usize;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegDeleteTreeW(key: Handle, path: *const u16) -> u32;
    fn RegSetKeyValueW(
        key: Handle,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u16,
        size: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: Handle, time: u32) -> u32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
}

/// The code that what is opened ends with, or the error given when opening it.
fn open(verb: &str, file: &str, arguments: &str, folder: &str) -> Result<u32, u32> {
    let texts = [verb, file, arguments, folder].map(wide);
    let [verb, file, arguments, folder] = texts.each_ref().map(|text| match text[..] {
        [0] => null(),
        _ => text.as_ptr(),
    });
    let mut information = Information {
        size: size_of::<Information>() as u32,
        mask: KEEP_PROCESS | SILENT,
        window: 0,
        verb,
        file,
        arguments,
        folder,
        show: 1,
        instance: 0,
        list: null(),
        class: null(),
        key: 0,
        hot_key: 0,
        icon: 0,
        process: 0,
    };
    // SAFETY: the texts end in a null and last until the end.
    unsafe {
        if ShellExecuteExW(&mut information) == 0 {
            return Err(GetLastError());
        }
        let mut code = u32::MAX;
        WaitForSingleObject(information.process, 10_000);
        GetExitCodeProcess(information.process, &mut code);
        CloseHandle(information.process);
        Ok(code)
    }
}

/// An address that tries to add an option for the program that opens it.
const ADDRESS: &str = r#"https://example.com/a b" --option"#;
const SAFE_ADDRESS: &str = "https://example.com/a b%22 --option";

/// What this program does in the place of the browser: it says whether it got just the address.
pub fn as_browser() -> Option<i32> {
    let arguments: Vec<_> = env::args().collect();
    match &arguments[..] {
        [_, address] if address == SAFE_ADDRESS => Some(11),
        [_, page] if page.ends_with(r"\page.html") => Some(12),
        [_, address, ..] if address.starts_with("https:") => Some(13),
        _ => None,
    }
}

/// Opens an address and a page while this program is in the place of the browser. windrost only.
fn browsing(folder: &str) -> [Result<u32, u32>; 2] {
    let place = r"C:\Program Files\Gestor\bin\sanderling.exe";
    fs::create_dir_all(r"C:\Program Files\Gestor\bin").unwrap();
    fs::copy(env::current_exe().unwrap(), place).unwrap();
    fs::write(format!(r"{folder}\page.html"), "").unwrap();
    let results = [ADDRESS, "page.html"].map(|name| open("", name, "", folder));
    fs::remove_file(place).unwrap();
    results
}

/// Does something while `.prueba` files are opened with a program.
fn with_program<T>(action: impl FnOnce() -> T) -> T {
    const CLASSES: Handle = 0xFFFF_FFFF_8000_0000_u64 as Handle;
    const TEXT: u32 = 1;
    let command = r#""C:\Windows\System32\cmd.exe" /c if exist "%1" exit 6"#;
    let values = [
        (".prueba", "prueba.1"),
        (r"prueba.1\shell\open\command", command),
    ];
    // SAFETY: the texts end in a null and their size is stated.
    unsafe {
        for (key, text) in values {
            let (key, text) = (wide(key), wide(text));
            let (data, size) = (text.as_ptr(), text.len() as u32 * 2);
            assert_eq!(
                RegSetKeyValueW(CLASSES, key.as_ptr(), null(), TEXT, data, size),
                0
            );
        }
        let result = action();
        for key in [".prueba", "prueba.1"] {
            RegDeleteTreeW(CLASSES, wide(key).as_ptr());
        }
        result
    }
}

pub fn run() {
    let cmd = r"C:\Windows\System32\cmd.exe";
    let by_path = open("", cmd, "/c exit 7", "");
    check("abrir por su ruta", by_path == Ok(7));
    let by_name = open("open", "cmd", "/c exit 8", "");
    check("abrir por su nombre", by_name == Ok(8));
    let elevated = open("runas", "\"cmd.exe\"", "/c exit 9", "");
    check("abrir como administrador", elevated == Ok(9));

    let folder = env::temp_dir().join("con espacios");
    fs::create_dir_all(&folder).unwrap();
    let script =
        "@if not \"%~2\"==\"dos tres\" exit 1\r\n@if not exist aqui.txt exit 2\r\n@exit 5\r\n";
    fs::write(folder.join("orden.bat"), script).unwrap();
    fs::write(folder.join("aqui.txt"), "").unwrap();
    let place = folder.to_str().unwrap();
    let batch = open("", "orden.bat", "uno \"dos tres\"", place);
    println!("archivo de órdenes: {batch:?}");
    check("abrir un .bat en su carpeta", batch == Ok(5));

    let missing = open("", "no-existe", "", "");
    check("abrir lo que no existe", missing == Err(FILE_NOT_FOUND));
    fs::write(folder.join("cosa.prueba"), "").unwrap();
    // Only on windrost: on Windows it would change its registry.
    if fs::exists(r"C:\Windows\Unix").unwrap() {
        let document = with_program(|| open("", "cosa.prueba", "", place));
        println!("documento: {document:?}");
        check("abrir un documento con su programa", document == Ok(6));
        let browsed = browsing(place);
        println!("navegador: {browsed:?}");
        check(
            "abrir una dirección y una página",
            browsed == [Ok(11), Ok(12)],
        );
    }

    let strange = ["cosa.prueba", "https://example.com"];
    let strange = strange.map(|name| open("", name, "", place));
    println!("sin programa: {strange:?}");
    let refused = strange.iter().all(|one| *one == Err(NO_ASSOCIATION));
    check("abrir lo que no tiene programa", refused);

    let old = |file: &str| {
        let (file, arguments) = (wide(file), wide("/c exit"));
        // SAFETY: the texts end in a null.
        unsafe { ShellExecuteW(0, null(), file.as_ptr(), arguments.as_ptr(), null(), 1) }
    };
    check(
        "abrir con la función antigua",
        old("cmd") > 32 && old("no-existe") == 2,
    );
    let _ = fs::remove_dir_all(folder);
}
