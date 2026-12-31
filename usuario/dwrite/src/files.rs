//! Font files: those on disk, those the program has in memory and those it knows how to read itself
//! (`IDWriteFontFileLoader`).

use crate::fonts::Font;
use crate::object::{Object, Table, method, query, release};
use crate::{BAD_FILE, E_INVALIDARG, Reference, S_OK, text, woff};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const FILE: u128 = 0x739D886A_CEF5_47DC_8769_1A8B41BEBBB0;
pub const STREAM: u128 = 0x6D4865FE_0AB8_4D91_8F62_5DD6BE34A3E0;
pub const LOADER: u128 = 0x727CAD4E_D6AF_4C9E_8A08_D695B11CAA49;
const LOCAL_LOADER: u128 = 0xB2D9F3EC_C9FE_4A11_A2EC_D86208F7C0A2;
const MEMORY_LOADER: u128 = 0xDC102F47_A12D_4B1C_822D_9E117E33043F;

/// `DWRITE_E_FILENOTFOUND`, `DWRITE_E_FILEACCESS` and `DWRITE_E_ALREADYREGISTERED`.
const NOT_FOUND: i32 = 0x8898_5003_u32 as i32;
const NO_ACCESS: i32 = 0x8898_5004_u32 as i32;
const REGISTERED: i32 = 0x8898_5006_u32 as i32;

/// A font file in memory. They are never freed: the system ones are just a few, and a program adds
/// its own once.
pub struct File {
    pub data: &'static [u8],
    /// Who reads it, and what distinguishes it from the others it reads.
    loader: Reference,
    key: Vec<u8>,
    time: u64,
    /// It has not been downloaded yet, and `data` is an empty font that stands in for it.
    is_distant: bool,
    /// The fonts that have already been made with it.
    pub fonts: Lock<Vec<&'static Font>>,
}

/// The ones that have already been read.
static READ: Lock<Vec<&'static File>> = Lock::new(Vec::new());

impl File {
    pub fn new(data: Vec<u8>, loader: Reference, key: Vec<u8>, time: u64) -> &'static Self {
        Self::here(Box::leak(data.into_boxed_slice()), loader, key, time)
    }

    fn here(data: &'static [u8], loader: Reference, key: Vec<u8>, time: u64) -> &'static Self {
        let file: &'static Self = Box::leak(Box::new(Self {
            data,
            loader,
            key,
            time,
            is_distant: false,
            fonts: Lock::new(Vec::new()),
        }));
        READ.lock().push(file);
        file
    }

    /// The place of one that is on the Internet, with an empty font until it arrives.
    pub unsafe fn distant(object: u64) -> &'static Self {
        static DISTANT: Lock<Vec<&'static File>> = Lock::new(Vec::new());
        let own = unsafe { &FontFile::at(object).data };
        let mut distant = DISTANT.lock();
        let mut known = distant.iter().copied();
        let is_it = |file: &&Self| *file.loader == *own.loader && file.key == own.key;
        if let Some(file) = known.find(is_it) {
            return file;
        }
        let file: &'static Self = Box::leak(Box::new(Self {
            data: Box::leak(blank().into_boxed_slice()),
            loader: own.loader.clone(),
            key: own.key.clone(),
            time: 0,
            is_distant: true,
            fonts: Lock::new(Vec::new()),
        }));
        distant.push(file);
        file
    }

    /// Which font of the file the requested one really is.
    pub fn place_of(&self, index: u32) -> u32 {
        if self.is_distant { 0 } else { index }
    }

    /// The one that is already here, if it is.
    pub fn arrived(&'static self) -> Option<&'static Self> {
        if !self.is_distant {
            return Some(self);
        }
        let own = Reference(file(self));
        // SAFETY: it has just been created.
        unsafe { file_of(*own) }.ok()
    }

    /// Notes it down for downloading.
    pub fn want(&self) {
        crate::queue::want(&self.loader, &self.key);
    }

    pub fn known(loader: u64, key: &[u8]) -> Option<&'static Self> {
        let read = READ.lock();
        read.iter()
            .copied()
            .find(|file| *file.loader == loader && file.key == key)
    }

    /// The one at that path.
    pub fn open(path: &str) -> Result<&'static Self, i32> {
        let key = local_key(path)?;
        let loader = Reference(local());
        match Self::known(*loader, &key) {
            Some(file) => Ok(file),
            None => {
                let (data, time) = read(path)?;
                Ok(Self::new(data, loader, key, time))
            }
        }
    }

    /// The same, without reading it until each part is needed.
    pub fn map(path: &str) -> Option<&'static Self> {
        let key = local_key(path).ok()?;
        let (time, _) = told(&key)?;
        let loader = Reference(local());
        Self::known(*loader, &key).or_else(|| {
            let units: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let data = crate::folder::map(&units)?;
            Some(Self::here(data, loader, key, time))
        })
    }

    pub fn time(&self) -> u64 {
        self.time
    }

    /// Whether both come from the same place.
    pub fn is_same(&self, other: &Self) -> bool {
        *self.loader == *other.loader && self.key == other.key
    }
}

