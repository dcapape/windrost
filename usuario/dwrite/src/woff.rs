//! Fonts compressed for web pages: WOFF and WOFF2.

use crate::brotli;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// Ninguna fuente llega a tanto.
const MOST: usize = 64 << 20;

/// A WOFF is the usual file with each table compressed separately.
pub fn unpack(data: &[u8]) -> Option<Vec<u8>> {
    const HEADER: usize = 44;
    const ENTRY: usize = 20;
    let word = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let count = u16::from_be_bytes(data.get(12..14)?.try_into().ok()?);
    let mut plain = directory_header(data.get(4..8)?, count)?;
    let mut bodies: Vec<u8> = Vec::new();
    let start = 12 + 16 * count as usize;
    for number in 0..count as usize {
        let entry = HEADER + number * ENTRY;
        let [offset, packed, length] = [4, 8, 12].map(|at| word(entry + at));
        let (offset, packed, length) = (offset? as usize, packed? as usize, length? as usize);
        let own = data.get(offset..offset.checked_add(packed)?)?;
        if length > MOST || bodies.len() > MOST {
            return None;
        }
        plain.extend(data.get(entry..entry + 4)?);
        plain.extend(data.get(entry + 16..entry + 20)?);
        plain.extend(((start + bodies.len()) as u32).to_be_bytes());
        plain.extend((length as u32).to_be_bytes());
        match packed < length {
            true => {
                let whole = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(own, length);
                let whole = whole.ok().filter(|whole| whole.len() == length)?;
                bodies.extend(whole);
            }
            false => bodies.extend(own),
        }
        bodies.resize(bodies.len().next_multiple_of(4), 0);
    }
    plain.extend(bodies);
    Some(plain)
}

// --- WOFF2 ---

/// The names of the tables that are given by a number.
#[rustfmt::skip]
const KNOWN: [&[u8; 4]; 63] = [
    b"cmap", b"head", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"post", b"cvt ", b"fpgm",
    b"glyf", b"loca", b"prep", b"CFF ", b"VORG", b"EBDT", b"EBLC", b"gasp", b"hdmx", b"kern",
    b"LTSH", b"PCLT", b"VDMX", b"vhea", b"vmtx", b"BASE", b"GDEF", b"GPOS", b"GSUB", b"EBSC",
    b"JSTF", b"MATH", b"CBDT", b"CBLC", b"COLR", b"CPAL", b"SVG ", b"sbix", b"acnt", b"avar",
    b"bdat", b"bloc", b"bsln", b"cvar", b"fdsc", b"feat", b"fmtx", b"fvar", b"gvar", b"hsty",
    b"just", b"lcar", b"mort", b"morx", b"opbd", b"prop", b"trak", b"Zapf", b"Silf", b"Glat",
    b"Gloc", b"Feat", b"Sill",
];

/// Data that is read progressively.
#[derive(Clone, Copy, Default)]
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        let (own, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(own)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.array().map(|[byte]| byte)
    }

    fn word(&mut self) -> Option<u16> {
        self.array().map(u16::from_be_bytes)
    }

    fn long(&mut self) -> Option<u32> {
        self.array().map(u32::from_be_bytes)
    }

    /// `UIntBase128`: seven bits in each byte.
    fn wide(&mut self) -> Option<usize> {
        let mut value = 0u32;
        for at in 0..5 {
            let byte = self.byte()?;
            if at == 0 && byte == 0x80 || value >> 25 != 0 {
                return None;
            }
            value = value << 7 | (byte & 0x7F) as u32;
            if byte & 0x80 == 0 {
                return Some(value as usize);
            }
        }
        None
    }

    /// `255UInt16`: one byte, if it is small.
    fn small(&mut self) -> Option<u16> {
        match self.byte()? {
            253 => self.word(),
            254 => Some(self.byte()? as u16 + 506),
            255 => Some(self.byte()? as u16 + 253),
            own => Some(own as u16),
        }
    }
}

/// A table of the file, and whether it comes transformed to take up less.
struct Entry<'a> {
    name: [u8; 4],
    is_changed: bool,
    length: usize,
    data: &'a [u8],
}

/// A font: its kind, and the tables it uses.
struct Part {
    kind: [u8; 4],
    tables: Vec<usize>,
}

