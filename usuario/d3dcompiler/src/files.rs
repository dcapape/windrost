//! The files, and who finds those of each `#include`.

use crate::hlsl::preprocess::Include;
use crate::object;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ptr::null;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: u64,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFullPathNameW(name: *const u16, size: u32, target: *mut u16, last: *mut u64) -> u32;
    fn GetFileSizeEx(file: u64, size: *mut u64) -> i32;
    fn GetLastError() -> u32;
    fn ReadFile(file: u64, target: *mut u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

/// The last failure of `kernel32`, as an `HRESULT`.
fn failure() -> i32 {
    // SAFETY: it only reads a number.
    match unsafe { GetLastError() } {
        0 => crate::E_FAIL,
        code => (0x8007_0000 | code & 0xFFFF) as i32,
    }
}

struct File(u64);

impl File {
    /// `name` ends in zero.
    unsafe fn open(name: *const u16, access: u32, how: u32) -> Result<Self, i32> {
        const NORMAL: u32 = 0x80;
        // SAFETY: the caller guarantees the name.
        match unsafe { CreateFileW(name, access, 1, 0, how, NORMAL, 0) } {
            u64::MAX => Err(failure()),
            handle => Ok(Self(handle)),
        }
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: it is ours.
        unsafe { CloseHandle(self.0) };
    }
}

pub unsafe fn read(name: *const u16) -> Result<Vec<u8>, i32> {
    const READ: u32 = 0x8000_0000;
    const OPEN_EXISTING: u32 = 3;
    // SAFETY: the caller guarantees the name; the rest is ours.
    unsafe {
        let file = File::open(name, READ, OPEN_EXISTING)?;
        let mut size = 0;
        if GetFileSizeEx(file.0, &mut size) == 0 {
            return Err(failure());
        }
        let size = u32::try_from(size).map_err(|_| crate::E_FAIL)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size as usize)
            .map_err(|_| crate::E_OUTOFMEMORY)?;
        bytes.resize(size as usize, 0);
        let mut done = 0;
        if ReadFile(file.0, bytes.as_mut_ptr(), size, &mut done, 0) == 0 {
            return Err(failure());
        }
        bytes.truncate(done as usize);
        Ok(bytes)
    }
}

pub unsafe fn write(name: *const u16, bytes: &[u8], can_replace: bool) -> i32 {
    const WRITE: u32 = 0x4000_0000;
    const CREATE_NEW: u32 = 1;
    const CREATE_ALWAYS: u32 = 2;
    let how = if can_replace {
        CREATE_ALWAYS
    } else {
        CREATE_NEW
    };
    // SAFETY: the caller guarantees the name; the rest is ours.
    unsafe {
        let file = match File::open(name, WRITE, how) {
            Ok(file) => file,
            Err(code) => return code,
        };
        for part in bytes.chunks(1 << 30) {
            let mut done = 0;
            if WriteFile(file.0, part.as_ptr(), part.len() as u32, &mut done, 0) == 0 {
                return failure();
            }
        }
    }
    crate::S_OK
}

/// The text of a shader: UTF-8 if it is, and what can be understood of it if not.
pub fn text(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    let bytes = bytes[..end]
        .strip_prefix(b"\xEF\xBB\xBF")
        .unwrap_or(&bytes[..end]);
    String::from_utf8_lossy(bytes).into_owned()
}

/// The whole path, which is what the messages show.
pub fn full(name: &str) -> String {
    let units: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut whole = [0; 1024];
    // SAFETY: the name ends in zero and there is as much room as it is told.
    let size = unsafe {
        GetFullPathNameW(
            units.as_ptr(),
            whole.len() as u32,
            whole.as_mut_ptr(),
            core::ptr::null_mut(),
        )
    };
    match whole.get(..size as usize) {
        Some(whole) if size > 0 => String::from_utf16_lossy(whole),
        _ => name.to_string(),
    }
}

/// The folder of a file, with its separator.
fn folder(name: &str) -> &str {
    &name[..name.rfind(['\\', '/', ':']).map_or(0, |at| at + 1)]
}

/// There is nobody to ask for files.
pub struct Nobody;

impl Include for Nobody {
    fn open(&mut self, _name: &str, _is_system: bool) -> Result<(String, String), String> {
        Err("no include handler specified, can't perform a #include".to_string())
    }

    fn close(&mut self) {}
}

/// `D3D_COMPILE_STANDARD_FILE_INCLUDE`: those of the disk, starting from where each file is.
pub struct Disk(Vec<String>);

impl Disk {
    pub fn new(source: &str) -> Self {
        Self([folder(source).to_string()].into())
    }
}

impl Include for Disk {
    fn open(&mut self, name: &str, _is_system: bool) -> Result<(String, String), String> {
        // The nearest one first, and in the end that of the current folder.
        let is_whole = name.starts_with(['\\', '/']) || name.as_bytes().get(1) == Some(&b':');
        let nearest = self.0.iter().rev().map(|folder| &folder[..]);
        let mut folders: Vec<&str> = if is_whole {
            Vec::new()
        } else {
            nearest.collect()
        };
        folders.push("");
        for folder in folders {
            let whole = format!("{folder}{name}");
            let units: Vec<u16> = whole.encode_utf16().chain([0]).collect();
            // SAFETY: the name ends in zero.
            if let Ok(bytes) = unsafe { read(units.as_ptr()) } {
                self.0.push(self::folder(&whole).to_string());
                return Ok((text(&bytes), whole));
            }
        }
        Err(format!("failed to open source file: '{name}'"))
    }

    fn close(&mut self) {
        self.0.pop();
    }
}

/// `ID3DInclude`, which the program provides. It is not a COM object: it only has two functions.
pub struct Given {
    object: u64,
    /// What it has given and is still open.
    open: Vec<*const u8>,
}

impl Given {
    /// `object` has to be a real one.
    pub unsafe fn new(object: u64) -> Self {
        Self {
            object,
            open: Vec::new(),
        }
    }
}

type Open = unsafe extern "system" fn(
    this: u64,
    kind: u32,
    name: *const u8,
    parent: *const u8,
    data: *mut *const u8,
    size: *mut u32,
) -> i32;
type Close = unsafe extern "system" fn(this: u64, data: *const u8) -> i32;

impl Include for Given {
    fn open(&mut self, name: &str, is_system: bool) -> Result<(String, String), String> {
        let units: Vec<u8> = name.bytes().chain([0]).collect();
        let parent = self.open.last().copied().unwrap_or(null());
        let (mut data, mut size) = (null(), 0);
        // SAFETY: whoever created it guarantees the object, and it says how much it gives.
        unsafe {
            let open: Open = object::method(self.object, 0);
            let code = open(
                self.object,
                is_system as u32,
                units.as_ptr(),
                parent,
                &mut data,
                &mut size,
            );
            if code < 0 || data.is_null() && size > 0 {
                return Err(format!("failed to open source file: '{name}'"));
            }
            self.open.push(data);
            let bytes = match size {
                0 => &[],
                size => core::slice::from_raw_parts(data, size as usize),
            };
            Ok((text(bytes), name.to_string()))
        }
    }

    fn close(&mut self) {
        if let Some(data) = self.open.pop() {
            // SAFETY: as in `open`.
            unsafe { object::method::<Close>(self.object, 1)(self.object, data) };
        }
    }
}

impl Drop for Given {
    /// After an error, what was left open.
    fn drop(&mut self) {
        while !self.open.is_empty() {
            self.close();
        }
    }
}
