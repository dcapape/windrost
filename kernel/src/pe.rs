//! Cargador de ejecutables PE de 64 bits (`.exe` y `.dll`). El formato está
//! documentado en «PE Format», de Microsoft.
//!
//! El archivo puede venir dañado a propósito: todo se lee comprobando límites.
//!
//! De un ejecutable solo se leen del disco las partes que alguien toca, y todos los programas
//! que lo tengan a la vez usan la misma copia: lo que uno cambia lo recibe aparte (ver
//! `memory/user.rs`). Mientras tanto el archivo queda abierto.

use crate::fs::{self, OpenFile, OpenOptions};
use crate::memory::user::AddressSpace;
use crate::memory::{PAGE_SIZE, frames, phys_to_virt};
use crate::sync::Mutex;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::{Status, memory};
use core::ops::Range;
use core::sync::atomic::{AtomicU64, Ordering};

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
/// Los hay enormes, con todos sus datos dentro. Solo se lee lo que se toca.
const MAX_IMAGE_SIZE: usize = 1 << 30;
/// Lo que puede ocupar un programa de más respecto a su archivo. Sin este tope, uno
/// diminuto y dañado podría gastar toda la memoria.
const MAX_EXTRA_SIZE: usize = 64 << 20;

type Result<T = ()> = core::result::Result<T, Status>;
const INVALID: Status = Status::INVALID_IMAGE_FORMAT;

/// Páginas que se leen de una vez cuando hace falta una.
const CLUSTER: usize = 8;
/// Donde van las imágenes que no pueden estar en su dirección preferida. Cada una tiene un
/// sitio distinto, para que valga el mismo en todos los programas.
const SHARED_AREA: u64 = 0x7FF8_0000_0000;

struct Section {
    address: usize,
    size: usize,
    /// Dónde está en el archivo, y cuánto. Lo que falte queda a cero.
    offset: usize,
    copied: usize,
    protection: u32,
}

enum Source {
    File(OpenFile),
    Memory(Vec<u8>),
}

impl Source {
    fn read(&self, offset: usize, target: &mut [u8]) -> Result {
        match self {
            Self::File(file) if file.read(offset as u64, target)? == target.len() => {}
            Self::File(_) => return Err(Status::FILE_CORRUPT),
            Self::Memory(data) => target.copy_from_slice(&data[offset..offset + target.len()]),
        }
        Ok(())
    }
}

/// Los ejecutables del disco que hay en uso, con su ruta en mayúsculas.
static IMAGES: Mutex<Vec<(String, Weak<Image>)>> = Mutex::new(Vec::new());

/// Un ejecutable en uso.
pub struct Image {
    source: Mutex<Source>,
    headers: Vec<u8>,
    /// Bytes que ocupa en memoria, en páginas completas.
    size: usize,
    placements: Mutex<Vec<Weak<Placement>>>,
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
    /// Prepara un ejecutable del disco. Si ya lo usa alguien, es el mismo.
    pub fn open(file: &OpenFile) -> Result<Arc<Self>> {
        let path = file.path()?;
        let name = path.to_uppercase();
        let mut images = IMAGES.lock();
        images.retain(|(_, image)| image.strong_count() > 0);
        let known = images.iter().find(|(other, _)| *other == name);
        if let Some(image) = known.and_then(|(_, image)| image.upgrade()) {
            return Ok(image);
        }
        let size = file.entry()?.size as usize;
        let own = fs::open(&alloc::format!(r"\??\C:{path}"), &OpenOptions::read_only());
        let Ok((own, _)) = own else {
            // Alguien puede escribir en él: hay que quedarse con lo que tiene ahora.
            return Self::load(size, Source::Memory(whole(file, size)?)).map(Arc::new);
        };
        let image = Arc::new(Self::load(size, Source::File(own))?);
        images.push((name, Arc::downgrade(&image)));
        Ok(image)
    }

    /// Prepara un ejecutable que ya está en memoria.
    pub fn parse(file: &[u8]) -> Result<Arc<Self>> {
        Self::load(file.len(), Source::Memory(file.to_vec())).map(Arc::new)
    }

