//! A thing of the explorer as an object (`IShellItem`), and several (`IShellItemArray`). It is what
//! the new open and save dialogs give and receive.

use crate::items::{Place, content, elements, from_path, give, resolve};
use crate::object::{Object, Table, guid, method, query, release};
use crate::owned::{Owned, Part, part_query};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, FILE_NOT_FOUND, S_FALSE, S_OK};
use crate::{
    FOLDERS, bin, contents, info, logical, object, paths, properties, system_images, urls,
};
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;

const ITEM: u128 = 0x43826D1E_E718_42EE_BC55_A1E261C37BFE;
const ITEM_2: u128 = 0x7E9FB0D3_919F_4307_AB2E_9B1860310C93;
const IMAGE_FACTORY: u128 = 0xBCC18B79_BA16_442F_80C4_8A59C30C463B;
const ITEM_ARRAY: u128 = 0xB63EA76D_1F85_456F_A19C_48159EFA858B;
const ITEM_LIST: u128 = 0x70629033_E363_4A28_A567_0DB78006E6D7;
/// Only the ones from here have it: that is how an object given by the program is known to be one
/// of these.
const OWN_ITEM: u128 = 0x6D696F73_0001_4000_8000_6974656D0001;

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;

/// A thing, with its identifier list.
type Item = Object<Vec<u8>>;

static ITEM_TABLE: Table<21> = Table([
    item_query as *const (),
    Item::add_reference as *const (),
    Item::release as *const (),
    item_as as *const (),
    item_parent as *const (),
    item_name as *const (),
    item_attributes as *const (),
    item_compare as *const (),
    // The part of `IShellItem2`.
    item_store as *const (),
    item_store_with as *const (),
    item_store_for as *const (),
    item_descriptions as *const (),
    item_update as *const (),
    item_value as *const (),
    item_class as *const (),
    item_time as *const (),
    item_number::<i32> as *const (),
    item_text as *const (),
    item_number::<u32> as *const (),
    item_number::<u64> as *const (),
    item_bool as *const (),
]);

unsafe extern "system" fn item_store(this: u64, how: u32, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        match place_of(this) {
            Some(place) => properties::give_store(&place, how, id, target),
            None => E_FAIL,
        }
    }
}

unsafe extern "system" fn item_store_with(
    this: u64,
    how: u32,
    _creator: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe { item_store(this, how, id, target) }
}

/// Gives them all: the requested ones are among them.
unsafe extern "system" fn item_store_for(
    this: u64,
    _keys: u64,
    _count: u32,
    how: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe { item_store(this, how, id, target) }
}

/// There are no described properties.
unsafe extern "system" fn item_descriptions(_: u64, _key: u64, _id: u64, target: *mut u64) -> i32 {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    E_NOTIMPL
}

/// What is there now is always looked at.
extern "system" fn item_update(_: u64, _context: u64) -> i32 {
    S_OK
}

unsafe extern "system" fn item_value(this: u64, key: *const u8, target: *mut [u64; 3]) -> i32 {
    unsafe { properties::value(place_of(this), key, target) }
}

/// No property is a class.
extern "system" fn item_class(_: u64, _key: u64, _target: u64) -> i32 {
    const NOT_FOUND: i32 = 0x8007_0490_u32 as i32;
    NOT_FOUND
}

unsafe extern "system" fn item_time(this: u64, key: *const u8, target: *mut u64) -> i32 {
    unsafe { properties::time(place_of(this), key, target) }
}

unsafe extern "system" fn item_number<T: TryFrom<u64>>(
    this: u64,
    key: *const u8,
    target: *mut T,
) -> i32 {
    unsafe { properties::number(place_of(this), key, target) }
}

unsafe extern "system" fn item_text(this: u64, key: *const u8, target: *mut *mut u16) -> i32 {
    unsafe { properties::text(place_of(this), key, target) }
}

unsafe extern "system" fn item_bool(this: u64, key: *const u8, target: *mut i32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let mut number = 0u64;
        let status = properties::number(place_of(this), key, &mut number);
        *target = (number != 0) as i32;
        status
    }
}

