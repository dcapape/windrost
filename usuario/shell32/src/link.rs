//! Accesos directos (`.lnk`): qué abren, con qué argumentos y en qué carpeta. El formato es
//! el que documenta Microsoft en [MS-SHLLINK], y el de los nombres de sus listas, el que
//! escribe el explorador. Los objetos con los que los usan los programas están en
//! `shortcut.rs`.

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
    fn GetLastError() -> u32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn ReadFile(file: u64, target: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
}

#[derive(Clone, Default)]
pub struct Link {
    pub target: Vec<u16>,
    pub arguments: Vec<u16>,
    /// Al abrirlo, sin variables; al leerlo, como está escrita.
    pub folder: Vec<u16>,
    /// Cómo mostrar la ventana, como en `ShowWindow`.
    pub show: i32,
    /// La ruta con variables, como `%windir%`, si las tiene.
    pub variables: Vec<u16>,
    pub description: Vec<u16>,
    /// La lista del explorador de lo que no está en el disco, tal como venía.
    pub list: Vec<u8>,
    pub relative: Vec<u16>,
    pub icon: Vec<u16>,
    pub icon_index: i32,
    pub hot_key: u16,
    /// Las opciones que no dicen qué partes hay, como ejecutar como administrador.
    pub options: u32,
    /// Los bloques del final, menos el de las variables.
    pub blocks: Vec<Vec<u8>>,
}

const HEADER: usize = 0x4C;
const HAS_LIST: u32 = 1;
const HAS_INFORMATION: u32 = 2;
const HAS_NAME: u32 = 4;
const HAS_RELATIVE: u32 = 8;
const HAS_FOLDER: u32 = 0x10;
const HAS_ARGUMENTS: u32 = 0x20;
const HAS_ICON: u32 = 0x40;
const UNICODE: u32 = 0x80;
const HAS_VARIABLES: u32 = 0x200;
/// Las que dicen qué partes hay: se calculan al guardar.
pub const PARTS: u32 = 0xFF | HAS_VARIABLES;
/// La ruta con variables va en un bloque del final.
const VARIABLES: u32 = 0xA000_0001;
const NARROW_ROOM: usize = 260;
const VARIABLES_PATH: usize = 8 + NARROW_ROOM;
const VARIABLES_SIZE: usize = VARIABLES_PATH + 2 * NARROW_ROOM;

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
    let mut rest = Reader(data);
    let header = rest.take(HEADER)?;
    if long(header, 0)? as usize != HEADER {
        return None;
    }
    let (flags, show) = (long(header, 0x14)?, long(header, 0x3C)? as i32);
    let has = |flag: u32| flags & flag != 0;
    let mut paths: Vec<Vec<u16>> = Vec::new();
    let mut list = Vec::new();
    if has(HAS_LIST) {
        let size = short(rest.take(2)?, 0)? as usize;
        let whole = rest.take(size)?;
        match path_of_list(whole) {
            Some(path) => paths.push(path),
            None => list = whole.to_vec(),
        }
    }
    if has(HAS_INFORMATION) {
        let size = long(rest.0, 0)? as usize;
        paths.extend(path_of_information(rest.take(size)?));
    }
    let mut text = |flag: u32| match has(flag) {
        true => rest.text(has(UNICODE)).map(Some),
        false => Some(None),
    };
    let description = text(HAS_NAME)?.unwrap_or_default();
    let relative = text(HAS_RELATIVE)?.unwrap_or_default();
    if !relative.is_empty() {
        let whole = [folder, &[BACKSLASH], &relative].concat();
        paths.push(paths::canonical(&whole));
    }
    let start = text(HAS_FOLDER)?.unwrap_or_default();
    let arguments = text(HAS_ARGUMENTS)?.unwrap_or_default();
    let icon = text(HAS_ICON)?.unwrap_or_default();
    let mut variables = Vec::new();
    let mut blocks = Vec::new();
    while let Some(size @ 8..) = long(rest.0, 0) {
        let Some(block) = rest.take(size as usize) else {
            break;
        };
        if long(block, 4) == Some(VARIABLES)
            && let Some(path) = wide_at(block, VARIABLES_PATH)
        {
            paths.push(crate::execute::expanded(&path));
            variables = path;
        } else {
            blocks.push(block.to_vec());
        }
    }
    // Si no existe ninguna, el error que se da es el de la primera.
    let found = paths.iter().position(|path| exists(path)).unwrap_or(0);
    let target = paths.into_iter().nth(found).unwrap_or_default();
    Some(Link {
        target,
        arguments,
        folder: start,
        show,
        variables,
        description,
        list,
        relative,
        icon,
        icon_index: long(header, 0x38)? as i32,
        hot_key: short(header, 0x40)?,
        options: flags & !PARTS,
        blocks,
    })
}

/// Un archivo de acceso directo.
pub fn load(path: &[u16]) -> Result<Link, i32> {
    const NOT_FOUND: i32 = 0x8007_0002_u32 as i32;
    let folder = &path[..paths::name_start(path).saturating_sub(1)];
    let data = read(path).ok_or(NOT_FOUND)?;
    parse(&data, folder).ok_or(crate::E_FAIL)
}

