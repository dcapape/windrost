//! Btrfs, according to its documentation ("On-disk Format", in btrfs.readthedocs.io).
//!
//! Everything is in B-trees, whose blocks are at logical addresses. The tree of chunks, which the
//! superblock has the beginning of, says where those are in the disk.

use crate::bytes::{u16_at, u32_at, u64_at};
use crate::cache::Cache;
use crate::hash;
use crate::{
    About, Error, Id, Item, Kind, LONGEST_LINK, Node, Result, SECTOR, Source, Time, unpack,
};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

const SUPERBLOCK: usize = 4096;
/// Where the copies of the superblock are.
const PLACES: [u64; 3] = [64 << 10, 64 << 20, 256 << 30];
const MAGIC: &[u8; 8] = b"_BHRfS_M";
/// Before each block there is its checksum.
const SUM: usize = 32;
const HEADER: usize = 101;
const KEY: usize = 17;
const ITEM: usize = KEY + 8;
const POINTER: usize = KEY + 16;
const HIGHEST: u8 = 7;

// The trees that are always there.
const TREE_OF_FILES: u64 = 5;
const TREE_OF_SUMS: u64 = 7;
/// What the sums have instead of the number of a file.
const SUMS: u64 = -10_i64 as u64;
const ROOT_FOLDER: u64 = 256;
/// The folder that a snapshot has where there was a subvolume. It is always empty.
const EMPTY_FOLDER: u64 = 2;

// Kinds of items.
const INODE: u8 = 1;
const FOLDER_ENTRY: u8 = 96;
const EXTENT: u8 = 108;
const EXTENT_SUM: u8 = 128;
const ROOT: u8 = 132;
const ROOT_LINK: u8 = 156;
const CHUNK: u8 = 228;

/// The features that change how it is read and that are known: all but the volumes by zones, the second
/// version of the tree of extents and the tree of stripes.
const KNOWN: u64 = 0x1_0FFF;
/// Of a file: its contents have no checksums.
const NO_SUMS: u64 = 1;

const STRIPED: u64 = 1 << 3;
const MIRRORED_STRIPES: u64 = 1 << 6;
const PARITY: u64 = 3 << 7;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Key {
    object: u64,
    kind: u8,
    offset: u64,
}

impl Key {
    const fn new(object: u64, kind: u8, offset: u64) -> Self {
        Self {
            object,
            kind,
            offset,
        }
    }

    fn read(data: &[u8]) -> Self {
        Self::new(
            u64_at(data, 0),
            data.get(8).copied().unwrap_or(0),
            u64_at(data, 9),
        )
    }

    fn next(self) -> Option<Self> {
        if let Some(offset) = self.offset.checked_add(1) {
            return Some(Self { offset, ..self });
        }
        if let Some(kind) = self.kind.checked_add(1) {
            return Some(Self::new(self.object, kind, 0));
        }
        Some(Self::new(self.object.checked_add(1)?, 0, 0))
    }
}

/// Where a tree starts.
#[derive(Clone, Copy)]
struct Root {
    place: u64,
    level: u8,
    generation: u64,
}

/// Some logical addresses, one after another.
struct Chunk {
    length: u64,
    kind: u64,
    stripe: u64,
    /// How many copies there are of each stripe, in those that are also striped.
    copies: usize,
    /// The disk and the place in it.
    places: Vec<(u64, u64)>,
}

impl Chunk {
    fn read(data: &[u8]) -> Option<Self> {
        const START: usize = 48;
        const PLACE: usize = 32;
        let count = usize::from(u16_at(data, 44));
        let places = data.get(START..START + count * PLACE)?.chunks_exact(PLACE);
        let chunk = Self {
            length: u64_at(data, 0),
            stripe: u64_at(data, 16),
            kind: u64_at(data, 24),
            copies: u16_at(data, 46).max(1).into(),
            places: places
                .map(|place| (u64_at(place, 0), u64_at(place, 8)))
                .collect(),
        };
        let is_striped = chunk.kind & (STRIPED | MIRRORED_STRIPES) != 0;
        let is_right = count != 0
            && chunk.length != 0
            && (!is_striped || chunk.stripe >= SECTOR as u64 && chunk.stripe % SECTOR as u64 == 0)
            && (chunk.kind & MIRRORED_STRIPES == 0 || count % chunk.copies == 0);
        is_right.then_some(chunk)
    }

