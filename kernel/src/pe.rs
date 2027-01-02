//! Loader of 64-bit PE executables (`.exe` and `.dll`). The format is documented in "PE Format", by
//! Microsoft.
//!
//! The file may be damaged on purpose: everything is read checking bounds.
//!
//! Only the parts of an executable that someone touches are read from disk, and all the programs
//! that have it at the same time use the same copy: what one changes it gets separately (see
//! `memory/user.rs`). Meanwhile the file stays open.

use crate::fs::{self, OpenFile, OpenOptions};
use crate::memory::user::{AddressSpace, GRANULARITY, HIGHEST, Scatter};
use crate::memory::{PAGE_SIZE, frames, phys_to_virt};
use crate::sync::Mutex;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::{Status, memory};
use comun::random;
use core::ops::Range;

const MACHINE_AMD64: u16 = 0x8664;
const MACHINE_I386: u16 = 0x14C;
const OPTIONAL_MAGIC_64: u16 = 0x20B;
const OPTIONAL_MAGIC_32: u16 = 0x10B;
const RELOCATIONS_STRIPPED: u16 = 0x0001;
const EXECUTABLE_IMAGE: u16 = 0x0002;
const LARGE_ADDRESS_AWARE: u16 = 0x0020;

const HIGH_ENTROPY: u16 = 0x0020;
const DYNAMIC_BASE: u16 = 0x0040;

const SECTION_EXECUTE: u32 = 0x2000_0000;
const SECTION_WRITE: u32 = 0x8000_0000;

const DIRECTORY_RELOCATIONS: usize = 5;
/// The one of .NET (`IMAGE_COR20_HEADER`), with its options: it only has code of its own, and it has to be in a
/// program of 32 bits.
const DIRECTORY_MANAGED: usize = 14;
const ONLY_MANAGED: u32 = 1;
const REQUIRES_32_BITS: u32 = 2;
const RELOCATION_PADDING: u16 = 0;
const RELOCATION_64_BITS: u16 = 10;

/// Where the headers must fit; in a normal program they do not reach 4 KB.
const MAX_HEADERS_SIZE: usize = 64 << 10;
/// There are huge ones, with all their data inside. Only what is touched is read.
///
/// They can take up much more than their file: that of Claude Code leaves out almost 100 MB that it
/// does not use, but keeps their addresses. That costs nothing until someone touches it.
const MAX_IMAGE_SIZE: usize = 1 << 30;

type Result<T = ()> = core::result::Result<T, Status>;
const INVALID: Status = Status::INVALID_IMAGE_FORMAT;

/// Pages that are read at once when one is needed.
const CLUSTER: usize = 8;
/// Where the images that can move go, and those that cannot be at their preferred address. Each one
/// has a different place, so that the same one is valid in all the programs.
const SHARED_AREA: Range<u64> = 0x7FF0_0000_0000..HIGHEST;
/// The same, for those that ask for a 32-bit address: they may keep it in a number that size.
const LOW_AREA: Range<u64> = 0x1000_0000..0x7000_0000;

/// Where there is an image, or there is going to be: start and size.
static PLACES: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());

