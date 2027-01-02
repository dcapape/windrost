//! File system: the `C:` drive, the folders shared by the computer and the open files.

mod ahci;
mod ata;
mod bounds;
pub mod cache;
pub mod device;
mod disk;
mod dma;
mod exfat;
pub mod extended;
mod fat;
mod flight;
pub mod installation;
mod journal;
pub mod locks;
mod memory;
mod mirror;
mod ntfs;
mod nvme;
mod page_file;
mod partitions;
mod permissions;
mod plugged;
mod reformat;
pub mod setup;
mod shared;
mod unix;
mod virtio_scsi;
mod volume;
mod watch;

use crate::audit::{Kind, Note};
use crate::inventory;
use crate::limine;
use crate::memory::{PAGE_SIZE, frames};
use crate::names;
use crate::port::Link;
use crate::println;
use crate::scheduler;
use crate::section::Body;
use crate::security;
use crate::sync::Mutex;
use crate::trace::system;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::access::{self, CHANGES};
use comun::nt::{
    DiskInformation, DriveMap, NETWORK_DEVICE, Status, VOLUME_DEVICE, VolumeSizeInformation, file,
    integrity, link, notify, rights,
};
use comun::privilege;
use core::sync::atomic::{AtomicU64, Ordering};
use disk::Disk;
pub use disk::{Drive, MAX_SECTORS, SECTOR};
pub use dma::{interrupt, is_busy};
pub use fat::{Entry, FOLDER_LINK, LINK};
use flight::Flight;
pub use memory::taken as frames_of_disk;
use mirror::Mirror;
pub use page_file::PageFile;
use permissions::Permissions;
pub use plugged::{Local, Request, eject, plug, records, save, unplug};
pub use setup::{create_folders, install};
pub use shared::{attach, detach, forget_network, share};
use volume::Volume;
use watch::{Ended, Watch};

pub type Result<T = ()> = core::result::Result<T, Status>;

const READ_ACCESS: u32 = file::READ_DATA;
const WRITE_ACCESS: u32 = file::WRITE_DATA | file::APPEND_DATA;
/// Permissions that are taken into account when sharing a file.
const SHARED_ACCESS: u32 = READ_ACCESS | WRITE_ACCESS | file::DELETE;

/// How much the disk has worked since boot.
pub fn disk_usage() -> DiskInformation {
    disk::usage()
}

/// How often whatever has changed is saved to disk.
const SAVE_EVERY_MS: u64 = 1000;

/// What tells apart each time a file is opened.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

static FILES: Mutex<Option<Files>> = Mutex::new(None);

struct Files {
    letter: char,
    volume: Volume,
    /// Who can do what with each file. Only in `C:`.
    permissions: Permissions,
    /// The same, for other systems.
    mirror: Mirror,
    /// Open files; all the handles of one share this data.
    open: Vec<Shared>,
    /// The folders in which someone wants to know what changes.
    watches: Vec<Watch>,
    /// What they have to be told as soon as the disk is released.
    ended: Vec<Ended>,
    /// And what has to be noted in the security log.
    notes: Vec<Note>,
}

struct Shared {
    /// Its data. The name and the folder are those of the first way in, and each handle has its own.
    entry: Entry,
    /// The names it has been opened with. They keep their place while it is open.
    names: Vec<Name>,
    handles: Vec<Handle>,
    /// What is seen by those who have it in their memory.
    mapped: Weak<Body>,
}

/// One of the names of an open file. On NTFS it may have several.
struct Name {
    /// The last part, and the folder where it is.
    name: String,
    parent: u64,
    /// Path without the drive, with the case it has on disk.
    path: String,
    /// It will be deleted when the last handle that uses it is closed.
    delete_pending: bool,
}

impl Name {
    fn new(entry: &Entry, path: String) -> Self {
        Self {
            name: entry.name.clone(),
            parent: entry.parent,
            path,
            delete_pending: false,
        }
    }

    fn is_of(&self, entry: &Entry) -> bool {
        self.parent == entry.parent && self.name == entry.name
    }
}

impl Shared {
    /// The one that a handle uses.
    fn name(&mut self, id: u64) -> Result<&mut Name> {
        let handle = self.handles.iter().find(|h| h.id == id);
        let name = handle.ok_or(Status::INVALID_HANDLE)?.name;
        Ok(&mut self.names[name])
    }

    /// Whether a handle uses that name.
    fn is_used(&self, name: usize) -> bool {
        self.handles.iter().any(|handle| handle.name == name)
    }

    /// The names in use, which are the ones that count.
    fn used(&self) -> impl Iterator<Item = &Name> {
        let names = self.names.iter().enumerate();
        names
            .filter(|&(name, _)| self.is_used(name))
            .map(|(_, name)| name)
    }

    fn uses(&self, entry: &Entry) -> bool {
        self.entry.location == entry.location && self.used().any(|name| name.is_of(entry))
    }

    /// The entry of one of its names.
    fn entry_of(&self, name: &Name) -> Entry {
        let mut entry = self.entry.clone();
        entry.name = name.name.clone();
        entry.parent = name.parent;
        entry
    }
}

struct Handle {
    id: u64,
    /// With which one of the names of the file.
    name: usize,
    access: u32,
    share: u32,
    /// On closing it, the file is marked for deletion.
    delete_on_close: bool,
    /// It does not prevent the drive from being ejected.
    steps_aside: bool,
}

/// An open file or folder. It is closed when dropped.
pub struct OpenFile {
    id: u64,
    access: u32,
    pub position: Mutex<u64>,
    pub scan: Mutex<Option<Scan>>,
    /// The extended attribute that follows the last one given.
    next_extended: Mutex<usize>,
    pub link: Link,
    /// Its operations may finish later than the call.
    is_asynchronous: bool,
    /// It is in the computer, and not in a disk of the machine.
    outside: Option<Arc<shared::File>>,
    /// It is in something that has been plugged in, and not in `C:`.
    local: Option<Arc<Local>>,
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
    /// Only its being executed is checked: whoever opens it is the kernel, to load it.
    pub const FOR_RUNNING: u32 = 1 << 31;