    /// Where a part of it is, for each copy, and how much follows it there.
    fn find(&self, at: u64) -> (&[(u64, u64)], u64, u64) {
        let group = match self.kind {
            kind if kind & STRIPED != 0 => 1,
            kind if kind & MIRRORED_STRIPES != 0 => self.copies,
            _ => return (&self.places, at, self.length - at),
        };
        let groups = (self.places.len() / group) as u64;
        let (number, rest) = (at / self.stripe, at % self.stripe);
        let first = (number % groups) as usize * group;
        let place = (number / groups) * self.stripe + rest;
        (
            &self.places[first..first + group],
            place,
            self.stripe - rest,
        )
    }

    /// Whether this disk has all of it.
    fn is_in(&self, disk: u64) -> bool {
        let group = match self.kind {
            kind if kind & STRIPED != 0 => 1,
            kind if kind & MIRRORED_STRIPES != 0 => self.copies,
            _ => self.places.len(),
        };
        let mut groups = self.places.chunks(group);
        groups.all(|group| group.iter().any(|&(one, _)| one == disk))
    }
}

/// A file, as its item says.
#[derive(Clone)]
struct Inode {
    size: u64,
    links: u32,
    mode: u32,
    flags: u64,
    modified: Time,
    created: Time,
}

impl Inode {
    fn read(data: &[u8]) -> Option<Self> {
        const SIZE: usize = 160;
        let time = |at| Time {
            seconds: u64_at(data, at) as i64,
            nanoseconds: u32_at(data, at + 8),
        };
        (data.len() >= SIZE).then(|| Self {
            size: u64_at(data, 16),
            links: u32_at(data, 40),
            mode: u32_at(data, 52),
            flags: u64_at(data, 64),
            modified: time(136),
            created: time(148),
        })
    }

    fn kind(&self) -> Kind {
        Kind::of_mode(self.mode.into())
    }
}

/// A piece of a file.
struct Extent {
    start: u64,
    length: u64,
    compression: u8,
    /// How much it is once decompressed.
    whole: u64,
    data: Contents,
}

enum Contents {
    Zeros,
    Inline(Vec<u8>),
    /// Where it is, how much it takes there, and from where of it, decompressed, the piece is.
    Disk(u64, u64, u64),
}

pub struct Volume<S> {
    pub(crate) source: S,
    about: About,
    sum_kind: u16,
    sector: u64,
    node: usize,
    /// The number of this disk.
    disk: u64,
    chunks: BTreeMap<u64, Chunk>,
    roots: Root,
    trees: BTreeMap<u64, Root>,
    nodes: Cache<u64>,
    /// The last compressed pieces, decompressed.
    pieces: Cache<u64>,
}

fn sum_size(kind: u16) -> Option<usize> {
    Some(match kind {
        0 => 4,
        1 => 8,
        2 | 3 => 32,
        _ => return None,
    })
}

fn is_sum(kind: u16, data: &[u8], sum: &[u8]) -> bool {
    match kind {
        0 => sum.starts_with(&hash::crc32c(data).to_le_bytes()),
        1 => sum.starts_with(&hash::xxh64(data).to_le_bytes()),
        2 => sum.starts_with(&hash::sha256(data)),
        3 => sum.starts_with(&hash::blake2b(data)),
        _ => false,
    }
}

pub fn is_there<S: Source>(source: &mut S) -> Result<bool, S::Error> {
    let mut block = [0; SECTOR];
    if source.size() < PLACES[0] + SUPERBLOCK as u64 {
        return Ok(false);
    }
    source.read(PLACES[0], &mut block).map_err(Error::Disk)?;
    Ok(block[64..72] == *MAGIC)
}

