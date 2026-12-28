//! Spacing out glyphs already placed: a fixed distance between them, or whatever is needed to fill
//! a line.

use crate::analyzer::{Analysis, STARTS, is_flat, is_joined};
use crate::{E_INVALIDARG, NO_ROOM, S_OK, face};
use alloc::vec::Vec;
use core::ops::Range;
use core::slice;

/// The clusters of glyphs that are not separated, by the first one of each.
unsafe fn groups(properties: *const u16, count: u32) -> Vec<Range<usize>> {
    let properties = unsafe { slice::from_raw_parts(properties, count as usize) };
    let mut groups: Vec<Range<usize>> = Vec::new();
    for (at, one) in properties.iter().enumerate() {
        match groups.last_mut() {
            Some(last) if one & STARTS == 0 => last.end = at + 1,
            _ => groups.push(at..at + 1),
        }
    }
    groups
}

pub unsafe extern "system" fn spacing(
    _: u64,
    leading: f32,
    trailing: f32,
    least: f32,
    _length: u32,
    count: u32,
    _map: *const u16,
    advances: *const f32,
    offsets: *const [f32; 2],
    properties: *const u16,
    new_advances: *mut f32,
    new_offsets: *mut [f32; 2],
) -> i32 {
    if least < 0.0 {
        return E_INVALIDARG;
    }
    if count == 0 {
        return S_OK;
    }
    unsafe {
        for at in 0..count as usize {
            *new_advances.add(at) = *advances.add(at);
            *new_offsets.add(at) = *offsets.add(at);
        }
        for group in groups(properties, count) {
            let width: f32 = group.clone().map(|at| *advances.add(at)).sum();
            // What takes up no space stays as it is.
            if width == 0.0 {
                continue;
            }
            let half = (least - width).max(0.0) / 2.0;
            let last = group.end - 1;
            group.for_each(|at| (*new_offsets.add(at))[0] += leading + half);
            *new_advances.add(last) += leading + trailing + half * 2.0;
        }
    }
    S_OK
}

/// `DWRITE_JUSTIFICATION_OPPORTUNITY`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Stretch {
    least: f32,
    most: f32,
    squeeze: f32,
    flags: u32,
}

/// It can grow even more if there is no other way, and likewise shrink.
const GROWS_ANYWAY: u32 = 1 << 16;
const SHRINKS_ANYWAY: u32 = 1 << 17;
const BEFORE: u32 = 1 << 18;
const AFTER: u32 = 1 << 19;

impl Stretch {
    /// First the spaces and then the letters; for shrinking, all at once.
    const SPACE: u32 = 0x0202 | GROWS_ANYWAY | AFTER;
    const LETTER: u32 = 0x0203;

    fn priority(&self, is_growing: bool) -> u32 {
        self.flags >> if is_growing { 0 } else { 8 } & 0xFF
    }

    fn sides(&self) -> [bool; 2] {
        [BEFORE, AFTER].map(|side| self.flags & side != 0)
    }
}

pub unsafe extern "system" fn opportunities(
    _: u64,
    face: u64,
    size: f32,
    analysis: Analysis,
    length: u32,
    count: u32,
    text: *const u16,
    map: *const u16,
    properties: *const u16,
    target: *mut Stretch,
) -> i32 {
    unsafe {
        if face == 0 || (count != 0 && (text.is_null() || map.is_null() || target.is_null())) {
            return E_INVALIDARG;
        }
        if count == 0 {
            return S_OK;
        }
        let font = face::font_of(face);
        let space = font.advance(font.glyph(' ' as u32)) as f32 / font.units() * size;
        let text = slice::from_raw_parts(text, length as usize);
        let map = slice::from_raw_parts(map, length as usize);
        slice::from_raw_parts_mut(target, count as usize).fill(Stretch::default());
        for group in groups(properties, count) {
            if group.clone().all(|at| is_flat(*properties.add(at))) {
                continue;
            }
            let at = map.iter().position(|&glyph| glyph as usize == group.start);
            let unit = at.and_then(|at| text.get(at)).copied().unwrap_or(0);
            let is_space = char::from_u32(unit as u32).is_some_and(char::is_whitespace);
            let one = match is_space {
                true => Stretch {
                    least: 0.0,
                    most: size / 2.0,
                    squeeze: (space / 2.0).min(size / 4.0),
                    flags: Stretch::SPACE,
                },
                // Joined letters cannot be separated.
                false if is_joined(analysis.script()) => continue,
                false => Stretch {
                    least: 0.0,
                    most: size / 8.0,
                    squeeze: size / 32.0,
                    flags: Stretch::LETTER,
                },
            };
            let last = group.end - 1;
            if is_space {
                *target.add(last) = one;
                continue;
            }
            for (at, side) in [(group.start, BEFORE), (last, AFTER)] {
                let flags = (*target.add(at)).flags;
                *target.add(at) = one;
                (*target.add(at)).flags |= flags | side;
            }
        }
    }
    S_OK
}

