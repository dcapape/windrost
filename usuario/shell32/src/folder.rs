//! A folder as an object (`IShellFolder`) and the menu of what is in it (`IContextMenu`). Explorers
//! show that menu with their own entries first, so it only has what they cannot know how to do:
//! opening and choosing what with.

use crate::columns::{self, Facts};
use crate::data::{DATA_OBJECT, of_files};
use crate::execute::open_file;
use crate::file_stream::SHCreateStreamOnFileW;
use crate::item::{form, hand_over, name};
use crate::items::{self, Place, StrRet, content, elements, give, resolve};
use crate::lazy::lazy;
use crate::object::{Object, Table, guid, interface, method, query};
use crate::operation::Operation;
use crate::owned::{Owned, Part, ask, id_bytes, part_query};
use crate::system_images::{self, side};
use crate::text::*;
use crate::wininet::dates::SystemTime;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, FILE_NOT_FOUND, S_FALSE, S_OK};
use crate::{bin, contents, drive, drop, format, info, paths, view};
use alloc::vec::Vec;
use core::cmp::Ordering;

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
pub const FOLDER: u128 = interface(0x214E6);
pub const FOLDER_2: u128 = 0x93F2F68C_1D1B_11D3_A30E_00C04F79ABD1;
const PERSIST_FOLDER_2: u128 = 0x1AC3D9F0_175C_11D1_95BE_00609797EA4F;
const MENU: u128 = interface(0x214E4);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn MoveFileW(from: *const u16, to: *const u16) -> i32;
}

lazy! { c"user32.dll":
    fn InsertMenuW(menu: u64, before: u32, flags: u32, id: u64, text: *const u16) -> i32;
    fn SetMenuDefaultItem(menu: u64, item: u32, by_position: u32) -> i32;
}

/// A folder, with its identifier list.
type Folder = Object<Vec<u8>>;

static FOLDER_TABLE: Table<20> = Table([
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
    default_search as *const (),
    searches as *const (),
    default_column as *const (),
    column_state as *const (),
    detail as *const (),
    detail_text as *const (),
    column_property as *const (),
]);

/// The folder as `IPersistFolder2`, which says which one it is. It holds the folder.
static PERSIST_TABLE: Table<6> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    persist_class as *const (),
    persist_begin as *const (),
    persist_list as *const (),
]);

fn new_folder(list: &[u8]) -> u64 {
    Folder::create(&FOLDER_TABLE, list.to_vec())
}

unsafe extern "system" fn folder_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    const PERSIST: u128 = interface(0x10C);
    const PERSIST_FOLDER: u128 = interface(0x214EA);
    unsafe {
        if !target.is_null() && matches!(guid(id), PERSIST | PERSIST_FOLDER | PERSIST_FOLDER_2) {
            *target = Part::create(&PERSIST_TABLE, Owned::new(this));
            return S_OK;
        }
        query(this, id, target, &[FOLDER, FOLDER_2])
    }
}

unsafe extern "system" fn persist_class(this: u64, target: *mut u128) -> i32 {
    const DESKTOP: u128 = interface(0x21400);
    // `CLSID_MyComputer` and `CLSID_ShellFSFolder`.
    const COMPUTER: u128 = 0x20D04FE0_3AEA_1069_A2D8_08002B30309D;
    const ON_DISK: u128 = 0xF3364BA0_65B9_11CE_A9BA_00AA004AE837;
    unsafe {
        let class = match place_in(Part::at(this).data.0, core::ptr::null()) {
            Some(Place::Bin) => bin::CLASS,
            Some(Place::Desktop) => DESKTOP,
            Some(Place::Computer) => COMPUTER,
            _ => ON_DISK,
        };
        target.cast::<[u8; 16]>().write_unaligned(id_bytes(class));
    }
    S_OK
}

/// It already knows which one it is.
extern "system" fn persist_begin(_: u64, _list: *const u8) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn persist_list(this: u64, target: *mut *mut u8) -> i32 {
    unsafe { give(target, &Folder::at(Part::at(this).data.0).data) }
}

