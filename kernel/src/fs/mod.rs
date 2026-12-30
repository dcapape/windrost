//! File system: the `C:` drive and the open files.

mod ata;
mod dma;
mod fat;
mod journal;
mod watch;

use crate::port::Link;
use crate::println;
use crate::scheduler;
use crate::section::Body;
use crate::sync::Mutex;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::{DiskInformation, Status, file, link, notify};
use core::sync::atomic::{AtomicU64, Ordering};
pub use dma::{interrupt, is_busy};
use fat::Volume;
pub use fat::{Entry, FOLDER_LINK, LINK};
use watch::{Ended, Watch};

type Result<T = ()> = core::result::Result<T, Status>;

const READ_ACCESS: u32 = file::READ_DATA;
const WRITE_ACCESS: u32 = file::WRITE_DATA | file::APPEND_DATA;
/// Permissions that are taken into account when sharing a file.
const SHARED_ACCESS: u32 = READ_ACCESS | WRITE_ACCESS | file::DELETE;

/// How much the disk has worked since boot.
pub fn disk_usage() -> DiskInformation {
    ata::USAGE.information()
}

/// How often whatever has changed is saved to disk.
const SAVE_EVERY_MS: u64 = 1000;

/// What tells apart each time a file is opened.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

static FILES: Mutex<Option<Files>> = Mutex::new(None);

struct Files {
    volume: Volume,
    /// Open files; all the handles of one share this data.
    open: Vec<Shared>,
    /// The folders in which someone wants to know what changes.
    watches: Vec<Watch>,
    /// What they have to be told as soon as the disk is released.
    ended: Vec<Ended>,
}

struct Shared {
    entry: Entry,
    /// Path without the drive, with the case it has on disk.
    path: String,
    handles: Vec<Handle>,
    /// It will be deleted when the last handle is closed.
    delete_pending: bool,
    /// What is seen by those who have it in their memory.
    mapped: Weak<Body>,
}

struct Handle {
    id: u64,
    access: u32,
    share: u32,
    /// On closing it, the file is marked for deletion.
    delete_on_close: bool,
}

/// An open file or folder. It is closed when dropped.
pub struct OpenFile {
    id: u64,
    access: u32,
    pub position: Mutex<u64>,
    pub scan: Mutex<Option<Scan>>,
    pub link: Link,
}

/// A folder enumeration in progress.
pub struct Scan {
    entries: Vec<Entry>,
    next: usize,
}

/// Parameters of `NtCreateFile`.
pub struct OpenOptions {
    pub access: u32,
    pub share: u32,
    pub disposition: u32,
    pub options: u32,
    pub attributes: u32,
}

impl OpenOptions {
    pub const fn read_only() -> Self {
        Self {
            access: file::GENERIC_READ,
            share: file::SHARE_READ,
            disposition: file::OPEN,
            options: file::NON_DIRECTORY_FILE,
            attributes: 0,
        }
    }
}

/// Mounts the disk. Returns its capacity in bytes.
pub fn init() -> Result<u64> {
    let disk = ata::Disk::detect().ok_or(Status::NO_SUCH_FILE)?;
    let volume = Volume::mount(disk)?;
    let capacity = volume.capacity();
    *FILES.lock() = Some(Files::new(volume));
    scheduler::spawn("disco", scheduler::NORMAL, keep_saving).map_err(|_| Status::NO_MEMORY)?;
    Ok(capacity)
}

/// Changes are saved all at once every so often, not on each operation.
fn keep_saving() {
    let mut failing = false;
    loop {
        scheduler::sleep_ms(SAVE_EVERY_MS);
        let result = with_files(|files| files.volume.tick());
        if let Err(error) = result
            && !failing
        {
            println!("C: error {:#x} al guardar", error.0);
        }
        failing = result.is_err();
    }
}

/// Saves everything that has changed right now. Once it returns, nothing is lost even in a power
/// cut.
pub fn flush() -> Result {
    with_files(|files| files.volume.flush())
}

/// Whatever is wrong on the disk, for the tests.
pub fn check() -> Result<Vec<String>> {
    with_files(|files| files.volume.check())
}

/// Reads everything from disk again, as after a reboot.
pub fn remount() -> Result {
    remount_with(|_| {})
}

/// Like `remount`, and from then on the CPU moves the data. For the benchmarks.
pub fn remount_without_dma() -> Result {
    remount_with(ata::Disk::stop_dma)
}

/// Like `remount`, with a disk that stops answering over DMA. For the tests.
pub fn remount_silenced() -> Result {
    remount_with(ata::Disk::silence)
}

fn remount_with(change: impl FnOnce(&mut ata::Disk)) -> Result {
    let mut files = FILES.lock();
    let old = files.take().ok_or(Status::NO_SUCH_FILE)?;
    assert!(old.open.is_empty(), "quedan archivos abiertos");
    let mut disk = old.volume.unmount()?;
    change(&mut disk);
    let volume = Volume::mount(disk)?;
    *files = Some(Files::new(volume));
    Ok(())
}