/// Lo que se guarda en el archivo. `folder` es la carpeta en la que va a estar.
pub fn written(link: &Link, folder: &[u16]) -> Vec<u8> {
    let relative = match link.relative.is_empty() {
        true => relative_to(&link.target, folder),
        false => link.relative.clone(),
    };
    let mut flags = link.options | UNICODE;
    let has_list = link.target.is_empty() && !link.list.is_empty();
    for (flag, is_there) in [
        (HAS_LIST, has_list),
        (HAS_INFORMATION, !link.target.is_empty()),
        (HAS_NAME, !link.description.is_empty()),
        (HAS_RELATIVE, !relative.is_empty()),
        (HAS_FOLDER, !link.folder.is_empty()),
        (HAS_ARGUMENTS, !link.arguments.is_empty()),
        (HAS_ICON, !link.icon.is_empty()),
        (HAS_VARIABLES, !link.variables.is_empty()),
    ] {
        if is_there {
            flags |= flag;
        }
    }
    // `CLSID_ShellLink`.
    const CLASS: [u8; 16] = [
        0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
    ];
    let about = crate::items::about(&link.target);
    let mut data = Vec::new();
    data.extend((HEADER as u32).to_le_bytes());
    data.extend(CLASS);
    data.extend(flags.to_le_bytes());
    data.extend(about.0.to_le_bytes());
    data.extend(about.1.iter().flat_map(|part| part.to_le_bytes()));
    data.extend(about.2.to_le_bytes());
    data.extend(link.icon_index.to_le_bytes());
    // Solo valen normal, maximizada y minimizada.
    let show: u32 = match link.show {
        3 => 3,
        2 | 6 | 7 => 7,
        _ => 1,
    };
    data.extend(show.to_le_bytes());
    data.extend(link.hot_key.to_le_bytes());
    data.resize(HEADER, 0);
    if has_list {
        data.extend((link.list.len() as u16).to_le_bytes());
        data.extend(&link.list);
    }
    if !link.target.is_empty() {
        add_information(&mut data, &link.target);
    }
    let texts = [
        &link.description,
        &relative,
        &link.folder,
        &link.arguments,
        &link.icon,
    ];
    for text in texts.into_iter().filter(|text| !text.is_empty()) {
        let text = &text[..text.len().min(u16::MAX as usize)];
        data.extend((text.len() as u16).to_le_bytes());
        data.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
    }
    if !link.variables.is_empty() {
        let start = data.len();
        data.extend((VARIABLES_SIZE as u32).to_le_bytes());
        data.extend(VARIABLES.to_le_bytes());
        let kept = &link.variables[..link.variables.len().min(NARROW_ROOM - 1)];
        data.extend(narrow(kept));
        data.resize(start + VARIABLES_PATH, 0);
        data.extend(kept.iter().flat_map(|unit| unit.to_le_bytes()));
        data.resize(start + VARIABLES_SIZE, 0);
    }
    link.blocks.iter().for_each(|block| data.extend(block));
    data.extend([0; 4]);
    data
}

/// Un byte por letra: las que no son de las corrientes quedan como una pregunta.
fn narrow(text: &[u16]) -> impl Iterator<Item = u8> + '_ {
    let one = |&unit: &u16| u8::try_from(unit).ok().filter(u8::is_ascii);
    text.iter().map(move |unit| one(unit).unwrap_or(b'?'))
}

/// La descripción del disco, con la ruta entera.
fn add_information(data: &mut Vec<u8>, path: &[u16]) {
    const START: usize = 0x24;
    const HAS_LOCAL_PATH: u32 = 1;
    const FIXED: u32 = 3;
    // El disco: su tamaño, su tipo, su número y dónde va su nombre, que está vacío.
    let mut disk = Vec::new();
    for number in [0x11, FIXED, 0, 0x10] {
        disk.extend(number.to_le_bytes());
    }
    disk.push(0);
    let base = START + disk.len();
    let suffix = base + path.len() + 1;
    let wide_base = (suffix + 1).next_multiple_of(2);
    let wide_suffix = wide_base + 2 * path.len() + 2;
    let size = wide_suffix + 2;
    let start = data.len();
    for number in [
        size,
        START,
        HAS_LOCAL_PATH as usize,
        START,
        base,
        0,
        suffix,
        wide_base,
        wide_suffix,
    ] {
        data.extend((number as u32).to_le_bytes());
    }
    data.extend(disk);
    data.extend(narrow(path));
    data.resize(start + wide_base, 0);
    data.extend(path.iter().flat_map(|unit| unit.to_le_bytes()));
    data.resize(start + size, 0);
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

/// Escribe el archivo entero.
pub fn store(path: &[u16], data: &[u8]) -> i32 {
    const WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    let path = terminated(path);
    // SAFETY: el texto acaba en nulo y se dice cuánto hay.
    unsafe {
        let file = CreateFileW(path.as_ptr(), WRITE, 0, 0, CREATE_ALWAYS, 0, 0);
        if file == u64::MAX {
            return (0x8007_0000 | GetLastError()) as i32;
        }
        let mut done = 0;
        let is_done = WriteFile(file, data.as_ptr(), data.len() as u32, &mut done, 0) != 0;
        let result = match is_done {
            true => crate::S_OK,
            false => (0x8007_0000 | GetLastError()) as i32,
        };
        CloseHandle(file);
        result
    }
}

/// Lo que abre un acceso directo, si el archivo lo es.
pub fn open(path: &[u16]) -> Option<Link> {
    let extension = &path[paths::extension_start(path)..];
    if !same(extension, &wide(".lnk")) {
        return None;
    }
    let folder = &path[..paths::name_start(path).saturating_sub(1)];
    let mut link = parse(&read(path)?, folder)?;
    link.folder = crate::execute::expanded(&link.folder);
    (!link.target.is_empty()).then_some(link)
}
