//! The registry on disk, and how processes share it.
//!
//! They are journals: `C:\Windows\System32\config\registro.0` starts with a copy of everything and
//! continues with the changes, one after another. Each process has in memory all that it can use and,
//! before each operation, reads the changes that the others have added. A named mutex ensures
//! that only one is looking or writing.
//!
//! What belongs to each user goes in a journal of its own, in `config\users\<number>`, which the
//! others cannot read. It is not in the folder of the user because `regserver.exe`, which can do
//! everything, writes it: there, a link could make it write anywhere. Up to version 2 there was only
//! one user and a single journal. With the first change, what belonged to that user is written apart
//! and then the rest, in version 3: until that one is whole, the old one is still valid, so a power
//! cut in between loses nothing.
//!
//! ```text
//! header     "windrost registro 3", generation (8 bytes), checksum (8 bytes)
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
//! write the file, does not lie: `regserver.exe` writes for them (see `broker.rs`). Version 1 did
//! not have it; it is read all the same.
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
    CURRENT_VERSION, Change, NT_VERSION, Part, Tree, VISUAL_C, VISUAL_C_RUNTIME, Value, decode,
};
use super::{SZ, broker, to_bytes, zone};
use crate::file::{
    CreateDirectoryW, DeleteFileW, FlushFileBuffers, Handle, Request, open, query, set,
};
use crate::module::program_path;
use crate::native::{RtlGetCurrentTransaction, RtlNtStatusToDosError, RtlSetCurrentTransaction};
use crate::overlapped::{Overlapped, ReadFile, WriteFile};
use crate::security;
use crate::sync::{
    CreateEventW, CreateMutexW, INFINITE, OpenEventW, ReleaseMutex, ResetEvent, Security, SetEvent,
    WaitForSingleObject,
};
use crate::{FALSE, GetLastError, SetLastError, TRUE, time};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::access;
use comun::date::UNITS_PER_SECOND;
use comun::keeper::REGISTRY_MUTEX;
use comun::nt::{CURRENT_PROCESS, FileStandardInformation, Status, file, integrity, rights};
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const FOLDER: &str = r"C:\Windows\System32\config";

const MAGICS: [&[u8; 16]; 3] = [
    // Without authors.
    b"mi-os registro 1",
    // With what belongs to the user among the rest.
    b"mi-os registro 2",
    b"mi-os registro 3",
];
/// The version that is written. Nothing can be added to the others: the windrost that wrote them would
/// not understand it.
const VERSION: u32 = MAGICS.len() as u32;
const HEADER: usize = 32;
/// What goes before the changes of a block.
const PREFIX: usize = 12;
/// The file grows in steps of this size: almost no write has to touch the file table of the disk.
const STEP: usize = 64 << 10;
/// How much is read at once when looking for changes made by others.
const PEEK: usize = 4096;

/// A Win32 error.
type Result<T = ()> = core::result::Result<T, u32>;

/// Point of a journal up to which it has been read.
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
    version: u32,
}

impl Position {
    const NONE: Self = Self {
        file: 0,
        generation: 0,
        end: 0,
        sum: 0,
        base: 0,
        version: VERSION,
    };
}

pub struct Store {
    pub tree: Tree,
    /// That of what all share, and that of what belongs to the user.
    positions: [Position; 2],
    /// If not, it all has to be read.
    loaded: bool,
    /// This program does not have the rights of an administrator: it reads without the mutex, which
    /// it does not need because what is halfway written does not match its checksum, and others
    /// write for it.
    only_reads: bool,
    /// It is not the real one, but how a transaction sees it.
    pub deal: Option<Arc<Deal>>,
    /// The changes to add to the transaction.
    pending: Vec<Change>,
}

impl Store {
    const NEW: Self = Self {
        tree: Tree::empty(),
        positions: [Position::NONE; 2],
        loaded: false,
        only_reads: false,
        deal: None,
        pending: Vec::new(),
    };
}

static STORE: Lock<Store> = Lock::new(Store::NEW);
/// Those of the users for whom `regserver.exe` writes, by their number.
static OTHERS: Lock<BTreeMap<u32, Store>> = Lock::new(BTreeMap::new());

const PARTS: [Part; 2] = [Part::Machine, Part::User];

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