/// Saves whatever is left to write and closes the disk for good, just before powering off: anyone
/// who tries to use it afterwards is left waiting. If it cannot be saved, everything stays as it
/// was.
pub fn shut_down() -> Result {
    let mut guard = FILES.lock();
    if let Some(files) = guard.as_mut() {
        files.volume.flush()?;
        files.remove_pending();
        files.volume.finish()?;
    }
    core::mem::forget(guard);
    Ok(())
}

fn with_files<T>(action: impl FnOnce(&mut Files) -> Result<T>) -> Result<T> {
    let (result, ended) = {
        let mut files = FILES.lock();
        let files = files.as_mut().ok_or(Status::OBJECT_PATH_NOT_FOUND)?;
        (action(files), core::mem::take(&mut files.ended))
    };
    for ended in ended {
        ended.announce();
    }
    result
}

/// Specific permissions the generic ones are equivalent to.
fn expand_access(access: u32) -> u32 {
    let mut expanded = access;
    if access & (file::GENERIC_READ | file::GENERIC_ALL) != 0 {
        expanded |= file::READ_DATA | file::READ_ATTRIBUTES;
    }
    if access & (file::GENERIC_WRITE | file::GENERIC_ALL) != 0 {
        expanded |= WRITE_ACCESS | file::WRITE_ATTRIBUTES;
    }
    if access & file::GENERIC_ALL != 0 {
        expanded |= file::DELETE;
    }
    expanded
}

/// Does `share` allow someone else to have the file open with these permissions?
fn allows(share: u32, access: u32) -> bool {
    (access & READ_ACCESS == 0 || share & file::SHARE_READ != 0)
        && (access & WRITE_ACCESS == 0 || share & file::SHARE_WRITE != 0)
        && (access & file::DELETE == 0 || share & file::SHARE_DELETE != 0)
}

/// Splits an NT path (`\??\C:\a\b`) into its parts.
fn split_path(path: &str) -> Result<(Vec<&str>, bool)> {
    let path = path
        .strip_prefix(r"\??\")
        .ok_or(Status::OBJECT_PATH_NOT_FOUND)?;
    let (drive, rest) = path
        .split_at_checked(2)
        .ok_or(Status::OBJECT_NAME_INVALID)?;
    if !drive.eq_ignore_ascii_case("C:") {
        return Err(Status::OBJECT_PATH_NOT_FOUND);
    }
    let rest = rest.strip_prefix('\\').ok_or(Status::OBJECT_NAME_INVALID)?;
    let (rest, needs_directory) = match rest.strip_suffix('\\') {
        Some(rest) => (rest, true),
        None => (rest, rest.is_empty()),
    };
    if rest.is_empty() {
        return Ok((Vec::new(), true));
    }
    let parts: Vec<&str> = rest.split('\\').collect();
    // `ntdll` has already resolved the dots.
    if parts.iter().any(|part| matches!(*part, "" | "." | "..")) {
        return Err(Status::OBJECT_NAME_INVALID);
    }
    Ok((parts, needs_directory))
}

/// Where a link leads, if what it holds is correct.
fn link_target(data: &[u8]) -> Result<String> {
    let invalid = Status::REPARSE_DATA_INVALID;
    let tag = data.first_chunk().ok_or(invalid)?;
    // Mount points carry no options.
    let length = match u32::from_le_bytes(*tag) {
        link::TAG => link::HEADER,
        link::MOUNT_TAG => link::MOUNT_HEADER,
        _ => return Err(invalid),
    };
    let (header, texts) = data.split_at_checked(length).ok_or(invalid)?;
    let short = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]) as usize;
    if short(4) + link::START != data.len() {
        return Err(invalid);
    }
    let (start, length) = (short(8), short(10));
    let target = texts.get(start..start + length).ok_or(invalid)?;
    let units = target.as_chunks::<2>().0.iter();
    let units: Vec<u16> = units.map(|&pair| u16::from_le_bytes(pair)).collect();
    match String::from_utf16(&units) {
        Ok(target) if !target.is_empty() => Ok(target),
        _ => Err(invalid),
    }
}

/// The path that results from following a link that is in `folder`, with whatever came after it.
fn redirect(folder: &str, target: &str, rest: &[&str], slash: bool) -> String {
    let mut path = String::from(target);
    if !target.starts_with(r"\??\") {
        // From the root, or from the folder of the link.
        let folder = if target.starts_with('\\') { "" } else { folder };
        let mut parts: Vec<&str> = Vec::new();
        for part in folder.split('\\').chain(target.split('\\')) {
            match part {
                "" | "." => {}
                ".." => drop(parts.pop()),
                part => parts.push(part),
            }
        }
        path = alloc::format!(r"\??\C:\{}", parts.join("\\"));
    }
    for part in rest {
        if !path.ends_with('\\') {
            path.push('\\');
        }
        path += part;
    }
    if slash && !path.ends_with('\\') {
        path.push('\\');
    }
    path
}

