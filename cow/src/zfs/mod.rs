//! ZFS, according to its "On-Disk Specification" and to what OpenZFS documents since then.
//!
//! From the label to the last uberblock, from there to the objects of the pool, and then to those of each
//! dataset, which are its files. The datasets that are inside another one are seen as folders of it, with
//! their own names, whatever place they had in the system they come from.

mod attributes;
mod label;
mod pointer;
mod zap;

use crate::bytes::{u16_at, u64_at};
use crate::cache::Cache;
use crate::{
    About, Error, Id, Item, Kind, LONGEST_LINK, Node, Result, SECTOR, Source, hash, unpack,
};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use attributes::Registry;
pub use label::is_there;
use pointer::{POINTER, Place, Pointer};

const DNODE: usize = 512;
/// Nothing is larger.
const LARGEST: usize = 16 << 20;
/// The places of each level.
const HIGHEST: u8 = 8;

/// An object: a file, a folder or something of ZFS.
#[derive(Clone)]
struct Dnode {
    kind: u8,
    levels: u8,
    /// How many pointers each indirect block has, as a power of two.
    shift: u32,
    /// Bytes of each block.
    unit: usize,
    blocks: u64,
    pointers: Vec<Pointer>,
    extra_kind: u8,
    extra: Vec<u8>,
    /// Where the attributes that did not fit are.
    spill: Option<Pointer>,
}

impl Dnode {
    fn read(data: &[u8]) -> Option<Self> {
        const START: usize = 64;
        const HAS_SPILL: u8 = 4;
        let (shift, levels, count) = (u32::from(data[1]), data[2], usize::from(data[3]));
        let unit = usize::from(u16_at(data, 8)) * SECTOR;
        let extra = usize::from(u16_at(data, 10));
        let pointers = data.get(START..START + count * POINTER)?;
        let pointers = pointers.as_chunks().0.iter().map(Pointer::read);
        let has_spill = data[7] & HAS_SPILL != 0;
        let end = data.len() - if has_spill { POINTER } else { 0 };
        let start = START + count * POINTER;
        let is_right = (1..=3).contains(&count)
            && (1..=HIGHEST).contains(&levels)
            && (10..=24).contains(&shift)
            && (SECTOR..=LARGEST).contains(&unit)
            && start + extra <= end;
        is_right.then(|| Self {
            kind: data[0],
            levels,
            shift: shift - POINTER.ilog2(),
            unit,
            blocks: u64_at(data, 16).saturating_add(1),
            pointers: pointers.collect(),
            extra_kind: data[4],
            extra: data[start..start + extra].to_vec(),
            spill: has_spill
                .then(|| Pointer::read(data[end..].first_chunk().expect("it has been left apart"))),
        })
    }
}

/// A dataset, or the objects of the pool.
struct Set {
    objects: Dnode,
    /// Where its files start.
    root: u64,
    registry: Registry,
    /// The datasets that are inside it, by their names.
    inner: BTreeMap<Vec<u8>, u64>,
}

pub struct Volume<S> {
    pub(crate) source: S,
    about: About,
    device: u64,
    pool: Arc<Set>,
    sets: BTreeMap<u64, Arc<Set>>,
    /// The first dataset, by the number of its folder in the pool.
    first: u64,
    blocks: Cache<(Place, u64)>,
    /// For the tests: what is damaged goes on.
    pub trusts: bool,
}

// Kinds of objects.
const KIND_FOLDER: u8 = 20;
const KIND_FILE: u8 = 19;
/// What the values of a folder have besides the number of the file.
const NUMBER: u64 = (1 << 48) - 1;

impl<S: Source> Volume<S> {
    pub fn open(source: S) -> Result<Self, S::Error> {
        Self::open_with(source, false)
    }

