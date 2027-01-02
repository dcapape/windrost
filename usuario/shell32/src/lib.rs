//! windrost `shell32.dll`: where the user's folders are, how files are named, copied and shown, and
//! how a command line is split. It also acts as `shlwapi.dll`, with its path and text operations.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod address;
mod associations;
mod bin;
mod browse;
mod changes;
mod class;
mod colors;
mod columns;
mod contents;
mod crack;
mod data;
mod desktop;
mod drag_image;
mod drive;
mod drop;
mod dropped;
mod effective_page;
mod engine;
mod escape;
mod execute;
mod explorer;
mod file_stream;
mod folder;
mod format;
mod gestures;
mod icons;
mod info;
mod internet;
mod item;
mod items;
mod keys;
#[path = "../../combase/src/lazy.rs"]
mod lazy;
mod leftover;
mod link;
mod link_file;
mod logical;
mod mime;
mod more;
mod more_keys;
mod narrow;
mod notify;
mod numbers;
#[allow(dead_code)] // also has what only `combase` uses
#[path = "../../combase/src/object.rs"]
mod object;
mod operation;
mod others;
mod owned;
mod page_handlers;
mod paths;
mod places;
mod properties;
mod property_sheet;
mod results;
mod routes;
mod scale;
mod security_page;
mod settings;
mod sheet;
mod shortcut;
mod storage;
mod stream;
mod strings;
mod system_images;
mod taskbar;
mod text;
mod urlmon;
mod urls;
mod view;
mod wininet;
mod words;

use alloc::vec::Vec;
use core::{ptr, slice};
use text::{BACKSLASH, wide};

comun::runtime!();
comun::numbers_above!(2000);

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
/// The requested folder does not exist.
const FILE_NOT_FOUND: i32 = 0x8007_0002_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, target: *mut u16, size: u32) -> u32;
    fn GetModuleFileNameW(module: u64, target: *mut u16, size: u32) -> u32;
    fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    fn SetLastError(error: u32);
    fn lstrlenW(text: *const u16) -> i32;
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_shell32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

// --- Carpetas ---

/// Where the path of a folder starts.
enum Base {
    Drive,
    /// The one given by `USERPROFILE`.
    Profile,
}
use Base::{Drive, Profile};

struct Folder {
    /// `KNOWNFOLDERID`, with the numbers in the order in which they are written.
    id: u128,
    /// The number it had before (`CSIDL`), or -1.
    old: i32,
    base: Base,
    path: &'static str,
}

const fn folder(id: u128, old: i32, base: Base, path: &'static str) -> Folder {
    Folder {
        id,
        old,
        base,
        path,
    }
}

