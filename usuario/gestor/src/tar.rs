//! Reader of `.tar.gz` files: a whole tar compressed as a single file.

use crate::Result;
use crate::zip::{crc32, inflate, safe_path};
use alloc::string::String;
use alloc::vec::Vec;
use tar_no_std::{BLOCKSIZE, StreamEvent, TarStreamParser};

const SIGNATURE: &[u8] = &[0x1F, 0x8B, 8];

/// What is found while reading.
pub enum Part<'a> {
    /// A file starts: its relative path, already checked, with `\`, and its size.
    File(String, usize),
    /// The next chunk of that file.
    Content(&'a [u8]),
}

fn damaged() -> crate::Error {
    "el .tar.gz está dañado".into()
}

/// What follows the header: the compressed data and, at the end, its checksum and size.
fn body(data: &[u8]) -> Option<&[u8]> {
    const HAS_CHECKSUM: u8 = 2;
    const HAS_EXTRA: u8 = 4;
    const HAS_NAME: u8 = 8;
    const HAS_COMMENT: u8 = 16;
    let flags = *data.strip_prefix(SIGNATURE)?.first()?;
    let mut rest = data.get(10..)?;
    if flags & HAS_EXTRA != 0 {
        let size = u16::from_le_bytes(*rest.first_chunk()?);
        rest = rest.get(2 + size as usize..)?;
    }
    for text in [HAS_NAME, HAS_COMMENT] {
        if flags & text != 0 {
            let end = rest.iter().position(|&byte| byte == 0)?;
            rest = &rest[end + 1..];
        }
    }
    match flags & HAS_CHECKSUM {
        0 => Some(rest),
        _ => rest.get(2..),
    }
}

/// Decompresses a file that is not a tar, if it takes up no more than `limit`.
pub fn gunzip(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut content = Vec::new();
    unpack(data, |part| {
        if content.len() + part.len() > limit {
            return Err("lo comprimido ocupa demasiado".into());
        }
        content.extend_from_slice(part);
        Ok(())
    })?;
    Ok(content)
}

/// Hands over in chunks what is compressed, and checks it.
fn unpack(data: &[u8], mut deliver: impl FnMut(&[u8]) -> Result) -> Result {
    let packed = body(data).ok_or_else(damaged)?;
    let (mut checksum, mut size) = (!0, 0_u32);
    let used = inflate(packed, |content| {
        checksum = crc32(checksum, content);
        size = size.wrapping_add(content.len() as u32);
        deliver(content)
    })?;
    let end = used.and_then(|used| packed.get(used..)?.first_chunk::<8>());
    let expected = [(!checksum).to_le_bytes(), size.to_le_bytes()].concat();
    match end.is_some_and(|end| end[..] == expected) {
        true => Ok(()),
        false => Err(damaged()),
    }
}

/// Goes through all of it and hands over its files, without ever having them all in memory.
pub fn read(data: &[u8], mut visit: impl FnMut(Part) -> Result) -> Result {
    let mut parser = TarStreamParser::new();
    let (mut block, mut filled) = ([0; BLOCKSIZE], 0);
    unpack(data, |mut content| {
        while !content.is_empty() {
            let (taken, rest) = content.split_at(content.len().min(BLOCKSIZE - filled));
            block[filled..filled + taken.len()].copy_from_slice(taken);
            filled += taken.len();
            content = rest;
            if filled < BLOCKSIZE {
                break;
            }
            filled = 0;
            match parser.parse_block(&block).map_err(|_| damaged())? {
                Some(StreamEvent::Entry { filename, size, .. }) => {
                    let name = filename.as_str().map_err(|_| damaged())?;
                    let path = safe_path(name.trim_start_matches("./")).ok_or_else(|| {
                        alloc::format!("el .tar.gz lleva una ruta no válida: {name}")
                    })?;
                    visit(Part::File(path, size))?;
                }
                Some(StreamEvent::Data { data, .. }) => visit(Part::Content(data))?,
                Some(StreamEvent::End) | None => {}
            }
        }
        Ok(())
    })?;
    parser.finish().map(drop).map_err(|_| damaged())
}