    #[doc(hidden)]
    pub fn open_with(mut source: S, trusts: bool) -> Result<Self, S::Error> {
        /// How many changes back it looks if the last one is not right, which is what a disk that lies
        /// about having saved leaves.
        const TRIES: usize = 4;
        if !is_there(&mut source)? {
            return Err(Error::Missing);
        }
        let label = label::read(&mut source)?;
        let empty = Dnode {
            kind: 0,
            levels: 1,
            shift: 0,
            unit: SECTOR,
            blocks: 0,
            pointers: Vec::new(),
            extra_kind: 0,
            extra: Vec::new(),
            spill: None,
        };
        let mut volume = Self {
            source,
            about: About {
                label: label.name,
                id: label.id,
                size: label.size,
                free: 0,
            },
            device: label.device,
            pool: Arc::new(Set {
                objects: empty,
                root: 0,
                registry: Registry::default(),
                inner: BTreeMap::new(),
            }),
            sets: BTreeMap::new(),
            first: 0,
            blocks: Cache::new(),
            trusts,
        };
        let mut result = Err(Error::Damaged);
        for start in label.starts.iter().take(TRIES) {
            result = volume.start(&start.root);
            if !matches!(result, Err(Error::Damaged)) {
                break;
            }
        }
        result.map(|()| volume)
    }

    fn start(&mut self, root: &Pointer) -> Result<(), S::Error> {
        const DIRECTORY: u64 = 1;
        self.sets.clear();
        let (objects, _) = self.objects(root)?;
        let pool = Arc::new(Set {
            objects,
            root: 0,
            registry: Registry::default(),
            inner: BTreeMap::new(),
        });
        self.pool = pool.clone();
        let directory = self.dnode(&pool, DIRECTORY)?;
        let first = self.value(&directory, "root_dataset")?;
        self.first = first.ok_or(Error::Damaged)?;
        let folder = self.dnode(&pool, self.first)?;
        self.about.free = self.about.size.saturating_sub(u64_at(&folder.extra, 40));
        let root = self.root();
        match self.node(root)?.kind {
            Kind::Folder => Ok(()),
            _ => Err(Error::Damaged),
        }
    }

    pub fn about(&self) -> &About {
        &self.about
    }

    /// The number zero is the first folder of each dataset, whatever number it has.
    pub fn root(&self) -> Id {
        Id {
            tree: self.first,
            number: 0,
        }
    }

    // The blocks.

    fn read_raw(&mut self, place: Place, size: usize) -> Result<Vec<u8>, S::Error> {
        if place.device != self.device {
            return Err(Error::Elsewhere);
        }
        let at = place.at.checked_add(label::START).ok_or(Error::Damaged)?;
        let size = size.next_multiple_of(SECTOR);
        let end = at.checked_add(size as u64).ok_or(Error::Damaged)?;
        if size > LARGEST || end > self.source.size() {
            return Err(Error::Damaged);
        }
        let mut data = alloc::vec![0; size];
        self.source.read(at, &mut data).map_err(Error::Disk)?;
        Ok(data)
    }

    /// A block that did not fit in one piece: the first one has pointers to the others.
    fn read_gang(
        &mut self,
        place: Place,
        pointer: &Pointer,
        depth: u32,
    ) -> Result<Vec<u8>, S::Error> {
        const DEEPEST: u32 = 8;
        const PIECES: usize = 3;
        if depth > DEEPEST {
            return Err(Error::Damaged);
        }
        let (_, size) = pointer.sizes();
        let head = self.read_raw(place, SECTOR)?;
        // All the copies are sealed with the place of the first one.
        let first = pointer.places().next().unwrap_or(place);
        let seed = [first.device, first.at, pointer.birth(), 0];
        if !label::is_sealed(&head, seed) && !self.trusts {
            return Err(Error::Damaged);
        }
        let mut data = Vec::new();
        for piece in head.as_chunks().0.iter().take(PIECES).map(Pointer::read) {
            if piece.is_hole() {
                continue;
            }
            let (_, length) = piece.sizes();
            if piece.is_embedded() || data.len() + length > size {
                return Err(Error::Damaged);
            }
            data.extend(self.read_packed(&piece, depth + 1)?);
        }
        match data.len() == size {
            true => Ok(data),
            false => Err(Error::Damaged),
        }
    }

