use crate::file::{Handle, Request, open};
use crate::native::NtQueryDirectoryFile;
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, error, fail, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{FileDirectoryInformation, IoStatus, Status, UnicodeString, file};
use core::mem;
use core::ptr;

const MAX_PATH: usize = 260;
const MAX_NAME: usize = 255;

/// `WIN32_FIND_DATA`; cambia el tipo de los caracteres.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FindData<T> {
    attributes: u32,
    // Las fechas y el tamaño van partidos en mitades de 32 bits.
    created: [u32; 2],
    accessed: [u32; 2],
    written: [u32; 2],
    size_high: u32,
    size_low: u32,
    reserved: [u32; 2],
    name: [T; MAX_PATH],
    short_name: [T; 14],
}

/// Respuesta de `NtQueryDirectoryFile`: la cabecera y el nombre.
#[repr(C)]
struct Answer {
    header: FileDirectoryInformation,
    name: [u16; MAX_NAME],
}

impl FindData<u16> {
    /// Como una entrada de las que da `GetFileInformationByHandleEx`. Entre el
    /// tamaño del nombre y el propio nombre hay `gap` bytes.
    pub fn to_entry(self, gap: usize) -> Vec<u8> {
        let time = |[low, high]: [u32; 2]| (high as u64) << 32 | low as u64;
        let size = (self.size_high as u64) << 32 | self.size_low as u64;
        let length = self.name.iter().position(|&c| c == 0).unwrap_or(0);
        let mut entry = alloc::vec![0; 8];
        for value in [
            time(self.created),
            time(self.accessed),
            time(self.written),
            time(self.written),
            size,
            size.next_multiple_of(512),
        ] {
            entry.extend(value.to_le_bytes());
        }
        entry.extend(self.attributes.to_le_bytes());
        entry.extend((length as u32 * 2).to_le_bytes());
        let rest = entry.len() + gap;
        // Donde iría el tamaño de los atributos extendidos.
        entry.extend(self.reserved[0].to_le_bytes());
        entry.resize(rest, 0);
        entry.extend(self.name[..length].iter().flat_map(|c| c.to_le_bytes()));
        entry
    }
}

fn halves(value: i64) -> [u32; 2] {
    [value as u32, (value >> 32) as u32]
}

/// Siguiente archivo de una carpeta abierta.
pub fn next(
    directory: u64,
    pattern: Option<&[u16]>,
    restart: bool,
) -> Result<FindData<u16>, Status> {
    let pattern = pattern.map(|text| UnicodeString {
        length: text.len() as u16 * 2,
        maximum_length: text.len() as u16 * 2,
        buffer: text.as_ptr().cast_mut(),
    });
    let mut io = IoStatus::default();
    let mut answer = Answer {
        header: FileDirectoryInformation::default(),
        name: [0; MAX_NAME],
    };
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe {
        NtQueryDirectoryFile(
            directory,
            0,
            0,
            0,
            &mut io,
            (&raw mut answer).cast(),
            size_of::<Answer>() as u32,
            file::DIRECTORY_INFORMATION,
            1,
            pattern.as_ref().map_or(ptr::null(), |p| p),
            restart as u8,
        )
    }
    .ok()?;
    let header = &answer.header;
    let mut data = FindData {
        attributes: header.attributes,
        created: halves(header.creation_time),
        accessed: halves(header.last_access_time),
        written: halves(header.last_write_time),
        size_high: (header.end_of_file >> 32) as u32,
        size_low: header.end_of_file as u32,
        reserved: [crate::link::tag(header.attributes), 0],
        name: [0; MAX_PATH],
        short_name: [0; 14],
    };
    let length = (header.name_length as usize / 2).min(MAX_NAME);
    data.name[..length].copy_from_slice(&answer.name[..length]);
    Ok(data)
}