/// The list of a folder, without the zeros at the end, if it can tell it. It may be the program's.
pub unsafe fn list_of(folder: u64) -> Option<Vec<u8>> {
    type List = unsafe extern "system" fn(u64, *mut *mut u8) -> i32;
    unsafe {
        let persist = ask(folder, PERSIST_FOLDER_2)?;
        let mut list = core::ptr::null_mut();
        let status = method::<List>(persist.0, 5)(persist.0, &mut list);
        if status != S_OK || list.is_null() {
            return None;
        }
        let own = content(list).to_vec();
        free(list);
        Some(own)
    }
}

/// The folder that a whole list names, without the zeros at the end.
pub fn of_list(list: &[u8]) -> u64 {
    new_folder(list)
}

/// Only the path of something in the folder, or of the folder itself, if it is on disk.
unsafe fn path_in(this: u64, child: *const u8) -> Option<Vec<u16>> {
    match unsafe { place_in(this, child) } {
        Some(Place::Path(path)) => Some(path),
        _ => None,
    }
}

// --- The columns (`IShellFolder2`) ---

extern "system" fn default_search(_: u64, _target: u64) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn searches(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// It is sorted by name, and that is also what is shown.
unsafe extern "system" fn default_column(
    _: u64,
    _reserved: u32,
    sort: *mut u32,
    display: *mut u32,
) -> i32 {
    for target in [sort, display] {
        if !target.is_null() {
            unsafe { *target = 0 };
        }
    }
    S_OK
}

unsafe extern "system" fn column_state(_: u64, column: u32, target: *mut u32) -> i32 {
    const TEXT: u32 = 1;
    const NUMBER: u32 = 2;
    const DATE: u32 = 3;
    const SHOWN: u32 = 0x10;
    let kind = match column as usize {
        columns::NAME | columns::KIND | columns::ORIGIN => TEXT,
        columns::SIZE => NUMBER,
        columns::TIME => DATE,
        _ => return E_INVALIDARG,
    };
    unsafe { *target = kind | SHOWN };
    S_OK
}

/// `SHCOLUMNID` of each column: the property and its number.
const STORAGE: u128 = 0xB725F130_47EF_101A_A5F1_02608C9EEBAC;
const PROPERTIES: [u32; 4] = [10, 12, 4, 14];
/// Those of what is in the Recycle Bin: where it was from and when it was deleted.
const DELETED: u128 = 0x9B174B33_40FF_11D2_A27E_00C04FC30871;
const DELETED_FROM: u32 = 2;
const DELETED_ON: u32 = 3;

#[repr(C)]
pub struct Property {
    group: [u8; 16],
    number: u32,
}

pub fn property_of(column: usize, in_bin: bool) -> Option<Property> {
    let (group, number) = match column {
        columns::ORIGIN if in_bin => (DELETED, DELETED_FROM),
        columns::TIME if in_bin => (DELETED, DELETED_ON),
        _ => (STORAGE, *PROPERTIES.get(column)?),
    };
    Some(Property {
        group: id_bytes(group),
        number,
    })
}

pub fn column_of(property: &Property) -> Option<usize> {
    if property.group == id_bytes(DELETED) {
        return match property.number {
            DELETED_FROM => Some(columns::ORIGIN),
            DELETED_ON => Some(columns::TIME),
            _ => None,
        };
    }
    let mut known = PROPERTIES.iter();
    let column = known.position(|&number| number == property.number)?;
    (property.group == id_bytes(STORAGE)).then_some(column)
}

/// Whether it is the Recycle Bin.
unsafe fn is_bin(this: u64) -> bool {
    matches!(
        unsafe { place_in(this, core::ptr::null()) },
        Some(Place::Bin)
    )
}

unsafe extern "system" fn column_property(this: u64, column: u32, target: *mut Property) -> i32 {
    match property_of(column as usize, unsafe { is_bin(this) }) {
        Some(property) => {
            unsafe { target.write(property) };
            S_OK
        }
        None => E_INVALIDARG,
    }
}

lazy! { c"oleaut32.dll":
    fn SysAllocStringLen(text: *const u16, length: u32) -> u64;
    fn SystemTimeToVariantTime(parts: *const SystemTime, target: *mut f64) -> i32;
}

/// A property of something, as a value.
unsafe extern "system" fn detail(
    this: u64,
    child: *const u8,
    property: *const Property,
    target: *mut [u64; 3],
) -> i32 {
    const EMPTY: u64 = 0;
    const DATE: u64 = 7;
    const TEXT: u64 = 8;
    const NUMBER: u64 = 21;
    if property.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = [EMPTY, 0, 0];
        let Some(column) = column_of(&*property) else {
            return E_FAIL;
        };
        let text = |text: &[u16]| [TEXT, SysAllocStringLen(text.as_ptr(), text.len() as u32), 0];
        let Some(place) = place_in(this, child) else {
            return E_INVALIDARG;
        };
        if column == columns::NAME {
            return match name(&place, form::SHOWN) {
                Ok(name) => {
                    *target = text(&name);
                    S_OK
                }
                Err(status) => status,
            };
        }
        let Place::Path(path) = place else {
            return E_FAIL;
        };
        let Some(facts) = Facts::of(&path) else {
            return FILE_NOT_FOUND;
        };
        let is_drive = path.len() == paths::root_length(&path);
        *target = match column {
            columns::SIZE if facts.is_folder() && !is_drive => return S_FALSE,
            columns::SIZE => [NUMBER, facts.size, 0],
            columns::TIME if is_drive => return S_FALSE,
            columns::TIME => {
                let mut date = 0.0;
                SystemTimeToVariantTime(&columns::local(facts.time), &mut date);
                [DATE, date.to_bits(), 0]
            }
            _ => text(&facts.text(&path, column)),
        };
    }
    S_OK
}

