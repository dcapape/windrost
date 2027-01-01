//! Loads the file of a driver (`.sys`): a PE of the native subsystem that asks for functions of
//! `ntoskrnl.exe` and `hal.dll`. The kernel has its own, in `exports`. It can also ask for those of other
//! drivers, such as `wdfldr.sys`, which are loaded with it and stay.

use crate::memory::{DRIVERS_BASE, PAGE_SIZE, frames, paging};
use crate::println;
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{RuntimeFunction, Status, UnicodeString};
use comun::unwind;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Where a driver has been left.
#[derive(Clone, Copy)]
pub struct Image {
    pub base: u64,
    pub size: u32,
    pub entry: u64,
    functions: *const RuntimeFunction,
    function_count: u32,
    /// The place and the size of the table of what it offers.
    exports: (usize, usize),
}

// SAFETY: the table is only read, and stays in its place while the image is loaded.
unsafe impl Send for Image {}

/// Those that are loaded, to know whose an address is.
static LOADED: SpinLock<Vec<(Image, String)>> = SpinLock::new(Vec::new());

/// The start of those that others use: they cannot go away.
static USED: SpinLock<Vec<u64>> = SpinLock::new(Vec::new());

fn find(address: u64) -> Option<Image> {
    let loaded = LOADED.lock();
    let mut images = loaded.iter().map(|(image, _)| *image);
    images.find(|image| image.contains(address))
}

/// The start of the image where that is and the function it belongs to, which is null if it has no
/// table.
pub fn function_at(address: u64) -> Option<(u64, *const RuntimeFunction)> {
    let image = find(address)?;
    if image.function_count == 0 {
        return Some((image.base, core::ptr::null()));
    }
    let offset = (address - image.base) as u32;
    // SAFETY: the table of the image has that size, which `load` has checked.
    let function =
        unsafe { unwind::search(image.functions, image.function_count as usize, offset) };
    Some((image.base, function))
}

/// The name of the driver where that is, and how far from its start.
pub fn owner(address: u64) -> Option<(String, u64)> {
    let loaded = LOADED.lock();
    let (image, name) = loaded.iter().find(|(image, _)| image.contains(address))?;
    Some((name.clone(), address - image.base))
}

const INVALID: Status = Status::INVALID_IMAGE_FORMAT;

/// The bytes of a file, or of an image, which never go out of it.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn array<const N: usize>(&self, at: usize) -> Result<[u8; N], Status> {
        let end = at.checked_add(N).ok_or(INVALID)?;
        let bytes = self.0.get(at..end).ok_or(INVALID)?;
        Ok(bytes.try_into().expect("mide eso"))
    }

    fn u16(&self, at: usize) -> Result<u16, Status> {
        self.array(at).map(u16::from_le_bytes)
    }

    fn u32(&self, at: usize) -> Result<u32, Status> {
        self.array(at).map(u32::from_le_bytes)
    }

    fn u64(&self, at: usize) -> Result<u64, Status> {
        self.array(at).map(u64::from_le_bytes)
    }

    fn name(&self, at: usize) -> Result<&str, Status> {
        let rest = self.0.get(at..).ok_or(INVALID)?;
        let end = rest.iter().position(|&byte| byte == 0).ok_or(INVALID)?;
        core::str::from_utf8(&rest[..end]).map_err(|_| INVALID)
    }
}

