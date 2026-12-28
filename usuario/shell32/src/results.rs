//! La carpeta de los resultados de una búsqueda (`IResultsFolder`): enseña juntas cosas de
//! cualquier sitio, que mete y quita el programa.
//!
//! Cada una es un solo elemento con su lista entera dentro. Lo que se pide de ella lo contesta
//! el escritorio, que con la lista entera llega a cualquier parte.

use crate::folder::{FOLDER, FOLDER_2};
use crate::item::hand_over;
use crate::items::{StrRet, content, give};
use crate::object::{Object, Table, guid, interface, method, query};
use crate::owned::{Owned, Part, ask, part_query};
use crate::text::*;
use crate::{
    E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, S_FALSE, S_OK, contents, folder, view,
};
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const RESULTS: u128 = 0x96E5AE6D_6AE1_4B1C_900C_C6480EAA8828;
/// Lo que distingue estos elementos, detrás de su tamaño.
const MARK: [u8; 2] = *b"mR";
/// Con lo que el escritorio dice que es él.
const PERSIST: u128 = interface(0x10C);

pub struct State {
    /// Las listas enteras, sin los ceros del final.
    all: RefCell<Vec<Vec<u8>>>,
    /// El escritorio, que contesta por todos.
    desktop: Owned,
    /// La ventana que lo enseña, y cómo se le dice que ha cambiado.
    window: Cell<(u64, u32)>,
}

type Results = Object<State>;

static TABLE: Table<20> = Table([
    folder_query as *const (),
    Results::add_reference as *const (),
    Results::release as *const (),
    parse as *const (),
    objects as *const (),
    open as *const (),
    storage as *const (),
    compare as *const (),
    view_object as *const (),
    attributes as *const (),
    object as *const (),
    name as *const (),
    rename as *const (),
    refuse as *const (), // GetDefaultSearchGUID
    refuse as *const (), // EnumSearches
    default_column as *const (),
    column_state as *const (),
    detail as *const (),
    detail_text as *const (),
    column_property as *const (),
]);

static RESULTS_TABLE: Table<8> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    add_item as *const (),
    add_list as *const (),
    remove_item as *const (),
    remove_list as *const (),
    remove_all as *const (),
]);

static PERSIST_TABLE: Table<4> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    class as *const (),
]);

/// Una carpeta con esas cosas.
pub fn new(all: Vec<Vec<u8>>) -> u64 {
    let state = State {
        all: RefCell::new(all),
        desktop: Owned(folder::of_list(&[])),
        window: Cell::new((0, 0)),
    };
    Results::create(&TABLE, state)
}

/// Para `CoCreateInstance`.
pub unsafe extern "system" fn create(_: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { hand_over(new(Vec::new()), id, target) }
}

unsafe fn own<'a>(this: u64) -> &'a State {
    &unsafe { Results::at(this) }.data
}

/// El elemento de una lista entera.
fn wrapped(list: &[u8]) -> Vec<u8> {
    let size = (list.len() + 4) as u16;
    [&size.to_le_bytes()[..], &MARK, list].concat()
}

/// La lista entera de un elemento.
fn unwrapped(id: &[u8]) -> Option<&[u8]> {
    let size = u16::from_le_bytes(*id.first_chunk()?) as usize;
    id.get(..size)?.get(2..)?.strip_prefix(&MARK)
}

/// La lista entera de algo de una carpeta, si es una de estas.
pub unsafe fn inside(folder: u64, id: &[u8]) -> Option<&[u8]> {
    match unsafe { Results::is(folder, &TABLE) } {
        true => unwrapped(id),
        false => None,
    }
}

/// Avisa a esa ventana de lo que cambie. Con cero, a ninguna.
pub unsafe fn watch(folder: u64, window: u64, message: u32) {
    unsafe {
        if Results::is(folder, &TABLE) {
            own(folder).window.set((window, message));
        }
    }
}

fn changed(this: &State) {
    let (window, message) = this.window.get();
    if window != 0 {
        // SAFETY: no lleva punteros.
        unsafe { view::post(window, message) };
    }
}