/// `SHELLDETAILS`.
#[repr(C)]
pub struct Details {
    pub format: i32,
    /// The width, in letters.
    pub width: i32,
    pub text: StrRet,
}

/// The text of a column or, without anything from the folder, its title.
unsafe extern "system" fn detail_text(
    this: u64,
    child: *const u8,
    column: u32,
    target: *mut Details,
) -> i32 {
    let kind = match unsafe { place_in(this, core::ptr::null()) } {
        Some(Place::Computer) => columns::Kind::Computer,
        Some(Place::Bin) => columns::Kind::Bin,
        _ => columns::Kind::Folder,
    };
    let column = column as usize;
    let Some((title, width, is_right)) = columns::header(kind, column) else {
        return E_INVALIDARG;
    };
    let text = match child.is_null() {
        true => wide(title),
        false => {
            let Some(place) = (unsafe { place_in(this, child) }) else {
                return E_INVALIDARG;
            };
            match (&place, column) {
                (_, columns::NAME) => match name(&place, form::SHOWN) {
                    Ok(name) => name,
                    Err(status) => return status,
                },
                (Place::Path(path), _) => {
                    Facts::of(path).map_or(Vec::new(), |facts| facts.text(path, column))
                }
                (_, columns::KIND) => wide("Carpeta del sistema"),
                _ => Vec::new(),
            }
        }
    };
    let Some(text) = StrRet::new(&text) else {
        return E_OUTOFMEMORY;
    };
    let details = Details {
        format: is_right as i32,
        width,
        text,
    };
    unsafe { target.write(details) };
    S_OK
}

/// What a list that starts in this folder names.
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
        if own.is_empty() && bin::is_named(name) {
            if !attributes.is_null() {
                *attributes &= info::shell_attributes(&Place::Bin);
            }
            return give(target, &bin::ELEMENT);
        }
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
                .map_or(0, |place| info::shell_attributes(&place));
        }
        if is_bin(this) {
            return give(target, &items::element(&path));
        }
        give(target, whole.strip_prefix(own).unwrap_or(&whole))
    }
}

unsafe extern "system" fn folder_contents(
    this: u64,
    _owner: u64,
    wanted: u32,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let Some(place) = place_in(this, core::ptr::null()) else {
            return E_FAIL;
        };
        match contents::of(&place, wanted) {
            Ok(list) => *target = list,
            Err(status) => return status,
        }
    }
    S_OK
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

