//! Copying, moving, renaming and deleting with `SHFileOperationW`, and creating folders.

use crate::api::*;
use std::ffi::c_char;
use std::fs;
use std::path::{Path, PathBuf};

const MOVE: u32 = 1;
const COPY: u32 = 2;
const DELETE: u32 = 3;
const RENAME: u32 = 4;

const MANY_TARGETS: u16 = 1;
const RENAME_ON_COLLISION: u16 = 8;
const FILES_ONLY: u16 = 0x80;
const NO_RECURSION: u16 = 0x1000;
/// Without windows of any kind: no progress, no questions, no errors.
const QUIET: u16 = 0x4 | 0x10 | 0x200 | 0x400;

/// Folder of its own, which is deleted even if the test fails.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("mi-os-{name}-{}", std::process::id()));
        fs::create_dir(&folder).expect("no se puede crear la carpeta de la prueba");
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn list(folder: &Path, depth: usize) {
    let mut entries: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        print!("{:1$}{name}", "", depth * 2 + 2);
        if path.is_dir() {
            println!("\\");
            list(&path, depth + 1);
        } else {
            println!(" = {:?}", fs::read_to_string(&path).unwrap_or_default());
        }
    }
}

/// List of paths separated by nulls and ending in two.
pub fn many(root: &Path, names: &[&str]) -> Vec<u16> {
    let mut all = Vec::new();
    for name in names {
        all.extend(w(&root.join(name).to_string_lossy()));
    }
    all.push(0);
    all
}

fn operate(root: &Path, title: &str, action: u32, from: &[&str], to: &[&str], flags: u16) {
    let (from, to) = (many(root, from), many(root, to));
    let mut operation = FileOperation {
        window: 0,
        action,
        from: from.as_ptr(),
        to: to.as_ptr(),
        flags: flags | QUIET,
        aborted: 7,
        mappings: 0,
        title: 0,
    };
    // SAFETY: the lists last for the whole call.
    let result = unsafe { SHFileOperationW(&mut operation) };
    println!("{title}: {result:#x}, cancelado {}", operation.aborted);
    list(root, 0);
}

fn fill(root: &Path) {
    for folder in ["origen", r"origen\dentro", "destino"] {
        fs::create_dir(root.join(folder)).expect("crear");
    }
    for (name, data) in [
        ("uno.txt", "1"),
        ("dos.txt", "2"),
        (r"origen\tres.txt", "3"),
        (r"origen\cuatro.log", "4"),
        (r"origen\dentro\cinco.txt", "5"),
    ] {
        fs::write(root.join(name), data).expect("escribir");
    }
}

