//! The volumes of Btrfs and ZFS, which the `cow` library understands. They are only read: a mistake when
//! writing would spoil all that another system has in them.
//!
//! Here they are made to look like the others: their names become those that Windows can have, and their
//! links, those of Windows.

use super::bounds::Bounds;
use super::disk::{Disk, SECTOR};
use super::fat::{DIRECTORY, Entry, FOLDER_LINK, LINK, same_name};
use super::flight::Flight;
use super::partitions;
use crate::println;
use ::cow::{Error, Format, Id, Item, Kind, Node, Source, Time};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, link};
use core::ops::Range;

type Result<T = ()> = core::result::Result<T, Status>;

/// What is said that a cluster has, in sectors.
const UNIT: u32 = 8;
/// Nothing can be changed.
const PROTECTED: Status = Status::MEDIA_WRITE_PROTECTED;
/// The number of a file says in which tree it is in its highest bits. Without any, it is the root.
const TREE_SHIFT: u32 = 48;

/// Some sectors of a disk.
struct Window {
    disk: Disk,
    place: Range<u32>,
}

impl Source for Window {
    type Error = Status;

    fn size(&self) -> u64 {
        self.place.len() as u64 * SECTOR as u64
    }

    fn read(&mut self, at: u64, data: &mut [u8]) -> Result {
        let sector = u32::try_from(at / SECTOR as u64).ok();
        let sector = sector.and_then(|sector| self.place.start.checked_add(sector));
        let sector = sector.ok_or(Status::IO_DEVICE_ERROR)?;
        if sector as u64 + (data.len() / SECTOR) as u64 > self.place.end as u64 {
            return Err(Status::IO_DEVICE_ERROR);
        }
        self.disk.read(sector, data)
    }
}

/// The same, for whoever only wants to look.
struct Glance<'a>(&'a mut Disk, Range<u32>);

impl Source for Glance<'_> {
    type Error = Status;

    fn size(&self) -> u64 {
        self.1.len() as u64 * SECTOR as u64
    }

    fn read(&mut self, at: u64, data: &mut [u8]) -> Result {
        // It has already been seen that it fits.
        self.0
            .read(self.1.start + (at / SECTOR as u64) as u32, data)
    }
}

fn status(error: Error<Status>) -> Status {
    match error {
        Error::Disk(status) => status,
        Error::Missing => Status::UNRECOGNIZED_VOLUME,
        Error::Damaged => Status::FILE_CORRUPT,
        Error::Unknown | Error::Elsewhere => Status::NOT_SUPPORTED,
        Error::Encrypted => Status::ACCESS_DENIED,
        Error::WrongKind => Status::INVALID_PARAMETER,
    }
}

/// Which of both there is in some sectors, if any.
pub fn look(disk: &mut Disk, place: Range<u32>) -> Result<Option<Format>> {
    if place.start >= place.end || place.end > disk.sectors {
        return Ok(None);
    }
    ::cow::look(&mut Glance(disk, place)).map_err(status)
}

/// A name as Windows can have it. What cannot be in one goes to the letters that Windows itself uses for
/// it in the files of Linux, from U+F000 on, and so does what is not UTF-8. This way no two become one.
fn name_of(bytes: &[u8]) -> String {
    const MOVED: u32 = 0xF000;
    const FORBIDDEN: &str = "\\:*?\"<>|";
    let moved = |byte: u8| char::from_u32(MOVED + u32::from(byte)).unwrap_or('_');
    let mut name = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            name.push(match c {
                '\0'..' ' => moved(c as u8),
                c if FORBIDDEN.contains(c) => moved(c as u8),
                c => c,
            });
        }
        name.extend(chunk.invalid().iter().map(|&byte| moved(byte)));
    }
    // Windows takes away the dots and spaces of the end.
    if !matches!(name.as_str(), "." | "..")
        && let Some(last @ ('.' | ' ')) = name.chars().last()
    {
        name.pop();
        name.push(moved(last as u8));
    }
    name
}