/// A file, to read it.
unsafe extern "system" fn folder_storage(
    this: u64,
    child: *const u8,
    _context: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const STREAM: u128 = interface(0xC);
    if target.is_null() || child.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        match place_in(this, child) {
            Some(Place::Path(path)) if guid(id) == STREAM && !paths::is_folder(&path) => {
                SHCreateStreamOnFileW(terminated(&path).as_ptr(), 0, target)
            }
            _ => E_NOINTERFACE,
        }
    }
}

/// Which goes first: less than zero, zero or more than zero in the low half. Folders go first,
/// unless it is only asked whether they are the same one.
unsafe extern "system" fn folder_compare(
    this: u64,
    how: u64,
    one: *const u8,
    other: *const u8,
) -> i32 {
    const ONLY_NAMES: u64 = 0x1000_0000;
    const COLUMN: u64 = 0xFFFF;
    if one.is_null() || other.is_null() {
        return E_INVALIDARG;
    }
    let is_folder = |child: *const u8| match unsafe { place_in(this, child) } {
        Some(Place::Path(path)) => paths::is_folder(&path),
        _ => true,
    };
    let folders_first = || match how & ONLY_NAMES {
        0 => is_folder(other).cmp(&is_folder(one)),
        _ => Ordering::Equal,
    };
    let (mut left, mut right) = unsafe { (elements(content(one)), elements(content(other))) };
    let mut order = loop {
        let order = match (left.next(), right.next()) {
            (None, None) => break Ordering::Equal,
            (None, Some(_)) => break Ordering::Less,
            (Some(_), None) => break Ordering::Greater,
            (Some(left), Some(right)) => match (items::name_of(left), items::name_of(right)) {
                // What is in the Recycle Bin, by the name it had.
                (Some(left), Some(right)) => match [&left, &right].map(|path| bin::holds(path)) {
                    [true, true] => order(&bin::shown_name(&left), &bin::shown_name(&right))
                        .then_with(|| order(&left, &right)),
                    _ => order(&left, &right),
                },
                // "Este equipo" goes before the names.
                (left_name, right_name) => {
                    let by_kind = left_name.is_some().cmp(&right_name.is_some());
                    by_kind.then_with(|| left.cmp(right))
                }
            },
        };
        if order != Ordering::Equal {
            break folders_first().then(order);
        }
    };
    let column = (how & COLUMN) as usize;
    if order != Ordering::Equal && matches!(column, 1..columns::COUNT) {
        let paths = unsafe { (path_in(this, one), path_in(this, other)) };
        if let (Some(one), Some(other)) = paths
            && let (Some(facts), Some(others)) = (Facts::of(&one), Facts::of(&other))
        {
            let by_column = columns::compare((&one, &facts), (&other, &others), column);
            order = folders_first().then(by_column);
        }
    }
    order as i16 as u16 as i32
}

/// What belongs to the whole folder: the view of what is in it, where something is dropped and its
/// menu, which here has nothing.
unsafe extern "system" fn folder_view(
    this: u64,
    owner: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        *target = match guid(id) {
            view::VIEW => view::new(this, 0),
            MENU if is_bin(this) => Menu::create(&MENU_TABLE, Files::Bin),
            MENU => Menu::create(&MENU_TABLE, Files::Some(Vec::new())),
            drop::TARGET => match path_in(this, core::ptr::null()) {
                Some(path) => drop::target(path, owner),
                None => return E_NOINTERFACE,
            },
            _ => return E_NOINTERFACE,
        };
    }
    S_OK
}

/// Of what is asked, what they all have. Without any, the folder itself.
unsafe extern "system" fn folder_attributes(
    this: u64,
    count: u32,
    children: *const *const u8,
    attributes: *mut u32,
) -> i32 {
    if attributes.is_null() || children.is_null() && count != 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let own = [core::ptr::null()];
        let children = match count {
            0 => &own[..],
            _ => core::slice::from_raw_parts(children, count as usize),
        };
        for &child in children {
            let Some(place) = place_in(this, child) else {
                return E_INVALIDARG;
            };
            *attributes &= info::shell_attributes(&place);
        }
    }
    S_OK
}

