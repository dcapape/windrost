//! Identifier lists (`ITEMIDLIST`), file data and dropped files.

use crate::api::*;
use crate::files::Folder;
use std::fs;
use std::path::Path;

/// `FOLDERID_Windows`.
const WINDOWS: Guid = [
    0x04, 0xF4, 0x8B, 0xF3, 0x43, 0x1D, 0xF2, 0x42, 0x93, 0x05, 0x67, 0xDE, 0x0B, 0x28, 0xFC, 0x23,
];

unsafe fn parse(path: &str) -> (i32, u64) {
    let mut list = 7;
    let status =
        unsafe { SHParseDisplayName(w(path).as_ptr(), 0, &mut list, 0, std::ptr::null_mut()) };
    (status, list)
}

unsafe fn path_of(list: u64) -> (i32, String) {
    let mut target = room("sin tocar");
    let done = unsafe { SHGetPathFromIDListW(list, target.as_mut_ptr()) };
    (done, text(&target))
}

unsafe fn lists(root: &Path) {
    let own = root.to_string_lossy().into_owned();
    // The temporary path changes from one system to another.
    let hide = |path: String| path.replace(&own, "<carpeta>");
    unsafe {
        for name in [
            "carpeta",
            r"carpeta\archivo.txt",
            "no existe",
            r"no existe\nada",
            "CARPETA",
        ] {
            let (status, list) = parse(&format!(r"{own}\{name}"));
            if list == 0 {
                println!("{name}: {status:#x}");
                continue;
            }
            let (done, path) = path_of(list);
            println!("{name}: {status:#x}, {done} {}", hide(path));
            ILFree(list);
        }
        for path in ["", r"C:\", r"C:\Windows", "*?"] {
            let (status, list) = parse(path);
            let found = if list == 0 {
                (0, String::new())
            } else {
                path_of(list)
            };
            println!("«{path}»: {status:#x}, {}", found.0);
            ILFree(list);
        }

        let (_, parent) = parse(&own);
        let (_, folder) = parse(&format!(r"{own}\carpeta"));
        let (_, child) = parse(&format!(r"{own}\carpeta\archivo.txt"));
        let copy = ILClone(child);
        println!(
            "copia: igual {}, distinta {}, tamaño {}",
            ILIsEqual(child, copy),
            ILIsEqual(child, folder),
            ILGetSize(child) == ILGetSize(copy)
        );
        for (above, below, immediate) in [
            (parent, folder, 1),
            (parent, child, 1),
            (parent, child, 0),
            (child, parent, 0),
            (child, copy, 0),
            (child, copy, 1),
        ] {
            print!("{} ", ILIsParent(above, below, immediate));
        }
        println!("son los parentescos");
        let last = ILFindLastID(child);
        println!(
            "el último: {} de {}",
            ILGetSize(last) < ILGetSize(child),
            last > child
        );
        let whole = ILCombine(folder, last);
        println!(
            "juntas: {}, {}",
            ILIsEqual(whole, child),
            hide(path_of(whole).1)
        );
        let (left, right) = (ILCombine(0, folder), ILCombine(folder, 0));
        println!(
            "con nada: {} {}",
            ILIsEqual(left, folder),
            ILIsEqual(right, folder)
        );
        println!("nada: {} {} {}", ILGetSize(0), ILClone(0), ILCombine(0, 0));
        for list in [parent, folder, child, copy, whole, left, right, 0] {
            ILFree(list);
        }
        // An empty list is the desktop.
        let empty = 0u16;
        let empty = &raw const empty as u64;
        println!(
            "vacía: {}, último {}",
            ILGetSize(empty),
            ILFindLastID(empty) == empty
        );
        println!("ruta de nada: {:?}", path_of(0).0);
    }
}