/// What a link of Windows that leads there has inside.
fn link_to(target: &[u8]) -> Vec<u8> {
    let parts = target.split(|&byte| byte == b'/').map(name_of);
    let target = parts.collect::<Vec<String>>().join("\\");
    let text: Vec<u8> = target.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let length = text.len() as u16;
    let mut data = Vec::with_capacity(link::HEADER + text.len());
    data.extend(link::TAG.to_le_bytes());
    data.extend(((link::HEADER - link::START) as u16 + length).to_le_bytes());
    data.extend([0; 2]);
    // Both texts are the same one.
    for part in [0, length, 0, length, link::RELATIVE, 0] {
        data.extend(part.to_le_bytes());
    }
    data.extend(text);
    data
}

/// As Windows counts it.
fn moment(time: Time) -> i64 {
    const TO_1970: i64 = 11_644_473_600;
    let seconds = time.seconds.saturating_add(TO_1970).max(0);
    let units = seconds.saturating_mul(comun::date::UNITS_PER_SECOND);
    units.saturating_add(i64::from(time.nanoseconds / 100))
}

/// What a folder has, with the names that they are given.
type Items = Arc<Vec<(String, Item)>>;

pub struct Volume {
    inner: ::cow::Volume<Window>,
    /// The trees that have been seen: their place here is that of the numbers of the files.
    trees: Vec<u64>,
    /// The last folders, the latest at the end.
    folders: Vec<(Id, Items)>,
    /// In which folder each one is, of those that have been seen.
    parents: BTreeMap<Id, Id>,
}

/// Where the volume is, if there is any. What Windows understands goes first.
pub fn find(disk: &mut Disk) -> Result<Option<Range<u32>>> {
    for place in partitions::candidates(disk)? {
        if look(disk, place.clone())?.is_some() {
            return Ok(Some(place));
        }
    }
    Ok(None)
}

impl Volume {
    pub fn open(mut disk: Disk) -> Result<Self> {
        disk.limit(Bounds::default());
        let place = find(&mut disk)?.ok_or(Status::UNRECOGNIZED_VOLUME)?;
        let inner = ::cow::Volume::open(Window { disk, place }).map_err(|error| {
            let reason = match error {
                Error::Damaged => "está dañado",
                Error::Elsewhere => "le faltan otros discos",
                Error::Unknown => "usa algo que no se conoce",
                Error::Encrypted => "está cifrado",
                _ => "no se puede leer",
            };
            println!("Disco: hay un volumen Btrfs o ZFS, pero {reason}");
            status(error)
        })?;
        Ok(Self {
            inner,
            trees: Vec::new(),
            folders: Vec::new(),
            parents: BTreeMap::new(),
        })
    }