    pub const fn to_run() -> Self {
        Self {
            options: file::NON_DIRECTORY_FILE | Self::FOR_RUNNING,
            ..Self::read_only()
        }
    }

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

/// Mounts `C:`. Returns its capacity in bytes. To install windrost there is none yet.
pub fn init() -> Result<u64> {
    if limine::has(limine::INSTALL) {
        return Err(Status::NO_SUCH_FILE);
    }
    let volume = match limine::option(limine::PARTITION) {
        _ if limine::has(limine::IN_MEMORY) => in_memory()?,
        Some(partition) => find_installed(partition)?,
        None => find_volume()?,
    };
    let capacity = volume.capacity();
    *FILES.lock() = Some(Files::new('C', volume));
    scheduler::spawn("disco", scheduler::NORMAL, keep_saving).map_err(|_| Status::NO_MEMORY)?;
    Ok(capacity)
}

/// A new volume in memory. The disks of the computer are not even looked for.
fn in_memory() -> Result<Volume> {
    /// Four gigabytes, like the disk that `cargo xtask` makes.
    const MOST: u64 = 4 << 30;
    println!("Disco: en memoria, y los del ordenador no se tocan");
    inventory::leave_disks();
    // The files of the image go there and then leave their memory free. Of the rest, at least half is
    // for the programs.
    let files: usize = limine::modules().map(|(_, data)| data.len()).sum();
    let size = files as u64 + frames::stats().0 as u64 * PAGE_SIZE / 2;
    let sectors = size.min(MOST) / disk::SECTOR as u64;
    Volume::mount(Disk::in_memory(sectors as u32)?)
}

/// The volume of the first disk that belongs to windrost.
fn find_volume() -> Result<Volume> {
    let mut error = Status::NO_SUCH_FILE;
    let volume = Disk::detect().find_map(|disk| match Volume::mount(disk) {
        Ok(volume) => Some(volume),
        Err(Status::UNRECOGNIZED_VOLUME) => {
            println!("Disco: no es de windrost ni trae permiso para darle formato: no se toca");
            error = Status::UNRECOGNIZED_VOLUME;
            None
        }
        Err(other) => {
            println!("Disco: error {:#x}", other.0);
            error = other;
            None
        }
    });
    volume.ok_or(error)
}

/// The partition that the system itself is in, wherever the disk is plugged in. The others are only read
/// until it is found.
fn find_installed(partition: &str) -> Result<Volume> {
    let id = gpt::Guid::parse(partition).ok_or(Status::INVALID_PARAMETER)?;
    let mut error = Status::NO_SUCH_FILE;
    for disk in Disk::all() {
        match Volume::mount_partition(disk, id) {
            Ok(volume) => return Ok(volume),
            Err(Status::UNRECOGNIZED_VOLUME) => error = Status::UNRECOGNIZED_VOLUME,
            Err(other) => {
                println!("Disco: error {:#x}", other.0);
                error = other;
            }
        }
    }
    println!("Disco: no está la partición {id} en ninguno");
    Err(error)
}

/// Changes are saved all at once every so often, not on each operation.
fn keep_saving() {
    /// Rest between some files and the next ones, when their security is being gone over.
    const REST_MS: u64 = 5;
    let mut failing = false;
    loop {
        let mut rested = 0;
        while rested < SAVE_EVERY_MS {
            match with_files(Files::go_over) {
                Ok(true) => {
                    scheduler::sleep_ms(REST_MS);
                    rested += REST_MS;
                }
                Ok(false) => break,
                Err(error) => {
                    println!(
                        "C: error {:#x} al guardar los permisos en el disco",
                        error.0
                    );
                    break;
                }
            }
        }
        scheduler::sleep_ms(SAVE_EVERY_MS - rested);
        let result = with_files(|files| files.volume.tick());
        if let Err(error) = result
            && !failing
        {
            println!("C: error {:#x} al guardar", error.0);
        }
        failing = result.is_err();
    }
}

/// Saves the permissions that are not on the disk yet without waiting for the thread that does it, for
/// the tests.
pub fn save_permissions() -> Result {
    while with_files(Files::go_over)? {}
    Ok(())
}

/// Saves everything that has changed right now. Once it returns, nothing is lost even in a power
/// cut.
pub fn flush() -> Result {
    with_files(|files| files.volume.flush())
}

/// Gives back their permissions to the files that windrost brings, if the user cannot read them.
fn rescue(installed: &alloc::collections::BTreeSet<String>) {
    let _ = with_files(|files| {
        files.permissions.rescue_files(&mut files.volume, installed);
        files.start_mirror();
        Ok(())
    });
}

/// Whatever is wrong on the disk, for the tests.
pub fn check() -> Result<Vec<String>> {
    with_files(|files| {
        let mut problems = files.volume.check()?;
        problems.extend(files.check_mirror()?);
        Ok(problems)
    })
}

/// Whether each file has its security in the disk, which FAT32 does not keep. For the tests.
pub fn has_security() -> bool {
    with_files(|files| Ok(files.volume.has_security())).unwrap_or(false)
}

/// As if another system had given that security to something. For the tests.
pub fn change_from_outside(path: &str, descriptor: &[u8]) -> Result {
    with_files(|files| files.change_from_outside(path, descriptor))
}

/// Reads everything from disk again, as after a reboot.
pub fn remount() -> Result {
    remount_with(|_| {})
}

/// Like `remount`, and from then on the CPU moves the data. For the benchmarks.
pub fn remount_without_dma() -> Result {
    remount_with(Disk::stop_dma)
}

/// Like `remount`, with a disk that stops answering over DMA. For the tests.
pub fn remount_silenced() -> Result {
    remount_with(Disk::silence)
}

fn remount_with(change: impl FnOnce(&mut Disk)) -> Result {
    let mut files = FILES.lock();
    let old = files.take().ok_or(Status::NO_SUCH_FILE)?;
    assert!(old.open.is_empty(), "quedan archivos abiertos");
    let mut disk = old.volume.unmount()?;
    change(&mut disk);
    let volume = Volume::mount(disk)?;
    *files = Some(Files::new('C', volume));
    Ok(())
}

/// Saves whatever is left to write and closes the disk for good, just before powering off: anyone
/// who tries to use it afterwards is left waiting. If it cannot be saved, everything stays as it
/// was.
pub fn shut_down() -> Result {
    plugged::finish();
    let mut guard = FILES.lock();
    if let Some(files) = guard.as_mut() {
        files.volume.flush()?;
        files.remove_pending();
        files.volume.finish()?;
    }
    core::mem::forget(guard);
    Ok(())
}

/// What has been done with the files of a drive, and whom to tell once nobody holds them.
struct Finished<T> {
    result: Result<T>,
    ended: Vec<Ended>,
    notes: Vec<Note>,
}

impl<T> Finished<T> {
    fn finish(self) -> Result<T> {
        for ended in self.ended {
            ended.announce();
        }
        self.notes.into_iter().for_each(Note::send);
        self.result
    }
}

fn with<T>(files: &mut Files, action: impl FnOnce(&mut Files) -> Result<T>) -> Finished<T> {
    Finished {
        result: action(files),
        ended: core::mem::take(&mut files.ended),
        notes: core::mem::take(&mut files.notes),
    }
}

/// Does something with the files of `C:`.
fn with_files<T>(action: impl FnOnce(&mut Files) -> Result<T>) -> Result<T> {
    let finished = {
        let mut files = FILES.lock();
        let files = files.as_mut().ok_or(Status::OBJECT_PATH_NOT_FOUND)?;
        with(files, action)
    };
    finished.finish()
}

/// Specific permissions the generic ones are equivalent to. The old ones stay, because whoever has
/// opened the file can ask.
fn expand_access(wanted: u32) -> u32 {
    wanted | access::map_generic(wanted)
}

fn kind_of(is_folder: bool) -> security::Kind {
    match is_folder {
        true => security::Kind::Folder,
        false => security::Kind::File,
    }
}

/// Whether opening something like this is for changing it, if it already exists.
fn changes(access: u32, disposition: u32) -> bool {
    access & (WRITE_ACCESS | file::WRITE_ATTRIBUTES | file::DELETE) != 0
        || !matches!(disposition, file::OPEN | file::OPEN_IF | file::CREATE)
}

/// What opening something that exists asks for besides, because of what is done with what it had.
fn needed_to_rewrite(disposition: u32) -> u32 {
    const NEW: u32 = file::WRITE_EXTENDED | file::WRITE_ATTRIBUTES;
    match disposition {
        file::OPEN | file::OPEN_IF | file::CREATE => 0,
        // It is another file in its place.
        file::SUPERSEDE => NEW | file::DELETE,
        _ => NEW | file::WRITE_DATA,
    }
}

/// Can a file be open twice, each time with this access and letting others do that?
///
/// Whoever only looks at the attributes gets in nobody's way.
fn coexist((access, share): (u32, u32), (other, other_share): (u32, u32)) -> bool {
    access & SHARED_ACCESS == 0
        || other & SHARED_ACCESS == 0
        || allows(other_share, access) && allows(share, other)
}

/// Does `share` allow someone else to have the file open with these permissions?
fn allows(share: u32, access: u32) -> bool {
    (access & READ_ACCESS == 0 || share & file::SHARE_READ != 0)
        && (access & WRITE_ACCESS == 0 || share & file::SHARE_WRITE != 0)
        && (access & file::DELETE == 0 || share & file::SHARE_DELETE != 0)
}

/// The drive of an NT path (`\??\C:\a\b`), in uppercase, and the rest.
///
/// Or of one of another computer (`\??\UNC\server\share\a\b`), which is connected if it was not.
fn split_drive(path: &str) -> Result<(char, &str)> {
    let path = path
        .strip_prefix(r"\??\")
        .ok_or(Status::OBJECT_PATH_NOT_FOUND)?;
    const NETWORK: &str = r"UNC\";
    let network = match path.split_at_checked(NETWORK.len()) {
        Some((start, rest)) if start.eq_ignore_ascii_case(NETWORK) => Some(rest),
        // The programs that come from there have their path as it is written.
        _ => path.strip_prefix(r"\\"),
    };
    if let Some(rest) = network {
        let (server, rest) = rest.split_once('\\').ok_or(Status::BAD_NETWORK_PATH)?;
        let (share, rest) = match rest.find('\\') {
            Some(at) => rest.split_at(at),
            None => (rest, "\\"),
        };
        if server.is_empty() || share.is_empty() {
            return Err(Status::BAD_NETWORK_NAME);
        }
        return Ok((shared::reach(server, share)?, rest));
    }
    let (drive, rest) = path
        .split_at_checked(2)
        .ok_or(Status::OBJECT_NAME_INVALID)?;
    match drive.as_bytes() {
        &[letter, b':'] if letter.is_ascii_alphabetic() => {
            Ok((letter.to_ascii_uppercase() as char, rest))
        }
        _ => Err(Status::OBJECT_PATH_NOT_FOUND),
    }
}

/// Splits what goes after the drive into its parts, and tells whether it has to be a folder.
fn split_rest(rest: &str) -> Result<(Vec<&str>, bool)> {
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

/// The letters of the drives there are, and the kind of each one, with the values of `GetDriveType`.
pub fn drives() -> Vec<(char, u8)> {
    let own = FILES.lock().is_some().then_some(('C', DriveMap::FIXED));
    let locals = plugged::all();
    let locals = locals.iter().map(|local| (local.letter, local.kind()));
    let shared = shared::drives();
    let shared = shared.iter().filter(|drive| drive.is_seen());
    let shared = shared.map(|drive| (drive.letter, DriveMap::REMOTE));
    own.into_iter().chain(locals).chain(shared).collect()
}

/// The device of a path like `C:\a`, and what goes after the drive.
pub fn device(path: &str) -> (String, &str) {
    if path.starts_with(r"\\") {
        return (NETWORK_DEVICE.into(), &path[1..]);
    }
    let mut start = path.chars();
    let drive = start.next().filter(|&letter| letter != 'C');
    if let Some(local) = drive.and_then(plugged::find) {
        return (local.device(), &path[2..]);
    }
    match drive.and_then(shared::drive) {
        Some(drive) => (drive.device(), &path[2..]),
        None => (
            VOLUME_DEVICE.into(),
            path.strip_prefix("C:").unwrap_or(path),
        ),
    }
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
fn redirect(letter: char, folder: &str, target: &str, rest: &[&str], slash: bool) -> String {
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
        path = alloc::format!(r"\??\{letter}:\{}", parts.join("\\"));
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
    fn new(letter: char, mut volume: Volume) -> Self {
        let permissions = match letter {
            'C' => Permissions::load(&mut volume),
            _ => Permissions::none(),
        };
        let mirror = Mirror::new(letter, &volume);
        Self {
            letter,
            volume,
            permissions,
            mirror,
            open: Vec::new(),
            watches: Vec::new(),
            ended: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// Up-to-date data of a file, if it is open.
    fn shared(&mut self, id: u64) -> Result<&mut Shared> {
        let mut open = self.open.iter_mut();
        open.find(|shared| shared.handles.iter().any(|h| h.id == id))
            .ok_or(Status::INVALID_HANDLE)
    }

    /// What can be done with an open file: if everything possible was asked for, what that was.
    fn access(&mut self, id: u64) -> Result<u32> {
        let mut handles = self.shared(id)?.handles.iter();
        let handle = handles.find(|handle| handle.id == id);
        Ok(handle.map_or(0, |handle| handle.access))
    }

    /// The data of a file, with the name that a handle has opened it with.
    fn entry(&mut self, id: u64) -> Result<Entry> {
        let shared = self.shared(id)?;
        let name = shared.handles.iter().find(|h| h.id == id);
        let name = name.ok_or(Status::INVALID_HANDLE)?.name;
        Ok(shared.entry_of(&shared.names[name]))
    }

    fn path(&mut self, id: u64) -> Result<String> {
        Ok(self.shared(id)?.name(id)?.path.clone())
    }

    /// Returns the internal identifier and what has happened: opened, created…
    fn open(&mut self, path: &str, access: u32, request: &OpenOptions) -> Result<(u64, u64)> {
        let result = self.open_file(path, access, request);
        if self.permissions.has_audit() {
            match result {
                Ok((id, information)) => self.note_opened(id, information, request),
                Err(Status::ACCESS_DENIED) => self.note_denied(path, access, request),
                Err(_) => {}
            }
        }
        result
    }

    /// Whoever can create or change something may have to be noted.
    fn note_opened(&mut self, id: u64, information: u64, request: &OpenOptions) {
        let Ok(shared) = self.shared(id) else { return };
        let handle = shared.handles.iter().find(|h| h.id == id);
        let mut access = handle.map_or(0, |handle| handle.access);
        if request.options & OpenOptions::FOR_RUNNING != 0 {
            access = file::EXECUTE;
        } else if matches!(information, file::SUPERSEDED | file::OVERWRITTEN) {
            access |= file::WRITE_DATA;
        }
        if let (Ok(path), Ok(entry)) = (self.path(id), self.entry(id)) {
            self.note_use(Kind::Used, id, &path, &entry, access, true);
        }
    }

    /// Only if it is because of the permissions: a read-only file says the same.
    fn note_denied(&mut self, path: &str, access: u32, request: &OpenOptions) {
        let follow = request.options & file::OPEN_REPARSE_POINT == 0;
        let Ok(found) = self.look_up(path, follow) else {
            return;
        };
        let mut access = access & access::ALL;
        if request.options & OpenOptions::FOR_RUNNING != 0 {
            access = file::EXECUTE;
        }
        let Some(entry) = found.existing else {
            // What has been denied is putting something in the folder.
            let is_folder = request.options & file::DIRECTORY_FILE != 0;
            if self.check_new(&found.path, is_folder).is_err() {
                let access = match is_folder {
                    true => file::APPEND_DATA,
                    false => file::WRITE_DATA,
                };
                let folder = found.path.rfind('\\').map_or("", |at| &found.path[..at]);
                self.note_use(Kind::Denied, 0, folder, &found.parent, access, false);
            }
            return;
        };
        access |= needed_to_rewrite(request.disposition);
        if self.check(&entry, &found.path, access).is_err() {
            self.note_use(Kind::Denied, 0, &found.path, &entry, access, false);
        }
    }

    /// Notes it if the rules of any of its names say so.
    fn note_use(
        &mut self,
        kind: Kind,
        id: u64,
        path: &str,
        entry: &Entry,
        access: u32,
        is_let: bool,
    ) {
        let by = security::who();
        let paths = self.paths(entry, path).unwrap_or_default();
        let is_folder = entry.is_directory();
        let rights = paths.iter().fold(0, |all, path| {
            let permissions = &self.permissions;
            all | permissions.audited(path, is_folder, by.identity(), access, is_let)
        });
        // As in Windows, of what has been denied everything that was asked for is said.
        let rights = match rights {
            0 => 0,
            _ if !is_let => access,
            rights => rights,
        };
        if rights != 0 {
            let path = alloc::format!("{}:{path}", self.letter);
            self.notes
                .extend(Note::new(kind, id, path, is_folder, rights));
        }
    }

    fn open_file(&mut self, path: &str, access: u32, request: &OpenOptions) -> Result<(u64, u64)> {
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
        let mut access = access;
        let is_folder = existing
            .as_ref()
            .map_or(wants_directory, Entry::is_directory);
        match &existing {
            None => {
                security::may_open(self.letter, &path, access)?;
                if request.disposition != file::OPEN {
                    self.check_new(&path, is_folder)?;
                }
                if access & rights::MAXIMUM_ALLOWED != 0 {
                    access |= access::ALL;
                }
            }
            Some(entry) if request.options & OpenOptions::FOR_RUNNING != 0 => {
                self.check(entry, &path, file::EXECUTE)?;
            }
            Some(entry) => {
                let needed = access | needed_to_rewrite(request.disposition);
                let mut given = self.check(entry, &path, needed)?;
                if entry.attributes & fat::READ_ONLY != 0 && !entry.is_directory() {
                    // Of everything that is possible, writing in it is not.
                    given &= !(WRITE_ACCESS | file::DELETE_CHILD);
                }
                access |= given;
            }
        }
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
                    // Read-only, hidden and system.
                    const GIVEN: u8 = 0x07;
                    let given = request.attributes as u8 & GIVEN;
                    // Another one may have been deleted from outside windrost.
                    self.permissions.forgotten(&mut self.volume, &path)?;
                    if self.letter == 'C' {
                        let by = security::who();
                        self.permissions
                            .created(&mut self.volume, &path, wants_directory, &by)?;
                    }
                    let security = self.wanted_security(&path, wants_directory);
                    let created =
                        self.volume
                            .create_with(&parent, &name, kind | given, security.as_deref());
                    let entry = match created {
                        Ok(entry) => entry,
                        Err(error) => {
                            let _ = self.permissions.forgotten(&mut self.volume, &path);
                            return Err(error);
                        }
                    };
                    self.refresh_folder(&entry);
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
            let mut names = shared.used().filter(|name| name.is_of(&entry));
            if names.any(|name| name.delete_pending) {
                return Err(Status::DELETE_PENDING);
            }
            let compatible = |h: &Handle| coexist((access, request.share), (h.access, h.share));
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

    /// The paths of all the names of a file, the given one first.
    fn paths(&mut self, entry: &Entry, path: &str) -> Result<Vec<String>> {
        let mut paths = alloc::vec![String::from(path)];
        if self.letter == 'C' && !entry.is_directory() {
            let others = self.volume.paths(entry)?.into_iter();
            paths.extend(others.filter(|other| other != path));
        }
        Ok(paths)
    }

    /// Whether the current thread can do that with something that exists. Returns what it is given
    /// if it has asked for all that is possible. If it has several names, only what is allowed with
    /// all of them.
    fn check(&mut self, entry: &Entry, path: &str, wanted: u32) -> Result<u32> {
        let maximum = wanted & rights::MAXIMUM_ALLOWED != 0;
        let specific = wanted & access::ALL;
        let paths = self.paths(entry, path)?;
        let mut granted = access::ALL;
        for path in &paths {
            security::may_open(self.letter, path, specific)?;
            granted &= self.granted(path, entry.is_directory(), specific, maximum);
        }
        // Only this name would go, and the others would stay in their folders.
        if paths.len() > 1 && granted & file::DELETE == 0 && self.is_emptied(path) {
            granted |= file::DELETE;
        }
        if specific & !granted != 0 {
            return Err(Status::ACCESS_DENIED);
        }
        if !maximum {
            return Ok(0);
        }
        // What is never allowed there does not count.
        let is_allowed = |&bit: &u32| {
            let mut paths = paths.iter();
            paths.all(|path| security::may_open(self.letter, path, bit).is_ok())
        };
        let bits = (0..u32::BITS).map(|bit| 1 << bit);
        let given = bits.filter(|bit| granted & bit != 0).filter(is_allowed);
        Ok(given.fold(0, |all, bit| all | bit))
    }

    /// What a path allows the current thread to do.
    fn granted(&self, path: &str, is_folder: bool, specific: u32, maximum: bool) -> u32 {
        let container = security::container();
        if container.is_some() && self.letter != 'C' {
            // The permissions of the others are not looked at, so nobody has let it.
            return 0;
        }
        // Those that the shortcut below does not know that are missing.
        let needs_taking = (maximum || specific & CHANGES != 0)
            && self.letter == 'C'
            && security::is_of_installer(path);
        let by = security::who();
        // Where it is only answers for the usual user.
        let is_other = self.letter == 'C' && !by.is_usual();
        if is_other || self.permissions.has(path) || needs_taking || container.is_some() {
            let what = container.as_ref().map(|container| container.what());
            return self
                .permissions
                .granted(path, is_folder, by.identity(), what);
        }
        // Nobody has decided anything: it is enough to look at where it is.
        let changes = || security::may_change(self.letter, path, kind_of(is_folder)).is_ok();
        match specific & CHANGES == 0 && !maximum || changes() {
            true => access::ALL,
            false => access::ALL & !CHANGES,
        }
    }

    /// Whether the folder where something is lets the current thread delete what is inside.
    fn is_emptied(&self, path: &str) -> bool {
        let folder = path.rfind('\\').map_or("", |at| &path[..at]);
        let container = security::container();
        let what = container.as_ref().map(|container| container.what());
        let by = security::who();
        self.permissions.granted(folder, true, by.identity(), what) & file::DELETE_CHILD != 0
    }

    /// Whether the current thread can create something in that path.
    fn check_new(&self, path: &str, is_folder: bool) -> Result {
        let folder = path.rfind('\\').map_or("", |at| &path[..at]);
        let container = security::container();
        if container.is_some() && self.letter != 'C' {
            return Err(Status::ACCESS_DENIED);
        }
        let by = security::who();
        let is_other = self.letter == 'C' && !by.is_usual();
        if !is_other && !self.permissions.has(folder) && container.is_none() {
            return security::may_change(self.letter, path, kind_of(is_folder));
        }
        security::may_open(self.letter, path, file::WRITE_DATA)?;
        let needed = match is_folder {
            true => file::APPEND_DATA,
            false => file::WRITE_DATA,
        };
        let what = container.as_ref().map(|container| container.what());
        match self.permissions.granted(folder, true, by.identity(), what) & needed {
            0 => Err(Status::ACCESS_DENIED),
            _ => Ok(()),
        }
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
        let (parts, slash) = match split_drive(path)? {
            (letter, rest) if letter == self.letter => split_rest(rest)?,
            _ => return Err(Status::OBJECT_PATH_NOT_FOUND),
        };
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
            if open.any(|s| {
                s.entry.location == parent.location && s.used().any(|name| name.delete_pending)
            }) {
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
                return Ok(Step::Elsewhere(redirect(
                    self.letter,
                    &path,
                    &target,
                    rest,
                    slash,
                )));
            }
            path.push('\\');
            path += existing.as_ref().map_or(name, |entry| entry.name.as_str());
        }
        if parts.is_empty() {
            path.push('\\');
            if let Some(root) = &mut existing {
                [root.created, root.modified] = self.volume.times(root)?;
            }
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
        let (entry, old_path) = (self.entry(id)?, self.path(id)?);
        if Volume::is_root(&entry) {
            return Err(Status::ACCESS_DENIED);
        }
        let inside = alloc::format!("{old_path}\\");
        // Whoever has something inside it open would lose the path.
        if entry.is_directory() && self.is_open_inside(&inside) {
            return Err(Status::ACCESS_DENIED);
        }
        let found = self.look_up(target, false)?;
        security::may_open(self.letter, &found.path, file::DELETE)?;
        let is_folder = entry.is_directory();
        match &found.existing {
            Some(existing) if existing.location != entry.location => {
                self.check(existing, &found.path, file::DELETE)?;
                self.check_new(&found.path, is_folder)?;
            }
            Some(_) => {}
            None => self.check_new(&found.path, is_folder)?,
        }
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
            if existing.location != entry.location
                || !Name::new(&entry, String::new()).is_of(&existing)
            {
                if !replace {
                    return Err(Status::OBJECT_NAME_COLLISION);
                }
                if existing.is_folder()
                    || existing.attributes & fat::READ_ONLY != 0
                    || self.is_name_open(&existing)
                {
                    return Err(Status::ACCESS_DENIED);
                }
                replaced = Some(existing);
            }
        }
        if is_folder {
            self.expect_changes();
        }
        // It takes its permissions with it, also those it inherited, except for what the system puts in
        // its place. This goes first because it can fail without consequences.
        let keeps = self.letter == 'C' && security::level() < integrity::SYSTEM;
        let permissions = &mut self.permissions;
        permissions.moved(&mut self.volume, &old_path, &path, is_folder, keeps)?;
        let renamed = self
            .volume
            .rename(&entry, &found.parent, name, replaced.as_ref());
        let renamed = match renamed {
            Ok(renamed) => renamed,
            Err(error) => {
                let permissions = &mut self.permissions;
                let _ = permissions.moved(&mut self.volume, &path, &old_path, is_folder, keeps);
                return Err(error);
            }
        };
        self.refresh_folder(&entry);
        self.refresh_folder(&renamed);
        if replaced.is_some() {
            self.note_name(&path, notify::REMOVED, false);
        }
        self.note_renamed(&old_path, &path, entry.is_folder());
        self.secure_moved(&old_path, &path, &renamed);
        let shared = self.shared(id)?;
        let name = shared.name(id)?;
        let is_pending = name.delete_pending;
        *name = Name::new(&renamed, path);
        name.delete_pending = is_pending;
        shared.entry = renamed;
        Ok(())
    }

    fn is_open_inside(&self, folder: &str) -> bool {
        let mut names = self.open.iter().flat_map(Shared::used);
        names.any(|name| name.path.starts_with(folder))
    }

    /// Whether someone has a file open by that name.
    fn is_name_open(&self, entry: &Entry) -> bool {
        self.open.iter().any(|shared| shared.uses(entry))
    }

    /// Gives an open file one more name.
    fn link(&mut self, id: u64, target: &str, replace: bool) -> Result {
        let entry = self.entry(id)?;
        if entry.is_folder() {
            return Err(Status::FILE_IS_A_DIRECTORY);
        }
        // Whoever cannot change it by its name would be able to by the new one.
        let path = self.path(id)?;
        self.check(&entry, &path, file::WRITE_DATA | file::WRITE_ATTRIBUTES)?;
        let found = self.look_up(target, false)?;
        security::may_open(self.letter, &found.path, file::DELETE)?;
        self.check_new(&found.path, false)?;
        if found.name.is_empty() || found.slash {
            return Err(Status::OBJECT_NAME_INVALID);
        }
        if let Some(existing) = found.existing {
            if !replace {
                return Err(Status::OBJECT_NAME_COLLISION);
            }
            let is_kept = existing.is_folder() || existing.attributes & fat::READ_ONLY != 0;
            if is_kept || self.is_name_open(&existing) {
                return Err(Status::ACCESS_DENIED);
            }
            if existing.location == entry.location {
                return Ok(());
            }
            self.check(&existing, &found.path, file::DELETE)?;
            self.volume.remove(&existing)?;
            self.refresh_folder(&existing);
            self.note_name(&found.path, notify::REMOVED, false);
        }
        // First, because it can fail without consequences.
        self.permissions
            .linked(&mut self.volume, &path, &found.path)?;
        let linked = self.volume.link(&entry, &found.parent, &found.name);
        match linked {
            Ok(linked) => {
                self.refresh_folder(&linked);
                self.secure(&found.path, &linked);
            }
            Err(error) => {
                let _ = self.permissions.forgotten(&mut self.volume, &found.path);
                return Err(error);
            }
        }
        self.note_name(&found.path, notify::ADDED, false);
        Ok(())
    }

    fn register(&mut self, entry: Entry, path: String, access: u32, request: &OpenOptions) -> u64 {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let mut handle = Handle {
            id,
            name: 0,
            access,
            share: request.share,
            delete_on_close: request.options & file::DELETE_ON_CLOSE != 0,
            steps_aside: false,
        };
        let location = entry.location;
        match self.open.iter_mut().find(|s| s.entry.location == location) {
            Some(shared) => {
                let names = &shared.names;
                let known = (0..names.len()).find(|&i| names[i].is_of(&entry) && shared.is_used(i));
                handle.name = known.unwrap_or_else(|| {
                    shared.names.push(Name::new(&entry, path));
                    shared.names.len() - 1
                });
                shared.handles.push(handle);
            }
            None => self.open.push(Shared {
                names: alloc::vec![Name::new(&entry, path)],
                entry,
                handles: alloc::vec![handle],
                mapped: Weak::new(),
            }),
        }
        id
    }

    fn remove(&mut self, entry: &Entry, path: &str) -> Result {
        // Between being marked and now it may have stopped being empty.
        if Volume::is_root(entry) || entry.is_directory() && !self.volume.is_empty(entry)? {
            return Err(Status::DIRECTORY_NOT_EMPTY);
        }
        // With another name, it may have other permissions.
        let others = self.paths(entry, path)?;
        self.volume.remove(entry)?;
        self.refresh_folder(entry);
        self.permissions.forgotten(&mut self.volume, path)?;
        if let Some(other) = others.get(1) {
            self.queue(other);
        }
        Ok(())
    }

    /// The folder of an entry that comes, goes or changes its name has a new date. Whoever has it
    /// open has to see it, and must not put the old one back when changing something else.
    fn refresh_folder(&mut self, entry: &Entry) {
        let is_it = |shared: &&mut Shared| {
            shared.entry.is_directory() && self.volume.is_in(entry, &shared.entry)
        };
        if let Some(folder) = self.open.iter_mut().find(is_it)
            && let Ok([_, modified]) = self.volume.times(&folder.entry)
        {
            folder.entry.modified = modified;
        }
    }

    /// Deletes what would have been deleted on closing.
    fn remove_pending(&mut self) {
        let mut pending = Vec::new();
        for shared in core::mem::take(&mut self.open) {
            for (i, name) in shared.names.iter().enumerate() {
                let mut handles = shared.handles.iter().filter(|h| h.name == i);
                let is_used = shared.is_used(i);
                if handles.any(|h| h.delete_on_close) || is_used && name.delete_pending {
                    pending.push((name.path.clone(), shared.entry_of(name)));
                }
            }
        }
        // What is inside a folder, before the folder itself.
        pending.sort_by_key(|(path, _)| core::cmp::Reverse(path.len()));
        for (path, entry) in pending {
            if let Err(error) = self.remove(&entry, &path) {
                println!("{}: error {:#x} al borrar {path}", self.letter, error.0);
            }
        }
    }

    fn close(&mut self, id: u64) {
        self.stop_watching(id);
        let has_it = |shared: &Shared| shared.handles.iter().any(|h| h.id == id);
        let Some(index) = self.open.iter().position(has_it) else {
            return;
        };
        let shared = &mut self.open[index];
        let handle = shared.handles.iter().position(|h| h.id == id);
        let closed = shared
            .handles
            .swap_remove(handle.expect("se acaba de encontrar"));
        let name = &mut shared.names[closed.name];
        name.delete_pending |= closed.delete_on_close;
        let is_last = !shared.is_used(closed.name);
        let name = &shared.names[closed.name];
        let removed =
            (is_last && name.delete_pending).then(|| (name.path.clone(), shared.entry_of(name)));
        if shared.handles.is_empty() {
            self.open.swap_remove(index);
        }
        let Some((path, entry)) = removed else { return };
        // Its rules go with it.
        let noted = self.notes.len();
        if self.permissions.has_audit() {
            self.note_use(Kind::Deleted, id, &path, &entry, file::DELETE, true);
        }
        match self.remove(&entry, &path) {
            Ok(()) => self.note_name(&path, notify::REMOVED, entry.is_folder()),
            Err(error) => {
                self.notes.truncate(noted);
                let name = &entry.name;
                println!("{}: error {:#x} al cerrar {name}", self.letter, error.0);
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
        crate::pe::detach(&alloc::format!("C:{}", found.path));
    }
}

/// Opens a file. The number tells what has happened: opened, created…
pub fn open(path: &str, options: &OpenOptions) -> Result<(OpenFile, u64)> {
    let through = names::through_device(path);
    let path = through.as_deref().unwrap_or(path);
    let opened = open_any(path, options);
    system::file_opened(path, options, &opened);
    opened
}

/// Those that are open in `C:`: their number and their path.
pub fn open_files() -> Vec<(u64, String)> {
    let found = with_files(|files| {
        let handles = files.open.iter().flat_map(|one| &one.handles);
        let all: Vec<u64> = handles.map(|one| one.id).collect();
        let paths = all.into_iter().filter_map(|id| {
            let path = files.path(id).ok()?;
            Some((id, alloc::format!("C:{path}")))
        });
        Ok(paths.collect())
    });
    found.unwrap_or_default()
}

fn open_any(path: &str, options: &OpenOptions) -> Result<(OpenFile, u64)> {
    let access = expand_access(options.access);
    if access & rights::SYSTEM_SECURITY != 0 {
        security::need(privilege::SECURITY)?;
    }
    let new = |id, access, outside, local| OpenFile {
        id,
        access,
        position: Mutex::new(0),
        scan: Mutex::new(None),
        next_extended: Mutex::new(0),
        link: Link::new(),
        is_asynchronous: options.options & file::SYNCHRONOUS_ANY == 0,
        outside,
        local,
    };
    let (letter, rest) = split_drive(path)?;
    if let Some(local) = plugged::find(letter) {
        let (id, information) = local.open(path, access, options)?;
        let access = local.with(|files| files.access(id))?;
        return Ok((new(id, access, None, Some(local)), information));
    }
    if letter != 'C' {
        let drive = shared::drive(letter).ok_or(Status::OBJECT_PATH_NOT_FOUND)?;
        let (parts, slash) = split_rest(rest)?;
        let (file, information) = shared::open(drive, &parts, slash, access, options)?;
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        return Ok((new(id, access, Some(Arc::new(file)), None), information));
    }
    if changes(access, options.disposition) {
        let follow = options.options & file::OPEN_REPARSE_POINT == 0;
        detach_images(path, follow, access & file::DELETE != 0);
    }
    let (id, information, access) = with_files(|files| {
        let (id, information) = files.open(path, access, options)?;
        Ok((id, information, files.access(id)?))
    })?;
    Ok((new(id, access, None, None), information))
}

impl OpenFile {
    /// Does something with the files of the disk where it is.
    fn files<T>(&self, action: impl FnOnce(&mut Files) -> Result<T>) -> Result<T> {
        match &self.local {
            Some(local) => local.with(action),
            None => with_files(action),
        }
    }

    /// Whether whoever has it is going to close it when the drive goes away. What is written through it
    /// could be lost, so that one always prevents it.
    pub fn step_aside(&self, does: bool) -> Result {
        self.files(|files| {
            let shared = files.shared(self.id)?;
            let handle = shared.handles.iter_mut().find(|h| h.id == self.id);
            let handle = handle.ok_or(Status::INVALID_HANDLE)?;
            handle.steps_aside = does && handle.access & WRITE_ACCESS == 0;
            Ok(())
        })
    }

    /// What it is known by in the traces.
    pub fn number(&self) -> u64 {
        self.id
    }

    /// Up-to-date data of the file.
    pub fn entry(&self) -> Result<Entry> {
        if let Some(outside) = &self.outside {
            return outside.entry();
        }
        self.files(|files| files.entry(self.id))
    }

    /// Path without the drive.
    pub fn path(&self) -> Result<String> {
        if let Some(outside) = &self.outside {
            return Ok(outside.path());
        }
        self.files(|files| files.path(self.id))
    }

    /// Path with the drive.
    pub fn full_path(&self) -> Result<String> {
        let start = match &self.outside {
            Some(outside) => outside.drive.start(),
            None => alloc::format!("{}:", self.drive()),
        };
        Ok(start + &self.path()?)
    }

    pub fn drive(&self) -> char {
        match (&self.outside, &self.local) {
            (Some(file), _) => file.drive.letter,
            (None, Some(local)) => local.letter,
            (None, None) => 'C',
        }
    }

    pub fn is_asynchronous(&self) -> bool {
        self.is_asynchronous
    }

    /// The rights it was opened with.
    pub fn access(&self) -> u32 {
        self.access
    }

    /// It is in the computer, which can change it or take it away at any time.
    pub fn is_outside(&self) -> bool {
        self.outside.is_some()
    }

    /// It may stop being there at any time.
    pub fn can_leave(&self) -> bool {
        self.outside.is_some() || self.local.is_some()
    }

    /// Changes the name or the folder. `target` is an NT path.
    pub fn rename(&self, target: &str, replace: bool) -> Result {
        self.require(file::DELETE)?;
        let through = names::through_device(target);
        let target = through.as_deref().unwrap_or(target);
        let (letter, rest) = split_drive(target)?;
        if letter != self.drive() {
            return Err(Status::NOT_SAME_DEVICE);
        }
        if let Some(outside) = &self.outside {
            let parts = split_rest(rest)?.0;
            let path = alloc::format!("\\{}", parts.join("\\"));
            security::may_change(letter, &path, security::Kind::File)?;
            return outside.rename(&parts, replace);
        }
        if replace && self.local.is_none() {
            detach_images(target, false, false);
        }
        self.files(|files| files.rename(self.id, target, replace))
    }

    /// Gives the file one more name, in the same drive. `target` is an NT path.
    pub fn add_name(&self, target: &str, replace: bool) -> Result {
        let through = names::through_device(target);
        let target = through.as_deref().unwrap_or(target);
        let (letter, _) = split_drive(target)?;
        if letter != self.drive() {
            return Err(Status::NOT_SAME_DEVICE);
        }
        if self.outside.is_some() {
            return Err(Status::NOT_SUPPORTED);
        }
        if self.local.as_ref().is_some_and(|local| !local.can_write) {
            return Err(Status::MEDIA_WRITE_PROTECTED);
        }
        if replace && self.local.is_none() {
            detach_images(target, false, false);
        }
        self.files(|files| files.link(self.id, target, replace))
    }

    /// How many names it has.
    pub fn names(&self) -> Result<u32> {
        if self.outside.is_some() {
            return Ok(1);
        }
        self.files(|files| {
            let entry = files.entry(self.id)?;
            files.volume.links(&entry)
        })
    }

    /// The same file for a section, which gets in nobody's way when opening it even if it is still
    /// there when this one is closed.
    pub fn for_section(&self) -> Result<Self> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        if self.outside.is_none() {
            self.files(|files| {
                let shared = files.shared(self.id)?;
                let handle = shared.handles.iter().find(|h| h.id == self.id);
                let name = handle.ok_or(Status::INVALID_HANDLE)?.name;
                shared.handles.push(Handle {
                    id,
                    name,
                    access: 0,
                    share: SHARED_ACCESS,
                    delete_on_close: false,
                    steps_aside: false,
                });
                Ok(())
            })?;
        }
        Ok(Self {
            id,
            access: self.access & (READ_ACCESS | WRITE_ACCESS),
            position: Mutex::new(0),
            scan: Mutex::new(None),
            next_extended: Mutex::new(0),
            link: Link::new(),
            is_asynchronous: false,
            outside: self.outside.clone(),
            local: self.local.clone(),
        })
    }

    /// What is seen by those who have it in their memory, or something new if there is nobody.
    pub fn body(&self, new: impl FnOnce() -> Arc<Body>) -> Result<Arc<Body>> {
        // Outside the lock: dropping it closes a file.
        let new = new();
        if let Some(outside) = &self.outside {
            return Ok(outside.body(new));
        }
        self.files(|files| {
            let shared = files.shared(self.id)?;
            if let Some(body) = shared.mapped.upgrade() {
                return Ok(body);
            }
            shared.mapped = Arc::downgrade(&new);
            Ok(new.clone())
        })
    }

    pub fn mapped(&self) -> Option<Arc<Body>> {
        if let Some(outside) = &self.outside {
            return outside.mapped();
        }
        self.files(|files| Ok(files.shared(self.id)?.mapped.upgrade()))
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
        if let Some(outside) = &self.outside {
            return Ok(outside.is_delete_pending());
        }
        self.files(|files| Ok(files.shared(self.id)?.name(self.id)?.delete_pending))
    }

    /// Whether the current thread can execute it.
    pub fn check_run(&self) -> Result {
        if self.can_leave() {
            return Ok(());
        }
        self.files(|files| {
            let (entry, path) = (files.entry(self.id)?, files.path(self.id)?);
            files.check(&entry, &path, file::EXECUTE).map(drop)
        })
    }

    /// It is in a drive that keeps the permissions.
    pub fn has_permissions(&self) -> bool {
        !self.can_leave()
    }

    /// The parts of its descriptor that are asked for, in a single block.
    pub fn security(&self, wanted: u32) -> Result<Vec<u8>> {
        if !self.has_permissions() {
            return Err(Status::NOT_SUPPORTED);
        }
        // The rest can be asked for together with it.
        if wanted & !access::AUDIT_PART != 0 || wanted == 0 {
            self.require(file::READ_CONTROL)?;
        }
        if wanted & access::AUDIT_PART != 0 {
            self.require(rights::SYSTEM_SECURITY)?;
        }
        self.files(|files| {
            let is_folder = files.entry(self.id)?.is_directory();
            let path = files.path(self.id)?;
            Ok(files.permissions.describe(&path, is_folder, wanted))
        })
    }

    /// Changes the parts of its descriptor that are given.
    pub fn set_security(&self, given: u32, descriptor: &[u8]) -> Result {
        if !self.has_permissions() {
            return Err(Status::NOT_SUPPORTED);
        }
        if given & access::AUDIT_PART != 0 {
            self.require(rights::SYSTEM_SECURITY)?;
        }
        if given & access::LIST_PART != 0 {
            self.require(file::WRITE_DAC)?;
        }
        if given & (access::OWNER_PART | access::GROUP_PART | access::LABEL_PART) != 0 {
            self.require(file::WRITE_OWNER)?;
        }
        self.change_security(given, descriptor)
    }

    /// Those that whoever has just created it wants. If they cannot be set, it is not created.
    pub fn set_first_security(&self, descriptor: &[u8]) -> Result {
        if !self.has_permissions() || descriptor.len() < 20 {
            return Ok(());
        }
        let control = u16::from_le_bytes([descriptor[2], descriptor[3]]);
        let mut given = 0;
        if descriptor[4..8] != [0; 4] {
            given |= access::OWNER_PART;
        }
        if control & access::LIST_PRESENT != 0 {
            given |= access::LIST_PART;
            if control & access::PROTECTED == 0 {
                // To what is asked for, what is inherited is added.
                given |= access::UNPROTECT;
            }
        }
        if control & access::AUDIT_PRESENT != 0 {
            given |= access::LABEL_PART;
            let list = access::part(descriptor, 2).and_then(access::rules_of);
            if access::Rules(list.unwrap_or_default()).any(|rule| rule.kind == access::AUDIT) {
                given |= access::AUDIT_PART;
            }
        }
        if given == 0 {
            return Ok(());
        }
        let has_right = match given & access::AUDIT_PART {
            0 => Ok(()),
            _ => security::need(privilege::SECURITY),
        };
        let done = has_right.and_then(|()| self.change_security(given, descriptor));
        done.inspect_err(|_| {
            let _ = self.files(|files| {
                files.shared(self.id)?.name(self.id)?.delete_pending = true;
                Ok(())
            });
        })
    }

    fn change_security(&self, given: u32, descriptor: &[u8]) -> Result {
        let by = security::who();
        self.files(|files| {
            let (entry, path) = (files.entry(self.id)?, files.path(self.id)?);
            let paths = files.paths(&entry, &path)?;
            if !paths.iter().all(|path| security::may_protect(path)) {
                return Err(Status::ACCESS_DENIED);
            }
            if entry.is_directory() {
                files.expect_changes();
            }
            for path in &paths {
                let volume = &mut files.volume;
                files
                    .permissions
                    .change(volume, path, given, descriptor, by.identity())?;
                files.note(path, notify::MODIFIED, notify::SECURITY);
            }
            files.secure(&path, &entry);
            Ok(())
        })
    }

    fn require(&self, access: u32) -> Result {
        if self.access & access != 0 {
            Ok(())
        } else {
            Err(Status::ACCESS_DENIED)
        }
    }

    /// The memory has to be of the kernel.
    pub fn read(&self, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        enum Step {
            Done(usize),
            Flight(Flight),
        }
        self.require(READ_ACCESS)?;
        if let Some(outside) = &self.outside {
            return outside.read(offset, buffer);
        }
        let step = self.files(|files| {
            let entry = files.entry(self.id)?;
            if entry.is_directory() {
                return Err(Status::INVALID_PARAMETER);
            }
            if entry.is_link() {
                return Ok(Step::Done(0));
            }
            match files.volume.plan(&entry, offset, buffer.len())? {
                Some(flight) => Ok(Step::Flight(flight)),
                None => files.volume.read(&entry, offset, buffer).map(Step::Done),
            }
        });
        match step? {
            Step::Done(count) => Ok(count),
            Step::Flight(flight) => flight.run(buffer),
        }
    }

    /// Writes at `offset`, or at the end if it is `None`. Returns where it has written.
    pub fn write(&self, offset: Option<u64>, data: &[u8]) -> Result<u64> {
        self.require(WRITE_ACCESS)?;
        // With only append permission, the requested position does not count.
        let append = self.access & file::WRITE_DATA == 0;
        if let Some(outside) = &self.outside {
            return outside.write(offset.filter(|_| !append), data);
        }
        self.modify(|volume, entry| {
            let offset = match offset {
                Some(offset) if !append => offset,
                _ => entry.size,
            };
            volume.write(entry, offset, data)?;
            Ok(offset)
        })
    }

    /// Waits until what has been written is on disk.
    pub fn flush(&self) -> Result {
        self.require(WRITE_ACCESS)?;
        match &self.outside {
            Some(outside) => outside.flush(),
            None => self.files(|files| files.volume.flush()),
        }
    }

    pub fn set_size(&self, size: u64) -> Result {
        self.require(file::WRITE_DATA)?;
        if let Some(outside) = &self.outside {
            return outside.set_size(size);
        }
        self.modify(|volume, entry| volume.set_size(entry, size))
    }

    fn modify<T>(&self, action: impl FnOnce(&mut Volume, &mut Entry) -> Result<T>) -> Result<T> {
        self.files(|files| {
            let mut entry = files.entry(self.id)?;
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
        if self.outside.is_some() {
            return Err(Status::NOT_A_REPARSE_POINT);
        }
        self.files(|files| {
            let entry = files.entry(self.id)?;
            files.link_data(&entry)
        })
    }

    /// Turns an empty file into a link, or an empty folder into a link to another one.
    pub fn set_link(&self, data: &[u8]) -> Result {
        self.require(file::WRITE_DATA | file::WRITE_ATTRIBUTES)?;
        // A link sends whoever follows it, who may be of a higher level, somewhere else.
        security::require(integrity::HIGH).map_err(|_| Status::PRIVILEGE_NOT_HELD)?;
        link_target(data)?;
        // Other systems would not understand it.
        if self.can_leave() {
            return Err(Status::NOT_SUPPORTED);
        }
        self.files(|files| {
            let mut entry = files.entry(self.id)?;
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
            files.shared(self.id)?.entry = entry.clone();
            let path = files.path(self.id)?;
            files.secure(&path, &entry);
            Ok(())
        })
    }

    /// Changes the attributes and the dates; a zero keeps the existing value.
    pub fn set_basic(&self, attributes: u32, created: i64, modified: i64) -> Result {
        const SETTABLE: u32 = 0x27; // read-only, hidden, system and archive
        self.require(file::WRITE_ATTRIBUTES)?;
        if let Some(outside) = &self.outside {
            return outside.set_basic(attributes, created, modified);
        }
        self.files(|files| {
            let mut entry = files.entry(self.id)?;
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
            files.shared(self.id)?.entry = entry;
            let path = files.path(self.id)?;
            let filter = notify::ATTRIBUTES | notify::LAST_WRITE | notify::CREATION;
            files.note(&path, notify::MODIFIED, filter);
            Ok(())
        })
    }

    /// Marks the file to be deleted on closing, or unmarks it.
    pub fn set_delete(&self, delete: bool) -> Result {
        self.require(file::DELETE)?;
        if let Some(outside) = &self.outside {
            return outside.set_delete(delete);
        }
        self.files(|files| {
            let entry = files.entry(self.id)?;
            if delete {
                if Volume::is_root(&entry) || entry.attributes & fat::READ_ONLY != 0 {
                    return Err(Status::CANNOT_DELETE);
                }
                if entry.is_directory() && !files.volume.is_empty(&entry)? {
                    return Err(Status::DIRECTORY_NOT_EMPTY);
                }
            }
            files.shared(self.id)?.name(self.id)?.delete_pending = delete;
            Ok(())
        })
    }

    /// Next entry of the folder. The pattern only counts at the start.
    pub fn next_entry(&self, pattern: Option<&str>, restart: bool) -> Result<Entry> {
        let mut scan = self.scan.lock();
        let first = restart || scan.is_none();
        if first {
            let mut entries = match &self.outside {
                Some(outside) if outside.is_directory() => outside.list()?,
                Some(_) => return Err(Status::INVALID_PARAMETER),
                None => self.files(|files| {
                    let directory = files.entry(self.id)?;
                    if !directory.is_folder() {
                        return Err(Status::INVALID_PARAMETER);
                    }
                    if directory.is_link() {
                        // Opened itself, a link is an empty folder.
                        return Ok(directory.dots());
                    }
                    files.volume.list(&directory)
                })?,
            };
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

impl OpenFile {
    /// How much fits in its drive, and how much is left.
    pub fn space(&self) -> Result<VolumeSizeInformation> {
        if let Some(outside) = &self.outside {
            let (space, _) = outside.space()?;
            let sector = space.sector.max(1);
            let unit = space.unit.max(sector);
            return Ok(VolumeSizeInformation {
                total: (space.total / unit as u64) as i64,
                free: (space.free / unit as u64) as i64,
                sectors_per_unit: unit / sector,
                sector_size: sector,
            });
        }
        self.files(|files| {
            let (total, sectors_per_unit) = files.volume.geometry();
            Ok(VolumeSizeInformation {
                total: total as i64,
                free: files.volume.free_clusters()? as i64,
                sectors_per_unit,
                sector_size: 512,
            })
        })
    }

    pub fn volume(&self) -> Result<VolumeName> {
        if let Some(local) = &self.local {
            return Ok(VolumeName {
                serial: local.serial,
                label: local.label.lock().clone(),
                system: local.system,
                attributes: attributes_of(local.system),
                device: local.device(),
            });
        }
        Ok(match &self.outside {
            Some(outside) => {
                let (space, label) = outside.space()?;
                // Of what another computer has, only what is seen from here is told.
                let system = match label {
                    Some(_) => "NTFS",
                    None => "VBoxSharedFolderFS",
                };
                VolumeName {
                    serial: space.serial,
                    label: label.unwrap_or_else(|| alloc::format!("VBOX_{}", outside.drive.name)),
                    system,
                    attributes: attributes_of(""),
                    device: outside.drive.device(),
                }
            }
            None => {
                let (system, label) = self.files(|files| {
                    let (_, label) = files.volume.identity()?;
                    Ok((files.volume.system(), label))
                })?;
                // Older versions gave no name to theirs.
                let is_old = system != "NTFS" && label.is_empty();
                VolumeName {
                    serial: SERIAL,
                    label: if is_old { "WINDROST".into() } else { label },
                    system,
                    attributes: attributes_of(system) | HAS_PERMISSIONS,
                    device: VOLUME_DEVICE.into(),
                }
            }
        })
    }
}

/// It keeps and enforces the permissions of its files.
const HAS_PERMISSIONS: u32 = 8;

/// What a drive can do, by its format.
fn attributes_of(system: &str) -> u32 {
    /// The names keep their case and are in Unicode.
    const NAMES: u32 = 6;
    const LINKS: u32 = 0x80;
    const HARD_LINKS: u32 = 0x40_0000;
    const EXTENDED: u32 = 0x80_0000;
    match system {
        "NTFS" => NAMES | LINKS | HARD_LINKS | EXTENDED,
        _ => NAMES,
    }
}

/// The serial number given to `C:`.
const SERIAL: u32 = 0x4D49_4F53;

/// What is known of a drive, besides its size.
pub struct VolumeName {
    pub serial: u32,
    pub label: String,
    pub system: &'static str,
    /// What it is capable of, with the values of `GetVolumeInformation`.
    pub attributes: u32,
    pub device: String,
}

impl Drop for OpenFile {
    fn drop(&mut self) {
        locks::forget_file(self.id);
        system::file_closed(self.id);
        if self.outside.is_some() {
            return;
        }
        let _ = self.files(|files| {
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

/// There is a disk.
pub fn is_ready() -> bool {
    FILES.lock().is_some()
}

/// Reads a whole file.
pub fn read_file(path: &str) -> Result<Vec<u8>> {
    const MAX_SIZE: u64 = 256 << 20;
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