/// Result of walking a path.
struct Found {
    parent: Entry,
    existing: Option<Entry>,
    path: String,
    /// The last part, as requested. Empty if it is the root.
    name: String,
    /// The path ends in a backslash: it has to be a folder.
    slash: bool,
}

enum Step {
    Found(Found),
    /// There is a link along the way, and this other path has to be followed.
    Elsewhere(String),
}

impl Files {
    fn new(volume: Volume) -> Self {
        Self {
            volume,
            open: Vec::new(),
            watches: Vec::new(),
            ended: Vec::new(),
        }
    }

    /// Up-to-date data of a file, if it is open.
    fn shared(&mut self, id: u64) -> Result<&mut Shared> {
        let mut open = self.open.iter_mut();
        open.find(|shared| shared.handles.iter().any(|h| h.id == id))
            .ok_or(Status::INVALID_HANDLE)
    }

    /// Returns the internal identifier and what has happened: opened, created…
    fn open(&mut self, path: &str, access: u32, request: &OpenOptions) -> Result<(u64, u64)> {
        let wants_directory = request.options & file::DIRECTORY_FILE != 0;
        if wants_directory && request.options & file::NON_DIRECTORY_FILE != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        let delete = request.options & file::DELETE_ON_CLOSE != 0;
        if delete && access & file::DELETE == 0 {
            return Err(Status::INVALID_PARAMETER);
        }

        let Found {
            parent,
            existing,
            path,
            name,
            slash,
        } = self.look_up(path, request.options & file::OPEN_REPARSE_POINT == 0)?;
        let Some(entry) = existing else {
            return match request.disposition {
                file::OPEN | file::OVERWRITE => Err(Status::OBJECT_NAME_NOT_FOUND),
                _ if slash && !wants_directory => Err(Status::OBJECT_NAME_INVALID),
                _ => {
                    let kind = if wants_directory {
                        fat::DIRECTORY
                    } else {
                        fat::ARCHIVE
                    };
                    let read_only = request.attributes as u8 & fat::READ_ONLY;
                    let entry = self.volume.create(&parent, &name, kind | read_only)?;
                    self.note_name(&path, notify::ADDED, wants_directory);
                    Ok((self.register(entry, path, access, request), file::CREATED))
                }
            };
        };

        // If it is already open, the copy in memory is the valid one.
        let position = self
            .open
            .iter()
            .position(|s| s.entry.location == entry.location);
        if let Some(shared) = position.map(|i| &self.open[i]) {
            if shared.delete_pending {
                return Err(Status::DELETE_PENDING);
            }
            // Whoever only looks at the attributes gets in nobody's way.
            let compatible = |h: &Handle| {
                access & SHARED_ACCESS == 0
                    || h.access & SHARED_ACCESS == 0
                    || allows(h.share, access) && allows(request.share, h.access)
            };
            if !shared.handles.iter().all(compatible) {
                return Err(Status::SHARING_VIOLATION);
            }
        }
        if request.disposition == file::CREATE {
            return Err(Status::OBJECT_NAME_COLLISION);
        }
        if entry.is_folder() {
            if request.options & file::NON_DIRECTORY_FILE != 0 {
                return Err(Status::FILE_IS_A_DIRECTORY);
            }
            if !matches!(request.disposition, file::OPEN | file::OPEN_IF) {
                return Err(Status::OBJECT_NAME_COLLISION);
            }
        } else if wants_directory || slash {
            return Err(Status::NOT_A_DIRECTORY);
        }
        let read_only = entry.attributes & fat::READ_ONLY != 0;
        let truncate = !matches!(request.disposition, file::OPEN | file::OPEN_IF);
        if read_only && !entry.is_directory() && (access & WRITE_ACCESS != 0 || truncate) {
            return Err(Status::ACCESS_DENIED);
        }
        if truncate && entry.is_link() {
            return Err(Status::ACCESS_DENIED);
        }
        if read_only && delete {
            return Err(Status::CANNOT_DELETE);
        }

        let mut entry = entry;
        if truncate {
            let shared = position.map(|index| &self.open[index]);
            if shared.is_some_and(|shared| shared.mapped.strong_count() > 0) {
                return Err(Status::USER_MAPPED_FILE);
            }
            self.volume.set_size(&mut entry, 0)?;
            if let Some(index) = position {
                self.open[index].entry = entry.clone();
            }
            self.note(&path, notify::MODIFIED, notify::SIZE | notify::LAST_WRITE);
        }
        let id = self.register(entry, path, access, request);
        let information = match request.disposition {
            file::SUPERSEDE => file::SUPERSEDED,
            _ if truncate => file::OVERWRITTEN,
            _ => file::OPENED,
        };
        Ok((id, information))
    }

