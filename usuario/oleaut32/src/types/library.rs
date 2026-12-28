//! `ITypeLib2`: an open type library.

use super::describe::{Parts, library_attributes, release_block};
use super::information::Information;
use super::model::*;
use super::{NOT_FOUND, Result, compiler, give, give_text, load, status};
use crate::object::{Object, Table, add_reference, guid, interface, query, release};
use crate::{E_INVALIDARG, S_OK, SysFreeString, variant};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr::null_mut;

crate::lazy::lazy! { c"ole32.dll":
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
    fn CoTaskMemFree(block: *mut u8);
}

const TYPE_LIBRARY: u128 = interface(0x2_0402);
const TYPE_LIBRARY_2: u128 = interface(0x2_0411);

/// This number is of a type named by another library: its place in `foreign`.
const FOREIGN: u32 = 0x4000_0000;
/// This one, that of a dual interface seen as an interface. No place has this bit.
pub const AS_INTERFACE: u32 = 2;

pub struct Loaded {
    library: Lock<Arc<Library>>,
    /// Where it came from.
    pub path: Text,
    /// The ones it uses, already open, by their place in `sources`.
    links: Lock<Vec<(usize, u64)>>,
    /// Types that are named not by it, but by one it uses: the library and the number in it.
    foreign: Lock<Vec<(u64, u32)>>,
}

impl Drop for Loaded {
    fn drop(&mut self) {
        let links = core::mem::take(&mut *self.links.lock());
        for (_, library) in links {
            // SAFETY: it is the reference that was kept when opening it.
            unsafe { release(library) };
        }
    }
}

/// A new object with that library.
pub fn open(library: Library, path: Text) -> u64 {
    Object::create(
        &TABLE,
        Loaded {
            library: Lock::new(Arc::new(library)),
            path,
            links: Lock::default(),
            foreign: Lock::default(),
        },
    )
}

/// Whether it is one of these objects, and not someone else's `ITypeLib`.
pub unsafe fn is_own(object: u64) -> bool {
    // SAFETY: every object starts with the address of its table.
    unsafe { *(object as *const *const ()) == (&raw const TABLE).cast() }
}

pub unsafe fn loaded<'a>(this: u64) -> &'a Loaded {
    // SAFETY: the caller guarantees it: it is one of these objects.
    unsafe { &Object::<Loaded>::at(this).data }
}

/// What it says, as it is now.
pub unsafe fn model(this: u64) -> Arc<Library> {
    // SAFETY: same as above.
    unsafe { loaded(this) }.library.lock().clone()
}

/// Changes it. Only whoever is creating it does so.
pub unsafe fn change<T>(this: u64, how: impl FnOnce(&mut Library) -> T) -> T {
    // SAFETY: same as above.
    how(Arc::make_mut(&mut unsafe { loaded(this) }.library.lock()))
}

/// A type of a library, which stays open as long as the one that names it does.
#[derive(Clone, Copy, PartialEq)]
pub struct Place {
    pub owner: u64,
    pub index: usize,
}

impl Place {
    pub unsafe fn get(self) -> Result<Arc<Type>> {
        let library = unsafe { model(self.owner) };
        library.types.get(self.index).cloned().ok_or(NOT_FOUND)
    }
}

/// The library at that place in `sources`, open.
unsafe fn link(this: u64, library: &Library, source: usize) -> Result<u64> {
    let data = unsafe { loaded(this) };
    let known =
        |links: &Vec<(usize, u64)>| links.iter().find(|one| one.0 == source).map(|one| one.1);
    if let Some(found) = known(&data.links.lock()) {
        return Ok(found);
    }
    let wanted = library.sources.get(source).ok_or(NOT_FOUND)?;
    let new = load::linked(wanted, &data.path)?;
    let mut links = data.links.lock();
    if let Some(found) = known(&links) {
        drop(links);
        // Another thread has opened it at the same time.
        unsafe { release(new) };
        return Ok(found);
    }
    links.push((source, new));
    Ok(new)
}

/// Records that one of those it uses is already open.
pub unsafe fn keep_link(this: u64, source: usize, library: u64) {
    let mut links = unsafe { loaded(this) }.links.lock();
    if links.iter().all(|one| one.0 != source) {
        links.push((source, unsafe { again(library) }));
    }
}

