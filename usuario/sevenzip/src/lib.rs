//! 7z archives: the reader of `gestor.exe` and `tar.exe`, also with a password, and the writer of
//! `tar.exe`, without one.

#![no_std]

extern crate alloc;

mod read;
mod secret;
mod write;

pub use read::{Archive, Content, Entry, open};
pub use write::{About, Writer};

use alloc::vec::Vec;

pub const SIGNATURE: &[u8] = b"7z\xBC\xAF\x27\x1C";
/// The size of the start, which says where the index is.
pub const START: usize = 32;

// The markers of the index.
const END: usize = 0;
const HEADER: usize = 1;
const STREAMS: usize = 4;
const FILES: usize = 5;
const PACKED: usize = 6;
const BLOCKS: usize = 7;
const CONTENTS: usize = 8;
const SIZES: usize = 9;
const CHECKSUMS: usize = 10;
const BLOCK: usize = 11;
const BLOCK_SIZES: usize = 12;
const COUNTS: usize = 13;
const EMPTY: usize = 14;
const EMPTY_FILES: usize = 15;
const NAMES: usize = 17;
const TIMES: usize = 20;
const ATTRIBUTES: usize = 21;
const COMPRESSED_HEADER: usize = 23;

/// The compression of what is written.
const LZMA2: u8 = 0x21;

/// Each program says it in its language.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    NotSevenZip,
    Damaged,
    /// The end is missing.
    Cut,
    /// It uses a compression, or an encryption, that is not here.
    Unsupported,
    /// It is encrypted, and no password has been given.
    NeedsPassword,
    /// Or the encrypted data is damaged: there is no way to tell.
    WrongPassword,
    /// The contents of a file are not what they should be.
    Checksum,
    NoMemory,
}

pub type Result<T = ()> = core::result::Result<T, Error>;

impl From<compcol::Error> for Error {
    fn from(error: compcol::Error) -> Self {
        match error {
            compcol::Error::Unsupported => Self::Unsupported,
            _ => Self::Damaged,
        }
    }
}

fn reserve(size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size).map_err(|_| Error::NoMemory)?;
    Ok(data)
}

