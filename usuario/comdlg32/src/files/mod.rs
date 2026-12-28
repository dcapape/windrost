//! Abrir y guardar: lo que pide el programa y lo que se le contesta.

mod folder;
mod names;
mod window;

pub use window::{
    Setup, folder, forget_folder, name, open_modern, rearrange, selection, set_cancel_label,
    set_extension, set_folder, set_labels, set_name,
};

use crate::dialog::{ended, give, length_in, read, units, write};
use crate::error::{BUFFER_TOO_SMALL, DIALOG_FAILURE, INVALID_NAME, STRUCT_SIZE, fail, set};
use crate::native::*;
use alloc::string::String;
use alloc::vec::Vec;
pub use names::is_within;
use names::{extension_start, name_start, parent, same};

/// `OPENFILENAMEW`. Con textos de un byte es igual, así que sirve para las dos formas.
#[repr(C)]
pub struct Asked {
    size: u32,
    owner: u64,
    instance: u64,
    filter: u64,
    custom_filter: u64,
    custom_size: u32,
    filter_index: u32,
    file: u64,
    file_size: u32,
    title: u64,
    title_size: u32,
    folder: u64,
    caption: u64,
    flags: u32,
    file_offset: u16,
    extension_offset: u16,
    extension: u64,
    data: u64,
    hook: Option<Procedure>,
    template: u64,
    reserved: u64,
    reserved_number: u32,
    flags_ex: u32,
}

/// Lo que medía antes de Windows 2000, sin los tres últimos campos.
const OLD_SIZE: usize = 136;

mod flag {
    pub const READ_ONLY: u32 = 0x1;
    pub const OVERWRITE: u32 = 0x2;
    pub const HIDE_READ_ONLY: u32 = 0x4;
    pub const KEEP_FOLDER: u32 = 0x8;
    pub const SHOW_HELP: u32 = 0x10;
    pub const HOOK: u32 = 0x20;
    pub const TEMPLATE: u32 = 0x40;
    pub const TEMPLATE_HANDLE: u32 = 0x80;
    pub const NO_VALIDATE: u32 = 0x100;
    pub const MULTIPLE: u32 = 0x200;
    pub const OTHER_EXTENSION: u32 = 0x400;
    pub const PATH_EXISTS: u32 = 0x800;
    pub const FILE_EXISTS: u32 = 0x1000;
    pub const CREATE: u32 = 0x2000;
    pub const NO_READ_ONLY: u32 = 0x8000;
    pub const EXPLORER: u32 = 0x8_0000;
    pub const SHOW_HIDDEN: u32 = 0x1000_0000;
}

/// Las señales de la forma nueva (`FOS_*`). Las que tienen las dos se escriben igual.
pub mod option {
    use super::flag;
    pub const OVERWRITE: u32 = flag::OVERWRITE;
    pub const KEEP_FOLDER: u32 = flag::KEEP_FOLDER;
    pub const PATH_EXISTS: u32 = flag::PATH_EXISTS;
    pub const FILE_EXISTS: u32 = flag::FILE_EXISTS;
    pub const NO_READ_ONLY: u32 = flag::NO_READ_ONLY;
    /// Se eligen carpetas.
    pub const FOLDERS: u32 = 0x20;
    pub const COMMON: u32 = OVERWRITE
        | KEEP_FOLDER
        | PATH_EXISTS
        | FILE_EXISTS
        | NO_READ_ONLY
        | flag::NO_VALIDATE
        | flag::MULTIPLE
        | flag::CREATE
        | flag::SHOW_HIDDEN;
}

/// La carpeta y el nombre de una ruta.
pub fn divided(path: &[u16]) -> (Option<Vec<u16>>, Vec<u16>) {
    (parent(path), path[name_start(path)..].to_vec())
}

/// Una línea de la lista de tipos: cómo se llama y qué nombres deja ver.
#[derive(Clone)]
pub struct Filter {
    pub label: Vec<u16>,
    pub patterns: Vec<u16>,
}

