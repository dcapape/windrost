//! A part of the registry as a file, in the format of Windows (`regf`): blocks of 4 KiB with cells
//! inside, one for each key, value, list and descriptor. What is known about it is what is
//! published for reading the files of Windows with other tools.
//!
//! This only turns some bytes into a tree and the other way round: `saved.rs` does the rest.

use crate::national::upper;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cmp::Ordering;

const PAGE: usize = 0x1000;
/// Of each block of cells.
const HEADER: usize = 32;
const NOTHING: u32 = u32::MAX;
/// The data that fits in each piece, when there is so much that it goes in several.
const PIECE: usize = 16344;
/// The keys that go in each list, when there are more than one.
const IN_LIST: usize = 1000;
/// A sane limit on how many keys go one inside another, as in Windows.
const DEEPEST: usize = 512;

pub struct Node {
    pub name: Vec<u16>,
    pub class: Vec<u16>,
    pub time: i64,
    /// A descriptor in a single block, or nothing.
    pub security: Vec<u8>,
    pub values: Vec<(Vec<u16>, u32, Vec<u8>)>,
    pub children: Vec<Node>,
}

/// The versions there are. The first one does not split the data that is large.
#[derive(Clone, Copy, PartialEq)]
pub enum Version {
    Old = 3,
    Latest = 5,
}