fn to_ansi(data: &FindData<u16>) -> FindData<u8> {
    let length = data.name.iter().position(|&c| c == 0).unwrap_or(0);
    let text = String::from_utf16_lossy(&data.name[..length]);
    let mut name = [0; MAX_PATH];
    // Un nombre larguísimo con acentos puede no caber entero.
    let fits = text.len().min(MAX_PATH - 1);
    name[..fits].copy_from_slice(&text.as_bytes()[..fits]);
    FindData {
        attributes: data.attributes,
        created: data.created,
        accessed: data.accessed,
        written: data.written,
        size_high: data.size_high,
        size_low: data.size_low,
        reserved: data.reserved,
        name,
        short_name: [0; 14],
    }
}

/// Abre la carpeta y busca el primer archivo. Devuelve cero si ha fallado, tras
/// anotar el error.
unsafe fn first(path: *const u16) -> Option<(u64, FindData<u16>)> {
    let path = unsafe { wide(path) };
    let is_separator = |&c: &u16| c == b'\\' as u16 || c == b'/' as u16 || c == b':' as u16;
    let split = path.iter().rposition(is_separator).map_or(0, |i| i + 1);
    let (folder, pattern) = path.split_at(split);
    if pattern.is_empty() {
        fail(error::INVALID_PARAMETER);
        return None;
    }
    let all: Vec<u16> = "*.*".encode_utf16().collect();
    // Por tradición, «*.*» incluye también los nombres sin punto.
    let pattern = if pattern == all { &all[..1] } else { pattern };
    let mut folder = folder.to_vec();
    if folder.is_empty() {
        folder.push(b'.' as u16);
    }
    folder.push(0);

    let request = Request {
        access: file::READ_DATA,
        attributes: 0,
        share: file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE,
        disposition: file::OPEN,
        options: file::DIRECTORY_FILE,
    };
    let directory: Handle = match unsafe { open(folder.as_ptr(), &request) } {
        Ok((handle, _)) => handle,
        Err(Status::OBJECT_NAME_NOT_FOUND) => {
            fail(error::PATH_NOT_FOUND);
            return None;
        }
        Err(status) => {
            finish(Err(status));
            return None;
        }
    };
    match next(directory.0, Some(pattern), false) {
        Ok(data) => {
            let handle = directory.0;
            mem::forget(directory);
            Some((handle, data))
        }
        Err(status) => {
            finish(Err(status));
            None
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileW(path: *const u16, data: *mut FindData<u16>) -> u64 {
    match unsafe { first(path) } {
        Some((handle, found)) => {
            unsafe { *data = found };
            handle
        }
        None => INVALID_HANDLE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileA(path: *const u8, data: *mut FindData<u8>) -> u64 {
    match unsafe { first(pointer(&to_wide(path))) } {
        Some((handle, found)) => {
            unsafe { *data = to_ansi(&found) };
            handle
        }
        None => INVALID_HANDLE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNextFileW(handle: u64, data: *mut FindData<u16>) -> Bool {
    finish(next(handle, None, false).map(|found| unsafe { *data = found }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNextFileA(handle: u64, data: *mut FindData<u8>) -> Bool {
    finish(next(handle, None, false).map(|found| unsafe { *data = to_ansi(&found) }))
}

#[unsafe(no_mangle)]
pub extern "system" fn FindClose(handle: u64) -> Bool {
    if crate::file::CloseHandle(handle) == FALSE {
        return fail(error::INVALID_HANDLE);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileExW(
    path: *const u16,
    _level: u32,
    data: *mut FindData<u16>,
    _search: u32,
    _filter: u64,
    _flags: u32,
) -> u64 {
    unsafe { FindFirstFileW(path, data) }
}

/// Los flujos con nombre de un archivo. El disco de mi-os es FAT, que no los tiene, y
/// Windows lo dice con este error en uno igual.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstStreamW(
    path: *const u16,
    _level: u32,
    _data: u64,
    _flags: u32,
) -> u64 {
    // Si el archivo no existe, el error es ese.
    if unsafe { crate::file::GetFileAttributesW(path) } != u32::MAX {
        fail(error::INVALID_PARAMETER);
    }
    INVALID_HANDLE
}

/// Nunca se llega a encontrar el primero.
#[unsafe(no_mangle)]
pub extern "system" fn FindNextStreamW(_search: u64, _data: u64) -> Bool {
    fail(error::INVALID_HANDLE)
}
