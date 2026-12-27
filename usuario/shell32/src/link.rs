//! Los accesos directos como objeto (`IShellLinkW` e `IPersistFile`) y como archivo.

use crate::class::give;
use crate::items::{self, Found, Place, resolve};
use crate::link_file::{Link, Seen};
use crate::object::{Table, UNKNOWN, guid, interface};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, S_FALSE, S_OK, execute, paths};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::AcqRel, Ordering::Relaxed};

/// `CLSID_ShellLink`.
pub const CLASS: u128 = interface(0x2_1401);
const SHELL_LINK: u128 = interface(0x2_14F9);
const PERSIST: u128 = interface(0x10C);
const PERSIST_FILE: u128 = interface(0x10B);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn FindClose(search: u64) -> i32;
    fn FindFirstFileW(path: *const u16, target: *mut Found) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn GetLastError() -> u32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

// --- El archivo ---

/// El fallo de la última función del sistema, como lo dan los objetos.
fn last_error() -> i32 {
    // SAFETY: no tiene requisitos.
    (0x8007_0000 | unsafe { GetLastError() }) as i32
}

pub fn is_link(path: &[u16]) -> bool {
    same(&path[paths::extension_start(path)..], &wide(".lnk"))
}

pub fn load(path: &[u16]) -> Result<Link, i32> {
    const READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    /// Los de verdad ocupan unos pocos kilobytes.
    const LARGEST: i64 = 1 << 20;
    let path = terminated(path);
    // SAFETY: el texto acaba en nulo y en `data` cabe lo que se lee.
    let data = unsafe {
        let file = CreateFileW(path.as_ptr(), READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return Err(last_error());
        }
        let (mut size, mut read) = (0, 0);
        GetFileSizeEx(file, &mut size);
        let mut data = alloc::vec![0; size.clamp(0, LARGEST) as usize];
        let done = ReadFile(file, data.as_mut_ptr(), data.len() as u32, &mut read, 0);
        let status = last_error();
        CloseHandle(file);
        if done == 0 {
            return Err(status);
        }
        data.truncate(read as usize);
        data
    };
    Link::read(&data).ok_or(E_FAIL)
}

/// Lo que abre un acceso directo que está en `file`: de las rutas que trae, la primera que
/// exista o, si no hay ninguna, la suya.
pub fn target(link: &Link, file: &[u16]) -> Vec<u16> {
    let own = execute::expanded(&link.path);
    if paths::exists(&own) {
        return own;
    }
    let near = (!link.relative.is_empty()).then(|| {
        let folder = &file[..paths::name_start(file)];
        paths::canonical(&[folder, &link.relative].concat())
    });
    let mut others = link.others.iter().cloned().chain(near);
    others.find(|path| paths::exists(path)).unwrap_or(own)
}

fn save(link: &Link, path: &[u16]) -> Result<(), i32> {
    const WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    const NORMAL: u32 = 0x80;
    let whole = execute::expanded(&link.path);
    let found = find(&whole);
    let seen = found.map_or(Seen::default(), |found| {
        let time = |at: usize| found.times[at] as u64 | (found.times[at + 1] as u64) << 32;
        Seen {
            attributes: found.attributes,
            times: [time(0), time(2), time(4)],
            // La mitad baja, que va detrás.
            size: found.size[1],
        }
    });
    let data = link.write(&whole, seen);
    let path = terminated(path);
    // SAFETY: el texto acaba en nulo y se dice cuánto mide `data`.
    unsafe {
        let file = CreateFileW(path.as_ptr(), WRITE, 0, 0, CREATE_ALWAYS, NORMAL, 0);
        if file == u64::MAX {
            return Err(last_error());
        }
        let mut written = 0;
        let done = WriteFile(file, data.as_ptr(), data.len() as u32, &mut written, 0);
        let status = last_error();
        CloseHandle(file);
        if done == 0 { Err(status) } else { Ok(()) }
    }
}

fn find(path: &[u16]) -> Option<Found> {
    if path.is_empty() {
        return None;
    }
    let mut found = Found::new();
    // SAFETY: el texto acaba en nulo y `found` tiene el tamaño de la estructura.
    unsafe {
        let search = FindFirstFileW(terminated(path).as_ptr(), &mut found);
        if search == u64::MAX {
            return None;
        }
        FindClose(search);
    }
    Some(found)
}

// --- El objeto ---

/// Sus dos interfaces empiezan por la dirección de su tabla, así que cada una es la
/// dirección de uno de los dos primeros campos.
#[repr(C)]
struct Shortcut {
    link_table: &'static Table<21>,
    file_table: &'static Table<9>,
    references: AtomicU32,
    state: Lock<State>,
}

struct State {
    link: Link,
    /// Dónde se guardó o de dónde se leyó.
    file: Option<Vec<u16>>,
    is_changed: bool,
}