    fn load(file_size: usize, source: Source) -> Result<Self> {
        let mut file = alloc::vec![0; file_size.min(MAX_HEADERS_SIZE)];
        source.read(0, &mut file)?;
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

        let headers = file.get(..headers_size).ok_or(INVALID)?.to_vec();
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
            let protection = match (flags & SECTION_EXECUTE != 0, flags & SECTION_WRITE != 0) {
                (false, false) => memory::READ_ONLY,
                (false, true) => memory::READ_WRITE,
                (true, false) => memory::EXECUTE_READ,
                (true, true) => memory::EXECUTE_READ_WRITE,
            };
            sections.push(Section {
                address,
                size: section_size,
                offset: raw_offset,
                copied,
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
            source: Mutex::new(source),
            headers,
            size: size.next_multiple_of(PAGE_SIZE as usize),
            placements: Mutex::new(Vec::new()),
            preferred_base,
            base_field,
            entry,
            stack_size: u64_at(file, optional + 72)?,
            subsystem: u16_at(file, optional + 68)?,
            relocations,
            sections,
        })
    }

    /// Copia una parte de la imagen tal como está en el archivo.
    fn copy(&self, start: usize, target: &mut [u8]) -> Result {
        target.fill(0);
        let end = start + target.len();
        let common = |from: usize, length: usize| from.max(start)..(from + length).min(end);
        let headers = common(0, self.headers.len());
        if !headers.is_empty() {
            target[headers.start - start..headers.end - start]
                .copy_from_slice(&self.headers[headers]);
        }
        for section in &self.sections {
            let part = common(section.address, section.copied);
            if !part.is_empty() {
                let offset = section.offset + part.start - section.address;
                let target = &mut target[part.start - start..part.end - start];
                self.source.lock().read(offset, target)?;
            }
        }
        Ok(())
    }

    /// Posición, dentro de la imagen, de una función exportada.
    pub fn find_export(&self, name: &str) -> Result<u64> {
        let optional = self.base_field - 24;
        let table = u32_at(&self.headers, optional + 112)? as usize;
        let size = u32_at(&self.headers, optional + 116)? as usize;
        require(table.checked_add(size).is_some_and(|end| end <= self.size))?;
        // Las listas y los nombres están todos dentro de la tabla.
        let mut data = alloc::vec![0; size];
        self.copy(table, &mut data)?;
        let list = |at: usize| -> Result<usize> {
            let address = u32_at(&data, at)? as usize;
            address.checked_sub(table).ok_or(INVALID)
        };
        let (functions, names, ordinals) = (list(28)?, list(32)?, list(36)?);
        for index in 0..u32_at(&data, 24)? as usize {
            let rest = data.get(list(names + index * 4)?..).ok_or(INVALID)?;
            if rest
                .strip_prefix(name.as_bytes())
                .is_some_and(|r| r.first() == Some(&0))
            {
                let ordinal = u16_at(&data, ordinals + index * 2)? as usize;
                return Ok(u32_at(&data, functions + ordinal * 4)? as u64);
            }
        }
        Err(Status::ENTRYPOINT_NOT_FOUND)
    }

    /// Pone la imagen donde ya la tenga otro programa, en su dirección preferida o, si
    /// están ocupadas, en otra.
    pub fn map(self: &Arc<Self>, space: &mut AddressSpace) -> Result<Mapped> {
        let size = self.size as u64;
        let mut placements = self.placements.lock();
        placements.retain(|placement| placement.strong_count() > 0);
        let mut used = placements.iter().filter_map(Weak::upgrade);
        let used = used.find(|placement| space.reserve(Some(placement.base), size).is_ok());
        let placement = match used {
            Some(placement) => placement,
            None => {
                let base = match space.reserve(Some(self.preferred_base), size) {
                    Ok((base, _)) => base,
                    Err(_) if self.relocations.is_some() => reserve_shared(space, size)?,
                    Err(error) => return Err(error),
                };
                let new = Placement::new(self, base).map(Arc::new);
                let new = new.inspect_err(|_| {
                    // La reserva es de aquí mismo: liberarla no puede fallar.
                    let _ = space.release(base);
                })?;
                placements.push(Arc::downgrade(&new));
                new
            }
        };
        drop(placements);
        let base = placement.base;
        space.describe(base, memory::IMAGE, memory::EXECUTE_WRITE_COPY);
        space.attach(base, placement).inspect_err(|_| {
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
            relocated: base != self.preferred_base,
        })
    }
}

