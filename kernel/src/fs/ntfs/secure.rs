//! The security descriptors of the volume, which are all in `$Secure`: each file only says the number of
//! its own, and those that have the same share it.
//!
//! `$SDS` has them one after another, in blocks of 256 KB, and after each block, a copy of it. None is
//! split between two blocks. Two indexes say where each one is: `$SII` by its number and `$SDH` by the
//! sum of what it says. Nobody removes one that is no longer used, and Windows does not either.

use super::super::fat::{Entry, put32, u32_at};
use super::index::{self, Item, Kind};
use super::record::{Attr, DATA, File, SECURITY, STANDARD, Stored, Value, put64, total, u64_at};
use super::{Result, SECTOR, SECURE, SECURITY_ID, STANDARD_SIZE, Volume, corrupt};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;

/// What each block takes, and where its copy is from there.
pub(super) const COPY: u64 = 0x4_0000;
/// What goes in front of each descriptor: its sum, its number, where it is and what it takes.
pub(super) const HEAD: usize = 20;
const NAME: &str = "$SDS";
/// Those of the volume itself are below.
const FIRST_ID: u32 = 0x100;
/// If the list takes more than this, it is not read.
const MOST: u64 = 64 << 20;

/// What is known of the list, so as not to read it for each file.
pub(super) struct Catalog {
    by_descriptor: BTreeMap<Arc<[u8]>, u32>,
    by_id: BTreeMap<u32, Arc<[u8]>>,
    next: u32,
    /// Where the last one ends.
    end: u64,
}

pub(super) fn hash(data: &[u8]) -> u32 {
    let words = data.as_chunks::<4>().0.iter();
    words.fold(0_u32, |hash, &word| {
        u32::from_le_bytes(word).wrapping_add(hash.rotate_left(3))
    })
}

pub(super) fn head(id: u32, at: u64, descriptor: &[u8]) -> Vec<u8> {
    let mut head = alloc::vec![0; HEAD];
    put32(&mut head, 0, hash(descriptor));
    put32(&mut head, 4, id);
    put64(&mut head, 8, at);
    put32(&mut head, 16, (HEAD + descriptor.len()) as u32);
    head
}

/// What goes in the two indexes for a descriptor.
pub(super) fn items(head: &[u8]) -> [(Kind, Item); 2] {
    let item = |key: &[u8]| Item::view(key.to_vec(), head.to_vec());
    [
        (index::SECURITY_HASHES, item(&head[..8])),
        (index::SECURITY_IDS, item(&head[4..8])),
    ]
}

/// Where the next one goes, after what ends at `end`.
fn place_after(end: u64, length: u64) -> u64 {
    let at = end.next_multiple_of(16);
    let block = at / (COPY * 2) * (COPY * 2);
    match at - block + length > COPY {
        true => block + COPY * 2,
        false => at,
    }
}

/// The list, if it is as it has to be to add to it.
fn list_of(file: &File) -> Result<&Stored> {
    let attr = corrupt(file.find(DATA, NAME))?;
    match &attr.value {
        Value::Stored(stored)
            if attr.flags == 0
                && stored.valid == stored.size
                && (COPY..=MOST).contains(&stored.size)
                && stored.runs.iter().all(|run| run.place.is_some()) =>
        {
            Ok(stored)
        }
        _ => Err(Status::FILE_CORRUPT),
    }
}

impl Volume {
    fn load_catalog(&mut self) -> Result<&Catalog> {
        if self.catalog.is_none() {
            self.catalog = Some(self.read_catalog()?);
        }
        Ok(self.catalog.as_ref().expect("se acaba de leer"))
    }

