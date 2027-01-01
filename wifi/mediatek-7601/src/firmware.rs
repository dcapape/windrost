//! The file with the program of the chip.

/// Its name in `linux-firmware`.
pub const NAME: &str = "mt7601u.bin";

/// How much there is of the first part, which is given apart from the rest.
pub(crate) const FIRST: usize = 64;

/// The program, with its two parts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Program<'a> {
    pub first: &'a [u8; FIRST],
    pub rest: &'a [u8],
}

/// `None` if the file is not right.
pub(crate) fn program(file: &[u8]) -> Option<Program<'_>> {
    const HEADER: usize = 32;
    const MOST: usize = 0x1_0000;
    let word = |at: usize| Some(u32::from_le_bytes(*file.get(at..)?.first_chunk()?) as usize);
    let (code, data) = (word(0)?, word(4)?);
    // Those of its relatives also have data, which this one does not have where to put.
    if data != 0 || code <= FIRST || code > MOST || !code.is_multiple_of(4) {
        return None;
    }
    if file.len() != HEADER + code {
        return None;
    }
    let (first, rest) = file.get(HEADER..)?.split_first_chunk()?;
    Some(Program { first, rest })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn what_is_not_right_is_not_believed() {
        let mut file = vec![0; 32 + 72];
        (file[0], file[32], file[96]) = (72, 7, 8);
        let program = program(&file).unwrap();
        assert_eq!((program.first[0], program.rest.len()), (7, 8));
        assert_eq!(program.rest[0], 8);
        for size in 0..file.len() {
            assert!(super::program(&file[..size]).is_none());
        }
        for at in 0..8 {
            let mut other = file.clone();
            other[at] ^= 0xFF;
            assert!(super::program(&other).is_none());
        }
        // Only the first part.
        let mut file = vec![0; 32 + 64];
        file[0] = 64;
        assert!(super::program(&file).is_none());
    }
}
