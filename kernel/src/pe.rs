//! Cargador de ejecutables PE de 64 bits (`.exe` y `.dll`). El formato está
//! documentado en «PE Format», de Microsoft.
//!
//! El archivo puede venir dañado a propósito: todo se lee comprobando límites.

use crate::fs::OpenFile;
use crate::memory::PAGE_SIZE;
use crate::memory::user::AddressSpace;
use alloc::vec::Vec;
use comun::nt::{Status, memory};

const MACHINE_AMD64: u16 = 0x8664;
const OPTIONAL_MAGIC_64: u16 = 0x20B;
const RELOCATIONS_STRIPPED: u16 = 0x0001;
const EXECUTABLE_IMAGE: u16 = 0x0002;

const SECTION_EXECUTE: u32 = 0x2000_0000;
const SECTION_WRITE: u32 = 0x8000_0000;

const DIRECTORY_RELOCATIONS: usize = 5;
const RELOCATION_PADDING: u16 = 0;
const RELOCATION_64_BITS: u16 = 10;

/// Donde deben caber las cabeceras, que en un programa normal no llegan a 4 KB.
const MAX_HEADERS_SIZE: usize = 64 << 10;
const MAX_IMAGE_SIZE: usize = 256 << 20;
/// Lo que puede ocupar un programa de más respecto a su archivo. Sin este tope, uno
/// diminuto y dañado podría gastar toda la memoria.
const MAX_EXTRA_SIZE: usize = 64 << 20;

type Result<T = ()> = core::result::Result<T, Status>;
const INVALID: Status = Status::INVALID_IMAGE_FORMAT;

struct Section {
    address: usize,
    size: usize,
    protection: u32,
}

/// Imagen tal como debe quedar en memoria.
pub struct Image {
    memory: Vec<u8>,
    preferred_base: u64,
    /// Posición del campo `ImageBase`, que se actualiza al reubicar.
    base_field: usize,
    /// Relativo al inicio de la imagen; cero si no tiene.
    entry: u64,
    pub stack_size: u64,
    pub subsystem: u16,
    /// Inicio y tamaño de las reubicaciones, si el archivo las conserva.
    relocations: Option<(usize, usize)>,
    sections: Vec<Section>,
}

pub struct Mapped {
    pub base: u64,
    /// Cero si no tiene punto de entrada.
    pub entry: u64,
    pub size: u64,
    /// No ha podido ir a su dirección preferida.
    pub relocated: bool,
}

fn bytes<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N]> {
    let end = offset.checked_add(N).ok_or(INVALID)?;
    let slice = data.get(offset..end).ok_or(INVALID)?;
    slice.try_into().map_err(|_| INVALID)
}

fn u16_at(data: &[u8], offset: usize) -> Result<u16> {
    bytes(data, offset).map(u16::from_le_bytes)
}

fn u32_at(data: &[u8], offset: usize) -> Result<u32> {
    bytes(data, offset).map(u32::from_le_bytes)
}

fn u64_at(data: &[u8], offset: usize) -> Result<u64> {
    bytes(data, offset).map(u64::from_le_bytes)
}

fn require(condition: bool) -> Result {
    if condition { Ok(()) } else { Err(INVALID) }
}

impl Image {
    /// Prepara un ejecutable del disco, sin tenerlo antes entero en memoria.
    pub fn open(file: &OpenFile) -> Result<Self> {
        let size = file.entry()?.size as usize;
        Self::load(size, |offset, target| {
            require(file.read(offset as u64, target)? == target.len())
        })
    }

    /// Prepara un ejecutable que ya está en memoria.
    pub fn parse(file: &[u8]) -> Result<Self> {
        Self::load(file.len(), |offset, target| {
            target.copy_from_slice(&file[offset..offset + target.len()]);
            Ok(())
        })
    }