fn put(memory: &mut [u8], at: usize, value: u64) -> Result<(), Status> {
    let end = at.checked_add(8).ok_or(INVALID)?;
    let place = memory.get_mut(at..end).ok_or(INVALID)?;
    place.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

struct Section {
    start: usize,
    size: usize,
    flags: u32,
}

/// What is read of the headers.
struct Headers {
    entry: u32,
    /// It says that it cannot be anywhere else.
    is_fixed: bool,
    base: u64,
    size: u32,
    /// The place and the size of each table.
    tables: Vec<(usize, usize)>,
    sections: Vec<Section>,
}

const EXPORTS: usize = 0;
const IMPORTS: usize = 1;
const FUNCTIONS: usize = 3;
const RELOCATIONS: usize = 5;
const CONFIGURATION: usize = 10;

impl Headers {
    fn table(&self, which: usize) -> (usize, usize) {
        self.tables.get(which).copied().unwrap_or_default()
    }
}

/// Lays the file out as it goes in memory.
fn lay_out(file: &[u8]) -> Result<(Headers, Vec<u8>), Status> {
    const MACHINE_AMD64: u16 = 0x8664;
    const PE64: u16 = 0x20B;
    const NATIVE: u16 = 1;
    const EXECUTABLE: u16 = 2;
    const RELOCATIONS_STRIPPED: u16 = 1;
    const MOST: u32 = 64 << 20;
    let bytes = Bytes(file);
    if bytes.array::<2>(0)? != *b"MZ" {
        return Err(INVALID);
    }
    let start = bytes.u32(0x3C)? as usize;
    if start > file.len() || bytes.array::<4>(start)? != *b"PE\0\0" {
        return Err(INVALID);
    }
    let flags = bytes.u16(start + 22)?;
    let optional = start + 24;
    if bytes.u16(start + 4)? != MACHINE_AMD64
        || flags & EXECUTABLE == 0
        || flags & RELOCATIONS_STRIPPED != 0
        || bytes.u16(optional)? != PE64
        || bytes.u16(optional + 68)? != NATIVE
        || bytes.u32(optional + 32)? as u64 != PAGE_SIZE
    {
        return Err(INVALID);
    }
    let size = bytes.u32(optional + 56)?;
    let header_size = bytes.u32(optional + 60)? as usize;
    if size == 0 || size > MOST || header_size > size as usize {
        return Err(INVALID);
    }
    let table_count = bytes.u32(optional + 108)?.min(16) as usize;
    let mut tables = Vec::new();
    for index in 0..table_count {
        let at = optional + 112 + index * 8;
        let (place, length) = (bytes.u32(at)? as usize, bytes.u32(at + 4)? as usize);
        if place + length > size as usize {
            return Err(INVALID);
        }
        tables.push((place, length));
    }
    let size = size.next_multiple_of(PAGE_SIZE as u32);
    let mut memory = Vec::new();
    memory
        .try_reserve_exact(size as usize)
        .map_err(|_| Status::NO_MEMORY)?;
    memory.resize(size as usize, 0);
    memory[..header_size].copy_from_slice(file.get(..header_size).ok_or(INVALID)?);

    let first = optional + bytes.u16(start + 20)? as usize;
    let mut sections = Vec::new();
    for index in 0..bytes.u16(start + 6)? as usize {
        let at = first + index * 40;
        let [virtual_size, place, raw_size, raw_place] =
            [8, 12, 16, 20].map(|field| bytes.u32(at + field));
        let (virtual_size, place) = (virtual_size? as usize, place? as usize);
        let (raw_size, raw_place) = (raw_size? as usize, raw_place? as usize);
        let length = if virtual_size == 0 {
            raw_size
        } else {
            virtual_size
        };
        if !place.is_multiple_of(PAGE_SIZE as usize) || place + length > size as usize {
            return Err(INVALID);
        }
        let stored = raw_size.min(length);
        let data = file.get(raw_place..raw_place + stored).ok_or(INVALID)?;
        memory[place..place + stored].copy_from_slice(data);
        sections.push(Section {
            start: place,
            size: length,
            flags: bytes.u32(at + 36)?,
        });
    }
    let headers = Headers {
        is_fixed: bytes.u16(start + 22)? & 1 != 0,
        entry: bytes.u32(optional + 16)?,
        base: bytes.u64(optional + 24)?,
        size,
        tables,
        sections,
    };
    if headers.entry == 0 || headers.entry >= size {
        return Err(INVALID);
    }
    Ok((headers, memory))
}

fn relocate(headers: &Headers, memory: &mut [u8], base: u64) -> Result<(), Status> {
    const NOTHING: u16 = 0;
    const ADDRESS: u16 = 10;
    let (mut at, length) = headers.table(RELOCATIONS);
    let end = at + length;
    while at + 8 <= end {
        let block = Bytes(memory);
        let (page, size) = (block.u32(at)? as usize, block.u32(at + 4)? as usize);
        if size < 8 || at + size > end {
            return Err(INVALID);
        }
        for entry in (at + 8..at + size).step_by(2) {
            let entry = Bytes(memory).u16(entry)?;
            let place = page + (entry & 0xFFF) as usize;
            match entry >> 12 {
                NOTHING => {}
                ADDRESS => {
                    let value = Bytes(memory).u64(place)?;
                    let value = value.wrapping_sub(headers.base).wrapping_add(base);
                    put(memory, place, value)?;
                }
                _ => return Err(INVALID),
            }
        }
        at += size;
    }
    Ok(())
}

/// Another driver, for its functions: the one that there is, or that of the folder of the drivers.
/// `wanting` are those that are waiting for this one.
fn library(name: &str, wanting: &[&str]) -> Result<Image, Status> {
    let is_same = |other: &str| other.eq_ignore_ascii_case(name);
    if name.contains(['\\', '/', ':']) || wanting.iter().any(|other| is_same(other)) {
        return Err(Status::DLL_NOT_FOUND);
    }
    let loaded = {
        let loaded = LOADED.lock();
        let found = loaded.iter().find(|(_, other)| is_same(other));
        found.map(|(image, _)| *image)
    };
    let image = match loaded {
        Some(image) => image,
        None => {
            let file = super::read(&alloc::format!(r"\??\C:\Windows\System32\drivers\{name}"))
                .map_err(|_| Status::DLL_NOT_FOUND)?;
            let image = Image::load_for(&file, name, wanting)?;
            initialize(&image, name).inspect_err(|_| {
                // SAFETY: it has refused to start, and nobody has its functions.
                unsafe { image.unload() };
            })?;
            image
        }
    };
    let mut used = USED.lock();
    if !used.contains(&image.base) {
        used.push(image.base);
    }
    Ok(image)
}

/// The drivers that are only for others may have something to do first (`DllInitialize`).
fn initialize(image: &Image, name: &str) -> Result<(), Status> {
    let Some(address) = image.export(Wanted::Name("DllInitialize")) else {
        return Ok(());
    };
    let service = name.rsplit_once('.').map_or(name, |(service, _)| service);
    let key = alloc::format!(r"\REGISTRY\MACHINE\SYSTEM\CurrentControlSet\Services\{service}");
    let mut key = super::wide(&key);
    let key = super::string(&mut key);
    // SAFETY: it is the function that its name says, which has this form.
    let status = super::enter(|| unsafe {
        let initialize: unsafe extern "win64" fn(*const UnicodeString) -> Status =
            core::mem::transmute(address);
        initialize(&key)
    });
    if status.is_success() {
        Ok(())
    } else {
        Err(status)
    }
}

/// What a driver asks of another.
#[derive(Clone, Copy)]
enum Wanted<'a> {
    Name(&'a str),
    Number(u16),
}

/// Puts the addresses of the functions of the kernel, and of other drivers. If there is one that is
/// missing, it says so.
fn link(headers: &Headers, memory: &mut [u8], name: &str, wanting: &[&str]) -> Result<(), Status> {
    const BY_ORDINAL: u64 = 1 << 63;
    let (start, length) = headers.table(IMPORTS);
    if length == 0 {
        return Ok(());
    }
    let mut missing = None;
    for descriptor in (start..).step_by(20) {
        let bytes = Bytes(memory);
        let library_at = bytes.u32(descriptor + 12)? as usize;
        if library_at == 0 {
            break;
        }
        let library = String::from(bytes.name(library_at)?);
        let addresses = bytes.u32(descriptor + 16)? as usize;
        let names = match bytes.u32(descriptor)? as usize {
            0 => addresses,
            names => names,
        };
        let is_kernel = ["ntoskrnl.exe", "hal.dll"]
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&library));
        let other = if is_kernel {
            None
        } else {
            let mut wanting = wanting.to_vec();
            wanting.push(name);
            match self::library(&library, &wanting) {
                Ok(other) => Some(other),
                Err(error) => {
                    println!("Controlador {name}: pide {library}, y no hay.");
                    missing = Some(error);
                    continue;
                }
            }
        };
        for index in 0.. {
            let bytes = Bytes(memory);
            let wanted = bytes.u64(names + index * 8)?;
            if wanted == 0 {
                break;
            }
            if wanted & BY_ORDINAL != 0 {
                let ordinal = wanted as u16;
                if let Some(address) = other.and_then(|one| one.export(Wanted::Number(ordinal))) {
                    put(memory, addresses + index * 8, address)?;
                    continue;
                }
                println!("Controlador {name}: pide el número {ordinal} de {library}, y no hay.");
                missing = missing.or(Some(Status::DRIVER_ORDINAL_NOT_FOUND));
                continue;
            }
            let function = bytes.name(wanted as usize + 2)?;
            let found = match &other {
                Some(other) => other.export(Wanted::Name(function)),
                None => super::exports::find(function),
            };
            match found {
                Some(address) => put(memory, addresses + index * 8, address)?,
                None => {
                    println!("Controlador {name}: pide {function} de {library}, y no hay.");
                    missing = missing.or(Some(Status::DRIVER_ENTRYPOINT_NOT_FOUND));
                }
            }
        }
    }
    missing.map_or(Ok(()), Err)
}