/// The normal file that goes inside a WOFF2: all the tables together and compressed, and the
/// outline ones, transformed.
pub fn unpack_2(data: &[u8]) -> Option<Vec<u8>> {
    const HEADER: usize = 48;
    const COLLECTION: &[u8; 4] = b"ttcf";
    let (header, rest) = data.split_at_checked(HEADER)?;
    let mut header = Reader(&header[4..]);
    let kind = header.array::<4>()?;
    let whole = header.long()? as usize;
    let count = header.word()? as usize;
    header.bytes(2 + 4)?;
    let packed = header.long()? as usize;
    if whole != data.len() || count == 0 {
        return None;
    }
    let mut directory = Reader(rest);
    let mut entries = Vec::with_capacity(count);
    let mut sizes = Vec::with_capacity(count);
    for _ in 0..count {
        let flags = directory.byte()?;
        let name = match KNOWN.get(flags as usize & 0x3F) {
            Some(name) => **name,
            None => directory.array()?,
        };
        // The outlines come transformed unless stated otherwise.
        let is_changed = match &name {
            b"glyf" | b"loca" => flags >> 6 != 3,
            _ => flags >> 6 != 0,
        };
        let length = directory.wide()?;
        let size = if is_changed {
            directory.wide()?
        } else {
            length
        };
        if &name == b"loca" && is_changed && size != 0 {
            return None;
        }
        sizes.push(size);
        entries.push(Entry {
            name,
            is_changed,
            length,
            data: &[],
        });
    }
    let mut parts = Vec::new();
    let mut version = None;
    if &kind == COLLECTION {
        version = Some(directory.long()?);
        for _ in 0..directory.small()? {
            let own = directory.small()?;
            let kind = directory.array()?;
            let tables = (0..own).map(|_| directory.small().map(|table| table as usize));
            let tables = tables.collect::<Option<Vec<_>>>()?;
            if tables.iter().any(|table| *table >= count) {
                return None;
            }
            parts.push(Part { kind, tables });
        }
    } else {
        parts.push(Part {
            kind,
            tables: (0..count).collect(),
        });
    }
    let total = sizes
        .iter()
        .try_fold(0usize, |all, size| all.checked_add(*size))?;
    if total > MOST || parts.is_empty() {
        return None;
    }
    let plain = brotli::unpack(directory.bytes(packed)?, total)?;
    let mut rest = Reader(&plain);
    for (entry, size) in entries.iter_mut().zip(sizes) {
        entry.data = rest.bytes(size)?;
    }
    build(&entries, &parts, version)
}

/// Rebuilds the tables and joins them into a file.
fn build(entries: &[Entry], parts: &[Part], version: Option<u32>) -> Option<Vec<u8>> {
    let mut done: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    for part in parts {
        let find = |name: &[u8; 4]| {
            let mut own = part.tables.iter().copied();
            own.find(|table| &entries[*table].name == name)
        };
        let mut sides = Vec::new();
        if let (Some(shapes), Some(places)) = (find(b"glyf"), find(b"loca")) {
            if entries[shapes].is_changed != entries[places].is_changed {
                return None;
            }
            if entries[shapes].is_changed {
                let made = outlines(entries[shapes].data)?;
                if made.places.len() != entries[places].length {
                    return None;
                }
                sides = made.sides;
                done.insert(shapes, made.shapes);
                done.insert(places, made.places);
            }
        }
        if let Some(widths) = find(b"hmtx")
            && entries[widths].is_changed
        {
            let header = entries[find(b"hhea")?].data;
            let count = u16::from_be_bytes(header.get(34..36)?.try_into().ok()?);
            done.insert(
                widths,
                advances(entries[widths].data, count as usize, &sides)?,
            );
        }
        // The others cannot be transformed.
        for &table in &part.tables {
            if entries[table].is_changed && !done.contains_key(&table) {
                return None;
            }
        }
    }
    let table = |at: usize| match done.get(&at) {
        Some(made) => &made[..],
        None => entries[at].data,
    };
    const ENTRY: usize = 16;
    let header = version.map_or(0, |version| {
        12 + parts.len() * 4 + if version >> 16 == 2 { 12 } else { 0 }
    });
    let sizes = parts.iter().map(|part| 12 + part.tables.len() * ENTRY);
    let mut end = header + sizes.sum::<usize>();
    // Where each table goes. The ones shared by several fonts go once.
    let mut places = BTreeMap::new();
    for part in parts {
        for &at in &part.tables {
            places.entry(at).or_insert_with(|| {
                let start = end;
                end += table(at).len().next_multiple_of(4);
                start
            });
        }
    }
    let mut file = Vec::with_capacity(end);
    if let Some(version) = version {
        file.extend(b"ttcf");
        file.extend(version.to_be_bytes());
        file.extend((parts.len() as u32).to_be_bytes());
        let mut start = header;
        for part in parts {
            file.extend((start as u32).to_be_bytes());
            start += 12 + part.tables.len() * ENTRY;
        }
        // The ones that would carry a signature: it is no longer valid.
        file.resize(header, 0);
    }
    for part in parts {
        let count = part.tables.len() as u16;
        file.extend(directory_header(&part.kind, count)?);
        for at in sorted(part, entries) {
            let data = table(at);
            file.extend(entries[at].name);
            for value in [
                sum(&entries[at].name, data),
                places[&at] as u32,
                data.len() as u32,
            ] {
                file.extend(value.to_be_bytes());
            }
        }
    }
    let mut order: Vec<(usize, usize)> = places.iter().map(|(at, place)| (*place, *at)).collect();
    order.sort_unstable();
    for (place, at) in order {
        file.resize(place, 0);
        file.extend(table(at));
    }
    file.resize(end, 0);
    // The checksum of the whole file, which goes inside it.
    if version.is_none() {
        const WHOLE: u32 = 0xB1B0_AFBA;
        const PLACE: usize = 8;
        let head = part_of(&parts[0], entries, b"head")?;
        let place = places[&head] + PLACE;
        file.get_mut(place..place + 4)?.fill(0);
        let whole = WHOLE.wrapping_sub(sum(b"todo", &file));
        file[place..place + 4].copy_from_slice(&whole.to_be_bytes());
    }
    Some(file)
}