    /// `read` lee del archivo, y solo se le pide lo que hay en él.
    fn load(file_size: usize, read: impl Fn(usize, &mut [u8]) -> Result) -> Result<Self> {
        let mut file = alloc::vec![0; file_size.min(MAX_HEADERS_SIZE)];
        read(0, &mut file)?;
        let file = &file[..];
        require(file.starts_with(b"MZ"))?;
        let header = u32_at(file, 0x3C)? as usize;
        require(bytes(file, header)? == *b"PE\0\0")?;
        let coff = header + 4;
        let characteristics = u16_at(file, coff + 18)?;
        require(u16_at(file, coff)? == MACHINE_AMD64)?;
        require(characteristics & EXECUTABLE_IMAGE != 0)?;

        let optional = coff + 20;
        require(u16_at(file, optional)? == OPTIONAL_MAGIC_64)?;
        let base_field = optional + 24;
        let preferred_base = u64_at(file, base_field)?;
        // Con secciones que no empiecen en una página no se podrían proteger.
        require(u32_at(file, optional + 32)? as u64 == PAGE_SIZE)?;
        require(preferred_base.is_multiple_of(0x1_0000))?;
        let size = u32_at(file, optional + 56)? as usize;
        let headers_size = u32_at(file, optional + 60)? as usize;
        let largest = MAX_IMAGE_SIZE.min(file_size + MAX_EXTRA_SIZE);
        require(size > 0 && size <= largest && headers_size <= size)?;
        let entry = u32_at(file, optional + 16)? as u64;
        require(entry < size as u64)?;

        let mut memory = Vec::new();
        memory
            .try_reserve_exact(size.next_multiple_of(PAGE_SIZE as usize))
            .map_err(|_| Status::NO_MEMORY)?;
        memory.resize(size.next_multiple_of(PAGE_SIZE as usize), 0);
        let headers = file.get(..headers_size).ok_or(INVALID)?;
        memory[..headers_size].copy_from_slice(headers);
        // Al reubicar hay que poder cambiar el campo dentro de la copia.
        require(base_field + 8 <= headers_size)?;

        let mut sections: Vec<Section> = Vec::new();
        let mut next_free = headers_size;
        let table = optional + u16_at(file, coff + 16)? as usize;
        for index in 0..u16_at(file, coff + 2)? as usize {
            let at = table + index * 40;
            let virtual_size = u32_at(file, at + 8)? as usize;
            let address = u32_at(file, at + 12)? as usize;
            let raw_size = u32_at(file, at + 16)? as usize;
            let raw_offset = u32_at(file, at + 20)? as usize;
            let flags = u32_at(file, at + 36)?;

            let section_size = if virtual_size == 0 {
                raw_size
            } else {
                virtual_size
            };
            let end = address.checked_add(section_size).ok_or(INVALID)?;
            // En orden y sin solaparse, como exige el formato.
            require(address.is_multiple_of(PAGE_SIZE as usize))?;
            require(address >= next_free && end <= size)?;
            next_free = end;
            if section_size == 0 {
                continue;
            }

            // Lo que falte en el archivo se queda a cero.
            let copied = raw_size.min(section_size);
            let source_end = raw_offset.checked_add(copied).ok_or(INVALID)?;
            require(source_end <= file_size)?;
            read(raw_offset, &mut memory[address..address + copied])?;

            let protection = match (flags & SECTION_EXECUTE != 0, flags & SECTION_WRITE != 0) {
                (false, false) => memory::READ_ONLY,
                (false, true) => memory::READ_WRITE,
                (true, false) => memory::EXECUTE_READ,
                (true, true) => memory::EXECUTE_READ_WRITE,
            };
            sections.push(Section {
                address,
                size: section_size,
                protection,
            });
        }

        let relocations = if characteristics & RELOCATIONS_STRIPPED != 0 {
            None
        } else if u32_at(file, optional + 108)? as usize > DIRECTORY_RELOCATIONS {
            let at = optional + 112 + 8 * DIRECTORY_RELOCATIONS;
            let (start, length) = (u32_at(file, at)? as usize, u32_at(file, at + 4)? as usize);
            require(start.checked_add(length).is_some_and(|end| end <= size))?;
            Some((start, length))
        } else {
            Some((0, 0))
        };

        Ok(Self {
            memory,
            preferred_base,
            base_field,
            entry,
            stack_size: u64_at(file, optional + 72)?,
            subsystem: u16_at(file, optional + 68)?,
            relocations,
            sections,
        })
    }