pub fn index_of_id(library: &Library, id: &Id) -> Option<usize> {
    library.types.iter().position(|one| one.id == *id)
}

/// Which type a library names with that number.
pub unsafe fn resolve(this: u64, number: u32) -> Result<Place> {
    let library = unsafe { model(this) };
    let number = number & !AS_INTERFACE;
    if number & FOREIGN != 0 {
        let at = ((number & !FOREIGN) >> 2) as usize;
        let found = unsafe { loaded(this) }.foreign.lock().get(at).copied();
        let (owner, number) = found.ok_or(NOT_FOUND)?;
        return unsafe { resolve(owner, number) };
    }
    if number & 1 == 0 {
        library.own(number).ok_or(NOT_FOUND)?;
        let index = (number / TYPE_SIZE) as usize;
        return Ok(Place { owner: this, index });
    }
    let import = library
        .imports
        .get((number / IMPORT_SIZE) as usize)
        .ok_or(NOT_FOUND)?;
    let owner = unsafe { link(this, &library, import.source) }?;
    let other = unsafe { model(owner) };
    let index = match &import.sought {
        Sought::Id(id) => index_of_id(&other, id),
        Sought::Index(index) => Some(*index as usize).filter(|&at| at < other.types.len()),
    };
    Ok(Place {
        owner,
        index: index.ok_or(NOT_FOUND)?,
    })
}

/// The number by which `this` knows what another library calls `number`.
pub unsafe fn translate(this: u64, owner: u64, number: u32) -> u32 {
    if this == owner {
        return number;
    }
    let mut foreign = unsafe { loaded(this) }.foreign.lock();
    let known = foreign.iter().position(|&one| one == (owner, number));
    let at = known.unwrap_or_else(|| {
        foreign.push((owner, number));
        foreign.len() - 1
    });
    FOREIGN | (at as u32) << 2
}

// --- The object ---

static TABLE: Table<17> = Table([
    query_interface as *const (),
    Object::<Loaded>::add_reference as *const (),
    Object::<Loaded>::release as *const (),
    count as *const (),
    get as *const (),
    get_kind as *const (),
    get_by_id as *const (),
    attributes as *const (),
    get_compiler as *const (),
    documentation as *const (),
    is_name as *const (),
    find_name as *const (),
    release_attributes as *const (),
    custom as *const (),
    statistics as *const (),
    more_documentation as *const (),
    all_custom as *const (),
]);

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[TYPE_LIBRARY, TYPE_LIBRARY_2]) }
}

unsafe extern "system" fn count(this: u64) -> u32 {
    unsafe { model(this) }.types.len() as u32
}

unsafe extern "system" fn get(this: u64, index: u32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let place = Place {
        owner: this,
        index: index as usize,
    };
    unsafe {
        *target = 0;
        match place.get() {
            Ok(_) => *target = Information::create(place, false),
            Err(error) => return error,
        }
    }
    S_OK
}

unsafe extern "system" fn get_kind(this: u64, index: u32, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    match unsafe { model(this) }.types.get(index as usize) {
        Some(found) => unsafe { *target = found.which },
        None => return NOT_FOUND,
    }
    S_OK
}

unsafe extern "system" fn get_by_id(this: u64, id: *const Id, target: *mut u64) -> i32 {
    if target.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        match index_of_id(&model(this), &*id) {
            Some(index) => *target = Information::create(Place { owner: this, index }, false),
            None => return NOT_FOUND,
        }
    }
    S_OK
}

unsafe extern "system" fn attributes(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = library_attributes(&model(this)) };
    S_OK
}

unsafe extern "system" fn release_attributes(_this: u64, block: u64) {
    unsafe { release_block(block) };
}

unsafe extern "system" fn get_compiler(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = compiler::of_library(this) };
    S_OK
}

/// Where the help file is: next to the library.
pub unsafe fn help_file(this: u64) -> Option<Text> {
    let file = unsafe { model(this) }.help_file.clone()?;
    let is_slash = |&unit: &u16| unit == b'\\' as u16 || unit == b'/' as u16;
    if file.iter().any(is_slash) {
        return Some(file);
    }
    let path = &unsafe { loaded(this) }.path;
    let folder = path.iter().rposition(is_slash);
    let mut whole = path[..folder.map_or(0, |at| at + 1)].to_vec();
    whole.extend(file);
    Some(whole)
}