/// What gives the image of something (`IShellItemImageFactory`). It holds the thing.
static IMAGE_TABLE: Table<4> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    item_image as *const (),
]);

/// A bitmap with the icon in the center. There are no thumbnails of what it has inside.
unsafe extern "system" fn item_image(this: u64, size: u64, how: u32, target: *mut u64) -> i32 {
    /// `SIIGBF_THUMBNAILONLY` e `SIIGBF_INCACHEONLY`.
    const ONLY_THUMBNAIL: u32 = 8;
    const NO_THUMBNAIL: i32 = 0x8004_B200_u32 as i32;
    let (width, height) = (size as i32, (size >> 32) as i32);
    if target.is_null() || width <= 0 || height <= 0 {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if how & ONLY_THUMBNAIL != 0 {
            return NO_THUMBNAIL;
        }
        let Some(place) = place_of(Part::at(this).data.0) else {
            return E_FAIL;
        };
        let index = info::image_of(&place);
        *target = system_images::bitmap(index, width, height);
        if *target == 0 { E_FAIL } else { S_OK }
    }
}

pub fn from_list(list: &[u8]) -> u64 {
    Item::create(&ITEM_TABLE, [list, &[0, 0]].concat())
}

/// The thing at a full path.
pub fn from_whole_path(path: &[u16]) -> Result<u64, i32> {
    from_path(path).map(|list| from_list(&list))
}

/// The path of a thing, which may be an object of the program.
pub unsafe fn path_of(item: u64) -> Result<Vec<u16>, i32> {
    type Name = unsafe extern "system" fn(u64, u32, *mut *mut u16) -> i32;
    let mut name = ptr::null_mut();
    unsafe {
        let status = method::<Name>(item, 5)(item, form::PATH, &mut name);
        if status != S_OK {
            return Err(status);
        }
        let path = units(name).to_vec();
        CoTaskMemFree(name.cast());
        Ok(path)
    }
}

/// Gives the requested interface of a newly made object, which the caller keeps.
pub unsafe fn hand_over(made: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let status = method::<Query>(made, 0)(made, id, target);
        release(made);
        status
    }
}

unsafe extern "system" fn item_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        if !target.is_null() && guid(id) == IMAGE_FACTORY {
            *target = Part::create(&IMAGE_TABLE, Owned::new(this));
            return S_OK;
        }
        query(this, id, target, &[ITEM, ITEM_2, OWN_ITEM])
    }
}

/// The thing as another object: data, or the folder it is.
unsafe extern "system" fn item_as(
    this: u64,
    _context: u64,
    kind: *const u8,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    /// `BHID_SFObject`: if it is a folder, the folder.
    const FOLDER: u128 = 0x3981E224_F559_11D3_8E3A_00C04F6837D5;
    /// `BHID_SFViewObject`: what the folder gives to be viewed.
    const FOR_VIEW: u128 = 0x3981E226_F559_11D3_8E3A_00C04F6837D5;
    /// `BHID_EnumItems` and `BHID_PropertyStore`.
    const CONTENTS: u128 = 0x94F60519_2850_4924_AA5A_D15E84868039;
    const PROPERTIES: u128 = 0x0384E1A4_1523_439C_A4C8_AB911052F586;
    type View = unsafe extern "system" fn(u64, u64, *const u8, *mut u64) -> i32;
    if target.is_null() || kind.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let which = object::guid(kind);
        match which {
            FOLDER | FOR_VIEW => {}
            CONTENTS => return inside(this, id, target),
            PROPERTIES => return item_store(this, 0, id, target),
            _ => return as_data(&[this], kind, id, target),
        }
        *target = 0;
        let list = content(Item::at(this).data.as_ptr());
        match place_of(this) {
            Some(Place::Path(path)) if !paths::is_folder(&path) => return E_NOINTERFACE,
            None => return E_FAIL,
            _ => {}
        }
        let folder = crate::folder::of_list(list);
        if which == FOLDER {
            return hand_over(folder, id, target);
        }
        let status = method::<View>(folder, 8)(folder, 0, id, target);
        release(folder);
        status
    }
}

