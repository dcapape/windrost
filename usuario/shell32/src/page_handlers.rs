//! The pages that other programs add to a sheet of properties (`IShellPropSheetExt`). Each one is
//! registered by its class, in the `shellex\PropertySheetHandlers` of the types that it is for.

use crate::S_OK;
use crate::associations::class_of;
use crate::data::of_files;
use crate::object::method;
use crate::owned::{Owned, ask, id_bytes};
use crate::property_sheet::show_sheet;
use crate::settings::{self, Key};
use crate::text::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::null;

#[link(name = "combase")]
unsafe extern "system" {
    fn CLSIDFromString(text: *const u16, target: *mut [u8; 16]) -> i32;
    fn CoCreateInstance(
        class: *const [u8; 16],
        outer: u64,
        context: u32,
        interface: *const u8,
        target: *mut u64,
    ) -> i32;
}

const CLASSES: u64 = 0xFFFF_FFFF_8000_0000;
const READ: u32 = 0x2_0019;
/// `IShellExtInit` and `IShellPropSheetExt`.
const INITIALIZES: u128 = 0x000214E8_0000_0000_C000_000000000046;
const HAS_PAGES: u128 = 0x000214E9_0000_0000_C000_000000000046;
/// As many pages as a sheet has on Windows.
const MOST: usize = 100;

/// It receives a page and what whoever gave it wants, and says whether it is kept.
type Add = unsafe extern "system" fn(u64, u64) -> i32;
type AddPages = unsafe extern "system" fn(u64, Add, u64) -> i32;
type ReplacePage = unsafe extern "system" fn(u64, u32, Add, u64) -> i32;
type Initialize = unsafe extern "system" fn(u64, u64, u64, u64) -> i32;

/// Those of a sheet, which have to last as long as it does.
#[derive(Default)]
pub struct Handlers {
    all: Vec<Owned>,
    classes: Vec<[u8; 16]>,
}

/// The class that a key of a handler stands for: the text that it has, or its own name.
fn class_in(key: &Key, name: &[u16]) -> Option<[u8; 16]> {
    let mut class = [0; 16];
    let own = settings::text(key.0, name);
    let texts = own.iter().map(Vec::as_slice).chain([name]);
    texts
        .map(terminated)
        // SAFETY: the text ends in a null.
        .any(|text| unsafe { CLSIDFromString(text.as_ptr(), &mut class) } == S_OK)
        .then_some(class)
}

fn names_in(key: &Key) -> Vec<Vec<u16>> {
    let mut all = Vec::new();
    loop {
        let mut name = [0u16; 256];
        let mut size = name.len() as u32;
        // SAFETY: the available room is stated.
        let error = unsafe {
            settings::SHEnumKeyExW(key.0, all.len() as u32, name.as_mut_ptr(), &mut size)
        };
        if error != 0 {
            return all;
        }
        all.push(name[..size as usize].to_vec());
    }
}

/// The handlers that are registered in a type, by their class.
fn registered(kind: &Key) -> Vec<[u8; 16]> {
    let path = terminated(&wide(r"shellex\PropertySheetHandlers"));
    // SAFETY: the text ends in a null.
    let Ok(list) = (unsafe { settings::open(kind.0, path.as_ptr(), READ) }) else {
        return Vec::new();
    };
    let names = names_in(&list);
    names
        .iter()
        .filter_map(|name| class_in(&list, name))
        .collect()
}

impl Handlers {
    /// Opens those of a type that are not open yet.
    fn load(&mut self, kind: &Key, data: u64) {
        const IN_PROCESS: u32 = 1;
        for class in registered(kind) {
            if self.classes.contains(&class) {
                continue;
            }
            self.classes.push(class);
            let mut found = 0;
            // SAFETY: the pointers are valid, and what they are given lasts for the calls.
            unsafe {
                let id = id_bytes(INITIALIZES);
                let status = CoCreateInstance(&class, 0, IN_PROCESS, id.as_ptr(), &mut found);
                if status != S_OK || found == 0 {
                    continue; // its program is no longer there
                }
                let object = Owned(found);
                // For the pages the folder is never given.
                let initialize = method::<Initialize>(object.0, 3);
                if initialize(object.0, 0, data, kind.0) < 0 {
                    continue; // it has nothing to say about this
                }
                self.all.extend(ask(object.0, HAS_PAGES));
            }
        }
    }

    /// Those for these files and folders, which are full paths.
    pub fn of_paths(paths: &[Vec<u16>], is_folder: impl Fn(&[u16]) -> bool) -> Self {
        let mut own = Self::default();
        let data = Owned(of_files(paths));
        let mut kinds = paths.iter().map(|path| kinds_of(path, is_folder(path)));
        let mut common = kinds.next().unwrap_or_default();
        for other in kinds {
            common.retain(|kind| other.iter().any(|one| same(one, kind)));
        }
        for kind in common {
            let kind = terminated(&kind);
            // SAFETY: the text ends in a null.
            if let Ok(kind) = unsafe { settings::open(CLASSES, kind.as_ptr(), READ) } {
                own.load(&kind, data.0);
            }
        }
        own
    }

    /// The pages that they add, already created.
    pub fn pages(&self) -> Vec<u64> {
        let mut pages: Vec<u64> = Vec::new();
        self.add(keep, &raw mut pages as u64);
        pages
    }

