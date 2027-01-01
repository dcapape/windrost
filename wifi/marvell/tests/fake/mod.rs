//! A made-up card, written from the description of the real ones: what its program does, the two ways to it
//! and a whole network around.
#![allow(dead_code)]

pub mod board;
pub mod program;
pub mod stick;
pub mod world;

pub fn dice(seed: u32, size: usize) -> Vec<u8> {
    let mut dice = Dice(seed);
    (0..size).map(|_| dice.next() as u8).collect()
}

pub struct Dice(pub u32);

impl Dice {
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 >> 3
    }
}

pub fn sum_of(data: &[u8]) -> [u8; 4] {
    let mut sum = 0u32;
    for byte in data {
        sum ^= u32::from(*byte) << 24;
        for _ in 0..8 {
            sum = sum << 1 ^ if sum & 1 << 31 != 0 { 0x04C1_1DB7 } else { 0 };
        }
    }
    sum.to_be_bytes()
}

/// A block of a file, with its sums. The one of kind 7 says that it has three bytes and has none.
pub fn block(kind: u32, size: usize) -> Vec<u8> {
    let says = if kind == 7 { 3 } else { size as u32 };
    let mut all = [kind, 0x1000, says].map(u32::to_le_bytes).concat();
    all.extend(sum_of(&all));
    if size > 0 {
        let data = dice(size as u32 | 1, size - 4);
        all.extend(&data);
        all.extend(sum_of(&data));
    }
    all
}

/// A file that is not one, with the blocks that the real ones of each kind have.
pub fn made_up(has_bluetooth: bool, is_joined: bool) -> Vec<u8> {
    let mut all = Vec::new();
    if is_joined {
        all.extend(block(5, 12));
    }
    if has_bluetooth {
        all.extend(block(7, 0));
        all.extend([block(1, 2048), block(1, 492), block(6, 0)].concat());
    }
    for size in [512, 8, 492, 1004, 512, 300] {
        all.extend(block(1, size));
    }
    all.extend(block(4, 0));
    all
}