/// What is inside, as `IEnumShellItems`.
unsafe fn inside(this: u64, id: *const u8, target: *mut u64) -> i32 {
    const FOLDERS_AND_FILES: u32 = 0x20 | 0x40;
    const EVERYTHING: u32 = FOLDERS_AND_FILES | 0x80;
    unsafe {
        *target = 0;
        let place = match place_of(this) {
            Some(Place::Path(path)) if !paths::is_folder(&path) => return E_NOINTERFACE,
            Some(place) => place,
            None => return E_FAIL,
        };
        let own = content(Item::at(this).data.as_ptr());
        let children = match contents::elements(&place, EVERYTHING) {
            Ok(children) => children,
            Err(status) => return status,
        };
        let items = children
            .iter()
            .map(|child| from_list(&[own, child].concat()));
        let items = Several::new(items.collect(), 0);
        hand_over(Array::create(&LIST_TABLE, items), id, target)
    }
}

unsafe fn as_data(items: &[u64], kind: *const u8, id: *const u8, target: *mut u64) -> i32 {
    /// `BHID_DataObject`.
    const DATA: u128 = 0xB8C0BD9F_ED24_455C_83E6_D5390C4FE8C4;
    if target.is_null() || kind.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if object::guid(kind) != DATA {
            return E_NOTIMPL;
        }
        let paths = items.iter().map(|&item| match place_of(item) {
            Some(Place::Path(path)) => Some(path),
            _ => None,
        });
        match paths.collect::<Option<Vec<_>>>() {
            Some(paths) => hand_over(crate::data::of_files(&paths), id, target),
            None => E_NOTIMPL,
        }
    }
}

unsafe fn place_of(this: u64) -> Option<Place> {
    unsafe { resolve(Item::at(this).data.as_ptr()) }
}

unsafe extern "system" fn item_parent(this: u64, target: *mut u64) -> i32 {
    /// The empty list is the desktop, which is not inside anything.
    const NO_PARENT: i32 = 0x8004_0001_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let list = content(Item::at(this).data.as_ptr());
        let Some(last) = elements(list).last() else {
            return NO_PARENT;
        };
        *target = from_list(&list[..list.len() - last.len()]);
    }
    S_OK
}

/// Ways of saying the name (`SIGDN`).
pub mod form {
    pub const SHOWN: u32 = 0;
    pub const NAME: u32 = 0x8001_8001;
    pub const WHOLE: u32 = 0x8002_8000;
    pub const EDITED: u32 = 0x8003_1001;
    pub const WHOLE_EDITED: u32 = 0x8004_C000;
    pub const PATH: u32 = 0x8005_8000;
    pub const URL: u32 = 0x8006_8000;
    pub const ADDRESS_BAR: u32 = 0x8007_C001;
    pub const RELATIVE: u32 = 0x8008_0001;
    pub const FOR_SCREEN: u32 = 0x8009_4001;
}

pub fn name(place: &Place, form: u32) -> Result<Vec<u16>, i32> {
    let is_shown = matches!(
        form,
        form::SHOWN | form::EDITED | form::ADDRESS_BAR | form::RELATIVE | form::FOR_SCREEN
    );
    let path = match place {
        Place::Path(path) => path,
        Place::Desktop if matches!(form, form::PATH | form::URL) => &crate::items::desktop(),
        Place::Desktop if is_shown => return Ok(wide("Escritorio")),
        Place::Desktop => return Ok(crate::items::desktop()),
        Place::Computer => {
            return match form {
                form::PATH => Err(E_INVALIDARG),
                form::URL => Err(E_NOTIMPL),
                form::NAME | form::WHOLE => Ok(wide(crate::items::COMPUTER_NAME)),
                _ => Ok(wide("Este equipo")),
            };
        }
        Place::Bin => {
            return match form {
                form::PATH => Err(E_INVALIDARG),
                form::URL => Err(E_NOTIMPL),
                form::NAME | form::WHOLE => Ok(wide(bin::PARSING_NAME)),
                _ => Ok(wide(bin::NAME)),
            };
        }
    };
    let last = match path[..] {
        // That of a drive is the drive itself, without the backslash.
        [_, COLON, BACKSLASH] => &path[..2],
        _ => &path[paths::name_start(path)..],
    };
    match form {
        _ if is_shown => Ok(match bin::about(path) {
            Some(deleted) => deleted.name().to_vec(),
            None => info::shown_name(path),
        }),
        form::NAME => Ok(last.to_vec()),
        form::WHOLE | form::WHOLE_EDITED | form::PATH => Ok(path.clone()),
        form::URL => Ok(wide(&urls::from_path(path))),
        _ => Err(E_INVALIDARG),
    }
}

