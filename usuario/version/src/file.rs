//! Saca el recurso de versión de un programa o una DLL, de 32 o de 64 bits. Solo lee las
//! partes que hacen falta: hay archivos muy grandes.

use crate::error;
use alloc::vec::Vec;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: u64,
        disposition: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetLastError() -> u32;
    fn ReadFile(file: u64, target: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn SearchPathW(
        folders: *const u16,
        name: *const u16,
        extension: *const u16,
        size: u32,
        target: *mut u16,
        file_part: u64,
    ) -> u32;
    fn SetFilePointerEx(file: u64, distance: i64, position: u64, from: u32) -> i32;
}

struct File(u64);

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: es un archivo abierto por `open`.
        unsafe { CloseHandle(self.0) };
    }
}

impl File {
    /// Un nombre sin carpeta se busca donde buscaría una DLL el cargador.
    fn open(name: &[u16]) -> Result<Self, u32> {
        const GENERIC_READ: u32 = 0x8000_0000;
        const SHARE_ALL: u32 = 7;
        const OPEN_EXISTING: u32 = 3;
        if name.is_empty() {
            return Err(error::RESOURCE_DATA_NOT_FOUND);
        }
        let name: Vec<u16> = name.iter().copied().chain([0]).collect();
        // SAFETY: los textos acaban en nulo y `path` tiene el tamaño que se dice.
        unsafe {
            let search = |path: &mut [u16]| {
                let size = path.len() as u32;
                SearchPathW(
                    ptr::null(),
                    name.as_ptr(),
                    ptr::null(),
                    size,
                    path.as_mut_ptr(),
                    0,
                )
            };
            // Devuelve el tamaño que necesita, con el nulo.
            let mut path = alloc::vec![0; search(&mut []) as usize];
            if path.is_empty() || search(&mut path) == 0 {
                return Err(error::FILE_NOT_FOUND);
            }
            let file = CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                SHARE_ALL,
                0,
                OPEN_EXISTING,
                0,
                0,
            );
            match file {
                u64::MAX => Err(GetLastError()),
                file => Ok(Self(file)),
            }
        }
    }

    /// Lee hasta `size` bytes: menos, si se acaba el archivo.
    fn read(&self, at: u64, size: usize) -> Option<Vec<u8>> {
        let mut data = alloc::vec![0; size];
        let mut read = 0;
        // SAFETY: `data` tiene sitio para `size` bytes.
        unsafe {
            if SetFilePointerEx(self.0, at as i64, 0, 0) == 0
                || ReadFile(self.0, data.as_mut_ptr(), size as u32, &mut read, 0) == 0
            {
                return None;
            }
        }
        data.truncate(read as usize);
        Some(data)
    }
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// Lo que ocupa la descripción de una sección.
const SECTION: usize = 40;

/// Los recursos de un ejecutable.
struct Resources {
    file: File,
    sections: Vec<[u8; SECTION]>,
    /// Dirección del primer directorio, en la imagen, o cero si no hay recursos.
    root: u32,
}

impl Resources {
    fn new(file: File) -> Option<Self> {
        let start = file.read(0, 0x40)?;
        if !start.starts_with(b"MZ") {
            return None;
        }
        let header_at = u32_at(&start, 0x3C)? as u64;
        let header = file.read(header_at, 24 + 240)?;
        if !header.starts_with(b"PE\0\0") {
            return None;
        }
        // Los directorios de datos van detrás de campos que ocupan más en 64 bits.
        let directories = match u16_at(&header, 24)? {
            0x10B => 24 + 96,
            0x20B => 24 + 112,
            _ => return None,
        };
        const RESOURCES: usize = 2;
        let root = match u32_at(&header, directories - 4)? as usize {
            ..=RESOURCES => 0,
            _ => u32_at(&header, directories + RESOURCES * 8)?,
        };
        let sections = header_at + 24 + u16_at(&header, 20)? as u64;
        let sections = file.read(sections, u16_at(&header, 6)? as usize * SECTION)?;
        Some(Self {
            file,
            sections: sections.as_chunks().0.to_vec(),
            root,
        })
    }

    /// Lee a partir de una dirección de la imagen.
    fn read(&self, address: u32, size: usize) -> Option<Vec<u8>> {
        let at = self.sections.iter().find_map(|section| {
            let inside = address.checked_sub(u32_at(section, 12)?)?;
            let in_file = inside < u32_at(section, 16)?;
            in_file.then_some(u32_at(section, 20)? as u64 + inside as u64)
        })?;
        self.file.read(at, size)
    }

    /// Las entradas de un directorio: qué número tienen y a dónde llevan.
    fn entries(&self, directory: u32) -> Option<Vec<(u32, u32)>> {
        const HEADER: usize = 16;
        let address = self.root.checked_add(directory)?;
        let header = self.read(address, HEADER)?;
        let count = u16_at(&header, 12)? as usize + u16_at(&header, 14)? as usize;
        let entries = self.read(address + HEADER as u32, count * 8)?;
        let entries = entries.as_chunks::<8>().0.iter();
        entries
            .map(|entry| Some((u32_at(entry, 0)?, u32_at(entry, 4)?)))
            .collect()
    }

    fn version(&self) -> Option<Vec<u8>> {
        const VERSION: u32 = 16;
        const IS_DIRECTORY: u32 = 1 << 31;
        if self.root == 0 {
            return None;
        }
        let kinds = self.entries(0)?;
        let (_, names) = kinds.iter().find(|(kind, _)| *kind == VERSION)?;
        // Solo puede haber uno, con el número 1. Puede estar en varios idiomas, y vale el
        // primero.
        let (_, languages) = *self.entries(names & !IS_DIRECTORY)?.first()?;
        let (_, description) = *self.entries(languages & !IS_DIRECTORY)?.first()?;
        let description = self.read(self.root.checked_add(description)?, 8)?;
        // Dice lo que ocupa en 16 bits.
        let size = u32_at(&description, 4)?.min(u16::MAX as u32);
        let mut data = self.read(u32_at(&description, 0)?, size as usize)?;
        let length = u16_at(&data, 0)? as usize;
        if length > data.len() {
            return None;
        }
        data.truncate(length);
        // Detrás van la marca y los textos. Windows también lo redondea.
        let length = length.next_multiple_of(4);
        data.resize(length, 0);
        if let Ok(length) = u16::try_from(length) {
            data[..2].copy_from_slice(&length.to_le_bytes());
        }
        Some(data)
    }
}

/// El recurso de versión de un archivo, o el error de Windows que corresponda.
pub fn version(name: &[u16]) -> Result<Vec<u8>, u32> {
    let resources = Resources::new(File::open(name)?).ok_or(error::RESOURCE_DATA_NOT_FOUND)?;
    resources.version().ok_or(error::RESOURCE_TYPE_NOT_FOUND)
}
