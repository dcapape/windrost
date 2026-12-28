//! Lo que hay en la carpeta que enseña una vista. La carpeta puede ser de un programa: se le
//! pregunta con `IShellFolder`, y lo que está en el disco se mira además de una vez.

use crate::columns::{self, Facts};
use crate::folder::{Details, FOLDER_2};
use crate::icons::Picture;
use crate::info;
use crate::items::{StrRet, StrRetToStrW, content, look};
use crate::object::method;
use crate::owned::{Owned, ask};
use crate::system_images::{self, Source};
use crate::text::*;
use crate::{E_NOTIMPL, S_OK};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::ptr;

pub struct Entry {
    /// Su lista desde la carpeta, sin los dos ceros del final.
    pub id: Vec<u8>,
    pub name: Vec<u16>,
    pub path: Option<Vec<u16>>,
    pub facts: Option<Facts>,
    pub is_folder: bool,
    pub image: i32,
}

impl Entry {
    pub fn is_drive(&self) -> bool {
        self.facts.as_ref().is_some_and(Facts::is_drive)
    }
}

/// Atributos del explorador (`SFGAO`).
pub const CAN_RENAME: u32 = 0x10;
const FOLDER: u32 = 0x2000_0000;
const ON_DISK: u32 = 0x4000_0000;

/// Una lista de identificadores entera, como la quieren las funciones.
pub fn whole(id: &[u8]) -> Vec<u8> {
    [id, &[0, 0]].concat()
}

unsafe fn read(value: &mut StrRet, id: &[u8]) -> Vec<u16> {
    let mut text = ptr::null_mut();
    unsafe {
        if StrRetToStrW(value, whole(id).as_ptr(), &mut text) != S_OK {
            return Vec::new();
        }
        let own = units(text).to_vec();
        free(text.cast());
        own
    }
}

pub mod form {
    pub const SHOWN: u32 = 1;
    pub const PATH: u32 = 0x8000;
    pub const EDITED: u32 = 0x1001;
}

/// El nombre de algo de la carpeta. Con la lista vacía, el de la propia carpeta.
pub unsafe fn name(folder: u64, id: &[u8], form: u32) -> Option<Vec<u16>> {
    type Name = unsafe extern "system" fn(u64, *const u8, u32, *mut StrRet) -> i32;
    let mut value = StrRet::empty();
    unsafe {
        let status = method::<Name>(folder, 11)(folder, whole(id).as_ptr(), form, &mut value);
        (status == S_OK).then(|| read(&mut value, id))
    }
}

pub unsafe fn attributes(folder: u64, id: &[u8], wanted: u32) -> u32 {
    type Attributes = unsafe extern "system" fn(u64, u32, *const *const u8, *mut u32) -> i32;
    let mut found = wanted;
    let id = whole(id);
    unsafe {
        match method::<Attributes>(folder, 9)(folder, 1, &id.as_ptr(), &mut found) {
            S_OK => found & wanted,
            _ => 0,
        }
    }
}

/// Los elementos de una carpeta, uno detrás de otro.
unsafe fn ids(folder: u64, owner: u64, hidden: bool) -> Result<Vec<Vec<u8>>, i32> {
    type Contents = unsafe extern "system" fn(u64, u64, u32, *mut u64) -> i32;
    type Next = unsafe extern "system" fn(u64, u32, *mut *mut u8, *mut u32) -> i32;
    const FOLDERS_AND_FILES: u32 = 0x20 | 0x40;
    const HIDDEN: u32 = 0x80;
    let wanted = FOLDERS_AND_FILES | if hidden { HIDDEN } else { 0 };
    let mut list = 0;
    unsafe {
        let status = method::<Contents>(folder, 4)(folder, owner, wanted, &mut list);
        if status < 0 {
            return Err(status);
        }
        // Una carpeta vacía puede no dar ninguna lista.
        let list = Owned(list);
        let mut ids = Vec::new();
        if list.0 == 0 {
            return Ok(ids);
        }
        loop {
            let (mut id, mut count) = (ptr::null_mut(), 0);
            if method::<Next>(list.0, 3)(list.0, 1, &mut id, &mut count) != S_OK || id.is_null() {
                break;
            }
            ids.push(content(id).to_vec());
            free(id);
        }
        Ok(ids)
    }
}

/// Lo que hay en la carpeta, sin ordenar.
pub unsafe fn list(folder: u64, owner: u64, hidden: bool) -> Result<Vec<Entry>, i32> {
    let ids = unsafe { ids(folder, owner, hidden) }?;
    let mut known: BTreeMap<Vec<u16>, Facts> = BTreeMap::new();
    let own_path = unsafe { name(folder, &[], form::PATH) };
    if let Some(path) = own_path.filter(|path| matches!(path[..], [_, COLON, ..])) {
        // Si no se puede leer, se pregunta por cada uno.
        let _ = look(&path, |found| {
            known.insert(found.name().to_vec(), Facts::new(found));
        });
    }
    let is_bin = |id: &Vec<u8>| id[..] == crate::bin::ELEMENT;
    let entry = |id: Vec<u8>| unsafe {
        let name_shown = name(folder, &id, form::SHOWN).unwrap_or_default();
        let path = name(folder, &id, form::PATH)
            .filter(|path| matches!(path[..], [_, COLON, ..] | [BACKSLASH, BACKSLASH, ..]));
        let facts = path.as_ref().and_then(|path| {
            let own = known.get(&path[crate::paths::name_start(path)..]);
            own.cloned().or_else(|| Facts::of(path))
        });
        let is_folder = match &facts {
            Some(facts) => facts.is_folder(),
            None => attributes(folder, &id, FOLDER) != 0,
        };
        let kind = facts
            .as_ref()
            .map_or(if is_folder { 0x10 } else { 0x80 }, |facts| {
                facts.attributes
            });
        let path_or_name = path.as_ref().unwrap_or(&name_shown);
        Entry {
            image: match is_bin(&id) {
                true => system_images::index(Source::Drawn(Picture::Bin)),
                false => info::image(path_or_name, kind, facts.is_some()),
            },
            name: name_shown,
            id,
            path,
            facts,
            is_folder,
        }
    };
    Ok(ids.into_iter().map(entry).collect())
}