unsafe extern "system" fn documentation(
    this: u64,
    index: i32,
    name: *mut *mut u16,
    text: *mut *mut u16,
    topic: *mut u32,
    file: *mut *mut u16,
) -> i32 {
    let library = unsafe { model(this) };
    let (own_name, help) = match index {
        NIL => (library.name.as_deref(), &library.help),
        _ => match library.types.get(index as usize) {
            Some(found) => (Some(&found.name[..]), &found.help),
            None => return NOT_FOUND,
        },
    };
    let run = || unsafe {
        give_text(name, own_name)?;
        give_text(text, help.text.as_deref())?;
        give(topic, help.topic);
        give_text(file, help_file(this).as_deref())
    };
    status(run())
}

unsafe extern "system" fn more_documentation(
    this: u64,
    index: i32,
    _language: u32,
    text: *mut *mut u16,
    number: *mut u32,
    file: *mut *mut u16,
) -> i32 {
    let library = unsafe { model(this) };
    let help = match index {
        NIL => &library.help,
        _ => match library.types.get(index as usize) {
            Some(found) => &found.help,
            None => return NOT_FOUND,
        },
    };
    let run = || unsafe {
        give_text(text, help.text.as_deref())?;
        give(number, help.text_number);
        give_text(file, library.text_file.as_deref())
    };
    status(run())
}

/// A name of the library that matches that one, with the case it has there: that of a type, with
/// `NIL`, or that of one of its parts, with its number.
fn named<'a>(one: &'a Type, name: &[u16]) -> Option<(&'a [u16], i32)> {
    if is_same(&one.name, name) {
        return Some((&one.name, NIL));
    }
    let functions = one
        .functions
        .iter()
        .map(|one| (one.name.as_deref(), one.id));
    let variables = one
        .variables
        .iter()
        .map(|one| (one.name.as_deref(), one.id));
    functions
        .chain(variables)
        .filter_map(|(own, id)| Some((own?, id)))
        .find(|(own, _)| is_same(own, name))
}

unsafe extern "system" fn is_name(this: u64, name: *mut u16, _hash: u32, target: *mut i32) -> i32 {
    if target.is_null() || name.is_null() {
        return E_INVALIDARG;
    }
    let library = unsafe { model(this) };
    let wanted = unsafe { crate::text(name) };
    let found = library.types.iter().find_map(|one| named(one, wanted));
    unsafe {
        *target = found.is_some() as i32;
        if let Some((own, _)) = found {
            // It has the same length.
            name.copy_from(own.as_ptr(), own.len());
        }
    }
    S_OK
}

unsafe extern "system" fn find_name(
    this: u64,
    name: *mut u16,
    _hash: u32,
    informations: *mut u64,
    members: *mut i32,
    count: *mut u16,
) -> i32 {
    if [
        name.is_null(),
        informations.is_null(),
        members.is_null(),
        count.is_null(),
    ]
    .contains(&true)
    {
        return E_INVALIDARG;
    }
    let library = unsafe { model(this) };
    let wanted = unsafe { crate::text(name) };
    let found = library.types.iter().enumerate();
    let found = found.filter_map(|(index, one)| Some((index, named(one, wanted)?.1)));
    unsafe {
        let mut written = 0;
        for (index, id) in found.take(*count as usize) {
            let place = Place { owner: this, index };
            informations
                .add(written)
                .write(Information::create(place, false));
            members.add(written).write(id);
            written += 1;
        }
        *count = written as u16;
    }
    S_OK
}

unsafe extern "system" fn statistics(this: u64, unique: *mut u32, letters: *mut u32) -> i32 {
    if unique.is_null() {
        return E_INVALIDARG;
    }
    let names = unsafe { model(this) }.names;
    unsafe {
        give(unique, names.0);
        give(letters, names.1);
    }
    S_OK
}

// --- Datos propios ---

/// Leaves in a `VARIANT` the data with that identifier, or nothing if there is none.
pub unsafe fn give_custom(data: &Custom, id: *const Id, target: *mut u8) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let found = data.iter().find(|one| one.0 == *id);
        match found.map(|one| one.1.variant()).unwrap_or(Ok([0; 3])) {
            Ok(value) => target.cast::<[u64; 3]>().write(value),
            Err(error) => return error,
        }
    }
    S_OK
}

