//! The identifiers of the disks, of the partitions and of what each partition is for.

use core::fmt;

/// As it is in the disk: the first three numbers go with their lowest byte first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash)]
pub struct Guid(pub [u8; 16]);

/// Where each byte of the text is in the disk.
const ORDER: [usize; 16] = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];

impl Guid {
    /// That of an entry without a partition.
    pub const NONE: Self = Self([0; 16]);
    /// The partition that the firmware starts from.
    pub const EFI: Self = Self::of("c12a7328-f81f-11d2-ba4b-00a0c93ec93b");
    /// Files of Windows, or of anyone with one of its formats: it does not say which.
    pub const BASIC_DATA: Self = Self::of("ebd0a0a2-b9e5-4433-87c0-68b6b72699c7");
    /// What Windows sets aside, without files.
    pub const RESERVED: Self = Self::of("e3c9e316-0b5c-4db8-817d-f92df00215ae");
    /// The one to repair Windows.
    pub const RECOVERY: Self = Self::of("de94bba4-06d1-4d40-a16a-bfd50179d6ac");
    pub const LINUX: Self = Self::of("0fc63daf-8483-4772-8e79-3d69d8477de4");

    const fn of(text: &str) -> Self {
        match Self::parse(text) {
            Some(guid) => guid,
            None => panic!("not a GUID"),
        }
    }

    /// From random bytes, a GUID that nobody else has.
    pub const fn random(mut bytes: [u8; 16]) -> Self {
        bytes[7] = bytes[7] & 0x0F | 0x40;
        bytes[8] = bytes[8] & 0x3F | 0x80;
        Self(bytes)
    }

    /// From `01234567-89ab-cdef-0123-456789abcdef`, without braces.
    pub const fn parse(text: &str) -> Option<Self> {
        let text = text.as_bytes();
        if text.len() != 36 {
            return None;
        }
        let mut bytes = [0; 16];
        let (mut at, mut next) = (0, 0);
        while at < text.len() {
            if matches!(at, 8 | 13 | 18 | 23) {
                if text[at] != b'-' {
                    return None;
                }
                at += 1;
                continue;
            }
            let (Some(high), Some(low)) = (digit(text[at]), digit(text[at + 1])) else {
                return None;
            };
            bytes[ORDER[next]] = high << 4 | low;
            next += 1;
            at += 2;
        }
        Some(Self(bytes))
    }
}

const fn digit(letter: u8) -> Option<u8> {
    match letter {
        b'0'..=b'9' => Some(letter - b'0'),
        b'a'..=b'f' => Some(letter - b'a' + 10),
        b'A'..=b'F' => Some(letter - b'A' + 10),
        _ => None,
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (at, place) in ORDER.into_iter().enumerate() {
            if matches!(at, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{:02x}", self.0[place])?;
        }
        Ok(())
    }
}