/// Los pone en orden, siempre con las carpetas delante.
pub unsafe fn sort(folder: u64, entries: &mut [Entry], column: usize, descending: bool) {
    type Compare = unsafe extern "system" fn(u64, u64, *const u8, *const u8) -> i32;
    entries.sort_by(|a, b| {
        let order = match (&a.facts, &b.facts) {
            (Some(one), Some(other)) => columns::compare((&a.name, one), (&b.name, other), column),
            _ => {
                let (one, other) = (whole(&a.id), whole(&b.id));
                // SAFETY: las dos listas acaban en ceros.
                let order = unsafe {
                    let compare = method::<Compare>(folder, 7);
                    compare(folder, column as u64, one.as_ptr(), other.as_ptr())
                };
                (order as i16).cmp(&0)
            }
        };
        // «Este equipo», en el escritorio, va antes que lo del disco.
        let by_kind = b.is_folder.cmp(&a.is_folder);
        let by_place = a.path.is_some().cmp(&b.path.is_some());
        let order = if descending { order.reverse() } else { order };
        match by_kind.then(by_place) {
            Ordering::Equal => order,
            first => first,
        }
    });
}

/// Lo que se lee en una columna que no es la del nombre.
pub unsafe fn text(folder: u64, entry: &Entry, column: usize) -> Vec<u16> {
    if let (Some(path), Some(facts)) = (&entry.path, &entry.facts) {
        return facts.text(path, column);
    }
    unsafe { details(folder, Some(&entry.id), column) }.map_or(Vec::new(), |(text, ..)| text)
}

/// El título de una columna, su ancho en letras y si va a la derecha; o el texto de algo.
pub unsafe fn details(
    folder: u64,
    id: Option<&[u8]>,
    column: usize,
) -> Option<(Vec<u16>, i32, bool)> {
    type Text = unsafe extern "system" fn(u64, *const u8, u32, *mut Details) -> i32;
    const RIGHT: i32 = 1;
    let list = id.map(whole);
    let list = list.as_ref().map_or(ptr::null(), |list| list.as_ptr());
    unsafe {
        let Some(folder) = ask(folder, FOLDER_2) else {
            // Sin columnas: solo el nombre.
            return (column == 0 && id.is_none()).then(|| (wide("Nombre"), 32, false));
        };
        let mut details = Details {
            format: 0,
            width: 0,
            text: StrRet::empty(),
        };
        match method::<Text>(folder.0, 18)(folder.0, list, column as u32, &mut details) {
            S_OK => Some((
                read(&mut details.text, id.unwrap_or_default()),
                details.width,
                details.format == RIGHT,
            )),
            _ => None,
        }
    }
}

/// Cambia el nombre de algo, y da su lista nueva.
pub unsafe fn rename(folder: u64, owner: u64, id: &[u8], new: &[u16]) -> Result<Vec<u8>, i32> {
    type Rename =
        unsafe extern "system" fn(u64, u64, *const u8, *const u16, u32, *mut *mut u8) -> i32;
    let mut list = ptr::null_mut();
    unsafe {
        let status = method::<Rename>(folder, 12)(
            folder,
            owner,
            whole(id).as_ptr(),
            terminated(new).as_ptr(),
            form::EDITED,
            &mut list,
        );
        if status < 0 {
            return Err(status);
        }
        let own = content(list).to_vec();
        free(list);
        Ok(own)
    }
}

/// Lo que hace la carpeta con varias cosas suyas: un menú, datos…
pub unsafe fn object(
    folder: u64,
    owner: u64,
    ids: &[Vec<u8>],
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Get =
        unsafe extern "system" fn(u64, u64, u32, *const *const u8, *const u8, u64, *mut u64) -> i32;
    if ids.is_empty() {
        return E_NOTIMPL;
    }
    let lists: Vec<_> = ids.iter().map(|id| whole(id)).collect();
    let lists: Vec<_> = lists.iter().map(|list| list.as_ptr()).collect();
    unsafe {
        method::<Get>(folder, 10)(
            folder,
            owner,
            lists.len() as u32,
            lists.as_ptr(),
            id,
            0,
            target,
        )
    }
}

/// ¿Es algo que se puede copiar como archivo?
pub unsafe fn is_file(folder: u64, id: &[u8]) -> bool {
    unsafe { attributes(folder, id, ON_DISK) != 0 }
}
