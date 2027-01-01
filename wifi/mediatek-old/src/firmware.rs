//! The files: what corrects the program that the chip has inside, and the program that goes on top.

/// The files that any of the MT76x2 needs, by their names in `linux-firmware`. There are others there
/// for USB, with an `u`, but Linux does not use them.
pub const NAMES: [&str; 2] = ["mt7662_rom_patch.bin", "mt7662.bin"];

/// The program, with its two parts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Program<'a> {
    pub code: &'a [u8],
    pub data: &'a [u8],
    /// The crystal of this card is of the other kind, and the program has to be told.
    pub has_other_crystal: bool,
}

/// What is done first in those with a single antenna, which goes apart from the rest of the code.
pub(crate) const FIRST: usize = 64;

/// The program of those with a single antenna is called in another way in each one.
pub(crate) const USB_SINGLE: [&str; 1] = ["mt7610u.bin"];
pub(crate) const PCI_SINGLE: [&str; 1] = ["mt7610e.bin"];
/// And that of those that share the chip with Bluetooth.
pub(crate) const SHARED_SINGLE: [&str; 1] = ["mt7650e.bin"];

/// Where each part goes has room for this much.
const MOST_CODE: usize = 0x1_0000;
const MOST_DATA: usize = 0xC000;
const MOST_PATCH: usize = 0x1_0000;

/// `None` if the file is not right.
pub(crate) fn patch(file: &[u8]) -> Option<&[u8]> {
    /// When it was made, and for what.
    const HEADER: usize = 30;
    let patch = file.get(HEADER..)?;
    let begins = file.first_chunk::<4>()?;
    // It is the date, in letters.
    let is_right = begins.iter().all(u8::is_ascii_digit);
    let is_whole = !patch.is_empty() && patch.len().is_multiple_of(4);
    (is_right && is_whole && patch.len() <= MOST_PATCH).then_some(patch)
}

/// `None` if the file is not right.
pub(crate) fn program(file: &[u8]) -> Option<Program<'_>> {
    parts(file, MOST_CODE)
}

/// The same for those with a single antenna, which have more room.
pub(crate) fn single(file: &[u8]) -> Option<Program<'_>> {
    const MOST: usize = 0x5_4000 - FIRST;
    parts(file, MOST).filter(|program| program.code.len() > FIRST)
}

fn parts(file: &[u8], most_code: usize) -> Option<Program<'_>> {
    const HEADER: usize = 32;
    let word = |at: usize| Some(u32::from_le_bytes(*file.get(at..)?.first_chunk()?) as usize);
    let (code, data) = (word(0)?, word(4)?);
    let is_right = |size: usize, most: usize| size != 0 && size.is_multiple_of(4) && size <= most;
    if !is_right(code, most_code) || !is_right(data, MOST_DATA) {
        return None;
    }
    if file.len() != HEADER + code + data {
        return None;
    }
    let (code, data) = file[HEADER..].split_at(code);
    Some(Program {
        code,
        data,
        has_other_crystal: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn what_is_not_right_is_not_believed() {
        let mut file = vec![0; 32 + 8 + 4];
        (file[0], file[4]) = (8, 4);
        file[32] = 7;
        let program = program(&file).unwrap();
        assert_eq!((program.code.len(), program.data.len()), (8, 4));
        assert_eq!(program.code[0], 7);
        for size in 0..file.len() {
            assert!(super::program(&file[..size]).is_none());
        }
        for at in 0..8 {
            let mut other = file.clone();
            other[at] ^= 0xFF;
            assert!(super::program(&other).is_none());
        }

        let file = [&b"20140408060640a\n"[..], &[0; 14], &[1, 2, 3, 4]].concat();
        assert_eq!(patch(&file), Some(&[1, 2, 3, 4][..]));
        assert_eq!(patch(&file[..30]), None);
        assert_eq!(patch(&[0; 40]), None);
    }
}