/// The secret that the driver protects its stack with. Those that have not been given one refuse to
/// start.
fn set_cookie(headers: &Headers, memory: &mut [u8], base: u64) -> Result<(), Status> {
    const DEFAULT: u64 = 0x2B99_2DDF_A232;
    const COOKIE: usize = 88;
    let (at, length) = headers.table(CONFIGURATION);
    if length < COOKIE + 8 || (Bytes(memory).u32(at)? as usize) < COOKIE + 8 {
        return Ok(());
    }
    let address = Bytes(memory).u64(at + COOKIE)?;
    if address == 0 {
        return Ok(());
    }
    let place = address.checked_sub(base).ok_or(INVALID)? as usize;
    if Bytes(memory).u64(place)? != DEFAULT {
        return Ok(());
    }
    // The two high bytes are zero, as those of Windows.
    let random = comun::random::next() >> 16;
    put(memory, place, if random == DEFAULT { 1 } else { random })
}

impl Image {
    pub fn contains(&self, address: u64) -> bool {
        (self.base..self.base + self.size as u64).contains(&address)
    }

    /// Loads the driver, but does not start it.
    pub fn load(file: &[u8], name: &str) -> Result<Self, Status> {
        Self::load_for(file, name, &[])
    }

    fn load_for(file: &[u8], name: &str, wanting: &[&str]) -> Result<Self, Status> {
        /// The next free place. They are not used twice.
        static NEXT: AtomicU64 = AtomicU64::new(DRIVERS_BASE);
        const EXECUTE: u32 = 0x2000_0000;
        const WRITE: u32 = 0x8000_0000;
        let (headers, mut memory) = lay_out(file)?;
        // One page free between them, for whoever goes too far.
        let base = NEXT.fetch_add(headers.size as u64 + PAGE_SIZE, Relaxed);
        if headers.is_fixed && base != headers.base {
            println!("Controlador {name}: no dice cómo moverlo de sitio.");
            return Err(INVALID);
        }
        relocate(&headers, &mut memory, base)?;
        link(&headers, &mut memory, name, wanting)?;
        set_cookie(&headers, &mut memory, base)?;

        let (table, length) = headers.table(FUNCTIONS);
        let image = Self {
            base,
            size: headers.size,
            entry: base + headers.entry as u64,
            functions: (base + table as u64) as *const RuntimeFunction,
            function_count: (length / size_of::<RuntimeFunction>()) as u32,
            exports: headers.table(EXPORTS),
        };
        for (index, page) in memory.chunks(PAGE_SIZE as usize).enumerate() {
            let start = index * PAGE_SIZE as usize;
            let mut flags = 0;
            for section in &headers.sections {
                let range = section.start..section.start + section.size;
                if start < range.end && range.start < start + page.len() {
                    flags |= section.flags;
                }
            }
            // What is executed cannot be written, even if the file asks for both.
            let flags = match flags {
                flags if flags & EXECUTE != 0 => 0,
                flags if flags & WRITE != 0 => paging::WRITE | paging::NO_EXECUTE,
                _ => paging::NO_EXECUTE,
            };
            if image.map_page(start as u64, page, flags).is_err() {
                // SAFETY: nobody knows it yet.
                unsafe { image.release() };
                return Err(Status::NO_MEMORY);
            }
        }
        LOADED.lock().push((image, name.into()));
        Ok(image)
    }