/// Lee parejas de textos hasta uno vacío, o hasta tener `most`.
unsafe fn read_filters(mut at: u64, narrow: bool, most: usize) -> Vec<Filter> {
    let mut filters = Vec::new();
    let unit = if narrow { 1 } else { 2 };
    if at == 0 {
        return filters;
    }
    let mut next = || unsafe {
        let text = read(at, narrow);
        // Se avanza por lo que ocupa en la memoria del programa.
        at += match narrow {
            true => core::ffi::CStr::from_ptr(at as *const _).count_bytes() as u64 + 1,
            false => (text.len() as u64 + 1) * unit,
        };
        text
    };
    while filters.len() < most {
        let label = next();
        if label.is_empty() {
            break;
        }
        let patterns = next();
        filters.push(Filter { label, patterns });
    }
    filters
}

fn is_valid(asked: *const Asked) -> bool {
    // SAFETY: si no es nulo, empieza por su tamaño.
    let size = match unsafe { asked.as_ref() } {
        Some(asked) => asked.size as usize,
        None => return false,
    };
    size == size_of::<Asked>() || size == OLD_SIZE
}

unsafe fn run(asked: *mut Asked, saves: bool, narrow: bool) -> i32 {
    if !is_valid(asked) {
        return fail(STRUCT_SIZE);
    }
    set(0);
    let (file, has_room) = unsafe { ((*asked).file, (*asked).file_size > 0) };
    let file = match has_room {
        true => unsafe { read(file, narrow) },
        false => Vec::new(),
    };
    let start = name_start(&file);
    if names::is_forbidden(&file) || names::has_wildcard(&file[..start]) {
        return fail(INVALID_NAME);
    }
    match window::open(asked, saves, narrow, &file) {
        None => fail(DIALOG_FAILURE),
        Some(chosen) => chosen as i32,
    }
}

/// Escribe lo elegido donde lo espera el programa. Si no cabe, deja cuánto hace falta y
/// devuelve que no.
unsafe fn fill(asked: &mut Asked, folder: &[u16], chosen: &[Vec<u16>], narrow: bool) -> bool {
    let is_explorer = asked.flags & flag::EXPLORER != 0;
    let length = |text: &[u16]| length_in(text, narrow);
    // Las piezas, separadas por nulos, o por espacios en el cuadro de antes.
    let mut content: Vec<u16> = Vec::new();
    match chosen {
        [path] => {
            content.extend(path);
            let name = name_start(path);
            asked.file_offset = length(&path[..name]) as u16;
            asked.extension_offset =
                extension_start(path).map_or(0, |at| length(&path[..at]) as u16);
            unsafe {
                give(
                    asked.title,
                    asked.title_size as usize,
                    &path[name..],
                    narrow,
                )
            };
        }
        _ => {
            let separator = if is_explorer { 0 } else { b' ' as u16 };
            content.extend(folder);
            for path in chosen {
                let name = match parent(path).is_some_and(|found| same(&found, folder)) {
                    true => &path[name_start(path)..],
                    false => path,
                };
                content.push(separator);
                content.extend(name);
            }
            asked.file_offset = length(folder) as u16 + 1;
            asked.extension_offset = 0;
            unsafe { give(asked.title, asked.title_size as usize, &[], narrow) };
        }
    }
    content.push(0);
    let several = chosen.len() > 1 && is_explorer;
    if several {
        content.push(0);
    }
    let needed = length(&content);
    if asked.file == 0 {
        return true;
    }
    if needed > asked.file_size as usize {
        set(BUFFER_TOO_SMALL);
        if asked.file_size >= 2 {
            // SAFETY: hay sitio para el número.
            unsafe { (asked.file as *mut u16).write_unaligned(needed as u16) };
            if !narrow && asked.file_size >= 2 {
                unsafe { (asked.file as *mut u16).add(1).write_unaligned(0) };
            }
        }
        return false;
    }
    unsafe {
        let end = write(asked.file, &content, narrow);
        // Quien pide varios lee hasta dos nulos seguidos, aunque haya uno.
        if !several && needed < asked.file_size as usize {
            write(end, &[0], narrow);
        }
    }
    true
}

