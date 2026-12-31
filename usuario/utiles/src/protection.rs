//! The permissions of a file, as `icacls` and `takeown` read and change them.

use comun::access;
use ordenes::descriptor;
pub use ordenes::descriptor::{Descriptor, Entry};
use ordenes::line::wide;
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

pub const NONE_MAPPED: u32 = 1332;
const BUFFER_TOO_SMALL: i32 = 122;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetKernelObjectSecurity(
        object: *mut c_void,
        parts: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetKernelObjectSecurity(object: *mut c_void, parts: u32, descriptor: *const u8) -> i32;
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

/// Opens it only for its permissions. `itself` opens a link and not where it leads.
pub fn open(path: &Path, rights: u32, itself: bool) -> io::Result<File> {
    const BACKUP: u32 = 0x0200_0000;
    const REPARSE_POINT: u32 = 0x0020_0000;
    const SHARE_ALL: u32 = 7;
    let mut options = OpenOptions::new();
    options.access_mode(rights).share_mode(SHARE_ALL);
    options.custom_flags(BACKUP | if itself { REPARSE_POINT } else { 0 });
    options.open(path)
}

/// What has permissions: files and folders.
pub trait Protected {
    fn protection(&self) -> io::Result<Descriptor>;
    fn protect(&self, new: &Descriptor, parts: u32) -> io::Result<()>;
}

impl Protected for File {
    fn protection(&self) -> io::Result<Descriptor> {
        const PARTS: u32 = access::OWNER_PART | access::LIST_PART | access::LABEL_PART;
        Descriptor::parse(&read(self, PARTS)?).ok_or(io::ErrorKind::InvalidData.into())
    }

    fn protect(&self, new: &Descriptor, parts: u32) -> io::Result<()> {
        // What it inherits goes with it, but it is worked out again.
        write(
            self,
            parts,
            &new.bytes(access::AUTO_INHERITED | access::AUDIT_PRESENT),
        )
    }
}

fn read(file: &File, parts: u32) -> io::Result<Vec<u8>> {
    let mut data = vec![0; 1024];
    loop {
        let (size, mut needed) = (data.len() as u32, 0);
        // SAFETY: the handle is open and the block has that size.
        let result = unsafe {
            let object = file.as_raw_handle();
            GetKernelObjectSecurity(object, parts, data.as_mut_ptr(), size, &mut needed)
        };
        match done(result) {
            Ok(()) => {
                data.truncate(needed as usize);
                return Ok(data);
            }
            Err(error) if error.raw_os_error() == Some(BUFFER_TOO_SMALL) && needed > size => {
                data.resize(needed as usize, 0);
            }
            Err(error) => return Err(error),
        }
    }
}

fn write(file: &File, parts: u32, descriptor: &[u8]) -> io::Result<()> {
    // SAFETY: the handle is open and the descriptor is whole.
    done(unsafe { SetKernelObjectSecurity(file.as_raw_handle(), parts, descriptor.as_ptr()) })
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

/// The permissions written as text, as `icacls /save` keeps them.
pub fn to_text(file: &File) -> io::Result<String> {
    descriptor::to_text(&read(file, access::LIST_PART)?, access::LIST_PART)
}

/// And the other way round. `change` can replace who each rule is for.
pub fn from_text(text: &str, change: impl Fn(&mut Entry)) -> io::Result<Descriptor> {
    let parsed = Descriptor::parse(&descriptor::from_text(text)?);
    let mut parsed = parsed.ok_or(io::Error::from(io::ErrorKind::InvalidData))?;
    parsed.list.iter_mut().flatten().for_each(change);
    Ok(parsed)
}

// --- Accounts ---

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

/// What Windows says of each error.
pub fn words(error: &io::Error) -> String {
    match error.raw_os_error().unwrap_or_default() as u32 {
        2 => "The system cannot find the file specified.".into(),
        3 => "The system cannot find the path specified.".into(),
        5 => "Access is denied.".into(),
        32 => {
            "The process cannot access the file because it is being used by another process.".into()
        }
        1307 => "This security ID may not be assigned as the owner of this object.".into(),
        1314 => "A required privilege is not held by the client.".into(),
        1336 => "The access control list (ACL) structure is invalid.".into(),
        NONE_MAPPED => "No mapping between account names and security IDs was done.".into(),
        0 => error.to_string(),
        other => crate::sc::words(other),
    }
}