unsafe fn known() {
    unsafe {
        for folder in [0, 0x05, 0x11, 0x24, 0x25, 0x26, 0xEE] {
            let mut list = 7;
            let status = SHGetSpecialFolderLocation(0, folder, &mut list);
            if list == 0 {
                println!("carpeta {folder:#x}: {status:#x}");
                continue;
            }
            let (done, path) = path_of(list);
            println!(
                "carpeta {folder:#x}: {status:#x}, {done} {}",
                !path.is_empty()
            );
            ILFree(list);
        }
        let (mut list, mut path) = (0, std::ptr::null_mut());
        let status = SHGetKnownFolderIDList(&WINDOWS, 0, 0, &mut list);
        SHGetKnownFolderPath(&WINDOWS, 0, 0, &mut path);
        let same = taken(path).unwrap_or_default().to_lowercase() == path_of(list).1.to_lowercase();
        println!("Windows: {status:#x}, la misma {same}");
        ILFree(list);
        let status = SHGetKnownFolderIDList(&[7; 16], 0, 0, &mut list);
        println!("desconocida: {status:#x}, {list}");
    }
}

fn information() -> FileInfo {
    FileInfo {
        icon: 0,
        index: 0,
        attributes: 0,
        name: [0; 260],
        kind: [0; 80],
    }
}

unsafe fn describe(root: &Path) {
    const ICON: u32 = 0x100;
    const NAME: u32 = 0x200;
    const TYPE: u32 = 0x400;
    const ATTRIBUTES: u32 = 0x800;
    const PROGRAM: u32 = 0x2000;
    const SMALL: u32 = 1;
    const BY_LIST: u32 = 8;
    const PRETEND: u32 = 0x10;
    /// Copy, move, delete…, file on the disk, folder and data.
    const COMPARED: u32 = 0x1 | 0x2 | 0x10 | 0x20 | 0x4000_0000 | 0x2000_0000 | 0x40_0000;
    let size = size_of::<FileInfo>() as u32;
    let own = root.to_string_lossy().into_owned();
    let ask = |path: &str, attributes: u32, flags: u32| {
        let mut target = information();
        let path = w(path);
        let result =
            unsafe { SHGetFileInfoW(path.as_ptr() as u64, attributes, &mut target, size, flags) };
        (result, target)
    };
    for name in [r"carpeta\archivo.txt", "carpeta", "raro.zzqq", "nada.zzqq"] {
        let path = format!(r"{own}\{name}");
        let (result, target) = ask(&path, 0, NAME | TYPE | ATTRIBUTES);
        println!(
            "{name}: {}, tipo {}, {:#x}",
            result,
            target.kind[0] != 0,
            target.attributes & COMPARED
        );
        if name.ends_with(".zzqq") {
            println!("  se ve «{}»", text(&target.name));
        }
        let (result, target) = ask(&path, 0, ICON | SMALL);
        println!("  icono: {result}, {}", target.icon != 0);
        if target.icon != 0 {
            unsafe { DestroyIcon(target.icon) };
        }
    }
    for (name, attributes) in [("inventado.zzqq", 0x80), ("inventada", 0x10)] {
        let (result, target) = ask(name, attributes, NAME | TYPE | PRETEND);
        let (seen, kind) = (text(&target.name), target.kind[0] != 0);
        println!("{name}: {result}, «{seen}», tipo {kind}");
        let (result, target) = ask(name, attributes, ICON | PRETEND);
        println!("  icono: {result}, {}", target.icon != 0);
        if target.icon != 0 {
            unsafe { DestroyIcon(target.icon) };
        }
    }
    let program = std::env::current_exe().unwrap_or_default();
    println!(
        "consola: {:#x}",
        ask(&program.to_string_lossy(), 0, PROGRAM).0
    );
    let file = format!(r"{own}\raro.zzqq");
    println!("no es programa: {:#x}", ask(&file, 0, PROGRAM).0);
    unsafe {
        let (_, list) = parse(&file);
        let mut target = information();
        let result = SHGetFileInfoW(list, 0, &mut target, size, NAME | BY_LIST);
        println!("por la lista: {result}, «{}»", text(&target.name));
        ILFree(list);
    }
}

unsafe fn stock() {
    let mut target = StockIcon {
        size: size_of::<StockIcon>() as u32,
        icon: 0,
        system_index: 0,
        index: 0,
        path: [0; 260],
    };
    const ICON: u32 = 0x100;
    unsafe {
        for icon in [0, 2, 3, 78, 79, 80] {
            target.icon = 0;
            let status = SHGetStockIconInfo(icon, ICON, &mut target);
            println!("icono {icon}: {status:#x}, {}", target.icon != 0);
            DestroyIcon(target.icon);
        }
        println!(
            "no hay tal icono: {:#x}",
            SHGetStockIconInfo(5000, ICON, &mut target)
        );
        target.size = 5;
        println!(
            "mal tamaño: {:#x}",
            SHGetStockIconInfo(0, ICON, &mut target)
        );
    }
}

