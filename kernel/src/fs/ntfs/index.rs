//! The indexes: the names of a folder and some lists of the volume. Each one is a B tree. Its root is
//! in the record of the file, and the other nodes, in blocks apart. Each node has its items in order,
//! and between them, the nodes with what goes in the middle.

use super::super::fat::{put32, u32_at};
use super::record::{
    self, Attr, BITMAP, File, INDEX_ALLOCATION, INDEX_ROOT, SPARSE, Stored, Value, align, put16,
    put64, room, total, u16_at, u64_at,
};
use super::{NAME, NAME_LENGTH, NAME_SUMMARY, Result, SECTOR, Volume, corrupt};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::cmp::Ordering;

/// Which one of a file: its name, what it indexes and how it is sorted.
#[derive(Clone, Copy, PartialEq)]
pub struct Kind {
    pub name: &'static str,
    pub indexed: u32,
    pub rule: u32,
}

const BY_NAME: u32 = 1;
const BY_NUMBER: u32 = 0x10;
const BY_SID: u32 = 0x11;
const BY_HASH: u32 = 0x12;
const BY_NUMBERS: u32 = 0x13;

const fn view(name: &'static str, rule: u32) -> Kind {
    Kind {
        name,
        indexed: 0,
        rule,
    }
}

pub const NAMES: Kind = Kind {
    name: "$I30",
    indexed: record::FILE_NAME,
    rule: BY_NAME,
};
pub const LINKS: Kind = view("$R", BY_NUMBERS);
pub const OBJECTS: Kind = view("$O", BY_NUMBERS);
pub const OWNERS: Kind = view("$O", BY_SID);
pub const QUOTAS: Kind = view("$Q", BY_NUMBER);
pub const SECURITY_HASHES: Kind = view("$SDH", BY_HASH);
pub const SECURITY_IDS: Kind = view("$SII", BY_NUMBER);

const BLOCK: usize = 4096;
/// The header of a block, and where in it the one of the node is.
const NODE_AT: usize = 24;
const NODE: usize = 16;
const TABLE: usize = 0x28;
const ROOT_NODE_AT: usize = 16;
/// The header of an item.
const ITEM: usize = 16;
const HAS_CHILD: u16 = 1;
const IS_LAST: u16 = 2;

#[derive(Clone, Debug)]
pub struct Item {
    /// In the folders, the file it speaks of.
    head: u64,
    pub key: Vec<u8>,
    pub data: Vec<u8>,
    /// The node with what goes before it.
    child: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    items: Vec<Item>,
    /// The one with what goes after the last one.
    last: Option<u64>,
}

/// A node: the root, or the block with that number.
type At = Option<u64>;

/// A name as it goes in a folder, still without anything else.
pub fn name_key(name: &str) -> Vec<u8> {
    let mut key = alloc::vec![0; NAME];
    key.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
    key[NAME_LENGTH] = ((key.len() - NAME) / 2) as u8;
    key
}

fn units(key: &[u8]) -> impl Iterator<Item = u16> {
    let pairs = key
        .get(NAME..)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter();
    pairs.map(|&pair| u16::from_le_bytes(pair))
}

