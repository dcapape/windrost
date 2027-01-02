//! The last blocks that have been read, already checked and decompressed.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// How much is kept, in bytes.
const MOST: usize = 8 << 20;

#[derive(Default)]
pub struct Cache<K> {
    /// Each one with when it was last used.
    blocks: BTreeMap<K, (u64, Arc<Vec<u8>>)>,
    /// From when they were used to which one they are.
    order: BTreeMap<u64, K>,
    now: u64,
    size: usize,
}

impl<K: Ord + Copy> Cache<K> {
    pub fn new() -> Self {
        Self {
            blocks: BTreeMap::new(),
            order: BTreeMap::new(),
            now: 0,
            size: 0,
        }
    }

    pub fn get(&mut self, key: K) -> Option<Arc<Vec<u8>>> {
        let (used, block) = self.blocks.get_mut(&key)?;
        self.now += 1;
        self.order.remove(used);
        self.order.insert(self.now, key);
        *used = self.now;
        Some(block.clone())
    }

    pub fn put(&mut self, key: K, block: Vec<u8>) -> Arc<Vec<u8>> {
        let block = Arc::new(block);
        self.now += 1;
        self.size += block.len();
        self.order.insert(self.now, key);
        if let Some((used, old)) = self.blocks.insert(key, (self.now, block.clone())) {
            self.size -= old.len();
            self.order.remove(&used);
        }
        // The one that has just come stays, whatever its size.
        while self.size > MOST && self.order.len() > 1 {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some((_, old)) = self.blocks.remove(&oldest) {
                self.size -= old.len();
            }
        }
        block
    }
}
