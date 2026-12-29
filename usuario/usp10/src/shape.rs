//! The letters of each piece: which ones they are, how much they take up and drawing them.

use crate::scripts::{Script, characters, is_mark};
use crate::*;
use alloc::vec::Vec;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetGlyphIndicesW(
        context: u64,
        text: *const u16,
        count: i32,
        target: *mut u16,
        flags: u32,
    ) -> u32;
    fn GetCharWidthI(
        context: u64,
        first: u32,
        count: u32,
        glyphs: *const u16,
        target: *mut i32,
    ) -> i32;
    fn GetCharABCWidthsI(
        context: u64,
        first: u32,
        count: u32,
        glyphs: *const u16,
        target: *mut Widths,
    ) -> i32;
    fn GetTextMetricsW(context: u64, target: *mut [i32; 15]) -> i32;
    pub fn ExtTextOutW(
        context: u64,
        x: i32,
        y: i32,
        options: u32,
        rect: *const Rect,
        text: *const u16,
        count: u32,
        advances: *const i32,
    ) -> i32;
}

pub const GLYPH_INDEX: u32 = 0x10;
const MISSING: u16 = 0xFFFF;

/// The brackets that are seen the other way round from right to left.
fn mirrored(letter: char) -> char {
    const PAIRS: [(char, char); 7] = [
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('<', '>'),
        ('«', '»'),
        ('‹', '›'),
        ('≤', '≥'),
    ];
    for (open, close) in PAIRS {
        match letter {
            _ if letter == open => return close,
            _ if letter == close => return open,
            _ => {}
        }
    }
    letter
}

pub struct Shaped {
    pub glyphs: Vec<u16>,
    pub attributes: Vec<u16>,
    /// The first glyph of each unit of the text.
    pub clusters: Vec<u16>,
}

/// Nothing if the font does not have the script.
pub fn shape(context: u64, text: &[u16], analysis: Analysis) -> Result<Shaped, i32> {
    let number = analysis.number();
    let mut units = Vec::with_capacity(text.len());
    let mut attributes = Vec::with_capacity(text.len());
    let mut clusters = Vec::with_capacity(text.len());
    let mut start = 0;
    for (at, letter) in characters(text) {
        let glyph = units.len();
        let is_mark = is_mark(letter) && glyph != 0;
        if !is_mark {
            start = glyph;
        }
        let letter = match analysis.is_backward() {
            true => mirrored(letter),
            false => letter,
        };
        let is_invisible = Script::is_control(number) || (letter as u32) < 0x20;
        // `gdi32.dll` only looks up characters of one unit.
        units.push(match u16::try_from(letter as u32) {
            Ok(unit) if !is_invisible => unit,
            Ok(_) => b' ' as u16,
            Err(_) => char::REPLACEMENT_CHARACTER as u16,
        });
        let kind = match () {
            _ if is_invisible => attribute::CLUSTER_START | attribute::ZERO_WIDTH,
            _ if is_mark => attribute::DIACRITIC | attribute::ZERO_WIDTH,
            _ if letter == ' ' => attribute::CLUSTER_START | attribute::JUSTIFY_SPACE,
            _ => attribute::CLUSTER_START | attribute::JUSTIFY_CHARACTER,
        };
        attributes.push(kind);
        let end = at
            + if text[at..].len() > 1 && letter as u32 > 0xFFFF {
                2
            } else {
                1
            };
        clusters.resize(end, start as u16);
    }
    let mut glyphs = alloc::vec![0; units.len()];
    const MARK_MISSING: u32 = 1;
    const FAILED: u32 = u32::MAX;
    // SAFETY: there is room for one for each unit.
    let found = unsafe {
        GetGlyphIndicesW(
            context,
            units.as_ptr(),
            units.len() as i32,
            glyphs.as_mut_ptr(),
            MARK_MISSING,
        )
    };
    if found == FAILED {
        return Err(E_FAIL);
    }
    let is_absent = glyphs.iter().all(|&glyph| glyph == MISSING);
    if is_absent && !Script::is_simple(number) && !Script::is_undefined(number) {
        return Err(NOT_IN_FONT);
    }
    for glyph in glyphs.iter_mut().filter(|glyph| **glyph == MISSING) {
        *glyph = 0;
    }
    if analysis.is_reversed() {
        glyphs.reverse();
        attributes.reverse();
        let last = glyphs.len() as u16 - 1;
        for cluster in &mut clusters {
            *cluster = last - *cluster;
        }
    }
    Ok(Shaped {
        glyphs,
        attributes,
        clusters,
    })
}

