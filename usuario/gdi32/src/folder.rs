//! What is in `C:\Windows\Fonts` besides the fonts that the libraries know by their file: those of
//! the font pack and those the user has installed. `dwrite.dll`, `gdiplus.dll` and `fontview.exe`
//! also use this file.

use alloc::vec::Vec;
use core::ptr::{null, null_mut};

pub const FOLDER: &str = r"C:\Windows\Fonts\";

/// The fonts that are given to whoever asks for one of Windows, because they have its widths.
pub struct Substitute {
    /// The one that is asked for.
    pub windows: &'static str,
    pub own: &'static str,
    /// How far a line of the one of Windows goes above and below the baseline, in 2048ths, if the
    /// file states something else.
    #[allow(dead_code)]
    pub line: Option<(i32, i32)>,
}

pub const SUBSTITUTES: [Substitute; 3] = [
    Substitute {
        windows: "Calibri",
        own: "Carlito",
        line: None,
    },
    Substitute {
        windows: "Cambria",
        own: "Caladea",
        line: Some((1946, 455)),
    },
    Substitute {
        windows: "Georgia",
        own: "Gelasio",
        line: Some((1878, 449)),
    },
];

/// Those that each library already opens on its own.
const KNOWN: [&str; 15] = [
    "arial.ttf",
    "arialbd.ttf",
    "arialbi.ttf",
    "ariali.ttf",
    "cousine-bold.ttf",
    "cousine-regular.ttf",
    "iconos.ttf",
    "segoeui.ttf",
    "segoeuib.ttf",
    "selawk.ttf",
    "selawkb.ttf",
    "times.ttf",
    "timesbd.ttf",
    "timesbi.ttf",
    "timesi.ttf",
];
const KINDS: [&str; 4] = [".ttf", ".otf", ".ttc", ".otc"];

/// `WIN32_FIND_DATAW`.
#[repr(C)]
struct Found {
    attributes: u32,
    /// Dates, size and what is reserved.
    rest: [u32; 10],
    name: [u16; 260],
    short: [u16; 14],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindFirstFileW(path: *const u16, target: *mut Found) -> u64;
    fn FindNextFileW(search: u64, target: *mut Found) -> i32;
    fn FindClose(search: u64) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const u8,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn CreateFileMappingW(
        file: u64,
        security: *const u8,
        protection: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> u64;
    fn MapViewOfFile(
        mapping: u64,
        access: u32,
        offset_high: u32,
        offset_low: u32,
        size: usize,
    ) -> *mut u8;
    fn CloseHandle(handle: u64) -> i32;
}

const INVALID: u64 = u64::MAX;

fn lower(unit: u16) -> u16 {
    match u8::try_from(unit) {
        Ok(byte) => byte.to_ascii_lowercase() as u16,
        Err(_) => unit,
    }
}

fn ends_with(name: &[u16], end: &str) -> bool {
    let start = name.len().checked_sub(end.len());
    start.is_some_and(|start| {
        let own = name[start..].iter().map(|&unit| lower(unit));
        own.eq(end.encode_utf16())
    })
}

/// Whether the file is a font, by its name.
pub fn is_font(name: &[u16]) -> bool {
    KINDS.iter().any(|kind| ends_with(name, kind))
}

fn is_one_of(name: &[u16], files: &[&str]) -> bool {
    files
        .iter()
        .any(|known| known.len() == name.len() && ends_with(name, known))
}

/// The paths of the font files in the folder, in order and each one ended in a null.
fn all(is_wanted: impl Fn(&[u16]) -> bool) -> Vec<Vec<u16>> {
    let pattern: Vec<u16> = FOLDER.encode_utf16().chain([b'*' as u16, 0]).collect();
    let mut found = Found {
        attributes: 0,
        rest: [0; 10],
        name: [0; 260],
        short: [0; 14],
    };
    let mut names: Vec<Vec<u16>> = Vec::new();
    // SAFETY: the pattern ends in a null, and the search is closed at the end.
    unsafe {
        let search = FindFirstFileW(pattern.as_ptr(), &mut found);
        if search == INVALID {
            return names;
        }
        loop {
            let name = found.name.split(|&unit| unit == 0).next().unwrap_or(&[]);
            if is_font(name) && is_wanted(name) {
                names.push(name.to_vec());
            }
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        FindClose(search);
    }
    names.sort_by_key(|name| name.iter().map(|&unit| lower(unit)).collect::<Vec<_>>());
    let path = |name: Vec<u16>| FOLDER.encode_utf16().chain(name).chain([0]).collect();
    names.into_iter().map(path).collect()
}

/// The symbols, which `dwrite.dll` and `gdiplus.dll` also open on their own.
#[allow(dead_code)]
pub const SYMBOLS: [&str; 2] = ["notosanssymbols2-regular.ttf", "notosanssymbols[wght].ttf"];

/// Those that no library opens on its own, without `known` either, which are in lowercase.
#[allow(dead_code)]
pub fn others(known: &[&str]) -> Vec<Vec<u16>> {
    all(|name| !is_one_of(name, &KNOWN) && !is_one_of(name, known))
}

/// All of them.
#[allow(dead_code)]
pub fn everything() -> Vec<Vec<u16>> {
    all(|_| true)
}

/// A whole file, without reading it: each part comes from the disk when it is looked at, and all the
/// programs share it. It is never released. The path ends in a null.
pub fn map(path: &[u16]) -> Option<&'static [u8]> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_READ_AND_DELETE: u32 = 1 | 4;
    const OPEN_EXISTING: u32 = 3;
    const READ_ONLY: u32 = 2;
    const VIEW_READ: u32 = 4;
    // SAFETY: the path ends in a null, and the view, which is as long as the file, stays when the
    // handles are closed.
    unsafe {
        let file = CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            SHARE_READ_AND_DELETE,
            null(),
            OPEN_EXISTING,
            0,
            0,
        );
        if file == INVALID {
            return None;
        }
        let mut size = 0;
        GetFileSizeEx(file, &mut size);
        let mapping = CreateFileMappingW(file, null(), READ_ONLY, 0, 0, null());
        let view = match mapping {
            0 => null_mut(),
            _ => MapViewOfFile(mapping, VIEW_READ, 0, 0, 0),
        };
        if mapping != 0 {
            CloseHandle(mapping);
        }
        CloseHandle(file);
        (!view.is_null()).then(|| core::slice::from_raw_parts(view, size as usize))
    }
}