/// Several things in the folder, as data or with their menu.
unsafe extern "system" fn folder_object(
    this: u64,
    owner: u64,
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
            MENU => Menu::create(&MENU_TABLE, Files::Some(files)),
            EXTRACT if files.len() == 1 => return icon_of(&files[0], None, id, target),
            drop::TARGET if files.len() == 1 && paths::is_folder(&files[0]) => {
                drop::target(files[0].clone(), owner)
            }
            _ => return E_NOINTERFACE,
        };
    }
    S_OK
}

unsafe extern "system" fn folder_name(
    this: u64,
    child: *const u8,
    how: u32,
    target: *mut StrRet,
) -> i32 {
    const IN_FOLDER: u32 = 1;
    const FOR_PARSING: u32 = 0x8000;
    if target.is_null() {
        return E_INVALIDARG;
    }
    let Some(place) = (unsafe { place_in(this, child) }) else {
        return E_INVALIDARG;
    };
    let form = match how & (IN_FOLDER | FOR_PARSING) {
        FOR_PARSING => form::WHOLE,
        0 | IN_FOLDER => form::SHOWN,
        _ => form::NAME,
    };
    match name(&place, form).map(|name| StrRet::new(&name)) {
        Ok(Some(name)) => unsafe { target.write(name) },
        Ok(None) => return E_OUTOFMEMORY,
        Err(status) => return status,
    }
    S_OK
}

/// Really changes the name, and gives the new item.
unsafe extern "system" fn folder_rename(
    this: u64,
    _owner: u64,
    child: *const u8,
    name: *const u16,
    _how: u32,
    target: *mut *mut u8,
) -> i32 {
    const ACCESS_DENIED: i32 = 0x8007_0005_u32 as i32;
    unsafe {
        if !target.is_null() {
            *target = core::ptr::null_mut();
        }
        let name = units(name);
        let forbidden = |&c: &u16| u8::try_from(c).is_ok_and(|c| b"\\/:*?\"<>|".contains(&c));
        if child.is_null() || name.is_empty() || name.iter().any(forbidden) {
            return E_INVALIDARG;
        }
        let Some(Place::Path(path)) = place_in(this, child) else {
            return ACCESS_DENIED;
        };
        if path.len() == paths::root_length(&path) {
            return ACCESS_DENIED;
        }
        let folder = &path[..paths::name_start(&path)];
        let new = [folder, name, &[0]].concat();
        if MoveFileW(terminated(&path).as_ptr(), new.as_ptr()) == 0 {
            return (0x8007_0000 | GetLastError() & 0xFFFF) as i32;
        }
        match target.is_null() {
            true => S_OK,
            false => give(target, &items::element(name)),
        }
    }
}

// --- The icon (`IExtractIconW`) ---

/// The path and, if it does not need to exist, its attributes.
type Extractor = Object<(Vec<u16>, Option<u32>)>;

/// An object that gives the icon of a file.
pub unsafe fn icon_of(
    path: &[u16],
    attributes: Option<u32>,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    let made = Extractor::create(&EXTRACT_TABLE, (path.to_vec(), attributes));
    unsafe { hand_over(made, id, target) }
}

unsafe fn icon_index(this: u64) -> i32 {
    let (path, attributes) = &unsafe { Extractor::at(this) }.data;
    match attributes {
        Some(attributes) => info::image(path, *attributes, false),
        None => info::image(path, info::attributes(path), true),
    }
}

const EXTRACT: u128 = interface(0x214FA);

static EXTRACT_TABLE: Table<5> = Table([
    extract_query as *const (),
    Extractor::add_reference as *const (),
    Extractor::release as *const (),
    icon_place as *const (),
    icon_extract as *const (),
]);

unsafe extern "system" fn extract_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[EXTRACT]) }
}

/// The name is that of the file, although it does not always hold the icon itself: that is why it
/// is said not to take it from there, but with `Extract`.
unsafe extern "system" fn icon_place(
    this: u64,
    _asked: u32,
    target: *mut u16,
    size: u32,
    index: *mut i32,
    flags: *mut u32,
) -> i32 {
    const NOT_A_FILE: u32 = 8;
    let path = &unsafe { Extractor::at(this) }.data.0;
    if target.is_null() || size == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        put(target, &path[..path.len().min(size as usize - 1)]);
        *index = icon_index(this);
        *flags = NOT_A_FILE;
    }
    S_OK
}