fn put(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// The names in which every letter is of one byte are kept that way.
fn compress(name: &[u16]) -> Option<Vec<u8>> {
    name.iter().map(|&unit| u8::try_from(unit).ok()).collect()
}

fn wide(name: &[u16]) -> Vec<u8> {
    name.iter().flat_map(|unit| unit.to_le_bytes()).collect()
}

// --- Writing ---

struct Writer {
    /// The blocks, one after the other.
    data: Vec<u8>,
    /// Where the block being filled starts, and how much of it is taken.
    block: usize,
    used: usize,
    version: Version,
    /// Where each descriptor is, and how many keys use it.
    security: BTreeMap<Vec<u8>, (u32, u32)>,
}

impl Writer {
    /// A new cell with that content, and where it is.
    fn cell(&mut self, content: &[u8]) -> u32 {
        let size = (content.len() + 4).next_multiple_of(8);
        if self.data.len() - self.used < size {
            self.close();
            self.block = self.data.len();
            let whole = (size + HEADER).next_multiple_of(PAGE);
            self.data.resize(self.block + whole, 0);
            self.data[self.block..][..4].copy_from_slice(b"hbin");
            put(&mut self.data, self.block + 4, self.block as u32);
            put(&mut self.data, self.block + 8, whole as u32);
            self.used = self.block + HEADER;
        }
        let at = self.used;
        // The ones that are taken have their size as a negative number.
        put(&mut self.data, at, (size as u32).wrapping_neg());
        self.data[at + 4..][..content.len()].copy_from_slice(content);
        self.used += size;
        at as u32
    }

    /// What is left of the block is a free cell.
    fn close(&mut self) {
        let left = self.data.len() - self.used;
        if left > 0 {
            put(&mut self.data, self.used, left as u32);
        }
    }

    fn numbers(&mut self, list: &[u32]) -> u32 {
        let bytes: Vec<u8> = list.iter().flat_map(|one| one.to_le_bytes()).collect();
        self.cell(&bytes)
    }

    fn change(&mut self, cell: u32, at: usize, value: u32) {
        put(&mut self.data, cell as usize + 4 + at, value);
    }

    fn value(&mut self, (name, kind, data): &(Vec<u16>, u32, Vec<u8>)) -> u32 {
        const INSIDE: u32 = 1 << 31;
        let size = data.len() as u32;
        let (size, place) = match data.len() {
            0..=4 => {
                let mut inside = [0; 4];
                inside[..data.len()].copy_from_slice(data);
                (size | INSIDE, u32::from_le_bytes(inside))
            }
            many if many > PIECE && self.version == Version::Latest => {
                let pieces: Vec<u32> = data.chunks(PIECE).map(|piece| self.cell(piece)).collect();
                let list = self.numbers(&pieces);
                let mut cell = b"db".to_vec();
                cell.extend((pieces.len() as u16).to_le_bytes());
                cell.extend(list.to_le_bytes());
                (size, self.cell(&cell))
            }
            _ => (size, self.cell(data)),
        };
        let narrow = compress(name);
        let is_narrow = narrow.is_some();
        let name = narrow.unwrap_or_else(|| wide(name));
        let mut cell = b"vk".to_vec();
        cell.extend((name.len() as u16).to_le_bytes());
        cell.extend(size.to_le_bytes());
        cell.extend(place.to_le_bytes());
        cell.extend(kind.to_le_bytes());
        cell.extend((is_narrow as u16).to_le_bytes());
        cell.extend([0; 2]);
        cell.extend(name);
        self.cell(&cell)
    }

    fn descriptor(&mut self, content: &[u8]) -> u32 {
        if let Some((cell, count)) = self.security.get_mut(content) {
            *count += 1;
            return *cell;
        }
        let mut cell = b"sk\0\0".to_vec();
        cell.extend([0; 12]);
        cell.extend((content.len() as u32).to_le_bytes());
        cell.extend(content);
        let cell = self.cell(&cell);
        self.security.insert(content.to_vec(), (cell, 1));
        cell
    }

    /// Each one knows the next and the previous, in a circle.
    fn link_descriptors(&mut self) {
        let all: Vec<(u32, u32)> = self.security.values().copied().collect();
        for (at, &(cell, count)) in all.iter().enumerate() {
            let next = all[(at + 1) % all.len()].0;
            let before = all[(at + all.len() - 1) % all.len()].0;
            self.change(cell, 4, next);
            self.change(cell, 8, before);
            self.change(cell, 12, count);
        }
    }

    fn key(&mut self, node: &Node, parent: u32) -> u32 {
        const IS_ROOT: u16 = 4 | 8;
        const NARROW_NAME: u16 = 0x20;
        let narrow = compress(&node.name);
        let mut flags = if parent == NOTHING { IS_ROOT } else { 0 };
        if narrow.is_some() {
            flags |= NARROW_NAME;
        }
        let name = narrow.unwrap_or_else(|| wide(&node.name));
        let longest = |sizes: &mut dyn Iterator<Item = usize>| sizes.max().unwrap_or(0) as u32;
        let class = match node.class.is_empty() {
            true => NOTHING,
            false => self.cell(&wide(&node.class)),
        };
        let security = match node.security.is_empty() {
            true => NOTHING,
            false => self.descriptor(&node.security),
        };
        let mut cell = b"nk".to_vec();
        cell.extend(flags.to_le_bytes());
        cell.extend(node.time.to_le_bytes());
        let numbers = [
            0,
            parent,
            node.children.len() as u32,
            0,
            NOTHING,
            NOTHING,
            node.values.len() as u32,
            NOTHING,
            security,
            class,
            longest(&mut node.children.iter().map(|child| child.name.len() * 2)),
            longest(&mut node.children.iter().map(|child| child.class.len() * 2)),
            longest(&mut node.values.iter().map(|value| value.0.len() * 2)),
            longest(&mut node.values.iter().map(|value| value.2.len())),
            0,
        ];
        cell.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
        cell.extend((name.len() as u16).to_le_bytes());
        cell.extend((node.class.len() as u16 * 2).to_le_bytes());
        cell.extend(name);
        let own = self.cell(&cell);
        if !node.values.is_empty() {
            let values: Vec<u32> = node.values.iter().map(|value| self.value(value)).collect();
            let list = self.numbers(&values);
            self.change(own, 40, list);
        }
        if !node.children.is_empty() {
            let mut entries = Vec::new();
            for child in &node.children {
                let place = self.key(child, own);
                entries.push((place, self.mark(&child.name)));
            }
            let lists: Vec<u32> = entries
                .chunks(IN_LIST)
                .map(|part| self.list(part))
                .collect();
            let list = match &lists[..] {
                [only] => *only,
                many => {
                    let mut cell = b"ri".to_vec();
                    cell.extend((many.len() as u16).to_le_bytes());
                    cell.extend(many.iter().flat_map(|list| list.to_le_bytes()));
                    self.cell(&cell)
                }
            };
            self.change(own, 28, list);
        }
        own
    }

    /// What is kept of each name so as not to have to look at the key: a sum of all of it or, in the
    /// first version, its first letters.
    fn mark(&self, name: &[u16]) -> u32 {
        match self.version {
            Version::Latest => name.iter().fold(0, |sum: u32, &unit| {
                sum.wrapping_mul(37).wrapping_add(upper(unit) as u32)
            }),
            Version::Old => {
                let mut first = [0; 4];
                for (target, &unit) in first.iter_mut().zip(name) {
                    *target = u8::try_from(unit).unwrap_or(0);
                }
                u32::from_le_bytes(first)
            }
        }
    }

    fn list(&mut self, entries: &[(u32, u32)]) -> u32 {
        let mut cell = match self.version {
            Version::Latest => b"lh".to_vec(),
            Version::Old => b"lf".to_vec(),
        };
        cell.extend((entries.len() as u16).to_le_bytes());
        for (place, mark) in entries {
            cell.extend(place.to_le_bytes());
            cell.extend(mark.to_le_bytes());
        }
        self.cell(&cell)
    }
}

/// The sum of the first page.
fn sum(header: &[u8]) -> u32 {
    let (words, _) = header[..508].as_chunks();
    let sum = words
        .iter()
        .fold(0, |sum, &word| sum ^ u32::from_le_bytes(word));
    match sum {
        0 => 1,
        u32::MAX => u32::MAX - 1,
        sum => sum,
    }
}

pub fn encode(root: &Node, version: Version) -> Vec<u8> {
    let mut writer = Writer {
        data: Vec::new(),
        block: 0,
        used: 0,
        version,
        security: BTreeMap::new(),
    };
    let place = writer.key(root, NOTHING);
    writer.link_descriptors();
    writer.close();
    let mut file = alloc::vec![0; PAGE];
    file[..4].copy_from_slice(b"regf");
    file[12..20].copy_from_slice(&root.time.to_le_bytes());
    let numbers = [
        (4, 1),
        (8, 1),
        (20, 1),
        (24, version as u32),
        (32, 1),
        (36, place),
        (40, writer.data.len() as u32),
        (44, 1),
    ];
    for (at, number) in numbers {
        put(&mut file, at, number);
    }
    let sum = sum(&file);
    put(&mut file, 508, sum);
    file.extend(writer.data);
    file
}

// --- Reading ---

/// The file may come from anywhere: nothing it says is trusted without checking it.
struct Reader<'a> {
    cells: &'a [u8],
    /// How many more keys and values there can be: each one takes up a cell, so if there are more,
    /// some point to each other.
    left: usize,
    /// And how many bytes, for the same reason.
    bytes: usize,
}