/// The latest superblock that is right.
fn superblock<S: Source>(source: &mut S) -> Result<Vec<u8>, S::Error> {
    let mut latest: Option<Vec<u8>> = None;
    for place in PLACES {
        if place + SUPERBLOCK as u64 > source.size() {
            break;
        }
        let mut block = alloc::vec![0; SUPERBLOCK];
        source.read(place, &mut block).map_err(Error::Disk)?;
        let is_right = block[64..72] == *MAGIC
            && u64_at(&block, 48) == place
            && is_sum(u16_at(&block, 196), &block[SUM..], &block[..SUM]);
        let is_later = |old: &Vec<u8>| u64_at(old, 72) < u64_at(&block, 72);
        // One of another volume, from before, does not count.
        let is_same = |old: &Vec<u8>| old[32..48] == block[32..48];
        if is_right
            && latest
                .as_ref()
                .is_none_or(|old| is_same(old) && is_later(old))
        {
            latest = Some(block);
        }
    }
    latest.ok_or(Error::Damaged)
}

impl<S: Source> Volume<S> {
    pub fn open(mut source: S) -> Result<Self, S::Error> {
        const TABLE: usize = 811;
        const LARGEST_TABLE: usize = 2048;
        if !is_there(&mut source)? {
            return Err(Error::Missing);
        }
        let block = superblock(&mut source)?;
        let (sector, node) = (u32_at(&block, 144), u32_at(&block, 148));
        let sum_kind = u16_at(&block, 196);
        if u64_at(&block, 188) & !KNOWN != 0 || sum_size(sum_kind).is_none() {
            return Err(Error::Unknown);
        }
        let is_size = |size: u32| size.is_power_of_two() && (4096..=65536).contains(&size);
        if !is_size(sector) || !is_size(node) {
            return Err(Error::Damaged);
        }
        let label = block[299..299 + 256].split(|&byte| byte == 0).next();
        let size = u64_at(&block, 201 + 8).min(source.size());
        let root = |place: usize, level: usize, generation: usize| Root {
            place: u64_at(&block, place),
            level: block[level],
            generation: u64_at(&block, generation),
        };
        let mut volume = Self {
            about: About {
                label: String::from_utf8_lossy(label.unwrap_or_default()).into(),
                id: u64_at(&block, 32) ^ u64_at(&block, 40),
                size,
                free: size.saturating_sub(u64_at(&block, 120)),
            },
            source,
            sum_kind,
            sector: sector.into(),
            node: node as usize,
            disk: u64_at(&block, 201),
            chunks: BTreeMap::new(),
            roots: root(80, 198, 72),
            trees: BTreeMap::new(),
            nodes: Cache::new(),
            pieces: Cache::new(),
        };
        // The chunks where the tree of chunks itself is.
        let length = u32_at(&block, 160) as usize;
        let mut table = block[TABLE..TABLE + LARGEST_TABLE]
            .get(..length)
            .ok_or(Error::Damaged)?;
        while !table.is_empty() {
            let chunk = table
                .get(KEY..)
                .and_then(Chunk::read)
                .ok_or(Error::Damaged)?;
            let taken = KEY + 48 + chunk.places.len() * 32;
            volume.chunks.insert(Key::read(table).offset, chunk);
            table = &table[taken..];
        }
        volume.load_chunks(root(88, 199, 164))?;
        if !volume.chunks.values().all(|chunk| chunk.is_in(volume.disk)) {
            return Err(Error::Elsewhere);
        }
        // Whatever is not right is known from the beginning.
        let root = volume.root();
        if volume.node(root)?.kind != Kind::Folder {
            return Err(Error::Damaged);
        }
        Ok(volume)
    }