unsafe extern "system" fn icon_extract(
    this: u64,
    _name: *const u16,
    _index: u32,
    large: *mut u64,
    small: *mut u64,
    _sizes: u32,
) -> i32 {
    let index = unsafe { icon_index(this) };
    for (target, which) in [(large, side::LARGE), (small, side::SMALL)] {
        if !target.is_null() {
            unsafe { *target = system_images::icon(index, which) };
        }
    }
    S_OK
}

// --- The menu ---

/// What it was opened on: some files, or the whole Recycle Bin.
enum Files {
    Some(Vec<Vec<u16>>),
    Bin,
}

type Menu = Object<Files>;

static MENU_TABLE: Table<6> = Table([
    menu_query as *const (),
    Menu::add_reference as *const (),
    Menu::release as *const (),
    menu_fill as *const (),
    menu_run as *const (),
    menu_describe as *const (),
]);

/// The name of each menu entry, for the program and for the user.
const OPEN: (&str, &str) = ("open", "&Abrir");
const OPEN_WITH: (&str, &str) = ("openas", "Abrir co&n…");
const AS_ADMINISTRATOR: (&str, &str) = ("runas", "Ejecutar como a&dministrador");

const RESTORE: (&str, &str) = ("undelete", "&Restaurar");
const EMPTY: (&str, &str) = ("empty", "&Vaciar papelera de reciclaje");
/// Its text depends on the language.
const EJECT: (&str, &str) = ("eject", "");
const FORMAT: (&str, &str) = ("format", "");
/// They know how to do it if asked by name, but the explorer puts it in the menu.
const DELETE: (&str, &str) = ("delete", "&Eliminar");
const PROPERTIES_OF: (&str, &str) = ("properties", "P&ropiedades");

fn commands(files: &Files) -> &'static [(&'static str, &'static str)] {
    let files = match files {
        Files::Bin => return &[EMPTY],
        Files::Some(files) => files,
    };
    if !files.is_empty() && files.iter().all(|file| bin::holds(file)) {
        return &[RESTORE];
    }
    if let [file] = &files[..]
        && drive::is_ejectable(file)
    {
        return &[FORMAT, EJECT];
    }
    // A folder is opened by the explorer itself.
    if files.is_empty() || files.iter().any(|file| paths::is_folder(file)) {
        return &[];
    }
    let runs = |file: &Vec<u16>| {
        let extension = &file[paths::extension_start(file)..];
        let programs = [".exe", ".com", ".bat", ".cmd"].map(wide);
        programs.iter().any(|program| same(program, extension))
    };
    match &files[..] {
        [file] if !runs(file) => &[OPEN, OPEN_WITH],
        [_] => &[OPEN, AS_ADMINISTRATOR],
        _ => &[OPEN],
    }
}

/// Runs a command from the menu.
fn run_command(owner: u64, verb: &str, files: &Files) -> i32 {
    let files = match files {
        Files::Bin => {
            let all = bin::list(None);
            return bin::empty(owner, &all, true);
        }
        Files::Some(files) => files,
    };
    if verb == DELETE.0 {
        let undoes = Operation::ALLOW_UNDO as u32;
        let result = Operation::new(owner, undoes).delete(files);
        return result.map_or_else(|error| (0x8007_0000 | error) as i32, |()| S_OK);
    }
    if verb == EJECT.0 {
        files.iter().for_each(|file| drive::eject(owner, file));
        return S_OK;
    }
    if verb == FORMAT.0 {
        files
            .iter()
            .for_each(|file| format::format_path(owner, file));
        return S_OK;
    }
    if verb == PROPERTIES_OF.0 {
        return match crate::property_sheet::open(files) {
            true => S_OK,
            false => FILE_NOT_FOUND,
        };
    }
    let results = files.iter().map(|file| match verb == RESTORE.0 {
        true => bin::restore(owner, file),
        false => open_file(owner, verb, file),
    });
    // The rest are opened even if one fails.
    let failed: Vec<_> = results.filter_map(Result::err).collect();
    failed.first().map_or(S_OK, |&error| match error {
        // It is already an `HRESULT`.
        0x8000_0000.. => error as i32,
        _ => (0x8007_0000 | error) as i32,
    })
}