    /// Posición, dentro de la imagen, de una función exportada.
    pub fn find_export(&self, name: &str) -> Result<u64> {
        let data = &self.memory;
        let optional = self.base_field - 24;
        let table = u32_at(data, optional + 112)? as usize;
        let (functions, names, ordinals) = (
            u32_at(data, table + 28)? as usize,
            u32_at(data, table + 32)? as usize,
            u32_at(data, table + 36)? as usize,
        );
        for index in 0..u32_at(data, table + 24)? as usize {
            let at = u32_at(data, names + index * 4)? as usize;
            let rest = data.get(at..).ok_or(INVALID)?;
            if rest
                .strip_prefix(name.as_bytes())
                .is_some_and(|r| r.first() == Some(&0))
            {
                let ordinal = u16_at(data, ordinals + index * 2)? as usize;
                return Ok(u32_at(data, functions + ordinal * 4)? as u64);
            }
        }
        Err(Status::ENTRYPOINT_NOT_FOUND)
    }

    /// Pone la imagen en su dirección preferida o, si está ocupada, en otra.
    pub fn map(&self, space: &mut AddressSpace) -> Result<Mapped> {
        let size = self.memory.len() as u64;
        let (base, relocated) = match space.reserve(Some(self.preferred_base), size) {
            Ok((base, _)) => (base, false),
            Err(_) if self.relocations.is_some() => (space.reserve(None, size)?.0, true),
            Err(error) => return Err(error),
        };
        space.describe(base, memory::IMAGE, memory::EXECUTE_WRITE_COPY);
        self.place(space, base).inspect_err(|_| {
            // La reserva es de aquí mismo: liberarla no puede fallar.
            let _ = space.release(base);
        })?;
        Ok(Mapped {
            base,
            entry: if self.entry == 0 {
                0
            } else {
                base + self.entry
            },
            size,
            relocated,
        })
    }

    fn place(&self, space: &mut AddressSpace, base: u64) -> Result {
        // Lo que no pertenece a ninguna sección (las cabeceras) es de solo lectura.
        space.commit(base, self.memory.len() as u64, memory::READ_ONLY)?;
        for section in &self.sections {
            let address = base + section.address as u64;
            space.protect(address, section.size as u64, section.protection)?;
        }
        space.initialize(base, &self.memory)?;
        if base != self.preferred_base {
            self.relocate(space, base)?;
            space.initialize(base + self.base_field as u64, &base.to_le_bytes())?;
        }
        Ok(())
    }

    /// Corrige todas las direcciones absolutas de la imagen, ya colocada en `base`. Se hace
    /// allí para no gastar otra copia: hay DLL de 60 MB.
    fn relocate(&self, space: &AddressSpace, base: u64) -> Result {
        let delta = base.wrapping_sub(self.preferred_base);
        let (start, length) = self.relocations.ok_or(Status::CONFLICTING_ADDRESSES)?;
        let mut at = start;
        // Bloques de una página: dirección, tamaño y una lista de posiciones.
        while at + 8 <= start + length {
            let page = u32_at(&self.memory, at)? as usize;
            let block = u32_at(&self.memory, at + 4)? as usize;
            require(block >= 8 && at + block <= start + length)?;
            for entry in (at + 8..at + block - 1).step_by(2) {
                let value = u16_at(&self.memory, entry)?;
                let target = page + (value & 0xFFF) as usize;
                match value >> 12 {
                    RELOCATION_PADDING => {}
                    RELOCATION_64_BITS => {
                        let new = u64_at(&self.memory, target)?.wrapping_add(delta);
                        space.initialize(base + target as u64, &new.to_le_bytes())?;
                    }
                    _ => return Err(INVALID),
                }
            }
            at += block;
        }
        Ok(())
    }
}
