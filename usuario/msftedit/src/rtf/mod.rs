//! El formato RTF: leerlo y escribirlo.

pub mod read;
pub mod write;

/// Si unos datos son RTF.
pub fn is_rtf(data: &[u8]) -> bool {
    data.trim_ascii_start().starts_with(b"{\\rtf")
}
