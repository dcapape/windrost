//! Los accesos directos: crearlos, leerlos y abrirlos.

use crate::{narrow, wide};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::{fs, mem};

type Object = *mut c_void;

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: usize, how: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        class: *const Id,
        outer: usize,
        context: u32,
        id: *const Id,
        target: *mut Object,
    ) -> i32;
    fn CoTaskMemFree(block: *mut u16);
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ShellExecuteExW(information: *mut Information) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: usize, time: u32) -> u32;
    fn CloseHandle(handle: usize) -> i32;
    fn lstrlenW(text: *const u16) -> i32;
}

/// `SHELLEXECUTEINFOW`.
#[repr(C)]
struct Information {
    size: u32,
    mask: u32,
    window: usize,
    verb: *const u16,
    file: *const u16,
    arguments: *const u16,
    folder: *const u16,
    show: i32,
    instance: usize,
    list: usize,
    class: usize,
    key: usize,
    hot_key: u32,
    icon: usize,
    process: usize,
}

#[repr(C)]
struct Id(u32, u16, u16, [u8; 8]);

/// Los identificadores de OLE solo cambian en el primer número.
const fn id(number: u32) -> Id {
    Id(number, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46])
}

const LINK_CLASS: Id = id(0x2_1401);
const LINK: Id = id(0x2_14F9);
const FILE: Id = id(0x10B);

macro_rules! call {
    ($object:expr, $index:expr $(, $kind:ty: $value:expr)*) => {{
        let table = *($object as *const *const usize);
        let function: unsafe extern "system" fn(Object $(, $kind)*) -> i32 =
            mem::transmute(*table.add($index));
        function($object $(, $value)*)
    }};
}

/// Las dos caras de un acceso directo nuevo.
unsafe fn create() -> [Object; 2] {
    let (mut link, mut file) = (null_mut(), null_mut());
    unsafe {
        let status = CoCreateInstance(&LINK_CLASS, 0, 1, &LINK, &mut link);
        assert!(status == 0, "ShellLink: {status:#x}");
        let status = call!(link, 0, *const Id: &FILE, *mut Object: &mut file);
        assert!(status == 0, "IPersistFile: {status:#x}");
    }
    [link, file]
}

unsafe fn release(objects: [Object; 2]) {
    for object in objects {
        unsafe { call!(object, 2) };
    }
}

unsafe fn put(link: Object, index: usize, text: &str) {
    unsafe { assert!(call!(link, index, *const u16: wide(text).as_ptr()) == 0) };
}

unsafe fn text(link: Object, index: usize) -> (i32, String) {
    let mut text = [0; 512];
    let status = unsafe { call!(link, index, *mut u16: text.as_mut_ptr(), i32: 512) };
    (status, narrow(&text))
}

/// Con el tamaño que se diga, y sin cambiar las variables si es `raw`.
unsafe fn path(link: Object, size: i32, raw: bool) -> (i32, String) {
    let mut text = [0; 512];
    let flags = if raw { 4 } else { 0 };
    let status =
        unsafe { call!(link, 3, *mut u16: text.as_mut_ptr(), i32: size, usize: 0, u32: flags) };
    (status, narrow(&text))
}

unsafe fn describe(link: Object, file: Object) {
    let (mut icon, mut index, mut key, mut show) = ([0; 512], -1, 0, 0);
    let mut current = null_mut();
    unsafe {
        let (path, texts) = (path(link, 512, false), [6, 8, 10].map(|i| text(link, i).1));
        call!(link, 16, *mut u16: icon.as_mut_ptr(), i32: 512, *mut i32: &mut index);
        call!(link, 12, *mut u16: &mut key);
        call!(link, 14, *mut i32: &mut show);
        let changed = call!(file, 4);
        let status = call!(file, 8, *mut *mut u16: &mut current);
        let icon = narrow(&icon);
        println!("acceso: {path:?} {texts:?} {icon:?} {index} {key:#x} {show}");
        let length = if current.is_null() {
            0
        } else {
            lstrlenW(current)
        };
        println!("  cambiado {changed}, archivo {status} {}", length > 0);
        CoTaskMemFree(current);
    }
}

pub fn run(folder: &Path) {
    let folder = folder.join("accesos");
    fs::create_dir(&folder).unwrap();
    let place = |name: &str| wide(folder.join(name).to_str().unwrap());
    let shell = r"C:\Windows\System32\cmd.exe";
    unsafe {
        CoInitializeEx(0, 2);
        let [link, file] = create();
        describe(link, file);
        for path_text in [
            r"C:\no\existe.exe",
            r#""C:\no\existe.exe""#,
            r"%SystemRoot%\System32\cmd.exe",
            "",
        ] {
            put(link, 20, path_text);
            let paths = [path(link, 512, false), path(link, 512, true)];
            println!("ruta: {paths:?} {:x?}", path(link, 5, false));
        }
        let load = |file, name: &str| {
            let name = place(name);
            call!(file, 5, *const u16: name.as_ptr(), u32: 0)
        };
        let save = |file, name: &str| {
            let name = place(name);
            call!(file, 6, *const u16: name.as_ptr(), i32: 1)
        };
        fs::write(folder.join("malo.lnk"), "hola").unwrap();
        println!(
            "sin archivo: {:#x} {:#x} {:#x}",
            load(file, "no-esta.lnk"),
            load(file, "malo.lnk"),
            save(file, r"no-esta\a.lnk"),
        );

        put(link, 20, r"%SystemRoot%\System32\cmd.exe");
        put(link, 7, "Una descripción: ★ 日本");
        put(link, 9, folder.to_str().unwrap());
        put(link, 11, "/c echo uno");
        call!(link, 17, *const u16: wide(shell).as_ptr(), i32: 3);
        call!(link, 13, u16: 0x641);
        call!(link, 15, i32: 3);
        println!("guardar: {:#x}", save(file, "prueba.lnk"));
        release([link, file]);

        let [link, file] = create();
        let status = load(file, "prueba.lnk");
        let same_folder = text(link, 8).1 == folder.to_str().unwrap();
        println!("cargar: {status:#x}, carpeta {same_folder}");
        put(link, 9, "");
        describe(link, file);
        println!(
            "destino: {:?} {}",
            path(link, 512, true),
            call!(link, 19, usize: 0, u32: 1)
        );
        release([link, file]);

        // Lo que se le pasa va detrás de lo que lleva, y se abre en su carpeta.
        let (name, more) = (place("prueba.lnk"), wide("dos> salida.txt"));
        let mut information = Information {
            size: size_of::<Information>() as u32,
            mask: 0x40,
            window: 0,
            verb: null(),
            file: name.as_ptr(),
            arguments: more.as_ptr(),
            folder: null(),
            show: 1,
            instance: 0,
            list: 0,
            class: 0,
            key: 0,
            hot_key: 0,
            icon: 0,
            process: 0,
        };
        let done = ShellExecuteExW(&mut information);
        WaitForSingleObject(information.process, 10_000);
        CloseHandle(information.process);
        let written = fs::read_to_string(folder.join("salida.txt")).unwrap_or_default();
        println!("abrir acceso: {done} {:?}", written.trim_end());
        CoUninitialize();
    }
}