    fn load_chunks(&mut self, tree: Root) -> Result<(), S::Error> {
        let mut chunks = BTreeMap::new();
        let (from, to) = (Key::new(0, 0, 0), Key::new(u64::MAX, u8::MAX, u64::MAX));
        self.scan(tree, from, to, |key, data| {
            if key.kind == CHUNK {
                let chunk = Chunk::read(data).ok_or(Error::Damaged)?;
                if key.offset.checked_add(chunk.length).is_none() {
                    return Err(Error::Damaged);
                }
                chunks.insert(key.offset, chunk);
            }
            Ok(true)
        })?;
        let parity = chunks.values().any(|chunk| chunk.kind & PARITY != 0);
        self.chunks = chunks;
        match parity {
            true => Err(Error::Unknown),
            false => Ok(()),
        }
    }

    /// Reads from a logical address, from the copy that is asked for. `false` if there are not so many.
    fn read_copy(
        &mut self,
        mut at: u64,
        mut data: &mut [u8],
        copy: usize,
    ) -> Result<bool, S::Error> {
        while !data.is_empty() {
            let (&start, chunk) = self
                .chunks
                .range(..=at)
                .next_back()
                .filter(|&(&start, chunk)| at - start < chunk.length)
                .ok_or(Error::Damaged)?;
            let (places, offset, left) = chunk.find(at - start);
            let mut here = places.iter().filter(|&&(disk, _)| disk == self.disk);
            let Some(&(_, place)) = here.nth(copy) else {
                return match copy {
                    0 => Err(Error::Elsewhere),
                    _ => Ok(false),
                };
            };
            let count = left.min(data.len() as u64);
            let left = (chunk.length - (at - start)).min(count) as usize;
            let (part, rest) = data.split_at_mut(left);
            let place = place.checked_add(offset).ok_or(Error::Damaged)?;
            let end = place.checked_add(left as u64).ok_or(Error::Damaged)?;
            if end > self.source.size()
                || place % SECTOR as u64 != 0
                || !left.is_multiple_of(SECTOR)
                || left == 0
            {
                return Err(Error::Damaged);
            }
            self.source.read(place, part).map_err(Error::Disk)?;
            at += left as u64;
            data = rest;
        }
        Ok(true)
    }

    /// One of the blocks of a tree.
    fn load(&mut self, place: u64, level: u8, generation: u64) -> Result<Arc<Vec<u8>>, S::Error> {
        let is_right = |node: &[u8]| {
            u64_at(node, 48) == place && node[100] == level && u64_at(node, 80) == generation
        };
        if let Some(node) = self.nodes.get(place) {
            return match is_right(&node) {
                true => Ok(node),
                false => Err(Error::Damaged),
            };
        }
        let mut node = alloc::vec![0; self.node];
        let mut copy = 0;
        while self.read_copy(place, &mut node, copy)? {
            if is_right(&node) && is_sum(self.sum_kind, &node[SUM..], &node[..SUM]) {
                let size = if level == 0 { ITEM } else { POINTER };
                let count = u32_at(&node, 96) as usize;
                if count > (node.len() - HEADER) / size {
                    return Err(Error::Damaged);
                }
                return Ok(self.nodes.put(place, node));
            }
            copy += 1;
        }
        Err(Error::Damaged)
    }

    /// The block with the items where one is or would be, and where the next one starts.
    fn leaf(&mut self, tree: Root, key: Key) -> Result<(Arc<Vec<u8>>, Option<Key>), S::Error> {
        if tree.level > HIGHEST {
            return Err(Error::Damaged);
        }
        let mut next = None;
        let (mut place, mut generation) = (tree.place, tree.generation);
        let mut level = tree.level;
        let mut first = None;
        loop {
            let node = self.load(place, level, generation)?;
            // A block begins as its pointer says: this way no block can be in two places of a tree.
            if first.is_some_and(|first| first != Key::read(&node[HEADER..])) {
                return Err(Error::Damaged);
            }
            if level == 0 {
                return Ok((node, next));
            }
            let pointers = entries::<POINTER>(&node);
            let after = pointers.partition_point(|pointer| Key::read(pointer) <= key);
            if let Some(pointer) = pointers.get(after) {
                next = Some(Key::read(pointer));
            }
            // Before the first one there is nothing, but it is the first one that says so.
            let pointer = pointers.get(after.saturating_sub(1));
            let pointer = pointer.ok_or(Error::Damaged)?;
            (place, generation) = (u64_at(pointer, KEY), u64_at(pointer, KEY + 8));
            first = Some(Key::read(pointer));
            level -= 1;
        }
    }

