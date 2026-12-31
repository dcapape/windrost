//! The Recycle Bin, the properties of a file and the folder window. Only for windrost: it empties the
//! Recycle Bin, which on Windows belongs to whoever is in front of it.

#![allow(non_snake_case)]

use crate::api::*;
use crate::files::{Folder, many};
use crate::lazy::lazy;
use std::path::{Path, PathBuf};
use std::{fs, ptr};

lazy! { c"shell32.dll":
    fn SHBindToFolderIDListParent(folder: u64, list: u64, id: *const Guid, target: *mut u64, last: *mut u64) -> i32;
    fn SHCreateItemFromParsingName(name: *const u16, context: u64, id: *const Guid, target: *mut u64) -> i32;
    fn SHCreateItemFromRelativeName(parent: u64, name: *const u16, context: u64, id: *const Guid, target: *mut u64) -> i32;
    fn SHCreateItemWithParent(parent: u64, folder: u64, child: u64, id: *const Guid, target: *mut u64) -> i32;
    fn SHEmptyRecycleBinW(window: u64, root: *const u16, flags: u32) -> i32;
    fn SHEvaluateSystemCommandTemplate(template: *const u16, program: *mut *mut u16, line: *mut *mut u16, rest: *mut *mut u16) -> i32;
    fn SHFormatDrive(window: u64, drive: u32, kind: u32, how: u32) -> u32;
    fn SHGetFolderPathEx(id: *const Guid, flags: u32, token: u64, target: *mut u16, size: u32) -> i32;
    fn SHGetNewLinkInfoW(to: *const u16, folder: *const u16, target: *mut u16, copy: *mut i32, flags: u32) -> i32;
    fn SHGetPropertyStoreFromParsingName(name: *const u16, context: u64, flags: u32, id: *const Guid, target: *mut u64) -> i32;
    fn SHObjectProperties(window: u64, kind: u32, name: *const u16, page: u64) -> i32;
    fn SHOpenFolderAndSelectItems(folder: u64, count: u32, children: *const u64, flags: u32) -> i32;
    fn SHPathPrepareForWriteW(window: u64, enable: u64, path: *const u16, flags: u32) -> i32;
    fn SHQueryRecycleBinW(root: *const u16, target: *mut Bin) -> i32;
    fn ShellAboutW(window: u64, application: *const u16, other: *const u16, icon: u64) -> i32;
    fn ShellExecuteW(window: u64, verb: *const u16, file: *const u16, rest: *const u16, folder: *const u16, show: i32) -> u64;
}

lazy! { c"gdi32.dll":
    fn DeleteObject(object: u64) -> i32;
    fn GetObjectW(object: u64, size: i32, target: *mut [u32; 8]) -> i32;
}

lazy! { c"user32.dll":
    fn FindWindowW(class: *const u16, title: *const u16) -> u64;
    fn GetWindowTextW(window: u64, target: *mut u16, size: i32) -> i32;
    fn PostMessageW(window: u64, message: u32, wide: u64, long: u64) -> i32;
}

/// `SHQUERYRBINFO`.
#[repr(C)]
#[derive(Default)]
pub struct Bin {
    size: u32,
    bytes: i64,
    count: i64,
}

type Object = unsafe extern "system" fn(u64, *const Guid, *mut u64) -> i32;
type Handler = unsafe extern "system" fn(u64, u64, *const Guid, *const Guid, *mut u64) -> i32;
type Next = unsafe extern "system" fn(u64, u32, *mut u64, *mut u32) -> i32;
type Name = unsafe extern "system" fn(u64, u32, *mut *mut u16) -> i32;

const DELETE: u32 = 3;
const UNDO: u16 = 0x40;
const QUIET: u16 = 0x4 | 0x10 | 0x200 | 0x400;
const BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

const fn id(first: u32, second: u16, third: u16, rest: [u8; 8]) -> Guid {
    let (a, b, c) = (
        first.to_le_bytes(),
        second.to_le_bytes(),
        third.to_le_bytes(),
    );
    [
        a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], rest[0], rest[1], rest[2], rest[3],
        rest[4], rest[5], rest[6], rest[7],
    ]
}

