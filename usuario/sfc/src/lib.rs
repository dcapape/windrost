//! `sfc.dll` and `sfc_os.dll`: which files belong to the system. Installers ask before replacing one, and
//! leave it as it is if it does. They are those that windrost brings, which are in a list that the
//! image carries (see `comun::keeper`).

#![allow(non_snake_case)]

use comun::keeper::DIGESTS;
use std::sync::OnceLock;

const FILE_NOT_FOUND: u32 = 2;
const INVALID_PARAMETER: u32 = 87;
const NO_MORE_FILES: u32 = 18;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(code: u32);
    fn GetFullPathNameW(name: *const u16, size: u32, target: *mut u16, file: *mut *mut u16) -> u32;
    fn ExpandEnvironmentStringsW(text: *const u16, target: *mut u16, size: u32) -> u32;
}

/// `PROTECTED_FILE_DATA`.
#[repr(C)]
pub struct ProtectedFile {
    name: [u16; 260],
    /// Which one it is. Whoever asks for the first one leaves a zero.
    number: u32,
}

fn protected() -> &'static [String] {
    static ALL: OnceLock<Vec<String>> = OnceLock::new();
    ALL.get_or_init(|| {
        let list = std::fs::read_to_string(DIGESTS).unwrap_or_default();
        let lines = list.lines().filter_map(|line| line.split_once(' '));
        lines.map(|(_, path)| path.into()).collect()
    })
}

fn fail(code: u32) -> i32 {
    // SAFETY: it has no requirements.
    unsafe { SetLastError(code) };
    0
}

/// The whole path, with its variables replaced.
///
/// # Safety
/// The text ends in a null.
unsafe fn full(path: *const u16) -> Option<String> {
    const SIZE: usize = 1 << 15;
    let (mut expanded, mut whole) = (vec![0; SIZE], vec![0; SIZE]);
    // SAFETY: the blocks have that size, and the texts end in a null.
    let length = unsafe {
        let done = ExpandEnvironmentStringsW(path, expanded.as_mut_ptr(), SIZE as u32);
        if done == 0 || done as usize > SIZE {
            return None;
        }
        let none = std::ptr::null_mut();
        GetFullPathNameW(expanded.as_ptr(), SIZE as u32, whole.as_mut_ptr(), none)
    };
    let whole = whole.get(..length as usize)?;
    (!whole.is_empty()).then(|| String::from_utf16_lossy(whole))
}

/// # Safety
/// As on Windows: the name ends in a null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SfcIsFileProtected(_rpc: usize, name: *const u16) -> i32 {
    if name.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: whoever calls guarantees it.
    let Some(path) = (unsafe { full(name) }) else {
        return fail(INVALID_PARAMETER);
    };
    match protected()
        .iter()
        .any(|one| one.eq_ignore_ascii_case(&path))
    {
        true => 1,
        false => fail(FILE_NOT_FOUND),
    }
}

/// # Safety
/// As on Windows: `data` points to a whole structure.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SfcGetNextProtectedFile(rpc: usize, data: *mut ProtectedFile) -> i32 {
    if rpc != 0 || data.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: whoever calls guarantees it.
    let data = unsafe { &mut *data };
    let Some(path) = protected().get(data.number as usize) else {
        return fail(NO_MORE_FILES);
    };
    let units = path.encode_utf16().chain([0]);
    data.name = [0; 260];
    data.name
        .iter_mut()
        .zip(units)
        .for_each(|(to, from)| *to = from);
    data.name[259] = 0;
    data.number += 1;
    1
}

/// No key of the registry belongs to the installer.
#[unsafe(no_mangle)]
pub extern "system" fn SfcIsKeyProtected(_root: usize, _key: *const u16, _view: u32) -> i32 {
    fail(FILE_NOT_FOUND)
}