/// The cache is only useful for not asking the font again, and `gdi32.dll` already does that.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptFreeCache(cache: *mut u64) -> i32 {
    if cache.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *cache = 0 };
    S_OK
}

/// Without a context the program has to ask again with one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptShape(
    context: u64,
    _cache: *mut u64,
    text: *const u16,
    size: i32,
    room: i32,
    analysis: *const Analysis,
    glyphs: *mut u16,
    clusters: *mut u16,
    attributes: *mut u16,
    count: *mut i32,
) -> i32 {
    if text.is_null() || size <= 0 || analysis.is_null() || count.is_null() {
        return E_INVALIDARG;
    }
    if context == 0 {
        return E_PENDING;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let shaped = match shape(context, list(text, size), *analysis) {
            Ok(shaped) => shaped,
            Err(error) => return error,
        };
        if shaped.glyphs.len() > room.max(0) as usize {
            return E_OUTOFMEMORY;
        }
        fill(glyphs, &shaped.glyphs);
        fill(clusters, &shaped.clusters);
        fill(attributes, &shaped.attributes);
        *count = shaped.glyphs.len() as i32;
    }
    S_OK
}

pub fn advances(context: u64, glyphs: &[u16], attributes: &[u16]) -> Option<Vec<i32>> {
    let mut widths = alloc::vec![0; glyphs.len()];
    let (count, target) = (glyphs.len() as u32, widths.as_mut_ptr());
    // SAFETY: there is room for one for each glyph.
    if unsafe { GetCharWidthI(context, 0, count, glyphs.as_ptr(), target) } == 0 {
        return None;
    }
    for (width, kind) in widths.iter_mut().zip(attributes) {
        if kind & attribute::ZERO_WIDTH != 0 {
            *width = 0;
        }
    }
    Some(widths)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptPlace(
    context: u64,
    _cache: *mut u64,
    glyphs: *const u16,
    count: i32,
    attributes: *const u16,
    analysis: *const Analysis,
    target: *mut i32,
    offsets: *mut Offset,
    whole: *mut Widths,
) -> i32 {
    if glyphs.is_null() || attributes.is_null() || analysis.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    if context == 0 {
        return E_PENDING;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let widths = advances(context, list(glyphs, count), list(attributes, count));
        let Some(widths) = widths else {
            return E_FAIL;
        };
        fill(target, &widths);
        if !offsets.is_null() {
            for at in 0..widths.len() {
                offsets.add(at).write(Offset::default());
            }
        }
        if !whole.is_null() {
            *whole = Widths {
                black: widths.iter().sum::<i32>().max(0) as u32,
                ..Widths::default()
            };
        }
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptTextOut(
    context: u64,
    _cache: *mut u64,
    x: i32,
    y: i32,
    options: u32,
    rect: *const Rect,
    analysis: *const Analysis,
    _reserved: u64,
    _reserved_size: i32,
    glyphs: *const u16,
    count: i32,
    widths: *const i32,
    justified: *const i32,
    offsets: *const Offset,
) -> i32 {
    if context == 0 || glyphs.is_null() || widths.is_null() || analysis.is_null() || count < 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut glyphs = list(glyphs, count).to_vec();
        let mut widths = list(
            if justified.is_null() {
                widths
            } else {
                justified
            },
            count,
        )
        .to_vec();
        let mut offsets = list(offsets, count).to_vec();
        // Drawing always goes from left to right.
        if (*analysis).is_backward() && !(*analysis).is_reversed() {
            glyphs.reverse();
            widths.reverse();
            offsets.reverse();
        }
        let options = options | GLYPH_INDEX;
        let moved = offsets.iter().any(|offset| *offset != Offset::default());
        if !moved {
            let size = glyphs.len() as u32;
            let (glyphs, widths) = (glyphs.as_ptr(), widths.as_ptr());
            let done = ExtTextOutW(context, x, y, options, rect, glyphs, size, widths);
            return if done != 0 { S_OK } else { E_FAIL };
        }
        const OPAQUE: u32 = 2;
        let mut at = x;
        for (index, (glyph, width)) in glyphs.iter().zip(&widths).enumerate() {
            // The background only once: it would erase the previous letters.
            let options = if index == 0 {
                options
            } else {
                options & !OPAQUE
            };
            let Offset { right, up } = offsets[index];
            if ExtTextOutW(context, at + right, y - up, options, rect, glyph, 1, width) == 0 {
                return E_FAIL;
            }
            at += width;
        }
    }
    S_OK
}

/// The glyph of each unit, without anything else. `S_FALSE` if any is missing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptGetCMap(
    context: u64,
    _cache: *mut u64,
    text: *const u16,
    size: i32,
    flags: u32,
    target: *mut u16,
) -> i32 {
    const MIRROR: u32 = 1;
    if context == 0 {
        return E_PENDING;
    }
    if text.is_null() || target.is_null() || size < 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut units = list(text, size).to_vec();
        if flags & MIRROR != 0 {
            for unit in &mut units {
                let letter = char::from_u32(*unit as u32).map(mirrored);
                *unit = letter.map_or(*unit, |letter| letter as u16);
            }
        }
        if GetGlyphIndicesW(context, units.as_ptr(), size, target, 1) == u32::MAX {
            return E_FAIL;
        }
        let mut status = S_OK;
        for at in 0..size as usize {
            if *target.add(at) == MISSING {
                *target.add(at) = 0;
                status = S_FALSE;
            }
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptGetGlyphABCWidth(
    context: u64,
    _cache: *mut u64,
    glyph: u16,
    target: *mut Widths,
) -> i32 {
    if context == 0 {
        return E_PENDING;
    }
    // SAFETY: the caller guarantees it.
    match unsafe { GetCharABCWidthsI(context, 0, 1, &glyph, target) } {
        0 => E_FAIL,
        _ => S_OK,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptCacheGetHeight(
    context: u64,
    _cache: *mut u64,
    target: *mut i32,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    if context == 0 {
        return E_PENDING;
    }
    match height(context) {
        Some(height) => {
            // SAFETY: the caller guarantees it.
            unsafe { *target = height };
            S_OK
        }
        None => E_FAIL,
    }
}

pub fn height(context: u64) -> Option<i32> {
    // `TEXTMETRICW` takes up 60 bytes, and the height is the first one.
    let mut metrics = [0; 15];
    // SAFETY: the structure fits.
    (unsafe { GetTextMetricsW(context, &mut metrics) } != 0).then_some(metrics[0])
}

/// `SCRIPT_FONTPROPERTIES`.
#[repr(C)]
pub struct FontProperties {
    size: i32,
    blank: u16,
    default: u16,
    invalid: u16,
    joiner: u16,
    joiner_width: i32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptGetFontProperties(
    context: u64,
    _cache: *mut u64,
    target: *mut FontProperties,
) -> i32 {
    const JOINER: u16 = 0x640;
    // SAFETY: the caller guarantees it.
    unsafe {
        if target.is_null() || (*target).size != size_of::<FontProperties>() as i32 {
            return E_INVALIDARG;
        }
        if context == 0 {
            return E_PENDING;
        }
        let mut glyphs = [0; 2];
        if GetGlyphIndicesW(
            context,
            [b' ' as u16, JOINER].as_ptr(),
            2,
            glyphs.as_mut_ptr(),
            1,
        ) == u32::MAX
        {
            return E_FAIL;
        }
        let mut width = 0;
        if glyphs[1] != MISSING {
            GetCharWidthI(context, 0, 1, &glyphs[1], &mut width);
        }
        *target = FontProperties {
            size: (*target).size,
            blank: if glyphs[0] == MISSING { 0 } else { glyphs[0] },
            default: 0,
            invalid: 0,
            joiner: glyphs[1],
            joiner_width: width,
        };
    }
    S_OK
}