/// El archivo entero, para dejar de depender de él.
fn whole(file: &OpenFile, size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size)
        .map_err(|_| Status::NO_MEMORY)?;
    data.resize(size, 0);
    require(file.read(0, &mut data)? == size)?;
    Ok(data)
}

/// Suelta los archivos de los ejecutables en uso que sean esa ruta, sin la unidad, o estén
/// dentro de ella, porque alguien los va a borrar, mover o cambiar. Los programas en marcha
/// siguen con lo que tenían.
pub fn detach(path: &str) {
    let path = path.trim_end_matches('\\').to_uppercase();
    let mut images = IMAGES.lock();
    images.retain(|(name, image)| {
        let inside = name
            .strip_prefix(&path)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'));
        if !inside {
            return true;
        }
        let Some(image) = image.upgrade() else {
            return false;
        };
        let mut source = image.source.lock();
        if let Source::File(file) = &*source {
            let data = file.entry().and_then(|e| whole(file, e.size as usize));
            // Si no cabe, sigue abierto, y quien quería cambiarlo no podrá.
            let Ok(data) = data else { return true };
            *source = Source::Memory(data);
        }
        false
    });
}

fn reserve_shared(space: &mut AddressSpace, size: u64) -> Result<u64> {
    const GAP: u64 = 0x1_0000;
    static NEXT: AtomicU64 = AtomicU64::new(SHARED_AREA);
    let base = NEXT.fetch_add(size.next_multiple_of(GAP) + GAP, Ordering::Relaxed);
    // Si se han acabado, en cualquier otro sitio.
    let place = space.reserve(Some(base), size);
    Ok(place.or_else(|_| space.reserve(None, size))?.0)
}

/// Una imagen en una dirección, con las páginas que alguien ha usado ya.
pub struct Placement {
    image: Arc<Image>,
    base: u64,
    /// La tabla de reubicaciones y, de cada página que las tenga, dónde empiezan. Vacías
    /// en su dirección preferida.
    relocations: Vec<u8>,
    blocks: Vec<(u32, u32)>,
    /// El número del marco de cada página, o cero si aún no está.
    frames: Mutex<Vec<u32>>,
}

impl Placement {
    fn new(image: &Arc<Image>, base: u64) -> Result<Self> {
        let (mut relocations, mut blocks) = (Vec::new(), Vec::new());
        if base != image.preferred_base {
            let (start, length) = image.relocations.ok_or(Status::CONFLICTING_ADDRESSES)?;
            relocations.resize(length, 0);
            image.copy(start, &mut relocations)?;
            let mut at = 0;
            // Bloques de una página: dirección, tamaño y una lista de posiciones.
            while at + 8 <= length {
                let page = u32_at(&relocations, at)?;
                let block = u32_at(&relocations, at + 4)? as usize;
                require(block >= 8 && at + block <= length)?;
                for entry in (at + 8..at + block - 1).step_by(2) {
                    let kind = u16_at(&relocations, entry)? >> 12;
                    require(matches!(kind, RELOCATION_PADDING | RELOCATION_64_BITS))?;
                }
                blocks.push((page, at as u32));
                at += block;
            }
            blocks.sort_unstable();
        }
        Ok(Self {
            image: image.clone(),
            base,
            relocations,
            blocks,
            frames: Mutex::new(alloc::vec![0; image.size / PAGE_SIZE as usize]),
        })
    }

    /// Cada trozo de la imagen con su protección. Los de después mandan sobre los de antes.
    pub fn parts(&self) -> impl Iterator<Item = (Range<u64>, u32)> {
        // Lo que no pertenece a ninguna sección (las cabeceras) es de solo lectura.
        let all = (0, self.image.size, memory::READ_ONLY);
        let sections = self.image.sections.iter();
        let sections = sections.map(|s| (s.address, s.size, s.protection));
        core::iter::once(all)
            .chain(sections)
            .map(|(address, size, protection)| {
                let start = self.base + address as u64;
                (start..start + size as u64, protection)
            })
    }

