//! TKIP, for the cards that leave it to the computer: some networks still use it for what they send to
//! everyone. Here it is only taken away, never put.
//!
//! It is written from the standard, IEEE 802.11, which also has what `tests/tkip.rs` checks it with.

use crate::air::header;
use alloc::vec::Vec;

/// What it adds before what is encrypted: the number of the frame, and which key it goes with.
pub const START: usize = 8;
const SIGNATURE: usize = 8;
const CHECK: usize = 4;

/// Takes away the encryption of a frame of the network that has come as it was in the air, and returns
/// the number that it had. `None` if it is not right, and then the frame is worth nothing.
pub fn open(key: &[u8; 16], signing: &[u8; 8], frame: &mut Vec<u8>) -> Option<u64> {
    let header = header(frame)?;
    if frame.len() < header + START + SIGNATURE + CHECK {
        return None;
    }
    let start: Vec<u8> = frame.drain(header..header + START).collect();
    let low = u16::from_be_bytes([start[0], start[2]]);
    let high = u32::from_le_bytes([start[4], start[5], start[6], start[7]]);
    let from = frame[10..16].try_into().expect("it has six");
    let (about, body) = frame.split_at_mut(header);
    decrypt(&mix(key, from, high, low), body);

    let (whole, check) = body.split_last_chunk::<CHECK>()?;
    if check_of(whole) != u32::from_le_bytes(*check) {
        return None;
    }
    let (data, signature) = whole.split_last_chunk::<SIGNATURE>()?;
    let priority = if header > 24 { about[24] & 0xF } else { 0 };
    // For whom, from whom and with which priority, which could be changed without touching the rest.
    let mut signed = Vec::with_capacity(16 + data.len());
    signed.extend(&about[4..10]);
    signed.extend(&about[16..22]);
    signed.extend([priority, 0, 0, 0]);
    signed.extend(data);
    let own = sign(signing, &signed);
    // It takes the same time whichever byte is wrong.
    let differs = own.iter().zip(signature).fold(0, |all, (a, b)| all | a ^ b);
    if differs != 0 {
        return None;
    }
    frame.truncate(frame.len() - SIGNATURE - CHECK);
    Some(u64::from(high) << 16 | u64::from(low))
}

/// The key of a frame, from that of the network, from who sends it and from its number.
pub fn mix(key: &[u8; 16], from: [u8; 6], high: u32, low: u16) -> [u8; 16] {
    let of = |at: usize| u16::from_le_bytes([key[at], key[at + 1]]);
    let [a, b, c, d, e, f] = from;
    let mut one = [
        high as u16,
        (high >> 16) as u16,
        u16::from_le_bytes([a, b]),
        u16::from_le_bytes([c, d]),
        u16::from_le_bytes([e, f]),
    ];
    for turn in 0..8 {
        for at in 0..5 {
            let key = of(at % 4 * 4 + 2 * (turn & 1));
            one[at] = one[at].wrapping_add(change(one[(at + 4) % 5] ^ key));
        }
        one[4] = one[4].wrapping_add(turn as u16);
    }

    let [a, b, c, d, e] = one;
    let mut two = [a, b, c, d, e, e.wrapping_add(low)];
    for at in 0..6 {
        two[at] = two[at].wrapping_add(change(two[(at + 5) % 6] ^ of(at * 2)));
    }
    for at in 0..6 {
        let key = if at < 2 { of(12 + at * 2) } else { 0 };
        two[at] = two[at].wrapping_add((two[(at + 5) % 6] ^ key).rotate_right(1));
    }
    let [first, second] = low.to_be_bytes();
    let last = (two[5] ^ of(0)) >> 1;
    let mut all = [0; 16];
    // The second one avoids the keys that are known to be weak.
    all[..4].copy_from_slice(&[first, (first | 0x20) & 0x7F, second, last as u8]);
    for (own, part) in all[4..].as_chunks_mut::<2>().0.iter_mut().zip(two) {
        own.copy_from_slice(&part.to_le_bytes());
    }
    all
}