unsafe extern "system" fn item_name(this: u64, form: u32, target: *mut *mut u16) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = ptr::null_mut();
        let Some(place) = place_of(this) else {
            return E_FAIL;
        };
        let name = match name(&place, form) {
            Ok(name) => name,
            Err(status) => return status,
        };
        *target = allocated(&name);
        match (*target).is_null() {
            true => E_OUTOFMEMORY,
            false => S_OK,
        }
    }
}

unsafe fn attributes_of(this: u64, asked: u32) -> u32 {
    const RENAME: u32 = 0x10;
    const DELETE: u32 = 0x20;
    let Some(place) = (unsafe { place_of(this) }) else {
        return 0;
    };
    let own = match &place {
        // It can be removed from the desktop.
        Place::Computer => RENAME | DELETE,
        Place::Path(path) if path.len() == 3 => RENAME,
        _ => 0,
    };
    (info::shell_attributes(&place) | own) & asked
}

/// Answers whether it has everything that is asked.
unsafe extern "system" fn item_attributes(this: u64, asked: u32, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = attributes_of(this, asked);
        if *target == asked { S_OK } else { S_FALSE }
    }
}

/// Folders first, and then by name, item by item.
unsafe extern "system" fn item_compare(this: u64, other: u64, _how: u32, order: *mut i32) -> i32 {
    if other == 0 || order.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let mut own = 0;
        *order = 0;
        let id = own_id();
        if method::<Query>(other, 0)(other, id.as_ptr(), &mut own) != S_OK {
            return E_NOINTERFACE;
        }
        *order = compare(this, own);
        release(own);
        if *order == 0 { S_OK } else { S_FALSE }
    }
}

unsafe fn compare(a: u64, b: u64) -> i32 {
    const FOLDER: u32 = 0x2000_0000;
    let (Some(first), Some(second)) = (unsafe { (place_of(a), place_of(b)) }) else {
        return 0;
    };
    let (Place::Path(first), Place::Path(second)) = (&first, &second) else {
        // SAFETY: they are objects from here.
        let depth = |item| unsafe { elements(content(Item::at(item).data.as_ptr())).count() };
        return depth(a) as i32 - depth(b) as i32;
    };
    let mut pieces = (first.split(is_bar), second.split(is_bar));
    loop {
        let (one, other) = match (pieces.0.next(), pieces.1.next()) {
            (Some(one), Some(other)) => (one, other),
            (None, None) => return 0,
            // The one above goes first.
            (None, _) => return -1,
            (_, None) => return 1,
        };
        if same(one, other) {
            continue;
        }
        // SAFETY: they are objects from here, and the texts end in a null.
        return unsafe {
            let is_folder = |item| attributes_of(item, FOLDER) != 0;
            match (is_folder(a), is_folder(b)) {
                (true, false) => -1,
                (false, true) => 1,
                _ => {
                    let (one, other) = (terminated(one), terminated(other));
                    logical::StrCmpLogicalW(one.as_ptr(), other.as_ptr())
                }
            }
        };
    }
}

fn is_bar(c: &u16) -> bool {
    *c == BACKSLASH
}