    /// As it is in the disk, from the first place where it is right.
    fn read_packed(&mut self, pointer: &Pointer, depth: u32) -> Result<Vec<u8>, S::Error> {
        let (_, size) = pointer.sizes();
        let mut problem = Error::Damaged;
        for place in pointer.places() {
            let data = match place.is_gang {
                true => self.read_gang(place, pointer, depth),
                false => self.read_raw(place, size),
            };
            match data {
                Ok(data) if self.trusts || is_right(pointer, &data) => return Ok(data),
                Ok(_) => {}
                Err(error) => problem = error,
            }
        }
        Err(problem)
    }

    /// What a pointer points to, checked and decompressed.
    fn load(&mut self, pointer: &Pointer) -> Result<Arc<Vec<u8>>, S::Error> {
        let (size, _) = pointer.sizes();
        if size > LARGEST {
            return Err(Error::Damaged);
        }
        if pointer.is_hole() {
            return Ok(Arc::new(alloc::vec![0; size]));
        }
        if pointer.is_encrypted() {
            return Err(Error::Encrypted);
        }
        if pointer.is_swapped() {
            return Err(Error::Unknown);
        }
        if pointer.is_embedded() {
            let data = pointer.embedded().ok_or(Error::Unknown)?;
            return decompress(pointer.compression(), data, size).map(Arc::new);
        }
        let first = pointer.places().next().ok_or(Error::Damaged)?;
        let key = (first, pointer.birth());
        if let Some(block) = self.blocks.get(key)
            && block.len() == size
        {
            return Ok(block);
        }
        let packed = self.read_packed(pointer, 0)?;
        let block = decompress(pointer.compression(), packed, size)?;
        Ok(self.blocks.put(key, block))
    }

    /// One of the blocks of an object. What has never been written is zeros.
    fn block(&mut self, object: &Dnode, number: u64) -> Result<Arc<Vec<u8>>, S::Error> {
        let zeros = || Arc::new(alloc::vec![0; object.unit]);
        if number >= object.blocks {
            return Ok(zeros());
        }
        let index = |level: u8| {
            let index = number.checked_shr(u32::from(level) * object.shift);
            index.unwrap_or(0)
        };
        let mut level = object.levels - 1;
        let top = usize::try_from(index(level)).ok();
        let top = top.and_then(|at| object.pointers.get(at));
        let mut pointer = top.ok_or(Error::Damaged)?.clone();
        loop {
            if pointer.is_hole() {
                return Ok(zeros());
            }
            // What is embedded is always the last thing.
            if pointer.level() != u64::from(level) && !pointer.is_embedded() {
                return Err(Error::Damaged);
            }
            let block = self.load(&pointer)?;
            if level == 0 {
                if block.len() == object.unit {
                    return Ok(block);
                }
                let mut whole = block.to_vec();
                whole.resize(object.unit, 0);
                return Ok(Arc::new(whole));
            }
            level -= 1;
            let at = (index(level) & ((1 << object.shift) - 1)) as usize;
            let next = block.as_chunks().0.get(at).ok_or(Error::Damaged)?;
            pointer = Pointer::read(next);
        }
    }

    // The objects.

    /// The objects of a set, and its kind.
    fn objects(&mut self, root: &Pointer) -> Result<(Dnode, u64), S::Error> {
        const KIND: usize = 704;
        if root.is_hole() {
            return Err(Error::Damaged);
        }
        let block = self.load(root)?;
        let objects = block.get(..DNODE).and_then(Dnode::read);
        Ok((objects.ok_or(Error::Damaged)?, u64_at(&block, KIND)))
    }

    fn dnode(&mut self, set: &Set, number: u64) -> Result<Dnode, S::Error> {
        let each = (set.objects.unit / DNODE) as u64;
        if each == 0 || number == 0 || number / each >= set.objects.blocks {
            return Err(Error::Damaged);
        }
        let block = self.block(&set.objects, number / each)?;
        let at = (number % each) as usize * DNODE;
        let size = (usize::from(block[at + 12]) + 1) * DNODE;
        let data = block.get(at..at + size).ok_or(Error::Damaged)?;
        // Without a kind, there is nothing there.
        let object = Dnode::read(data).filter(|object| object.kind != 0);
        object.ok_or(Error::Damaged)
    }

