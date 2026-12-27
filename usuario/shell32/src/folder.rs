//! Una carpeta como objeto (`IShellFolder`) y el menú de lo que hay en ella
//! (`IContextMenu`). Los exploradores enseñan ese menú con lo suyo delante, así que solo
//! lleva lo que no pueden saber hacer ellos: abrir y elegir con qué.

use crate::data::{DATA_OBJECT, of_files};
use crate::execute::open_file;
use crate::item::hand_over;
use crate::items::{self, Place, content, elements, give, resolve};
use crate::lazy::lazy;
use crate::object::{Object, Table, guid, interface, query};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, S_OK, paths};
use alloc::vec::Vec;

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const FOLDER: u128 = interface(0x214E6);
const MENU: u128 = interface(0x214E4);

lazy! { c"user32.dll":
    fn InsertMenuW(menu: u64, before: u32, flags: u32, id: u64, text: *const u16) -> i32;
    fn SetMenuDefaultItem(menu: u64, item: u32, by_position: u32) -> i32;
}

/// Una carpeta, con su lista de identificadores.
type Folder = Object<Vec<u8>>;

static FOLDER_TABLE: Table<13> = Table([
    folder_query as *const (),
    Folder::add_reference as *const (),
    Folder::release as *const (),
    folder_parse as *const (),
    folder_contents as *const (),
    folder_open as *const (),
    folder_storage as *const (),
    folder_compare as *const (),
    folder_view as *const (),
    folder_attributes as *const (),
    folder_object as *const (),
    folder_name as *const (),
    folder_rename as *const (),
]);

fn new_folder(list: &[u8]) -> u64 {
    Folder::create(&FOLDER_TABLE, list.to_vec())
}

unsafe extern "system" fn folder_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[FOLDER]) }
}

/// Qué nombra una lista que empieza en esta carpeta.
unsafe fn place_in(this: u64, child: *const u8) -> Option<Place> {
    let own = &unsafe { Folder::at(this) }.data[..];
    let list = [own, unsafe { content(child) }, &[0, 0]].concat();
    unsafe { resolve(list.as_ptr()) }
}

unsafe extern "system" fn folder_parse(
    this: u64,
    _owner: u64,
    _context: u64,
    name: *const u16,
    _used: *mut u32,
    target: *mut *mut u8,
    attributes: *mut u32,
) -> i32 {
    if name.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = core::ptr::null_mut();
        let own = &Folder::at(this).data[..];
        let name = units(name);
        let path = match place_in(this, core::ptr::null()) {
            Some(Place::Path(folder)) => {
                let bar: &[u16] = match folder.last() {
                    Some(&BACKSLASH) => &[],
                    _ => &[BACKSLASH],
                };
                [&folder, bar, name].concat()
            }
            Some(_) => name.to_vec(),
            None => return E_FAIL,
        };
        let whole = match items::from_path(&path) {
            Ok(whole) => whole,
            Err(status) => return status,
        };
        if !attributes.is_null() {
            *attributes &= resolve([&whole[..], &[0, 0]].concat().as_ptr())
                .map_or(0, |place| crate::info::shell_attributes(&place));
        }
        give(target, whole.strip_prefix(own).unwrap_or(&whole))
    }
}

/// Las listas de lo que hay dentro no se dan: quien las quiere lee la carpeta.
unsafe extern "system" fn folder_contents(_: u64, _: u64, _: u32, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

unsafe extern "system" fn folder_open(
    this: u64,
    child: *const u8,
    _context: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() || child.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let list = [&Folder::at(this).data[..], content(child)].concat();
        hand_over(new_folder(&list), id, target)
    }
}

unsafe extern "system" fn folder_storage(
    _: u64,
    _: *const u8,
    _: u64,
    _: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

extern "system" fn folder_compare(_: u64, _: u64, _: u64, _: u64) -> i32 {
    E_NOTIMPL
}

/// Lo que es de la carpeta entera: su menú, en el que aquí no hay nada.
unsafe extern "system" fn folder_view(_: u64, _owner: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        if guid(id) != MENU {
            return E_NOINTERFACE;
        }
        *target = Menu::create(&MENU_TABLE, Vec::new());
    }
    S_OK
}

extern "system" fn folder_attributes(_: u64, _: u32, _: u64, _: u64) -> i32 {
    E_NOTIMPL
}

/// Varias cosas de la carpeta, como datos o con su menú.
unsafe extern "system" fn folder_object(
    this: u64,
    _owner: u64,
    count: u32,
    children: *const *const u8,
    id: *const u8,
    _reserved: u64,
    target: *mut u64,
) -> i32 {
    if target.is_null() || children.is_null() || count == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let children = core::slice::from_raw_parts(children, count as usize);
        let files = children.iter().map(|&child| match place_in(this, child) {
            Some(Place::Path(path)) => Some(path),
            _ => None,
        });
        let Some(files) = files.collect::<Option<Vec<_>>>() else {
            return E_NOTIMPL;
        };
        *target = match guid(id) {
            DATA_OBJECT => of_files(&files),
            MENU => Menu::create(&MENU_TABLE, files),
            _ => return E_NOINTERFACE,
        };
    }
    S_OK
}

extern "system" fn folder_name(_: u64, _: u64, _: u32, _: u64) -> i32 {
    E_NOTIMPL
}