struct Section {
    address: usize,
    size: usize,
    /// Where it is in the file, and how much. Whatever is missing stays at zero.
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

/// The executables on disk that are in use, with their path in uppercase.
static IMAGES: Mutex<Vec<(String, Weak<Image>)>> = Mutex::new(Vec::new());

/// An executable in use.
pub struct Image {
    source: Mutex<Source>,
    /// That of its file, if it comes from one.
    path: Option<String>,
    headers: Vec<u8>,
    /// Bytes it takes up in memory, in whole pages.
    size: usize,
    placements: Mutex<Vec<Weak<Placement>>>,
    /// The one that its file asks for.
    preferred_base: u64,
    /// The one it gets: the preferred one or, if it can move, another one by chance.
    base: u64,
    /// Its place is one of those in `PLACES`.
    can_move: bool,
    /// How the memory of a program made with it is handed out.
    pub scatter: Scatter,
    /// Position of the `ImageBase` field, which is updated on relocation.
    base_field: usize,
    /// It is of 64 bits, and not one of .NET for any processor.
    is_wide: bool,
    /// Relative to the start of the image; zero if it has none.
    entry: u64,
    pub stack_size: u64,
    pub subsystem: u16,
    /// Start and size of the relocations, if the file keeps them.
    relocations: Option<(usize, usize)>,
    sections: Vec<Section>,
}

pub struct Mapped {
    pub base: u64,
    /// Zero if it has no entry point.
    pub entry: u64,
    pub size: u64,
    /// It could not go to the address it had been given.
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
    pub fn headers(&self) -> &[u8] {
        &self.headers
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// Whether it can be a program by itself.
    pub fn can_start(&self) -> bool {
        self.is_wide
    }

    /// Where its file asks for it.
    pub fn wanted_base(&self) -> u64 {
        self.preferred_base
    }

    pub fn path(&self) -> Option<String> {
        self.path.clone()
    }

    /// Prepares an executable on disk. If someone is already using it, it is the same one.
    pub fn open(file: &OpenFile) -> Result<Arc<Self>> {
        file.check_run()?;
        let path = file.full_path()?;
        let name = path.to_uppercase();
        let mut images = IMAGES.lock();
        images.retain(|(_, image)| image.strong_count() > 0);
        let known = images.iter().find(|(other, _)| *other == name);
        if let Some(image) = known.and_then(|(_, image)| image.upgrade()) {
            return Ok(image);
        }
        let size = file.entry()?.size as usize;
        let own = match file.can_leave() {
            true => None,
            false => fs::open(&alloc::format!(r"\??\{path}"), &OpenOptions::to_run()).ok(),
        };
        let Some((own, _)) = own else {
            // Someone can write to it, here or in the computer: what it has now must be kept.
            let mut image = Self::load(size, Source::Memory(whole(file, size)?))?;
            image.path = Some(path);
            return Ok(Arc::new(image));
        };
        let mut image = Self::load(size, Source::File(own))?;
        image.path = Some(path);
        let image = Arc::new(image);
        images.push((name, Arc::downgrade(&image)));
        Ok(image)
    }

    /// Prepares an executable that is already in memory.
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
        let machine = u16_at(file, coff)?;
        require(characteristics & EXECUTABLE_IMAGE != 0)?;

        let optional = coff + 20;
        // Of those of 32 bits, only the libraries of .NET that have no code of any processor are valid, which
        // further on is checked: they are the same file for all.
        let is_wide = match (machine, u16_at(file, optional)?) {
            (MACHINE_AMD64, OPTIONAL_MAGIC_64) => true,
            (MACHINE_I386, OPTIONAL_MAGIC_32) => false,
            _ => return Err(INVALID),
        };
        let base_field = optional + if is_wide { 24 } else { 28 };
        let preferred_base = match is_wide {
            true => u64_at(file, base_field)?,
            false => u32_at(file, base_field)? as u64,
        };
        // Sections that do not start on a page could not be protected.
        let alignment = u32_at(file, optional + 32)? as u64;
        require(alignment >= PAGE_SIZE && alignment.is_power_of_two())?;
        require(preferred_base.is_multiple_of(0x1_0000))?;
        let size = u32_at(file, optional + 56)? as usize;
        let headers_size = u32_at(file, optional + 60)? as usize;
        require(size > 0 && size <= MAX_IMAGE_SIZE && headers_size <= size)?;
        let entry = u32_at(file, optional + 16)? as u64;
        require(entry < size as u64)?;

        let headers = file.get(..headers_size).ok_or(INVALID)?.to_vec();
        // On relocation it must be possible to change the field within the copy.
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
            // In order and without overlapping, as the format requires.
            require(address.is_multiple_of(PAGE_SIZE as usize))?;
            require(address >= next_free && end <= size)?;
            next_free = end;
            if section_size == 0 {
                continue;
            }

            // Whatever is missing in the file stays at zero.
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

        let directories = optional + if is_wide { 112 } else { 96 };
        let directory_count = u32_at(file, directories - 4)? as usize;
        let mut only_managed = false;
        if directory_count > DIRECTORY_MANAGED {
            let start = u32_at(file, directories + 8 * DIRECTORY_MANAGED)? as usize;
            let mut inside = sections.iter();
            let inside =
                inside.find(|one| (one.address..one.address + one.copied).contains(&start));
            if let Some(section) = inside {
                const FLAGS: usize = 16;
                let at = section.offset + (start - section.address) + FLAGS;
                let mut flags = [0; 4];
                require(at + flags.len() <= file_size)?;
                source.read(at, &mut flags)?;
                let flags = u32::from_le_bytes(flags);
                only_managed = flags & ONLY_MANAGED != 0 && flags & REQUIRES_32_BITS == 0;
            }
        }
        require(is_wide || only_managed)?;

        let relocations = if !is_wide {
            // What they correct is the entry point, which nobody uses.
            Some((0, 0))
        } else if characteristics & RELOCATIONS_STRIPPED != 0 {
            None
        } else if directory_count > DIRECTORY_RELOCATIONS {
            let at = directories + 8 * DIRECTORY_RELOCATIONS;
            let (start, length) = (u32_at(file, at)? as usize, u32_at(file, at + 4)? as usize);
            require(start.checked_add(length).is_some_and(|end| end <= size))?;
            Some((start, length))
        } else {
            Some((0, 0))
        };

        let size = size.next_multiple_of(PAGE_SIZE as usize);
        let traits = u16_at(file, optional + 70)?;
        let subsystem = u16_at(file, optional + 68)?;
        let stack_size = match is_wide {
            true => u64_at(file, optional + 72)?,
            false => u32_at(file, optional + 72)? as u64,
        };
        // Nothing can fail from here on: the place would stay taken. Without a list of what to correct, some linkers say it can move and it is not true.
        let can_move =
            !is_wide || traits & DYNAMIC_BASE != 0 && relocations.is_some_and(|(_, l)| l > 0);
        let wanted = if is_wide {
            preferred_base
        } else {
            SHARED_AREA.start
        };
        let place = can_move.then(|| take_place(wanted, size as u64));
        let (base, can_move) = match place.flatten() {
            Some(base) => (base, true),
            None => (preferred_base, false),
        };
        let is_large = characteristics & LARGE_ADDRESS_AWARE != 0;
        Ok(Self {
            source: Mutex::new(source),
            path: None,
            headers,
            size,
            base,
            can_move,
            scatter: match traits & DYNAMIC_BASE != 0 {
                true if is_large && traits & HIGH_ENTROPY != 0 => Scatter::Wide,
                true => Scatter::Low,
                false => Scatter::None,
            },
            placements: Mutex::new(Vec::new()),
            preferred_base: wanted,
            base_field,
            is_wide,
            entry: if is_wide { entry } else { 0 },
            stack_size,
            subsystem,
            relocations,
            sections,
        })
    }