/// Mixes the bits of a number with the table of AES.
fn change(number: u16) -> u16 {
    let of = |byte: u8| {
        let one = TABLE[usize::from(byte)];
        let two = double(one);
        u16::from_be_bytes([two, two ^ one])
    };
    let [low, high] = number.to_le_bytes();
    of(low) ^ of(high).swap_bytes()
}

pub(crate) static TABLE: [u8; 256] = table();

pub(crate) const fn double(byte: u8) -> u8 {
    byte << 1 ^ if byte & 0x80 != 0 { 0x1B } else { 0 }
}

/// The table of AES: the inverse of each number, with its bits mixed.
const fn table() -> [u8; 256] {
    let mut table = [0; 256];
    table[0] = 0x63;
    let (mut one, mut inverse) = (1_u8, 1_u8);
    loop {
        // One goes on by three, and the other one goes back by the same.
        one ^= double(one);
        inverse ^= inverse << 1;
        inverse ^= inverse << 2;
        inverse ^= inverse << 4;
        if inverse & 0x80 != 0 {
            inverse ^= 0x09;
        }
        let turned = inverse
            ^ inverse.rotate_left(1)
            ^ inverse.rotate_left(2)
            ^ inverse.rotate_left(3)
            ^ inverse.rotate_left(4);
        table[one as usize] = turned ^ 0x63;
        if one == 1 {
            return table;
        }
    }
}

/// RC4, which is the same in both directions.
fn decrypt(key: &[u8; 16], data: &mut [u8]) {
    let mut all: [u8; 256] = core::array::from_fn(|at| at as u8);
    let mut other = 0_u8;
    for at in 0..256 {
        other = other.wrapping_add(all[at]).wrapping_add(key[at % 16]);
        all.swap(at, other.into());
    }
    let (mut at, mut other) = (0_u8, 0_u8);
    for byte in data {
        at = at.wrapping_add(1);
        other = other.wrapping_add(all[usize::from(at)]);
        all.swap(at.into(), other.into());
        let which = all[usize::from(at)].wrapping_add(all[usize::from(other)]);
        *byte ^= all[usize::from(which)];
    }
}

/// The usual CRC of 32 bits.
fn check_of(data: &[u8]) -> u32 {
    let mut check = !0_u32;
    for &byte in data {
        check ^= u32::from(byte);
        for _ in 0..8 {
            check = check >> 1 ^ if check & 1 != 0 { 0xEDB8_8320 } else { 0 };
        }
    }
    !check
}

/// The signature that the standard calls Michael.
pub fn sign(key: &[u8; 8], data: &[u8]) -> [u8; 8] {
    let word = |bytes: &[u8]| {
        let mut four = [0; 4];
        four[..bytes.len()].copy_from_slice(bytes);
        u32::from_le_bytes(four)
    };
    let (mut left, mut right) = (word(&key[..4]), word(&key[4..]));
    let mut add = |one: u32| {
        left ^= one;
        right ^= left.rotate_left(17);
        left = left.wrapping_add(right);
        right ^= (left & 0x00FF_00FF) << 8 | left >> 8 & 0x00FF_00FF;
        left = left.wrapping_add(right);
        right ^= left.rotate_left(3);
        left = left.wrapping_add(right);
        right ^= left.rotate_right(2);
        left = left.wrapping_add(right);
    };
    let (whole, rest) = data.as_chunks::<4>();
    for four in whole {
        add(u32::from_le_bytes(*four));
    }
    // What is left over ends with a mark, and there is always one more without anything.
    add(word(rest) | 0x5A << (rest.len() * 8));
    add(0);
    let mut signature = [0; 8];
    signature[..4].copy_from_slice(&left.to_le_bytes());
    signature[4..].copy_from_slice(&right.to_le_bytes());
    signature
}
