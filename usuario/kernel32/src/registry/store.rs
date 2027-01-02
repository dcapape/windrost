//! The registry on disk, and how processes share it.
//!
//! It is a journal: `C:\Windows\System32\config\registro.0` starts with a copy of everything and
//! continues with the changes, one after another. Each process has the whole registry in memory
//! and, before each operation, reads the changes that the others have added. A named mutex ensures
//! that only one is looking or writing.
//!
//! ```text
//! header     "windrost registro 2", generation (8 bytes), checksum (8 bytes)
//! block      size (4 bytes), checksum (8 bytes), changes (see `tree.rs`)
//! block      …
//! zeros      up to the end of the file: room for the next ones
//! ```
//!
//! The changes of an operation go in a single block, so either all or none are made. The checksum
//! of each block starts from that of the previous one: an incomplete one, or the remains of an
//! older one, do not match, and the journal is considered finished there. That is why an
//! interrupted write only loses what was being written.
//!
//! Each block starts by saying the date, the program and the user of its changes, and this is how
//! it is known who created and who changed each key and each value. It is recorded by the process
//! itself, which is the one that writes the file: it serves as guidance, not as proof against a
//! program that lies. That of the programs without the rights of an administrator, which cannot
//! write the file, does not lie: `regserver.exe` writes for them (see `broker.rs`). Version 1 did not have it; it is read all the same, and with the first write
//! it becomes version 2.
//!
//! The kernel secures what is written on disk every second, and in order: folders and sizes never
//! arrive before the contents. A power cut can lose that last second, except for what is secured
//! with `RegFlushKey`.
//!
//! When the journal grows too much another one is started, with an up-to-date copy, in
//! `registro.1`, and the next time it goes back to `registro.0`. The old one is deleted after
//! writing the new one entirely, so there is always one that is valid. If both remain, the valid
//! one is the one that is correct and has the highest generation.
//!
//! Without files, the registry only has the factory contents: the fixed keys, the time zone and the
//! Visual C++ package. The first write creates the first one.

use super::transacted::Deal;
use super::tree::{
    CURRENT_VERSION, Change, NT_VERSION, Tree, VISUAL_C, VISUAL_C_RUNTIME, Value, decode,
};
use super::{SZ, broker, to_bytes, zone};
use crate::file::{
    CreateDirectoryW, DeleteFileW, FlushFileBuffers, Handle, Request, open, query, set,
};
use crate::module::program_path;
use crate::native::{RtlGetCurrentTransaction, RtlNtStatusToDosError, RtlSetCurrentTransaction};
use crate::overlapped::{Overlapped, ReadFile, WriteFile};
use crate::security::{self, USER_TEXT};
use crate::sync::{
    CreateEventW, CreateMutexW, INFINITE, OpenEventW, ReleaseMutex, ResetEvent, SetEvent,
    WaitForSingleObject,
};
use crate::{FALSE, GetLastError, SetLastError, TRUE, time};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::date::UNITS_PER_SECOND;
use comun::keeper::REGISTRY_MUTEX;
use comun::nt::{FileStandardInformation, Status, file, integrity, rights};
use comun::user::Lock;
use core::ptr;

const FOLDER: &str = r"C:\Windows\System32\config";
const FILES: [&str; 2] = [
    r"C:\Windows\System32\config\registro.0",
    r"C:\Windows\System32\config\registro.1",
];

const MAGIC: &[u8; 16] = b"mi-os registro 2";
/// Without authors. Nothing can be added to it: the windrost that wrote it would not understand it.
const OLD_MAGIC: &[u8; 16] = b"mi-os registro 1";
const HEADER: usize = 32;
/// What goes before the changes of a block.
const PREFIX: usize = 12;
/// The file grows in steps of this size: almost no write has to touch the file table of the disk.
const STEP: usize = 64 << 10;
/// How much is read at once when looking for changes made by others.
const PEEK: usize = 4096;

/// A Win32 error.
type Result<T = ()> = core::result::Result<T, u32>;

/// Point of the journal up to which it has been read.
#[derive(Clone, Copy, Default, PartialEq)]
struct Position {
    /// Which of the two files.
    file: usize,
    /// Zero if there is none.
    generation: u64,
    end: usize,
    /// That of the last block.
    sum: u64,
    /// Size of the copy with which the file starts.
    base: usize,
    /// It is version 1.
    old: bool,
}

