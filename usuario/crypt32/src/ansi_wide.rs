//! Comparar los textos anchos de los programas con los nombres de aquí.

/// Sin distinguir mayúsculas, que solo cuentan en las letras de siempre.
pub fn same(text: &[u16], name: &str) -> bool {
    let lower = |c: u16| match c {
        0x41..=0x5A => c + 0x20,
        _ => c,
    };
    let text = text.iter().map(|&c| lower(c));
    text.eq(name.encode_utf16().map(lower))
}