unsafe extern "system" fn menu_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[MENU]) }
}

/// Returns how many numbers it has used.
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
    // Nobody formats anything with a double click.
    let has_default = commands.first() != Some(&FORMAT);
    if flags & ONLY_DEFAULT != 0 {
        commands = &commands[..commands.len().min(has_default as usize)];
    }
    let room = (last + 1).saturating_sub(first) as usize;
    let commands = &commands[..commands.len().min(room)];
    for (index, (verb, text)) in commands.iter().enumerate() {
        let index = index as u32;
        let text = match *verb {
            verb if verb == EJECT.0 => drive::eject_text(),
            verb if verb == FORMAT.0 => format::format_text(),
            _ => text,
        };
        let text = terminated(&wide(text));
        // SAFETY: the text ends in a null.
        unsafe {
            InsertMenuW(
                menu,
                at + index,
                BY_POSITION,
                (first + index) as u64,
                text.as_ptr(),
            );
            if index == 0 && has_default {
                SetMenuDefaultItem(menu, at, 1);
            }
        }
    }
    commands.len() as i32
}

/// `CMINVOKECOMMANDINFO`, without what is not used.
#[repr(C)]
struct Asked {
    size: u32,
    mask: u32,
    owner: u64,
    /// The text of the command, or its number if it cannot be an address.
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
        // SAFETY: it is a text of the program.
        let verb = unsafe { core::ffi::CStr::from_ptr(verb as *const _) }.to_bytes();
        let own: &[_] = match files {
            Files::Some(files) if !files.is_empty() => &[DELETE, PROPERTIES_OF],
            _ => &[],
        };
        let mut known = commands.iter().chain(own);
        known.find(|(name, _)| name.as_bytes().eq_ignore_ascii_case(verb))
    };
    let Some((verb, _)) = command else {
        return E_INVALIDARG;
    };
    run_command(owner, verb, files)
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

// --- The functions ---

/// The desktop, where all the lists start.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetDesktopFolder(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = new_folder(&[]) };
    S_OK
}

/// A folder that is inside another, or on the desktop.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHBindToObject(
    folder: u64,
    list: *const u8,
    context: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Open = unsafe extern "system" fn(u64, *const u8, u64, *const u8, *mut u64) -> i32;
    if list.is_null() || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if folder == 0 {
            return hand_over(new_folder(content(list)), id, target);
        }
        method::<Open>(folder, 5)(folder, list, context, id, target)
    }
}

/// What is known about the file that an item of a folder names.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetDataFromIDListW(
    folder: u64,
    child: *const u8,
    format: i32,
    target: *mut u8,
    size: i32,
) -> i32 {
    const FIND_DATA: i32 = 1;
    if folder == 0 || child.is_null() || target.is_null() || format != FIND_DATA {
        return E_INVALIDARG;
    }
    if size < size_of::<items::Found>() as i32 {
        return E_INVALIDARG;
    }
    unsafe {
        let Some(list) = list_of(folder) else {
            return E_INVALIDARG;
        };
        match resolve([&list[..], content(child), &[0, 0]].concat().as_ptr()) {
            Some(Place::Path(path)) => match items::find(&path) {
                Some(found) => target.cast::<items::Found>().write_unaligned(found),
                None => return FILE_NOT_FOUND,
            },
            _ => return E_INVALIDARG,
        }
    }
    S_OK
}

/// Several things in a folder, as data. What another object carries is copied if it is files.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateDataObject(
    folder: *const u8,
    count: u32,
    children: *const *const u8,
    inner: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if id.is_null() || target.is_null() || children.is_null() && count > 0 {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut files = Vec::new();
        for at in 0..count as usize {
            let list = [content(folder), content(*children.add(at)), &[0, 0]].concat();
            if let Some(Place::Path(path)) = resolve(list.as_ptr()) {
                files.push(path);
            }
        }
        if inner != 0 {
            files.extend(crate::data::files_in(inner));
        }
        hand_over(of_files(&files), id, target)
    }
}

/// The folder something is in and, if requested, where its name starts in the list.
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