static LINK_TABLE: Table<21> = Table([
    link_query as *const (),
    link_add_reference as *const (),
    link_release as *const (),
    get_path as *const (),
    get_list as *const (),
    set_list as *const (),
    get_description as *const (),
    set_description as *const (),
    get_folder as *const (),
    set_folder as *const (),
    get_arguments as *const (),
    set_arguments as *const (),
    get_hot_key as *const (),
    set_hot_key as *const (),
    get_show as *const (),
    set_show as *const (),
    get_icon as *const (),
    set_icon as *const (),
    set_relative as *const (),
    follow as *const (),
    set_path as *const (),
]);

static FILE_TABLE: Table<9> = Table([
    file_query as *const (),
    file_add_reference as *const (),
    file_release as *const (),
    file_class as *const (),
    file_is_changed as *const (),
    file_load as *const (),
    file_save as *const (),
    file_saved as *const (),
    file_current as *const (),
]);

/// Lo que hay de una interfaz a la otra.
const BETWEEN: u64 = core::mem::offset_of!(Shortcut, file_table) as u64;

/// `QueryInterface` de uno recién hecho, que se queda quien llama.
pub unsafe extern "system" fn create(_: u64, id: *const u8, target: *mut u64) -> i32 {
    let made = Box::into_raw(Box::new(Shortcut {
        link_table: &LINK_TABLE,
        file_table: &FILE_TABLE,
        references: AtomicU32::new(1),
        state: Lock::new(State {
            link: Link::new(),
            file: None,
            is_changed: false,
        }),
    })) as u64;
    unsafe {
        let status = link_query(made, id, target);
        link_release(made);
        status
    }
}

unsafe fn at<'a>(this: u64) -> &'a Shortcut {
    // SAFETY: solo se llama desde las tablas, con un objeto de los de aquí.
    unsafe { &*(this as *const Shortcut) }
}

unsafe extern "system" fn link_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let found = match guid(id) {
            UNKNOWN | SHELL_LINK => Some(this),
            PERSIST | PERSIST_FILE => Some(this + BETWEEN),
            _ => None,
        };
        if found.is_some() {
            link_add_reference(this);
        }
        give(found, target)
    }
}

unsafe extern "system" fn link_add_reference(this: u64) -> u32 {
    unsafe { at(this) }.references.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn link_release(this: u64) -> u32 {
    let left = unsafe { at(this) }.references.fetch_sub(1, AcqRel) - 1;
    if left == 0 {
        // SAFETY: lo hizo `create`, y era la última referencia.
        drop(unsafe { Box::from_raw(this as *mut Shortcut) });
    }
    left
}

/// Cambia algo.
unsafe fn change(this: u64, change: impl FnOnce(&mut Link)) -> i32 {
    let mut state = unsafe { at(this) }.state.lock();
    change(&mut state.link);
    state.is_changed = true;
    S_OK
}

/// Copia un texto en un sitio de ese tamaño. Si no cabe, da lo que quepa y lo dice.
unsafe fn copy(text: &[u16], target: *mut u16, size: i32) -> i32 {
    const NO_ROOM: i32 = 0x8007_007A_u32 as i32;
    if target.is_null() || size <= 0 {
        return E_INVALIDARG;
    }
    let fits = text.len().min(size as usize - 1);
    unsafe { put(target, &text[..fits]) };
    if fits < text.len() { NO_ROOM } else { S_OK }
}

unsafe extern "system" fn get_path(
    this: u64,
    target: *mut u16,
    size: i32,
    found: *mut Found,
    flags: u32,
) -> i32 {
    const RAW: u32 = 4;
    let raw = unsafe { at(this) }.state.lock().link.path.clone();
    let whole = execute::expanded(&raw);
    unsafe {
        if !found.is_null() {
            *found = find(&whole).unwrap_or(Found::new());
        }
        let text = if flags & RAW != 0 { &raw } else { &whole };
        match copy(text, target, size) {
            S_OK if text.is_empty() => S_FALSE,
            status => status,
        }
    }
}

/// Con comillas o sin ellas. Un nombre suelto se busca como en una línea de órdenes y, si no
/// está, se da por hecho que es del escritorio.
unsafe extern "system" fn set_path(this: u64, path: *const u16) -> i32 {
    let mut path = unsafe { units(path) };
    if let [0x22, inside @ .., 0x22] = path {
        path = inside;
    }
    let has_place = path.contains(&BACKSLASH) || path.contains(&COLON) || path.contains(&SLASH);
    let path = match path {
        [] => Vec::new(),
        _ if has_place => path.to_vec(),
        _ => execute::search(None, path)
            .unwrap_or_else(|| [&items::desktop()[..], &[BACKSLASH], path].concat()),
    };
    unsafe { change(this, |link| link.path = path) }
}

unsafe extern "system" fn get_list(this: u64, target: *mut *mut u8) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = null_mut();
        let path = execute::expanded(&at(this).state.lock().link.path);
        match items::from_path(&path) {
            Ok(list) => items::give(target, &list),
            Err(_) => S_FALSE,
        }
    }
}

/// Solo de cosas del disco: a las demás no se les puede poner una ruta.
unsafe extern "system" fn set_list(this: u64, list: *const u8) -> i32 {
    match unsafe { resolve(list) } {
        Some(Place::Path(path)) => unsafe { change(this, |link| link.path = path) },
        _ => E_INVALIDARG,
    }
}