    /// Si una página empieza llena de ceros, y no hay nada que compartir.
    pub fn is_blank(&self, address: u64) -> bool {
        let start = (address - self.base) as usize;
        let end = start + PAGE_SIZE as usize;
        let mut sections = self.image.sections.iter();
        start >= self.image.headers.len()
            && !sections.any(|s| s.address < end && s.address + s.copied > start)
    }

    /// El marco de una página, que es de todos: no se puede escribir en él.
    pub fn frame(&self, address: u64) -> Result<u64> {
        let index = ((address - self.base) / PAGE_SIZE) as usize;
        let mut frames = self.frames.lock();
        if frames[index] == 0 {
            self.load(index, &mut frames)?;
        }
        Ok(frames[index] as u64 * PAGE_SIZE)
    }

    /// Lee una página y las que tiene alrededor.
    fn load(&self, index: usize, frames: &mut [u32]) -> Result {
        const PAGE: usize = PAGE_SIZE as usize;
        /// Una dirección que haya que corregir puede estar entre dos páginas.
        const MARGIN: usize = 8;
        let first = index / CLUSTER * CLUSTER;
        let last = (first + CLUSTER).min(frames.len());
        let start = (first * PAGE).saturating_sub(MARGIN);
        let end = (last * PAGE + MARGIN).min(self.image.size);
        let mut data = alloc::vec![0; end - start];
        self.image.copy(start, &mut data)?;
        self.relocate(start, &mut data);
        for page in first..last {
            let address = self.base + (page * PAGE) as u64;
            if frames[page] != 0 || page != index && self.is_blank(address) {
                continue;
            }
            let frame = match frames::allocate_spare() {
                Ok(frame) => frame,
                // Las demás solo eran por adelantar.
                Err(_) if page != index => continue,
                Err(_) => return Err(Status::NO_MEMORY),
            };
            let source = &data[page * PAGE - start..][..PAGE];
            // SAFETY: el marco es nuevo, y `source` mide una página.
            unsafe { phys_to_virt::<u8>(frame).copy_from_nonoverlapping(source.as_ptr(), PAGE) };
            frames[page] = (frame / PAGE_SIZE) as u32;
        }
        Ok(())
    }

    /// Corrige las direcciones absolutas de una parte de la imagen.
    fn relocate(&self, start: usize, data: &mut [u8]) {
        let delta = self.base.wrapping_sub(self.image.preferred_base);
        if delta == 0 {
            return;
        }
        let end = start + data.len();
        let mut change = |target: usize, new: &dyn Fn(u64) -> u64| {
            if let Some(offset) = target.checked_sub(start)
                && let Some(field) = data.get_mut(offset..offset + 8)
            {
                let old = u64::from_le_bytes(field.try_into().expect("mide 8"));
                field.copy_from_slice(&new(old).to_le_bytes());
            }
        };
        let page_of = |block: &(u32, u32)| block.0 as usize;
        let from = self
            .blocks
            .partition_point(|block| page_of(block) + (PAGE_SIZE as usize) <= start);
        let near = self.blocks[from..].iter();
        for &(page, at) in near.take_while(|block| page_of(block) < end) {
            let at = at as usize;
            let field = |at: usize| u32_at(&self.relocations, at).expect("ya se ha comprobado");
            let size = field(at + 4) as usize;
            for entry in self.relocations[at + 8..at + size].as_chunks::<2>().0 {
                let value = u16::from_le_bytes(*entry);
                if value >> 12 == RELOCATION_64_BITS {
                    let target = page as usize + (value & 0xFFF) as usize;
                    change(target, &|old| old.wrapping_add(delta));
                }
            }
        }
        change(self.image.base_field, &|_| self.base);
    }
}

impl Drop for Placement {
    fn drop(&mut self) {
        for &frame in self.frames.lock().iter().filter(|&&frame| frame != 0) {
            // SAFETY: cada programa que la usaba tenía un `Arc`, y lo ha soltado después de
            // quitarla de sus tablas.
            unsafe { frames::free(frame as u64 * PAGE_SIZE) };
        }
    }
}
