//! Lists with the files of a folder: `LB_DIR`, `CB_DIR` and the `DlgDir*` functions. Folders go in
//! brackets and drives, like `[-c-]`.

use crate::Bool;
use crate::message::send;
use crate::text::{units, wide};
use crate::window::{GetDlgItem, SetWindowTextW};
use alloc::string::String;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindClose(search: u64) -> i32;
    fn FindFirstFileW(path: *const u16, target: *mut Found) -> u64;
    fn FindNextFileW(search: u64, target: *mut Found) -> i32;
    fn GetCurrentDirectoryW(size: u32, target: *mut u16) -> u32;
    fn GetLogicalDrives() -> u32;
    fn SetCurrentDirectoryW(path: *const u16) -> i32;
}

/// `WIN32_FIND_DATAW`.
#[repr(C)]
struct Found {
    attributes: u32,
    times: [u32; 6],
    size: [u32; 2],
    reserved: [u32; 2],
    name: [u16; 260],
    short_name: [u16; 14],
}

/// What is wanted in the list. The first five are file attributes.
mod kind {
    pub const HIDDEN: u32 = 0x2;
    pub const SYSTEM: u32 = 0x4;
    pub const DIRECTORY: u32 = 0x10;
    pub const ATTRIBUTES: u32 = 0x37;
    pub const DRIVES: u32 = 0x4000;
    /// Only what is requested, and not ordinary files as well.
    pub const EXCLUSIVE: u32 = 0x8000;
}

/// The messages of a list and of a combo box: adding, emptying, which one is selected, its name and
/// its length.
#[derive(Clone, Copy)]
struct Messages {
    add: u32,
    reset: u32,
    current: u32,
    text: u32,
    length: u32,
}

const LIST: Messages = Messages {
    add: 0x180,
    reset: 0x184,
    current: 0x188,
    text: 0x189,
    length: 0x18A,
};
const COMBO: Messages = Messages {
    add: 0x143,
    reset: 0x14B,
    current: 0x147,
    text: 0x148,
    length: 0x149,
};

const ERROR: u64 = u64::MAX;
const SET_REDRAW: u32 = 0xB;
const MOST: usize = 260;
const SLASH: u16 = b'/' as u16;
const BACKSLASH: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;

fn terminated(text: &[u16]) -> Vec<u16> {
    text.iter().copied().chain([0]).collect()
}