    /// A dataset, by the number of its folder in the pool.
    fn set(&mut self, number: u64) -> Result<Arc<Set>, S::Error> {
        const FILES: u64 = 2;
        const MASTER: u64 = 1;
        const ROOT: usize = 128;
        if let Some(set) = self.sets.get(&number) {
            return Ok(set.clone());
        }
        let pool = self.pool.clone();
        let folder = self.dnode(&pool, number)?;
        let head = self.dnode(&pool, u64_at(&folder.extra, 8))?;
        let root = head.extra.get(ROOT..).and_then(<[u8]>::first_chunk);
        let root = Pointer::read(root.ok_or(Error::Damaged)?);
        let (objects, kind) = self.objects(&root)?;
        if kind != FILES {
            return Err(Error::WrongKind);
        }
        let mut set = Set {
            objects,
            root: 0,
            registry: Registry::default(),
            inner: self.inner(&folder)?,
        };
        let master = self.dnode(&set, MASTER)?;
        set.root = self.value(&master, "ROOT")?.ok_or(Error::Damaged)?;
        let attributes = self.value(&master, "SA_ATTRS")?;
        set.registry = self.registry(&set, attributes)?;
        let set = Arc::new(set);
        self.sets.insert(number, set.clone());
        Ok(set)
    }

    /// The datasets with files that there are inside another one.
    fn inner(&mut self, folder: &Dnode) -> Result<BTreeMap<Vec<u8>, u64>, S::Error> {
        const FILES: u64 = 2;
        let pool = self.pool.clone();
        let table = match u64_at(&folder.extra, 32) {
            0 => return Ok(BTreeMap::new()),
            number => self.dnode(&pool, number)?,
        };
        let mut inner = BTreeMap::new();
        for entry in self.entries(&table)? {
            // Those of ZFS itself, and what was still being received.
            if matches!(entry.name.first(), None | Some(b'$' | b'%')) {
                continue;
            }
            let number = entry.number().ok_or(Error::Damaged)?;
            let folder = self.dnode(&pool, number)?;
            let head = self.dnode(&pool, u64_at(&folder.extra, 8))?;
            let root = head.extra.get(128..).and_then(<[u8]>::first_chunk);
            let root = Pointer::read(root.ok_or(Error::Damaged)?);
            // A disk of a virtual machine has no files. If it cannot be known, whoever opens it will.
            if matches!(self.objects(&root), Ok((_, kind)) if kind != FILES) {
                continue;
            }
            inner.insert(entry.name, number);
        }
        Ok(inner)
    }

    // The files.

    fn file(&mut self, id: Id) -> Result<(Arc<Set>, Dnode), S::Error> {
        let set = self.set(id.tree)?;
        let number = if id.number == 0 { set.root } else { id.number };
        let file = self.dnode(&set, number)?;
        Ok((set, file))
    }

    pub fn node(&mut self, id: Id) -> Result<Node, S::Error> {
        let (set, file) = self.file(id)?;
        let about = self.attributes(&set, &file)?;
        let kind = Kind::of_mode(about.mode);
        Ok(Node {
            kind,
            size: if kind == Kind::Folder { 0 } else { about.size },
            links: match kind {
                Kind::Folder => 1,
                _ => about.links.try_into().unwrap_or(u32::MAX),
            },
            created: about.created,
            modified: about.modified,
        })
    }

    pub fn list(&mut self, folder: Id) -> Result<Vec<Item>, S::Error> {
        let (set, object) = self.file(folder)?;
        if object.kind != KIND_FOLDER {
            return Err(Error::WrongKind);
        }
        let about = self.attributes(&set, &object)?;
        if Kind::of_mode(about.mode) != Kind::Folder {
            return Err(Error::WrongKind);
        }
        let is_first = folder.number == 0;
        let mut items = Vec::new();
        for entry in self.entries(&object)? {
            // What is inside goes over the folder where it was mounted.
            if is_first && set.inner.contains_key(&entry.name) {
                continue;
            }
            let number = entry.number().ok_or(Error::Damaged)? & NUMBER;
            if number == 0 {
                return Err(Error::Damaged);
            }
            items.push(Item {
                name: entry.name,
                id: Id {
                    tree: folder.tree,
                    number,
                },
            });
        }
        if is_first {
            items.extend(set.inner.iter().map(|(name, &tree)| Item {
                name: name.clone(),
                id: Id { tree, number: 0 },
            }));
        }
        Ok(items)
    }