    /// Walks a path following the links; the one in the last part, only if requested. If only the
    /// last part is missing, `existing` is left empty.
    fn look_up(&mut self, path: &str, follow: bool) -> Result<Found> {
        /// As many as Windows follows. If there are more, they go round in circles.
        const MAX_LINKS: usize = 63;
        let mut elsewhere = String::new();
        for _ in 0..=MAX_LINKS {
            let path = if elsewhere.is_empty() {
                path
            } else {
                &elsewhere
            };
            match self.walk(path, follow)? {
                Step::Found(found) => return Ok(found),
                Step::Elsewhere(path) => elsewhere = path,
            }
        }
        Err(Status::REPARSE_POINT_NOT_RESOLVED)
    }

    /// Walks a path up to the first link that has to be followed.
    fn walk(&mut self, path: &str, follow: bool) -> Result<Step> {
        let (parts, slash) = split_path(path)?;
        let mut parent = self.volume.root();
        let mut existing = Some(parent.clone());
        let mut path = String::new();
        for (index, name) in parts.iter().enumerate() {
            parent = match existing {
                Some(entry) if entry.is_directory() => entry,
                _ => return Err(Status::OBJECT_PATH_NOT_FOUND),
            };
            // Anything created in a folder that is going to be deleted would be lost.
            let mut open = self.open.iter();
            if open.any(|s| s.delete_pending && s.entry.location == parent.location) {
                return Err(Status::DELETE_PENDING);
            }
            existing = self.volume.find(&parent, name)?;
            if existing.is_none() && index + 1 < parts.len() {
                return Err(Status::OBJECT_PATH_NOT_FOUND);
            }
            let last = index + 1 == parts.len();
            if let Some(entry) = &existing
                && entry.is_link()
                && (follow || !last || slash)
            {
                let target = link_target(&self.link_data(&entry.clone())?)?;
                let rest = &parts[index + 1..];
                return Ok(Step::Elsewhere(redirect(&path, &target, rest, slash)));
            }
            path.push('\\');
            path += existing.as_ref().map_or(name, |entry| entry.name.as_str());
        }
        if parts.is_empty() {
            path.push('\\');
        }
        Ok(Step::Found(Found {
            parent,
            existing,
            path,
            name: parts.last().copied().unwrap_or_default().into(),
            slash,
        }))
    }

    fn link_data(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        if !entry.is_link() {
            return Err(Status::NOT_A_REPARSE_POINT);
        }
        let mut data = alloc::vec![0; (entry.size as usize).min(link::MAX_SIZE)];
        let count = self.volume.read(entry, 0, &mut data)?;
        data.truncate(count);
        Ok(data)
    }

    /// Moves an open file somewhere else.
    fn rename(&mut self, id: u64, target: &str, replace: bool) -> Result {
        let shared = self.shared(id)?;
        let (entry, old_path) = (shared.entry.clone(), shared.path.clone());
        if Volume::is_root(&entry) {
            return Err(Status::ACCESS_DENIED);
        }
        let inside = alloc::format!("{old_path}\\");
        // Whoever has something inside it open would lose the path.
        if entry.is_directory() && self.open.iter().any(|s| s.path.starts_with(&inside)) {
            return Err(Status::ACCESS_DENIED);
        }
        let found = self.look_up(target, false)?;
        let name = found.name.as_str();
        if name.is_empty() {
            return Err(Status::OBJECT_NAME_INVALID);
        }
        if entry.is_directory() && alloc::format!("{}\\", found.path).starts_with(&inside) {
            // Inside itself, or its own name.
            if found.path != old_path {
                return Err(Status::INVALID_PARAMETER);
            }
        }
        let mut path = found.path;
        let mut replaced = None;
        if let Some(existing) = found.existing {
            // It may be the same file, with different case.
            path.truncate(path.len() - existing.name.len());
            path += name;
            if existing.location != entry.location {
                if !replace {
                    return Err(Status::OBJECT_NAME_COLLISION);
                }
                let is_open = |s: &Shared| s.entry.location == existing.location;
                if existing.is_folder()
                    || existing.attributes & fat::READ_ONLY != 0
                    || self.open.iter().any(is_open)
                {
                    return Err(Status::ACCESS_DENIED);
                }
                replaced = Some(existing);
            }
        }
        let renamed = self
            .volume
            .rename(&entry, &found.parent, name, replaced.as_ref())?;
        if replaced.is_some() {
            self.note_name(&path, notify::REMOVED, false);
        }
        self.note_renamed(&old_path, &path, entry.is_folder());
        let shared = self.shared(id)?;
        shared.entry = renamed;
        shared.path = path;
        Ok(())
    }