/// It starts with `!0`, and the result is the opposite of the last one.
fn crc32(sum: u32, data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = index as u32;
            let mut bit = 0;
            while bit < 8 {
                value = value >> 1 ^ if value & 1 != 0 { 0xEDB8_8320 } else { 0 };
                bit += 1;
            }
            table[index] = value;
            index += 1;
        }
        table
    };
    data.iter().fold(sum, |sum, &byte| {
        TABLE[(sum as u8 ^ byte) as usize] ^ sum >> 8
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn written(files: &[(&str, bool, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        let mut writer = Writer::new();
        for &(name, is_folder, data) in files {
            let mut target = |bytes: &[u8]| -> Result {
                body.extend_from_slice(bytes);
                Ok(())
            };
            let about = About {
                time: Some(0x01DC_0000_0000_0000),
                attributes: 0x20,
            };
            writer.start(name, is_folder, about);
            for piece in data.chunks(7) {
                writer.write(piece, &mut target).unwrap();
            }
        }
        let mut end = Vec::new();
        let start = writer.finish(&mut |bytes: &[u8]| -> Result {
            end.extend_from_slice(bytes);
            Ok(())
        });
        [&start.unwrap()[..], &body, &end].concat()
    }

    fn contents(data: &[u8], wanted: &[&str]) -> Vec<(alloc::string::String, Vec<u8>)> {
        let mut found = Vec::new();
        let archive = open(data, None).unwrap();
        let visit = |entry: &Entry, content: &mut Content| -> Result {
            if !wanted.contains(&entry.name.as_str()) {
                return Ok(());
            }
            let mut all = Vec::new();
            let mut piece = [0; 5];
            loop {
                match content.read(&mut piece)? {
                    0 => break,
                    size => all.extend_from_slice(&piece[..size]),
                }
            }
            found.push((entry.name.clone(), all));
            Ok(())
        };
        archive.visit(data, visit).unwrap();
        found
    }

    #[test]
    fn what_is_written_is_read() {
        let long = b"some text that repeats ".repeat(5000);
        let files: [(&str, bool, &[u8]); 5] = [
            ("folder", true, b""),
            ("folder/a\u{F1}o.txt", false, b"hello"),
            ("empty", false, b""),
            ("long", false, &long),
            ("last", false, b"end"),
        ];
        let data = written(&files);
        assert!(data.len() < 1000);
        let archive = open(&data, None).unwrap();
        for (entry, file) in archive.entries.iter().zip(&files) {
            assert_eq!(
                (&entry.name[..], entry.is_folder, entry.size),
                (file.0, file.1, file.2.len())
            );
            assert_eq!(entry.time, Some(0x01DC_0000_0000_0000));
            assert_eq!(entry.attributes, Some(0x20));
        }
        // Skipping some does not change what the others have.
        let found = contents(&data, &["empty", "last"]);
        let expected = [
            ("empty".to_string(), Vec::new()),
            ("last".to_string(), b"end".to_vec()),
        ];
        assert_eq!(found, expected);
        assert_eq!(contents(&data, &["long"])[0].1, long);
    }

    #[test]
    fn many_files() {
        let names: Vec<_> = (0..500).map(|n| n.to_string()).collect();
        let files: Vec<_> = names
            .iter()
            .map(|name| (&name[..], false, name.as_bytes()))
            .collect();
        let data = written(&files);
        assert_eq!(contents(&data, &["0", "499"])[1].1, b"499");
    }

    #[test]
    fn nothing_and_damaged() {
        assert!(open(&written(&[]), None).unwrap().entries.is_empty());
        let only_folder = written(&[("folder", true, b"")]);
        assert!(open(&only_folder, None).unwrap().entries[0].is_folder);

        let mut data = written(&[("a", false, b"hello, hello")]);
        assert_eq!(open(&data[..40], None).err(), Some(Error::Cut));
        assert_eq!(open(b"PK", None).err(), Some(Error::NotSevenZip));
        data[START + 4] ^= 1;
        let archive = open(&data, None).unwrap();
        let read = |_: &Entry, content: &mut Content| -> Result {
            while content.read(&mut [0; 64])? > 0 {}
            Ok(())
        };
        assert!(archive.visit(&data, read).is_err());
    }

    /// Made by 7-Zip: `hidden`, with `hello`, with the names encrypted. The password is `clave`.
    const SECRET: &str = "\
        377abcaf271c000464d6568c80000000000000002e00000000000000488eb895313307349313139f2f19cfb6 \
        db921c56aa6bf7f55b85c7e4ee7a5e6b1f9460b2f7f7ebbf77bd2c21f8b7104e3ba2695f3bcfb1a7fae44d89 \
        df958c27d5e831e1074d5c89aefc0f00816a39a18d455b7e90511c3cd76811f8ac94bfa070be67e6bc652f49 \
        c5a59256052f2ffd42dff85be6d68b1f1d27f92a9f2794e8b09388eb17061001097000070b0100012406f107 \
        0112530f6426d8079d4083c6a85d9d4855ae3f2e0c6a0a01bf91d5730000 \
        ";

    #[test]
    fn with_a_password() {
        let digits: Vec<u8> = SECRET.bytes().filter(|byte| *byte != b' ').collect();
        let value = |digit: u8| (digit as char).to_digit(16).unwrap() as u8;
        let pairs = digits.chunks(2);
        let data: Vec<u8> = pairs
            .map(|two| value(two[0]) << 4 | value(two[1]))
            .collect();
        let archive = open(&data, Some("clave")).unwrap();
        assert!(archive.is_encrypted());
        let mut found = [0; 8];
        let visit = |entry: &Entry, content: &mut Content| -> Result {
            assert_eq!((&entry.name[..], entry.size), ("hidden", 5));
            assert_eq!(content.read(&mut found)?, 5);
            Ok(())
        };
        archive.visit(&data, visit).unwrap();
        assert_eq!(&found[..5], b"hello");
        assert_eq!(open(&data, None).err(), Some(Error::NeedsPassword));
        assert_eq!(open(&data, Some("other")).err(), Some(Error::WrongPassword));
    }
}