    /// Copies a part of the image just as it is in the file.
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

    /// Position, within the image, of an exported function.
    pub fn find_export(&self, name: &str) -> Result<u64> {
        if !self.is_wide {
            return Err(Status::ENTRYPOINT_NOT_FOUND);
        }
        let optional = self.base_field - 24;
        let table = u32_at(&self.headers, optional + 112)? as usize;
        let size = u32_at(&self.headers, optional + 116)? as usize;
        require(table.checked_add(size).is_some_and(|end| end <= self.size))?;
        // The lists and the names are all inside the table.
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

    /// Puts the image where another program already has it, at the address it has been given or, if
    /// they are taken, at another one.
    pub fn map(self: &Arc<Self>, space: &mut AddressSpace) -> Result<Mapped> {
        let size = self.size as u64;
        let mut placements = self.placements.lock();
        placements.retain(|placement| placement.strong_count() > 0);
        let mut used = placements.iter().filter_map(Weak::upgrade);
        let used = used.find(|placement| space.reserve(Some(placement.base), size).is_ok());
        let placement = match used {
            Some(placement) => placement,
            None => {
                let base = match space.reserve(Some(self.base), size) {
                    Ok((base, _)) => base,
                    Err(_) if self.relocations.is_some() => self.reserve_other(space, size)?,
                    Err(error) => return Err(error),
                };
                let new = Placement::new(self, base).or_else(|error| {
                    // The reservation is from right here: freeing it cannot fail.
                    let _ = space.release(base);
                    // GNU's linker, up to 2.41, also asked to correct where each variable is within
                    // those of its thread, and that does not change with the image. Nobody can move
                    // such a program without breaking it.
                    if base == self.preferred_base || error != INVALID {
                        return Err(error);
                    }
                    space.reserve(Some(self.preferred_base), size)?;
                    Placement::new(self, self.preferred_base)
                });
                let new = Arc::new(new?);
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
            relocated: base != self.base && base != self.preferred_base,
        })
    }
}

/// The whole file, to stop depending on it.
fn whole(file: &OpenFile, size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size)
        .map_err(|_| Status::NO_MEMORY)?;
    data.resize(size, 0);
    require(file.read(0, &mut data)? == size)?;
    Ok(data)
}

/// Releases the files of the executables in use that are that path, without the drive, or are
/// inside it, because someone is going to delete, move or change them. Running programs carry on
/// with what they had.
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
            // If it does not fit, it stays open, and whoever wanted to change it will not be able
            // to.
            let Ok(data) = data else { return true };
            *source = Source::Memory(data);
        }
        false
    });
}

/// Does it step on any of those places?
fn is_taken(places: &BTreeMap<u64, u64>, base: u64, size: u64) -> bool {
    let before = places.range(..base + size).next_back();
    before.is_some_and(|(&other, &length)| other + length > base)
}

