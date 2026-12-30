//! The firmware of the adapters: files of their manufacturers, which are on the disk or, on a computer
//! where there is no disk that is understood, in the image it has booted from.

use crate::{fs, limine};
use alloc::vec::Vec;

/// `None` if it is not there or is broken.
pub fn read(maker: &str, name: &str) -> Option<Vec<u8>> {
    let path = ::firmware::path(maker, name);
    if let Some(data) = fs::read_file(&path)
        .ok()
        .and_then(|file| ::firmware::open(&file))
    {
        return Some(data);
    }
    // With a disk, what was in the image is no longer in memory.
    if fs::is_ready() {
        return None;
    }
    let (_, file) = limine::modules().find(|(destination, _)| *destination == path)?;
    ::firmware::open(file)
}