pub fn text(key: &[u8]) -> String {
    char::decode_utf16(units(key))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// An index with nothing.
pub fn empty(kind: Kind) -> Attr {
    empty_for(kind, BLOCK)
}

/// The same, with clusters of that size.
pub fn empty_for(kind: Kind, unit: usize) -> Attr {
    // Each block says what it takes in clusters, or in sectors if it is less than one.
    let units = BLOCK / if unit <= BLOCK { unit } else { SECTOR };
    let mut attr = Attr::new(INDEX_ROOT, kind.name, Vec::new());
    attr.value = Value::Resident(encode_root(
        &Node::default(),
        kind,
        BLOCK as u32,
        units as u8,
    ));
    attr
}

impl Item {
    pub fn named(reference: u64, key: Vec<u8>) -> Self {
        Self {
            head: reference,
            key,
            data: Vec::new(),
            child: None,
        }
    }

    pub fn view(key: Vec<u8>, data: Vec<u8>) -> Self {
        Self {
            head: 0,
            key,
            data,
            child: None,
        }
    }

    pub fn reference(&self) -> u64 {
        self.head
    }

    fn length(&self) -> usize {
        let child = if self.child.is_some() { 8 } else { 0 };
        align(ITEM + self.key.len() + self.data.len()) + child
    }

    fn encode(&self, kind: Kind, raw: &mut [u8]) {
        let length = raw.len();
        if kind.indexed == 0 {
            put16(raw, 0, (ITEM + self.key.len()) as u16);
            put16(raw, 2, self.data.len() as u16);
        } else {
            put64(raw, 0, self.head);
        }
        put16(raw, 8, length as u16);
        put16(raw, 10, self.key.len() as u16);
        let (key, data) =
            raw[ITEM..][..self.key.len() + self.data.len()].split_at_mut(self.key.len());
        key.copy_from_slice(&self.key);
        data.copy_from_slice(&self.data);
        if let Some(child) = self.child {
            put16(raw, 12, HAS_CHILD);
            put64(raw, length - 8, child);
        }
    }
}

impl Node {
    fn length(&self) -> usize {
        let last = ITEM + if self.last.is_some() { 8 } else { 0 };
        self.items.iter().map(Item::length).sum::<usize>() + last
    }

    /// `data` starts in the header of the node.
    fn decode(data: &[u8], kind: Kind) -> Result<Self> {
        let bad = Status::FILE_CORRUPT;
        let header = data.get(..NODE).ok_or(bad)?;
        let end = u32_at(header, 4) as usize;
        let data = data.get(..end).ok_or(bad)?;
        let mut at = u32_at(header, 0) as usize;
        let mut node = Self::default();
        loop {
            let head = data.get(at..at + ITEM).ok_or(bad)?;
            let (length, flags) = (u16_at(head, 8) as usize, u16_at(head, 12));
            let raw = data.get(at..at + length).ok_or(bad)?;
            let child = match flags & HAS_CHILD != 0 {
                true if length >= ITEM + 8 => Some(u64_at(raw, length - 8)),
                true => return Err(bad),
                false => None,
            };
            if flags & IS_LAST != 0 {
                node.last = child;
                return Ok(node);
            }
            let key = raw.get(ITEM..ITEM + u16_at(head, 10) as usize).ok_or(bad)?;
            let is_name = kind.indexed != 0;
            if is_name && (key.len() < NAME || key.len() != NAME + key[NAME_LENGTH] as usize * 2) {
                return Err(bad);
            }
            let (place, count) = match is_name {
                true => (0, 0),
                false => (u16_at(head, 0) as usize, u16_at(head, 2) as usize),
            };
            node.items.push(Item {
                head: if is_name { u64_at(head, 0) } else { 0 },
                key: key.to_vec(),
                data: raw.get(place..place + count).ok_or(bad)?.to_vec(),
                child,
            });
            at += length;
        }
    }

    /// From the header of the node on. `items` is where they start.
    fn encode(&self, kind: Kind, items: usize, data: &mut [u8]) {
        let used = items + self.length();
        put32(data, 0, items as u32);
        put32(data, 4, used as u32);
        put32(data, 8, data.len() as u32);
        data[12] = self.last.is_some() as u8;
        let mut at = items;
        for item in &self.items {
            item.encode(kind, &mut data[at..at + item.length()]);
            at += item.length();
        }
        let raw = &mut data[at..used];
        put16(raw, 8, (used - at) as u16);
        put16(raw, 12, IS_LAST | self.last.is_some() as u16 * HAS_CHILD);
        if let Some(last) = self.last {
            put64(raw, ITEM, last);
        }
    }

    fn child(&self, slot: usize) -> Option<u64> {
        match self.items.get(slot) {
            Some(item) => item.child,
            None => self.last,
        }
    }
}

fn encode_root(node: &Node, kind: Kind, block: u32, units: u8) -> Vec<u8> {
    let mut data = alloc::vec![0; ROOT_NODE_AT + NODE + node.length()];
    put32(&mut data, 0, kind.indexed);
    put32(&mut data, 4, kind.rule);
    put32(&mut data, 8, block);
    data[12] = units;
    node.encode(kind, NODE, &mut data[ROOT_NODE_AT..]);
    data
}

impl Volume {
    fn compare(&self, kind: Kind, a: &[u8], b: &[u8]) -> Ordering {
        match kind.rule {
            BY_NAME => {
                let upper = |unit: u16| self.upcase[unit as usize];
                units(a).map(upper).cmp(units(b).map(upper))
            }
            BY_NUMBER | BY_NUMBERS => {
                let numbers = |key: &'_ [u8]| -> Vec<u32> {
                    let numbers = key.as_chunks::<4>().0.iter();
                    numbers.map(|&number| u32::from_le_bytes(number)).collect()
                };
                numbers(a).cmp(&numbers(b))
            }
            BY_HASH => (u32_at(a, 0), u32_at(a, 4)).cmp(&(u32_at(b, 0), u32_at(b, 4))),
            _ => (a.len(), a).cmp(&(b.len(), b)),
        }
    }

    /// The size of the blocks of an index, and what their numbers count: clusters, or sectors if the
    /// clusters are larger than a block.
    fn block_size(&self, file: &File, kind: Kind) -> Result<(usize, usize)> {
        let root = corrupt(file.find(INDEX_ROOT, kind.name))?.resident()?;
        let size = u32_at(corrupt(root.get(..NODE))?, 8) as usize;
        if !size.is_power_of_two() || !(SECTOR..=64 << 10).contains(&size) {
            return Err(Status::FILE_CORRUPT);
        }
        Ok((
            size,
            if self.unit() <= size {
                self.unit()
            } else {
                SECTOR
            },
        ))
    }

    /// What the number of each block grows.
    pub fn block_step(&self, file: &File, kind: Kind) -> Result<u64> {
        let (size, unit) = self.block_size(file, kind)?;
        Ok((size / unit) as u64)
    }

    fn node(&mut self, file: &File, kind: Kind, at: At) -> Result<Arc<Node>> {
        let node = self.read_node(file, kind, at);
        node.inspect_err(|&error| self.note_failure(error))
    }

    fn read_node(&mut self, file: &File, kind: Kind, at: At) -> Result<Arc<Node>> {
        const MANY: usize = 512;
        let Some(number) = at else {
            let root = corrupt(file.find(INDEX_ROOT, kind.name))?.resident()?;
            let node = Node::decode(corrupt(root.get(ROOT_NODE_AT..))?, kind)?;
            return Ok(Arc::new(node));
        };
        let (size, unit) = self.block_size(file, kind)?;
        let Value::Stored(stored) = &corrupt(file.find(INDEX_ALLOCATION, kind.name))?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        let offset = corrupt(number.checked_mul(unit as u64))?;
        if offset
            .checked_add(size as u64)
            .is_none_or(|end| end > stored.valid)
        {
            return Err(Status::FILE_CORRUPT);
        }
        let sector = match self.pieces(&stored.runs, offset, size)?.first() {
            Some((Some(segment), _)) => segment.sector,
            _ => return Err(Status::FILE_CORRUPT),
        };
        if let Some(node) = self.nodes.get(&sector) {
            return Ok(node.clone());
        }
        let mut data = alloc::vec![0; size];
        self.read_runs(&stored.runs, offset, &mut data)?;
        record::unprotect(&mut data, b"INDX")?;
        if u64_at(&data, 16) != number {
            return Err(Status::FILE_CORRUPT);
        }
        let node = Arc::new(Node::decode(&data[NODE_AT..], kind)?);
        if self.nodes.len() >= MANY {
            self.nodes.clear();
        }
        self.nodes.insert(sector, node.clone());
        Ok(node)
    }

    /// Where the items of a block start.
    fn items_at(size: usize) -> usize {
        align(TABLE + (size / SECTOR + 1) * 2) - NODE_AT
    }

    fn put_node(&mut self, file: &mut File, kind: Kind, at: At, node: Node) -> Result {
        let (size, unit) = self.block_size(file, kind)?;
        let Some(number) = at else {
            let root = corrupt(file.find_mut(INDEX_ROOT, kind.name))?;
            let units = root.resident()?[12];
            root.value = Value::Resident(encode_root(&node, kind, size as u32, units));
            return Ok(());
        };
        let mut data = alloc::vec![0; size];
        data[..4].copy_from_slice(b"INDX");
        put16(&mut data, 4, TABLE as u16);
        put16(&mut data, 6, (size / SECTOR + 1) as u16);
        put64(&mut data, 16, number);
        put16(&mut data, TABLE, 1);
        node.encode(kind, Self::items_at(size), &mut data[NODE_AT..]);
        record::protect(&mut data);
        let Value::Stored(stored) = &corrupt(file.find(INDEX_ALLOCATION, kind.name))?.value else {
            return Err(Status::FILE_CORRUPT);
        };
        let offset = number * unit as u64;
        if !self.own {
            let mut old = alloc::vec![0; size];
            self.read_runs(&stored.runs, offset, &mut old)?;
            record::renumber(&mut data, &old);
        }
        self.change_runs(&stored.runs, offset, &data)?;
        if let Some((Some(segment), _)) = self.pieces(&stored.runs, offset, size)?.first() {
            self.nodes.insert(segment.sector, Arc::new(node));
        }
        Ok(())
    }

    /// Whether a node fits where it goes.
    fn fits(&self, file: &File, kind: Kind, at: At, node: &Node) -> Result<bool> {
        /// For where the blocks are, which the index has as soon as something does not fit here.
        const ELSEWHERE: usize = 160;
        let (size, _) = self.block_size(file, kind)?;
        if at.is_some() {
            return Ok(Self::items_at(size) + NODE_AT + node.length() <= size);
        }
        let is_own = |attr: &&Attr| {
            let kinds = [INDEX_ROOT, INDEX_ALLOCATION, BITMAP];
            attr.name.iter().copied().eq(kind.name.encode_utf16()) && kinds.contains(&attr.kind)
        };
        let own: usize = file.attrs.iter().filter(is_own).map(Attr::length).sum();
        let mut root = Attr::new(INDEX_ROOT, kind.name, Vec::new());
        root.value = Value::Resident(alloc::vec![0; ROOT_NODE_AT + NODE + node.length()]);
        let needed = file.length() - own + root.length() + ELSEWHERE;
        Ok(node.items.is_empty() || needed <= room(self.record_size))
    }

    // --- Blocks ---

    fn new_block(&mut self, file: &mut File, kind: Kind) -> Result<u64> {
        let (size, unit) = self.block_size(file, kind)?;
        if file.position(INDEX_ALLOCATION, kind.name).is_none() {
            let mut attr = Attr::new(INDEX_ALLOCATION, kind.name, Vec::new());
            attr.value = Value::Stored(Stored::default());
            file.attrs.push(attr);
            file.attrs
                .push(Attr::new(BITMAP, kind.name, alloc::vec![0; 8]));
        }
        let mut bits = self.value(corrupt(file.find(BITMAP, kind.name))?)?;
        let cluster = self.unit() as u64;
        let attr = corrupt(file.find_mut(INDEX_ALLOCATION, kind.name))?;
        let is_sparse = attr.flags & SPARSE != 0;
        let Value::Stored(stored) = &mut attr.value else {
            return Err(Status::FILE_CORRUPT);
        };
        let count = (stored.size / size as u64) as usize;
        let is_free = |&block: &usize| {
            bits.get(block / 8)
                .is_none_or(|byte| byte & 1 << (block % 8) == 0)
        };
        let block = (0..count).find(is_free).unwrap_or(count);
        if block == count {
            if is_sparse {
                return Err(Status::NOT_SUPPORTED);
            }
            stored.size += size as u64;
            stored.valid = stored.size;
            if stored.size > stored.allocated {
                let missing = (stored.size - stored.allocated).div_ceil(cluster);
                self.allocate(missing as u32, &mut stored.runs)?;
                stored.allocated = total(&stored.runs) * cluster;
            }
        }
        if block / 8 >= bits.len() {
            bits.resize(bits.len() + 8, 0);
        }
        bits[block / 8] |= 1 << (block % 8);
        self.set_value(file, BITMAP, kind.name, &bits)?;
        Ok(block as u64 * (size / unit) as u64)
    }

    fn free_block(&mut self, file: &mut File, kind: Kind, number: u64) -> Result {
        let (size, unit) = self.block_size(file, kind)?;
        let block = (number / (size / unit) as u64) as usize;
        let mut bits = self.value(corrupt(file.find(BITMAP, kind.name))?)?;
        *corrupt(bits.get_mut(block / 8))? &= !(1 << (block % 8));
        if bits.iter().any(|&byte| byte != 0) {
            return self.set_value(file, BITMAP, kind.name, &bits);
        }
        // Everything is in the root again.
        for attr in [INDEX_ALLOCATION, BITMAP] {
            let at = corrupt(file.position(attr, kind.name))?;
            if let Value::Stored(stored) = file.attrs.remove(at).value {
                self.free(&stored.runs)?;
            }
        }
        Ok(())
    }

    // --- Searching ---

    /// The way to a key: each node, and the slot in it. And whether it is there.
    fn way(&mut self, file: &File, kind: Kind, key: &[u8]) -> Result<(Vec<(At, usize)>, bool)> {
        /// More would be going round in circles.
        const DEEPEST: usize = 32;
        let mut way = Vec::new();
        let mut at = None;
        while way.len() < DEEPEST {
            let node = self.node(file, kind, at)?;
            let found = node
                .items
                .binary_search_by(|item| self.compare(kind, &item.key, key));
            let slot = found.unwrap_or_else(|slot| slot);
            way.push((at, slot));
            if found.is_ok() {
                return Ok((way, true));
            }
            match node.child(slot) {
                Some(child) => at = Some(child),
                None => return Ok((way, false)),
            }
        }
        Err(Status::FILE_CORRUPT)
    }

    pub fn search(&mut self, file: &File, kind: Kind, key: &[u8]) -> Result<Option<Item>> {
        let (way, is_there) = self.way(file, kind, key)?;
        let &(at, slot) = way.last().expect("al menos está la raíz");
        match is_there {
            true => Ok(self.node(file, kind, at)?.items.get(slot).cloned()),
            false => Ok(None),
        }
    }

    /// All the items, in order.
    pub fn items(&mut self, file: &File, kind: Kind) -> Result<Vec<Item>> {
        Ok(self.walk(file, kind)?.0)
    }

    /// The same, with the blocks where they are.
    pub fn walk(&mut self, file: &File, kind: Kind) -> Result<(Vec<Item>, Vec<u64>)> {
        const MOST: usize = 1 << 20;
        let (mut items, mut blocks) = (Vec::new(), Vec::new());
        let mut way = alloc::vec![(self.node(file, kind, None)?, 0, false)];
        while let Some((node, slot, has_gone_down)) = way.last_mut() {
            if !*has_gone_down && let Some(child) = node.child(*slot) {
                *has_gone_down = true;
                blocks.push(child);
                if blocks.len() > MOST {
                    return Err(Status::FILE_CORRUPT);
                }
                let node = self.node(file, kind, Some(child))?;
                way.push((node, 0, false));
                continue;
            }
            match node.items.get(*slot) {
                Some(item) => {
                    items.push(item.clone());
                    (*slot, *has_gone_down) = (*slot + 1, false);
                }
                None => drop(way.pop()),
            }
        }
        Ok((items, blocks))
    }

    // --- Changing ---

    /// Adds an item to an index. The file is still to be saved.
    pub fn insert(&mut self, file: &mut File, kind: Kind, mut item: Item) -> Result {
        let (way, is_there) = self.way(file, kind, &item.key)?;
        if is_there {
            return Err(Status::OBJECT_NAME_COLLISION);
        }
        let &(at, slot) = way.last().expect("al menos está la raíz");
        let mut node = Node::clone(&*self.node(file, kind, at)?);
        item.child = None;
        node.items.insert(slot, item);
        self.settle(file, kind, way, node)
    }

    /// Saves the last node of the way. If it does not fit, it splits it, and one of its items goes up.
    fn settle(
        &mut self,
        file: &mut File,
        kind: Kind,
        mut way: Vec<(At, usize)>,
        mut node: Node,
    ) -> Result {
        while let Some((at, _)) = way.pop() {
            if self.fits(file, kind, at, &node)? {
                return self.put_node(file, kind, at, node);
            }
            if at.is_none() {
                // The root stays empty, and what it had goes one level down.
                let block = self.new_block(file, kind)?;
                let root = Node {
                    items: Vec::new(),
                    last: Some(block),
                };
                self.put_node(file, kind, None, root)?;
                way = alloc::vec![(None, 0), (Some(block), 0)];
                continue;
            }
            let half = node.length() / 2;
            let mut size = 0;
            let before = |item: &&Item| {
                size += item.length();
                size < half
            };
            // Something has to be left on each side.
            let middle = node.items.iter().take_while(before).count();
            let middle = middle.clamp(1, node.items.len().saturating_sub(2).max(1));
            if node.items.len() < 3 {
                return Err(Status::FILE_CORRUPT);
            }
            let right = node.items.split_off(middle + 1);
            let mut up = node.items.pop().expect("el del medio");
            let left = Node {
                items: node.items,
                last: up.child.take(),
            };
            let block = self.new_block(file, kind)?;
            self.put_node(file, kind, Some(block), left)?;
            let right = Node {
                items: right,
                last: node.last,
            };
            self.put_node(file, kind, at, right)?;
            up.child = Some(block);
            let &(parent, slot) = corrupt(way.last())?;
            node = Node::clone(&*self.node(file, kind, parent)?);
            node.items.insert(slot, up);
        }
        Ok(())
    }

    /// Takes an item away from an index. The file is still to be saved.
    pub fn delete(&mut self, file: &mut File, kind: Kind, key: &[u8]) -> Result {
        let (mut way, is_there) = self.way(file, kind, key)?;
        if !is_there {
            return Err(Status::FILE_CORRUPT);
        }
        let (at, slot) = way.pop().expect("al menos está la raíz");
        let mut node = Node::clone(&*self.node(file, kind, at)?);
        let Some(child) = node.items[slot].child else {
            node.items.remove(slot);
            way.push((at, slot));
            return self.shrink_node(file, kind, way, node);
        };

        // It separates two nodes: the one that goes just before it takes its place.
        way.push((at, slot));
        let mut below = child;
        let before = loop {
            let node = self.node(file, kind, Some(below))?;
            way.push((Some(below), node.items.len()));
            match node.last {
                Some(last) => below = last,
                None => break node,
            }
        };
        let mut leaf = Node::clone(&*before);
        let mut item = corrupt(leaf.items.pop())?;
        self.shrink_node(file, kind, way, leaf)?;
        // Taking it from there may have moved the other nodes, and even this item.
        let (way, is_there) = self.way(file, kind, key)?;
        if !is_there {
            return Err(Status::FILE_CORRUPT);
        }
        let &(at, slot) = way.last().expect("al menos está la raíz");
        let mut node = Node::clone(&*self.node(file, kind, at)?);
        if let Some(child) = node.items[slot].child {
            item.child = Some(child);
            node.items[slot] = item;
            return self.settle(file, kind, way, node);
        }
        node.items.remove(slot);
        self.shrink_node(file, kind, way, node)?;
        self.insert(file, kind, item)
    }

    /// Saves the last node of the way, which has lost an item. If it was the last one, it joins the
    /// node next to it.
    fn shrink_node(
        &mut self,
        file: &mut File,
        kind: Kind,
        mut way: Vec<(At, usize)>,
        mut node: Node,
    ) -> Result {
        loop {
            let (at, _) = way.pop().expect("al menos está la raíz");
            let Some(block) = at.filter(|_| node.items.is_empty()) else {
                return self.put_node(file, kind, at, node);
            };
            let &(parent_at, slot) = corrupt(way.last())?;
            let mut parent = Node::clone(&*self.node(file, kind, parent_at)?);
            if parent.items.is_empty() {
                // Only the root can be like that: there is one level less.
                self.put_node(file, kind, None, node)?;
                return self.free_block(file, kind, block);
            }
            let next_slot = slot.min(parent.items.len() - 1);
            let mut between = parent.items.remove(next_slot);
            let (next, next_at);
            if slot == next_slot {
                // The one on its right.
                next_at = corrupt(parent.child(slot))?;
                let mut joined = Node::clone(&*self.node(file, kind, Some(next_at))?);
                between.child = node.last;
                joined.items.insert(0, between);
                next = joined;
            } else {
                // It was the last one: the one on its left, which is now the last.
                next_at = corrupt(between.child)?;
                let mut joined = Node::clone(&*self.node(file, kind, Some(next_at))?);
                between.child = joined.last;
                joined.items.push(between);
                joined.last = node.last;
                parent.last = Some(next_at);
                next = joined;
            }
            self.put_node(file, kind, parent_at, parent)?;
            self.free_block(file, kind, block)?;
            let mut next_way = way.clone();
            next_way.push((Some(next_at), 0));
            next_way[way.len() - 1].1 = next_slot;
            self.settle(file, kind, next_way, next)?;
            // It may have lost its only one, if the joined one did fit.
            node = Node::clone(&*self.node(file, kind, parent_at)?);
            if parent_at.is_none() || !node.items.is_empty() {
                return Ok(());
            }
        }
    }

    /// Changes what a folder says of a file, without moving it.
    pub fn update_name(&mut self, folder: u64, name: &[u8], summary: &[u8]) -> Result {
        let mut folder = File::clone(&*self.load(folder)?);
        let (way, is_there) = self.way(&folder, NAMES, name)?;
        let &(at, slot) = way.last().expect("al menos está la raíz");
        if !is_there {
            return Err(Status::FILE_CORRUPT);
        }
        let mut node = Node::clone(&*self.node(&folder, NAMES, at)?);
        let place = &mut node.items[slot].key[NAME_SUMMARY..NAME_LENGTH];
        if place == summary {
            return Ok(());
        }
        place.copy_from_slice(summary);
        self.put_node(&mut folder, NAMES, at, node)?;
        match at {
            Some(_) => Ok(()),
            None => self.save(&mut folder),
        }
    }

    /// Whether the items of an index are in order.
    pub fn is_sorted(&self, kind: Kind, items: &[Item]) -> bool {
        items.is_sorted_by(|a, b| self.compare(kind, &a.key, &b.key).is_lt())
    }
}