/// A font with just enough to be one: a single glyph, and empty.
fn blank() -> Vec<u8> {
    const TABLES: [(&[u8; 4], usize); 3] = [(b"head", 54), (b"hhea", 36), (b"maxp", 6)];
    const HEADER: usize = 12 + 16 * TABLES.len();
    let mut data = alloc::vec![0, 1, 0, 0, 0, TABLES.len() as u8, 0, 0, 0, 0, 0, 0];
    let mut at = HEADER;
    for (name, size) in TABLES {
        data.extend(name);
        data.extend([0; 4]);
        data.extend((at as u32).to_be_bytes());
        data.extend((size as u32).to_be_bytes());
        at += size.next_multiple_of(4);
    }
    data.resize(at, 0);
    let mut put = |at: usize, value: u16| {
        data[at..at + 2].copy_from_slice(&value.to_be_bytes());
    };
    let (head, hhea, maxp) = (HEADER, HEADER + 56, HEADER + 92);
    const UNITS: u16 = 1000;
    put(head, 1);
    put(head + 12, 0x5F0F);
    put(head + 14, 0x3CF5);
    put(head + 18, UNITS);
    put(hhea, 1);
    put(hhea + 4, UNITS);
    // Version 0.5, which only says how many glyphs there are.
    put(maxp + 2, 0x5000);
    put(maxp + 4, 1);
    data
}

// --- The reference to a file ---

struct FileData {
    loader: Reference,
    key: Vec<u8>,
}

type FontFile = Object<FileData>;

static FILE_TABLE: Table<6> = Table([
    query_file as *const (),
    FontFile::add_reference as *const (),
    FontFile::release as *const (),
    key as *const (),
    loader as *const (),
    analyze as *const (),
]);

pub fn reference(loader: Reference, key: Vec<u8>) -> u64 {
    FontFile::create(&FILE_TABLE, FileData { loader, key })
}

pub fn file(file: &'static File) -> u64 {
    reference(file.loader.clone(), file.key.clone())
}

/// The file of a reference. It is read the first time it is needed.
pub unsafe fn file_of(object: u64) -> Result<&'static File, i32> {
    type Open = unsafe extern "system" fn(u64, *const u8, u32, *mut u64) -> i32;
    type Size = unsafe extern "system" fn(u64, *mut u64) -> i32;
    type Read = unsafe extern "system" fn(u64, *mut *const u8, u64, u64, *mut u64) -> i32;
    type Done = unsafe extern "system" fn(u64, u64);
    if object == 0 {
        return Err(E_INVALIDARG);
    }
    let data = unsafe { &FontFile::at(object).data };
    if let Some(file) = File::known(*data.loader, &data.key) {
        return Ok(file);
    }
    let check = |status: i32| if status < 0 { Err(status) } else { Ok(()) };
    unsafe {
        let mut stream = 0;
        let open = method::<Open>(*data.loader, 3);
        let size = data.key.len() as u32;
        check(open(*data.loader, data.key.as_ptr(), size, &mut stream))?;
        let stream = Reference(stream);
        if *stream == 0 {
            return Err(BAD_FILE);
        }
        let (mut size, mut time) = (0, 0);
        check(method::<Size>(*stream, 5)(*stream, &mut size))?;
        method::<Size>(*stream, 6)(*stream, &mut time);
        let (mut start, mut context) = (ptr::null(), 0);
        let read = method::<Read>(*stream, 3);
        check(read(*stream, &mut start, 0, size, &mut context))?;
        let copy = crate::face::bytes(start, size as u32).to_vec();
        method::<Done>(*stream, 4)(*stream, context);
        Ok(File::new(copy, data.loader.clone(), data.key.clone(), time))
    }
}

unsafe extern "system" fn query_file(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[FILE]) }
}

unsafe extern "system" fn key(this: u64, target: *mut *const u8, size: *mut u32) -> i32 {
    unsafe {
        let key = &FontFile::at(this).data.key;
        *target = key.as_ptr();
        *size = key.len() as u32;
    }
    S_OK
}

