//! The folders shared by the computer, each one as a drive: with the letter that the user has given
//! it in VirtualBox or, without one, from `Z:` backwards. The files are always in the computer:
//! nothing is kept here.
//!
//! And those of other computers of the network, which `lanman.exe` connects (`redirector.rs`): with
//! the letter that it says, or without any, for the paths that say the computer, such as
//! `\\server\share\file`.

use super::{
    Entry, OpenOptions, READ_ACCESS, Result, SHARED_ACCESS, WRITE_ACCESS, coexist, fat, plugged,
};
use crate::host::folders::{self, Info, Outcome, Space, flag};
use crate::redirector;
use crate::section::Body;
use crate::sync::Mutex;
use crate::{println, scheduler, security, window};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::{NETWORK_DEVICE, Status, file, integrity};

const CHECK_EVERY_MS: u64 = 2000;

pub struct Drive {
    pub letter: char,
    root: u32,
    pub name: String,
    place: String,
    is_writable: bool,
    /// The computer that has it, if it is another one of the network.
    pub server: Option<String>,
}

/// The letters that are not seen: those of the folders of the network that are used by their name.
const UNSEEN: core::ops::RangeInclusive<char> = '\u{E000}'..='\u{F8FF}';

impl Drive {
    pub fn is_seen(&self) -> bool {
        self.letter.is_ascii()
    }

    /// What its paths start with, after `\??\`.
    pub fn start(&self) -> String {
        match &self.server {
            Some(server) if !self.is_seen() => alloc::format!(r"UNC\{server}\{}", self.name),
            _ => alloc::format!("{}:", self.letter),
        }
    }

    fn is_named(&self, server: &str, share: &str) -> bool {
        let own = self.server.as_ref().map(|own| own.to_uppercase());
        own.is_some_and(|own| own == server.to_uppercase())
            && self.name.to_uppercase() == share.to_uppercase()
    }

    fn is(&self, mapping: &folders::Mapping) -> bool {
        self.root == mapping.root
            && self.name == mapping.name
            && self.place == mapping.place
            && self.is_writable == mapping.is_writable
    }

    fn check_writable(&self) -> Result {
        match self.is_writable {
            true => Ok(()),
            false => Err(Status::MEDIA_WRITE_PROTECTED),
        }
    }

    /// How Windows names the device of one of these drives.
    pub fn device(&self) -> String {
        let (letter, name) = (self.letter, &self.name);
        match &self.server {
            Some(server) if self.is_seen() => {
                alloc::format!(
                    r"\Device\LanmanRedirector\;{letter}:{:016x}\{server}\{name}",
                    0
                )
            }
            Some(server) => alloc::format!(r"{NETWORK_DEVICE}\{server}\{name}"),
            None => alloc::format!(r"\Device\VBoxMiniRdr\;{letter}:\VBoxSvr\{name}"),
        }
    }
}

static DRIVES: Mutex<Vec<Arc<Drive>>> = Mutex::new(Vec::new());

pub fn drives() -> Vec<Arc<Drive>> {
    DRIVES.lock().clone()
}

pub fn drive(letter: char) -> Option<Arc<Drive>> {
    let letter = letter.to_ascii_uppercase();
    let drives = DRIVES.lock();
    drives.iter().find(|drive| drive.letter == letter).cloned()
}

/// The one of a folder of another computer, which is connected if it was not.
pub fn reach(server: &str, share: &str) -> Result<char> {
    // Whoever is confined tells nothing to anybody outside.
    security::require(integrity::MEDIUM)?;
    let find = || {
        let drives = DRIVES.lock();
        let own = drives.iter().filter(|drive| !drive.is_seen());
        let mut own = own.filter(|drive| drive.is_named(server, share));
        own.next().map(|drive| drive.letter)
    };
    if redirector::is_served()
        && let Some(letter) = find()
    {
        return Ok(letter);
    }
    let root = redirector::connect(server, share)?;
    match find() {
        Some(letter) => Ok(letter),
        None => attach(None, root, server, share),
    }
}