unsafe extern "system" fn folder_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let table = match guid(id) {
            RESULTS => Part::create(&RESULTS_TABLE, Owned::new(this)),
            PERSIST => Part::create(&PERSIST_TABLE, Owned::new(this)),
            _ => return query(this, id, target, &[FOLDER, FOLDER_2]),
        };
        *target = table;
    }
    S_OK
}

unsafe extern "system" fn class(_: u64, target: *mut u128) -> i32 {
    const CLASS: u128 = 0x2965E715_EB66_4719_B53F_1672673BBEFA;
    unsafe {
        target
            .cast::<[u8; 16]>()
            .write_unaligned(crate::owned::id_bytes(CLASS))
    };
    S_OK
}

extern "system" fn refuse(_: u64) -> i32 {
    E_NOTIMPL
}

// --- La carpeta (`IShellFolder2`) ---

/// Los nombres no dicen de qué carpeta son.
extern "system" fn parse(
    _: u64,
    _owner: u64,
    _context: u64,
    _name: *const u16,
    _used: *mut u32,
    _target: *mut *mut u8,
    _attributes: *mut u32,
) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn objects(this: u64, _owner: u64, _wanted: u32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let all = own(this).all.borrow();
        *target = contents::listed(all.iter().map(|list| wrapped(list)).collect());
    }
    S_OK
}

/// La lista que entiende el escritorio, con lo que siga al elemento.
unsafe fn whole(child: *const u8) -> Option<Vec<u8>> {
    let child = unsafe { content(child) };
    let list = unwrapped(child)?;
    // Delante de la lista van el tamaño y la marca.
    Some([list, &child[list.len() + 4..], &[0, 0]].concat())
}

type Bind = unsafe extern "system" fn(u64, *const u8, u64, *const u8, *mut u64) -> i32;

/// Llama al escritorio con la lista de verdad.
unsafe fn bind(
    this: u64,
    index: usize,
    child: *const u8,
    context: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe {
        let (Some(list), false) = (whole(child), target.is_null()) else {
            return E_INVALIDARG;
        };
        let desktop = own(this).desktop.0;
        method::<Bind>(desktop, index)(desktop, list.as_ptr(), context, id, target)
    }
}

unsafe extern "system" fn open(
    this: u64,
    child: *const u8,
    context: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe { bind(this, 5, child, context, id, target) }
}

unsafe extern "system" fn storage(
    this: u64,
    child: *const u8,
    context: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe { bind(this, 6, child, context, id, target) }
}

unsafe extern "system" fn compare(this: u64, how: u64, one: *const u8, other: *const u8) -> i32 {
    type Compare = unsafe extern "system" fn(u64, u64, *const u8, *const u8) -> i32;
    unsafe {
        let (Some(one), Some(other)) = (whole(one), whole(other)) else {
            return E_INVALIDARG;
        };
        let desktop = own(this).desktop.0;
        method::<Compare>(desktop, 7)(desktop, how, one.as_ptr(), other.as_ptr())
    }
}

/// Aquí no se puede soltar nada: no es ningún sitio.
unsafe extern "system" fn view_object(
    this: u64,
    _owner: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if guid(id) != view::VIEW {
            return E_NOINTERFACE;
        }
        *target = view::new(this, 0);
    }
    S_OK
}

unsafe fn wholes(count: u32, children: *const *const u8) -> Option<Vec<Vec<u8>>> {
    if children.is_null() || count == 0 {
        return None;
    }
    unsafe {
        let children = core::slice::from_raw_parts(children, count as usize);
        children.iter().map(|&child| whole(child)).collect()
    }
}

unsafe extern "system" fn attributes(
    this: u64,
    count: u32,
    children: *const *const u8,
    target: *mut u32,
) -> i32 {
    /// Una carpeta de la que no se sabe más.
    const OWN: u32 = 0x2000_0000;
    type Attributes = unsafe extern "system" fn(u64, u32, *const *const u8, *mut u32) -> i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if count == 0 {
            *target &= OWN;
            return S_OK;
        }
        let Some(lists) = wholes(count, children) else {
            return E_INVALIDARG;
        };
        let lists: Vec<_> = lists.iter().map(|list| list.as_ptr()).collect();
        let desktop = own(this).desktop.0;
        method::<Attributes>(desktop, 9)(desktop, count, lists.as_ptr(), target)
    }
}

