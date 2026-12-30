//! The two ways of keeping an image without a file (`CF_DIB` and `CF_DIBV5`), each made from the
//! other one, as Windows does.

use alloc::vec::Vec;

/// The headers: `BITMAPINFOHEADER` and `BITMAPV5HEADER`, which starts in the same way.
const SHORT: usize = 40;
const LONG: usize = 124;
const COMPRESSION: usize = 16;
/// The colors are given by masks. In the short one they go after the header.
const MASKED: u32 = 3;
const MASKS: usize = 3 * 4;

fn number(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at + 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// With the short header, from one that has a longer one.
pub fn shortened(data: &[u8]) -> Option<Vec<u8>> {
    let size = number(data, 0)? as usize;
    if size == SHORT {
        return Some(data.to_vec());
    }
    let mut short = data.get(..SHORT)?.to_vec();
    short[..4].copy_from_slice(&(SHORT as u32).to_le_bytes());
    if size < SHORT + MASKS {
        return None;
    }
    if number(data, COMPRESSION)? == MASKED {
        short.extend(data.get(SHORT..SHORT + MASKS)?);
    }
    short.extend(data.get(size..)?);
    Some(short)
}

/// With the long header, from one that has the short one.
pub fn lengthened(data: &[u8]) -> Option<Vec<u8>> {
    const COLORS: usize = 56;
    const INTENT: usize = 108;
    /// `LCS_sRGB` and `LCS_GM_IMAGES`: the usual colors.
    const USUAL: u32 = 0x7352_4742;
    const IMAGES: u32 = 4;
    if number(data, 0)? as usize != SHORT {
        return None;
    }
    let mut long = data.get(..SHORT)?.to_vec();
    long.resize(LONG, 0);
    long[..4].copy_from_slice(&(LONG as u32).to_le_bytes());
    let mut rest = SHORT;
    if number(data, COMPRESSION)? == MASKED {
        rest += MASKS;
        long[SHORT..rest].copy_from_slice(data.get(SHORT..rest)?);
    }
    long[COLORS..COLORS + 4].copy_from_slice(&USUAL.to_le_bytes());
    long[INTENT..INTENT + 4].copy_from_slice(&IMAGES.to_le_bytes());
    long.extend(data.get(rest..)?);
    Some(long)
}