/// Where the journal of a part is. Of a user, by the last part of its identifier.
fn folder_of(part: Part, user: &[u8]) -> String {
    match part {
        Part::Machine => FOLDER.into(),
        Part::User => alloc::format!(
            r"{FOLDER}\users\{}",
            accounts::id_of(user).unwrap_or(accounts::FIRST)
        ),
    }
}

/// One of its two files, with a null at the end.
fn path_of(part: Part, user: &[u8], index: usize) -> Vec<u16> {
    terminated(&alloc::format!(
        r"{}\registro.{index}",
        folder_of(part, user)
    ))
}

/// Opens one for reading. `None` if it does not exist.
fn open_file(path: &[u16]) -> Result<Option<Handle>> {
    let request = Request {
        access: file::GENERIC_READ,
        attributes: 0,
        share: file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE,
        disposition: file::OPEN,
        options: file::NON_DIRECTORY_FILE,
    };
    // SAFETY: the path ends in a null.
    match unsafe { open(path.as_ptr(), &request) } {
        Ok((handle, _)) => Ok(Some(handle)),
        Err(Status::OBJECT_NAME_NOT_FOUND | Status::OBJECT_PATH_NOT_FOUND) => Ok(None),
        // Any other error does not mean that the registry is empty.
        Err(status) => Err(to_error(status)),
    }
}

fn open_to_write(path: &[u16], disposition: u32) -> Result<Handle> {
    let request = Request {
        access: file::GENERIC_WRITE,
        attributes: file::ATTRIBUTE_NORMAL,
        share: file::SHARE_READ,
        disposition,
        options: file::NON_DIRECTORY_FILE,
    };
    // SAFETY: the path ends in a null.
    let opened = unsafe { open(path.as_ptr(), &request) };
    opened.map(|(handle, _)| handle).map_err(to_error)
}

/// If it cannot be done, no matter: it has a lower generation than the valid one.
fn delete(path: &[u16]) {
    // SAFETY: the path ends in a null.
    unsafe { DeleteFileW(path.as_ptr()) };
}