unsafe extern "system" fn object(
    this: u64,
    owner: u64,
    count: u32,
    children: *const *const u8,
    id: *const u8,
    reserved: u64,
    target: *mut u64,
) -> i32 {
    type Get =
        unsafe extern "system" fn(u64, u64, u32, *const *const u8, *const u8, u64, *mut u64) -> i32;
    unsafe {
        let Some(lists) = wholes(count, children) else {
            return E_INVALIDARG;
        };
        let lists: Vec<_> = lists.iter().map(|list| list.as_ptr()).collect();
        let desktop = own(this).desktop.0;
        method::<Get>(desktop, 10)(desktop, owner, count, lists.as_ptr(), id, reserved, target)
    }
}

unsafe extern "system" fn name(this: u64, child: *const u8, how: u32, target: *mut StrRet) -> i32 {
    type Name = unsafe extern "system" fn(u64, *const u8, u32, *mut StrRet) -> i32;
    const FOR_PARSING: u32 = 0x8000;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if content(child).is_empty() {
            // No está en ningún sitio, así que no tiene ruta.
            if how & FOR_PARSING != 0 {
                return E_FAIL;
            }
            return match StrRet::new(&wide("Resultados de la búsqueda")) {
                Some(name) => {
                    target.write(name);
                    S_OK
                }
                None => E_OUTOFMEMORY,
            };
        }
        let Some(list) = whole(child) else {
            return E_INVALIDARG;
        };
        let desktop = own(this).desktop.0;
        method::<Name>(desktop, 11)(desktop, list.as_ptr(), how, target)
    }
}

unsafe extern "system" fn rename(
    this: u64,
    owner: u64,
    child: *const u8,
    name: *const u16,
    how: u32,
    target: *mut *mut u8,
) -> i32 {
    type Rename =
        unsafe extern "system" fn(u64, u64, *const u8, *const u16, u32, *mut *mut u8) -> i32;
    unsafe {
        if !target.is_null() {
            *target = core::ptr::null_mut();
        }
        let (Some(list), Some(before)) = (whole(child), unwrapped(content(child))) else {
            return E_INVALIDARG;
        };
        let state = own(this);
        let (desktop, mut new) = (state.desktop.0, core::ptr::null_mut());
        let status =
            method::<Rename>(desktop, 12)(desktop, owner, list.as_ptr(), name, how, &mut new);
        if status < 0 {
            return status;
        }
        // Lo que da es solo el último elemento.
        let last = crate::items::elements(before).last().map_or(0, <[u8]>::len);
        let list = [&before[..before.len() - last], content(new)].concat();
        free(new);
        if let Some(own) = state
            .all
            .borrow_mut()
            .iter_mut()
            .find(|own| own[..] == *before)
        {
            own.clone_from(&list);
        }
        match target.is_null() {
            true => S_OK,
            false => give(target, &wrapped(&list)),
        }
    }
}

unsafe extern "system" fn default_column(
    this: u64,
    reserved: u32,
    sort: *mut u32,
    display: *mut u32,
) -> i32 {
    type Default = unsafe extern "system" fn(u64, u32, *mut u32, *mut u32) -> i32;
    unsafe {
        let desktop = own(this).desktop.0;
        method::<Default>(desktop, 15)(desktop, reserved, sort, display)
    }
}

unsafe extern "system" fn column_state(this: u64, column: u32, target: *mut u32) -> i32 {
    type Get = unsafe extern "system" fn(u64, u32, *mut u32) -> i32;
    unsafe {
        let desktop = own(this).desktop.0;
        method::<Get>(desktop, 16)(desktop, column, target)
    }
}