const FOLDERS: [Folder; 27] = [
    folder(0x5E6C858F_0E22_4760_9AFE_EA3317B67173, 0x28, Profile, ""),
    folder(
        0x3EB685DB_65F9_4CF6_A03A_E3EF65729F3D,
        0x1A,
        Profile,
        r"AppData\Roaming",
    ),
    folder(
        0xF1B32785_6FBA_4FCF_9D55_7B8E7F157091,
        0x1C,
        Profile,
        r"AppData\Local",
    ),
    folder(
        0xA520A1A4_1780_4FF6_BD18_167343C5AF16,
        -1,
        Profile,
        r"AppData\LocalLow",
    ),
    folder(
        0xB4BFCC3A_DB2C_424C_B029_7FE99A87C641,
        0x10,
        Profile,
        "Desktop",
    ),
    folder(
        0xFDD39AD0_238F_46AF_ADB4_6C85480369C7,
        0x05,
        Profile,
        "Documents",
    ),
    folder(
        0x374DE290_123F_4565_9164_39C4925E467B,
        -1,
        Profile,
        "Downloads",
    ),
    folder(
        0x4BD8D571_6D19_48D3_BE97_422220080E43,
        0x0D,
        Profile,
        "Music",
    ),
    folder(
        0x33E28130_4E1E_4676_835A_98395C3BC3BB,
        0x27,
        Profile,
        "Pictures",
    ),
    folder(
        0x18989B1D_99B5_455B_841C_AB7C74E4DDFC,
        0x0E,
        Profile,
        "Videos",
    ),
    folder(
        0xA63293E8_664E_48DB_A079_DF759E0509F7,
        0x15,
        Profile,
        r"AppData\Roaming\Microsoft\Windows\Templates",
    ),
    folder(
        0xDFDF76A2_C82A_4D63_906A_5644AC457385,
        -1,
        Drive,
        r"Users\Public",
    ),
    folder(
        0x62AB5D82_FDC1_4DC3_A9DD_070D1D495D97,
        0x23,
        Drive,
        "ProgramData",
    ),
    folder(
        0x905E63B6_C1BF_494E_B29C_65B732D3D21A,
        0x26,
        Drive,
        "Program Files",
    ),
    folder(
        0x6D809377_6AF0_444B_8957_A3773F02200E,
        -1,
        Drive,
        "Program Files",
    ),
    folder(
        0x7C5A40EF_A0FB_4BFC_874A_C0F2E0B9FA8E,
        0x2A,
        Drive,
        "Program Files (x86)",
    ),
    folder(
        0xF38BF404_1D43_42F2_9305_67DE0B28FC23,
        0x24,
        Drive,
        "Windows",
    ),
    folder(
        0x1AC14E77_02E7_4E5D_B744_2EB1AE5198B7,
        0x25,
        Drive,
        r"Windows\System32",
    ),
    folder(
        0xD65231B0_B2F1_4857_A4CE_A8E7C6EA7D27,
        0x29,
        Drive,
        r"Windows\System32",
    ),
    folder(
        0xFD228CB7_AE11_4AE3_864C_16F3910AB8FE,
        0x14,
        Drive,
        r"Windows\Fonts",
    ),
    folder(
        0x625B53C3_AB48_4EC1_BA1F_A1EF4146FC19,
        0x0B,
        Profile,
        r"AppData\Roaming\Microsoft\Windows\Start Menu",
    ),
    folder(
        0xA77F5D77_2E2B_44C3_A6A2_ABA601054A51,
        0x02,
        Profile,
        r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs",
    ),
    folder(
        0xB97D20BB_F46A_4C97_BA10_5E3608430854,
        0x07,
        Profile,
        r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup",
    ),
    folder(
        0xA4115719_D62E_491D_AA7C_E74B8BE3B067,
        0x16,
        Drive,
        r"ProgramData\Microsoft\Windows\Start Menu",
    ),
    folder(
        0x0139D44E_6AFE_49F2_8690_3DAFCAE6FFB8,
        0x17,
        Drive,
        r"ProgramData\Microsoft\Windows\Start Menu\Programs",
    ),
    folder(
        0x82A5EA35_D9CD_47C5_9629_E15D2F714E6E,
        0x18,
        Drive,
        r"ProgramData\Microsoft\Windows\Start Menu\Programs\Startup",
    ),
    folder(
        0xC4AA340D_F20F_4863_AFEF_F87EF2E6BA25,
        0x19,
        Drive,
        r"Users\Public\Desktop",
    ),
];