/// Creates the folder of a part, if it is not there. Each user can only read its own. The programs
/// that have been confined, or restricted, still have to be able to do it on top of being of that user.
fn create_folder(part: Part, user: &[u8]) -> Result {
    let create = |path: &str, rules: Option<&str>| -> Result {
        const EXISTS: u32 = 183;
        let mut descriptor = ptr::null_mut();
        // SAFETY: the texts end in a null, and the descriptor is freed here.
        unsafe {
            if let Some(rules) = rules {
                let convert =
                    crate::descriptor::ConvertStringSecurityDescriptorToSecurityDescriptorW;
                let rules = terminated(rules);
                last_error(
                    convert(rules.as_ptr(), 1, &mut descriptor, ptr::null_mut()),
                    (),
                )?;
            }
            let security = Security::new(descriptor as u64);
            let given = rules.map_or(ptr::null(), |_| &raw const security);
            let made = last_error(CreateDirectoryW(terminated(path).as_ptr(), given), ());
            crate::memory::LocalFree(descriptor.cast());
            match made {
                Err(EXISTS) => Ok(()),
                made => made,
            }
        }
    };
    create(FOLDER, None)?;
    if part == Part::Machine {
        return Ok(());
    }
    create(&alloc::format!(r"{FOLDER}\users"), None)?;
    let who = security::text_of(user);
    let rules = alloc::format!(
        "O:SYG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;{who})(A;OICI;FRFX;;;RC)\
         (A;OICI;FRFX;;;AC)(A;OICI;FRFX;;;S-1-15-2-2)"
    );
    create(&folder_of(part, user), Some(&rules))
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

fn header(version: u32, generation: u64) -> Vec<u8> {
    let mut header = MAGICS[version as usize - 1].to_vec();
    header.extend(generation.to_le_bytes());
    let check = sum(SUM_START, &header);
    header.extend(check.to_le_bytes());
    header
}

/// Generation and checksum of a header, if it is correct, and its version.
fn parse_header(data: &[u8]) -> Option<(u64, u64, u32)> {
    let generation = u64::from_le_bytes(data.get(16..24)?.try_into().ok()?);
    let check = u64::from_le_bytes(data.get(24..HEADER)?.try_into().ok()?);
    let version = (1..=VERSION).find(|&version| data[..HEADER] == header(version, generation))?;
    Some((generation, check, version))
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
fn factory(user: &[u8]) -> Tree {
    let mut tree = Tree::new(user);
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
fn load(path: &[u16], file: usize) -> Result<Option<(Vec<Change>, Position)>> {
    let Some(handle) = open_file(path)? else {
        return Ok(None);
    };
    let data = read(&handle, 0, file_size(&handle)?)?;
    let Some((generation, mut check, version)) = parse_header(&data) else {
        return Ok(None);
    };
    let (mut all, mut end, mut base) = (Vec::new(), HEADER, 0);
    while let Some((changes, after)) = parse_block(&data[end..], check) {
        all.extend(changes);
        end += block_size(&data[end..]).unwrap_or(0);
        check = after;
        if base == 0 {
            base = end;
        }
    }
    let position = Position {
        file,
        generation,
        end,
        sum: check,
        base,
        version,
    };
    Ok((base != 0).then_some((all, position)))
}

/// What the journal of a part has, from the one of its two files that is valid. Nothing if there is
/// none.
fn load_part(part: Part, user: &[u8], only_reads: bool) -> Result<(Vec<Change>, Position)> {
    let paths = [0, 1].map(|index| path_of(part, user, index));
    let mut found = (load(&paths[0], 0)?, load(&paths[1], 1)?);
    // Without the mutex, the first one may not have been written yet when it was looked at, and
    // the other one may already have been deleted.
    if only_reads && found.0.is_none() && found.1.is_none() {
        found.0 = load(&paths[0], 0)?;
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
            if !only_reads {
                delete(&paths[old.1.file]);
            }
            Some(best)
        }
        (a, b) => a.or(b),
    };
    Ok(best.unwrap_or((Vec::new(), Position::NONE)))
}

/// Whether what belongs to that user is among the rest.
fn is_together(machine: &Position, user: &[u8]) -> bool {
    machine.version < VERSION && user == access::USER
}

impl Store {
    fn position(&self, part: Part) -> &Position {
        &self.positions[part as usize]
    }

    /// Where that part is written now.
    fn journal(&self, part: Part) -> Part {
        match is_together(self.position(Part::Machine), &self.tree.user) {
            true => Part::Machine,
            false => part,
        }
    }

    fn path(&self, part: Part) -> Vec<u16> {
        path_of(part, &self.tree.user, self.position(part).file)
    }

    /// Name of the event waited on by those who want to know about changes from this point on.
    fn event(&self, part: Part) -> Vec<u16> {
        let part = self.journal(part);
        let Position {
            generation, end, ..
        } = *self.position(part);
        let user = match part {
            Part::Machine => 0,
            Part::User => accounts::id_of(&self.tree.user).unwrap_or(0),
        };
        // That of what all share starts as `keeper::REGISTRY_EVENTS` says.
        terminated(&alloc::format!(
            "mi-os.registro.{user:x}.{generation:x}.{end:x}"
        ))
    }

    /// Brings the memory up to date with what other processes have written.
    fn refresh(&mut self) -> Result {
        if self.loaded && self.read_new(Part::Machine)? {
            let is_same = self.journal(Part::User) == Part::Machine || self.read_new(Part::User)?;
            if is_same {
                return Ok(());
            }
        }
        self.loaded = false;
        let user = core::mem::take(&mut self.tree.user);
        let result = self.load_all(&user);
        // It has to be known whose it is even if it could not be read.
        self.tree.user = user;
        result
    }

    fn load_all(&mut self, user: &[u8]) -> Result {
        let (changes, machine) = load_part(Part::Machine, user, self.only_reads)?;
        let mut tree = factory(user);
        tree.apply_all(Part::Machine, changes);
        if machine.version < VERSION {
            tree.set_user_apart();
        }
        let mut own = Position::NONE;
        if !is_together(&machine, user) {
            if machine.version < VERSION {
                // What there is there is of another one.
                tree.clear_user();
            }
            own = match load_part(Part::User, user, self.only_reads) {
                Ok((changes, own)) => {
                    tree.apply_all(Part::User, changes);
                    own
                }
                // One that has been left without the rights of its own user.
                Err(crate::error::ACCESS_DENIED) if self.only_reads => Position::NONE,
                Err(error) => return Err(error),
            };
        }
        (self.tree, self.positions) = (tree, [machine, own]);
        for part in PARTS {
            if self.tree.boot(part) != boot() {
                self.tree.remove_volatile(part);
            }
        }
        self.loaded = true;
        Ok(())
    }

    /// Reads the new blocks. Returns whether the file is still the same.
    fn read_new(&mut self, part: Part) -> Result<bool> {
        let mut position = *self.position(part);
        if position.generation == 0 {
            for index in [0, 1] {
                match open_file(&path_of(part, &self.tree.user, index)) {
                    Ok(None) => {}
                    Err(crate::error::ACCESS_DENIED) if self.only_reads && part == Part::User => {}
                    found => return found.map(|_| false),
                }
            }
            return Ok(true);
        }
        let Some(handle) = open_file(&self.path(part))? else {
            return Ok(false);
        };
        let found = parse_header(&read(&handle, 0, HEADER)?);
        if found.is_none_or(|(generation, ..)| generation != position.generation) {
            return Ok(false);
        }
        let mut data = read(&handle, position.end, PEEK)?;
        let mut at = 0;
        loop {
            // What is read may end in the middle of the next one, and even in the middle of its
            // size.
            let needed = block_size(&data[at..]).unwrap_or(PREFIX);
            if data.len() - at < needed {
                let count = needed.max(PEEK);
                if position.end + needed > file_size(&handle)? {
                    return Ok(true);
                }
                data = read(&handle, position.end, count)?;
                at = 0;
                if data.len() < needed {
                    return Ok(true);
                }
                // If the size was not visible before, `needed` was not that of the block.
                continue;
            }
            let Some((changes, check)) = parse_block(&data[at..], position.sum) else {
                return Ok(true);
            };
            self.tree.apply_all(part, changes);
            at += needed;
            position.end += needed;
            position.sum = check;
            self.positions[part as usize] = position;
        }
    }

    /// The registry as a transaction sees it.
    pub fn of_deal(tree: Tree, deal: Arc<Deal>) -> Self {
        Self {
            tree,
            positions: [Position::NONE; 2],
            loaded: true,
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
        self.commit_as(program_path(), &security::who().user, changes)
    }

    /// The same, for that program of that user.
    pub fn commit_as(&mut self, program: &[u16], user: &[u8], changes: Vec<Change>) -> Result {
        super::transacted::announce(&self.tree, &changes)?;
        if self.position(Part::Machine).version < VERSION {
            self.separate()?;
        }
        let user: Vec<u16> = security::text_of(user).encode_utf16().collect();
        let (mut shared, mut own) = (Vec::new(), Vec::new());
        for change in changes {
            let part = change
                .subject()
                .map_or(Part::Machine, |id| self.tree.part(id));
            match part {
                Part::Machine => shared.push(change),
                Part::User => own.push(change),
            }
        }
        for (part, changes) in [(Part::User, own), (Part::Machine, shared)] {
            if !changes.is_empty() {
                self.save_part(part, program, &user, changes)?;
            }
        }
        Ok(())
    }

    /// Does something that changes the point where a journal is, and lets those who wait know.
    fn notifying(&mut self, part: Part, act: impl FnOnce(&mut Self) -> Result) -> Result {
        // Notification is done before writing: whoever wakes up will not be able to look until the
        // mutex is released, and this way an interruption in between leaves nobody without
        // notification. SAFETY: the name ends in a null.
        let event = unsafe { OpenEventW(rights::MODIFY, FALSE, self.event(part).as_ptr()) };
        if event != 0 {
            SetEvent(event);
        }
        let result = act(self);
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

    fn save_part(
        &mut self,
        part: Part,
        program: &[u16],
        user: &[u16],
        changes: Vec<Change>,
    ) -> Result {
        let mut all = Vec::new();
        if self.tree.boot(part) != boot() {
            all.push(Change::Boot(boot()));
        }
        all.extend(self.tree.sign(part, time::now(), program, user));
        all.extend(changes);
        self.notifying(part, |store| store.save(part, all))
    }

    fn save(&mut self, part: Part, changes: Vec<Change>) -> Result {
        let mut position = *self.position(part);
        let mut block = Vec::new();
        let check = put_block(&mut block, position.sum, &changes);
        self.tree.apply_all(part, changes);
        let end = position.end + block.len();
        if position.generation == 0 || end > 2 * position.base + STEP {
            return self.start_file(part);
        }
        let handle = open_to_write(&self.path(part), file::OPEN)?;
        if end > file_size(&handle)? {
            let size = end.next_multiple_of(STEP) as i64;
            set(handle.0, file::END_OF_FILE_INFORMATION, size).map_err(to_error)?;
        }
        write(&handle, position.end, &block)?;
        (position.end, position.sum) = (end, check);
        self.positions[part as usize] = position;
        Ok(())
    }

    /// Writes apart what belongs to the user that windrost comes with, and then the rest without it.
    /// This may be the registry of another one.
    fn separate(&mut self) -> Result {
        let mut old = Self {
            tree: Tree::empty(),
            ..Self::NEW
        };
        old.tree.user = access::USER.to_vec();
        old.refresh()?;
        // There may be one that did not get to be valid: it is written over.
        old.positions[Part::User as usize] = Position::NONE;
        old.start_file(Part::User)?;
        old.flush_part(Part::User)?;
        old.notifying(Part::Machine, |old| old.start_file(Part::Machine))?;
        old.flush_part(Part::Machine)?;
        self.loaded = false;
        self.refresh()
    }

    /// The one of before, where what belongs to the user can be read by the others, does not wait for
    /// the first change. If it cannot be written, it goes on as it was.
    fn separate_old(&mut self) -> Result {
        static IS_TRIED: AtomicBool = AtomicBool::new(false);
        let is_old = self.position(Part::Machine).version < VERSION;
        if !is_old || IS_TRIED.swap(true, Ordering::Relaxed) || self.separate().is_ok() {
            return Ok(());
        }
        self.loaded = false;
        self.refresh()
    }

    /// Starts another file with a copy of what is in memory.
    fn start_file(&mut self, part: Part) -> Result {
        let before = *self.position(part);
        // The time avoids repeating a generation if someone deletes the files.
        let generation = (before.generation + 1).max(time::now() as u64);
        let first = before.generation == 0;
        let index = if first { 0 } else { 1 - before.file };
        let mut data = header(VERSION, generation);
        let (_, check, _) = parse_header(&data).unwrap_or_default();
        self.tree.forget_names();
        let check = put_block(&mut data, check, &self.tree.snapshot(part));
        let end = data.len();
        data.resize((end + 1).next_multiple_of(STEP), 0);
        if first {
            create_folder(part, &self.tree.user)?;
        }
        let path = |index| path_of(part, &self.tree.user, index);
        let handle = open_to_write(&path(index), file::OVERWRITE_IF)?;
        write(&handle, 0, &data)?;
        drop(handle);
        // The kernel does not secure this deletion before what has just been written.
        delete(&path(1 - index));
        self.positions[part as usize] = Position {
            file: index,
            generation,
            end,
            sum: check,
            base: end,
            version: VERSION,
        };
        Ok(())
    }

    /// The point up to which it has been read, for telling whether another program has read the
    /// same.
    pub fn point(&self) -> [u64; 4] {
        let [machine, own] = self.positions;
        [
            machine.generation,
            machine.end as u64,
            own.generation,
            own.end as u64,
        ]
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
        PARTS.into_iter().try_for_each(|part| self.flush_part(part))
    }

    fn flush_part(&self, part: Part) -> Result {
        if self.position(part).generation == 0 {
            return Ok(());
        }
        let handle = open_to_write(&self.path(part), file::OPEN)?;
        last_error(FlushFileBuffers(handle.0), ())
    }

    /// Event that is set with the next change of that part, whatever it is about.
    pub fn next_change(&self, part: Part) -> Result<Handle> {
        /// Whoever gets there first creates it, and it may be of another user: the rest can only wait
        /// for it. `D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x100000;;;WD)`, with no owner or group.
        const DESCRIPTOR: [u8; 92] = {
            let mut all = [0; 92];
            let parts: [(usize, &[u8]); 5] = [
                // Version, that it has a list and is a single block, and where the list is.
                (
                    0,
                    &[
                        1, 0, 4, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0,
                    ],
                ),
                // The list: its version, size and number of rules.
                (20, &[2, 0, 72, 0, 3, 0, 0, 0]),
                (
                    28,
                    &[
                        0, 0, 20, 0, 0, 0, 0, 0x10, 1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0,
                    ],
                ),
                (
                    48,
                    &[
                        0, 0, 24, 0, 0, 0, 0, 0x10, 1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 32, 2, 0,
                        0,
                    ],
                ),
                (
                    72,
                    &[
                        0, 0, 20, 0, 0, 0, 0x10, 0, 1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0,
                    ],
                ),
            ];
            let mut which = 0;
            while which < parts.len() {
                let (start, part) = parts[which];
                let mut at = 0;
                while at < part.len() {
                    all[start + at] = part[at];
                    at += 1;
                }
                which += 1;
            }
            all
        };
        let security = Security::new(DESCRIPTOR.as_ptr() as u64);
        // SAFETY: the name ends in a null, and the descriptor is whole.
        let event = unsafe {
            let name = self.event(part);
            match CreateEventW(&security, TRUE, FALSE, name.as_ptr()) {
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

/// Whose `HKEY_CURRENT_USER` a program of that user has. What the system does on its own goes with
/// the user that windrost comes with.
fn owner(user: &[u8]) -> &[u8] {
    match accounts::id_of(user) {
        Some(_) => user,
        None => access::USER,
    }
}

/// Uses the registry, already up to date and without any other thread or process being able to
/// touch it.
pub fn with<T>(action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    let mut store = STORE.lock();
    let user = own_user();
    // What is open would stop being what it was.
    let is_free = || super::HANDLES.lock().open.is_empty();
    if store.tree.user != user && (store.tree.user.is_empty() || is_free()) {
        store.tree.user = user;
        store.loaded = false;
        SWITCHES.fetch_add(1, Ordering::Relaxed);
    }
    with_store(&mut store, action)
}

/// How many times what this program sees has started being of another user.
pub static SWITCHES: AtomicU32 = AtomicU32::new(0);

/// It is always that of the program, even if the thread acts for another one. Those of the system
/// follow whoever has signed in: their windows are for them.
fn own_user() -> Vec<u8> {
    /// That of the others does not change.
    static OWN: Lock<Option<Vec<u8>>> = Lock::new(None);
    if let Some(own) = &*OWN.lock() {
        return own.clone();
    }
    let user = match security::who_of_process(CURRENT_PROCESS) {
        Ok(who) if who.level < integrity::SYSTEM => {
            let own = owner(&who.user).to_vec();
            *OWN.lock() = Some(own.clone());
            own
        }
        _ => security::session_user(),
    };
    owner(&user).to_vec()
}

/// The same, as the programs of that user see it.
pub fn with_user<T>(user: &[u8], action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    let user = owner(user);
    let mut others = OTHERS.lock();
    let id = accounts::id_of(user).unwrap_or(accounts::FIRST);
    let store = others.entry(id).or_insert(Store::NEW);
    if store.tree.user.is_empty() {
        store.tree.user = user.to_vec();
    }
    with_store(store, action)
}

fn with_store<T>(store: &mut Store, action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    // Its files are not part of the transaction of the thread.
    // SAFETY: they only take a handle.
    let transaction = unsafe { RtlGetCurrentTransaction() };
    unsafe { RtlSetCurrentTransaction(0) };
    // These functions return the error, and do not change that of `GetLastError`.
    let before = GetLastError();
    let result = locked(store, action);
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
    static MUTEX: Lock<u64> = Lock::new(0);
    let mutex = {
        let mut mutex = MUTEX.lock();
        if *mutex == 0 {
            let name = terminated(REGISTRY_MUTEX);
            // SAFETY: the name ends in a null.
            *mutex = unsafe { CreateMutexW(ptr::null(), FALSE, name.as_ptr()) };
            if *mutex == 0 {
                return Err(GetLastError());
            }
        }
        *mutex
    };
    match WaitForSingleObject(mutex, INFINITE) {
        WAIT_FAILED => return Err(GetLastError()),
        // It may have left a new file halfway through its first use.
        WAIT_ABANDONED => store.loaded = false,
        _ => {}
    }
    let result = store
        .refresh()
        .and_then(|()| store.separate_old())
        .and_then(|()| action(store));
    ReleaseMutex(mutex);
    result
}