fn operations(root: &Path) {
    fill(root);
    let run = |title: &str, action, from: &[&str], to: &[&str], flags| {
        operate(root, title, action, from, to, flags);
    };
    run("copiar a una carpeta", COPY, &["uno.txt"], &["destino"], 0);
    run(
        "copiar con otro nombre",
        COPY,
        &["uno.txt"],
        &["copia.txt"],
        0,
    );
    fs::write(root.join("uno.txt"), "1 cambiado").expect("escribir");
    run("copiar encima", COPY, &["uno.txt"], &["copia.txt"], 0);
    run("copiar una carpeta", COPY, &["origen"], &["destino"], 0);
    run(
        "copiar varios",
        COPY,
        &["uno.txt", "dos.txt"],
        &["nueva"],
        0,
    );
    run(
        "copiar por modelo",
        COPY,
        &[r"origen\*.txt"],
        &["modelo"],
        0,
    );
    let only = FILES_ONLY;
    run("solo archivos", COPY, &[r"origen\*.*"], &["archivos"], only);
    run("sin entrar", COPY, &[r"origen\*"], &["llano"], NO_RECURSION);
    run(
        "a una carpeta que no existe",
        COPY,
        &["dos.txt"],
        &[r"x\y\dos.txt"],
        0,
    );
    let targets = [r"destino\a.txt", r"destino\b.txt"];
    run(
        "cada uno a su sitio",
        COPY,
        &["uno.txt", "dos.txt"],
        &targets,
        MANY_TARGETS,
    );
    run(
        "borrar varios",
        DELETE,
        &["nueva", "modelo", "llano", "archivos", "x"],
        &[],
        0,
    );
    run("mover un archivo", MOVE, &["dos.txt"], &["destino"], 0);
    run(
        "mover una carpeta",
        MOVE,
        &[r"destino\origen"],
        &["movida"],
        0,
    );
    run("mover encima", MOVE, &["uno.txt"], &[r"destino\uno.txt"], 0);
    run("juntar carpetas", COPY, &[r"origen\*"], &["movida"], 0);
    run("renombrar", RENAME, &["copia.txt"], &["renombrado.txt"], 0);
    run("renombrar una carpeta", RENAME, &["movida"], &["otra"], 0);
    run("borrar por modelo", DELETE, &[r"destino\*.txt"], &[], 0);
    run("borrar una carpeta", DELETE, &["otra"], &[], 0);
    run("borrar lo que no hay", DELETE, &["no existe"], &[], 0);
    run("borrar un modelo vacío", DELETE, &["*.nada"], &[], 0);
    run(
        "copiar lo que no hay",
        COPY,
        &["no existe"],
        &["destino"],
        0,
    );
    run("mover lo que no hay", MOVE, &["no existe"], &["destino"], 0);
    run(
        "renombrar lo que no hay",
        RENAME,
        &["no existe"],
        &["algo"],
        0,
    );
    run(
        "copiar sobre sí mismo",
        COPY,
        &["renombrado.txt"],
        &["renombrado.txt"],
        0,
    );
    run(
        "copiar dentro de sí misma",
        COPY,
        &["origen"],
        &[r"origen\dentro"],
        0,
    );
    run(
        "mover dentro de sí misma",
        MOVE,
        &["origen"],
        &[r"origen\dentro"],
        0,
    );
    run("acción desconocida", 9, &["origen"], &["destino"], 0);
}

/// The name of the copy depends on the language: they are only counted.
fn collisions(root: &Path) {
    for (name, data) in [("a.txt", "a"), ("b.txt", "b")] {
        fs::write(root.join(name), data).expect("escribir");
    }
    let (from, to) = (many(root, &["a.txt"]), many(root, &["b.txt"]));
    for action in [COPY, COPY, MOVE] {
        let mut operation = FileOperation {
            window: 0,
            action,
            from: from.as_ptr(),
            to: to.as_ptr(),
            flags: QUIET | RENAME_ON_COLLISION,
            aborted: 7,
            mappings: 0,
            title: 0,
        };
        // SAFETY: the lists last for the whole call.
        let result = unsafe { SHFileOperationW(&mut operation) };
        let count = fs::read_dir(root).map_or(0, Iterator::count);
        let kept = fs::read_to_string(root.join("b.txt")).unwrap_or_default();
        println!("sin pisar: {result:#x}, {count} archivos, sigue «{kept}»");
    }
}

/// `SHCreateDirectory` can only be requested by its number.
fn folders(root: &Path) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcAddress(module: u64, name: *const c_char) -> u64;
        fn LoadLibraryA(name: *const c_char) -> u64;
    }
    // SAFETY: it is the function that Microsoft documents with that number.
    let create: unsafe extern "system" fn(u64, *const u16) -> i32 = unsafe {
        let address = GetProcAddress(LoadLibraryA(c"shell32.dll".as_ptr()), 165 as *const c_char);
        std::mem::transmute(address)
    };
    fs::write(root.join("archivo"), "").expect("escribir");
    for name in [
        "una",
        "una",
        r"varias\de\golpe",
        "archivo",
        r"archivo\dentro",
        r"barra\",
    ] {
        let path = w(&root.join(name).to_string_lossy());
        println!("crear {name}: {}", unsafe { create(0, path.as_ptr()) });
    }
    let relative = unsafe { create(0, w("relativa").as_ptr()) };
    println!("crear una relativa: {relative}");
    list(root, 0);
    for name in ["una", "archivo", "nada", r"una\..\una", ""] {
        let path = w(&root.join(name).to_string_lossy());
        let (exists, folder) = unsafe {
            (
                PathFileExistsW(path.as_ptr()),
                PathIsDirectoryW(path.as_ptr()),
            )
        };
        println!("«{name}» existe {exists}, carpeta {folder:#x}");
    }
}

pub fn run() {
    operations(&Folder::new("operaciones").0);
    collisions(&Folder::new("choques").0);
    folders(&Folder::new("carpetas").0);
}
