//! What installing a driver writes: keys of the registry, and files.

use crate::file::{CloseHandle, CreateDirectoryW, CreateFileW, GetFileSizeEx};
use crate::file::{DeleteFileW, GetFileAttributesW, RemoveDirectoryW};
use crate::overlapped::{ReadFile, WriteFile};
use crate::registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegFlushKey,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, units,
};
use crate::volume::CopyFileW;
use crate::{FALSE, GetLastError, error};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

/// The error is that of Windows.
pub type Result<T = ()> = core::result::Result<T, u32>;

pub const MACHINE: u64 = 0x8000_0002;

pub fn to_units(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn done(code: u32) -> Result {
    match code {
        0 => Ok(()),
        code => Err(code),
    }
}

/// What a function that returns whether it has worked says.
pub fn worked(result: i32) -> Result {
    match result {
        FALSE => Err(GetLastError()),
        _ => Ok(()),
    }
}

// --- The registry ---

pub const SZ: u32 = 1;
pub const DWORD: u32 = 4;
pub const MULTI_SZ: u32 = 7;

pub struct Key(u64);

impl Drop for Key {
    fn drop(&mut self) {
        RegCloseKey(self.0);
    }
}

pub fn text_data(text: &str) -> Vec<u8> {
    to_units(text)
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect()
}

pub fn list_data(texts: &[String]) -> Vec<u8> {
    let mut data: Vec<u8> = texts.iter().flat_map(|text| text_data(text)).collect();
    data.extend([0, 0]);
    data
}

fn from_data(data: &[u8]) -> String {
    let units = units(data);
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

impl Key {
    pub fn open(root: u64, path: &str) -> Result<Self> {
        const READ: u32 = 0x2_0019;
        let (path, mut key) = (to_units(path), 0);
        // SAFETY: the path ends in a null.
        done(unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, READ, &mut key) })?;
        Ok(Self(key))
    }

    /// With the rights that a program asks for, which is the one that will close it.
    pub fn open_for(root: u64, path: &str, access: u32) -> Result<u64> {
        let (path, mut key) = (to_units(path), 0);
        // SAFETY: as above.
        done(unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, access, &mut key) })?;
        Ok(key)
    }

    /// To write in it.
    pub fn create(root: u64, path: &str) -> Result<Self> {
        const READ_AND_WRITE: u32 = 0x2_001F;
        let (path, mut key) = (to_units(path), 0);
        // SAFETY: as above.
        done(unsafe {
            let (class, access, disposition) = (null(), READ_AND_WRITE, null_mut());
            RegCreateKeyExW(
                root,
                path.as_ptr(),
                0,
                class,
                0,
                access,
                0,
                &mut key,
                disposition,
            )
        })?;
        Ok(Self(key))
    }

    pub fn value(&self, name: &str) -> Option<(u32, Vec<u8>)> {
        let name = to_units(name);
        let (mut kind, mut size) = (0, 0);
        // SAFETY: the sizes are those of the block.
        unsafe {
            let name = name.as_ptr();
            let ask = |kind: *mut u32, target: *mut u8, size: *mut u32| {
                RegQueryValueExW(self.0, name, null_mut(), kind, target, size)
            };
            done(ask(&mut kind, null_mut(), &mut size)).ok()?;
            let mut data = alloc::vec![0; size as usize];
            done(ask(&mut kind, data.as_mut_ptr(), &mut size)).ok()?;
            data.truncate(size as usize);
            Some((kind, data))
        }
    }

    /// Empty if it is not there.
    pub fn text(&self, name: &str) -> String {
        self.value(name)
            .map_or(String::new(), |(_, data)| from_data(&data))
    }

    pub fn texts(&self, name: &str) -> Vec<String> {
        let data = self
            .value(name)
            .map_or(Vec::new(), |(_, data)| units(&data));
        let all = data.split(|&unit| unit == 0).filter(|one| !one.is_empty());
        all.map(String::from_utf16_lossy).collect()
    }

    pub fn number(&self, name: &str) -> u32 {
        let value = self.value(name).filter(|(kind, _)| *kind == DWORD);
        let data = value.and_then(|(_, data)| data.try_into().ok());
        data.map_or(0, u32::from_le_bytes)
    }

    pub fn set(&self, name: &str, kind: u32, data: &[u8]) -> Result {
        let name = to_units(name);
        let (at, size) = (data.as_ptr(), data.len() as u32);
        // SAFETY: the size is that of the data.
        done(unsafe { RegSetValueExW(self.0, name.as_ptr(), 0, kind, at, size) })
    }

    pub fn set_text(&self, name: &str, text: &str) -> Result {
        self.set(name, SZ, &text_data(text))
    }

    pub fn set_number(&self, name: &str, value: u32) -> Result {
        self.set(name, DWORD, &value.to_le_bytes())
    }

    /// If it was not there, there is nothing to do.
    pub fn delete(&self, name: &str) {
        let name = to_units(name);
        // SAFETY: the name ends in a null.
        unsafe { RegDeleteValueW(self.0, name.as_ptr()) };
    }

    pub fn flush(&self) {
        RegFlushKey(self.0);
    }

    pub fn children(&self) -> Vec<String> {
        const LONGEST: usize = 256;
        let mut all = Vec::new();
        for at in 0.. {
            let (mut name, mut size) = ([0u16; LONGEST], LONGEST as u32);
            let none = null_mut();
            // SAFETY: the size is that of the block.
            let code = unsafe {
                let (name, class) = (name.as_mut_ptr(), null_mut());
                RegEnumKeyExW(
                    self.0,
                    at,
                    name,
                    &mut size,
                    none,
                    class,
                    null_mut(),
                    null_mut(),
                )
            };
            if code != 0 {
                break;
            }
            all.push(String::from_utf16_lossy(&name[..size as usize]));
        }
        all
    }
}