    fn register(&mut self, entry: Entry, path: String, access: u32, request: &OpenOptions) -> u64 {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let handle = Handle {
            id,
            access,
            share: request.share,
            delete_on_close: request.options & file::DELETE_ON_CLOSE != 0,
        };
        let location = entry.location;
        match self.open.iter_mut().find(|s| s.entry.location == location) {
            Some(shared) => shared.handles.push(handle),
            None => self.open.push(Shared {
                entry,
                path,
                handles: alloc::vec![handle],
                delete_pending: false,
                mapped: Weak::new(),
            }),
        }
        id
    }

    fn remove(&mut self, entry: &Entry) -> Result {
        // Between being marked and now it may have stopped being empty.
        if Volume::is_root(entry) || entry.is_directory() && !self.volume.is_empty(entry)? {
            return Err(Status::DIRECTORY_NOT_EMPTY);
        }
        self.volume.remove(entry)
    }

    /// Deletes what would have been deleted on closing.
    fn remove_pending(&mut self) {
        let mut open = core::mem::take(&mut self.open);
        // What is inside a folder, before the folder itself.
        open.sort_by_key(|shared| core::cmp::Reverse(shared.path.len()));
        for shared in open {
            let marked = shared.delete_pending || shared.handles.iter().any(|h| h.delete_on_close);
            if marked && let Err(error) = self.remove(&shared.entry) {
                println!("C: error {:#x} al borrar {}", error.0, shared.path);
            }
        }
    }

    fn close(&mut self, id: u64) {
        self.stop_watching(id);
        let Ok(shared) = self.shared(id) else {
            return;
        };
        for closed in shared.handles.extract_if(.., |h| h.id == id) {
            shared.delete_pending |= closed.delete_on_close;
        }
        if shared.handles.is_empty() {
            let location = shared.entry.location;
            let index = self.open.iter().position(|s| s.entry.location == location);
            let shared = self.open.swap_remove(index.expect("se acaba de encontrar"));
            let result = if shared.delete_pending {
                self.remove(&shared.entry).inspect(|()| {
                    self.note_name(&shared.path, notify::REMOVED, shared.entry.is_folder());
                })
            } else {
                Ok(())
            };
            if let Err(error) = result {
                println!("C: error {:#x} al cerrar {}", error.0, shared.entry.name);
            }
        }
    }
}

/// Releases the executable at a path, if it is in use, because it is going to change. For a folder,
/// the ones inside it, but only if the folder itself may go: creating something in it does not
/// change them.
fn detach_images(path: &str, follow: bool, with_folders: bool) {
    let Ok(found) = with_files(|files| files.look_up(path, follow)) else {
        return;
    };
    if let Some(entry) = found.existing
        && !Volume::is_root(&entry)
        && (with_folders || !entry.is_directory())
    {
        crate::pe::detach(&found.path);
    }
}

/// Opens a file. The number tells what has happened: opened, created…
pub fn open(path: &str, options: &OpenOptions) -> Result<(OpenFile, u64)> {
    let access = expand_access(options.access);
    let changes = access & (WRITE_ACCESS | file::DELETE) != 0
        || !matches!(
            options.disposition,
            file::OPEN | file::OPEN_IF | file::CREATE
        );
    if changes {
        let follow = options.options & file::OPEN_REPARSE_POINT == 0;
        detach_images(path, follow, access & file::DELETE != 0);
    }
    let (id, information) = with_files(|files| files.open(path, access, options))?;
    let opened = OpenFile {
        id,
        access,
        position: Mutex::new(0),
        scan: Mutex::new(None),
        link: Link::new(),
    };
    Ok((opened, information))
}

impl OpenFile {
    /// Up-to-date data of the file.
    pub fn entry(&self) -> Result<Entry> {
        with_files(|files| Ok(files.shared(self.id)?.entry.clone()))
    }

    /// Path without the drive.
    pub fn path(&self) -> Result<String> {
        with_files(|files| Ok(files.shared(self.id)?.path.clone()))
    }

    /// Changes the name or the folder. `target` is an NT path.
    pub fn rename(&self, target: &str, replace: bool) -> Result {
        self.require(file::DELETE)?;
        if replace {
            detach_images(target, false, false);
        }
        with_files(|files| files.rename(self.id, target, replace))
    }

