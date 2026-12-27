//! Abrir programas con `ShellExecute`, como el cuadro de ejecutar de un administrador de
//! tareas.

use crate::{CloseHandle, GetLastError, Handle, check, wide};
use std::ffi::c_void;
use std::ptr::null;
use std::{env, fs};

const KEEP_PROCESS: u32 = 0x40;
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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: Handle, time: u32) -> u32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
}

/// Con qué código termina lo que se abre, o el error que da al abrirlo.
fn open(verb: &str, file: &str, arguments: &str, folder: &str) -> Result<u32, u32> {
    let texts = [verb, file, arguments, folder].map(wide);
    let [verb, file, arguments, folder] = texts.each_ref().map(|text| match text[..] {
        [0] => null(),
        _ => text.as_ptr(),
    });
    let mut information = Information {
        size: size_of::<Information>() as u32,
        mask: KEEP_PROCESS,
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
    // SAFETY: los textos acaban en nulo y duran hasta el final.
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
    let strange = ["aqui.txt", place, "https://example.com"];
    let strange = strange.map(|name| open("", name, "", place));
    println!("sin programa: {strange:?}");
    let refused = strange.iter().all(|one| *one == Err(NO_ASSOCIATION));
    check("abrir lo que no tiene programa", refused);

    let old = |file: &str| {
        let (file, arguments) = (wide(file), wide("/c exit"));
        // SAFETY: los textos acaban en nulo.
        unsafe { ShellExecuteW(0, null(), file.as_ptr(), arguments.as_ptr(), null(), 1) }
    };
    check(
        "abrir con la función antigua",
        old("cmd") > 32 && old("no-existe") == 2,
    );
    let _ = fs::remove_dir_all(folder);
}