/// Gives a letter to a folder of another computer or, without one, lets it be used by its name.
pub fn attach(letter: Option<char>, root: u32, server: &str, share: &str) -> Result<char> {
    let _letters = plugged::LETTERS.lock();
    let mut drives = DRIVES.lock();
    let is_free = |letter: &char| drives.iter().all(|drive| drive.letter != *letter);
    let letter = match letter {
        Some(letter) => {
            let is_other = letter != 'C' && plugged::find(letter).is_none();
            Some(letter).filter(|letter| is_other && is_free(letter))
        }
        None => UNSEEN.into_iter().find(is_free),
    };
    let letter = letter.ok_or(Status::OBJECT_NAME_COLLISION)?;
    let drive = Drive {
        letter,
        root,
        name: share.into(),
        place: String::new(),
        is_writable: true,
        server: Some(server.into()),
    };
    drives.push(Arc::new(drive));
    drop(drives);
    if letter.is_ascii() {
        window::drives_changed();
    }
    Ok(letter)
}

/// Takes away that letter or, without one, all that is used by its name of that root. If nothing
/// is forced, there cannot be anything open in it.
pub fn detach(letter: Option<char>, root: u32, force: bool) -> Result {
    let mut drives = DRIVES.lock();
    let is_it = |drive: &Arc<Drive>| {
        drive.server.is_some()
            && match letter {
                Some(letter) => drive.letter == letter,
                None => drive.root == root && !drive.is_seen(),
            }
    };
    // Each open file has its own.
    let is_used = |drive: &Arc<Drive>| is_it(drive) && Arc::strong_count(drive) > 1;
    if !force && drives.iter().any(is_used) {
        return Err(Status::SHARING_VIOLATION);
    }
    let before = drives.len();
    drives.retain(|drive| !is_it(drive));
    let found = drives.len() != before;
    drop(drives);
    match (letter, found) {
        (Some(_), false) => return Err(Status::OBJECT_NAME_NOT_FOUND),
        (Some(_), true) => window::drives_changed(),
        _ => {}
    }
    Ok(())
}

/// There is nobody left to look after those of the network.
pub fn forget_network() {
    let mut drives = DRIVES.lock();
    let was_seen = drives.iter().any(|d| d.server.is_some() && d.is_seen());
    drives.retain(|drive| drive.server.is_none());
    drop(drives);
    if was_seen {
        window::drives_changed();
    }
}

/// Keeps the drives up to date: folders can be shared, and stop being so, at any time.
pub fn share() {
    _ = scheduler::spawn("carpetas", scheduler::NORMAL, || {
        loop {
            if let Ok(mappings) = folders::mappings()
                && update(mappings)
            {
                window::drives_changed();
            }
            scheduler::sleep_ms(CHECK_EVERY_MS);
        }
    });
}

/// Is the folder still in the computer? If it does not answer, nothing changes.
fn is_there(root: u32) -> bool {
    match folders::create(root, "\\", flag::LOOK_UP, 0) {
        Ok((_, outcome, _)) => outcome == Outcome::Exists,
        Err(error) => error == Status::IO_TIMEOUT,
    }
}

/// Returns whether anything has changed.
fn update(mappings: Vec<folders::Mapping>) -> bool {
    let mut present = drives();
    present.retain(|drive| drive.server.is_none());
    let before = present.len();
    present.retain(|drive| {
        // While it is used here, the computer goes on giving its name.
        let stays = mappings.iter().any(|mapping| drive.is(mapping)) && is_there(drive.root);
        if !stays {
            folders::unmap(drive.root);
            println!("Carpeta compartida: {}: ya no está", drive.letter);
        }
        stays
    });
    let mut changed = present.len() != before;
    let letters = plugged::LETTERS.lock();
    let mut network = drives();
    network.retain(|drive| drive.server.is_some());
    let new = mappings.into_iter();
    let new = new.filter(|mapping| !present.iter().any(|drive| drive.is(mapping)));
    let (chosen, rest): (Vec<_>, Vec<_>) = new.partition(|mapping| !mapping.place.is_empty());
    // Those with their own letter go first, so that the rest do not take it.
    for mapping in chosen.into_iter().chain(rest) {
        let is_free = |&letter: &char| {
            letter != 'C'
                && plugged::find(letter).is_none()
                && present
                    .iter()
                    .chain(&network)
                    .all(|drive| drive.letter != letter)
        };
        let mut place = mapping.place.chars().map(|c| c.to_ascii_uppercase());
        let wanted = place.next().filter(char::is_ascii_uppercase);
        let wanted = wanted.filter(|_| matches!(place.next(), None | Some(':')));
        let letter = wanted
            .filter(is_free)
            .or_else(|| ('D'..='Z').rev().find(is_free));
        let Some(letter) = letter else { break };
        let Ok(root) = folders::map(&mapping.name) else {
            continue;
        };
        if !is_there(root) {
            folders::unmap(root);
            continue;
        }
        let only = if mapping.is_writable {
            ""
        } else {
            ", solo para leer"
        };
        println!("Carpeta compartida: {letter}: es «{}»{only}", mapping.name);
        present.push(Arc::new(Drive {
            letter,
            root,
            name: mapping.name,
            place: mapping.place,
            is_writable: mapping.is_writable,
            server: None,
        }));
        changed = true;
    }
    let mut drives = DRIVES.lock();
    drives.retain(|drive| drive.server.is_some());
    drives.append(&mut present);
    drop(drives);
    drop(letters);
    changed
}

