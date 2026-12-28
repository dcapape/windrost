//! The RTF format: reading it and writing it.

pub mod read;
pub mod write;

/// Whether some data are RTF.
pub fn is_rtf(data: &[u8]) -> bool {
    data.trim_ascii_start().starts_with(b"{\\rtf")
}