/// `OWN_ITEM` as `QueryInterface` expects it.
fn own_id() -> [u8; 16] {
    let mut bytes = OWN_ITEM.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

// --- Varias ---

struct Several {
    items: Vec<u64>,
    /// How far whoever walks them has got.
    next: AtomicUsize,
}

impl Several {
    fn new(items: Vec<u64>, next: usize) -> Self {
        let next = AtomicUsize::new(next);
        Self { items, next }
    }

    /// The same ones, for another object.
    fn shared(&self) -> Vec<u64> {
        // SAFETY: they live as long as this object does.
        let keep = |&item: &u64| unsafe { object::add_reference(item) };
        self.items.iter().for_each(keep);
        self.items.clone()
    }
}

impl Drop for Several {
    fn drop(&mut self) {
        // SAFETY: this reference is its own.
        self.items.iter().for_each(|&item| unsafe { release(item) });
    }
}

type Array = Object<Several>;

static ARRAY_TABLE: Table<10> = Table([
    array_query as *const (),
    Array::add_reference as *const (),
    Array::release as *const (),
    array_as as *const (),
    no_properties as *const (),
    no_properties as *const (),
    array_attributes as *const (),
    array_count as *const (),
    array_item as *const (),
    array_list as *const (),
]);

unsafe extern "system" fn array_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[ITEM_ARRAY]) }
}

unsafe extern "system" fn array_as(
    this: u64,
    _context: u64,
    kind: *const u8,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe { as_data(&Array::at(this).data.items, kind, id, target) }
}

unsafe extern "system" fn no_properties(
    _: u64,
    _kind: u64,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    E_NOTIMPL
}

/// Those they all have, or those any of them has.
unsafe extern "system" fn array_attributes(
    this: u64,
    how: u32,
    asked: u32,
    target: *mut u32,
) -> i32 {
    const ANY: u32 = 2;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let items = &Array::at(this).data.items;
        let each = items.iter().map(|&item| attributes_of(item, asked));
        *target = match how & 3 {
            ANY => each.fold(0, |all, one| all | one),
            _ => each.fold(asked, |all, one| all & one),
        };
        if *target == asked { S_OK } else { S_FALSE }
    }
}

unsafe extern "system" fn array_count(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = Array::at(this).data.items.len() as u32 };
    S_OK
}

unsafe extern "system" fn array_item(this: u64, at: u32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let Some(&item) = Array::at(this).data.items.get(at as usize) else {
            return E_FAIL;
        };
        object::add_reference(item);
        *target = item;
    }
    S_OK
}

unsafe extern "system" fn array_list(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let data = unsafe { &Array::at(this).data };
    unsafe { *target = Array::create(&LIST_TABLE, Several::new(data.shared(), 0)) };
    S_OK
}

/// `IEnumShellItems`.
static LIST_TABLE: Table<7> = Table([
    list_query as *const (),
    Array::add_reference as *const (),
    Array::release as *const (),
    list_next as *const (),
    list_skip as *const (),
    list_reset as *const (),
    list_clone as *const (),
]);

unsafe extern "system" fn list_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[ITEM_LIST]) }
}

unsafe extern "system" fn list_next(
    this: u64,
    asked: u32,
    target: *mut u64,
    given: *mut u32,
) -> i32 {
    if target.is_null() || given.is_null() && asked != 1 {
        return E_INVALIDARG;
    }
    unsafe {
        let data = &Array::at(this).data;
        let start = data.next.load(Relaxed);
        let rest = data.items[start..].iter().take(asked as usize);
        let mut count = 0;
        for &item in rest {
            object::add_reference(item);
            *target.add(count) = item;
            count += 1;
        }
        data.next.store(start + count, Relaxed);
        if !given.is_null() {
            *given = count as u32;
        }
        if count == asked as usize {
            S_OK
        } else {
            S_FALSE
        }
    }
}

unsafe extern "system" fn list_skip(this: u64, count: u32) -> i32 {
    let data = unsafe { &Array::at(this).data };
    let wanted = data.next.load(Relaxed) + count as usize;
    data.next.store(wanted.min(data.items.len()), Relaxed);
    if wanted <= data.items.len() {
        S_OK
    } else {
        S_FALSE
    }
}

