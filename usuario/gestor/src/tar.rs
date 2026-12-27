//! Lector de archivos `.tar.gz`: un tar entero comprimido como un solo archivo.

use crate::Result;
use crate::zip::{crc32, inflate, safe_path};
use alloc::string::String;
use tar_no_std::{BLOCKSIZE, StreamEvent, TarStreamParser};

const SIGNATURE: &[u8] = &[0x1F, 0x8B, 8];

/// Lo que se va encontrando al leer.
pub enum Part<'a> {
    /// Empieza un archivo: su ruta relativa, ya comprobada, con `\`, y lo que ocupa.
    File(String, usize),
    /// El trozo siguiente de ese archivo.
    Content(&'a [u8]),
}

fn damaged() -> crate::Error {
    "el .tar.gz está dañado".into()
}

/// Lo que hay detrás de la cabecera: lo comprimido y, al final, su suma y su tamaño.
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

/// Lo recorre entero y va entregando sus archivos, sin tenerlos nunca todos en la memoria.
pub fn read(data: &[u8], mut visit: impl FnMut(Part) -> Result) -> Result {
    let packed = body(data).ok_or_else(damaged)?;
    let mut parser = TarStreamParser::new();
    let (mut block, mut filled) = ([0; BLOCKSIZE], 0);
    let (mut checksum, mut size) = (!0, 0_u32);
    let used = inflate(packed, |mut content| {
        checksum = crc32(checksum, content);
        size = size.wrapping_add(content.len() as u32);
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
    let end = used.and_then(|used| packed.get(used..)?.first_chunk::<8>());
    let expected = [(!checksum).to_le_bytes(), size.to_le_bytes()].concat();
    match end.is_some_and(|end| end[..] == expected) && parser.finish().is_ok() {
        true => Ok(()),
        false => Err(damaged()),
    }
}
