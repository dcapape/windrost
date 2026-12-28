//! Files dropped on a folder (`IDropTarget`) and whoever drags them (`IDropSource`).

use crate::class::{give, keep};
use crate::data::files_in;
use crate::object::{Object, Table, UNKNOWN, guid, interface, query};
use crate::operation::{Operation, split};
use crate::text::*;
use crate::{E_INVALIDARG, S_OK};
use alloc::vec::Vec;
use core::cell::RefCell;

pub const TARGET: u128 = interface(0x122);
const SOURCE: u128 = interface(0x121);

pub mod effect {
    pub const NONE: u32 = 0;
    pub const COPY: u32 = 1;
    pub const MOVE: u32 = 2;
}

const LEFT_BUTTON: u32 = 1;
const RIGHT_BUTTON: u32 = 2;
const SHIFT: u32 = 4;
const CONTROL: u32 = 8;

/// What would happen when dropping some files on a folder: within a drive they are moved and to
/// another they are copied, unless the keys ask for something else.
pub fn effect_of(files: &[Vec<u16>], folder: &[u16], keys: u32, allowed: u32) -> u32 {
    let is_inside = |file: &Vec<u16>| {
        // A folder does not fit inside itself.
        folder
            .get(..file.len())
            .is_some_and(|start| same(start, file))
            && matches!(folder.get(file.len()), None | Some(&BACKSLASH))
    };
    if files.is_empty() || files.iter().any(is_inside) {
        return effect::NONE;
    }
    let is_same_drive = files
        .iter()
        .all(|file| file.first().map(|c| c | 0x20) == folder.first().map(|c| c | 0x20));
    let wanted = match keys & (SHIFT | CONTROL) {
        CONTROL => effect::COPY,
        SHIFT => effect::MOVE,
        _ if is_same_drive => effect::MOVE,
        _ => effect::COPY,
    };
    let other = effect::COPY | effect::MOVE;
    match (allowed & wanted, allowed & other) {
        (0, 0) => effect::NONE,
        (0, _) if keys & (SHIFT | CONTROL) != 0 => effect::NONE,
        (0, other) => other,
        (wanted, _) => wanted,
    }
}

/// Copies or moves the files to the folder. In the same one they are in, the copies get another
/// name and moving them does nothing. Returns whether everything was done.
pub fn bring(window: u64, files: &[Vec<u16>], folder: &[u16], moves: bool) -> bool {
    const RENAME: u16 = 8;
    let folder = folder.strip_suffix(&[BACKSLASH]).unwrap_or(folder);
    let is_here = |file: &Vec<u16>| same(split(file).0, folder);
    let (here, others): (Vec<_>, Vec<_>) = files.iter().cloned().partition(is_here);
    let folder = match folder {
        [_, COLON] => [folder, &[BACKSLASH]].concat(),
        folder => folder.to_vec(),
    };
    let mut done = true;
    for (files, flags) in [(here, RENAME), (others, 0)] {
        if files.is_empty() || moves && flags == RENAME {
            continue;
        }
        let mut operation = Operation::new(window, flags as u32);
        let to = core::slice::from_ref(&folder);
        if let Err(error) = operation.copy_or_move(&files, to, !moves) {
            operation.show_error(error);
            done = false;
        }
        done &= !operation.aborted;
    }
    done
}

struct Place {
    folder: Vec<u16>,
    owner: u64,
    files: RefCell<Vec<Vec<u16>>>,
}

type This = Object<Place>;

static TARGET_TABLE: Table<7> = Table([
    target_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    enter as *const (),
    over as *const (),
    leave as *const (),
    dropped as *const (),
]);

/// A place to drop files on: a folder on disk.
pub fn target(folder: Vec<u16>, owner: u64) -> u64 {
    let files = RefCell::new(Vec::new());
    This::create(
        &TARGET_TABLE,
        Place {
            folder,
            owner,
            files,
        },
    )
}

unsafe extern "system" fn target_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[TARGET]) }
}

unsafe extern "system" fn enter(this: u64, data: u64, keys: u32, at: u64, effect: *mut u32) -> i32 {
    if data == 0 || effect.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let files = files_in(data);
        *This::at(this).data.files.borrow_mut() = files;
        over(this, keys, at, effect)
    }
}

unsafe extern "system" fn over(this: u64, keys: u32, _at: u64, effect: *mut u32) -> i32 {
    let place = &unsafe { This::at(this) }.data;
    unsafe { *effect = effect_of(&place.files.borrow(), &place.folder, keys, *effect) };
    S_OK
}

unsafe extern "system" fn leave(this: u64) -> i32 {
    unsafe { This::at(this) }.data.files.borrow_mut().clear();
    S_OK
}

unsafe extern "system" fn dropped(
    this: u64,
    data: u64,
    keys: u32,
    _at: u64,
    effect: *mut u32,
) -> i32 {
    if data == 0 || effect.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let place = &This::at(this).data;
        place.files.borrow_mut().clear();
        let files = files_in(data);
        let wanted = effect_of(&files, &place.folder, keys, *effect);
        *effect = finish(place.owner, &files, &place.folder, wanted);
    }
    S_OK
}

/// Does what was chosen and tells whoever was dragging what is left for them to do: if they were
/// moved, nothing, because they are no longer where they were.
pub fn finish(window: u64, files: &[Vec<u16>], folder: &[u16], wanted: u32) -> u32 {
    match wanted {
        effect::NONE => effect::NONE,
        wanted => match bring(window, files, folder, wanted == effect::MOVE) {
            true if wanted == effect::COPY => effect::COPY,
            _ => effect::NONE,
        },
    }
}

// --- Quien arrastra ---

static SOURCE_TABLE: Table<5> = Table([
    source_query as *const (),
    keep as *const (),
    keep as *const (),
    goes_on as *const (),
    feedback as *const (),
]);

/// Dura siempre.
static DEFAULT: &Table<5> = &SOURCE_TABLE;

/// The one used for whoever does not set their own: it drops when the button is released.
pub fn source() -> u64 {
    &raw const DEFAULT as u64
}

unsafe extern "system" fn source_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let is_own = matches!(guid(id), UNKNOWN | SOURCE);
        give(is_own.then_some(this), target)
    }
}

extern "system" fn goes_on(_: u64, escape: i32, keys: u32) -> i32 {
    const DROP: i32 = 0x0004_0100;
    const CANCEL: i32 = 0x0004_0101;
    if escape != 0 {
        CANCEL
    } else if keys & (LEFT_BUTTON | RIGHT_BUTTON) == 0 {
        DROP
    } else {
        S_OK
    }
}

extern "system" fn feedback(_: u64, _effect: u32) -> i32 {
    const DEFAULT_CURSORS: i32 = 0x0004_0102;
    DEFAULT_CURSORS
}