/// Goes through what matches a pattern: attributes and name.
fn each(pattern: &[u16], mut action: impl FnMut(u32, &[u16])) {
    let pattern = terminated(pattern);
    // SAFETY: the text ends in a null and `found` has the size of the structure.
    unsafe {
        let mut found = core::mem::zeroed::<Found>();
        let search = FindFirstFileW(pattern.as_ptr(), &mut found);
        if search == u64::MAX {
            return;
        }
        loop {
            let end = found.name.iter().position(|&unit| unit == 0);
            action(found.attributes, &found.name[..end.unwrap_or(MOST)]);
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        FindClose(search);
    }
}

/// Adds those of a pattern. Answers which one was the last, or -1.
fn fill(window: u64, messages: Messages, pattern: &[u16], wanted: u32) -> u64 {
    let mut last = ERROR;
    let mut add = |text: &[u16]| {
        let text = terminated(text);
        last = send(window, messages.add, 0, text.as_ptr() as u64);
    };
    let bracketed = |name: &[u16]| {
        let (open, close) = (b'[' as u16, b']' as u16);
        [&[open][..], name, &[close]].concat()
    };
    each(pattern, |attributes, name| {
        let is_folder = attributes & kind::DIRECTORY != 0;
        // Of those that are not ordinary, only the requested ones.
        const SPECIAL: u32 = kind::HIDDEN | kind::SYSTEM | kind::DIRECTORY;
        let is_allowed = attributes & SPECIAL & !wanted == 0;
        let is_asked = match wanted & kind::EXCLUSIVE {
            0 => true,
            _ => attributes & wanted & kind::ATTRIBUTES != 0,
        };
        if !is_allowed || !is_asked || name == [b'.' as u16] {
            return;
        }
        match is_folder {
            true => add(&bracketed(name)),
            false => add(name),
        }
    });
    if wanted & kind::DRIVES != 0 {
        // SAFETY: it has no requirements.
        let drives = unsafe { GetLogicalDrives() };
        for at in (0..26).filter(|at| drives >> at & 1 != 0) {
            let dash = b'-' as u16;
            add(&bracketed(&[dash, b'a' as u16 + at, dash]));
        }
    }
    last
}

/// `LB_DIR` and `CB_DIR`.
pub unsafe fn list(window: u64, is_combo: bool, wanted: u64, pattern: u64) -> u64 {
    let pattern = unsafe { units(pattern as *const u16) };
    let messages = if is_combo { COMBO } else { LIST };
    fill(window, messages, pattern, wanted as u32)
}

/// `LB_ADDFILE`: the name of a file that exists.
pub unsafe fn add_file(window: u64, path: u64) -> u64 {
    let mut name = None;
    each(unsafe { units(path as *const u16) }, |_, found| {
        name.get_or_insert(found.to_vec());
    });
    name.map_or(ERROR, |name| {
        send(window, LIST.add, 0, terminated(&name).as_ptr() as u64)
    })
}

/// Fills a list of a dialog. Returns what is left of the pattern, without the folder.
fn show(
    dialog: u64,
    messages: Messages,
    given: &[u16],
    id: i32,
    label: i32,
    wanted: u32,
) -> Option<Vec<u16>> {
    let all: Vec<u16> = "*.*".encode_utf16().collect();
    let has_wildcards = |text: &[u16]| {
        text.iter()
            .any(|&unit| unit == b'*' as u16 || unit == b'?' as u16)
    };
    let is_separator = |&unit: &u16| matches!(unit, SLASH | BACKSLASH | COLON);
    let split = given.iter().rposition(is_separator);
    let start = split.map_or(0, |at| at + 1);
    let (mut folder, mut pattern) = (given[..start].to_vec(), given[start..].to_vec());
    // Without wildcards it may be a whole folder.
    if !pattern.is_empty() && !has_wildcards(&pattern) {
        // SAFETY: the text ends in a null.
        if unsafe { SetCurrentDirectoryW(terminated(given).as_ptr()) } != 0 {
            (folder, pattern) = (Vec::new(), all.clone());
        }
    }
    if pattern.is_empty() {
        pattern = all.clone();
    }
    // SAFETY: the text ends in a null.
    if !folder.is_empty() && unsafe { SetCurrentDirectoryW(terminated(&folder).as_ptr()) } == 0 {
        return None;
    }
    if label != 0 {
        let mut now = [0u16; MOST];
        // SAFETY: the available room is given, and it ends up with its null.
        unsafe {
            GetCurrentDirectoryW(MOST as u32, now.as_mut_ptr());
            SetWindowTextW(GetDlgItem(dialog, label), now.as_ptr());
        }
    }
    let window = GetDlgItem(dialog, id);
    if window != 0 && id != 0 {
        send(window, SET_REDRAW, 0, 0);
        send(window, messages.reset, 0, 0);
        // The pattern is for the files: all folders are listed.
        const APART: u32 = kind::DIRECTORY | kind::DRIVES;
        if wanted & kind::EXCLUSIVE == 0 || wanted & kind::ATTRIBUTES & !kind::DIRECTORY != 0 {
            fill(window, messages, &pattern, wanted & !APART);
        }
        if wanted & APART != 0 {
            fill(window, messages, &all, wanted & APART | kind::EXCLUSIVE);
        }
        send(window, SET_REDRAW, 1, 0);
    }
    Some(pattern)
}

/// The selection, without brackets, and whether it is a folder or a drive.
fn chosen(dialog: u64, messages: Messages, id: i32) -> Option<(Vec<u16>, bool)> {
    let window = GetDlgItem(dialog, id);
    let at = send(window, messages.current, 0, 0);
    if window == 0 || at == ERROR {
        return None;
    }
    let length = send(window, messages.length, at, 0);
    let mut text = alloc::vec![0u16; (length as i64).max(0) as usize + 1];
    send(window, messages.text, at, text.as_mut_ptr() as u64);
    text.pop();
    const DASH: u16 = b'-' as u16;
    let inside = text
        .strip_prefix(&[b'[' as u16])
        .and_then(|text| text.strip_suffix(&[b']' as u16]));
    Some(match inside {
        Some([DASH, drive, DASH]) => ([*drive, COLON].to_vec(), true),
        Some(folder) => ([folder, &[BACKSLASH]].concat(), true),
        None => {
            // One without an extension gets a dot, so as not to confuse it with a folder.
            if !text.contains(&(b'.' as u16)) {
                text.push(b'.' as u16);
            }
            (text, false)
        }
    })
}

unsafe fn list_wide(
    dialog: u64,
    messages: Messages,
    path: *mut u16,
    ids: [i32; 2],
    wanted: u32,
) -> Bool {
    let given = unsafe { units(path) }.to_vec();
    let Some(rest) = show(dialog, messages, &given, ids[0], ids[1], wanted) else {
        return 0;
    };
    // It is only written if it fits where the other one was.
    if !path.is_null() && rest.len() <= given.len() {
        let rest = terminated(&rest);
        unsafe { path.copy_from(rest.as_ptr(), rest.len()) };
    }
    1
}

unsafe fn list_narrow(
    dialog: u64,
    messages: Messages,
    path: *mut u8,
    ids: [i32; 2],
    wanted: u32,
) -> Bool {
    let mut given = unsafe { wide(path) };
    given.pop(); // the null
    let Some(rest) = show(dialog, messages, &given, ids[0], ids[1], wanted) else {
        return 0;
    };
    if !path.is_null() && rest.len() <= given.len() {
        let rest = String::from_utf16_lossy(&rest);
        unsafe {
            path.copy_from(rest.as_ptr(), rest.len());
            *path.add(rest.len()) = 0;
        }
    }
    1
}

unsafe fn select_wide(
    dialog: u64,
    messages: Messages,
    target: *mut u16,
    room: i32,
    id: i32,
) -> Bool {
    let Some((text, is_folder)) = chosen(dialog, messages, id) else {
        return 0;
    };
    if !target.is_null() && room > 0 {
        let text = terminated(&text[..text.len().min(room as usize - 1)]);
        unsafe { target.copy_from(text.as_ptr(), text.len()) };
    }
    is_folder as Bool
}

unsafe fn select_narrow(
    dialog: u64,
    messages: Messages,
    target: *mut u8,
    room: i32,
    id: i32,
) -> Bool {
    let Some((text, is_folder)) = chosen(dialog, messages, id) else {
        return 0;
    };
    if !target.is_null() && room > 0 {
        let text = String::from_utf16_lossy(&text);
        let mut count = text.len().min(room as usize - 1);
        while !text.is_char_boundary(count) {
            count -= 1;
        }
        unsafe {
            target.copy_from(text.as_ptr(), count);
            *target.add(count) = 0;
        }
    }
    is_folder as Bool
}

macro_rules! functions {
    ($($list:ident $select:ident $letter:ty, $fill:ident $choose:ident, $messages:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $list(
            dialog: u64,
            path: *mut $letter,
            id: i32,
            label: i32,
            wanted: u32,
        ) -> Bool {
            unsafe { $fill(dialog, $messages, path, [id, label], wanted) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $select(
            dialog: u64,
            target: *mut $letter,
            room: i32,
            id: i32,
        ) -> Bool {
            unsafe { $choose(dialog, $messages, target, room, id) }
        }
    )* };
}

functions! {
    DlgDirListW DlgDirSelectExW u16, list_wide select_wide, LIST;
    DlgDirListA DlgDirSelectExA u8, list_narrow select_narrow, LIST;
    DlgDirListComboBoxW DlgDirSelectComboBoxExW u16, list_wide select_wide, COMBO;
    DlgDirListComboBoxA DlgDirSelectComboBoxExA u8, list_narrow select_narrow, COMBO;
}