unsafe extern "system" fn loader(this: u64, target: *mut u64) -> i32 {
    unsafe { FontFile::at(this).data.loader.give(target) };
    S_OK
}

unsafe extern "system" fn analyze(
    this: u64,
    is_supported: *mut i32,
    file_kind: *mut u32,
    face_kind: *mut u32,
    count: *mut u32,
) -> i32 {
    unsafe {
        (*is_supported, *file_kind, *count) = (0, 0, 0);
        if !face_kind.is_null() {
            *face_kind = UNKNOWN_FACE;
        }
        let data = match file_of(this) {
            Ok(file) => file.data,
            Err(status) => return status,
        };
        let (kind, face) = kinds(data);
        let is_known = ttf_parser::Face::parse(data, 0).is_ok();
        *is_supported = is_known as i32;
        *file_kind = if is_known { kind } else { 0 };
        if !face_kind.is_null() {
            *face_kind = if is_known { face } else { UNKNOWN_FACE };
        }
        *count = match is_known {
            true => ttf_parser::fonts_in_collection(data).unwrap_or(1),
            false => 0,
        };
    }
    S_OK
}

const UNKNOWN_FACE: u32 = 6;

/// `DWRITE_FONT_FILE_TYPE` and `DWRITE_FONT_FACE_TYPE`.
pub fn kinds(data: &[u8]) -> (u32, u32) {
    const CFF: (u32, u32) = (1, 0);
    const TRUE_TYPE: (u32, u32) = (2, 1);
    const CFF_COLLECTION: (u32, u32) = (7, 0);
    const COLLECTION: (u32, u32) = (3, 1);
    let has_cff = || {
        let face = ttf_parser::Face::parse(data, 0);
        face.is_ok_and(|face| face.tables().cff.is_some())
    };
    match data.get(..4) {
        Some(b"OTTO") => CFF,
        Some(b"ttcf") if has_cff() => CFF_COLLECTION,
        Some(b"ttcf") => COLLECTION,
        _ => TRUE_TYPE,
    }
}

// --- The contents, as requested by the reader ---

type Stream = Object<&'static File>;

static STREAM_TABLE: Table<7> = Table([
    query_stream as *const (),
    Stream::add_reference as *const (),
    Stream::release as *const (),
    fragment as *const (),
    fragment_done as *const (),
    stream_size as *const (),
    stream_time as *const (),
]);

unsafe extern "system" fn query_stream(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[STREAM]) }
}

unsafe extern "system" fn fragment(
    this: u64,
    start: *mut *const u8,
    offset: u64,
    size: u64,
    context: *mut u64,
) -> i32 {
    unsafe {
        let data = Stream::at(this).data.data;
        let end = offset.checked_add(size);
        let found = end.and_then(|end| data.get(offset as usize..end as usize));
        *context = 0;
        *start = found.map_or(ptr::null(), <[u8]>::as_ptr);
        if found.is_some() { S_OK } else { BAD_FILE }
    }
}

extern "system" fn fragment_done(_: u64, _context: u64) {}

unsafe extern "system" fn stream_size(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = Stream::at(this).data.data.len() as u64 };
    S_OK
}

unsafe extern "system" fn stream_time(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = Stream::at(this).data.time };
    S_OK
}

// --- Files the program has in memory ---

type MemoryLoader = Object<AtomicU32>;

static MEMORY_TABLE: Table<6> = Table([
    query_memory as *const (),
    MemoryLoader::add_reference as *const (),
    MemoryLoader::release as *const (),
    known_stream as *const (),
    load as *const (),
    loaded as *const (),
]);

pub fn memory_loader() -> u64 {
    MemoryLoader::create(&MEMORY_TABLE, AtomicU32::new(0))
}

unsafe extern "system" fn query_memory(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[LOADER, MEMORY_LOADER]) }
}

unsafe extern "system" fn known_stream(
    this: u64,
    key: *const u8,
    size: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        match File::known(this, crate::face::bytes(key, size)) {
            Some(file) => *target = Stream::create(&STREAM_TABLE, file),
            None => return E_INVALIDARG,
        }
    }
    S_OK
}

/// A copy is kept, so it does not matter whose the data is.
unsafe extern "system" fn load(
    this: u64,
    _factory: u64,
    data: *const u8,
    size: u32,
    _owner: u64,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if data.is_null() {
            return E_INVALIDARG;
        }
        let number = MemoryLoader::at(this).data.fetch_add(1, Relaxed);
        let data = crate::face::bytes(data, size).to_vec();
        let key = number.to_le_bytes().to_vec();
        *target = file(File::new(data, Reference::new(this), key, 0));
    }
    S_OK
}

