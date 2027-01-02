//! LZ4 blocks.

use super::Output;
use alloc::vec::Vec;

/// The rest of a count that did not fit in its four bits.
fn more(data: &mut &[u8], count: usize) -> Option<usize> {
    let mut total = count;
    if count == 15 {
        loop {
            let (&byte, rest) = data.split_first()?;
            *data = rest;
            total += usize::from(byte);
            if byte != u8::MAX {
                break;
            }
        }
    }
    Some(total)
}

pub fn lz4(mut data: &[u8], most: usize) -> Option<Vec<u8>> {
    const SHORTEST: usize = 4;
    let mut out = Output::new(most)?;
    while !out.is_full()
        && let Some((&token, rest)) = data.split_first()
    {
        data = rest;
        let count = more(&mut data, usize::from(token >> 4))?;
        let (bytes, rest) = data.split_at_checked(count)?;
        out.extend(bytes);
        data = rest;
        // The last one has nothing to repeat.
        if data.is_empty() {
            break;
        }
        let (distance, rest) = data.split_first_chunk()?;
        data = rest;
        let count = more(&mut data, usize::from(token & 15))? + SHORTEST;
        out.repeat(u16::from_le_bytes(*distance).into(), count)?;
    }
    Some(out.data)
}