extern "system" fn folder_rename(_: u64, _: u64, _: u64, _: u64, _: u32, _: u64) -> i32 {
    E_NOTIMPL
}

// --- El menú ---

/// Los archivos sobre los que se ha abierto.
type Menu = Object<Vec<Vec<u16>>>;

static MENU_TABLE: Table<6> = Table([
    menu_query as *const (),
    Menu::add_reference as *const (),
    Menu::release as *const (),
    menu_fill as *const (),
    menu_run as *const (),
    menu_describe as *const (),
]);

/// Cómo se llama cada cosa del menú, para el programa y para el usuario.
const OPEN: (&str, &str) = ("open", "&Abrir");
const OPEN_WITH: (&str, &str) = ("openas", "Abrir co&n…");

fn commands(files: &[Vec<u16>]) -> &'static [(&'static str, &'static str)] {
    // Una carpeta la abre el propio explorador.
    if files.is_empty() || files.iter().any(|file| paths::is_folder(file)) {
        return &[];
    }
    let runs = |file: &Vec<u16>| {
        let extension = &file[paths::extension_start(file)..];
        let programs = [".exe", ".com", ".bat", ".cmd"].map(wide);
        programs.iter().any(|program| same(program, extension))
    };
    match files {
        [file] if !runs(file) => &[OPEN, OPEN_WITH],
        _ => &[OPEN],
    }
}

unsafe extern "system" fn menu_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[MENU]) }
}

/// Devuelve cuántos números ha gastado.
unsafe extern "system" fn menu_fill(
    this: u64,
    menu: u64,
    at: u32,
    first: u32,
    last: u32,
    flags: u32,
) -> i32 {
    const ONLY_DEFAULT: u32 = 1;
    const BY_POSITION: u32 = 0x400;
    let mut commands = commands(&unsafe { Menu::at(this) }.data);
    if flags & ONLY_DEFAULT != 0 {
        commands = &commands[..commands.len().min(1)];
    }
    let room = (last + 1).saturating_sub(first) as usize;
    let commands = &commands[..commands.len().min(room)];
    for (index, (_, text)) in commands.iter().enumerate() {
        let index = index as u32;
        let text = terminated(&wide(text));
        // SAFETY: el texto acaba en nulo.
        unsafe {
            InsertMenuW(
                menu,
                at + index,
                BY_POSITION,
                (first + index) as u64,
                text.as_ptr(),
            );
            if index == 0 {
                SetMenuDefaultItem(menu, at, 1);
            }
        }
    }
    commands.len() as i32
}

/// `CMINVOKECOMMANDINFO`, sin lo que no se usa.
#[repr(C)]
struct Asked {
    size: u32,
    mask: u32,
    owner: u64,
    /// El texto de la orden, o su número si no puede ser una dirección.
    verb: u64,
}

unsafe extern "system" fn menu_run(this: u64, asked: *const Asked) -> i32 {
    let Some(&Asked { owner, verb, .. }) = (unsafe { asked.as_ref() }) else {
        return E_INVALIDARG;
    };
    let files = &unsafe { Menu::at(this) }.data;
    let commands = commands(files);
    let command = if verb < 0x1_0000 {
        commands.get(verb as usize)
    } else {
        // SAFETY: es un texto del programa.
        let verb = unsafe { core::ffi::CStr::from_ptr(verb as *const _) }.to_bytes();
        let mut known = commands.iter();
        known.find(|(name, _)| name.as_bytes().eq_ignore_ascii_case(verb))
    };
    let Some((verb, _)) = command else {
        return E_INVALIDARG;
    };
    let results = files.iter().map(|file| open_file(owner, verb, file));
    // Los demás se abren aunque falle uno.
    let failed: Vec<_> = results.filter_map(Result::err).collect();
    failed.first().map_or(S_OK, |&error| match error {
        // Ya es un `HRESULT`.
        0x8000_0000.. => error as i32,
        _ => (0x8007_0000 | error) as i32,
    })
}

unsafe extern "system" fn menu_describe(
    this: u64,
    index: u64,
    what: u32,
    _reserved: u64,
    target: *mut u16,
    size: u32,
) -> i32 {
    const VERB: u32 = 4;
    const EXISTS: u32 = 6;
    let commands = commands(&unsafe { Menu::at(this) }.data);
    let Some((verb, _)) = commands.get(index as usize) else {
        return E_INVALIDARG;
    };
    match what {
        EXISTS => S_OK,
        VERB if !target.is_null() && size as usize > verb.len() => {
            unsafe { put(target, &wide(verb)) };
            S_OK
        }
        _ => E_NOTIMPL,
    }
}

// --- Las funciones ---

/// El escritorio, donde empiezan todas las listas.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetDesktopFolder(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = new_folder(&[]) };
    S_OK
}

/// La carpeta en la que está algo y, si se pide, dónde empieza su nombre en la lista.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHBindToParent(
    list: *const u8,
    id: *const u8,
    target: *mut u64,
    last: *mut *const u8,
) -> i32 {
    if list.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let whole = content(list);
        let Some(child) = elements(whole).last() else {
            return E_INVALIDARG;
        };
        let start = whole.len() - child.len();
        if !last.is_null() {
            *last = list.add(start);
        }
        hand_over(new_folder(&whole[..start]), id, target)
    }
}