macro_rules! open_dialogs {
    ($($name:ident($saves:literal, $narrow:literal);)*) => { $(
        pub unsafe extern "system" fn $name(asked: *mut Asked) -> i32 {
            unsafe { run(asked, $saves, $narrow) }
        }
    )* };
}

open_dialogs! {
    GetOpenFileNameW(false, false);
    GetOpenFileNameA(false, true);
    GetSaveFileNameW(true, false);
    GetSaveFileNameA(true, true);
}

/// Pide un programa para el cuadro de «Abrir con».
pub fn choose_program(owner: u64) -> Option<Vec<u16>> {
    const MUST_EXIST: u32 = 0x1000;
    let mut path = [0u16; 1024];
    let filter = units("Programas\0*.exe\0");
    let filter = ended(&filter);
    let folder = ended(&units("C:\\Apps"));
    let mut asked = Asked {
        size: size_of::<Asked>() as u32,
        owner,
        instance: 0,
        filter: filter.as_ptr() as u64,
        custom_filter: 0,
        custom_size: 0,
        filter_index: 1,
        file: path.as_mut_ptr() as u64,
        file_size: path.len() as u32,
        title: 0,
        title_size: 0,
        folder: folder.as_ptr() as u64,
        caption: 0,
        flags: MUST_EXIST | flag::HIDE_READ_ONLY | flag::KEEP_FOLDER,
        file_offset: 0,
        extension_offset: 0,
        extension: 0,
        data: 0,
        hook: None,
        template: 0,
        reserved: 0,
        reserved_number: 0,
        flags_ex: 0,
    };
    // SAFETY: todo lo que lleva vive hasta que se cierra.
    let accepted = unsafe { GetOpenFileNameW(&mut asked) } != 0;
    accepted.then(|| crate::dialog::until_end(&path).to_vec())
}

/// El nombre de una ruta. Si no cabe, devuelve cuánto hace falta.
unsafe fn file_title(path: u64, target: u64, size: u16, narrow: bool) -> i16 {
    const NOT_VALID: i16 = -10;
    let path = unsafe { read(path, narrow) };
    let path = path.strip_suffix(&[names::BAR]).unwrap_or(&path);
    let name = &path[name_start(path)..];
    if name.is_empty() || names::has_wildcard(name) {
        return NOT_VALID;
    }
    let needed = length_in(name, narrow) + 1;
    if needed > size as usize {
        return needed as i16;
    }
    unsafe { give(target, size as usize, name, narrow) };
    0
}

pub unsafe extern "system" fn GetFileTitleW(path: u64, target: u64, size: u16) -> i16 {
    unsafe { file_title(path, target, size, false) }
}

pub unsafe extern "system" fn GetFileTitleA(path: u64, target: u64, size: u16) -> i16 {
    unsafe { file_title(path, target, size, true) }
}

/// La carpeta en la que está el programa.
fn current_folder() -> Vec<u16> {
    let mut path = alloc::vec![0; 1024];
    // SAFETY: cabe lo que se dice.
    let count = unsafe { GetCurrentDirectoryW(1024, path.as_mut_ptr()) };
    path.truncate((count as usize).min(1024));
    path
}

fn enter_folder(path: &[u16]) {
    // SAFETY: el texto acaba en nulo.
    unsafe { SetCurrentDirectoryW(ended(path).as_ptr()) };
}

/// Una carpeta del usuario, por su número (`CSIDL`).
fn known_folder(which: i32) -> Option<Vec<u16>> {
    let mut path = [0; 260];
    // SAFETY: caben los 260 caracteres que pide la función.
    let status = unsafe { SHGetFolderPathW(0, which, 0, 0, path.as_mut_ptr()) };
    let path = crate::dialog::until_end(&path);
    (status == 0 && !path.is_empty()).then(|| path.to_vec())
}

fn shown(text: &[u16]) -> String {
    String::from_utf16_lossy(text)
}

fn everything() -> Vec<u16> {
    units("*.*")
}