/// The number that identifies a file: the computer does not give one.
fn number(drive: &Drive, path: &str) -> u64 {
    // FNV-1a.
    let start = 0xCBF2_9CE4_8422_2325 ^ drive.root as u64;
    path.to_uppercase().bytes().fold(start, |hash, byte| {
        (hash ^ byte as u64).wrapping_mul(0x100_0000_01B3)
    })
}

/// What was open in another session is no longer so.
#[derive(Clone, Copy)]
struct Handle {
    number: u64,
    session: u64,
}

/// A file or folder open in the computer. It is closed when dropped.
pub struct File {
    pub drive: Arc<Drive>,
    /// How to open it again.
    flags: u32,
    is_directory: bool,
    /// Nothing if it could not be opened again.
    handle: Mutex<Option<Handle>>,
    path: Mutex<String>,
    delete_on_close: bool,
    /// What it was opened for, and what it lets others do.
    sharing: (u32, u32),
}

/// Who has a file open here, and whether it is deleted when the last one closes it.
#[derive(Default)]
struct Uses {
    open: Vec<(u32, u32)>,
    delete: bool,
}

/// Those of each file that is open, with its drive and in capitals.
static USES: Mutex<BTreeMap<String, Uses>> = Mutex::new(BTreeMap::new());

pub(super) fn key(drive: &Drive, path: &str) -> String {
    alloc::format!("{}:{}", drive.root, path.to_uppercase())
}

/// What is seen by those who have a file in their memory. Each time it is opened is another `File`,
/// and all of them must see the same.
static BODIES: Mutex<Vec<(String, Weak<Body>)>> = Mutex::new(Vec::new());

