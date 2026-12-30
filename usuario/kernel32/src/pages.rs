//! The code pages other than UTF-8. They are in `codepages.dll`, which is only loaded when one of
//! them is asked for.

use crate::module::{GetProcAddress, LoadLibraryW};
use alloc::vec::Vec;
use comun::nt::console::{LONG_TABLE, UTF8};
use comun::utf7;
use core::mem::transmute;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

const PATH: &str = "C:\\Windows\\System32\\codepages.dll\0";

type Size = extern "system" fn(u32) -> u32;
type Lead = unsafe extern "system" fn(u32, *mut [u8; 12]);
type Decode = unsafe extern "system" fn(u32, *const u8, usize, *mut u16, usize, *mut u32) -> usize;
type Encode = unsafe extern "system" fn(
    u32,
    *const u16,
    usize,
    *mut u8,
    usize,
    *const u8,
    usize,
    u32,
    *mut u32,
) -> usize;
type Table = unsafe extern "system" fn(u32, *mut [u16; LONG_TABLE]) -> usize;
type Name = unsafe extern "system" fn(u32, *mut [u16; 64]) -> u32;

/// One of its functions. `name` ends in a null.
fn function(name: &str) -> Option<u64> {
    static LIBRARY: AtomicU64 = AtomicU64::new(0);
    let mut library = LIBRARY.load(Relaxed);
    // SAFETY: the texts end in a null.
    unsafe {
        if library == 0 {
            let path: Vec<u16> = PATH.encode_utf16().collect();
            library = LoadLibraryW(path.as_ptr());
            // If another thread has done it at the same time, it is the same one.
            LIBRARY.store(library, Relaxed);
        }
        if library == 0 {
            return None;
        }
        match GetProcAddress(library, name.as_ptr()) {
            0 => None,
            found => Some(found),
        }
    }
}

/// How many bytes a letter can take, or `None` if the page is not known.
pub fn size(page: u32) -> Option<u32> {
    if page == UTF8 {
        return Some(4);
    }
    let found = function("CodePageSize\0")?;
    // SAFETY: it is the signature that `codepages.dll` gives it, and so are the rest.
    let size: Size = unsafe { transmute(found) };
    Some(size(page)).filter(|&size| size > 0)
}

/// Between which bytes the first of two is: pairs that end in zeros.
pub fn lead(page: u32) -> [u8; 12] {
    let mut lead = [0; 12];
    if page != UTF8
        && let Some(found) = function("CodePageLead\0")
    {
        // SAFETY: likewise.
        unsafe { transmute::<u64, Lead>(found)(page, &mut lead) };
    }
    lead
}

/// The text, and whether there was something wrong in it.
pub fn decode(page: u32, bytes: &[u8]) -> Option<(Vec<u16>, bool)> {
    let found = function("CodePageDecode\0")?;
    let mut units = alloc::vec![0; bytes.len()];
    let mut is_wrong = 0;
    // SAFETY: likewise, and the room is that of the vector.
    unsafe {
        let decode: Decode = transmute(found);
        let (source, target) = (bytes.as_ptr(), units.as_mut_ptr());
        let count = decode(
            page,
            source,
            bytes.len(),
            target,
            units.len(),
            &mut is_wrong,
        );
        units.truncate(count);
    }
    Some((units, is_wrong != 0))
}

/// The bytes, and whether something was not in the page. `default` replaces it and, if
/// `looks_alike`, only when there is not a similar letter.
pub fn encode(
    page: u32,
    units: &[u16],
    default: &[u8],
    looks_alike: bool,
) -> Option<(Vec<u8>, bool)> {
    let found = function("CodePageEncode\0")?;
    let mut bytes = alloc::vec![0; units.len() * default.len().max(8)];
    let mut is_lost = 0;
    // SAFETY: likewise, and the room is that of the vector.
    unsafe {
        let encode: Encode = transmute(found);
        let count = encode(
            page,
            units.as_ptr(),
            units.len(),
            bytes.as_mut_ptr(),
            bytes.len(),
            default.as_ptr(),
            default.len(),
            looks_alike as u32,
            &mut is_lost,
        );
        bytes.truncate(count);
    }
    Some((bytes, is_lost != 0))
}

/// The one that a console uses. UTF-8 and UTF-7 need none; the pages that a console cannot have,
/// `None`.
pub fn table(page: u32) -> Option<Vec<u16>> {
    if matches!(page, UTF8 | utf7::PAGE) {
        return Some(Vec::new());
    }
    let found = function("CodePageTable\0")?;
    let mut table = alloc::vec![0; LONG_TABLE];
    // SAFETY: likewise, and it has that size.
    let count = unsafe { transmute::<u64, Table>(found)(page, table.as_mut_ptr().cast()) };
    table.truncate(count);
    (count > 0).then_some(table)
}

/// All the pages and their names.
pub fn all() -> Vec<(u32, Vec<u16>)> {
    let Some(found) = function("CodePageName\0") else {
        return [(UTF8, "UTF-8".encode_utf16().collect())].into();
    };
    // SAFETY: likewise.
    let name: Name = unsafe { transmute(found) };
    let one = |at| {
        let mut units = [0; 64];
        // SAFETY: likewise.
        let number = unsafe { name(at, &mut units) };
        let end = units.iter().position(|&unit| unit == 0);
        let units = units[..end.unwrap_or(units.len())].to_vec();
        (number != 0).then_some((number, units))
    };
    (0..).map_while(one).collect()
}