    fn read_catalog(&mut self) -> Result<Catalog> {
        let file = self.load(SECURE)?;
        let list = list_of(&file)?;
        let mut data = alloc::vec![0; list.size as usize];
        self.read_runs(&list.runs, 0, &mut data)?;
        let mut catalog = Catalog {
            by_descriptor: BTreeMap::new(),
            by_id: BTreeMap::new(),
            next: FIRST_ID,
            end: 0,
        };
        for item in self.items(&file, index::SECURITY_IDS)? {
            let bad = Status::FILE_CORRUPT;
            let head = item.data.get(..HEAD).ok_or(bad)?;
            let (id, at, length) = (u32_at(head, 4), u64_at(head, 8), u32_at(head, 16));
            let end = at.checked_add(length as u64).ok_or(bad)?;
            if end > list.size {
                return Err(bad);
            }
            catalog.next = catalog.next.max(id.checked_add(1).ok_or(bad)?);
            catalog.end = catalog.end.max(end);
            let entry = &data[at as usize..end as usize];
            // One that is wrong is not used, but its number and its place are taken.
            let Some((written, descriptor)) = entry.split_at_checked(HEAD) else {
                continue;
            };
            if written != head || hash(descriptor) != u32_at(head, 0) {
                continue;
            }
            let descriptor: Arc<[u8]> = descriptor.into();
            catalog.by_id.insert(id, descriptor.clone());
            catalog.by_descriptor.entry(descriptor).or_insert(id);
        }
        Ok(catalog)
    }

    /// The number of a descriptor, which is added if there is none like it. Inside an operation.
    pub(super) fn security_id(&mut self, descriptor: &[u8]) -> Result<u32> {
        let catalog = self.load_catalog()?;
        if let Some(&id) = catalog.by_descriptor.get(descriptor) {
            return Ok(id);
        }
        let (id, length) = (catalog.next, (HEAD + descriptor.len()) as u64);
        let next = id.checked_add(1).ok_or(Status::DISK_FULL)?;
        let at = place_after(catalog.end, length);
        if length > COPY || at + length + COPY > MOST {
            return Err(Status::DISK_FULL);
        }
        // If this is taken back, what is known of the list goes too.
        self.is_catalog_new = true;
        let mut file = File::clone(&*self.load(SECURE)?);
        let mut list = list_of(&file)?.clone();
        let (old, size) = (list.size, at + length + COPY);
        let unit = self.unit() as u64;
        let missing = size.div_ceil(unit).saturating_sub(total(&list.runs));
        if missing > 0 {
            self.allocate(missing as u32, &mut list.runs)?;
            list.allocated = total(&list.runs) * unit;
        }
        // The end of the last sector may still be waiting to be saved, and has to go through the same way.
        let middle = old.next_multiple_of(SECTOR as u64).min(size);
        let zeros = alloc::vec![0; (middle - old) as usize];
        self.change_runs(&list.runs, old, &zeros)?;
        self.fill(&list.runs, middle, size, 0)?;
        let head = head(id, at, descriptor);
        let entry = [&head[..], descriptor].concat();
        for at in [at, at + COPY] {
            self.change_runs(&list.runs, at, &entry)?;
        }
        (list.size, list.valid) = (size, size);
        corrupt(file.find_mut(DATA, NAME))?.value = Value::Stored(list);
        for (kind, item) in items(&head) {
            self.insert(&mut file, kind, item)?;
        }
        self.save(&mut file)?;
        let catalog = corrupt(self.catalog.as_mut())?;
        let descriptor: Arc<[u8]> = descriptor.into();
        catalog.by_id.insert(id, descriptor.clone());
        catalog.by_descriptor.insert(descriptor, id);
        (catalog.next, catalog.end) = (next, at + length);
        Ok(id)
    }

    /// Whether descriptors can be added. If the list is wrong, the files that are created have those
    /// that the volume started with.
    pub(super) fn has_catalog(&mut self) -> bool {
        self.load_catalog().is_ok()
    }

    /// The descriptor of a file as the disk has it, if it has any.
    pub fn security(&mut self, entry: &Entry) -> Result<Option<Vec<u8>>> {
        let file = self.file_of(entry)?;
        if let Some(own) = file.find(SECURITY, "") {
            return self.value(own).map(Some);
        }
        let standard = file.standard()?;
        if standard.len() < STANDARD_SIZE {
            return Ok(None);
        }
        let id = u32_at(standard, SECURITY_ID);
        let catalog = self.load_catalog()?;
        Ok(catalog.by_id.get(&id).map(|found| found.to_vec()))
    }

