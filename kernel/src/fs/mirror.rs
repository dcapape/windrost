//! What another system sees of the permissions of `C:`. The ones that count are those of
//! `permissions.rs`, which only keeps what someone has decided. In NTFS each file has its whole
//! security descriptor too, in `$Secure`, and here it is kept up to date.
//!
//! What is created has its own from the start, and a file that changes gets it at once. When a folder
//! changes, what is inside may change with it: it is done later, a few at a time. Until it is finished,
//! a small file in the folder of the guardian says so, and if the computer is switched off halfway,
//! everything is gone over when it starts. So is a disk of before, which does not have that file.
//!
//! If another system has used the disk, what it has changed is taken in before anyone uses it. That is
//! known by the log of the volume, which Windows writes and we leave blank. Whoever does not write it,
//! such as ntfs-3g, is not noticed, and what it changes lasts until we change that file or go over it
//! again. The same happens if the disk leaves with something unfinished, because it would not be known
//! who has changed what.
//!
//! A file with several names has the security of the first one in alphabetical order.

use super::permissions::{ALL_PARTS, Permissions, is_within, key};
use super::{Entry, Files, Result, Volume};
use crate::println;
use crate::security;
use alloc::collections::{BTreeSet, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;

const MAGIC: &[u8; 8] = b"MIOSSEC1";
const NAME: &str = "secure";
/// To be increased when what `builtin` gives changes, so that everything is gone over.
const RULES: u8 = 1;

/// What the file says.
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// Each file has what it should.
    Done = 0,
    /// There is something left to do, and it is not known what.
    Pending = 1,
    /// What another system has changed was being taken in.
    TakingIn = 2,
}

#[derive(Default)]
pub struct Mirror {
    /// The volume keeps the security of each file.
    is_kept: bool,
    /// Nothing is gone over until it is known which files windrost brings.
    is_started: bool,
    /// The disk already says that there is something left to do.
    is_noted: bool,
    /// Paths still to be gone over with what they have inside, in lowercase.
    pending: BTreeSet<String>,
    /// The folders that are being gone over, and what there is in the last one.
    folders: Vec<String>,
    items: VecDeque<(String, Entry)>,
}