unsafe extern "system" fn loaded(this: u64) -> u32 {
    unsafe { MemoryLoader::at(this) }.data.load(Relaxed)
}

// --- Those on disk: their key is the date and the path ---

type LocalLoader = Object<()>;

static LOCAL_TABLE: Table<7> = Table([
    query_local as *const (),
    LocalLoader::add_reference as *const (),
    LocalLoader::release as *const (),
    local_stream as *const (),
    path_length as *const (),
    path as *const (),
    path_time as *const (),
]);

/// Always the same one.
fn local() -> u64 {
    static ONLY: Lock<u64> = Lock::new(0);
    let mut only = ONLY.lock();
    if *only == 0 {
        *only = LocalLoader::create(&LOCAL_TABLE, ());
    }
    // SAFETY: the first reference is never released.
    unsafe { crate::object::add_reference(*only) };
    *only
}

fn local_key(path: &str) -> Result<Vec<u8>, i32> {
    let handle = Handle::open(path)?;
    let units = path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes);
    Ok(handle
        .time()
        .to_le_bytes()
        .into_iter()
        .chain(units)
        .collect())
}

/// The date and the path of a key.
fn told(key: &[u8]) -> Option<(u64, alloc::string::String)> {
    let (time, path) = key.split_first_chunk::<8>()?;
    let (units, _) = path.as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    let path = units.strip_suffix(&[0])?;
    let path = alloc::string::String::from_utf16_lossy(path);
    Some((u64::from_le_bytes(*time), path))
}

/// `CreateFontFileReference`.
pub fn local_file(path: &str) -> Result<u64, i32> {
    Ok(reference(Reference(local()), local_key(path)?))
}

unsafe extern "system" fn query_local(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[LOADER, LOCAL_LOADER]) }
}

unsafe extern "system" fn local_stream(_: u64, key: *const u8, size: u32, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let Some((_, path)) = told(crate::face::bytes(key, size)) else {
            return E_INVALIDARG;
        };
        match File::open(&path) {
            Ok(file) => *target = Stream::create(&STREAM_TABLE, file),
            Err(status) => return status,
        }
    }
    S_OK
}

unsafe extern "system" fn path_length(_: u64, key: *const u8, size: u32, target: *mut u32) -> i32 {
    match told(unsafe { crate::face::bytes(key, size) }) {
        Some((_, path)) => unsafe { *target = text::length(&path) },
        None => return E_INVALIDARG,
    }
    S_OK
}

unsafe extern "system" fn path(
    _: u64,
    key: *const u8,
    size: u32,
    target: *mut u16,
    room: u32,
) -> i32 {
    match told(unsafe { crate::face::bytes(key, size) }) {
        Some((_, path)) => unsafe { text::give(&path, target, room) },
        None => E_INVALIDARG,
    }
}

unsafe extern "system" fn path_time(_: u64, key: *const u8, size: u32, target: *mut u64) -> i32 {
    match told(unsafe { crate::face::bytes(key, size) }) {
        Some((time, _)) => unsafe { *target = time },
        None => return E_INVALIDARG,
    }
    S_OK
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const u8,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn GetFileTime(file: u64, made: *mut u64, used: *mut u64, written: *mut u64) -> i32;
    fn ReadFile(file: u64, data: *mut u8, length: u32, read: *mut u32, overlapped: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
    fn GetLastError() -> u32;
}

struct Handle(u64);

impl Handle {
    fn open(path: &str) -> Result<Self, i32> {
        const GENERIC_READ: u32 = 0x8000_0000;
        const SHARE: u32 = 5;
        const OPEN_EXISTING: u32 = 3;
        const ACCESS_DENIED: u32 = 5;
        let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
        // SAFETY: the path ends in a zero.
        unsafe {
            let file = CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                SHARE,
                ptr::null(),
                OPEN_EXISTING,
                0,
                0,
            );
            match file {
                u64::MAX if GetLastError() == ACCESS_DENIED => Err(NO_ACCESS),
                u64::MAX => Err(NOT_FOUND),
                _ => Ok(Self(file)),
            }
        }
    }

    fn time(&self) -> u64 {
        let mut time = 0;
        // SAFETY: the file is open.
        unsafe { GetFileTime(self.0, ptr::null_mut(), ptr::null_mut(), &mut time) };
        time
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it was opened in `open`, and nobody else closes it.
        unsafe { CloseHandle(self.0) };
    }
}