/// Opens a file or a folder. The number tells what has happened: opened, created…
pub fn open(
    drive: Arc<Drive>,
    parts: &[&str],
    slash: bool,
    access: u32,
    request: &OpenOptions,
) -> Result<(File, u64)> {
    security::outside()?;
    if drive.server.is_some() {
        security::require(integrity::MEDIUM)?;
    }
    let options = request.options;
    let wants_directory = options & file::DIRECTORY_FILE != 0;
    let delete = options & file::DELETE_ON_CLOSE != 0;
    if wants_directory && options & file::NON_DIRECTORY_FILE != 0
        || delete && access & file::DELETE == 0
    {
        return Err(Status::INVALID_PARAMETER);
    }
    let changes = WRITE_ACCESS | file::WRITE_ATTRIBUTES | file::DELETE;
    if access & changes != 0 {
        drive.check_writable()?;
    }
    let path = alloc::format!("\\{}", parts.join("\\"));

    let key = key(&drive, &path);
    if USES.lock().get(&key).is_some_and(|uses| uses.delete) {
        return Err(Status::DELETE_PENDING);
    }
    let (_, found, info) = redirector::create(drive.root, &path, flag::LOOK_UP, 0)?;
    let exists = match found {
        Outcome::NoPath => return Err(Status::OBJECT_PATH_NOT_FOUND),
        Outcome::NoFile => false,
        _ => true,
    };
    let truncates = !matches!(
        request.disposition,
        file::OPEN | file::OPEN_IF | file::CREATE
    );
    if access & changes != 0 || truncates || !exists && request.disposition != file::OPEN {
        security::may_change(drive.letter, &path, security::Kind::File)?;
    }
    let creates = !matches!(request.disposition, file::OPEN | file::OVERWRITE);
    let sharing = (access, request.share);
    if exists {
        // On Linux, VirtualBox lets anyone open it.
        let uses = USES.lock();
        let others = uses.get(&key).map_or(&[][..], |uses| &uses.open);
        if !others.iter().all(|other| coexist(sharing, *other)) {
            return Err(Status::SHARING_VIOLATION);
        }
        drop(uses);
        if request.disposition == file::CREATE {
            return Err(Status::OBJECT_NAME_COLLISION);
        }
        let read_only = info.attributes & fat::READ_ONLY != 0;
        if info.is_directory() {
            if options & file::NON_DIRECTORY_FILE != 0 {
                return Err(Status::FILE_IS_A_DIRECTORY);
            }
            if truncates {
                return Err(Status::OBJECT_NAME_COLLISION);
            }
        } else if wants_directory || slash {
            return Err(Status::NOT_A_DIRECTORY);
        } else if read_only && (access & WRITE_ACCESS != 0 || truncates) {
            return Err(Status::ACCESS_DENIED);
        }
        if read_only && delete {
            return Err(Status::CANNOT_DELETE);
        }
    } else {
        if !creates {
            return Err(Status::OBJECT_NAME_NOT_FOUND);
        }
        if slash && !wants_directory {
            return Err(Status::OBJECT_NAME_INVALID);
        }
        drive.check_writable()?;
    }
    if truncates {
        drive.check_writable()?;
    }

    let is_directory = if exists {
        info.is_directory()
    } else {
        wants_directory
    };
    let mut flags = flag::READ_ATTRIBUTES;
    if is_directory {
        flags |= flag::DIRECTORY | flag::READ;
    }
    if access & READ_ACCESS != 0 {
        flags |= flag::READ;
    }
    if access & WRITE_ACCESS != 0 {
        flags |= flag::WRITE;
    }
    if access & (WRITE_ACCESS | file::WRITE_ATTRIBUTES) != 0 {
        flags |= flag::WRITE_ATTRIBUTES;
    }
    // Whoever only looks at the attributes gets in nobody's way.
    if access & SHARED_ACCESS != 0 {
        if request.share & file::SHARE_READ == 0 {
            flags |= flag::DENY_READ;
        }
        if request.share & file::SHARE_WRITE == 0 {
            flags |= flag::DENY_WRITE;
        }
    }
    let mut first = flags;
    if truncates {
        first |= flag::OVERWRITE_IF_EXISTS | flag::WRITE;
    } else if request.disposition == file::CREATE {
        first |= flag::FAIL_IF_EXISTS;
    }
    if !creates {
        first |= flag::FAIL_IF_NEW;
    }
    if !exists {
        // It is not created only to look at its attributes.
        first |= flag::READ | flag::WRITE_ATTRIBUTES;
    }
    let session = redirector::session(drive.root);
    const KEPT: u32 = 0x07;
    let own = request.attributes & KEPT;
    let (number, outcome, _) =
        redirector::create(drive.root, &path, first, own | file::ATTRIBUTE_ARCHIVE)?;
    let information = match outcome {
        Outcome::NoPath => return Err(Status::OBJECT_PATH_NOT_FOUND),
        Outcome::NoFile => return Err(Status::OBJECT_NAME_NOT_FOUND),
        // Someone has created it in between.
        _ if number == u64::MAX => return Err(Status::OBJECT_NAME_COLLISION),
        Outcome::Created => file::CREATED,
        _ if request.disposition == file::SUPERSEDE => file::SUPERSEDED,
        _ if truncates => file::OVERWRITTEN,
        _ => file::OPENED,
    };
    if outcome == Outcome::Created && own != 0 && !is_directory {
        // When creating it, only the computer decides them.
        let attributes = own | file::ATTRIBUTE_ARCHIVE;
        _ = redirector::set_info(drive.root, number, attributes, 0, 0);
    }
    USES.lock().entry(key).or_default().open.push(sharing);
    let file = File {
        drive,
        flags: flags | flag::FAIL_IF_NEW,
        is_directory,
        handle: Mutex::new(Some(Handle { number, session })),
        path: Mutex::new(path),
        delete_on_close: delete,
        sharing,
    };
    Ok((file, information))
}