/// `CUSTDATAITEM`.
#[repr(C)]
struct Item {
    id: Id,
    value: [u64; 3],
}

/// `CUSTDATA`.
#[repr(C)]
pub struct AllCustom {
    count: u32,
    items: *mut Item,
}

pub unsafe fn give_all_custom(data: &Custom, target: *mut AllCustom) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = AllCustom {
            count: 0,
            items: null_mut(),
        };
        if data.is_empty() {
            return S_OK;
        }
        let items: *mut Item = CoTaskMemAlloc(size_of::<Item>() * data.len()).cast();
        if items.is_null() {
            return crate::E_OUTOFMEMORY;
        }
        (*target).items = items;
        for (at, (id, value)) in data.iter().enumerate() {
            let value = value.variant().unwrap_or([0; 3]);
            items.add(at).write(Item { id: *id, value });
        }
        (*target).count = data.len() as u32;
    }
    S_OK
}

pub unsafe extern "system" fn ClearCustData(data: *mut AllCustom) {
    unsafe {
        let Some(data) = data.as_mut() else {
            return;
        };
        for at in 0..data.count as usize {
            let value = &raw mut (*data.items.add(at)).value;
            variant::VariantClear(value.cast());
        }
        CoTaskMemFree(data.items.cast());
        *data = AllCustom {
            count: 0,
            items: null_mut(),
        };
    }
}

unsafe extern "system" fn custom(this: u64, id: *const Id, target: *mut u8) -> i32 {
    unsafe { give_custom(&model(this).custom, id, target) }
}

unsafe extern "system" fn all_custom(this: u64, target: *mut AllCustom) -> i32 {
    unsafe { give_all_custom(&model(this).custom, target) }
}

impl Constant {
    /// As a `VARIANT`, which the receiver releases.
    pub fn variant(&self) -> Result<[u64; 3]> {
        Ok(match self {
            Self::Number(kind, value) => [*kind as u64, *value, 0],
            Self::Text(text) => {
                let text = crate::new_text(text)?;
                [variant::kind::BSTR as u64, text as u64, 0]
            }
        })
    }

    /// The same, but `parts` releases it.
    pub fn kept(&self, parts: &mut Parts) -> [u64; 3] {
        let value = self.variant().unwrap_or([0; 3]);
        if let Self::Text(_) = self {
            parts.keep_text(value[1] as *mut u16);
        }
        value
    }

    /// From a `VARIANT`, if it is one of those that can be stored.
    pub unsafe fn read(value: *const u8) -> Result<Self> {
        use variant::kind;
        unsafe {
            Ok(match variant::kind_of(value) {
                kind::BSTR => Self::Text(variant::text(variant::content(value)).to_vec()),
                kind @ (kind::I1 | kind::UI1) => {
                    Self::Number(kind, variant::content::<u8>(value) as u64)
                }
                kind @ (kind::I2 | kind::UI2 | kind::BOOL) => {
                    Self::Number(kind, variant::content::<u16>(value) as u64)
                }
                kind @ (kind::I4 | kind::UI4 | kind::R4 | kind::INT | kind::UINT | kind::ERROR) => {
                    Self::Number(kind, variant::content::<u32>(value) as u64)
                }
                kind @ (kind::R8 | kind::CY | kind::DATE | kind::I8 | kind::UI8) => {
                    Self::Number(kind, variant::content(value))
                }
                // Of the objects, only none.
                kind @ (kind::EMPTY | kind::NULL | kind::UNKNOWN | kind::DISPATCH) => {
                    Self::Number(kind, 0)
                }
                _ => return Err(E_INVALIDARG),
            })
        }
    }
}

/// Frees a COM string that was made here.
pub unsafe fn free_text(text: *mut u16) {
    unsafe { SysFreeString(text) };
}

/// Another reference to the library.
pub unsafe fn again(this: u64) -> u64 {
    unsafe { add_reference(this) };
    this
}

/// The identifier, as `object` compares it.
pub fn number_of(id: &Id) -> u128 {
    // SAFETY: they are the sixteen bytes that are read.
    unsafe { guid(id.as_ptr()) }
}
