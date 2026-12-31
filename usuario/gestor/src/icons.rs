//! The icon font. Programs ask for the Windows one, "Segoe Fluent Icons", which is not free;
//! Microsoft publishes the same drawings in another one, with an MIT license, but with different
//! codes and thousands of icons that are not used. Those in `iconos.txt` are taken from it, with
//! the Windows codes. This is done by `xtask`, for the one that comes with windrost, and by `gestor`,
//! which puts its own in `C:\Program Files\Gestor\bin`: `gdi32.dll` prefers that one.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

const TABLE: &str = include_str!("../iconos.txt");
const HEADER: usize = 12;
const RECORD: usize = 16;

/// The code of each icon and its name.
fn wanted() -> impl Iterator<Item = (u32, &'static str)> {
    TABLE.lines().filter_map(|line| {
        let (code, name) = line.split_once(' ')?;
        Some((u32::from_str_radix(code, 16).ok()?, name))
    })
}

fn short(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]) as usize)
}

fn long(data: &[u8], at: usize) -> Option<usize> {
    Some(short(data, at)? << 16 | short(data, at + 2)?)
}

fn table<'a>(font: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let records = font.get(HEADER..)?.chunks_exact(RECORD);
    let mut records = records.take(short(font, 4)?);
    let record = records.find(|record| record.starts_with(tag))?;
    font.get(long(record, 8)?..)?.get(..long(record, 12)?)
}

/// The number of each glyph, by its name.
fn names(post: &[u8]) -> Option<BTreeMap<&[u8], usize>> {
    /// The font's own names go after the ones that all fonts have.
    const COMMON: usize = 258;
    const START: usize = 34;
    let count = short(post, 32)?;
    let mut rest = post.get(START + count * 2..)?;
    let mut own = Vec::new();
    while let Some((&length, text)) = rest.split_first() {
        let (name, next) = text.split_at_checked(length as usize)?;
        own.push(name);
        rest = next;
    }
    let mut names = BTreeMap::new();
    for glyph in 0..count {
        let index = short(post, START + glyph * 2)?.checked_sub(COMMON);
        if let Some(name) = index.and_then(|index| own.get(index)) {
            names.insert(*name, glyph);
        }
    }
    Some(names)
}

/// A glyph and its width.
struct Glyph<'a> {
    outline: &'a [u8],
    measures: [u8; 4],
}

struct Source<'a> {
    offsets: &'a [u8],
    outlines: &'a [u8],
    measures: &'a [u8],
    wide_offsets: bool,
    /// The last ones all have the same width.
    measured: usize,
}

impl<'a> Source<'a> {
    fn new(font: &'a [u8]) -> Option<Self> {
        Some(Self {
            offsets: table(font, b"loca")?,
            outlines: table(font, b"glyf")?,
            measures: table(font, b"hmtx")?,
            wide_offsets: short(table(font, b"head")?, 50)? != 0,
            measured: short(table(font, b"hhea")?, 34)?,
        })
    }

    fn offset(&self, glyph: usize) -> Option<usize> {
        match self.wide_offsets {
            true => long(self.offsets, glyph * 4),
            false => Some(short(self.offsets, glyph * 2)? * 2),
        }
    }

    fn glyph(&self, glyph: usize) -> Option<Glyph<'a>> {
        let range = self.offset(glyph)?..self.offset(glyph + 1)?;
        let outline = self.outlines.get(range)?;
        // One made out of others would have to be extracted with them.
        const COMPOUND: usize = 0x8000;
        if !outline.is_empty() && short(outline, 0)? >= COMPOUND {
            return None;
        }
        let width = glyph.min(self.measured.checked_sub(1)?) * 4;
        let side = match glyph < self.measured {
            true => width + 2,
            false => self.measured * 4 + (glyph - self.measured) * 2,
        };
        let width = self.measures.get(width..width + 2)?;
        let side = self.measures.get(side..side + 2)?;
        Some(Glyph {
            outline,
            measures: [width[0], width[1], side[0], side[1]],
        })
    }
}

fn put(target: &mut Vec<u8>, value: usize) {
    target.extend((value as u32).to_be_bytes());
}

fn replaced(table: &[u8], at: usize, value: usize) -> Option<Vec<u8>> {
    let mut table = table.to_vec();
    let place = table.get_mut(at..at + 2)?;
    place.copy_from_slice(&(value as u16).to_be_bytes());
    Some(table)
}

/// The font with the Windows icons, and those missing from the one given. `None` if it is not a
/// TrueType font with names.
pub fn convert(font: &[u8]) -> Option<(Vec<u8>, Vec<&'static str>)> {
    let source = Source::new(font)?;
    let names = names(table(font, b"post")?)?;
    let mut missing = Vec::new();
    // The first one is that of the missing ones.
    let mut glyphs = alloc::vec![source.glyph(0)?];
    let mut codes: BTreeMap<u32, usize> = BTreeMap::new();
    for (code, name) in wanted() {
        let name_20 = alloc::format!("ic_fluent_{name}_20_regular");
        let glyph = names.get(name_20.as_bytes());
        match glyph.and_then(|&glyph| source.glyph(glyph)) {
            Some(glyph) => {
                codes.insert(code, glyphs.len());
                glyphs.push(glyph);
            }
            None => missing.push(name),
        }
    }

    let (mut offsets, mut outlines, mut measures) = (Vec::new(), Vec::new(), Vec::new());
    for glyph in &glyphs {
        put(&mut offsets, outlines.len());
        outlines.extend(glyph.outline);
        outlines.resize(outlines.len().next_multiple_of(4), 0);
        measures.extend(glyph.measures);
    }
    put(&mut offsets, outlines.len());

    // One group per code, in format 12.
    let mut map = alloc::vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12, 0, 12, 0, 0];
    put(&mut map, 16 + codes.len() * 12);
    put(&mut map, 0);
    put(&mut map, codes.len());
    for (&code, &glyph) in &codes {
        put(&mut map, code as usize);
        put(&mut map, code as usize);
        put(&mut map, glyph);
    }

    // In alphabetical order, as they are looked up.
    let tables: [(&[u8; 4], Vec<u8>); 7] = [
        (b"cmap", map),
        (b"glyf", outlines),
        (b"head", replaced(table(font, b"head")?, 50, 1)?),
        (b"hhea", replaced(table(font, b"hhea")?, 34, glyphs.len())?),
        (b"hmtx", measures),
        (b"loca", offsets),
        (b"maxp", replaced(table(font, b"maxp")?, 4, glyphs.len())?),
    ];
    let mut result = alloc::vec![0, 1, 0, 0, 0, 7, 0, 64, 0, 2, 0, 48];
    let mut place = HEADER + RECORD * tables.len();
    for (tag, data) in &tables {
        result.extend(*tag);
        put(&mut result, checksum(data));
        put(&mut result, place);
        put(&mut result, data.len());
        place += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        result.extend(data);
        result.resize(result.len().next_multiple_of(4), 0);
    }
    Some((result, missing))
}

fn checksum(data: &[u8]) -> usize {
    let words = data.chunks(4).map(|word| {
        let mut whole = [0; 4];
        whole[..word.len()].copy_from_slice(word);
        u32::from_be_bytes(whole)
    });
    words.fold(0u32, u32::wrapping_add) as usize
}