/// Las parejas de funciones que leen y ponen un texto.
macro_rules! texts {
    ($($get:ident, $set:ident: $field:ident;)*) => { $(
        unsafe extern "system" fn $get(this: u64, target: *mut u16, size: i32) -> i32 {
            unsafe { copy(&at(this).state.lock().link.$field, target, size) }
        }

        unsafe extern "system" fn $set(this: u64, text: *const u16) -> i32 {
            unsafe { change(this, |link| link.$field = units(text).to_vec()) }
        }
    )* };
}

texts! {
    get_description, set_description: description;
    get_folder, set_folder: folder;
    get_arguments, set_arguments: arguments;
}

unsafe extern "system" fn get_hot_key(this: u64, target: *mut u16) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = at(this).state.lock().link.hot_key };
    S_OK
}

unsafe extern "system" fn set_hot_key(this: u64, key: u16) -> i32 {
    unsafe { change(this, |link| link.hot_key = key) }
}

unsafe extern "system" fn get_show(this: u64, target: *mut i32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = at(this).state.lock().link.show };
    S_OK
}

unsafe extern "system" fn set_show(this: u64, show: i32) -> i32 {
    unsafe { change(this, |link| link.show = show) }
}

unsafe extern "system" fn get_icon(this: u64, target: *mut u16, size: i32, index: *mut i32) -> i32 {
    if index.is_null() {
        return E_INVALIDARG;
    }
    let state = unsafe { at(this) }.state.lock();
    unsafe {
        *index = state.link.icon_index;
        copy(&state.link.icon, target, size)
    }
}

unsafe extern "system" fn set_icon(this: u64, path: *const u16, index: i32) -> i32 {
    unsafe {
        change(this, |link| {
            link.icon = units(path).to_vec();
            link.icon_index = index;
        })
    }
}

/// Solo la usa Windows para encontrar el destino si se ha movido junto con el acceso directo.
unsafe extern "system" fn set_relative(this: u64, path: *const u16, _reserved: u32) -> i32 {
    unsafe { change(this, |link| link.relative = units(path).to_vec()) }
}

/// Dice si el destino sigue en su sitio. No lo busca en otros.
unsafe extern "system" fn follow(this: u64, _window: u64, _flags: u32) -> i32 {
    let path = execute::expanded(&unsafe { at(this) }.state.lock().link.path);
    if !path.is_empty() && paths::exists(&path) {
        S_OK
    } else {
        S_FALSE
    }
}

// --- `IPersistFile` ---

unsafe extern "system" fn file_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { link_query(this - BETWEEN, id, target) }
}

unsafe extern "system" fn file_add_reference(this: u64) -> u32 {
    unsafe { link_add_reference(this - BETWEEN) }
}

unsafe extern "system" fn file_release(this: u64) -> u32 {
    unsafe { link_release(this - BETWEEN) }
}

unsafe extern "system" fn file_class(_: u64, target: *mut [u8; 16]) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let mut class = CLASS.to_be_bytes();
    class[..4].reverse();
    class[4..6].reverse();
    class[6..8].reverse();
    unsafe { *target = class };
    S_OK
}

unsafe extern "system" fn file_is_changed(this: u64) -> i32 {
    match unsafe { at(this - BETWEEN) }.state.lock().is_changed {
        true => S_OK,
        false => S_FALSE,
    }
}

unsafe extern "system" fn file_load(this: u64, path: *const u16, _mode: u32) -> i32 {
    let path = unsafe { units(path) };
    if path.is_empty() {
        return E_INVALIDARG;
    }
    match load(path) {
        Ok(link) => {
            *unsafe { at(this - BETWEEN) }.state.lock() = State {
                link,
                file: Some(path.to_vec()),
                is_changed: false,
            };
            S_OK
        }
        Err(status) => status,
    }
}

/// Sin ruta, en el mismo archivo; si no hay ninguno, no hace nada.
unsafe extern "system" fn file_save(this: u64, path: *const u16, remember: i32) -> i32 {
    let mut state = unsafe { at(this - BETWEEN) }.state.lock();
    let path = match unsafe { units(path) } {
        [] => match &state.file {
            Some(file) => file.clone(),
            None => return S_OK,
        },
        path => path.to_vec(),
    };
    if let Err(status) = save(&state.link, &path) {
        return status;
    }
    if remember != 0 || state.file.as_ref() == Some(&path) {
        state.file = Some(path);
        state.is_changed = false;
    }
    S_OK
}

extern "system" fn file_saved(_: u64, _: *const u16) -> i32 {
    S_OK
}

/// La ruta es de quien la pide, que la suelta con `CoTaskMemFree`.
unsafe extern "system" fn file_current(this: u64, target: *mut *mut u16) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = null_mut();
        let state = at(this - BETWEEN).state.lock();
        let Some(file) = &state.file else {
            return S_FALSE;
        };
        *target = allocated(file);
        match (*target).is_null() {
            true => E_OUTOFMEMORY,
            false => S_OK,
        }
    }
}