fn part_of(part: &Part, entries: &[Entry], name: &[u8; 4]) -> Option<usize> {
    let mut own = part.tables.iter().copied();
    own.find(|table| &entries[*table].name == name)
}

/// The tables of a font, sorted by name.
fn sorted(part: &Part, entries: &[Entry]) -> Vec<usize> {
    let mut tables = part.tables.clone();
    tables.sort_by_key(|table| entries[*table].name);
    tables
}

/// The checksum of a table. That of `head` is computed without the one of the whole file, which
/// goes inside.
fn sum(name: &[u8; 4], data: &[u8]) -> u32 {
    let (words, rest) = data.as_chunks::<4>();
    let mut last = [0; 4];
    last[..rest.len()].copy_from_slice(rest);
    let words = words.iter().chain([&last]).enumerate();
    words.fold(0u32, |sum, (at, word)| match name {
        b"head" if at == 2 => sum,
        _ => sum.wrapping_add(u32::from_be_bytes(*word)),
    })
}

/// What goes before the list of tables.
fn directory_header(kind: &[u8], count: u16) -> Option<Vec<u8>> {
    let mut header = kind.to_vec();
    let power = count.checked_ilog2()?;
    let range = 16 << power;
    let rest = count.checked_mul(16)?.checked_sub(range)?;
    for value in [count, range, power as u16, rest] {
        header.extend(value.to_be_bytes());
    }
    Some(header)
}

/// The advance of each glyph. The left side bearing may be missing: it is where the drawing starts.
fn advances(data: &[u8], count: usize, sides: &[i16]) -> Option<Vec<u8>> {
    let mut data = Reader(data);
    let missing = data.byte()?;
    if missing & !3 != 0 || missing == 0 || count == 0 || count > sides.len() {
        return None;
    }
    let widths = data.bytes(count * 2)?;
    let mut place = |at: usize| {
        let bit = if at < count { 1 } else { 2 };
        match missing & bit {
            0 => data.array::<2>(),
            _ => Some(sides[at].to_be_bytes()),
        }
    };
    let mut table = Vec::with_capacity((count + sides.len()) * 2);
    for at in 0..sides.len() {
        table.extend(widths.get(at * 2..at * 2 + 2).unwrap_or(&[]));
        table.extend(place(at)?);
    }
    Some(table)
}

/// The outline tables, now normal, and where each drawing starts.
struct Outlines {
    shapes: Vec<u8>,
    places: Vec<u8>,
    sides: Vec<i16>,
}