fn read(path: &str) -> Result<(Vec<u8>, u64), i32> {
    let handle = Handle::open(path)?;
    let (mut size, mut done) = (0, 0);
    // SAFETY: `data` has the size that is requested to be read.
    unsafe {
        GetFileSizeEx(handle.0, &mut size);
        let mut data = alloc::vec![0; size as usize];
        let result = ReadFile(handle.0, data.as_mut_ptr(), size as u32, &mut done, 0);
        match result != 0 && done as i64 == size {
            true => Ok((data, handle.time())),
            false => Err(NO_ACCESS),
        }
    }
}

// --- The ones that read for the program ---

/// The ones the program has registered: for files or for collections.
pub struct Registry(Lock<Vec<Reference>>);

// SAFETY: it is only touched with the lock held.
unsafe impl Sync for Registry {}

pub static FILES: Registry = Registry(Lock::new(Vec::new()));
pub static COLLECTIONS: Registry = Registry(Lock::new(Vec::new()));

impl Registry {
    pub unsafe fn add(&self, loader: u64) -> i32 {
        if loader == 0 {
            return E_INVALIDARG;
        }
        let loader = unsafe { Reference::new(loader) };
        let mut known = self.0.lock();
        if known.contains(&loader) {
            drop(known);
            return REGISTERED;
        }
        known.push(loader);
        S_OK
    }

    pub fn remove(&self, loader: u64) -> i32 {
        let mut known = self.0.lock();
        let Some(at) = known.iter().position(|one| **one == loader) else {
            return E_INVALIDARG;
        };
        let _gone = known.swap_remove(at);
        drop(known);
        S_OK
    }

    pub fn has(&self, loader: u64) -> bool {
        self.0.lock().iter().any(|one| **one == loader)
    }
}

/// `CreateCustomFontFileReference`.
pub unsafe fn custom_file(key: &[u8], loader: u64) -> Result<u64, i32> {
    if !FILES.has(loader) {
        return Err(E_INVALIDARG);
    }
    Ok(reference(unsafe { Reference::new(loader) }, key.to_vec()))
}

/// The fonts of the files that an `IDWriteFontCollectionLoader` keeps stating.
pub unsafe fn custom_fonts(
    factory: u64,
    loader: u64,
    key: *const u8,
    size: u32,
) -> Result<Vec<&'static Font>, i32> {
    type Start = unsafe extern "system" fn(u64, u64, *const u8, u32, *mut u64) -> i32;
    type Next = unsafe extern "system" fn(u64, *mut i32) -> i32;
    type Current = unsafe extern "system" fn(u64, *mut u64) -> i32;
    if !COLLECTIONS.has(loader) {
        return Err(E_INVALIDARG);
    }
    let mut fonts = Vec::new();
    unsafe {
        let mut files = 0;
        let start = method::<Start>(loader, 3);
        let status = start(loader, factory, key, size, &mut files);
        if status < 0 {
            return Err(status);
        }
        let files = Reference(files);
        loop {
            let (mut has_one, mut file) = (0, 0);
            let status = method::<Next>(*files, 3)(*files, &mut has_one);
            if status < 0 {
                return Err(status);
            }
            if has_one == 0 {
                return Ok(fonts);
            }
            let status = method::<Current>(*files, 4)(*files, &mut file);
            if status < 0 {
                return Err(status);
            }
            // A file that is not valid is skipped.
            if let Ok(file) = file_of(file) {
                fonts.extend(Font::all(file));
            }
            release(file);
        }
    }
}

// --- Compressed files for web pages ---

/// `DWRITE_CONTAINER_TYPE`.
const WOFF: u32 = 1;
const WOFF2: u32 = 2;

pub fn container(data: &[u8]) -> u32 {
    match data.get(..4) {
        Some(b"wOFF") => WOFF,
        Some(b"wOF2") => WOFF2,
        _ => 0,
    }
}

/// Gives the normal file that a WOFF one carries inside.
pub unsafe fn unpack(kind: u32, data: &[u8], target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    let plain = match (kind, container(data)) {
        (WOFF, WOFF) => woff::unpack(data),
        (WOFF2, WOFF2) => woff::unpack_2(data),
        (WOFF | WOFF2, _) => None,
        _ => return E_INVALIDARG,
    };
    let Some(plain) = plain else {
        return BAD_FILE;
    };
    let file = File::new(plain, Reference(memory_loader()), Vec::new(), 0);
    unsafe { *target = Stream::create(&STREAM_TABLE, file) };
    S_OK
}