impl File {
    /// Does something with the handle, after opening it again if it is from before the machine
    /// recovered its state.
    fn with<T>(&self, action: impl FnOnce(u32, u64) -> Result<T>) -> Result<T> {
        let session = redirector::session(self.drive.root);
        let mut handle = self.handle.lock();
        let number = match *handle {
            Some(handle) if handle.session == session => handle.number,
            _ => self.open_again(&mut handle, session)?,
        };
        action(self.drive.root, number)
    }

    fn open_again(&self, handle: &mut Option<Handle>, session: u64) -> Result<u64> {
        *handle = None;
        let path = self.path.lock().clone();
        let (number, outcome, _) = redirector::create(self.drive.root, &path, self.flags, 0)?;
        if number == u64::MAX || outcome != Outcome::Exists {
            return Err(Status::OBJECT_NAME_NOT_FOUND);
        }
        *handle = Some(Handle { number, session });
        Ok(number)
    }

    /// Closes it in the computer, which does not let some things be done with it open.
    fn close(&self, handle: &mut Option<Handle>) {
        if let Some(handle) = handle.take()
            && handle.session == redirector::session(self.drive.root)
        {
            redirector::close(self.drive.root, handle.number);
        }
    }

    fn describe(&self, path: &str, name: &str, info: &Info) -> Entry {
        let number = number(&self.drive, path);
        let times = [info.created, info.modified];
        Entry::outside(name.into(), number, info.attributes, info.size, times)
    }

    pub fn entry(&self) -> Result<Entry> {
        let info = self.with(redirector::info)?;
        let path = self.path();
        let name = path.rsplit('\\').next().unwrap_or_default();
        Ok(self.describe(&path, name, &info))
    }

    pub fn path(&self) -> String {
        self.path.lock().clone()
    }

    pub fn is_directory(&self) -> bool {
        self.is_directory
    }

    fn is_root(&self) -> bool {
        self.path.lock().len() == 1
    }

    pub fn read(&self, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        if self.is_directory {
            return Err(Status::INVALID_PARAMETER);
        }
        self.with(|root, handle| redirector::read(root, handle, offset, buffer))
    }

    /// Writes at `offset`, or at the end if it is `None`. Returns where it has written.
    pub fn write(&self, offset: Option<u64>, data: &[u8]) -> Result<u64> {
        if self.is_directory {
            return Err(Status::INVALID_PARAMETER);
        }
        self.with(|root, handle| {
            let offset = match offset {
                Some(offset) => offset,
                None => redirector::info(root, handle)?.size,
            };
            redirector::write(root, handle, offset, data)?;
            Ok(offset)
        })
    }

    pub fn flush(&self) -> Result {
        self.with(redirector::flush)
    }

    pub fn set_size(&self, size: u64) -> Result {
        if self.is_directory {
            return Err(Status::INVALID_PARAMETER);
        }
        self.with(|root, handle| redirector::set_size(root, handle, size))
    }

    pub fn set_basic(&self, attributes: u32, created: i64, modified: i64) -> Result {
        const SETTABLE: u32 = 0x27; // read-only, hidden, system and archive
        let wanted = match (attributes, self.is_directory) {
            (0, _) => 0,
            (_, true) => attributes & SETTABLE | file::ATTRIBUTE_DIRECTORY,
            (_, false) => match attributes & SETTABLE {
                0 => file::ATTRIBUTE_NORMAL,
                some => some,
            },
        };
        let left = self
            .with(|root, handle| redirector::set_info(root, handle, wanted, created, modified))?;
        // The computer does not say if it has not been able to.
        if attributes != 0 && (left.attributes as u32 ^ attributes) & SETTABLE != 0 {
            return Err(Status::ACCESS_DENIED);
        }
        Ok(())
    }

    pub fn is_delete_pending(&self) -> bool {
        USES.lock().get(&self.key()).is_some_and(|uses| uses.delete)
    }