fn short(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at + 2)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?) as usize)
}

fn long(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn units(data: &[u8]) -> Vec<u16> {
    let (units, _) = data.as_chunks();
    units.iter().map(|&unit| u16::from_le_bytes(unit)).collect()
}

fn name_of(data: &[u8], is_narrow: bool) -> Vec<u16> {
    match is_narrow {
        true => data.iter().map(|&unit| unit as u16).collect(),
        false => units(data),
    }
}

impl<'a> Reader<'a> {
    fn cell(&self, place: u32) -> Option<&'a [u8]> {
        let start = place as usize;
        let size = long(self.cells, start)? as i32;
        // Free ones have a positive size.
        let size = (size < 0).then(|| size.unsigned_abs() as usize)?;
        self.cells.get(start + 4..start.checked_add(size)?)
    }

    fn count(&mut self, bytes: usize) -> Option<()> {
        self.left = self.left.checked_sub(1)?;
        self.bytes = self.bytes.checked_sub(bytes)?;
        Some(())
    }

    fn data(&mut self, size: usize, place: u32, is_split: bool) -> Option<Vec<u8>> {
        self.count(size)?;
        let cell = self.cell(place)?;
        if !is_split || size <= PIECE || !cell.starts_with(b"db") {
            return cell.get(..size).map(<[u8]>::to_vec);
        }
        let pieces = self.cell(long(cell, 4)?)?;
        let mut data = Vec::new();
        for at in 0..short(cell, 2)? {
            let piece = self.cell(long(pieces, at * 4)?)?;
            let wanted = (size - data.len()).min(PIECE);
            data.extend(piece.get(..wanted)?);
        }
        (data.len() == size).then_some(data)
    }

    fn value(&mut self, place: u32, is_split: bool) -> Option<(Vec<u16>, u32, Vec<u8>)> {
        const INSIDE: u32 = 1 << 31;
        let cell = self.cell(place)?;
        if !cell.starts_with(b"vk") {
            return None;
        }
        let size = long(cell, 4)?;
        let data = match size & INSIDE {
            0 if size == 0 => Vec::new(),
            0 => self.data(size as usize, long(cell, 8)?, is_split)?,
            _ => cell.get(8..8 + (size & !INSIDE).min(4) as usize)?.to_vec(),
        };
        let name = cell.get(20..20 + short(cell, 2)?)?;
        let is_narrow = short(cell, 16)? & 1 != 0;
        Some((name_of(name, is_narrow), long(cell, 12)?, data))
    }

    /// The keys of a list, or those of a list of lists.
    fn list(&mut self, place: u32, is_inner: bool, found: &mut Vec<u32>) -> Option<()> {
        self.count(0)?;
        let cell = self.cell(place)?;
        let (step, is_outer) = match cell.get(..2)? {
            b"lf" | b"lh" => (8, false),
            b"li" => (4, false),
            b"ri" if !is_inner => (4, true),
            _ => return None,
        };
        for at in 0..short(cell, 2)? {
            let place = long(cell, 4 + at * step)?;
            match is_outer {
                true => self.list(place, true, found)?,
                false => found.push(place),
            }
        }
        Some(())
    }

    fn key(&mut self, place: u32, is_split: bool, depth: usize) -> Option<Node> {
        self.count(0)?;
        let cell = self.cell(place)?;
        if !cell.starts_with(b"nk") || depth > DEEPEST {
            return None;
        }
        let name = cell.get(76..76 + short(cell, 72)?)?;
        let class = match (short(cell, 74)?, long(cell, 48)?) {
            (0, _) | (_, NOTHING) => Vec::new(),
            (size, place) => units(self.cell(place)?.get(..size)?),
        };
        let security = match long(cell, 44)? {
            NOTHING => Vec::new(),
            place => {
                let cell = self.cell(place)?;
                let size = long(cell, 16)? as usize;
                self.bytes = self.bytes.checked_sub(size)?;
                cell.get(20..20 + size)?.to_vec()
            }
        };
        let mut values = Vec::new();
        let count = long(cell, 36)?;
        if count > 0 {
            let list = self.cell(long(cell, 40)?)?;
            for at in 0..count as usize {
                self.count(0)?;
                values.push(self.value(long(list, at * 4)?, is_split)?);
            }
        }
        let mut places = Vec::new();
        if long(cell, 20)? > 0 {
            self.list(long(cell, 28)?, false, &mut places)?;
        }
        let mut children = Vec::new();
        for place in places {
            children.push(self.key(place, is_split, depth + 1)?);
        }
        children.sort_by(|a, b| compare(&a.name, &b.name));
        Some(Node {
            name: name_of(name, short(cell, 2)? & 0x20 != 0),
            class,
            time: cell.get(4..12)?.try_into().map(i64::from_le_bytes).ok()?,
            security,
            values,
            children,
        })
    }
}

fn compare(a: &[u16], b: &[u16]) -> Ordering {
    super::tree::compare(a, b)
}

/// Nothing if it is not one of these files, or it is damaged. One that was being written when the
/// power went off has the rest in other files, which are not looked at.
pub fn decode(file: &[u8]) -> Option<Node> {
    const SMALLEST_CELL: usize = 8;
    let is_known = file.len() > PAGE
        && file.starts_with(b"regf")
        && long(file, 508)? == sum(file)
        && long(file, 4)? == long(file, 8)?
        && long(file, 20)? == 1
        && matches!(long(file, 24)?, 3..=6);
    if !is_known {
        return None;
    }
    let size = long(file, 40)? as usize;
    let cells = file.get(PAGE..PAGE.checked_add(size)?)?;
    let mut reader = Reader {
        cells,
        left: cells.len() / SMALLEST_CELL * 2,
        // Several keys can have the same descriptor.
        bytes: cells.len().saturating_mul(16),
    };
    // Before the version 1.4 the data is never split.
    reader.key(long(file, 36)?, long(file, 24)? >= 4, 0)
}
