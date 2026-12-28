//! Los accesos directos como archivo. Los objetos con los que los usan los programas están en
//! `shortcut.rs`, y el formato, en `link_file.rs`.

use crate::items::find;
use crate::link_file::{Link, Seen};
use crate::text::*;
use crate::{E_FAIL, execute, paths};
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut u64) -> i32;
    fn GetLastError() -> u32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

/// El fallo de la última función del sistema, como lo dan los objetos.
fn last_error() -> i32 {
    // SAFETY: no tiene requisitos.
    (0x8007_0000 | unsafe { GetLastError() }) as i32
}

pub fn is_link(path: &[u16]) -> bool {
    same(&path[paths::extension_start(path)..], &wide(".lnk"))
}

pub fn load(path: &[u16]) -> Result<Link, i32> {
    const READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    /// Los de verdad ocupan unos pocos kilobytes.
    const LARGEST: u64 = 1 << 20;
    let path = terminated(path);
    // SAFETY: el texto acaba en nulo y en `data` cabe lo que se lee.
    let data = unsafe {
        let file = CreateFileW(path.as_ptr(), READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return Err(last_error());
        }
        let (mut size, mut read) = (0, 0);
        GetFileSizeEx(file, &mut size);
        let mut data = alloc::vec![0; size.min(LARGEST) as usize];
        let done = ReadFile(file, data.as_mut_ptr(), data.len() as u32, &mut read, 0);
        let status = last_error();
        CloseHandle(file);
        if done == 0 {
            return Err(status);
        }
        data.truncate(read as usize);
        data
    };
    Link::read(&data).ok_or(E_FAIL)
}

/// Lo que abre un acceso directo que está en `file`: de las rutas que trae, la primera que
/// exista o, si no hay ninguna, la suya.
pub fn target(link: &Link, file: &[u16]) -> Vec<u16> {
    let own = execute::expanded(&link.path);
    if paths::exists(&own) {
        return own;
    }
    let near = (!link.relative.is_empty()).then(|| {
        let folder = &file[..paths::name_start(file)];
        paths::canonical(&[folder, &link.relative].concat())
    });
    let mut others = link.others.iter().cloned().chain(near);
    others.find(|path| paths::exists(path)).unwrap_or(own)
}

/// Lo guarda. Si no dice cómo se llega desde su carpeta, se calcula.
pub fn save(link: &Link, path: &[u16]) -> Result<(), i32> {
    const WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    const NORMAL: u32 = 0x80;
    let whole = execute::expanded(&link.path);
    let found = find(&whole);
    let seen = found.map_or(Seen::default(), |found| {
        let time = |at: usize| found.times[at] as u64 | (found.times[at + 1] as u64) << 32;
        Seen {
            attributes: found.attributes,
            times: [time(0), time(2), time(4)],
            // La mitad baja, que va detrás.
            size: found.size[1],
        }
    });
    let mut link = link.clone();
    if link.relative.is_empty() {
        link.relative = relative_to(&whole, &path[..paths::name_start(path)]);
    }
    let data = link.write(&whole, seen);
    let path = terminated(path);
    // SAFETY: el texto acaba en nulo y se dice cuánto mide `data`.
    unsafe {
        let file = CreateFileW(path.as_ptr(), WRITE, 0, 0, CREATE_ALWAYS, NORMAL, 0);
        if file == u64::MAX {
            return Err(last_error());
        }
        let mut written = 0;
        let done = WriteFile(file, data.as_ptr(), data.len() as u32, &mut written, 0);
        let status = last_error();
        CloseHandle(file);
        if done == 0 { Err(status) } else { Ok(()) }
    }
}

/// La ruta desde una carpeta, si están en el mismo disco.
fn relative_to(path: &[u16], folder: &[u16]) -> Vec<u16> {
    let split = |path: &[u16]| -> Vec<Vec<u16>> {
        let parts = path.split(|&unit| unit == BACKSLASH);
        let parts = parts.filter(|part| !part.is_empty());
        parts.map(<[u16]>::to_vec).collect()
    };
    let (path, folder) = (split(path), split(folder));
    let pairs = path.iter().zip(&folder);
    let shared = pairs.take_while(|(one, two)| same(one, two)).count();
    if shared == 0 {
        return Vec::new();
    }
    let mut parts = alloc::vec![wide(".."); folder.len() - shared];
    if parts.is_empty() {
        parts.push(wide("."));
    }
    parts.extend_from_slice(&path[shared..]);
    parts.join(&BACKSLASH)
}
