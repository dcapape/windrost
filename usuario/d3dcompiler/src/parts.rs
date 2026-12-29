//! Taking apart and putting back together a compiled shader.
//!
//! What each part is comes from `d3dcompiler/container.rs` of WIE.

use crate::chunks::{self, Chunk, Tag};
use crate::hlsl::dxbc::container;
use alloc::vec::Vec;

/// `D3D_BLOB_PART`: which chunks it has, and whether they are given inside a container.
pub fn part(bytes: &[u8], part: u32) -> Option<Vec<u8>> {
    const INPUTS: &[Tag] = &chunks::INPUTS;
    const OUTPUTS: &[Tag] = &chunks::OUTPUTS;
    const PATCHES: &[Tag] = &chunks::PATCHES;
    let all = chunks::open(bytes)?;
    let (groups, is_raw): (&[&[Tag]], bool) = match part {
        0 => (&[INPUTS], false),
        1 => (&[OUTPUTS], false),
        2 => (&[INPUTS, OUTPUTS], false),
        3 => (&[PATCHES], false),
        4 => (&[INPUTS, OUTPUTS, PATCHES], false),
        5 => (&[&[*b"SDBG"]], true),
        6 => (&[&[*b"Aon9"]], true),
        7 => (&[&[*b"XNAP"]], true),
        8 => (&[&[*b"XNAS"]], true),
        9 => (&[&[*b"SPDB"]], true),
        10 => (&[&[*b"PRIV"]], true),
        11 => (&[&[*b"RTS0"]], false),
        12 => (&[&[*b"ILDN"]], true),
        _ => return None,
    };
    let found: Vec<Chunk> = all
        .into_iter()
        .filter(|one| groups.iter().any(|tags| tags.contains(&one.tag)))
        .collect();
    if !groups
        .iter()
        .all(|tags| chunks::find(&found, tags).is_some())
    {
        return None;
    }
    match is_raw {
        true => Some(found[0].data.to_vec()),
        false => Some(join(&found)),
    }
}

fn join(chunks: &[Chunk]) -> Vec<u8> {
    let parts: Vec<(Tag, &[u8])> = chunks.iter().map(|one| (one.tag, one.data)).collect();
    container(&parts)
}

/// `D3DSetBlobPart`: puts the program's own data.
pub fn set(bytes: &[u8], part: u32, data: &[u8]) -> Option<Vec<u8>> {
    let tag = match part {
        10 => *b"PRIV",
        11 => *b"RTS0",
        _ => return None,
    };
    let mut all = chunks::open(bytes)?;
    all.retain(|one| one.tag != tag);
    if data.is_empty() {
        return None;
    }
    match part {
        // It comes in its own container.
        11 => all.push(chunks::find(&chunks::open(data)?, &[tag])?),
        _ => all.push(Chunk { tag, data }),
    }
    Some(join(&all))
}

/// `D3DStripShader`: takes away what is not needed to draw.
pub fn strip(bytes: &[u8], flags: u32) -> Option<Vec<u8>> {
    let mut all = chunks::open(bytes)?;
    all.retain(|one| {
        let flag = match &one.tag {
            b"RDEF" | b"STAT" => 1,
            b"SDBG" | b"SPDB" | b"ILDB" | b"ILDN" => 2,
            b"PRIV" => 8,
            b"RTS0" => 16,
            _ => 0,
        };
        flags & flag == 0
    });
    Some(join(&all))
}