    pub fn system(&self) -> &'static str {
        match self.inner.format() {
            Format::Btrfs => "Btrfs",
            Format::Zfs => "ZFS",
        }
    }

    pub fn unmount(self) -> Result<Disk> {
        Ok(self.inner.into_source().disk)
    }

    pub fn geometry(&self) -> (u32, u32) {
        let clusters = self.inner.about().size / self.unit() as u64;
        (clusters.try_into().unwrap_or(u32::MAX), UNIT)
    }

    pub fn free_clusters(&mut self) -> Result<u32> {
        let clusters = self.inner.about().free / self.unit() as u64;
        Ok(clusters.try_into().unwrap_or(u32::MAX))
    }

    pub fn unit(&self) -> usize {
        UNIT as usize * SECTOR
    }

    pub fn capacity(&self) -> u64 {
        self.inner.about().size
    }

    pub fn identity(&mut self) -> Result<(u32, String)> {
        let about = self.inner.about();
        let label = about.label.chars().filter(|c| !c.is_control());
        Ok(((about.id ^ about.id >> 32) as u32, label.collect()))
    }

    // The numbers of the files.

    fn number(&mut self, id: Id) -> Result<u64> {
        if id == self.inner.root() {
            return Ok(0);
        }
        let known = self.trees.iter().position(|&tree| tree == id.tree);
        let tree = known.unwrap_or_else(|| {
            self.trees.push(id.tree);
            self.trees.len() - 1
        });
        let tree = tree as u64 + 1;
        if id.number >> TREE_SHIFT != 0 || tree >> (64 - TREE_SHIFT) != 0 {
            return Err(Status::NOT_SUPPORTED);
        }
        Ok(tree << TREE_SHIFT | id.number)
    }

    fn id(&self, entry: &Entry) -> Result<Id> {
        let number = entry.location.number();
        if number == 0 {
            return Ok(self.inner.root());
        }
        let tree = (number >> TREE_SHIFT).checked_sub(1);
        let tree = tree.and_then(|tree| self.trees.get(tree as usize));
        Ok(Id {
            tree: *tree.ok_or(Status::INVALID_PARAMETER)?,
            number: number & ((1 << TREE_SHIFT) - 1),
        })
    }

    // The folders.

    fn items(&mut self, folder: Id) -> Result<Items> {
        const MOST: usize = 16;
        if let Some(at) = self.folders.iter().position(|(id, _)| *id == folder) {
            let found = self.folders.remove(at);
            self.folders.push(found);
        } else {
            let items = self.inner.list(folder).map_err(status)?;
            let items = items.into_iter().map(|item| (name_of(&item.name), item));
            if self.folders.len() == MOST {
                self.folders.remove(0);
            }
            self.folders.push((folder, Arc::new(items.collect())));
        }
        let last = self.folders.last();
        Ok(last.expect("it has just been put").1.clone())
    }

    /// `None` for what is not a file for Windows, such as a socket.
    fn entry(&mut self, folder: Id, name: &str, item: &Item) -> Result<Option<Entry>> {
        let node = match self.inner.node(item.id) {
            Ok(node) => node,
            Err(Error::Disk(status)) => return Err(status),
            // It is seen, and opening it says what happens.
            Err(_) => Node {
                kind: match item.id.tree == folder.tree {
                    true => Kind::File,
                    false => Kind::Folder,
                },
                size: 0,
                links: 1,
                created: Time::default(),
                modified: Time::default(),
            },
        };
        let (attributes, size) = match node.kind {
            Kind::Other => return Ok(None),
            Kind::File => (0, node.size),
            Kind::Folder => {
                self.parents.insert(item.id, folder);
                (DIRECTORY, 0)
            }
            Kind::Link => {
                let target = self.inner.target(item.id).map_err(status)?;
                let kind = match self.follow(folder, &target, &mut 0) {
                    Some((_, Kind::Folder)) => LINK | FOLDER_LINK,
                    _ => LINK,
                };
                (kind, link_to(&target).len() as u64)
            }
        };
        let times = [moment(node.created), moment(node.modified)];
        let number = self.number(item.id)?;
        let mut entry = Entry::outside(name.into(), number, attributes, size, times);
        entry.parent = self.number(folder)?;
        Ok(Some(entry))
    }

    /// Where a link leads. Windows needs to know whether it is a folder.
    fn follow(&mut self, folder: Id, target: &[u8], links: &mut u32) -> Option<(Id, Kind)> {
        /// All those along the way, as each one may go through others.
        const MOST: u32 = 8;
        *links += 1;
        if *links > MOST {
            return None;
        }
        let root = self.inner.root();
        let first = if target.starts_with(b"/") {
            root
        } else {
            folder
        };
        let mut place = (first, Kind::Folder);
        for part in target.split(|&byte| byte == b'/') {
            let (here, Kind::Folder) = place else {
                return None;
            };
            place = match part {
                b"" | b"." => place,
                b".." => (*self.parents.get(&here).unwrap_or(&root), Kind::Folder),
                name => {
                    let items = self.items(here).ok()?;
                    let id = items.iter().find(|(_, item)| item.name == name)?.1.id;
                    match self.inner.node(id).ok()?.kind {
                        Kind::Link => {
                            let target = self.inner.target(id).ok()?;
                            self.follow(here, &target, links)?
                        }
                        kind => {
                            if kind == Kind::Folder {
                                self.parents.insert(id, here);
                            }
                            (id, kind)
                        }
                    }
                }
            };
        }
        Some(place)
    }

    pub fn root(&self) -> Entry {
        Entry::outside(String::new(), 0, DIRECTORY, 0, [0; 2])
    }

    pub fn list(&mut self, directory: &Entry) -> Result<Vec<Entry>> {
        let folder = self.id(directory)?;
        let items = self.items(folder)?;
        let mut entries = match directory.location.number() {
            0 => Vec::new(),
            _ => directory.dots(),
        };
        for (name, item) in items.iter() {
            entries.extend(self.entry(folder, name, item)?);
        }
        Ok(entries)
    }

    /// Two names may only differ in the case. The one that is the same wins.
    pub fn find(&mut self, directory: &Entry, name: &str) -> Result<Option<Entry>> {
        let folder = self.id(directory)?;
        let items = self.items(folder)?;
        let exact = items.iter().find(|(one, _)| one == name);
        let found = exact.or_else(|| items.iter().find(|(one, _)| same_name(one, name)));
        match found {
            Some((name, item)) => self.entry(folder, name, item),
            None => Ok(None),
        }
    }

    pub fn is_in(entry: &Entry, folder: &Entry) -> bool {
        entry.parent == folder.location.number()
    }

    pub fn times(&mut self, folder: &Entry) -> Result<[i64; 2]> {
        let id = self.id(folder)?;
        let node = self.inner.node(id).map_err(status)?;
        Ok([moment(node.created), moment(node.modified)])
    }

    pub fn links(&mut self, entry: &Entry) -> Result<u32> {
        let id = self.id(entry)?;
        Ok(self.inner.node(id).map_err(status)?.links.max(1))
    }

    // The contents.

    pub fn read(&mut self, entry: &Entry, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let id = self.id(entry)?;
        if !entry.is_link() {
            return self.inner.read(id, offset, buffer).map_err(status);
        }
        let data = link_to(&self.inner.target(id).map_err(status)?);
        let rest = usize::try_from(offset).ok().and_then(|at| data.get(at..));
        let rest = rest.unwrap_or_default();
        let count = rest.len().min(buffer.len());
        buffer[..count].copy_from_slice(&rest[..count]);
        Ok(count)
    }

    /// What is read has to be checked and decompressed: it is not as it is in the disk.
    pub fn plan(&mut self, _: &Entry, _: u64, _: usize) -> Result<Option<Flight>> {
        Ok(None)
    }

    /// Reads everything that there is, and says what is wrong.
    pub fn check(&mut self) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        let mut pending = alloc::vec![(String::new(), self.root())];
        let mut buffer = alloc::vec![0; 128 << 10];
        while let Some((path, folder)) = pending.pop() {
            let entries = match self.list(&folder) {
                Ok(entries) => entries,
                Err(error) => {
                    problems.push(alloc::format!("{path}\\: error {:#x}", error.0));
                    continue;
                }
            };
            for entry in entries {
                let path = alloc::format!("{path}\\{}", entry.name);
                if matches!(entry.name.as_str(), "." | "..") || entry.is_link() {
                    continue;
                }
                if entry.is_directory() {
                    pending.push((path, entry));
                    continue;
                }
                let mut offset = 0;
                loop {
                    match self.read(&entry, offset, &mut buffer) {
                        Ok(0) => break,
                        Ok(count) => offset += count as u64,
                        Err(error) => {
                            problems.push(alloc::format!("{path}: error {:#x}", error.0));
                            break;
                        }
                    }
                }
            }
        }
        Ok(problems)
    }

    // What the others can do. There is never anything to save.

    pub fn flush(&mut self) -> Result {
        Ok(())
    }

    pub fn tick(&mut self) -> Result {
        Ok(())
    }

    pub fn finish(&mut self) -> Result {
        Ok(())
    }

    pub fn make_room(&mut self) -> Result {
        Ok(())
    }

    pub fn set_label(&mut self, _: &str) -> Result {
        Err(PROTECTED)
    }

    pub fn write(&mut self, _: &mut Entry, _: u64, _: &[u8]) -> Result {
        Err(PROTECTED)
    }

    pub fn set_size(&mut self, _: &mut Entry, _: u64) -> Result {
        Err(PROTECTED)
    }

    pub fn rename(&mut self, _: &Entry, _: &Entry, _: &str, _: Option<&Entry>) -> Result<Entry> {
        Err(PROTECTED)
    }

    pub fn update(&mut self, _: &Entry) -> Result {
        Err(PROTECTED)
    }

    pub fn remove(&mut self, _: &Entry) -> Result {
        Err(PROTECTED)
    }
}