pub struct Store {
    pub tree: Tree,
    position: Position,
    /// If not, it all has to be read.
    loaded: bool,
    mutex: u64,
    /// This program does not have the rights of an administrator: it reads without the mutex, which
    /// it does not need because what is halfway written does not match its checksum, and others
    /// write for it.
    only_reads: bool,
    /// It is not the real one, but how a transaction sees it.
    pub deal: Option<Arc<Deal>>,
    /// The changes to add to the transaction.
    pending: Vec<Change>,
}

static STORE: Lock<Store> = Lock::new(Store {
    tree: Tree::empty(),
    position: Position {
        file: 0,
        generation: 0,
        end: 0,
        sum: 0,
        base: 0,
        old: false,
    },
    loaded: false,
    mutex: 0,
    only_reads: false,
    deal: None,
    pending: Vec::new(),
});

/// 64-bit FNV-1a, starting from another checksum.
pub fn sum(start: u64, data: &[u8]) -> u64 {
    data.iter().fold(start, |sum, &byte| {
        (sum ^ byte as u64).wrapping_mul(0x0100_0000_01B3)
    })
}

pub const SUM_START: u64 = 0xCBF2_9CE4_8422_2325;

fn terminated(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Second in which the machine was turned on.
fn boot() -> i64 {
    (time::now() - time::uptime() + UNITS_PER_SECOND / 2) / UNITS_PER_SECOND
}

fn to_error(status: Status) -> u32 {
    // SAFETY: it has no requirements.
    unsafe { RtlNtStatusToDosError(status) }
}

fn last_error<T>(ok: i32, value: T) -> Result<T> {
    if ok == FALSE {
        return Err(GetLastError());
    }
    Ok(value)
}

/// Opens one of the two files for reading. `None` if it does not exist.
fn open_file(index: usize) -> Result<Option<Handle>> {
    let request = Request {
        access: file::GENERIC_READ,
        attributes: 0,
        share: file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE,
        disposition: file::OPEN,
        options: file::NON_DIRECTORY_FILE,
    };
    // SAFETY: the path ends in a null.
    match unsafe { open(terminated(FILES[index]).as_ptr(), &request) } {
        Ok((handle, _)) => Ok(Some(handle)),
        Err(Status::OBJECT_NAME_NOT_FOUND | Status::OBJECT_PATH_NOT_FOUND) => Ok(None),
        // Any other error does not mean that the registry is empty.
        Err(status) => Err(to_error(status)),
    }
}

fn open_to_write(index: usize, disposition: u32) -> Result<Handle> {
    let request = Request {
        access: file::GENERIC_WRITE,
        attributes: file::ATTRIBUTE_NORMAL,
        share: file::SHARE_READ,
        disposition,
        options: file::NON_DIRECTORY_FILE,
    };
    // SAFETY: the path ends in a null.
    let opened = unsafe { open(terminated(FILES[index]).as_ptr(), &request) };
    opened.map(|(handle, _)| handle).map_err(to_error)
}

/// If it cannot be done, no matter: it has a lower generation than the valid one.
fn delete(index: usize) {
    // SAFETY: the path ends in a null.
    unsafe { DeleteFileW(terminated(FILES[index]).as_ptr()) };
}

fn file_size(handle: &Handle) -> Result<usize> {
    let information = query::<FileStandardInformation>(handle.0, file::STANDARD_INFORMATION);
    Ok(information.map_err(to_error)?.end_of_file as usize)
}

/// Reads whatever there is, which may be less than requested.
fn read(handle: &Handle, offset: usize, count: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(count)
        .map_err(|_| crate::error::NOT_ENOUGH_MEMORY)?;
    data.resize(count, 0);
    let mut done = 0;
    // SAFETY: the pointers are valid during the call.
    let ok = unsafe {
        let at = &mut Overlapped::at(offset as i64);
        ReadFile(handle.0, data.as_mut_ptr(), count as u32, &mut done, at)
    };
    const HANDLE_EOF: u32 = 38;
    if ok == FALSE && GetLastError() != HANDLE_EOF {
        return Err(GetLastError());
    }
    data.truncate(done as usize);
    Ok(data)
}

fn write(handle: &Handle, offset: usize, data: &[u8]) -> Result {
    let mut done = 0;
    // SAFETY: the pointers are valid during the call.
    let ok = unsafe {
        let at = &mut Overlapped::at(offset as i64);
        WriteFile(handle.0, data.as_ptr(), data.len() as u32, &mut done, at)
    };
    last_error(ok, ())
}

/// Appends a block to `target` and returns its checksum.
fn put_block(target: &mut Vec<u8>, before: u64, changes: &[Change]) -> u64 {
    let start = target.len();
    target.extend([0; PREFIX]);
    for change in changes {
        change.encode(target);
    }
    let size = (target.len() - start - PREFIX) as u32;
    let after = sum(sum(before, &size.to_le_bytes()), &target[start + PREFIX..]);
    target[start..start + 4].copy_from_slice(&size.to_le_bytes());
    target[start + 4..start + PREFIX].copy_from_slice(&after.to_le_bytes());
    after
}

fn header(magic: &[u8; 16], generation: u64) -> Vec<u8> {
    let mut header = magic.to_vec();
    header.extend(generation.to_le_bytes());
    let check = sum(SUM_START, &header);
    header.extend(check.to_le_bytes());
    header
}

/// Generation and checksum of a header, if it is correct, and whether it is version 1.
fn parse_header(data: &[u8]) -> Option<(u64, u64, bool)> {
    let generation = u64::from_le_bytes(data.get(16..24)?.try_into().ok()?);
    let check = u64::from_le_bytes(data.get(24..HEADER)?.try_into().ok()?);
    let matches = |magic| data[..HEADER] == header(magic, generation);
    let old = matches(OLD_MAGIC);
    (old || matches(MAGIC)).then_some((generation, check, old))
}

/// Whole size of the block with which this data starts, if there is one.
fn block_size(data: &[u8]) -> Option<usize> {
    let size = u32::from_le_bytes(*data.first_chunk()?);
    (size != 0).then_some(size as usize + PREFIX)
}

/// The first block of this data and its checksum, if it matches that of the previous one.
fn parse_block(data: &[u8], before: u64) -> Option<(Vec<Change>, u64)> {
    let block = data.get(..block_size(data)?)?;
    let check = u64::from_le_bytes(block[4..PREFIX].try_into().ok()?);
    let body = &block[PREFIX..];
    if sum(sum(before, &block[..4]), body) != check {
        return None;
    }
    Some((decode(body)?, check))
}

/// The registry as it is before anyone changes it.
fn factory() -> Tree {
    let mut tree = Tree::new();
    if let Some(zone) = crate::zone::initial() {
        for change in zone::changes(&zone) {
            tree.apply(change);
        }
    }
    for (name, text) in [
        ("DisplayName", "Visual C++ v14 (incluido en windrost)"),
        // Higher than the real ones: there is nothing to bring up to date.
        ("DisplayVersion", "14.99.0.0"),
        ("Publisher", "windrost"),
    ] {
        let (name, data) = (name.encode_utf16().collect(), terminated(text));
        let value = Value::new(name, SZ, to_bytes(&data));
        tree.apply(Change::Set(VISUAL_C, value));
    }
    // Some installers look for the folder of the programs here and not in the variables.
    for (name, text) in [
        ("ProgramFilesDir", r"C:\Program Files"),
        ("ProgramFilesDir (x86)", r"C:\Program Files (x86)"),
        ("ProgramW6432Dir", r"C:\Program Files"),
        ("CommonFilesDir", r"C:\Program Files\Common Files"),
        (
            "CommonFilesDir (x86)",
            r"C:\Program Files (x86)\Common Files",
        ),
        ("CommonW6432Dir", r"C:\Program Files\Common Files"),
    ] {
        let (name, data) = (name.encode_utf16().collect(), terminated(text));
        let value = Value::new(name, SZ, to_bytes(&data));
        tree.apply(Change::Set(CURRENT_VERSION, value));
    }
    version(&mut tree);
    tree.finish_factory();
    tree
}

/// Which Windows this is, and which Visual C++ package, as they are recorded there. Installers refuse to go
/// on without the first one, such as that of Wireshark.
fn version(tree: &mut Tree) {
    let [major, minor, build] = comun::nt::WINDOWS_VERSION;
    let build = alloc::format!("{build}");
    let mut text = |key, name: &str, text: &str| {
        let (name, data) = (name.encode_utf16().collect(), terminated(text));
        tree.apply(Change::Set(key, Value::new(name, SZ, to_bytes(&data))));
    };
    for (name, value) in [
        ("CurrentBuild", build.as_str()),
        ("CurrentBuildNumber", &build),
        // It has not changed since Windows 8.1.
        ("CurrentVersion", "6.3"),
        ("CurrentType", "Multiprocessor Free"),
        ("DisplayVersion", "22H2"),
        ("EditionID", "Professional"),
        ("InstallationType", "Client"),
        ("ProductName", "Windows 10 Pro"),
        ("ReleaseId", "2009"),
        ("SystemRoot", r"C:\Windows"),
    ] {
        text(NT_VERSION, name, value);
    }
    text(VISUAL_C_RUNTIME, "Version", "v14.99.0.0");
    for (key, name, value) in [
        (NT_VERSION, "CurrentMajorVersionNumber", major),
        (NT_VERSION, "CurrentMinorVersionNumber", minor),
        (VISUAL_C_RUNTIME, "Installed", 1),
        (VISUAL_C_RUNTIME, "Major", 14),
        (VISUAL_C_RUNTIME, "Minor", 99),
        (VISUAL_C_RUNTIME, "Bld", 0),
        (VISUAL_C_RUNTIME, "Rbld", 0),
    ] {
        let name = name.encode_utf16().collect();
        let value = Value::new(name, super::DWORD, value.to_le_bytes().to_vec());
        tree.apply(Change::Set(key, value));
    }
}

/// Reads one of the files from beginning to end. `None` if it does not exist or if the copy with
/// which it starts was never fully written.
fn load(index: usize) -> Result<Option<(Tree, Position)>> {
    let Some(handle) = open_file(index)? else {
        return Ok(None);
    };
    let data = read(&handle, 0, file_size(&handle)?)?;
    let Some((generation, mut check, old)) = parse_header(&data) else {
        return Ok(None);
    };
    let (mut tree, mut end, mut base) = (factory(), HEADER, 0);
    while let Some((changes, after)) = parse_block(&data[end..], check) {
        changes.into_iter().for_each(|change| tree.apply(change));
        end += block_size(&data[end..]).unwrap_or(0);
        check = after;
        if base == 0 {
            base = end;
        }
    }
    let position = Position {
        file: index,
        generation,
        end,
        sum: check,
        base,
        old,
    };
    Ok((base != 0).then_some((tree, position)))
}

impl Position {
    /// Name of the event waited on by those who want to know about changes from this point on.
    fn event(&self) -> Vec<u16> {
        let name = alloc::format!("mi-os.registro.{:x}.{:x}", self.generation, self.end);
        terminated(&name)
    }
}

impl Store {
    /// Brings the memory up to date with what other processes have written.
    fn refresh(&mut self) -> Result {
        if self.loaded && self.read_new()? {
            return Ok(());
        }
        self.loaded = false;
        let mut found = (load(0)?, load(1)?);
        // Without the mutex, the first one may not have been written yet when it was looked at, and
        // the other one may already have been deleted.
        if self.only_reads && found.0.is_none() && found.1.is_none() {
            found.0 = load(0)?;
        }
        let best = match found {
            (Some(a), Some(b)) => {
                let (best, old) = if a.1.generation > b.1.generation {
                    (a, b)
                } else {
                    (b, a)
                };
                // It was left by someone who did not get to finish switching files. Other processes
                // may still be reading it: this is how they find out that it is no longer valid.
                if !self.only_reads {
                    delete(old.1.file);
                }
                Some(best)
            }
            (a, b) => a.or(b),
        };
        (self.tree, self.position) = best.unwrap_or_else(|| (factory(), Position::default()));
        if self.tree.boot != boot() {
            self.tree.remove_volatile();
        }
        self.loaded = true;
        Ok(())
    }

    /// Reads the new blocks. Returns whether the file is still the same.
    fn read_new(&mut self) -> Result<bool> {
        if self.position.generation == 0 {
            return Ok(open_file(0)?.is_none() && open_file(1)?.is_none());
        }
        let Some(handle) = open_file(self.position.file)? else {
            return Ok(false);
        };
        let found = parse_header(&read(&handle, 0, HEADER)?);
        if found.is_none_or(|(generation, ..)| generation != self.position.generation) {
            return Ok(false);
        }
        let mut data = read(&handle, self.position.end, PEEK)?;
        let mut at = 0;
        loop {
            // What is read may end in the middle of the next one, and even in the middle of its
            // size.
            let needed = block_size(&data[at..]).unwrap_or(PREFIX);
            if data.len() - at < needed {
                let count = needed.max(PEEK);
                if self.position.end + needed > file_size(&handle)? {
                    return Ok(true);
                }
                data = read(&handle, self.position.end, count)?;
                at = 0;
                if data.len() < needed {
                    return Ok(true);
                }
                // If the size was not visible before, `needed` was not that of the block.
                continue;
            }
            let Some((changes, check)) = parse_block(&data[at..], self.position.sum) else {
                return Ok(true);
            };
            for change in changes {
                self.tree.apply(change);
            }
            at += needed;
            self.position.end += needed;
            self.position.sum = check;
        }
    }

    /// The registry as a transaction sees it.
    pub fn of_deal(tree: Tree, deal: Arc<Deal>) -> Self {
        Self {
            tree,
            position: Position::default(),
            loaded: true,
            mutex: 0,
            only_reads: true,
            deal: Some(deal),
            pending: Vec::new(),
        }
    }

    pub fn take_pending(&mut self) -> Vec<Change> {
        core::mem::take(&mut self.pending)
    }

    /// Makes some changes and saves them. If they cannot be saved, they are not made.
    pub fn commit(&mut self, changes: Vec<Change>) -> Result {
        if self.deal.is_some() {
            let mut data = Vec::new();
            changes.iter().for_each(|change| change.encode(&mut data));
            let copy = decode(&data).ok_or(crate::error::INVALID_DATA)?;
            copy.into_iter().for_each(|change| self.tree.apply(change));
            self.pending.extend(changes);
            return Ok(());
        }
        if self.only_reads {
            // `regserver.exe` can do more: it would not stop because of the transactions of others.
            super::transacted::announce(&self.tree, &changes)?;
            broker::ask(self, &changes)?;
            // It has to have what has just been written.
            return self.refresh();
        }
        self.commit_as(program_path(), changes)
    }

    /// The same, for that program.
    pub fn commit_as(&mut self, program: &[u16], changes: Vec<Change>) -> Result {
        super::transacted::announce(&self.tree, &changes)?;
        let mut all = Vec::new();
        if self.tree.boot != boot() {
            all.push(Change::Boot(boot()));
        }
        let user: Vec<u16> = USER_TEXT.encode_utf16().collect();
        all.extend(self.tree.sign(time::now(), program, &user));
        all.extend(changes);
        // Notification is done before writing: whoever wakes up will not be able to look until the
        // mutex is released, and this way an interruption in between leaves nobody without
        // notification. SAFETY: the name ends in a null.
        let event = unsafe { OpenEventW(rights::MODIFY, FALSE, self.position.event().as_ptr()) };
        if event != 0 {
            SetEvent(event);
        }
        let result = self.save(all);
        if result.is_err() {
            // Something that is not on disk may have been left in memory.
            self.loaded = false;
            if event != 0 {
                ResetEvent(event);
            }
        }
        if event != 0 {
            drop(Handle(event));
        }
        result
    }

    fn save(&mut self, changes: Vec<Change>) -> Result {
        let mut block = Vec::new();
        let check = put_block(&mut block, self.position.sum, &changes);
        for change in changes {
            self.tree.apply(change);
        }
        let end = self.position.end + block.len();
        let position = &self.position;
        if position.generation == 0 || position.old || end > 2 * position.base + STEP {
            return self.start_file();
        }
        let handle = open_to_write(self.position.file, file::OPEN)?;
        if end > file_size(&handle)? {
            let size = end.next_multiple_of(STEP) as i64;
            set(handle.0, file::END_OF_FILE_INFORMATION, size).map_err(to_error)?;
        }
        write(&handle, self.position.end, &block)?;
        (self.position.end, self.position.sum) = (end, check);
        Ok(())
    }

    /// Starts another file with a copy of what is in memory.
    fn start_file(&mut self) -> Result {
        // The time avoids repeating a generation if someone deletes the files.
        let generation = (self.position.generation + 1).max(time::now() as u64);
        let first = self.position.generation == 0;
        let index = if first { 0 } else { 1 - self.position.file };
        let mut data = header(MAGIC, generation);
        let (_, check, _) = parse_header(&data).unwrap_or_default();
        self.tree.forget_names();
        let check = put_block(&mut data, check, &self.tree.snapshot());
        let end = data.len();
        data.resize((end + 1).next_multiple_of(STEP), 0);
        if first {
            // If it already exists, it does not matter. SAFETY: the path ends in a null.
            unsafe { CreateDirectoryW(terminated(FOLDER).as_ptr(), ptr::null()) };
        }
        let handle = open_to_write(index, file::OVERWRITE_IF)?;
        write(&handle, 0, &data)?;
        drop(handle);
        // The kernel does not secure this deletion before what has just been written.
        delete(1 - index);
        self.position = Position {
            file: index,
            generation,
            end,
            sum: check,
            base: end,
            old: false,
        };
        Ok(())
    }

    /// The point up to which it has been read, for telling whether another program has read the
    /// same.
    pub fn point(&self) -> [u64; 2] {
        [self.position.generation, self.position.end as u64]
    }

    /// Waits until everything written is on disk.
    pub fn flush(&self) -> Result {
        // What a transaction has changed is not even there yet.
        if self.deal.is_some() {
            return Ok(());
        }
        if self.only_reads {
            return broker::ask(self, &[]);
        }
        if self.position.generation == 0 {
            return Ok(());
        }
        let handle = open_to_write(self.position.file, file::OPEN)?;
        last_error(FlushFileBuffers(handle.0), ())
    }

    /// Event that is set with the next change, whatever it is about.
    pub fn next_change(&self) -> Result<Handle> {
        // SAFETY: the name ends in a null.
        let event = unsafe {
            let name = self.position.event();
            match CreateEventW(ptr::null(), TRUE, FALSE, name.as_ptr()) {
                // It belongs to someone who is trusted more, but it can be waited for.
                0 => OpenEventW(rights::SYNCHRONIZE, FALSE, name.as_ptr()),
                event => event,
            }
        };
        last_error((event != 0) as i32, Handle(event))
    }
}

/// What the wait returns for a mutex of a process that ended without releasing it.
const WAIT_ABANDONED: u32 = 0x80;
const WAIT_FAILED: u32 = u32::MAX;

/// Uses the registry, already up to date and without any other thread or process being able to
/// touch it.
pub fn with<T>(action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    let mut store = STORE.lock();
    // Its files are not part of the transaction of the thread.
    // SAFETY: they only take a handle.
    let transaction = unsafe { RtlGetCurrentTransaction() };
    unsafe { RtlSetCurrentTransaction(0) };
    // These functions return the error, and do not change that of `GetLastError`.
    let before = GetLastError();
    let result = locked(&mut store, action);
    // SAFETY: the same.
    unsafe { RtlSetCurrentTransaction(transaction) };
    SetLastError(before);
    result
}

/// The same, for changing it. Without the rights of an administrator, another program may change it
/// before what this one wants arrives, and then it is done again.
pub fn change<T>(mut action: impl FnMut(&mut Store) -> Result<T>) -> Result<T> {
    const TRIES: u32 = 1000;
    for _ in 0..TRIES {
        match with(&mut action) {
            Err(broker::CHANGED) => {}
            result => return result,
        }
    }
    Err(crate::error::TIMEOUT)
}

fn locked<T>(store: &mut Store, action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    store.only_reads = security::level() < integrity::HIGH;
    if store.only_reads {
        return store.refresh().and_then(|()| action(store));
    }
    if store.mutex == 0 {
        let name = terminated(REGISTRY_MUTEX);
        // SAFETY: the name ends in a null.
        store.mutex = unsafe { CreateMutexW(ptr::null(), FALSE, name.as_ptr()) };
        if store.mutex == 0 {
            return Err(GetLastError());
        }
    }
    match WaitForSingleObject(store.mutex, INFINITE) {
        WAIT_FAILED => return Err(GetLastError()),
        // It may have left a new file halfway through its first use.
        WAIT_ABANDONED => store.loaded = false,
        _ => {}
    }
    let result = store.refresh().and_then(|()| action(store));
    ReleaseMutex(store.mutex);
    result
}