    /// Gives the items from one to another, both included, until it is told `false`.
    fn scan(
        &mut self,
        tree: Root,
        mut from: Key,
        to: Key,
        mut each: impl FnMut(Key, &[u8]) -> Result<bool, S::Error>,
    ) -> Result<(), S::Error> {
        loop {
            let (leaf, next) = self.leaf(tree, from)?;
            let items = entries::<ITEM>(&leaf);
            let first = items.partition_point(|item| Key::read(item) < from);
            for item in &items[first..] {
                let key = Key::read(item);
                if key > to || !each(key, contents(&leaf, item).ok_or(Error::Damaged)?)? {
                    return Ok(());
                }
            }
            match next {
                Some(next) if next > from && next <= to => from = next,
                Some(next) if next <= from => return Err(Error::Damaged),
                _ => return Ok(()),
            }
        }
    }

    fn get(&mut self, tree: Root, key: Key) -> Result<Option<Vec<u8>>, S::Error> {
        let (leaf, _) = self.leaf(tree, key)?;
        let found = entries::<ITEM>(&leaf).binary_search_by_key(&key, |item| Key::read(item));
        let Ok(at) = found else {
            return Ok(None);
        };
        let data = contents(&leaf, &entries::<ITEM>(&leaf)[at]).ok_or(Error::Damaged)?;
        Ok(Some(data.to_vec()))
    }

    /// The last item that is not after one, if it is of the same object and kind.
    fn get_before(&mut self, tree: Root, key: Key) -> Result<Option<(Key, Vec<u8>)>, S::Error> {
        let (leaf, _) = self.leaf(tree, key)?;
        let items = entries::<ITEM>(&leaf);
        let after = items.partition_point(|item| Key::read(item) <= key);
        let Some(item) = after.checked_sub(1).map(|at| &items[at]) else {
            return Ok(None);
        };
        let found = Key::read(item);
        if (found.object, found.kind) != (key.object, key.kind) {
            return Ok(None);
        }
        let data = contents(&leaf, item).ok_or(Error::Damaged)?;
        Ok(Some((found, data.to_vec())))
    }

    fn tree(&mut self, number: u64) -> Result<Root, S::Error> {
        if let Some(&root) = self.trees.get(&number) {
            return Ok(root);
        }
        let mut found = None;
        let (from, to) = (Key::new(number, ROOT, 0), Key::new(number, ROOT, u64::MAX));
        self.scan(self.roots, from, to, |_, data| {
            found = (data.len() > 238).then(|| Root {
                place: u64_at(data, 176),
                level: data[238],
                generation: u64_at(data, 160),
            });
            Ok(true)
        })?;
        let root = found.filter(|root| root.place != 0);
        let root = root.ok_or(Error::Damaged)?;
        self.trees.insert(number, root);
        Ok(root)
    }

    pub fn about(&self) -> &About {
        &self.about
    }

    /// That of the first subvolume, which has all the others inside, also if another one is opened first
    /// in Linux.
    pub fn root(&self) -> Id {
        Id {
            tree: TREE_OF_FILES,
            number: ROOT_FOLDER,
        }
    }

    fn inode(&mut self, id: Id) -> Result<Inode, S::Error> {
        let tree = self.tree(id.tree)?;
        if id.number == EMPTY_FOLDER {
            return Ok(Inode {
                size: 0,
                links: 1,
                mode: 0o040_755,
                flags: 0,
                modified: Time::default(),
                created: Time::default(),
            });
        }
        let item = self.get(tree, Key::new(id.number, INODE, 0))?;
        item.as_deref().and_then(Inode::read).ok_or(Error::Damaged)
    }

