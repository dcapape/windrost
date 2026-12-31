//! The classes that the programs install: the registry says in which DLL each one is, and which one a
//! name means. Those that are programs of their own (`LocalServer32`) are not opened.

use crate::class::parse;
use crate::lazy::lazy;
use crate::{Guid, REGDB_E_CLASSNOTREG};
use alloc::format;
use alloc::vec::Vec;
use comun::nt::{integrity, token};
use core::ffi::c_char;
use core::ptr::null;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn GetProcAddress(module: u64, name: *const c_char) -> u64;
    fn LoadLibraryExW(name: *const u16, file: u64, flags: u32) -> u64;
}

lazy! { c"advapi32.dll":
    fn GetTokenInformation(token: u64, class: u32, target: *mut u64, size: u32, needed: *mut u32) -> i32;
    fn RegGetValueW(root: u64, path: *const u16, name: *const u16, flags: u32, kind: u64, target: *mut u16, size: *mut u32) -> i32;
}

/// Whether this program has more rights than the ones of the user: then what the user has installed
/// for itself does not count, because any other program could have put it there to get those rights.
fn is_elevated() -> bool {
    const LEVEL: u32 = 25;
    const HEADER: usize = 16;
    /// The level is the last of the four bytes of an identifier with only one number.
    const PLACE: usize = HEADER + 8;
    let mut data = [0u64; 8];
    let (size, mut needed) = (size_of_val(&data) as u32, 0);
    // SAFETY: the available room is given.
    let done =
        unsafe { GetTokenInformation(token::IN_USE, LEVEL, data.as_mut_ptr(), size, &mut needed) };
    let level = (data[PLACE / 8] >> (PLACE % 8 * 8)) as u32;
    // If it is not known, it is better not to trust.
    done == 0 || level > integrity::MEDIUM
}

/// The text of a key of the classes, with its null.
fn text(path: &str) -> Option<Vec<u16>> {
    const TEXTS: u32 = 2;
    const CLASSES: u64 = 0xFFFF_FFFF_8000_0000;
    const LOCAL_MACHINE: u64 = 0xFFFF_FFFF_8000_0002;
    let (root, path) = match is_elevated() {
        true => (LOCAL_MACHINE, format!("Software\\Classes\\{path}\0")),
        false => (CLASSES, format!("{path}\0")),
    };
    let path: Vec<u16> = path.encode_utf16().collect();
    let mut text = alloc::vec![0u16; 1024];
    let mut size = size_of_val(&text[..]) as u32;
    // SAFETY: the texts end in a null and the available room is given.
    let status = unsafe {
        let target = text.as_mut_ptr();
        RegGetValueW(root, path.as_ptr(), null(), TEXTS, 0, target, &mut size)
    };
    let end = text.iter().position(|&unit| unit == 0)?;
    text.truncate(end + 1);
    (status == 0 && end > 0).then_some(text)
}

/// The class that a name means, which may be that of the last of its versions.
pub fn named(name: &[u16]) -> Option<Guid> {
    let name = alloc::string::String::from_utf16(name).ok()?;
    if name.is_empty() || name.contains('\\') {
        return None;
    }
    let class = |name: &str| {
        let text = text(&format!("{name}\\CLSID"))?;
        parse(text.strip_suffix(&[0])?)
    };
    class(&name).or_else(|| {
        let version = text(&format!("{name}\\CurVer"))?;
        class(&alloc::string::String::from_utf16(version.strip_suffix(&[0])?).ok()?)
    })
}

/// The `DllGetClassObject` of the DLL of a class, or why there is none.
pub fn server(class: u128) -> Result<u64, i32> {
    /// `CO_E_ERRORINDLL`.
    const WRONG_DLL: i32 = 0x8004_01F9_u32 as i32;
    /// What it needs is looked for first in its folder.
    const ALTERED_PATH: u32 = 8;
    let (first, second, third) = (class >> 96, class >> 80 & 0xFFFF, class >> 64 & 0xFFFF);
    let (fourth, rest) = (class >> 48 & 0xFFFF, class & 0xFFFF_FFFF_FFFF);
    let path = format!(
        "CLSID\\{{{first:08X}-{second:04X}-{third:04X}-{fourth:04X}-{rest:012X}}}\\InprocServer32"
    );
    let library = text(&path).ok_or(REGDB_E_CLASSNOTREG)?;
    // Some write it with quotation marks.
    let library: Vec<u16> = library
        .into_iter()
        .filter(|&unit| unit != u16::from(b'"'))
        .collect();
    // SAFETY: the texts end in a null.
    unsafe {
        let module = LoadLibraryExW(library.as_ptr(), 0, ALTERED_PATH);
        if module == 0 {
            // `HRESULT_FROM_WIN32`.
            return Err((0x8007_0000 | GetLastError() & 0xFFFF) as i32);
        }
        match GetProcAddress(module, c"DllGetClassObject".as_ptr()) {
            0 => Err(WRONG_DLL),
            get => Ok(get),
        }
    }
}