unsafe extern "system" fn list_reset(this: u64) -> i32 {
    unsafe { Array::at(this).data.next.store(0, Relaxed) };
    S_OK
}

unsafe extern "system" fn list_clone(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let data = unsafe { &Array::at(this).data };
    let copy = Several::new(data.shared(), data.next.load(Relaxed));
    unsafe { *target = Array::create(&LIST_TABLE, copy) };
    S_OK
}

// --- The functions ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateItemFromParsingName(
    name: *const u16,
    _context: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut list = ptr::null_mut();
        let none = ptr::null_mut();
        let status = crate::items::SHParseDisplayName(name, 0, &mut list, 0, none);
        if status != S_OK {
            return status;
        }
        let status = SHCreateItemFromIDList(list, id, target);
        CoTaskMemFree(list);
        status
    }
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoTaskMemFree(block: *mut u8);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateItemFromIDList(
    list: *const u8,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() || list.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        hand_over(from_list(content(list)), id, target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateShellItemArrayFromIDLists(
    count: u32,
    lists: *const *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() || lists.is_null() || count == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let lists = core::slice::from_raw_parts(lists, count as usize);
        let items = lists.iter().map(|&list| from_list(content(list))).collect();
        *target = Array::create(&ARRAY_TABLE, Several::new(items, 0));
    }
    S_OK
}

/// The files that some data carries.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateShellItemArrayFromDataObject(
    data: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if data == 0 || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let files = crate::data::files_in(data);
        let items = files.iter().map(|path| from_whole_path(path));
        match items.collect::<Result<Vec<_>, _>>() {
            Ok(items) if items.is_empty() => E_FAIL,
            Ok(items) => hand_over(
                Array::create(&ARRAY_TABLE, Several::new(items, 0)),
                id,
                target,
            ),
            Err(status) => status,
        }
    }
}

/// A list with a single thing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateShellItemArrayFromShellItem(
    item: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if item == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut own = 0;
        let own_id = own_id();
        if method::<Query>(item, 0)(item, own_id.as_ptr(), &mut own) != S_OK {
            return E_NOINTERFACE;
        }
        let items = Several::new([own].into(), 0);
        hand_over(Array::create(&ARRAY_TABLE, items), id, target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetIDListFromObject(thing: u64, target: *mut *mut u8) -> i32 {
    if target.is_null() || thing == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        *target = ptr::null_mut();
        let mut own = 0;
        let id = own_id();
        if method::<Query>(thing, 0)(thing, id.as_ptr(), &mut own) != S_OK {
            // Also a folder, or data with a single file.
            if let Some(list) = crate::folder::list_of(thing) {
                return give(target, &list);
            }
            let Some(data) = crate::owned::ask(thing, crate::data::DATA_OBJECT) else {
                return E_NOINTERFACE;
            };
            return match &crate::data::files_in(data.0)[..] {
                [path] => match from_path(path) {
                    Ok(list) => give(target, &list),
                    Err(status) => status,
                },
                _ => E_NOINTERFACE,
            };
        }
        let status = give(target, content(Item::at(own).data.as_ptr()));
        release(own);
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetNameFromIDList(
    list: *const u8,
    form: u32,
    target: *mut *mut u16,
) -> i32 {
    if list.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let item = from_list(content(list));
        let status = item_name(item, form, target);
        release(item);
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetKnownFolderItem(
    folder: *const u8,
    _flags: u32,
    _token: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if folder.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let wanted = object::guid(folder);
        if wanted == bin::KNOWN_ID {
            return hand_over(from_list(&bin::ELEMENT), id, target);
        }
        let Some(folder) = FOLDERS.iter().find(|folder| folder.id == wanted) else {
            return FILE_NOT_FOUND;
        };
        let mut path = crate::place(folder, true);
        path.pop(); // the null
        match from_path(&path) {
            Ok(list) => hand_over(from_list(&list), id, target),
            Err(status) => status,
        }
    }
}
