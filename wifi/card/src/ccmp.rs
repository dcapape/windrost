//! CCMP, for the cards that leave to the computer the few messages that go encrypted and are not data,
//! such as those with which the network asks whether this computer is still there.
//!
//! It is written from the standards: IEEE 802.11, for what goes in each frame, and NIST SP 800-38C and
//! FIPS 197, for the encryption. `tests/ccmp.rs` checks it with the example of the first one.

use crate::air::header;
use crate::tkip::{TABLE, double};
use alloc::vec::Vec;
use wifi::frame::flag;

/// What it adds before what is encrypted: the number of the frame, and which key it goes with.
pub const START: usize = 8;
/// And after it, with what it is known that nobody has changed it.
pub const SIGNATURE: usize = 8;

type Block = [u8; 16];

/// What goes before what is encrypted.
pub fn start(key: u8, number: u64) -> [u8; START] {
    const IS_LONG: u8 = 1 << 5;
    let [a, b, c, d, e, f, ..] = number.to_le_bytes();
    [a, b, 0, IS_LONG | key << 6, c, d, e, f]
}

/// The number that a frame says that it has.
pub fn number(start: [u8; START]) -> u64 {
    let [a, b, _, _, c, d, e, f] = start;
    u64::from_le_bytes([a, b, c, d, e, f, 0, 0])
}

/// Encrypts a frame, which says that it is so.
pub fn close(key: &Block, number: u64, frame: &mut Vec<u8>) -> Option<()> {
    let size = header(frame)?;
    frame.get(size..)?;
    frame[1] |= flag::PROTECTED;
    let cipher = Cipher::new(key, number, &frame[..size]);
    let signature = cipher.sign(&frame[size..]);
    cipher.change(&mut frame[size..]);
    frame.splice(size..size, start(0, number));
    frame.extend(signature);
    Some(())
}

/// Takes away the encryption of a frame that has come as it was in the air, and returns the number that
/// it had. `None` if it is not right, and then the frame is worth nothing.
pub fn open(key: &Block, frame: &mut Vec<u8>) -> Option<u64> {
    let size = header(frame)?;
    if frame.len() < size + START + SIGNATURE {
        return None;
    }
    let start = *frame[size..].first_chunk()?;
    frame.drain(size..size + START);
    let theirs: [u8; SIGNATURE] = *frame.last_chunk()?;
    frame.truncate(frame.len() - SIGNATURE);
    let number = number(start);
    let cipher = Cipher::new(key, number, &frame[..size]);
    cipher.change(&mut frame[size..]);
    let own = cipher.sign(&frame[size..]);
    // It takes the same time whichever byte is wrong.
    let differs = own.iter().zip(theirs).fold(0, |all, (a, b)| all | a ^ b);
    (differs == 0).then_some(number)
}

/// What encrypts a single frame.
struct Cipher {
    keys: [Block; 11],
    /// The number, who sends it, and which kind it is.
    once: [u8; 13],
    /// What is not encrypted but cannot be changed either.
    about: Vec<u8>,
}

impl Cipher {
    fn new(key: &Block, number: u64, header: &[u8]) -> Self {
        const IS_DATA: u8 = 0x08;
        const IS_MANAGEMENT: u8 = 1 << 4;
        const CHANGES: u8 = flag::AGAIN | 1 << 4 | 1 << 5;
        let is_data = header[0] & 0x0C == IS_DATA;
        let has_priority = is_data && header[0] & 0x80 != 0;
        let priority = if has_priority { header[24] & 0xF } else { 0 };
        let mut once = [0; 13];
        once[0] = if is_data { priority } else { IS_MANAGEMENT };
        once[1..7].copy_from_slice(&header[10..16]);
        once[7..].copy_from_slice(&number.to_be_bytes()[2..]);

        // Of the kind and of the count, only what does not change if it is sent again.
        let mut about = Vec::with_capacity(header.len());
        let kind = if is_data { header[0] & 0x8F } else { header[0] };
        about.extend([kind, header[1] & !CHANGES | flag::PROTECTED]);
        about.extend(&header[4..22]);
        about.extend([header[22] & 0xF, 0]);
        if has_priority {
            about.extend([priority, 0]);
        }
        Self {
            keys: spread(key),
            once,
            about,
        }
    }

    fn block(&self, first: u8, last: usize) -> Block {
        let mut block = [0; 16];
        block[0] = first;
        block[1..14].copy_from_slice(&self.once);
        block[14..].copy_from_slice(&(last as u16).to_be_bytes());
        block
    }

    /// Encrypts, or the other way round.
    fn change(&self, data: &mut [u8]) {
        const COUNTS: u8 = 1;
        for (at, piece) in data.chunks_mut(16).enumerate() {
            let own = encrypt(&self.keys, self.block(COUNTS, at + 1));
            piece
                .iter_mut()
                .zip(own)
                .for_each(|(byte, own)| *byte ^= own);
        }
    }

    fn sign(&self, data: &[u8]) -> [u8; SIGNATURE] {
        /// It has something that is not encrypted, a signature of 8 and a length of 2.
        const HOW: u8 = 0x59;
        let mut sum = encrypt(&self.keys, self.block(HOW, data.len()));
        let mut about = Vec::from((self.about.len() as u16).to_be_bytes());
        about.extend(&self.about);
        for piece in about.chunks(16).chain(data.chunks(16)) {
            sum.iter_mut()
                .zip(piece)
                .for_each(|(sum, byte)| *sum ^= byte);
            sum = encrypt(&self.keys, sum);
        }
        let own = encrypt(&self.keys, self.block(1, 0));
        core::array::from_fn(|at| sum[at] ^ own[at])
    }
}

/// The key of each round of AES.
fn spread(key: &Block) -> [Block; 11] {
    let mut keys = [*key; 11];
    let mut constant = 1;
    for round in 1..keys.len() {
        let before = keys[round - 1];
        let mut last = [before[13], before[14], before[15], before[12]].map(change);
        last[0] ^= constant;
        constant = double(constant);
        for at in 0..16 {
            last[at % 4] ^= before[at];
            keys[round][at] = last[at % 4];
        }
    }
    keys
}

fn change(byte: u8) -> u8 {
    TABLE[usize::from(byte)]
}

fn encrypt(keys: &[Block; 11], mut block: Block) -> Block {
    let add = |block: &mut Block, key: &Block| {
        block
            .iter_mut()
            .zip(key)
            .for_each(|(byte, key)| *byte ^= key);
    };
    add(&mut block, &keys[0]);
    for (round, key) in keys.iter().enumerate().skip(1) {
        // Each row moves one more than the previous one.
        block = core::array::from_fn(|at| change(block[(at + at % 4 * 4) % 16]));
        if round < 10 {
            for column in block.as_chunks_mut::<4>().0 {
                let all = column.iter().fold(0, |all, byte| all ^ byte);
                let old = *column;
                *column =
                    core::array::from_fn(|at| old[at] ^ all ^ double(old[at] ^ old[(at + 1) % 4]));
            }
        }
        add(&mut block, key);
    }
    block
}