/// Block like the one a program receives when files are dropped on it (`DROPFILES`).
unsafe fn dropped(wide: bool, outside: u32) -> u64 {
    let files = "C:\\uno.txt\0C:\\carpeta larga\\dos.txt\0\0";
    let mut block: Vec<u8> = Vec::new();
    for value in [20, 30, 40, outside, wide as u32] {
        block.extend(value.to_le_bytes());
    }
    match wide {
        true => block.extend(files.encode_utf16().flat_map(u16::to_le_bytes)),
        false => block.extend(files.bytes()),
    }
    unsafe {
        let handle = GlobalAlloc(0x42, block.len());
        let target = GlobalLock(handle);
        target.copy_from(block.as_ptr(), block.len());
        GlobalUnlock(handle);
        handle
    }
}

unsafe fn drops() {
    for (wide, outside) in [(true, 0), (false, 1)] {
        unsafe {
            let drop = dropped(wide, outside);
            let mut point = [0; 2];
            let inside = DragQueryPoint(drop, &mut point);
            let count = DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0);
            println!("soltados {count} en {point:?}, dentro {inside}");
            for index in 0..3 {
                let length = DragQueryFileW(drop, index, std::ptr::null_mut(), 0);
                let mut target = room("sin tocar");
                let copied = DragQueryFileW(drop, index, target.as_mut_ptr(), 300);
                let mut short = room("sin tocar");
                let cut = DragQueryFileW(drop, index, short.as_mut_ptr(), 6);
                println!(
                    "  {length}, {copied} «{}», {cut} «{}»",
                    text(&target),
                    text(&short)
                );
            }
            DragFinish(drop);
        }
    }
}

unsafe fn others() {
    unsafe {
        let mut name = std::ptr::null_mut();
        let status = GetCurrentProcessExplicitAppUserModelID(&mut name);
        println!("sin identificador: {status:#x}, {:?}", taken(name));
        let long = "x".repeat(200);
        for id in ["mi-os.Prueba", &long] {
            println!(
                "ponerlo: {:#x}",
                SetCurrentProcessExplicitAppUserModelID(w(id).as_ptr())
            );
        }
        GetCurrentProcessExplicitAppUserModelID(&mut name);
        println!("puesto: {:?}", taken(name));

        // Remove an icon that has not been added.
        let icon = NotifyIcon {
            size: size_of::<NotifyIcon>() as u32,
            window: 0,
            id: 77,
            flags: 0,
            rest: [0; 119],
        };
        println!("icono de aviso: {}", Shell_NotifyIconW(2, &icon));
        println!(
            "icono encima: {}",
            SHGetIconOverlayIndexW(std::ptr::null(), 0) != 0
        );
        // Notifies other programs and returns nothing.
        SHChangeNotify(0x2000, 5, w(r"C:\no existe").as_ptr() as u64, 0);

        const FAILED: i32 = 0x8007_0483_u32 as i32;
        for kind in [1, 4] {
            let (mut target, mut size) = (room(""), 500);
            let (extension, none) = (w(".zzqq"), std::ptr::null());
            let (from, into) = (extension.as_ptr(), target.as_mut_ptr());
            // Without an association, and without settling for the program that asks which one to
            // use.
            const IGNORE_UNKNOWN: u32 = 0x400;
            let status = AssocQueryStringW(IGNORE_UNKNOWN, kind, from, none, into, &mut size);
            println!("asociación {kind}: {}", status == FAILED);
        }
    }
}

pub fn run() {
    let folder = Folder::new("elementos");
    let root = &folder.0;
    fs::create_dir(root.join("carpeta")).expect("crear");
    fs::write(root.join(r"carpeta\archivo.txt"), "datos").expect("escribir");
    fs::write(root.join("raro.zzqq"), "datos").expect("escribir");
    // SAFETY: each test passes valid pointers.
    unsafe {
        lists(root);
        known();
        describe(root);
        stock();
        drops();
        others();
    }
}