unsafe extern "system" fn detail(
    this: u64,
    child: *const u8,
    property: *const u8,
    target: *mut [u64; 3],
) -> i32 {
    type Get = unsafe extern "system" fn(u64, *const u8, *const u8, *mut [u64; 3]) -> i32;
    unsafe {
        let Some(list) = whole(child) else {
            return E_INVALIDARG;
        };
        let desktop = own(this).desktop.0;
        method::<Get>(desktop, 17)(desktop, list.as_ptr(), property, target)
    }
}

unsafe extern "system" fn detail_text(
    this: u64,
    child: *const u8,
    column: u32,
    target: *mut folder::Details,
) -> i32 {
    type Get = unsafe extern "system" fn(u64, *const u8, u32, *mut folder::Details) -> i32;
    unsafe {
        let list = whole(child);
        if list.is_none() && !child.is_null() {
            return E_INVALIDARG;
        }
        let list = list
            .as_ref()
            .map_or(core::ptr::null(), |list| list.as_ptr());
        let desktop = own(this).desktop.0;
        method::<Get>(desktop, 18)(desktop, list, column, target)
    }
}

unsafe extern "system" fn column_property(this: u64, column: u32, target: *mut u8) -> i32 {
    type Get = unsafe extern "system" fn(u64, u32, *mut u8) -> i32;
    unsafe {
        let desktop = own(this).desktop.0;
        method::<Get>(desktop, 19)(desktop, column, target)
    }
}

// --- Meter y quitar (`IResultsFolder`) ---

unsafe fn results<'a>(part: u64) -> &'a State {
    unsafe { own(Part::at(part).data.0) }
}

/// Mete una lista entera, si no está ya.
fn insert(this: &State, list: &[u8]) -> i32 {
    // Tiene que caber en un elemento.
    if list.is_empty() || list.len() + 4 > u16::MAX as usize {
        return E_INVALIDARG;
    }
    {
        let mut all = this.all.borrow_mut();
        if all.iter().any(|own| own[..] == *list) {
            return S_FALSE;
        }
        all.push(list.to_vec());
    }
    changed(this);
    S_OK
}

fn take(this: &State, list: &[u8]) -> i32 {
    let count = {
        let mut all = this.all.borrow_mut();
        let before = all.len();
        all.retain(|own| own[..] != *list);
        before - all.len()
    };
    if count == 0 {
        return E_INVALIDARG;
    }
    changed(this);
    S_OK
}

/// La lista entera de cualquier cosa que sepa decir cuál es.
pub unsafe fn list_of(thing: u64) -> Result<Vec<u8>, i32> {
    let mut list = core::ptr::null_mut();
    unsafe {
        match crate::item::SHGetIDListFromObject(thing, &mut list) {
            S_OK => {
                let own = content(list).to_vec();
                free(list);
                Ok(own)
            }
            status => Err(status),
        }
    }
}

unsafe extern "system" fn add_item(this: u64, item: u64) -> i32 {
    unsafe {
        match list_of(item) {
            Ok(list) => insert(results(this), &list),
            Err(status) => status,
        }
    }
}

unsafe extern "system" fn add_list(this: u64, list: *const u8, target: *mut *mut u8) -> i32 {
    unsafe {
        let list = content(list);
        let status = insert(results(this), list);
        match status >= 0 && !target.is_null() {
            true => give(target, &wrapped(list)),
            false => status,
        }
    }
}

unsafe extern "system" fn remove_item(this: u64, item: u64) -> i32 {
    unsafe {
        match list_of(item) {
            Ok(list) => take(results(this), &list),
            Err(status) => status,
        }
    }
}

/// Vale la lista entera o el elemento de aquí.
unsafe extern "system" fn remove_list(this: u64, list: *const u8) -> i32 {
    unsafe {
        let list = content(list);
        take(results(this), unwrapped(list).unwrap_or(list))
    }
}

unsafe extern "system" fn remove_all(this: u64) -> i32 {
    unsafe {
        let own = results(this);
        own.all.borrow_mut().clear();
        changed(own);
    }
    S_OK
}

/// Vacía una carpeta, si es una de estas.
pub unsafe fn empty(folder: u64) -> bool {
    unsafe {
        let Some(part) = ask(folder, RESULTS) else {
            return false;
        };
        remove_all(part.0) == S_OK
    }
}