/// Files that windrost brings belong to the installer: if others come, their security changes.
fn sum_of_installed() -> u64 {
    let installed = security::installed();
    let bytes = installed.iter().flat_map(|path| path.bytes().chain([0]));
    bytes.fold(0xCBF2_9CE4_8422_2325, |sum, byte| {
        (sum ^ byte as u64).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

fn is_gone(error: Status) -> bool {
    [
        Status::OBJECT_NAME_NOT_FOUND,
        Status::OBJECT_PATH_NOT_FOUND,
        // What the entry said is no longer that file.
        Status::FILE_CORRUPT,
    ]
    .contains(&error)
}

impl Mirror {
    pub fn new(letter: char, volume: &Volume) -> Self {
        Self {
            is_kept: letter == 'C' && volume.has_security(),
            ..Self::default()
        }
    }

    fn is_idle(&self) -> bool {
        self.pending.is_empty() && self.folders.is_empty() && self.items.is_empty()
    }

    /// What the disk says, if it is of these rules, and whether the files that windrost brings are the
    /// same.
    fn read(volume: &mut Volume) -> Result<Option<(State, bool)>> {
        let Ok(folder) = Permissions::place(volume, None) else {
            return Ok(None);
        };
        let Some(entry) = volume.find(&folder, NAME)? else {
            return Ok(None);
        };
        let mut data = [0; 18];
        if volume.read(&entry, 0, &mut data)? < data.len()
            || data[..8] != *MAGIC
            || data[8] != RULES
        {
            return Ok(None);
        }
        let state = match data[9] {
            0 => State::Done,
            1 => State::Pending,
            2 => State::TakingIn,
            _ => return Ok(None),
        };
        Ok(Some((
            state,
            data[10..] == sum_of_installed().to_le_bytes(),
        )))
    }

    fn write(&mut self, permissions: &Permissions, volume: &mut Volume, state: State) -> Result {
        // It is so small that it is in the record of the file, which goes through the journal.
        let mut data = MAGIC.to_vec();
        data.extend([RULES, state as u8]);
        data.extend(sum_of_installed().to_le_bytes());
        let folder = Permissions::place(volume, Some(permissions))?;
        let mut entry = match volume.find(&folder, NAME)? {
            Some(entry) => entry,
            None => permissions.create(volume, &folder, NAME)?,
        };
        volume.write(&mut entry, 0, &data)?;
        self.is_noted = state != State::Done;
        Ok(())
    }

    /// What was going to be done with a path and what is inside no longer has to be.
    fn drop_items(&mut self, path: &str) {
        self.items.retain(|(item, _)| !is_within(path, &key(item)));
    }
}

fn look_up(volume: &mut Volume, path: &str) -> Result<Entry> {
    let parts = path.split('\\').filter(|part| !part.is_empty());
    let mut entry = volume.root();
    for part in parts {
        let found = volume.find(&entry, part)?;
        entry = found.ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
    }
    Ok(entry)
}

/// What there is in a folder, with its path.
fn inside(volume: &mut Volume, path: &str) -> Result<VecDeque<(String, Entry)>> {
    let folder = look_up(volume, path)?;
    if !folder.is_directory() {
        return Ok(VecDeque::new());
    }
    let entries = volume.list(&folder)?.into_iter();
    let entries = entries.filter(|entry| !matches!(entry.name.as_str(), "." | ".."));
    let entries = entries.map(|entry| (alloc::format!("{path}\\{}", entry.name), entry));
    Ok(entries.collect())
}

impl Files {
    /// From here on the files that windrost brings are known. Takes in what another system has changed
    /// and finds out whether there is anything to go over.
    pub(super) fn start_mirror(&mut self) {
        if !self.mirror.is_kept || self.mirror.is_started {
            return;
        }
        self.mirror.is_started = true;
        let found = Mirror::read(&mut self.volume).unwrap_or(None);
        let takes_in = match found {
            Some((State::TakingIn, _)) => true,
            Some((State::Done, _)) => self.volume.was_out(),
            _ => false,
        };
        if takes_in && let Err(error) = self.take_in() {
            println!(
                "C: error {:#x} al leer los permisos de otro sistema",
                error.0
            );
        }
        if takes_in || found != Some((State::Done, true)) || self.permissions.has_rescued() {
            self.queue("");
        }
    }

    /// What the disk says of each file and is not what it had is what someone has decided. The folders
    /// go before what they have, because it inherits from them.
    fn take_in(&mut self) -> Result {
        self.mirror
            .write(&self.permissions, &mut self.volume, State::TakingIn)?;
        let (mut count, mut left) = (0, 0);
        let mut take = |files: &mut Self, path: &str, entry: &Entry| -> Result {
            match files.take_in_one(path, entry) {
                Ok(is_new) => count += u32::from(is_new),
                // Kinds of rules that we do not have.
                Err(Status::NOT_SUPPORTED | Status::INVALID_ACL | Status::INVALID_OWNER) => {
                    left += 1;
                }
                Err(error) => return Err(error),
            }
            Ok(())
        };
        let root = self.volume.root();
        take(self, "", &root)?;
        let mut folders = alloc::vec![String::new()];
        while let Some(folder) = folders.pop() {
            for (path, entry) in inside(&mut self.volume, &folder)? {
                take(self, &path, &entry)?;
                if entry.is_directory() {
                    folders.push(path);
                }
            }
        }
        println!("C: la ha usado otro sistema; permisos cambiados: {count}, sin entender: {left}");
        self.permissions.rescue(&mut self.volume);
        Ok(())
    }

    fn take_in_one(&mut self, path: &str, entry: &Entry) -> Result<bool> {
        let paths = self.paths(entry, path)?;
        if paths.iter().any(|path| security::is_of_keeper(path))
            || paths.iter().min().is_some_and(|first| first != path)
        {
            return Ok(false);
        }
        let Some(found) = self.volume.security(entry)? else {
            return Ok(false);
        };
        let mut is_new = false;
        for path in &paths {
            is_new |=
                self.permissions
                    .take_in(&mut self.volume, path, entry.is_directory(), &found)?;
        }
        Ok(is_new)
    }

    /// The security that something has to have in the disk.
    pub(super) fn wanted_security(&self, path: &str, is_folder: bool) -> Option<Vec<u8>> {
        let describe = || self.permissions.describe(path, is_folder, ALL_PARTS);
        self.mirror.is_kept.then(describe)
    }

    /// Writes down that there is something to go over, before what makes it necessary is done.
    pub(super) fn expect_changes(&mut self) {
        if !self.mirror.is_kept || self.mirror.is_noted {
            return;
        }
        let noted = self
            .mirror
            .write(&self.permissions, &mut self.volume, State::Pending);
        if let Err(error) = noted {
            println!(
                "C: error {:#x} al apuntar los permisos por guardar",
                error.0
            );
        }
    }

    /// A path and what is inside will be gone over.
    pub(super) fn queue(&mut self, path: &str) {
        if self.mirror.is_kept {
            self.expect_changes();
            self.mirror.pending.insert(key(path));
        }
    }

    /// Something has another path. What it had to be given as it was before no longer counts.
    pub(super) fn secure_moved(&mut self, old: &str, new: &str, entry: &Entry) {
        self.mirror.drop_items(&key(old));
        self.secure(new, entry);
    }

    /// The security of something may have changed: a file gets it now, and a folder later.
    pub(super) fn secure(&mut self, path: &str, entry: &Entry) {
        if !self.mirror.is_kept {
            return;
        }
        if entry.is_directory() || self.secure_one(path, entry).is_err() {
            self.queue(path);
        }
    }

    fn secure_one(&mut self, path: &str, entry: &Entry) -> Result {
        let paths = self.paths(entry, path)?;
        let first = paths.iter().min().map_or(path, String::as_str);
        let wanted = self
            .permissions
            .describe(first, entry.is_directory(), ALL_PARTS);
        self.volume.set_security(entry, &wanted)
    }

    /// Goes over a few files. Returns whether there are more.
    pub(super) fn go_over(&mut self) -> Result<bool> {
        const TOGETHER: usize = 32;
        if !self.mirror.is_started || self.mirror.is_idle() && !self.mirror.is_noted {
            return Ok(false);
        }
        for _ in 0..TOGETHER {
            if let Some((path, entry)) = self.mirror.items.pop_front() {
                match self.secure_one(&path, &entry) {
                    Err(error) if !is_gone(error) && error != Status::NOT_SUPPORTED => {
                        return Err(self.give_up(error));
                    }
                    _ => {}
                }
                if entry.is_directory() {
                    self.mirror.folders.push(path);
                }
            } else if let Some(folder) = self.mirror.folders.pop() {
                match inside(&mut self.volume, &folder) {
                    Ok(items) => self.mirror.items = items,
                    Err(error) if is_gone(error) => {}
                    Err(error) => return Err(self.give_up(error)),
                }
            } else if let Some(path) = self.mirror.pending.pop_first() {
                match look_up(&mut self.volume, &path) {
                    Ok(entry) => self.mirror.items.push_back((path, entry)),
                    Err(error) if is_gone(error) => {}
                    Err(error) => return Err(self.give_up(error)),
                }
            } else {
                self.mirror
                    .write(&self.permissions, &mut self.volume, State::Done)?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The disk still says that there is something to do, and it will be tried when it is mounted
    /// again. Meanwhile, what counts is not there, so nobody can do more than they should.
    fn give_up(&mut self, error: Status) -> Status {
        self.mirror.is_started = false;
        self.mirror.pending.clear();
        self.mirror.folders.clear();
        self.mirror.items.clear();
        error
    }

    /// As if another system had given that security to something, and the disk had come back. For the
    /// tests.
    pub(super) fn change_from_outside(&mut self, path: &str, descriptor: &[u8]) -> Result {
        self.check_mirror()?;
        let entry = look_up(&mut self.volume, path)?;
        self.volume.set_security(&entry, descriptor)?;
        self.volume.set_out();
        self.mirror = Mirror::new(self.letter, &self.volume);
        self.start_mirror();
        Ok(())
    }

    /// The files whose security in the disk is not what they have, once everything has been gone over.
    pub(super) fn check_mirror(&mut self) -> Result<Vec<String>> {
        let mut wrong = Vec::new();
        if !self.mirror.is_kept {
            return Ok(wrong);
        }
        self.start_mirror();
        while self.go_over()? {}
        let mut items = VecDeque::from([(String::new(), self.volume.root())]);
        while let Some((path, entry)) = items.pop_front() {
            let paths = self.paths(&entry, &path)?;
            let is_folder = entry.is_directory();
            let first = paths.iter().min().map_or("", String::as_str);
            let wanted = self.permissions.describe(first, is_folder, ALL_PARTS);
            if self.volume.security(&entry)? != Some(wanted) {
                wrong.push(alloc::format!("C:{path}: su seguridad en el disco es otra"));
            }
            if is_folder {
                items.extend(inside(&mut self.volume, &path)?);
            }
        }
        Ok(wrong)
    }
}
