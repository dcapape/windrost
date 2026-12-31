//! The shortcuts of the Start menu. They are also written by `xtask`, for the programs that come
//! with windrost.

use alloc::vec::Vec;

/// Those of every user.
pub const START_MENU: &str = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs";

/// A shortcut to a program, as described by Microsoft in [MS-SHLLINK]. The path can only have ASCII
/// characters.
pub fn create(program: &str) -> Vec<u8> {
    /// The size of the header, and `CLSID_ShellLink`.
    const START: [u8; 20] = [
        0x4C, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
    ];
    const HEADER: usize = 0x4C;
    /// It has a place on a disk, and its texts are in Unicode.
    const FLAGS: u32 = 2 | 0x80;
    const SHOW_NORMAL: u32 = 1;
    const SHOW_AT: usize = 0x3C;
    /// The disk: its size, that it is a fixed one, its number and where its name is, which is empty.
    const DRIVE: [u32; 4] = [0x11, 3, 0, 0x10];
    const SIZES: u32 = 0x1C;
    const LOCAL: u32 = 1;
    let mut link = Vec::from(START);
    link.extend(FLAGS.to_le_bytes());
    link.resize(HEADER, 0);
    link[SHOW_AT..SHOW_AT + 4].copy_from_slice(&SHOW_NORMAL.to_le_bytes());
    let path = SIZES + DRIVE[0];
    let suffix = path + program.len() as u32 + 1;
    let place = [suffix + 1, SIZES, LOCAL, SIZES, path, 0, suffix];
    let numbers = place.iter().chain(&DRIVE);
    link.extend(numbers.flat_map(|number| number.to_le_bytes()));
    link.push(0);
    link.extend(program.as_bytes());
    // The end of the path, the suffix, which is empty, and that nothing else follows.
    link.extend([0; 2 + 4]);
    link
}

/// The program of a shortcut made here.
#[allow(dead_code)]
pub fn program(link: &[u8]) -> Option<&str> {
    let text = link.strip_suffix(&[0; 6])?;
    let start = text.iter().rposition(|&c| c == 0)? + 1;
    core::str::from_utf8(&text[start..]).ok()
}