/// Distributes what is missing, or what is left over, in order of priority and according to what
/// each one allows.
pub unsafe extern "system" fn justify(
    _: u64,
    width: f32,
    count: u32,
    ways: *const Stretch,
    advances: *const f32,
    offsets: *const [f32; 2],
    new_advances: *mut f32,
    new_offsets: *mut [f32; 2],
) -> i32 {
    if count == 0 {
        return S_OK;
    }
    unsafe {
        let count = count as usize;
        let ways = slice::from_raw_parts(ways, count);
        let advances = slice::from_raw_parts(advances, count);
        let spare = width - advances.iter().sum::<f32>();
        let is_growing = spare > 0.0;
        let mut left = f32::abs(spare);
        let most = |way: &Stretch| if is_growing { way.most } else { way.squeeze };
        let mut pads = alloc::vec![[0.0; 2]; count];
        let mut give = |amount: f32, chosen: &dyn Fn(&Stretch) -> f32| {
            for (way, pad) in ways.iter().zip(&mut pads) {
                for (pad, _) in pad.iter_mut().zip(way.sides()).filter(|(_, takes)| *takes) {
                    *pad += amount * chosen(way);
                }
            }
        };
        let sides = |way: &Stretch| way.sides().into_iter().filter(|&takes| takes).count() as f32;
        for priority in 0..=0xFF {
            let share = |way: &Stretch| match way.priority(is_growing) == priority {
                true => most(way),
                false => 0.0,
            };
            let room: f32 = ways.iter().map(|way| share(way) * sides(way)).sum();
            if room > 0.0 && left > 0.0 {
                let taken = left.min(room);
                give(taken / room, &share);
                left -= taken;
            }
        }
        let anyway = if is_growing {
            GROWS_ANYWAY
        } else {
            SHRINKS_ANYWAY
        };
        let share = |way: &Stretch| (way.flags & anyway != 0) as u32 as f32;
        let rest: f32 = ways.iter().map(|way| share(way) * sides(way)).sum();
        if rest > 0.0 && left > 0.0 {
            give(left / rest, &share);
        }
        let sign = if is_growing { 1.0 } else { -1.0 };
        let mut last = 0.0;
        for (at, [before, after]) in pads.into_iter().enumerate() {
            let (before, after) = (before * sign, after * sign);
            let [along, up] = *offsets.add(at);
            // What is not stretched stays next to what comes before.
            let moved = if ways[at].flags == 0 { -last } else { before };
            *new_advances.add(at) = advances[at] + before + after;
            *new_offsets.add(at) = [along + moved, up];
            if ways[at].flags != 0 {
                last = after;
            }
        }
    }
    S_OK
}

/// The glyphs do not change when filling the line: the same ones are given with the new advances.
pub unsafe extern "system" fn justified(
    _: u64,
    face: u64,
    _size: f32,
    _analysis: Analysis,
    length: u32,
    count: u32,
    room: u32,
    map: *const u16,
    glyphs: *const u16,
    _advances: *const f32,
    justified: *const f32,
    offsets: *const [f32; 2],
    _properties: *const u16,
    new_count: *mut u32,
    new_map: *mut u16,
    new_glyphs: *mut u16,
    new_advances: *mut f32,
    new_offsets: *mut [f32; 2],
) -> i32 {
    unsafe {
        *new_count = count;
        if face == 0 {
            return E_INVALIDARG;
        }
        if room < count {
            return NO_ROOM;
        }
        if !new_map.is_null() {
            new_map.copy_from_nonoverlapping(map, length as usize);
        }
        let count = count as usize;
        new_glyphs.copy_from_nonoverlapping(glyphs, count);
        new_advances.copy_from_nonoverlapping(justified, count);
        new_offsets.copy_from_nonoverlapping(offsets, count);
    }
    S_OK
}