    pub fn node(&mut self, id: Id) -> Result<Node, S::Error> {
        let inode = self.inode(id)?;
        let kind = inode.kind();
        Ok(Node {
            kind,
            size: if kind == Kind::Folder { 0 } else { inode.size },
            // A folder has one name, whatever it says.
            links: if kind == Kind::Folder { 1 } else { inode.links },
            created: inode.created,
            modified: inode.modified,
        })
    }

    pub fn list(&mut self, folder: Id) -> Result<Vec<Item>, S::Error> {
        if folder.number == EMPTY_FOLDER {
            return Ok(Vec::new());
        }
        if self.inode(folder)?.kind() != Kind::Folder {
            return Err(Error::WrongKind);
        }
        const HEAD: usize = KEY + 13;
        const ENCRYPTED: u8 = 0x80;
        let tree = self.tree(folder.tree)?;
        let mut items = Vec::new();
        let (from, to) = (
            Key::new(folder.number, FOLDER_ENTRY, 0),
            Key::new(folder.number, FOLDER_ENTRY, u64::MAX),
        );
        self.scan(tree, from, to, |_, data| {
            let length = usize::from(u16_at(data, 27));
            let name = data.get(HEAD..HEAD + length).ok_or(Error::Damaged)?;
            if data[29] & ENCRYPTED != 0 {
                return Err(Error::Encrypted);
            }
            items.push((Key::read(data), name.to_vec()));
            Ok(true)
        })?;
        let mut all = Vec::with_capacity(items.len());
        for (key, name) in items {
            let id = match key.kind {
                INODE if key.object >= ROOT_FOLDER => Id {
                    tree: folder.tree,
                    number: key.object,
                },
                ROOT => {
                    // A snapshot says that it has the subvolumes of the original, and they are not in it.
                    let link = Key::new(folder.tree, ROOT_LINK, key.object);
                    let link = self.get(self.roots, link)?;
                    let is_here = link.is_some_and(|link| {
                        u64_at(&link, 0) == folder.number && link.get(18..) == Some(&name)
                    });
                    Id {
                        tree: if is_here { key.object } else { folder.tree },
                        number: if is_here { ROOT_FOLDER } else { EMPTY_FOLDER },
                    }
                }
                _ => return Err(Error::Damaged),
            };
            all.push(Item { name, id });
        }
        Ok(all)
    }

    pub fn target(&mut self, link: Id) -> Result<Vec<u8>, S::Error> {
        let inode = self.inode(link)?;
        if inode.kind() != Kind::Link {
            return Err(Error::WrongKind);
        }
        if inode.size > LONGEST_LINK {
            return Err(Error::Damaged);
        }
        let mut target = alloc::vec![0; inode.size as usize];
        self.read_file(link, &inode, 0, &mut target)?;
        Ok(target)
    }

    pub fn read(&mut self, file: Id, offset: u64, data: &mut [u8]) -> Result<usize, S::Error> {
        let inode = self.inode(file)?;
        if inode.kind() != Kind::File {
            return Err(Error::WrongKind);
        }
        let count = inode.size.saturating_sub(offset).min(data.len() as u64) as usize;
        self.read_file(file, &inode, offset, &mut data[..count])?;
        Ok(count)
    }

    /// What is asked for has to be inside the file.
    fn read_file(
        &mut self,
        file: Id,
        inode: &Inode,
        mut offset: u64,
        mut data: &mut [u8],
    ) -> Result<(), S::Error> {
        let tree = self.tree(file.tree)?;
        while !data.is_empty() {
            let extent = self.extent(tree, file.number, offset)?;
            let inside = offset - extent.start;
            let count = (extent.length - inside).min(data.len() as u64) as usize;
            let (part, rest) = data.split_at_mut(count);
            self.read_extent(&extent, inode, inside, part)?;
            offset += count as u64;
            data = rest;
        }
        Ok(())
    }

