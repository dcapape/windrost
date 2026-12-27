//! Accesos directos (`.lnk`): qué abren, con qué argumentos y en qué carpeta. El formato es
//! el que documenta Microsoft en [MS-SHLLINK], y el de los nombres de sus listas, el que
//! escribe el explorador.

use crate::paths;
use crate::text::*;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: u64,
        disposition: u32,
        attributes: u32,
        template: u64,
    ) -> u64;
    fn GetFileAttributesW(path: *const u16) -> u32;
    fn ReadFile(file: u64, target: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
}

pub struct Link {
    pub target: Vec<u16>,
    pub arguments: Vec<u16>,
    pub folder: Vec<u16>,
    /// Cómo mostrar la ventana, como en `ShowWindow`.
    pub show: i32,
}

/// Los datos que quedan por leer.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    /// Un texto con su longitud delante.
    fn text(&mut self, unicode: bool) -> Option<Vec<u16>> {
        let count = short(self.take(2)?, 0)? as usize;
        if unicode {
            return Some(units_of(self.take(count * 2)?));
        }
        Some(self.take(count)?.iter().map(|&c| c as u16).collect())
    }
}

fn short(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn long(data: &[u8], at: usize) -> Option<u32> {
    Some(short(data, at)? as u32 | (short(data, at + 2)? as u32) << 16)
}

fn units_of(data: &[u8]) -> Vec<u16> {
    let pairs = data.as_chunks().0.iter();
    pairs.map(|&pair| u16::from_le_bytes(pair)).collect()
}

/// Un texto que acaba en nulo, de los de un byte por letra.
fn narrow_at(data: &[u8], at: usize) -> Option<Vec<u16>> {
    let text = data.get(at..)?;
    let text = text.iter().take_while(|&&c| c != 0);
    Some(text.map(|&c| c as u16).collect())
}

fn wide_at(data: &[u8], at: usize) -> Option<Vec<u16>> {
    let mut text = units_of(data.get(at..)?);
    text.truncate(text.iter().position(|&c| c == 0)?);
    Some(text)
}

/// La ruta de una lista de identificadores del explorador: la unidad y cada nombre.
fn path_of_list(mut list: &[u8]) -> Option<Vec<u16>> {
    const KIND: u8 = 0x70;
    const DRIVE: u8 = 0x20;
    const ENTRY: u8 = 0x30;
    let mut path: Vec<u16> = Vec::new();
    loop {
        let size = short(list, 0)? as usize;
        if size < 3 {
            break;
        }
        let item = list.get(..size)?;
        list = &list[size..];
        match item[2] & KIND {
            DRIVE => path = narrow_at(item, 3)?,
            ENTRY if !path.is_empty() => {
                if path.last() != Some(&BACKSLASH) {
                    path.push(BACKSLASH);
                }
                path.extend(name_of_entry(item)?);
            }
            // «Este equipo» y otras carpetas que no son del disco.
            _ => {}
        }
    }
    (!path.is_empty()).then_some(path)
}

/// El nombre de un archivo o una carpeta. El entero va en un bloque del final, según su
/// versión; el de delante es el corto.
fn name_of_entry(item: &[u8]) -> Option<Vec<u16>> {
    const WIDE_NAME: u8 = 4;
    const NAME: usize = 14;
    const MARK: u32 = 0xBEEF_0004;
    if item[2] & WIDE_NAME != 0 {
        return wide_at(item, NAME);
    }
    let name = narrow_at(item, NAME)?;
    let block = item.get((NAME + name.len() + 1).next_multiple_of(2)..)?;
    let long_name = (long(block, 4) == Some(MARK)).then(|| {
        let at = match short(block, 2)? {
            ..3 => return None,
            3..7 => 20,
            7 => 38,
            8 => 42,
            _ => 46,
        };
        wide_at(block, at)
    });
    long_name
        .flatten()
        .filter(|name| !name.is_empty())
        .or(Some(name))
}

/// La ruta que guarda la descripción del disco en el que estaba.
fn path_of_information(data: &[u8]) -> Option<Vec<u16>> {
    const HAS_LOCAL_PATH: u32 = 1;
    const WITH_WIDE_PATHS: u32 = 0x24;
    if long(data, 8)? & HAS_LOCAL_PATH == 0 {
        return None;
    }
    if long(data, 4)? >= WITH_WIDE_PATHS {
        let base = wide_at(data, long(data, 28)? as usize)?;
        let rest = wide_at(data, long(data, 32)? as usize)?;
        return Some([base, rest].concat());
    }
    let base = narrow_at(data, long(data, 16)? as usize)?;
    let rest = narrow_at(data, long(data, 24)? as usize)?;
    Some([base, rest].concat())
}

fn exists(path: &[u16]) -> bool {
    // SAFETY: el texto acaba en nulo.
    unsafe { GetFileAttributesW(terminated(path).as_ptr()) != u32::MAX }
}

/// Entiende un acceso directo que está en `folder`.
fn parse(data: &[u8], folder: &[u16]) -> Option<Link> {
    const HEADER: usize = 0x4C;
    const HAS_LIST: u32 = 1;
    const HAS_INFORMATION: u32 = 2;
    const HAS_NAME: u32 = 4;
    const HAS_RELATIVE: u32 = 8;
    const HAS_FOLDER: u32 = 0x10;
    const HAS_ARGUMENTS: u32 = 0x20;
    const HAS_ICON: u32 = 0x40;
    const UNICODE: u32 = 0x80;
    /// La ruta con variables, como `%windir%`, va en un bloque del final.
    const VARIABLES: u32 = 0xA000_0001;
    const VARIABLES_PATH: usize = 8 + 260;
    let mut rest = Reader(data);
    let header = rest.take(HEADER)?;
    if long(header, 0)? as usize != HEADER {
        return None;
    }
    let (flags, show) = (long(header, 0x14)?, long(header, 0x3C)? as i32);
    let has = |flag: u32| flags & flag != 0;
    let mut paths: Vec<Vec<u16>> = Vec::new();
    if has(HAS_LIST) {
        let size = short(rest.take(2)?, 0)? as usize;
        paths.extend(path_of_list(rest.take(size)?));
    }
    if has(HAS_INFORMATION) {
        let size = long(rest.0, 0)? as usize;
        paths.extend(path_of_information(rest.take(size)?));
    }
    let mut text = |flag: u32| match has(flag) {
        true => rest.text(has(UNICODE)).map(Some),
        false => Some(None),
    };
    text(HAS_NAME)?;
    if let Some(relative) = text(HAS_RELATIVE)? {
        let whole = [folder, &[BACKSLASH], &relative].concat();
        paths.push(paths::canonical(&whole));
    }
    let start = text(HAS_FOLDER)?.unwrap_or_default();
    let arguments = text(HAS_ARGUMENTS)?.unwrap_or_default();
    text(HAS_ICON)?;
    while let Some(size @ 8..) = long(rest.0, 0) {
        let Some(block) = rest.take(size as usize) else {
            break;
        };
        if long(block, 4) == Some(VARIABLES)
            && let Some(path) = wide_at(block, VARIABLES_PATH)
        {
            paths.push(crate::execute::expanded(&path));
        }
    }
    // Si no existe ninguna, el error que se da es el de la primera.
    let found = paths.iter().position(|path| exists(path)).unwrap_or(0);
    let target = paths.into_iter().nth(found)?;
    Some(Link {
        target,
        arguments,
        folder: crate::execute::expanded(&start),
        show,
    })
}

fn read(path: &[u16]) -> Option<Vec<u8>> {
    const READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const MAXIMUM: usize = 1 << 20;
    let path = terminated(path);
    // SAFETY: el texto acaba en nulo y se dice cuánto cabe.
    unsafe {
        let file = CreateFileW(path.as_ptr(), READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return None;
        }
        let mut data = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let mut read = 0;
            let size = chunk.len() as u32;
            let done = ReadFile(file, chunk.as_mut_ptr(), size, &mut read, 0) != 0;
            if !done || read == 0 || data.len() > MAXIMUM {
                break;
            }
            data.extend(&chunk[..read as usize]);
        }
        CloseHandle(file);
        Some(data)
    }
}

/// Lo que abre un acceso directo, si el archivo lo es.
pub fn open(path: &[u16]) -> Option<Link> {
    let extension = &path[paths::extension_start(path)..];
    if !same(extension, &wide(".lnk")) {
        return None;
    }
    let folder = &path[..paths::name_start(path).saturating_sub(1)];
    parse(&read(path)?, folder)
}