/// With all that it has inside.
pub fn delete_key(root: u64, path: &str) -> Result {
    let path = to_units(path);
    // SAFETY: the path ends in a null.
    match unsafe { RegDeleteTreeW(root, path.as_ptr()) } {
        error::FILE_NOT_FOUND => Ok(()),
        code => done(code),
    }
}

// --- The files ---

struct File(u64);

impl Drop for File {
    fn drop(&mut self) {
        CloseHandle(self.0);
    }
}

fn open(path: &str, access: u32, creation: u32) -> Result<File> {
    const READERS: u32 = 1;
    let path = to_units(path);
    // SAFETY: the path ends in a null.
    match unsafe { CreateFileW(path.as_ptr(), access, READERS, null(), creation, 0, 0) } {
        u64::MAX => Err(GetLastError()),
        file => Ok(File(file)),
    }
}

pub fn read(path: &str) -> Result<Vec<u8>> {
    const READ: u32 = 0x8000_0000;
    const EXISTING: u32 = 3;
    const MOST: i64 = 64 << 20;
    let file = open(path, READ, EXISTING)?;
    let (mut size, mut count) = (0, 0);
    // SAFETY: the size is that of the block.
    unsafe {
        worked(GetFileSizeEx(file.0, &mut size))?;
        if size > MOST {
            return Err(error::INVALID_DATA);
        }
        let mut data = alloc::vec![0; size as usize];
        let (at, length) = (data.as_mut_ptr(), data.len() as u32);
        worked(ReadFile(file.0, at, length, &mut count, null_mut()))?;
        data.truncate(count as usize);
        Ok(data)
    }
}

pub fn write(path: &str, data: &[u8]) -> Result {
    const WRITE: u32 = 0x4000_0000;
    const NEW: u32 = 2;
    let file = open(path, WRITE, NEW)?;
    let (at, size, mut count) = (data.as_ptr(), data.len() as u32, 0);
    // SAFETY: the size is that of the data.
    worked(unsafe { WriteFile(file.0, at, size, &mut count, null_mut()) })
}

pub fn exists(path: &str) -> bool {
    const NONE: u32 = u32::MAX;
    let path = to_units(path);
    // SAFETY: the path ends in a null.
    unsafe { GetFileAttributesW(path.as_ptr()) != NONE }
}

/// The folder in which something is, and those that are missing above it.
pub fn make_place(path: &str) -> Result {
    let Some((folder, _)) = path.rsplit_once('\\') else {
        return Ok(());
    };
    if folder.len() <= 2 || exists(folder) {
        return Ok(());
    }
    make_place(folder)?;
    let folder = to_units(folder);
    // SAFETY: the path ends in a null.
    worked(unsafe { CreateDirectoryW(folder.as_ptr(), null()) })
}

pub fn copy(from: &str, to: &str) -> Result {
    if from.eq_ignore_ascii_case(to) {
        return Ok(());
    }
    make_place(to)?;
    let (from, to) = (to_units(from), to_units(to));
    worked(CopyFileW(from.as_ptr(), to.as_ptr(), FALSE))
}

pub fn delete_file(path: &str) -> Result {
    let path = to_units(path);
    // SAFETY: the path ends in a null.
    worked(unsafe { DeleteFileW(path.as_ptr()) })
}

/// What is in a folder, and whether each one is another folder.
fn inside(path: &str) -> Result<Vec<(bool, String)>> {
    use crate::search::{FindClose, FindData, FindFirstFileW, FindNextFileW};
    const FOLDER: u32 = 0x10;
    let pattern = to_units(&format!(r"{path}\*"));
    let mut inside = Vec::new();
    // SAFETY: the structure only has numbers, and the pattern ends in a null.
    unsafe {
        let mut found: FindData<u16> = core::mem::zeroed();
        let search = FindFirstFileW(pattern.as_ptr(), &mut found);
        if search == u64::MAX {
            return Err(GetLastError());
        }
        loop {
            let (attributes, name) = found.what();
            inside.push((attributes & FOLDER != 0, String::from_utf16_lossy(name)));
            if FindNextFileW(search, &mut found) == FALSE {
                break;
            }
        }
        FindClose(search);
    }
    Ok(inside)
}

/// The names of the folders that there are in another one. None, if it is not there.
pub fn folders(path: &str) -> Vec<String> {
    let all = inside(path).unwrap_or_default().into_iter();
    let folders = all.filter(|(is_folder, name)| *is_folder && name != "." && name != "..");
    let mut folders: Vec<String> = folders.map(|(_, name)| name).collect();
    folders.sort();
    folders
}

/// A folder with everything that is inside.
pub fn delete_folder(path: &str) -> Result {
    for (is_folder, name) in inside(path)? {
        let path = format!(r"{path}\{name}");
        match is_folder {
            true if name == "." || name == ".." => {}
            true => delete_folder(&path)?,
            false => delete_file(&path)?,
        }
    }
    let path = to_units(path);
    // SAFETY: the path ends in a null.
    worked(unsafe { RemoveDirectoryW(path.as_ptr()) })
}