const ITEM: Guid = id(
    0x43826D1E,
    0xE718,
    0x42EE,
    [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
);
const ITEM_2: Guid = id(
    0x7E9FB0D3,
    0x919F,
    0x4307,
    [0xAB, 0x2E, 0x9B, 0x18, 0x60, 0x31, 0x0C, 0x93],
);
const IMAGES: Guid = id(
    0xBCC18B79,
    0xBA16,
    0x442F,
    [0x80, 0xC4, 0x8A, 0x59, 0xC3, 0x0C, 0x46, 0x3B],
);
const ALL_ITEMS: Guid = id(
    0x70629033,
    0xE363,
    0x4A28,
    [0xA5, 0x67, 0x0D, 0xB7, 0x80, 0x06, 0xE6, 0xD7],
);
const ENUM_ITEMS: Guid = id(
    0x94F60519,
    0x2850,
    0x4924,
    [0xAA, 0x5A, 0xD1, 0x5E, 0x84, 0x86, 0x80, 0x39],
);
const STORE: Guid = id(
    0x886D8EEB,
    0x8CF2,
    0x4446,
    [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
);
const FOLDER: Guid = id(0x214E6, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const DOCUMENTS: Guid = id(
    0xFDD39AD0,
    0x238F,
    0x46AF,
    [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7],
);
/// The normal properties of a file and those of what has been deleted.
const STORAGE: Guid = id(
    0xB725F130,
    0x47EF,
    0x101A,
    [0xA5, 0xF1, 0x02, 0x60, 0x8C, 0x9E, 0xEB, 0xAC],
);
const DELETED: Guid = id(
    0x9B174B33,
    0x40FF,
    0x11D2,
    [0xA2, 0x7E, 0x00, 0xC0, 0x4F, 0xC3, 0x08, 0x71],
);

fn count() -> (i64, i64) {
    let mut bin = Bin {
        size: size_of::<Bin>() as u32,
        ..Default::default()
    };
    // SAFETY: it carries its size.
    let status = unsafe { SHQueryRecycleBinW(ptr::null(), &mut bin) };
    assert_eq!(status, 0, "consultar la papelera");
    (bin.count, bin.bytes)
}

fn operate(root: &Path, action: u32, names: &[&str], flags: u16) {
    let from = many(root, names);
    let mut operation = FileOperation {
        window: 0,
        action,
        from: from.as_ptr(),
        to: ptr::null(),
        flags: flags | QUIET,
        aborted: 0,
        mappings: 0,
        title: 0,
    };
    // SAFETY: the lists last for the whole call.
    let status = unsafe { SHFileOperationW(&mut operation) };
    println!("borrar {names:?}: {status:#x}, hay {:?}", count());
}

/// What is known by its name, as an `IShellItem` or as another of its interfaces.
fn item(name: &str, id: &Guid) -> u64 {
    let (name, mut found) = (w(name), 0);
    // SAFETY: the text ends in a null.
    let status = unsafe { SHCreateItemFromParsingName(name.as_ptr(), 0, id, &mut found) };
    assert_eq!(status, 0, "elemento");
    found
}

unsafe fn name(item: u64, how: u32) -> String {
    let mut name = ptr::null_mut();
    unsafe {
        let status = method::<Name>(item, 5)(item, how, &mut name);
        taken(name).unwrap_or_else(|| format!("{status:#x}"))
    }
}

unsafe fn property(item: u64, group: Guid, number: u32) -> String {
    type Text = unsafe extern "system" fn(u64, *const (Guid, u32), *mut *mut u16) -> i32;
    let mut value = ptr::null_mut();
    unsafe {
        let status = method::<Text>(item, 17)(item, &(group, number), &mut value);
        taken(value).unwrap_or_else(|| format!("{status:#x}"))
    }
}

/// What is in the Recycle Bin, with its former name, where it was and where it is now.
fn inside(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let place = root.to_string_lossy();
    // SAFETY: each object is released once.
    unsafe {
        let bin = item(BIN, &ITEM);
        println!("papelera: «{}» «{}»", name(bin, 0), name(bin, 0x8002_8000));
        let mut all = 0;
        let status = method::<Handler>(bin, 3)(bin, 0, &ENUM_ITEMS, &ALL_ITEMS, &mut all);
        println!("recorrer: {status:#x}");
        let mut one = 0;
        while method::<Next>(all, 3)(all, 1, &mut one, ptr::null_mut()) == 0 {
            let mut full = 0;
            method::<Object>(one, 0)(one, &ITEM_2, &mut full);
            let path = name(one, 0x8005_8000);
            let origin = property(full, DELETED, 2).replace(&*place, "<raíz>");
            println!(
                "  «{}» de «{origin}», {} bytes, {}",
                name(one, 0),
                property(full, STORAGE, 12),
                path.starts_with(r"C:\$Recycle.Bin\S-1-"),
            );
            found.push(PathBuf::from(path));
            release(full);
            release(one);
        }
        release(all);
        release(bin);
    }
    found
}

/// Returns something to its place, with the Recycle Bin menu.
fn restore(path: &Path) {
    type Things =
        unsafe extern "system" fn(u64, u64, u32, *const u64, *const Guid, u64, *mut u64) -> i32;
    type Invoke = unsafe extern "system" fn(u64, *const [u64; 7]) -> i32;
    const MENU: Guid = id(0x214E4, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    let full = w(&path.to_string_lossy());
    // SAFETY: each object and each list is released once.
    unsafe {
        let (mut list, mut folder, mut last, mut menu) = (0, 0, 0, 0);
        SHParseDisplayName(full.as_ptr(), 0, &mut list, 0, ptr::null_mut());
        SHBindToFolderIDListParent(0, list, &FOLDER, &mut folder, &mut last);
        let status = method::<Things>(folder, 10)(folder, 0, 1, &last, &MENU, 0, &mut menu);
        let verb = c"undelete".as_ptr() as u64;
        let command = [56, 0, verb, 0, 0, 1, 0];
        let done = method::<Invoke>(menu, 4)(menu, &command);
        println!("restaurar: {status:#x} {done:#x}, hay {:?}", count());
        release(menu);
        release(folder);
        ILFree(list);
    }
}

fn bin(root: &Path) {
    // Whatever was there before gets in the way.
    let empty = || unsafe { SHEmptyRecycleBinW(0, ptr::null(), 7) };
    empty();
    println!("vacía: {:?}, otra vez {:#x}", count(), empty());
    fs::create_dir_all(root.join(r"carpeta\dentro")).expect("crear");
    for (name, data) in [
        ("uno.txt", "uno"),
        ("dos.txt", "dos dos"),
        (r"carpeta\a.txt", "aaaa"),
        (r"carpeta\dentro\b.txt", "bb"),
    ] {
        fs::write(root.join(name), data).expect("escribir");
    }
    operate(root, DELETE, &["uno.txt", "carpeta"], UNDO);
    operate(root, DELETE, &["dos.txt"], 0);
    let found = inside(root);
    // The former place is already taken: it is returned with another name or it asks.
    for path in &found {
        restore(path);
    }
    for name in ["uno.txt", r"carpeta\a.txt", r"carpeta\dentro\b.txt"] {
        println!("  {name}: {:?}", fs::read_to_string(root.join(name)).ok());
    }
    operate(root, DELETE, &["uno.txt"], UNDO);
    println!("vaciar: {:#x}, hay {:?}", empty(), count());
}

/// The properties, the image and the items made in other ways.
fn properties(root: &Path) {
    type Image = unsafe extern "system" fn(u64, u64, u32, *mut u64) -> i32;
    type Value = unsafe extern "system" fn(u64, *const (Guid, u32), *mut [u64; 3]) -> i32;
    type Count = unsafe extern "system" fn(u64, *mut u32) -> i32;
    let path = root.join("datos.txt");
    fs::write(&path, "12345").expect("escribir");
    let full = path.to_string_lossy();
    let (full, folder) = (w(&full), w(&root.to_string_lossy()));
    // SAFETY: each object is released once.
    unsafe {
        let own = item(&path.to_string_lossy(), &ITEM_2);
        println!(
            "propiedades: «{}», {} bytes",
            property(own, STORAGE, 10),
            property(own, STORAGE, 12)
        );
        let (mut images, mut bitmap, mut facts) = (0, 0, [0; 8]);
        method::<Object>(own, 0)(own, &IMAGES, &mut images);
        let status = method::<Image>(images, 3)(images, 48 << 32 | 48, 4, &mut bitmap);
        GetObjectW(bitmap, 32, &mut facts);
        println!("imagen: {status:#x}, {} x {}", facts[1], facts[2]);
        DeleteObject(bitmap);
        release(images);
        release(own);

        let mut store = 0;
        let status = SHGetPropertyStoreFromParsingName(full.as_ptr(), 0, 0, &STORE, &mut store);
        let (mut many, mut value) = (0, [0; 3]);
        method::<Count>(store, 3)(store, &mut many);
        method::<Value>(store, 5)(store, &(STORAGE, 12), &mut value);
        println!(
            "almacén: {status:#x}, hay {}, tamaño {}",
            many > 5,
            value[1]
        );
        release(store);

        let parent = item(&root.to_string_lossy(), &ITEM);
        let (mut one, name_only) = (0, w("datos.txt"));
        let status = SHCreateItemFromRelativeName(parent, name_only.as_ptr(), 0, &ITEM, &mut one);
        println!("por el nombre: {status:#x} «{}»", name(one, 0));
        release(one);
        release(parent);
        let (mut list, mut one) = (0, 0);
        SHParseDisplayName(folder.as_ptr(), 0, &mut list, 0, ptr::null_mut());
        let mut child = 0;
        SHParseDisplayName(full.as_ptr(), 0, &mut child, 0, ptr::null_mut());
        let status = SHCreateItemWithParent(list, 0, ILFindLastID(child), &ITEM, &mut one);
        println!("por la carpeta: {status:#x} «{}»", name(one, 0));
        release(one);
        ILFree(child);
        ILFree(list);

        let mut found = [0; 260];
        let status = SHGetFolderPathEx(&DOCUMENTS, 0, 0, found.as_mut_ptr(), 260);
        println!(
            "documentos: {status:#x} {}",
            text(&found).ends_with("Documents")
        );
        let mut copy = 7;
        let done = SHGetNewLinkInfoW(
            full.as_ptr(),
            folder.as_ptr(),
            found.as_mut_ptr(),
            &mut copy,
            0,
        );
        let link = text(&found);
        println!(
            "acceso: {done} {copy} «{}»",
            link.rsplit('\\').next().unwrap_or("")
        );
        let template = w(r#""C:\Windows\explorer.exe" -a "%1""#);
        let (mut program, mut line, mut rest) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        let status =
            SHEvaluateSystemCommandTemplate(template.as_ptr(), &mut program, &mut line, &mut rest);
        let texts = [program, line, rest].map(|text| taken(text).unwrap_or_default());
        println!("orden: {status:#x} {texts:?}");
        let new = root.join(r"nueva\otra");
        let wide = w(&new.to_string_lossy());
        let missing = SHPathPrepareForWriteW(0, 0, wide.as_ptr(), 0);
        let made = SHPathPrepareForWriteW(0, 0, wide.as_ptr(), 1);
        println!("preparar: {missing:#x} {made:#x} {}", new.is_dir());
    }
}

/// Waits for there to be a folder window, and closes it when told.
fn wait_window(open: bool) -> u64 {
    let class = w("CabinetWClass");
    for _ in 0..600 {
        // SAFETY: the text ends in a null.
        let window = unsafe { FindWindowW(class.as_ptr(), ptr::null()) };
        if (window != 0) == open {
            return window;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    0
}

/// The folder window, in another process.
fn windows(root: &Path) {
    const CLOSE: u32 = 0x10;
    let close = |title: &str| {
        let window = wait_window(true);
        let mut found = [0; 260];
        // Let it finish drawing.
        std::thread::sleep(std::time::Duration::from_secs(1));
        // SAFETY: caben 260 letras.
        unsafe { GetWindowTextW(window, found.as_mut_ptr(), 260) };
        println!("{title}: «{}»", text(&found));
        // And let its picture be taken.
        std::thread::sleep(std::time::Duration::from_secs(4));
        // SAFETY: no lleva punteros.
        unsafe { PostMessageW(window, CLOSE, 0, 0) };
        println!("cerrada: {}", wait_window(false) == 0);
    };
    let (path, file) = (w(&root.to_string_lossy()), root.join("datos.txt"));
    // SAFETY: the texts end in a null.
    unsafe {
        let null = ptr::null();
        let done = ShellExecuteW(0, null, path.as_ptr(), null, null, 1);
        println!("abrir la carpeta: {}", done > 32);
        close("ventana 1");
        let (mut list, name) = (0, w(&file.to_string_lossy()));
        SHParseDisplayName(name.as_ptr(), 0, &mut list, 0, ptr::null_mut());
        let status = SHOpenFolderAndSelectItems(list, 0, ptr::null(), 0);
        println!("enseñar un archivo: {status:#x}");
        ILFree(list);
        close("ventana 2");
        let bin = w(BIN);
        let done = ShellExecuteW(0, null, bin.as_ptr(), null, null, 1);
        println!("abrir la papelera: {}", done > 32);
        close("ventana 3");
        println!("cuadro 1");
        let done = SHObjectProperties(0, 2, name.as_ptr(), 0);
        println!("propiedades: {done}");
        // It has its own thread: it waits for it to be closed.
        let title = w("Propiedades: datos.txt");
        let is_open = || FindWindowW(ptr::null(), title.as_ptr()) != 0;
        let wait = |open: bool| {
            let mut turns = (0..400).take_while(|_| is_open() != open);
            turns
                .by_ref()
                .for_each(|_| std::thread::sleep(std::time::Duration::from_millis(50)));
            is_open() == open
        };
        println!("se abre y se cierra: {}", wait(true) && wait(false));
        println!("cuadro 2");
        let (application, other) = (w("Prueba"), w("Una prueba de mi-os"));
        println!(
            "acerca de: {}",
            ShellAboutW(0, application.as_ptr(), other.as_ptr(), 0)
        );
        println!("cuadro 3");
        println!("formatear: {:#x}", SHFormatDrive(0, 2, 0xFFFF, 0));
    }
}

pub fn run() {
    // SAFETY: it has no requirements.
    unsafe { OleInitialize(0) };
    let root = Folder::new("papelera");
    bin(&root.0);
    properties(&root.0);
    windows(&root.0);
    // SAFETY: it goes with the one above.
    unsafe { OleUninitialize() };
}
