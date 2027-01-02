//! Numbers inside what is read. What falls outside is zero: whoever needs to know looks at the length.

pub fn u16_at(data: &[u8], at: usize) -> u16 {
    take(data, at).map_or(0, u16::from_le_bytes)
}

pub fn u32_at(data: &[u8], at: usize) -> u32 {
    take(data, at).map_or(0, u32::from_le_bytes)
}

pub fn u64_at(data: &[u8], at: usize) -> u64 {
    take(data, at).map_or(0, u64::from_le_bytes)
}

fn take<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..)?.first_chunk().copied()
}
