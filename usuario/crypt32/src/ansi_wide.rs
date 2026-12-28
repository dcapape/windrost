//! Comparing the wide texts of programs with the names used here.

/// Case-insensitive, which only matters for the ordinary letters.
pub fn same(text: &[u16], name: &str) -> bool {
    let lower = |c: u16| match c {
        0x41..=0x5A => c + 0x20,
        _ => c,
    };
    let text = text.iter().map(|&c| lower(c));
    text.eq(name.encode_utf16().map(lower))
}