    fn add(&self, add: Add, parameter: u64) {
        for one in &self.all {
            // SAFETY: they are of that interface, and the function is of whoever wants the pages.
            unsafe { method::<AddPages>(one.0, 3)(one.0, add, parameter) };
        }
    }
}

unsafe extern "system" fn keep(page: u64, pages: u64) -> i32 {
    // SAFETY: `pages` gave it.
    let pages = unsafe { &mut *(pages as *mut Vec<u64>) };
    if page == 0 || pages.len() >= MOST {
        return 0;
    }
    pages.push(page);
    1
}

/// The types whose handlers are for something, the most specific one first.
fn kinds_of(path: &[u16], is_folder: bool) -> Vec<Vec<u16>> {
    if matches!(path, [_, COLON] | [_, COLON, BACKSLASH]) {
        return ["Drive", "Folder"].map(wide).into();
    }
    if is_folder {
        return ["Directory", "Folder", "AllFilesystemObjects"]
            .map(wide)
            .into();
    }
    let mut all = Vec::new();
    let name = path.rsplit(|&c| c == BACKSLASH).next().unwrap_or(path);
    if let Some(dot) = name.iter().rposition(|&c| c == DOT) {
        let extension = &name[dot..];
        all.push(class_of(extension));
        all.push([&wide(r"SystemFileAssociations\"), extension].concat());
    }
    all.extend(["*", "AllFilesystemObjects"].map(wide));
    all
}

// --- For the programs that make their own sheets ---

/// The handlers registered below a key. Nothing if there are none.
///
/// # Safety
/// The name is null or ends in a null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreatePropSheetExtArray(
    key: u64,
    name: *const u16,
    most: u32,
) -> *mut Handlers {
    // SAFETY: whoever calls guarantees it.
    unsafe { SHCreatePropSheetExtArrayEx(key, name, most, 0) }
}

/// The same, for what a data object carries.
unsafe extern "system" fn SHCreatePropSheetExtArrayEx(
    key: u64,
    name: *const u16,
    most: u32,
    data: u64,
) -> *mut Handlers {
    let mut own = Handlers::default();
    // SAFETY: whoever calls guarantees it.
    if let Ok(kind) = unsafe { settings::open(key, name, READ) } {
        own.load(&kind, data);
    }
    own.all.truncate(most as usize);
    match own.all.is_empty() {
        true => core::ptr::null_mut(),
        false => Box::into_raw(Box::new(own)),
    }
}

/// # Safety
/// It was given by `SHCreatePropSheetExtArray`, and is no longer used.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDestroyPropSheetExtArray(all: *mut Handlers) {
    if !all.is_null() {
        // SAFETY: whoever calls guarantees it.
        drop(unsafe { Box::from_raw(all) });
    }
}

/// Counts what somebody else keeps.
struct Counter {
    add: Add,
    parameter: u64,
    count: u32,
}

unsafe extern "system" fn count(page: u64, counter: u64) -> i32 {
    // SAFETY: the functions below give it.
    unsafe {
        let counter = &mut *(counter as *mut Counter);
        let is_kept = (counter.add)(page, counter.parameter);
        counter.count += u32::from(is_kept != 0);
        is_kept
    }
}

unsafe extern "system" fn SHAddFromPropSheetExtArray(
    all: *const Handlers,
    add: Add,
    parameter: u64,
) -> u32 {
    let mut counter = Counter {
        add,
        parameter,
        count: 0,
    };
    // SAFETY: whoever calls guarantees it.
    if let Some(all) = unsafe { all.as_ref() } {
        all.add(count, &raw mut counter as u64);
    }
    counter.count
}

/// The first one that replaces that page is enough.
unsafe extern "system" fn SHReplaceFromPropSheetExtArray(
    all: *const Handlers,
    page: u32,
    add: Add,
    parameter: u64,
) -> u32 {
    let mut counter = Counter {
        add,
        parameter,
        count: 0,
    };
    let given = &raw mut counter as u64;
    // SAFETY: whoever calls guarantees it.
    unsafe {
        for one in all.as_ref().iter().flat_map(|all| &all.all) {
            method::<ReplacePage>(one.0, 4)(one.0, page, count, given);
            if (*(given as *const Counter)).count > 0 {
                break;
            }
        }
        (*(given as *const Counter)).count
    }
}

/// Opens a sheet with the pages for some keys and what the object carries, and waits for it. Which one
/// is opened first cannot be chosen.
unsafe extern "system" fn SHOpenPropSheetW(
    title: *const u16,
    keys: *const u64,
    count: u32,
    _default: u64,
    data: u64,
    _browser: u64,
    _first: *const u16,
) -> i32 {
    let mut own = Handlers::default();
    // SAFETY: whoever calls guarantees it.
    unsafe {
        for at in 0..count as usize {
            if let Ok(kind) = settings::open(*keys.add(at), null(), READ) {
                own.load(&kind, data);
            }
        }
        let pages = own.pages();
        let caption = match title.is_null() {
            true => Vec::new(),
            false => units(title).to_vec(),
        };
        (!pages.is_empty() && show_sheet(&caption, &pages)) as i32
    }
}

comun::numbered! {
    SHOpenPropSheetW: SHOpenPropSheetW = 80;
    SHAddFromPropSheetExtArray: SHAddFromPropSheetExtArray = 167;
    SHReplaceFromPropSheetExtArray: SHReplaceFromPropSheetExtArray = 170;
    SHCreatePropSheetExtArrayEx: SHCreatePropSheetExtArrayEx = 194;
}
