//! What a network does with TKIP, which here is only done to check that it can be opened.

use wifi_card::tkip::{mix, sign};

/// A frame as it goes in the air, which here is only done to check that it can be opened.
pub fn encrypted(
    key: &[u8; 16],
    signing: &[u8; 8],
    frame: &[u8],
    header: usize,
    number: u64,
    which: u8,
) -> Vec<u8> {
    let (high, low) = ((number >> 16) as u32, number as u16);
    let [first, second] = low.to_be_bytes();
    let mut whole = Vec::from(&frame[header..]);
    let priority = if header > 24 { frame[24] & 0xF } else { 0 };
    let about = [&frame[4..10], &frame[16..22], &[priority, 0, 0, 0]].concat();
    let signature = sign(signing, &[&about[..], &whole].concat());
    whole.extend(signature);
    let check = whole.iter().fold(!0_u32, |check, &byte| {
        (0..8).fold(check ^ u32::from(byte), |one, _| {
            one >> 1 ^ if one & 1 != 0 { 0xEDB8_8320 } else { 0 }
        })
    });
    whole.extend((!check).to_le_bytes());
    let seed = mix(key, frame[10..16].try_into().unwrap(), high, low);
    let mut all: Vec<u8> = (0..=255).collect();
    let mut other = 0;
    for at in 0..256 {
        other = (other + usize::from(all[at]) + usize::from(seed[at % 16])) % 256;
        all.swap(at, other);
    }
    let mut other = 0;
    for (at, byte) in whole.iter_mut().enumerate() {
        let at = (at + 1) % 256;
        other = (other + usize::from(all[at])) % 256;
        all.swap(at, other);
        *byte ^= all[(usize::from(all[at]) + usize::from(all[other])) % 256];
    }
    let start = [first, (first | 0x20) & 0x7F, second, 0x20 | which << 6];
    [&frame[..header], &start, &high.to_le_bytes(), &whole].concat()
}