/// Path of a folder, with its null. In Windows they exist from the moment the user is created;
/// here, from the moment someone asks for them.
fn place(folder: &Folder, create: bool) -> Vec<u16> {
    let root = wide("C:\\");
    let mut path = match folder.base {
        Drive => root,
        Profile => {
            let name = [&wide("USERPROFILE")[..], &[0]].concat();
            let mut value = alloc::vec![0; 260];
            // SAFETY: the pointers are valid and the available room is given.
            let length = unsafe {
                GetEnvironmentVariableW(name.as_ptr(), value.as_mut_ptr(), value.len() as u32)
            } as usize;
            if (1..value.len()).contains(&length) {
                value.truncate(length);
                value
            } else {
                root
            }
        }
    };
    for part in folder.path.split('\\').filter(|part| !part.is_empty()) {
        if path.last() != Some(&(b'\\' as u16)) {
            path.push(b'\\' as u16);
        }
        path.extend(part.encode_utf16());
        if create {
            path.push(0);
            // SAFETY: the path ends in a null. If it already exists, this does nothing.
            unsafe { CreateDirectoryW(path.as_ptr(), 0) };
            path.pop();
        }
    }
    path.push(0);
    path
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetKnownFolderPath(
    id: *const u8,
    flags: u32,
    _token: u64,
    target: *mut *mut u16,
) -> i32 {
    const DONT_VERIFY: u32 = 0x4000;
    unsafe {
        *target = ptr::null_mut();
        let id = object::guid(id);
        let Some(folder) = FOLDERS.iter().find(|folder| folder.id == id) else {
            return FILE_NOT_FOUND;
        };
        let path = place(folder, flags & DONT_VERIFY == 0);
        let block: *mut u16 = CoTaskMemAlloc(path.len() * 2).cast();
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        block.copy_from_nonoverlapping(path.as_ptr(), path.len());
        *target = block;
    }
    S_OK
}

/// 260 characters have to fit in `target`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathW(
    _window: u64,
    old: i32,
    _token: u64,
    _flags: u32,
    target: *mut u16,
) -> i32 {
    let old = old & 0xFF; // the upper bits are options
    let Some(folder) = FOLDERS.iter().find(|folder| folder.old == old) else {
        return E_INVALIDARG;
    };
    let path = place(folder, true);
    unsafe { target.copy_from_nonoverlapping(path.as_ptr(), path.len()) };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSpecialFolderPathW(
    window: u64,
    target: *mut u16,
    old: i32,
    _create: i32,
) -> i32 {
    unsafe { (SHGetFolderPathW(window, old, 0, 0, target) == S_OK) as i32 }
}

// --- Command line ---

const QUOTE: u16 = b'"' as u16;

fn is_blank(c: u16) -> bool {
    c == b' ' as u16 || c == b'\t' as u16
}

/// Splits a line following the rules published by Microsoft: the program name ends at the next
/// quote or at a space, and in the other arguments backslashes are only special before a quote.
fn split(line: &[u16]) -> Vec<Vec<u16>> {
    let (program, mut rest) = match line {
        [QUOTE, inside @ ..] => {
            let end = inside.iter().position(|&c| c == QUOTE);
            let end = end.unwrap_or(inside.len());
            (&inside[..end], &inside[(end + 1).min(inside.len())..])
        }
        _ => {
            let end = line.iter().position(|&c| is_blank(c));
            line.split_at(end.unwrap_or(line.len()))
        }
    };
    let mut all = alloc::vec![program.to_vec()];
    loop {
        let start = rest.iter().position(|&c| !is_blank(c));
        let Some(start) = start else {
            return all;
        };
        rest = &rest[start..];
        let mut argument = Vec::new();
        let mut quoted = false;
        while let Some((&c, after)) = rest.split_first() {
            if is_blank(c) && !quoted {
                break;
            }
            let bars = rest.iter().take_while(|&&c| c == BACKSLASH).count();
            if bars > 0 {
                let before_quote = rest.get(bars) == Some(&QUOTE);
                let kept = if before_quote { bars / 2 } else { bars };
                argument.extend(core::iter::repeat_n(BACKSLASH, kept));
                rest = &rest[bars..];
                if before_quote && bars % 2 == 1 {
                    argument.push(QUOTE);
                    rest = &rest[1..];
                }
                continue;
            }
            rest = after;
            if c != QUOTE {
                argument.push(c);
            } else if quoted && rest.first() == Some(&QUOTE) {
                // Two in a row inside others: a literal one, and the quotes are closed.
                argument.push(QUOTE);
                rest = &rest[1..];
                quoted = false;
            } else {
                quoted = !quoted;
            }
        }
        all.push(argument);
    }
}

/// Everything goes in a single block, which the program frees with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CommandLineToArgvW(
    line: *const u16,
    count: *mut i32,
) -> *mut *mut u16 {
    const INVALID_PARAMETER: u32 = 87;
    if line.is_null() || count.is_null() {
        unsafe { SetLastError(INVALID_PARAMETER) };
        return ptr::null_mut();
    }
    let arguments = unsafe {
        let line = slice::from_raw_parts(line, lstrlenW(line) as usize);
        if line.is_empty() {
            let mut name = alloc::vec![0; 1024];
            let length = GetModuleFileNameW(0, name.as_mut_ptr(), name.len() as u32);
            name.truncate(length as usize);
            alloc::vec![name]
        } else {
            split(line)
        }
    };
    // The pointers end in a null one, and so does each text.
    let table = (arguments.len() + 1) * 8;
    let units: usize = arguments.iter().map(|text| text.len() + 1).sum();
    unsafe {
        let block: *mut *mut u16 = LocalAlloc(0, table + units * 2).cast();
        if block.is_null() {
            return block;
        }
        let mut text: *mut u16 = block.cast::<u8>().add(table).cast();
        for (index, argument) in arguments.iter().enumerate() {
            *block.add(index) = text;
            text.copy_from_nonoverlapping(argument.as_ptr(), argument.len());
            *text.add(argument.len()) = 0;
            text = text.add(argument.len() + 1);
        }
        *block.add(arguments.len()) = ptr::null_mut();
        *count = arguments.len() as i32;
        block
    }
}

// --- `shlwapi`: paths and texts ---

/// Is it the path of a network computer (`\\equipo\carpeta`)? Those starting with `\\?\` or `\\.\`
/// belong to this one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsNetworkPathW(path: *const u16) -> i32 {
    if path.is_null() {
        return 0;
    }
    let path = unsafe { slice::from_raw_parts(path, lstrlenW(path) as usize) };
    let special = |c: &u16| *c == b'?' as u16 || *c == b'.' as u16;
    match path {
        [BACKSLASH, BACKSLASH, rest @ ..] => !rest.first().is_some_and(special) as i32,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHStrDupW(text: *const u16, copy: *mut *mut u16) -> i32 {
    unsafe {
        *copy = ptr::null_mut();
        if text.is_null() {
            return E_INVALIDARG;
        }
        let units = lstrlenW(text) as usize + 1;
        let block: *mut u16 = CoTaskMemAlloc(units * 2).cast();
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        block.copy_from_nonoverlapping(text, units);
        *copy = block;
    }
    S_OK
}
