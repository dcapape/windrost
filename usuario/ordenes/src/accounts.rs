//! The names of the accounts and their identifiers.

use crate::line::wide;
use std::ffi::c_void;
use std::io;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn LookupAccountSidW(
        system: *const u16,
        sid: *const u8,
        name: *mut u16,
        name_size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
    fn LookupAccountNameW(
        system: *const u16,
        name: *const u16,
        sid: *mut u8,
        size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: *const u8, text: *mut *mut u16) -> i32;
    fn ConvertStringSidToSidW(text: *const u16, sid: *mut *mut u8) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(block: *mut c_void) -> *mut c_void;
}

/// The error of the last function, or nothing if it has worked.
fn done(result: i32) -> io::Result<()> {
    match result {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

unsafe fn take_text(text: *mut u16) -> String {
    // SAFETY: the caller guarantees that it ends in a null and comes from `LocalAlloc`.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        let copy = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        copy
    }
}

/// The identifier of a name, or of what goes after an asterisk.
pub fn account(name: &str) -> Option<Vec<u8>> {
    const LARGEST: usize = 68;
    if let Some(text) = name.strip_prefix('*') {
        let mut block = std::ptr::null_mut();
        // SAFETY: the text ends in a null, and the identifier says its size.
        return unsafe {
            done(ConvertStringSidToSidW(wide(text).as_ptr(), &mut block)).ok()?;
            let length = 8 + *block.add(1) as usize * 4;
            let sid = std::slice::from_raw_parts(block, length).to_vec();
            LocalFree(block.cast());
            Some(sid)
        };
    }
    let (mut sid, mut size) = (vec![0; LARGEST], LARGEST as u32);
    let (mut domain, mut domain_size, mut kind) = ([0; 256], 256, 0);
    // SAFETY: the sizes are those of the blocks.
    let result = unsafe {
        LookupAccountNameW(
            std::ptr::null(),
            wide(name).as_ptr(),
            sid.as_mut_ptr(),
            &mut size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        )
    };
    done(result).ok()?;
    sid.truncate(size as usize);
    Some(sid)
}

/// The name of an identifier with its domain, or the identifier itself if it has none.
pub fn name_of(sid: &[u8]) -> String {
    let (mut name, mut domain) = ([0; 256], [0; 256]);
    let (mut size, mut domain_size, mut kind) = (256, 256, 0);
    // SAFETY: the sizes are those of the blocks.
    let result = unsafe {
        LookupAccountSidW(
            std::ptr::null(),
            sid.as_ptr(),
            name.as_mut_ptr(),
            &mut size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        )
    };
    if done(result).is_ok() {
        let name = String::from_utf16_lossy(&name[..size as usize]);
        let domain = String::from_utf16_lossy(&domain[..domain_size as usize]);
        return match domain.is_empty() {
            true => name,
            false => format!("{domain}\\{name}"),
        };
    }
    let mut text = std::ptr::null_mut();
    // SAFETY: the identifier is whole, and the text comes from the function.
    unsafe {
        match done(ConvertSidToStringSidW(sid.as_ptr(), &mut text)) {
            Ok(()) => take_text(text),
            Err(_) => String::new(),
        }
    }
}