    /// The piece of a file where a place is. Where there is nothing, it is zeros up to the next one.
    fn extent(&mut self, tree: Root, number: u64, offset: u64) -> Result<Extent, S::Error> {
        const HEAD: usize = 21;
        const INLINE: u8 = 0;
        const RESERVED: u8 = 2;
        let wanted = Key::new(number, EXTENT, offset);
        if let Some((key, data)) = self.get_before(tree, wanted)? {
            let (Some(&compression), Some(&kind)) = (data.get(16), data.get(20)) else {
                return Err(Error::Damaged);
            };
            if data[17] != 0 || u16_at(&data, 18) != 0 {
                return Err(Error::Encrypted);
            }
            let whole = u64_at(&data, 8);
            if kind == INLINE && whole > self.node as u64 {
                return Err(Error::Damaged);
            }
            let extent = match kind {
                INLINE => Extent {
                    start: key.offset,
                    // Of the last block, what is left are zeros.
                    length: whole.next_multiple_of(self.sector),
                    compression,
                    whole,
                    data: Contents::Inline(data[HEAD..].to_vec()),
                },
                _ => {
                    let (place, taken) = (u64_at(&data, 21), u64_at(&data, 29));
                    let is_empty = place == 0 || kind == RESERVED;
                    Extent {
                        start: key.offset,
                        length: u64_at(&data, 45),
                        compression,
                        whole,
                        data: match is_empty {
                            true => Contents::Zeros,
                            false => Contents::Disk(place, taken, u64_at(&data, 37)),
                        },
                    }
                }
            };
            let end = key.offset.checked_add(extent.length);
            if offset < end.ok_or(Error::Damaged)? {
                return Ok(extent);
            }
        }
        let mut next = u64::MAX;
        if let Some(from) = wanted.next() {
            let to = Key::new(number, EXTENT, u64::MAX);
            self.scan(tree, from, to, |key, _| {
                next = key.offset;
                Ok(false)
            })?;
        }
        Ok(Extent {
            start: offset,
            length: next - offset,
            compression: 0,
            whole: 0,
            data: Contents::Zeros,
        })
    }

    fn read_extent(
        &mut self,
        extent: &Extent,
        inode: &Inode,
        inside: u64,
        part: &mut [u8],
    ) -> Result<(), S::Error> {
        /// Nothing that is compressed is larger.
        const LARGEST: u64 = 128 << 10;
        let (place, taken, from) = match &extent.data {
            Contents::Zeros => {
                part.fill(0);
                return Ok(());
            }
            Contents::Inline(data) => {
                let data = match extent.compression {
                    0 => data.clone(),
                    kind => self.decompress(kind, data, extent.whole as usize)?,
                };
                copy_from(&data, inside, part);
                return Ok(());
            }
            &Contents::Disk(place, taken, from) => (place, taken, from),
        };
        let from = from.checked_add(inside).ok_or(Error::Damaged)?;
        if extent.compression == 0 {
            let place = place.checked_add(from).ok_or(Error::Damaged)?;
            return self.read_data(place, inode, part);
        }
        if extent.whole > LARGEST || taken > LARGEST || taken == 0 || taken % self.sector != 0 {
            return Err(Error::Damaged);
        }
        let piece = match self.pieces.get(place) {
            Some(piece) => piece,
            None => {
                let mut packed = alloc::vec![0; taken as usize];
                self.read_data(place, inode, &mut packed)?;
                let piece = self.decompress(extent.compression, &packed, extent.whole as usize)?;
                self.pieces.put(place, piece)
            }
        };
        copy_from(&piece, from, part);
        Ok(())
    }

    fn decompress(&self, kind: u8, data: &[u8], most: usize) -> Result<Vec<u8>, S::Error> {
        let data = match kind {
            1 => unpack::zlib(data, most),
            2 => segments(data, most, self.sector as usize),
            3 => unpack::zstd(data, most),
            _ => return Err(Error::Unknown),
        };
        data.ok_or(Error::Damaged)
    }