/// Each part of the outlines comes separately, since they compress better that way.
struct Streams<'a> {
    counts: Reader<'a>,
    flags: Reader<'a>,
    points: Reader<'a>,
    composites: Reader<'a>,
    boxes: Reader<'a>,
    instructions: Reader<'a>,
}

fn outlines(data: &[u8]) -> Option<Outlines> {
    let mut rest = Reader(data);
    rest.word()?;
    let options = rest.word()?;
    let count = rest.word()? as usize;
    let is_long = rest.word()? != 0;
    let mut sizes = [0; 7];
    for size in &mut sizes {
        *size = rest.long()? as usize;
    }
    let mut next = |at: usize| rest.bytes(sizes[at]).map(Reader);
    let mut contours = next(0)?;
    let mut streams = Streams {
        counts: next(1)?,
        flags: next(2)?,
        points: next(3)?,
        composites: next(4)?,
        boxes: next(5)?,
        instructions: next(6)?,
    };
    let boxed = streams.boxes.bytes(count.div_ceil(32) * 4)?;
    let overlaps = match options & 1 {
        0 => &[],
        _ => rest.bytes(count.div_ceil(8))?,
    };
    let is_set = |bits: &[u8], at: usize| {
        bits.get(at / 8)
            .is_some_and(|byte| byte << (at % 8) & 0x80 != 0)
    };
    let mut made = Outlines {
        shapes: Vec::new(),
        places: Vec::new(),
        sides: Vec::with_capacity(count),
    };
    for glyph in 0..=count {
        let place = made.shapes.len();
        match is_long {
            true => made.places.extend((place as u32).to_be_bytes()),
            false => made
                .places
                .extend(u16::try_from(place / 2).ok()?.to_be_bytes()),
        }
        if glyph == count {
            break;
        }
        let own = contours.word()?;
        let bounds = match is_set(boxed, glyph) {
            true => Some(streams.boxes.array::<8>()?),
            false => None,
        };
        let side = match own {
            // With no drawing.
            0 if bounds.is_some() => return None,
            0 => 0,
            0xFFFF => streams.composite(bounds?, &mut made.shapes)?,
            _ => streams.simple(own, bounds, is_set(overlaps, glyph), &mut made.shapes)?,
        };
        made.sides.push(side);
        if made.shapes.len() > MOST {
            return None;
        }
        made.shapes.resize(made.shapes.len().next_multiple_of(4), 0);
    }
    Some(made)
}

fn left_of(bounds: [u8; 8]) -> i16 {
    i16::from_be_bytes([bounds[0], bounds[1]])
}

