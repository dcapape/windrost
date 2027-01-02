//! What is asked about a file: its hash, its version and who signs it.

use crate::error;
use crate::text::{Letter, give, given};
use md5::{Digest, Md5};
use ordenes::registry::wide;
use std::fs::File;
use std::io::{self, Read};
use std::ptr::null_mut;

/// `MSIFILEHASHINFO`.
#[repr(C)]
pub struct FileHash {
    size: u32,
    parts: [u32; 4],
}

fn open_error(failure: &io::Error) -> u32 {
    match failure.kind() {
        io::ErrorKind::NotFound => error::FILE_NOT_FOUND,
        _ => error::ACCESS_DENIED,
    }
}

/// The one of the table `MsiFileHash`: an MD5, in four numbers.
pub unsafe fn get_file_hash<L: Letter>(path: *const L, options: u32, target: *mut FileHash) -> u32 {
    // SAFETY: the caller guarantees the text and the place.
    let (path, target) = unsafe { (given(path), target.as_mut()) };
    let (Some(path), Some(target)) = (path, target) else {
        return error::INVALID_PARAMETER;
    };
    if options != 0 || (target.size as usize) < size_of::<FileHash>() {
        return error::INVALID_PARAMETER;
    }
    let mut hash = Md5::new();
    let mut read = || {
        let mut file = File::open(&path)?;
        let mut block = vec![0; 1 << 16];
        loop {
            match file.read(&mut block)? {
                0 => return Ok(()),
                count => hash.update(&block[..count]),
            }
        }
    };
    if let Err(failure) = read() {
        return open_error(&failure);
    }
    let digest = hash.finalize();
    for (part, bytes) in target.parts.iter_mut().zip(digest.as_chunks().0) {
        *part = u32::from_le_bytes(*bytes);
    }
    error::SUCCESS
}

#[link(name = "version", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetFileVersionInfoSizeW(path: *const u16, nothing: *mut u32) -> u32;
    fn GetFileVersionInfoW(path: *const u16, nothing: u32, size: u32, data: *mut u8) -> i32;
    fn VerQueryValueW(
        data: *const u8,
        name: *const u16,
        value: *mut *const u8,
        size: *mut u32,
    ) -> i32;
}

/// The version, and the languages that it says that it has.
pub fn version(path: &str) -> Option<(String, String)> {
    const FIXED: usize = 52;
    let path = wide(path);
    // SAFETY: the texts end in a null, and the sizes are those that Windows gives.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), &mut 0);
        let mut data = vec![0; size as usize];
        if size == 0 || GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr()) == 0 {
            return None;
        }
        let ask = |name: &str| {
            let (mut value, mut size) = (std::ptr::null(), 0);
            let name = wide(name);
            match VerQueryValueW(data.as_ptr(), name.as_ptr(), &mut value, &mut size) {
                0 => &[][..],
                _ => std::slice::from_raw_parts(value, size as usize),
            }
        };
        let number = |data: &[u8], at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
        let fixed = ask("\\");
        if fixed.len() < FIXED {
            return None;
        }
        // The high part of each half goes after the low one.
        let parts = [10, 8, 14, 12].map(|at| number(fixed, at).to_string());
        let languages = ask(r"\VarFileInfo\Translation").as_chunks::<4>().0;
        let languages: Vec<_> = languages
            .iter()
            .map(|pair| number(pair, 0).to_string())
            .collect();
        Some((parts.join("."), languages.join(",")))
    }
}

pub unsafe fn get_file_version<L: Letter>(
    path: *const L,
    target: *mut L,
    size: *mut u32,
    language: *mut L,
    language_size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let Some(path) = given(path) else {
            return error::INVALID_PARAMETER;
        };
        if let Err(failure) = File::open(&path) {
            return open_error(&failure);
        }
        match version(&path) {
            Some((version, languages)) => {
                let first = give(&version, target, size);
                let second = give(&languages, language, language_size);
                first.max(second)
            }
            None => error::FILE_INVALID,
        }
    }
}

// --- Signatures ---

const HASH: u32 = 29;
const SIGNER: u32 = 7;

#[link(name = "crypt32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptQueryObject(
        kind: u32,
        object: *const u16,
        contents: u32,
        forms: u32,
        flags: u32,
        encoding: *mut u32,
        content: *mut u32,
        form: *mut u32,
        store: *mut usize,
        message: *mut usize,
        context: *mut usize,
    ) -> i32;
    fn CryptMsgGetParam(
        message: usize,
        what: u32,
        index: u32,
        target: *mut u8,
        size: *mut u32,
    ) -> i32;
    fn CryptMsgClose(message: usize) -> i32;
    fn CertGetSubjectCertificateFromStore(store: usize, encoding: u32, info: *const u8) -> usize;
    fn CertCloseStore(store: usize, flags: u32) -> i32;
    fn CertFreeCertificateContext(context: usize) -> i32;
}

/// Who signs a program or a package, and the hash of their signature. It does not say whether the
/// signature is valid: whoever asks looks at it with `WinVerifyTrust`.
pub unsafe fn get_file_signature_information<L: Letter>(
    path: *const L,
    _: u32,
    certificate: *mut usize,
    target: *mut u8,
    size: *mut u32,
) -> i32 {
    const NOT_SIGNED: i32 = 0x800B_0100_u32 as i32;
    const FILE: u32 = 1;
    /// A signature that is inside another file, in binary.
    const EMBEDDED: u32 = 1 << 10;
    const BINARY: u32 = 1 << 1;
    const ENCODING: u32 = 0x1_0001;
    let result = |code: u32| match code {
        0 => 0,
        code => (code | 0x8007_0000) as i32,
    };
    // SAFETY: the caller guarantees the text, the place and the room. What is opened is closed.
    unsafe {
        let Some(path) = given(path).filter(|_| !certificate.is_null()) else {
            return result(error::INVALID_PARAMETER);
        };
        certificate.write(0);
        if let Err(failure) = File::open(&path) {
            return result(open_error(&failure));
        }
        let (mut store, mut message) = (0, 0);
        let found = CryptQueryObject(
            FILE,
            wide(&path).as_ptr(),
            EMBEDDED,
            BINARY,
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut store,
            &mut message,
            null_mut(),
        );
        if found == 0 {
            return NOT_SIGNED;
        }
        let ask = |what: u32| {
            let mut size = 0;
            CryptMsgGetParam(message, what, 0, null_mut(), &mut size);
            // It has pointers inside.
            let mut data = vec![0u64; (size as usize).div_ceil(8)];
            let is_given = CryptMsgGetParam(message, what, 0, data.as_mut_ptr().cast(), &mut size);
            (is_given != 0 && size != 0).then_some((data, size))
        };
        let mut code = 0;
        let context = ask(SIGNER).map_or(0, |(info, _)| {
            CertGetSubjectCertificateFromStore(store, ENCODING, info.as_ptr().cast())
        });
        if context == 0 {
            code = NOT_SIGNED;
        } else if !size.is_null()
            && let Some((hash, length)) = ask(HASH)
        {
            let room = size.replace(length);
            if !target.is_null() && room < length {
                code = result(error::MORE_DATA);
            } else if !target.is_null() {
                target.copy_from_nonoverlapping(hash.as_ptr().cast(), length as usize);
            }
        }
        match code {
            0 => certificate.write(context),
            _ if context != 0 => _ = CertFreeCertificateContext(context),
            _ => {}
        }
        CryptMsgClose(message);
        CertCloseStore(store, 0);
        code
    }
}