    /// The address of something that it offers.
    fn export(&self, wanted: Wanted) -> Option<u64> {
        // SAFETY: the whole image is mapped, and this part is not written.
        let bytes = Bytes(unsafe {
            core::slice::from_raw_parts(self.base as *const u8, self.size as usize)
        });
        let (table, length) = self.exports;
        if length == 0 {
            return None;
        }
        let field = |at: usize| bytes.u32(table + at).ok().map(|value| value as usize);
        let (count, name_count) = (field(20)?, field(24)?);
        let (functions, names, numbers) = (field(28)?, field(32)?, field(36)?);
        let index = match wanted {
            Wanted::Number(number) => usize::from(number).checked_sub(field(16)?)?,
            Wanted::Name(name) => {
                let at = (0..name_count).find(|index| {
                    let place = bytes.u32(names + index * 4);
                    place.and_then(|place| bytes.name(place as usize)) == Ok(name)
                })?;
                bytes.u16(numbers + at * 2).ok()?.into()
            }
        };
        if index >= count {
            return None;
        }
        let place = bytes.u32(functions + index * 4).ok()? as usize;
        // Inside the table it is the name of one of another driver, and there are none like that.
        let is_other = (table..table + length).contains(&place);
        (place != 0 && place < self.size as usize && !is_other).then_some(self.base + place as u64)
    }

    /// Whether another driver has been given its functions.
    pub fn is_used(&self) -> bool {
        USED.lock().contains(&self.base)
    }

    fn map_page(&self, at: u64, data: &[u8], flags: u64) -> Result<(), crate::memory::OutOfMemory> {
        let frame = frames::allocate()?;
        // SAFETY: the frame is new, and is a page long.
        unsafe {
            crate::memory::phys_to_virt::<u8>(frame)
                .copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        paging::map(paging::kernel_root(), self.base + at, frame, flags).inspect_err(|_| {
            // SAFETY: it was never mapped.
            unsafe { frames::free(frame) };
        })
    }

    unsafe fn release(&self) {
        // SAFETY: the caller guarantees it.
        unsafe {
            paging::release(
                paging::kernel_root(),
                self.base..self.base + self.size as u64,
            )
        };
    }

    /// Takes it out of memory.
    ///
    /// # Safety
    /// Nothing may be left that executes or uses it.
    pub unsafe fn unload(self) {
        LOADED.lock().retain(|(image, _)| image.base != self.base);
        // SAFETY: the caller guarantees it.
        unsafe { self.release() };
    }
}