impl Streams<'_> {
    fn instructions(&mut self, target: &mut Vec<u8>) -> Option<()> {
        let count = self.points.small()?;
        target.extend(count.to_be_bytes());
        target.extend(self.instructions.bytes(count as usize)?);
        Some(())
    }

    /// One made out of others.
    fn composite(&mut self, bounds: [u8; 8], target: &mut Vec<u8>) -> Option<i16> {
        const WORDS: u16 = 1;
        const SCALE: u16 = 8;
        const MORE: u16 = 0x20;
        const TWO_SCALES: u16 = 0x40;
        const MATRIX: u16 = 0x80;
        const INSTRUCTIONS: u16 = 0x100;
        target.extend([0xFF; 2]);
        target.extend(bounds);
        let mut has_instructions = false;
        loop {
            let flags = self.composites.word()?;
            has_instructions |= flags & INSTRUCTIONS != 0;
            let mut size = 2 + if flags & WORDS != 0 { 4 } else { 2 };
            size += match flags {
                _ if flags & SCALE != 0 => 2,
                _ if flags & TWO_SCALES != 0 => 4,
                _ if flags & MATRIX != 0 => 8,
                _ => 0,
            };
            target.extend(flags.to_be_bytes());
            target.extend(self.composites.bytes(size)?);
            if flags & MORE == 0 {
                break;
            }
        }
        if has_instructions {
            self.instructions(target)?;
        }
        Some(left_of(bounds))
    }

    /// One with its own outlines.
    fn simple(
        &mut self,
        contours: u16,
        bounds: Option<[u8; 8]>,
        is_overlapped: bool,
        target: &mut Vec<u8>,
    ) -> Option<i16> {
        let mut ends = Vec::new();
        let mut count = 0u16;
        for _ in 0..contours {
            count = count.checked_add(self.counts.small()?)?;
            ends.extend(count.checked_sub(1)?.to_be_bytes());
        }
        let mut points = Vec::with_capacity(count as usize);
        for _ in 0..count {
            points.push(self.point()?);
        }
        let bounds = bounds.unwrap_or_else(|| {
            let (mut x, mut y) = (0i32, 0i32);
            let [mut least, mut most] = [[i32::MAX; 2], [i32::MIN; 2]];
            for (dx, dy, _) in &points {
                x += dx;
                y += dy;
                least = [least[0].min(x), least[1].min(y)];
                most = [most[0].max(x), most[1].max(y)];
            }
            if points.is_empty() {
                (least, most) = ([0; 2], [0; 2]);
            }
            let mut bytes = [0; 8];
            let sides = [least[0], least[1], most[0], most[1]];
            for (side, value) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(sides) {
                *side = (value as i16).to_be_bytes();
            }
            bytes
        });
        target.extend(contours.to_be_bytes());
        target.extend(bounds);
        target.extend(ends);
        self.instructions(target)?;
        encode(&points, is_overlapped, target);
        Some(left_of(bounds))
    }

    /// How far it moves to the next point, and whether it is on the curve. The less it is, the less
    /// it takes up.
    fn point(&mut self) -> Option<(i32, i32, bool)> {
        let flag = self.flags.byte()?;
        let is_on = flag & 0x80 == 0;
        let own = (flag & 0x7F) as i32;
        let mut next = || self.points.byte().map(|byte| byte as i32);
        let (x, y) = match own {
            0..10 => (0, ((own & 14) << 7) + next()?),
            10..20 => ((((own - 10) & 14) << 7) + next()?, 0),
            20..84 => {
                let (high, low) = (own - 20, next()?);
                let x = 1 + (high & 0x30) + (low >> 4);
                (x, 1 + ((high & 0x0C) << 2) + (low & 0x0F))
            }
            84..120 => {
                let high = own - 84;
                let x = 1 + ((high / 12) << 8) + next()?;
                (x, 1 + (((high % 12) >> 2) << 8) + next()?)
            }
            120..124 => {
                let (first, middle) = (next()?, next()?);
                let x = (first << 4) + (middle >> 4);
                (x, ((middle & 0x0F) << 8) + next()?)
            }
            _ => {
                let x = (next()? << 8) + next()?;
                (x, (next()? << 8) + next()?)
            }
        };
        let signed = |value: i32, bit: i32| if bit & 1 == 1 { value } else { -value };
        Some(match own {
            0..10 => (0, signed(y, own), is_on),
            10..20 => (signed(x, own), 0, is_on),
            _ => (signed(x, own), signed(y, own >> 1), is_on),
        })
    }
}

/// The points as they go in `glyf`: first what each one is like, then the horizontal part and then
/// the vertical part.
fn encode(points: &[(i32, i32, bool)], is_overlapped: bool, target: &mut Vec<u8>) {
    const ON: u8 = 1;
    const SHORT: u8 = 2;
    const REPEATED: u8 = 8;
    const SAME: u8 = 16;
    const OVERLAPPED: u8 = 0x40;
    let mut sides = [Vec::new(), Vec::new()];
    // The place of the last one, and how many more times it appears.
    let mut last: Option<(usize, u8, u8)> = None;
    for (number, (dx, dy, is_on)) in points.iter().enumerate() {
        let mut flag = if *is_on { ON } else { 0 };
        if number == 0 && is_overlapped {
            flag |= OVERLAPPED;
        }
        for (axis, value) in [*dx, *dy].into_iter().enumerate() {
            match value {
                0 => flag |= SAME << axis,
                -255..256 => {
                    flag |= SHORT << axis;
                    flag |= if value > 0 { SAME << axis } else { 0 };
                    sides[axis].push(value.unsigned_abs() as u8);
                }
                _ => sides[axis].extend((value as i16).to_be_bytes()),
            }
        }
        match &mut last {
            Some((place, own, times)) if *own == flag && *times < 255 => {
                if *times == 0 {
                    target[*place] |= REPEATED;
                    target.push(0);
                }
                *times += 1;
                target[*place + 1] = *times;
            }
            _ => {
                last = Some((target.len(), flag, 0));
                target.push(flag);
            }
        }
    }
    let [across, down] = sides;
    target.extend(across);
    target.extend(down);
}
