//! From the letters to their place on the line and back, and where a line can be broken.

use crate::scripts::{characters, is_mark};
use crate::*;
use alloc::vec::Vec;

/// How much each unit of the text takes up: what its cluster does, shared out among its units.
pub fn logical_widths(clusters: &[u16], widths: &[i32], is_reversed: bool) -> Vec<i32> {
    let mut result = alloc::vec![0; clusters.len()];
    let mut at = 0;
    while at < clusters.len() {
        let own = clusters[at];
        let units = clusters[at..]
            .iter()
            .take_while(|&&other| other == own)
            .count();
        let own = own as usize;
        let next = clusters.get(at + units).map(|&next| next as usize);
        // From right to left the clusters go down, and each one ends at its first glyph.
        let glyphs = match is_reversed {
            true => next.map_or(0, |next| next + 1)..own + 1,
            false => own..next.unwrap_or(widths.len()),
        };
        let whole: i32 = widths.get(glyphs).unwrap_or_default().iter().sum();
        for unit in 0..units {
            // What is left over in the division, to the first ones.
            let extra = ((unit as i32) < whole % units as i32) as i32;
            result[at + unit] = whole / units as i32 + extra;
        }
        at += units;
    }
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptGetLogicalWidths(
    analysis: *const Analysis,
    size: i32,
    count: i32,
    widths: *const i32,
    clusters: *const u16,
    _attributes: *const u16,
    target: *mut i32,
) -> i32 {
    if analysis.is_null() || widths.is_null() || clusters.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let is_reversed = (*analysis).is_reversed();
        let found = logical_widths(list(clusters, size), list(widths, count), is_reversed);
        fill(target, &found);
    }
    S_OK
}

/// The place of a unit counting from the side where the line starts, and the total.
fn before(widths: &[i32], unit: i32) -> i32 {
    let unit = unit.clamp(0, widths.len() as i32) as usize;
    widths[..unit].iter().sum()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptCPtoX(
    unit: i32,
    is_after: i32,
    size: i32,
    count: i32,
    clusters: *const u16,
    _attributes: *const u16,
    widths: *const i32,
    analysis: *const Analysis,
    target: *mut i32,
) -> i32 {
    if clusters.is_null() || widths.is_null() || analysis.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let is_reversed = (*analysis).is_reversed();
        let each = logical_widths(list(clusters, size), list(widths, count), is_reversed);
        let start = before(&each, unit + (is_after != 0) as i32);
        *target = match (*analysis).is_backward() {
            true => each.iter().sum::<i32>() - start,
            false => start,
        };
    }
    S_OK
}

/// The unit at a distance from the start, and whether it is past its middle.
pub fn unit_at(widths: &[i32], place: i32) -> (i32, i32) {
    if place < 0 {
        return (-1, 1);
    }
    let mut start = 0;
    for (at, &width) in widths.iter().enumerate() {
        if place < start + width {
            return (at as i32, (place - start >= (width + 1) / 2) as i32);
        }
        start += width;
    }
    (widths.len() as i32, 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptXtoCP(
    x: i32,
    size: i32,
    count: i32,
    clusters: *const u16,
    _attributes: *const u16,
    widths: *const i32,
    analysis: *const Analysis,
    unit: *mut i32,
    is_after: *mut i32,
) -> i32 {
    if clusters.is_null() || widths.is_null() || analysis.is_null() || unit.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let is_reversed = (*analysis).is_reversed();
        let each = logical_widths(list(clusters, size), list(widths, count), is_reversed);
        let place = match (*analysis).is_backward() {
            true => each.iter().sum::<i32>() - 1 - x,
            false => x,
        };
        let (found, after) = unit_at(&each, place);
        *unit = found;
        if !is_after.is_null() {
            *is_after = after;
        }
    }
    S_OK
}

/// `SCRIPT_LOGATTR` of each unit.
pub fn breaks(text: &[u16]) -> Vec<u8> {
    const SOFT_BREAK: u8 = 1;
    const SPACE: u8 = 2;
    const CHARACTER: u8 = 4;
    const WORD: u8 = 8;
    let mut result = alloc::vec![0; text.len()];
    let mut after_space = false;
    let mut is_first = true;
    for (at, letter) in characters(text) {
        let mut kind = if is_mark(letter) { 0 } else { CHARACTER };
        let is_space = letter.is_whitespace();
        if is_space {
            kind |= SPACE;
        } else if after_space || is_first {
            kind |= WORD;
        }
        // The Chinese and Japanese ones can be split at any letter.
        let is_loose = matches!(letter as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF);
        if !is_first && !is_space && (after_space || is_loose) {
            kind |= SOFT_BREAK;
        }
        result[at] = kind;
        (after_space, is_first) = (is_space, false);
    }
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptBreak(
    text: *const u16,
    size: i32,
    _analysis: *const Analysis,
    target: *mut u8,
) -> i32 {
    if text.is_null() || target.is_null() || size <= 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { fill(target, &breaks(list(text, size))) };
    S_OK
}

/// Shares out what is missing to fill the line: among the spaces or, if there are none, among all
/// the letters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptJustify(
    attributes: *const u16,
    widths: *const i32,
    count: i32,
    missing: i32,
    _least_joiner: i32,
    target: *mut i32,
) -> i32 {
    const HOW: u16 = 0xF;
    if attributes.is_null() || widths.is_null() || target.is_null() || count < 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let (kinds, mut widths) = (list(attributes, count), list(widths, count).to_vec());
        let is_space = |kind: &u16| kind & HOW == attribute::JUSTIFY_SPACE;
        let has_spaces = kinds.iter().any(is_space);
        let accepts = |kind: &u16| match has_spaces {
            true => is_space(kind),
            false => kind & HOW != 0,
        };
        let mut left = kinds.iter().filter(|kind| accepts(kind)).count() as i32;
        let mut missing = missing;
        for (width, _) in widths
            .iter_mut()
            .zip(kinds)
            .filter(|(_, kind)| accepts(kind))
        {
            // A letter does not take up less than nothing.
            let share = (missing / left).max(-*width);
            *width += share;
            missing -= share;
            left -= 1;
        }
        fill(target, &widths);
    }
    S_OK
}