    pub fn target(&mut self, link: Id) -> Result<Vec<u8>, S::Error> {
        let (set, object) = self.file(link)?;
        let about = self.attributes(&set, &object)?;
        if Kind::of_mode(about.mode) != Kind::Link {
            return Err(Error::WrongKind);
        }
        if let Some(target) = about.target {
            return Ok(target);
        }
        if about.size > LONGEST_LINK {
            return Err(Error::Damaged);
        }
        let mut target = alloc::vec![0; about.size as usize];
        self.read_object(&object, 0, &mut target)?;
        Ok(target)
    }

    pub fn read(&mut self, file: Id, offset: u64, data: &mut [u8]) -> Result<usize, S::Error> {
        let (set, object) = self.file(file)?;
        let about = self.attributes(&set, &object)?;
        if object.kind != KIND_FILE || Kind::of_mode(about.mode) != Kind::File {
            return Err(Error::WrongKind);
        }
        let count = about.size.saturating_sub(offset).min(data.len() as u64) as usize;
        self.read_object(&object, offset, &mut data[..count])?;
        Ok(count)
    }

    fn read_object(
        &mut self,
        object: &Dnode,
        mut offset: u64,
        mut data: &mut [u8],
    ) -> Result<(), S::Error> {
        let unit = object.unit as u64;
        while !data.is_empty() {
            let block = self.block(object, offset / unit)?;
            let rest = &block[(offset % unit) as usize..];
            let (now, later) = data.split_at_mut(data.len().min(rest.len()));
            now.copy_from_slice(&rest[..now.len()]);
            offset += now.len() as u64;
            data = later;
        }
        Ok(())
    }
}

/// Whether the checksum is right. Of the kinds that start from a secret of the pool there is no way to
/// know: those are believed.
fn is_right(pointer: &Pointer, data: &[u8]) -> bool {
    const OFF: u8 = 2;
    const FLETCHER_2: u8 = 6;
    const FLETCHER_4: u8 = 7;
    const SHA_256: u8 = 8;
    const SHA_512: u8 = 11;
    const SALTED: core::ops::RangeInclusive<u8> = 12..=14;
    let sum = match pointer.sum_kind() {
        OFF => return true,
        kind if SALTED.contains(&kind) => return true,
        FLETCHER_2 => hash::fletcher2(data),
        FLETCHER_4 => hash::fletcher4(data),
        SHA_256 => label::words(&hash::sha256(data)),
        // This one is not turned round.
        SHA_512 => {
            let digest = hash::sha512_256(data);
            [0, 8, 16, 24].map(|at| u64_at(&digest, at))
        }
        _ => return false,
    };
    sum == pointer.sum()
}

fn decompress<E>(kind: u8, data: Vec<u8>, size: usize) -> core::result::Result<Vec<u8>, Error<E>> {
    /// Before what some of them compress, its length.
    fn measured(data: &[u8], skip: usize) -> Option<&[u8]> {
        let length = u32::from_be_bytes(*data.first_chunk()?) as usize;
        data.get(skip..)?.get(..length)
    }
    let whole = match kind {
        2 => Some(data),
        3 => unpack::lzjb(&data, size),
        5..=13 => unpack::zlib(&data, size),
        14 => unpack::zle(&data, size),
        15 => measured(&data, 4).and_then(|data| unpack::lz4(data, size)),
        16 => measured(&data, 8).and_then(|data| unpack::zstd_without_magic(data, size)),
        _ => return Err(Error::Unknown),
    };
    whole
        .filter(|whole| whole.len() == size)
        .ok_or(Error::Damaged)
}