    /// The same file for a section, which gets in nobody's way when opening it even if it is still
    /// there when this one is closed.
    pub fn for_section(&self) -> Result<Self> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        with_files(|files| {
            files.shared(self.id)?.handles.push(Handle {
                id,
                access: 0,
                share: SHARED_ACCESS,
                delete_on_close: false,
            });
            Ok(())
        })?;
        Ok(Self {
            id,
            access: self.access & (READ_ACCESS | WRITE_ACCESS),
            position: Mutex::new(0),
            scan: Mutex::new(None),
            link: Link::new(),
        })
    }

    /// What is seen by those who have it in their memory, or something new if there is nobody.
    pub fn body(&self, new: impl FnOnce() -> Arc<Body>) -> Result<Arc<Body>> {
        // Outside the lock: dropping it closes a file.
        let new = new();
        with_files(|files| {
            let shared = files.shared(self.id)?;
            if let Some(body) = shared.mapped.upgrade() {
                return Ok(body);
            }
            shared.mapped = Arc::downgrade(&new);
            Ok(new.clone())
        })
    }

    pub fn mapped(&self) -> Option<Arc<Body>> {
        with_files(|files| Ok(files.shared(self.id)?.mapped.upgrade()))
            .ok()
            .flatten()
    }

    pub fn can_read(&self) -> bool {
        self.access & READ_ACCESS != 0
    }

    pub fn can_write(&self) -> bool {
        self.access & file::WRITE_DATA != 0
    }

    pub fn is_delete_pending(&self) -> Result<bool> {
        with_files(|files| Ok(files.shared(self.id)?.delete_pending))
    }

    fn require(&self, access: u32) -> Result {
        if self.access & access != 0 {
            Ok(())
        } else {
            Err(Status::ACCESS_DENIED)
        }
    }

    pub fn read(&self, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        self.require(READ_ACCESS)?;
        with_files(|files| {
            let entry = files.shared(self.id)?.entry.clone();
            if entry.is_directory() {
                return Err(Status::INVALID_PARAMETER);
            }
            if entry.is_link() {
                return Ok(0);
            }
            files.volume.read(&entry, offset, buffer)
        })
    }

    /// Writes at `offset`, or at the end if it is `None`. Returns where it has written.
    pub fn write(&self, offset: Option<u64>, data: &[u8]) -> Result<u64> {
        self.require(WRITE_ACCESS)?;
        // With only append permission, the requested position does not count.
        let append = self.access & file::WRITE_DATA == 0;
        self.modify(|volume, entry| {
            let offset = match offset {
                Some(offset) if !append => offset,
                _ => entry.size as u64,
            };
            volume.write(entry, offset, data)?;
            Ok(offset)
        })
    }

    /// Waits until what has been written is on disk.
    pub fn flush(&self) -> Result {
        self.require(WRITE_ACCESS)?;
        flush()
    }

    pub fn set_size(&self, size: u64) -> Result {
        self.require(file::WRITE_DATA)?;
        self.modify(|volume, entry| volume.set_size(entry, size))
    }

    fn modify<T>(&self, action: impl FnOnce(&mut Volume, &mut Entry) -> Result<T>) -> Result<T> {
        with_files(|files| {
            let mut entry = files.shared(self.id)?.entry.clone();
            if entry.is_directory() || entry.is_link() {
                return Err(Status::INVALID_PARAMETER);
            }
            let result = action(&mut files.volume, &mut entry);
            files.shared(self.id)?.entry = entry;
            files.note_written(self.id);
            result
        })
    }

    /// What the link stores, exactly as it was given.
    pub fn link_data(&self) -> Result<Vec<u8>> {
        with_files(|files| {
            let entry = files.shared(self.id)?.entry.clone();
            files.link_data(&entry)
        })
    }

    /// Turns an empty file into a link, or an empty folder into a link to another one.
    pub fn set_link(&self, data: &[u8]) -> Result {
        self.require(file::WRITE_DATA | file::WRITE_ATTRIBUTES)?;
        link_target(data)?;
        with_files(|files| {
            let mut entry = files.shared(self.id)?.entry.clone();
            if entry.is_link() {
                return Err(Status::NOT_SUPPORTED);
            }
            if entry.is_directory() {
                if Volume::is_root(&entry) || !files.volume.is_empty(&entry)? {
                    return Err(Status::DIRECTORY_NOT_EMPTY);
                }
            } else if entry.size != 0 {
                return Err(Status::NOT_SUPPORTED);
            }
            files.volume.set_link(&mut entry, data)?;
            files.shared(self.id)?.entry = entry;
            Ok(())
        })
    }

    /// Changes the attributes and the dates; a zero keeps the existing value.
    pub fn set_basic(&self, attributes: u32, created: i64, modified: i64) -> Result {
        const SETTABLE: u32 = 0x27; // read-only, hidden, system and archive
        self.require(file::WRITE_ATTRIBUTES)?;
        with_files(|files| {
            let mut entry = files.shared(self.id)?.entry.clone();
            if attributes != 0 {
                entry.attributes = (attributes & SETTABLE) as u8
                    | entry.attributes & (fat::DIRECTORY | fat::LINK | fat::FOLDER_LINK);
            }
            if created > 0 {
                entry.created = created;
            }
            if modified > 0 {
                entry.modified = modified;
            }
            files.volume.update(&entry)?;
            let shared = files.shared(self.id)?;
            shared.entry = entry;
            let path = shared.path.clone();
            let filter = notify::ATTRIBUTES | notify::LAST_WRITE | notify::CREATION;
            files.note(&path, notify::MODIFIED, filter);
            Ok(())
        })
    }

    /// Marks the file to be deleted on closing, or unmarks it.
    pub fn set_delete(&self, delete: bool) -> Result {
        self.require(file::DELETE)?;
        with_files(|files| {
            let entry = files.shared(self.id)?.entry.clone();
            if delete {
                if Volume::is_root(&entry) || entry.attributes & fat::READ_ONLY != 0 {
                    return Err(Status::CANNOT_DELETE);
                }
                if entry.is_directory() && !files.volume.is_empty(&entry)? {
                    return Err(Status::DIRECTORY_NOT_EMPTY);
                }
            }
            files.shared(self.id)?.delete_pending = delete;
            Ok(())
        })
    }

    /// Next entry of the folder. The pattern only counts at the start.
    pub fn next_entry(&self, pattern: Option<&str>, restart: bool) -> Result<Entry> {
        let mut scan = self.scan.lock();
        let first = restart || scan.is_none();
        if first {
            let mut entries = with_files(|files| {
                let directory = files.shared(self.id)?.entry.clone();
                if !directory.is_folder() {
                    return Err(Status::INVALID_PARAMETER);
                }
                if directory.is_link() {
                    // Opened itself, a link is an empty folder.
                    return Ok(directory.dots());
                }
                files.volume.list(&directory)
            })?;
            if let Some(pattern) = pattern {
                let pattern: Vec<char> = pattern.chars().collect();
                entries.retain(|entry| {
                    let name: Vec<char> = entry.name.chars().collect();
                    matches(&pattern, &name)
                });
            }
            *scan = Some(Scan { entries, next: 0 });
        }
        let scan = scan.as_mut().expect("se acaba de crear");
        let entry = scan.entries.get(scan.next).cloned();
        scan.next += 1;
        entry.ok_or(if first {
            Status::NO_SUCH_FILE
        } else {
            Status::NO_MORE_FILES
        })
    }
}