    /// Changes it. Nothing is written if it is already that one.
    pub fn set_security(&mut self, entry: &Entry, descriptor: &[u8]) -> Result {
        let file = self.file_of(entry)?;
        // The old way, inside the file. We do not leave any like that.
        if file.find(SECURITY, "").is_some() {
            return Err(Status::NOT_SUPPORTED);
        }
        let known = self.load_catalog()?.by_descriptor.get(descriptor).copied();
        let standard = file.standard()?;
        if standard.len() >= STANDARD_SIZE && known == Some(u32_at(standard, SECURITY_ID)) {
            return Ok(());
        }
        self.whole(|volume| {
            let id = volume.security_id(descriptor)?;
            let mut file = File::clone(&*volume.file_of(entry)?);
            let standard = file.standard_mut()?;
            if standard.len() < STANDARD_SIZE {
                standard.resize(STANDARD_SIZE, 0);
            }
            put32(standard, SECURITY_ID, id);
            volume.save(&mut file)
        })
    }

    /// What is wrong in the list. `used` are the numbers that the files say.
    pub(super) fn check_security(&mut self, used: &BTreeMap<u32, u64>) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        let mut say = |what: String| problems.push(alloc::format!("$Secure: {what}"));
        let file = self.load(SECURE)?;
        let Ok(list) = list_of(&file) else {
            say("no se puede leer".into());
            return Ok(problems);
        };
        let mut data = alloc::vec![0; list.size as usize];
        self.read_runs(&list.runs, 0, &mut data)?;
        let ids = self.items(&file, index::SECURITY_IDS)?;
        let hashes = self.items(&file, index::SECURITY_HASHES)?;
        if !self.is_sorted(index::SECURITY_IDS, &ids)
            || !self.is_sorted(index::SECURITY_HASHES, &hashes)
        {
            say("está desordenada".into());
        }
        let mut heads: Vec<_> = hashes.into_iter().map(|item| item.data).collect();
        heads.sort_unstable_by_key(|head| head.get(4..8).map(|id| u32_at(id, 0)));
        if !ids.iter().map(|item| &item.data).eq(&heads) {
            say("sus dos índices no dicen lo mismo".into());
        }
        let mut known = BTreeMap::new();
        for item in &ids {
            let id = u32_at(&item.key, 0);
            let head = &item.data;
            let whole = || {
                let (at, length) = (u64_at(head, 8) as usize, u32_at(head, 16) as usize);
                let entry = data.get(at..at.checked_add(length)?)?;
                let copy = data.get(at + COPY as usize..)?.get(..length)?;
                let descriptor = entry.get(HEAD..)?;
                let is_right = head[..] == self::head(id, at as u64, descriptor)
                    && entry[..HEAD] == head[..]
                    && entry == copy
                    && at as u64 / COPY % 2 == 0
                    && at as u64 / COPY == (at + length - 1) as u64 / COPY;
                is_right.then_some(())
            };
            if head.len() != HEAD || whole().is_none() {
                say(alloc::format!("el {id:#x} está mal"));
            }
            known.insert(id, ());
        }
        for (id, number) in used {
            if !known.contains_key(id) {
                say(alloc::format!(
                    "no tiene el {id:#x}, que es el del registro {number}"
                ));
            }
        }
        Ok(problems)
    }

    /// The number that a file says, if it says any.
    pub(super) fn security_number(file: &File) -> Option<u32> {
        let is_whole = |data: &&[u8]| data.len() >= STANDARD_SIZE;
        let standard = file.find(STANDARD, "").map(Attr::resident)?.ok();
        let id = standard
            .filter(is_whole)
            .map(|data| u32_at(data, SECURITY_ID))?;
        (id != 0).then_some(id)
    }
}