    pub fn set_delete(&self, delete: bool) -> Result {
        if delete {
            let entry = self.entry()?;
            if self.is_root() || entry.attributes & fat::READ_ONLY != 0 {
                return Err(Status::CANNOT_DELETE);
            }
            if self.is_directory && self.list()?.iter().any(|e| e.name != "." && e.name != "..") {
                return Err(Status::DIRECTORY_NOT_EMPTY);
            }
        }
        if let Some(uses) = USES.lock().get_mut(&self.key()) {
            uses.delete = delete;
        }
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<Entry>> {
        let path = self.path();
        let folder = path.trim_end_matches('\\');
        let all = alloc::format!("{folder}\\*");
        let found = self.with(|root, handle| redirector::list(root, handle, &all))?;
        let is_root = folder.is_empty();
        let found = found.iter();
        let found = found.filter(|(name, _)| !is_root || name != "." && name != "..");
        let describe = |(name, info): &(String, Info)| {
            self.describe(&alloc::format!("{folder}\\{name}"), name, info)
        };
        Ok(found.map(describe).collect())
    }

    /// Changes its name or its folder, within the same drive.
    pub fn rename(&self, parts: &[&str], replace: bool) -> Result {
        if self.is_root() {
            return Err(Status::ACCESS_DENIED);
        }
        let new = alloc::format!("\\{}", parts.join("\\"));
        let old = self.path();
        let is_same = new.to_uppercase() == old.to_uppercase();
        let (_, found, info) = redirector::create(self.drive.root, &new, flag::LOOK_UP, 0)?;
        match found {
            Outcome::NoPath => return Err(Status::OBJECT_PATH_NOT_FOUND),
            Outcome::Exists if !is_same => {
                if !replace {
                    return Err(Status::OBJECT_NAME_COLLISION);
                }
                if info.is_directory() || info.attributes & fat::READ_ONLY != 0 {
                    return Err(Status::ACCESS_DENIED);
                }
            }
            _ => {}
        }
        let mut handle = self.handle.lock();
        self.close(&mut handle);
        let done = redirector::rename(self.drive.root, &old, &new, self.is_directory, replace);
        if done.is_ok() {
            let mut uses = USES.lock();
            if let Some(known) = uses.remove(&self.key()) {
                uses.insert(key(&self.drive, &new), known);
            }
            *self.path.lock() = new;
        }
        // If this fails, it will be tried again when it is needed.
        _ = self.open_again(&mut handle, redirector::session(self.drive.root));
        done
    }

    /// And what the volume is called, if it is known.
    pub fn space(&self) -> Result<(Space, Option<String>)> {
        self.with(redirector::space)
    }

    fn key(&self) -> String {
        key(&self.drive, &self.path())
    }

    pub fn body(&self, new: Arc<Body>) -> Arc<Body> {
        let key = self.key();
        let mut bodies = BODIES.lock();
        bodies.retain(|(_, body)| body.strong_count() > 0);
        let known = bodies.iter().find(|(other, _)| *other == key);
        if let Some(body) = known.and_then(|(_, body)| body.upgrade()) {
            return body;
        }
        bodies.push((key, Arc::downgrade(&new)));
        new
    }

    pub fn mapped(&self) -> Option<Arc<Body>> {
        let key = self.key();
        let bodies = BODIES.lock();
        let known = bodies.iter().find(|(other, _)| *other == key);
        known.and_then(|(_, body)| body.upgrade())
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let mut handle = self.handle.lock();
        self.close(&mut handle);
        let key = self.key();
        let mut uses = USES.lock();
        let Some(known) = uses.get_mut(&key) else {
            return;
        };
        if let Some(own) = known.open.iter().position(|open| *open == self.sharing) {
            known.open.swap_remove(own);
        }
        known.delete |= self.delete_on_close;
        if !known.open.is_empty() {
            return;
        }
        // Nobody opens it again while it is being deleted, but the others do not have to wait for
        // a computer that may take long.
        if known.delete {
            drop(uses);
            let path = self.path.lock();
            if let Err(error) = redirector::remove(self.drive.root, &path, self.is_directory) {
                let letter = self.drive.letter;
                println!("{letter}: error {:#x} al borrar {}", error.0, *path);
            }
            uses = USES.lock();
        }
        uses.remove(&key);
    }
}