impl Drop for OpenFile {
    fn drop(&mut self) {
        let _ = with_files(|files| {
            files.close(self.id);
            Ok(())
        });
    }
}

/// Matches a name against a pattern with `*` and `?`, case-insensitively.
fn matches(pattern: &[char], name: &[char]) -> bool {
    let same = |a: char, b: char| a == b || a.to_uppercase().eq(b.to_uppercase());
    // After a mismatch, it goes back to the last `*` and gives it one more character.
    let (mut p, mut n) = (0, 0);
    let mut retry: Option<(usize, usize)> = None;
    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            retry = Some((p, n));
            p += 1;
        } else if pattern
            .get(p)
            .is_some_and(|&c| c == '?' || same(c, name[n]))
        {
            (p, n) = (p + 1, n + 1);
        } else if let Some((star, start)) = retry {
            retry = Some((star, start + 1));
            (p, n) = (star + 1, start + 1);
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// Reads a whole file.
pub fn read_file(path: &str) -> Result<Vec<u8>> {
    const MAX_SIZE: u32 = 256 << 20;
    let (opened, _) = open(&alloc::format!(r"\??\{path}"), &OpenOptions::read_only())?;
    let size = opened.entry()?.size;
    if size > MAX_SIZE {
        return Err(Status::NO_MEMORY);
    }
    let mut data = Vec::new();
    data.try_reserve_exact(size as usize)
        .map_err(|_| Status::NO_MEMORY)?;
    data.resize(size as usize, 0);
    opened.read(0, &mut data)?;
    Ok(data)
}

/// The launcher of the task manager, which is now opened directly.
const OLD_TASKS_LAUNCHER: &str = r"C:\Windows\Unix\taskman.exe";

/// Folders that programs take for granted: they are in the environment variables.
const FOLDERS: [&str; 2] = [r"C:\Temp", r"C:\Users\usuario"];
const TESTS_FOLDER: &str = r"C:\Pruebas";
/// What the first versions of mi-os put in the root of the disk.
const ONCE_IN_ROOT: [&str; 20] = [
    "minimo.exe",
    "hola-nt.exe",
    "hola.exe",
    "pruebas.exe",
    "excepciones.exe",
    "com.exe",
    "hilos.exe",
    "biblioteca.exe",
    "rust.exe",
    "red.exe",
    "gestor.exe",
    "procesos.exe",
    "teclado.exe",
    "dibujo.exe",
    "ventanas.exe",
    "letras.exe",
    "puertos.exe",
    "vulkan.exe",
    "sockets.exe",
    "certificados.exe",
];

/// Opens a folder, and creates it if it does not exist and `disposition` asks for it.
fn open_folder(path: &str, disposition: u32) -> Result<(OpenFile, u64)> {
    open(
        &alloc::format!(r"\??\{path}"),
        &OpenOptions {
            access: file::READ_ATTRIBUTES,
            share: file::SHARE_READ | file::SHARE_WRITE,
            disposition,
            options: file::DIRECTORY_FILE,
            attributes: 0,
        },
    )
}

/// Creates a folder and the ones that contain it, if they do not exist.
pub fn create_folders(path: &str) -> Result {
    let parents = path.match_indices('\\').skip(1).map(|(at, _)| &path[..at]);
    for folder in parents.chain([path]) {
        open_folder(folder, file::OPEN_IF)?;
    }
    Ok(())
}

/// Rustyard updates itself, and the other file holds the version that the ISO brings.
const UPDATED_PROGRAM: &str = r"C:\Windows\Rustyard\rustyard.exe";
const UPDATED_ORIGIN: &str = r"C:\Windows\Rustyard\ORIGEN.txt";

/// The settings the media player starts with. From then on they belong to the user.
const FIRST_SETTINGS: &str = r"C:\Users\usuario\AppData\Roaming\PlayForge\PlayForge.json";

/// Deletes from the root the programs of previous versions, which now go in another folder. Only
/// the first time: whatever is put there later does not belong to mi-os.
fn clean_root() {
    if open_folder(TESTS_FOLDER, file::OPEN).is_ok() {
        return;
    }
    for name in ONCE_IN_ROOT {
        erase(&alloc::format!(r"C:\{name}"));
    }
}

/// Deletes a file of a previous version, if it is there.
fn erase(path: &str) {
    let options = OpenOptions {
        access: file::DELETE,
        share: 0,
        disposition: file::OPEN,
        options: file::NON_DIRECTORY_FILE | file::DELETE_ON_CLOSE,
        attributes: 0,
    };
    match open(&alloc::format!(r"\??\{path}"), &options) {
        Ok(_) | Err(Status::OBJECT_NAME_NOT_FOUND | Status::OBJECT_PATH_NOT_FOUND) => {}
        Err(error) => println!("No se puede borrar {path}: {:#x}", error.0),
    }
}

/// Whether a file contains exactly that. It reads it in chunks: the kernel heap does not shrink,
/// and a 60 MB file would leave it that large.
fn holds(path: &str, data: &[u8]) -> Result<bool> {
    const CHUNK: usize = 1 << 20;
    let (opened, _) = open(&alloc::format!(r"\??\{path}"), &OpenOptions::read_only())?;
    if opened.entry()?.size as usize != data.len() {
        return Ok(false);
    }
    let mut buffer = alloc::vec![0; CHUNK.min(data.len())];
    for (index, expected) in data.chunks(CHUNK).enumerate() {
        let current = &mut buffer[..expected.len()];
        opened.read((index * CHUNK) as u64, current)?;
        if current != expected {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether it is on disk, even if it is not like the one in the ISO.
fn exists(path: &str) -> bool {
    open(&alloc::format!(r"\??\{path}"), &OpenOptions::read_only()).is_ok()
}

/// Prepares the folders of the disk and copies the files that come in the ISO, if they have
/// changed. Returns how many it has written.
pub fn install(files: impl Iterator<Item = (&'static str, &'static [u8])>) -> Result<usize> {
    clean_root();
    for folder in FOLDERS {
        create_folders(folder)?;
    }
    erase(OLD_TASKS_LAUNCHER);
    // The one that updates itself is left as it is while the ISO brings the same version. That file
    // is written after the program, so if it is the same, the program is already in place.
    let files: Vec<_> = files.collect();
    let mut origin = files.iter().filter(|file| file.0 == UPDATED_ORIGIN);
    let same_version = origin.any(|&(path, data)| holds(path, data).unwrap_or(false));
    let mut written = 0;
    for (path, data) in files {
        let updated = same_version && path == UPDATED_PROGRAM && exists(path);
        let chosen = path == FIRST_SETTINGS && exists(path);
        if updated || chosen || holds(path, data).unwrap_or(false) {
            continue;
        }
        let nt_path = alloc::format!(r"\??\{path}");
        if let Some((folder, _)) = path.rsplit_once('\\') {
            create_folders(folder)?;
        }
        let options = OpenOptions {
            access: file::GENERIC_WRITE,
            share: 0,
            disposition: file::OVERWRITE_IF,
            options: file::NON_DIRECTORY_FILE,
            attributes: 0,
        };
        open(&nt_path, &options)?.0.write(Some(0), data)?;
        written += 1;
    }
    flush()?;
    Ok(written)
}

/// Free clusters of the volume.
pub fn free_clusters() -> Result<u32> {
    with_files(|files| files.volume.free_clusters())
}

/// Clusters in the volume and sectors in each one.
pub fn geometry() -> Result<(u32, u32)> {
    with_files(|files| Ok(files.volume.geometry()))
}

/// Names in a folder, for the tests.
pub fn names(path: &str) -> Result<Vec<String>> {
    let options = OpenOptions {
        options: file::DIRECTORY_FILE,
        ..OpenOptions::read_only()
    };
    let (directory, _) = open(&alloc::format!(r"\??\{path}"), &options)?;
    let mut names = Vec::new();
    while let Ok(entry) = directory.next_entry(None, false) {
        names.push(entry.name);
    }
    Ok(names)
}