    /// Reads from any logical address what a file has there, and checks it.
    fn read_data(&mut self, at: u64, inode: &Inode, mut part: &mut [u8]) -> Result<(), S::Error> {
        /// How much is checked at once.
        const MOST: u64 = 64 << 10;
        let mut at = at;
        while !part.is_empty() {
            let start = at - at % self.sector;
            let skip = (at - start) as usize;
            let count = (skip + part.len()) as u64;
            let count = count.next_multiple_of(self.sector).min(MOST);
            let mut block = alloc::vec![0; count as usize];
            self.read_checked(start, inode, &mut block)?;
            let (now, rest) = part.split_at_mut(part.len().min(block.len() - skip));
            now.copy_from_slice(&block[skip..][..now.len()]);
            at += now.len() as u64;
            part = rest;
        }
        Ok(())
    }

    fn read_checked(&mut self, at: u64, inode: &Inode, block: &mut [u8]) -> Result<(), S::Error> {
        let sums = match inode.flags & NO_SUMS {
            0 => self.sums(at, block.len() as u64 / self.sector)?,
            _ => Vec::new(),
        };
        let size = sum_size(self.sum_kind).unwrap_or(SUM);
        let mut copy = 0;
        while self.read_copy(at, block, copy)? {
            let mut sectors = block.chunks(self.sector as usize).zip(sums.chunks(size));
            if sectors.all(|(sector, sum)| is_sum(self.sum_kind, sector, sum)) {
                return Ok(());
            }
            copy += 1;
        }
        Err(Error::Damaged)
    }

    /// The checksums of some sectors, one after another.
    fn sums(&mut self, mut at: u64, mut count: u64) -> Result<Vec<u8>, S::Error> {
        let size = sum_size(self.sum_kind).unwrap_or(SUM);
        let tree = self.tree(TREE_OF_SUMS)?;
        let mut sums = Vec::with_capacity(count as usize * size);
        while count > 0 {
            let found = self.get_before(tree, Key::new(SUMS, EXTENT_SUM, at))?;
            let (key, data) = found.ok_or(Error::Damaged)?;
            let first = ((at - key.offset) / self.sector) as usize;
            let rest = first.checked_mul(size).and_then(|first| data.get(first..));
            let rest = rest.unwrap_or_default();
            let here = (rest.len() / size).min(count as usize);
            if here == 0 {
                return Err(Error::Damaged);
            }
            sums.extend_from_slice(&rest[..here * size]);
            at += here as u64 * self.sector;
            count -= here as u64;
        }
        Ok(sums)
    }
}

/// What a file compressed with LZO has: the whole length and then pieces, each one with its own, which do
/// not cross from one sector to the next.
fn segments(data: &[u8], most: usize, sector: usize) -> Option<Vec<u8>> {
    const LENGTH: usize = 4;
    let whole = u32_at(data, 0) as usize;
    let data = data.get(..whole)?;
    let mut out = Vec::new();
    let mut at = LENGTH;
    while at < data.len() && out.len() < most {
        if sector - at % sector < LENGTH {
            at = at.next_multiple_of(sector);
        }
        let length = u32_at(data, at) as usize;
        at += LENGTH;
        let piece = data.get(at..at.checked_add(length)?)?;
        out.extend(unpack::lzo(piece, sector.min(most - out.len()))?);
        at += length;
    }
    Some(out)
}

/// What is missing at the end are zeros.
fn copy_from(data: &[u8], at: u64, part: &mut [u8]) {
    let rest = usize::try_from(at).ok().and_then(|at| data.get(at..));
    let rest = rest.unwrap_or_default();
    let count = rest.len().min(part.len());
    part[..count].copy_from_slice(&rest[..count]);
    part[count..].fill(0);
}

/// The items or the pointers of a block, whose number has already been checked.
fn entries<const SIZE: usize>(node: &[u8]) -> &[[u8; SIZE]] {
    let count = u32_at(node, 96) as usize;
    &node[HEADER..].as_chunks().0[..count]
}

/// What an item of that block has.
fn contents<'a>(node: &'a [u8], item: &[u8; ITEM]) -> Option<&'a [u8]> {
    let start = HEADER + u32_at(item, KEY) as usize;
    node.get(start..start + u32_at(item, KEY + 4) as usize)
}