/// A place by chance for an image, where there is no other one.
fn choose_place(places: &BTreeMap<u64, u64>, preferred: u64, size: u64) -> Option<u64> {
    const TRIES: usize = 64;
    let area = match preferred >> 32 {
        0 => LOW_AREA,
        _ => SHARED_AREA,
    };
    let slots = (area.end - area.start).checked_sub(size)? / GRANULARITY;
    let mut any = (0..TRIES).map(|_| area.start + random::below(slots + 1) * GRANULARITY);
    any.find(|&base| !is_taken(places, base, size))
}

/// The same, and nobody else will get it until it is dropped.
fn take_place(preferred: u64, size: u64) -> Option<u64> {
    let mut places = PLACES.lock();
    let base = choose_place(&places, preferred, size)?;
    places.insert(base, size);
    Some(base)
}

impl Image {
    /// Another address, if the one it had been given is taken in that program.
    fn reserve_other(&self, space: &mut AddressSpace, size: u64) -> Result<u64> {
        const TRIES: usize = 8;
        for _ in 0..TRIES {
            let base = choose_place(&PLACES.lock(), self.preferred_base, size);
            if let Some(base) = base
                && space.reserve(Some(base), size).is_ok()
            {
                return Ok(base);
            }
        }
        // If they have run out, anywhere else.
        Ok(space.reserve(None, size)?.0)
    }
}

impl Image {
    /// The address it has been given.
    pub fn base(&self) -> u64 {
        self.base
    }

    /// Gives it another address, before anyone uses it.
    pub fn move_to(&mut self, base: u64) {
        self.leave_place();
        self.base = base;
    }

    fn leave_place(&mut self) {
        if core::mem::take(&mut self.can_move) {
            PLACES.lock().remove(&self.base);
        }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        self.leave_place();
    }
}

/// An image at an address, with the pages that someone has already used.
pub struct Placement {
    image: Arc<Image>,
    base: u64,
    /// The relocation table and, for each page that has any, where they start. Empty at its
    /// preferred address.
    relocations: Vec<u8>,
    blocks: Vec<(u32, u32)>,
    /// The frame number of each page, or zero if it is not there yet.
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
            // Blocks for one page: address, size and a list of positions.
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

    pub fn image(&self) -> &Arc<Image> {
        &self.image
    }

    /// Each piece of the image with its protection. Later ones take precedence over earlier ones.
    pub fn parts(&self) -> impl Iterator<Item = (Range<u64>, u32)> {
        // What does not belong to any section (the headers) is read-only.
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

    /// Whether a page starts filled with zeros, and there is nothing to share.
    pub fn is_blank(&self, address: u64) -> bool {
        let start = (address - self.base) as usize;
        let end = start + PAGE_SIZE as usize;
        let mut sections = self.image.sections.iter();
        start >= self.image.headers.len()
            && !sections.any(|s| s.address < end && s.address + s.copied > start)
    }

    /// The frame of a page, which belongs to everyone: it cannot be written to.
    pub fn frame(&self, address: u64) -> Result<u64> {
        let index = ((address - self.base) / PAGE_SIZE) as usize;
        let mut frames = self.frames.lock();
        if frames[index] == 0 {
            self.load(index, &mut frames)?;
        }
        Ok(frames[index] as u64 * PAGE_SIZE)
    }

    /// Reads a page and the ones around it.
    fn load(&self, index: usize, frames: &mut [u32]) -> Result {
        const PAGE: usize = PAGE_SIZE as usize;
        /// An address that has to be corrected may lie across two pages.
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
                // The others were only to get ahead.
                Err(_) if page != index => continue,
                Err(_) => return Err(Status::NO_MEMORY),
            };
            let source = &data[page * PAGE - start..][..PAGE];
            // SAFETY: the frame is new, and `source` is one page long.
            unsafe { phys_to_virt::<u8>(frame).copy_from_nonoverlapping(source.as_ptr(), PAGE) };
            frames[page] = (frame / PAGE_SIZE) as u32;
        }
        Ok(())
    }

    /// Corrects the absolute addresses of a part of the image.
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
        if self.image.is_wide {
            change(self.image.base_field, &|_| self.base);
        }
    }
}

impl Drop for Placement {
    fn drop(&mut self) {
        for &frame in self.frames.lock().iter().filter(|&&frame| frame != 0) {
            // SAFETY: each program that used it had an `Arc`, and has dropped it after removing it
            // from its tables.
            unsafe { frames::free(frame as u64 * PAGE_SIZE) };
        }
    }
}
