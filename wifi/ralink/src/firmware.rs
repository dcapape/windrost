//! The files with the programs of the chips. There can be several programs in the same one, one after
//! another, and each one ends with its sum.

use crate::model::{Kind, Model};

/// The program for a chip, or `None` if the file is not right.
pub fn program(file: &[u8], model: Model, kind: Option<Kind>) -> Option<&[u8]> {
    const SMALL: usize = 4096;
    const LARGE: usize = 8192;
    let each = match model {
        Model::Rt2870 | Model::Rt3290 => SMALL,
        Model::Rt2860 => LARGE,
        Model::Rt73 | Model::Rt2561 | Model::Rt2561s | Model::Rt2661 => {
            let size = if model.is_61() { LARGE } else { 2048 };
            let is_right = file.len() == size && sum_73(file) == Some(end(file)?);
            return is_right.then_some(file);
        }
        // They do not have any.
        Model::Rt2570 | Model::Rt2560 | Model::Rt2460 => return None,
    };
    let (parts, rest) = (file.chunks_exact(each), file.len() % each);
    let is_right = |part: &[u8]| Some(sum(part)) == end(part);
    if file.is_empty() || rest != 0 || !parts.clone().all(is_right) {
        return None;
    }
    let which = match (model, kind) {
        (Model::Rt2870, Some(Kind::Rt2860 | Kind::Rt2872 | Kind::Rt3070)) => 0,
        (Model::Rt2870, _) => 1,
        _ => 0,
    };
    parts.clone().nth(which)
}

/// The sum that it says, in its last two bytes.
fn end(part: &[u8]) -> Option<u16> {
    part.last_chunk().copied().map(u16::from_be_bytes)
}

fn sum(part: &[u8]) -> u16 {
    let own = &part[..part.len().saturating_sub(2)];
    let sum = own.iter().fold(!0_u16, |sum, &byte| {
        (0..8).fold(sum ^ u16::from(byte), |one, _| {
            one >> 1 ^ if one & 1 != 0 { 0x8408 } else { 0 }
        })
    });
    sum.swap_bytes()
}

/// That of the RT73 goes the other way round, and its last two bytes count as if they were nothing.
fn sum_73(file: &[u8]) -> Option<u16> {
    let own = file.get(..file.len().checked_sub(2)?)?;
    let whole = own.iter().chain(&[0, 0]);
    Some(whole.fold(0, |sum: u16, &byte| {
        (0..8).fold(sum ^ u16::from(byte) << 8, |one, _| {
            one << 1 ^ if one & 0x8000 != 0 { 0x1021 } else { 0 }
        })
    }))
}
