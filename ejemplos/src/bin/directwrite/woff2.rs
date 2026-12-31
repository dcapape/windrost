//! WOFF2 fonts: they are made right here, with the tables of one of those of windrost.

use super::*;
use crate::made::{Made, collection_of, glyphs};

/// The tables of a font, truly compressed with Brotli. They are made with `directwrite.exe
/// woff2-raw` and, with the file that comes out, any compressor.
const PACKED: &[u8] = include_bytes!("selawik.br");

/// The names that are given by a number, up to the last one needed.
const KNOWN: &str = "cmapheadhheahmtxmaxpnameOS/2postcvt fpgmglyflocaprepCFF VORGEBDTEBLCgasphdmxkern\
    LTSHPCLTVDMXvheavmtxBASEGDEFGPOSGSUB";

const TEXT: &str = "The quick brown fox jumps over the lazy dog, and then the other foxes, which are \
    not as quick, return to the forest. This information is available for all the people of the \
    United States, and the first of these is the most important: “According to the government”. ";

/// `UIntBase128`.
fn wide(value: usize) -> Vec<u8> {
    let mut bytes = vec![(value & 0x7F) as u8];
    let mut rest = value >> 7;
    while rest > 0 {
        bytes.insert(0, (rest & 0x7F) as u8 | 0x80);
        rest >>= 7;
    }
    bytes
}

/// `255UInt16`.
fn small(value: u16) -> Vec<u8> {
    match value {
        0..253 => vec![value as u8],
        253..506 => vec![255, (value - 253) as u8],
        506..762 => vec![254, (value - 506) as u8],
        _ => [vec![253], value.to_be_bytes().to_vec()].concat(),
    }
}

/// What it moves to reach a point: what kind it is, and the rest.
fn point(dx: i32, dy: i32, is_on: bool) -> (u8, Vec<u8>) {
    let on = if is_on { 0 } else { 128 };
    let (x, y) = (dx.abs(), dy.abs());
    let (right, up) = ((dx > 0) as i32, (dy > 0) as i32);
    let both = right + up * 2;
    let (kind, bytes) = if dx == 0 && y < 1280 {
        (((y & 0xF00) >> 7) + up, vec![y])
    } else if dy == 0 && x < 1280 {
        (10 + ((x & 0xF00) >> 7) + right, vec![x])
    } else if x < 65 && y < 65 {
        let (x, y) = (x - 1, y - 1);
        let kind = 20 + (x & 0x30) + ((y & 0x30) >> 2) + both;
        (kind, vec![(x & 15) << 4 | y & 15])
    } else if x < 769 && y < 769 && x > 0 && y > 0 {
        let (x, y) = (x - 1, y - 1);
        (84 + 12 * (x >> 8) + ((y >> 8) << 2) + both, vec![x, y])
    } else if x < 4096 && y < 4096 {
        (120 + both, vec![x >> 4, (x & 15) << 4 | y >> 8, y])
    } else {
        (124 + both, vec![x >> 8, x, y >> 8, y])
    };
    let bytes = bytes.into_iter().map(|byte| byte as u8);
    (on + kind as u8, bytes.collect())
}

/// The outline table, with each thing kept apart.
fn outlines(font: &Made, boxes_kept: bool) -> Vec<u8> {
    let (shapes, places) = (font.get(b"glyf"), font.get(b"loca"));
    let is_long = font.get(b"head")[51] == 1;
    let word = |data: &[u8], at: usize| u16::from_be_bytes([data[at], data[at + 1]]);
    let place = |at: usize| match is_long {
        true => (word(places, at * 4) as usize) << 16 | word(places, at * 4 + 2) as usize,
        false => word(places, at * 2) as usize * 2,
    };
    let count = font.count() as usize;
    let mut streams: [Vec<u8>; 7] = Default::default();
    let mut boxed = vec![0u8; count.div_ceil(32) * 4];
    let mut bounds = Vec::new();
    for glyph in 0..count {
        let data = &shapes[place(glyph)..place(glyph + 1)];
        let Some(contours) = data.get(..2) else {
            streams[0].extend([0; 2]);
            continue;
        };
        streams[0].extend(contours);
        let is_composite = contours[0] == 0xFF;
        if is_composite || boxes_kept && glyph % 3 == 0 {
            boxed[glyph / 8] |= 0x80 >> (glyph % 8);
            bounds.extend(&data[2..10]);
        }
        let mut at = 10;
        if is_composite {
            let mut has_instructions = false;
            loop {
                let flags = word(data, at);
                has_instructions |= flags & 0x100 != 0;
                let mut size = 4 + if flags & 1 != 0 { 4 } else { 2 };
                size += match flags & 0xC8 {
                    8 => 2,
                    0x40 => 4,
                    0x80 => 8,
                    _ => 0,
                };
                streams[4].extend(&data[at..at + size]);
                at += size;
                if flags & 0x20 == 0 {
                    break;
                }
            }
            if has_instructions {
                let length = word(data, at);
                streams[3].extend(small(length));
                streams[6].extend(&data[at + 2..at + 2 + length as usize]);
            }
            continue;
        }
        let mut before = 0;
        for _ in 0..word(contours, 0) {
            let end = word(data, at) + 1;
            streams[1].extend(small(end - before));
            before = end;
            at += 2;
        }
        let length = word(data, at) as usize;
        let own = &data[at + 2..at + 2 + length];
        at += 2 + length;
        let mut flags = Vec::new();
        while flags.len() < before as usize {
            let flag = data[at];
            at += 1;
            let times = if flag & 8 != 0 {
                at += 1;
                data[at - 1]
            } else {
                0
            };
            flags.extend(std::iter::repeat_n(flag, times as usize + 1));
        }
        let mut sides = [0, 1].map(|axis| {
            let own = flags.iter().map(|flag| {
                let (short, same) = (flag >> (1 + axis) & 1, flag >> (4 + axis) & 1);
                match (short, same) {
                    (0, 1) => 0,
                    (0, _) => {
                        at += 2;
                        word(data, at - 2) as i16 as i32
                    }
                    (_, same) => {
                        at += 1;
                        data[at - 1] as i32 * if same == 1 { 1 } else { -1 }
                    }
                }
            });
            own.collect::<Vec<i32>>().into_iter()
        });
        for flag in &flags {
            let [dx, dy] = [0, 1].map(|axis| sides[axis].next().unwrap());
            let (kind, bytes) = point(dx, dy, flag & 1 == 1);
            streams[2].push(kind);
            streams[3].extend(bytes);
        }
        streams[3].extend(small(length as u16));
        streams[6].extend(own);
    }
    streams[5] = [boxed, bounds].concat();
    let mut table = vec![0; 4];
    table.extend((count as u16).to_be_bytes());
    table.extend((is_long as u16).to_be_bytes());
    for stream in &streams {
        table.extend((stream.len() as u32).to_be_bytes());
    }
    table.extend(streams.concat());
    table
}

/// How far each letter advances, without its left side bearing.
fn widths(font: &Made) -> Vec<u8> {
    let header = font.get(b"hhea");
    let count = u16::from_be_bytes([header[34], header[35]]) as usize;
    let mut table = vec![3];
    for own in font.get(b"hmtx")[..count * 4].chunks(4) {
        table.extend(&own[..2]);
    }
    table
}

/// A Brotli that carries everything as is.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut packed = Vec::new();
    // The window takes one bit, and with it the first piece starts.
    let mut shift = 1;
    for part in data.chunks(1 << 16) {
        // It is not the last one, four parts of length, and uncompressed.
        let header = ((part.len() as u32 - 1) << 3 | 1 << 19) << shift;
        packed.extend(&header.to_le_bytes()[..(20 + shift as usize).div_ceil(8)]);
        packed.extend(part);
        shift = 0;
    }
    packed.push(3);
    packed
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    /// All the tables as they are.
    Same,
    /// With the outlines and the advances transformed.
    Changed,
    /// The same, and with the boxes of some letters.
    Boxed,
}

/// The file, and what it carries compressed.
fn pack(font: &Made, how: How, given: Option<&[u8]>) -> (Vec<u8>, Vec<u8>) {
    let (mut directory, mut stream) = (Vec::new(), Vec::new());
    let mut plain = 12;
    let others = font.tables().filter(|(name, _)| *name != b"loca");
    // `loca` always goes right after `glyf`.
    let ordered = others.flat_map(|(name, data)| match name {
        b"glyf" => vec![(name, data), (b"loca", font.get(b"loca"))],
        _ => vec![(name, data)],
    });
    let mut count = 0u16;
    for (name, data) in ordered {
        count += 1;
        let changed = match name {
            b"glyf" if how != How::Same => Some(outlines(font, how == How::Boxed)),
            b"loca" if how != How::Same => Some(Vec::new()),
            b"hmtx" if how != How::Same => Some(widths(font)),
            _ => None,
        };
        let version = match (name, &changed) {
            (b"glyf" | b"loca", None) => 3,
            (b"hmtx", Some(_)) => 1,
            _ => 0,
        };
        match KNOWN.as_bytes().chunks(4).position(|own| own == name) {
            Some(at) => directory.push(at as u8 | version << 6),
            None => {
                directory.push(63);
                directory.extend(name);
            }
        }
        directory.extend(wide(data.len()));
        if let Some(changed) = &changed {
            directory.extend(wide(changed.len()));
        }
        stream.extend(changed.as_deref().unwrap_or(data));
        plain += 16 + data.len().next_multiple_of(4);
    }
    let packed = given.map_or_else(|| stored(&stream), <[u8]>::to_vec);
    let mut file = b"wOF2".to_vec();
    file.extend(font.version());
    let whole = (48 + directory.len() + packed.len()).next_multiple_of(4);
    file.extend((whole as u32).to_be_bytes());
    file.extend(count.to_be_bytes());
    file.extend([0; 2]);
    file.extend((plain as u32).to_be_bytes());
    file.extend((packed.len() as u32).to_be_bytes());
    file.extend([0, 1, 0, 0]);
    file.extend([0; 20]);
    file.extend(directory);
    file.extend(packed);
    file.resize(whole, 0);
    (file, stream)
}

fn hash(data: &[u8]) -> u32 {
    data.iter().fold(0x811C_9DC5, |hash, byte| {
        (hash ^ *byte as u32).wrapping_mul(0x0100_0193)
    })
}

/// What the system gives when unpacking it.
unsafe fn unpacked(factory: Object, packed: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let mut stream: Object = ptr::null_mut();
        let status = call!(factory, 47, u32: 2, *const u8: packed.as_ptr(),
            u32: packed.len() as u32, *mut Object: &mut stream => i32);
        println!("  contesta {status:#x} {}", stream.is_null());
        if stream.is_null() {
            return None;
        }
        let mut size = 0u64;
        call!(stream, 5, *mut u64: &mut size => i32);
        let (mut start, mut context) = (ptr::null::<u8>(), ptr::null_mut());
        let status = call!(stream, 3, *mut *const u8: &mut start, u64: 0, u64: size,
            *mut Object: &mut context => i32);
        assert!(status >= 0, "{status:#x}");
        Some(std::slice::from_raw_parts(start, size as usize).to_vec())
    }
}

fn tables(file: &[u8]) {
    let word = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap());
    println!(
        "  ocupa {}, suma {:#x}: {:02x?}",
        file.len(),
        hash(file),
        &file[..12]
    );
    for at in 0..u16::from_be_bytes([file[4], file[5]]) as usize {
        let entry = 12 + at * 16;
        let (sum, place, length) = (word(entry + 4), word(entry + 8), word(entry + 12));
        let data = &file[place as usize..(place + length) as usize];
        let name = String::from_utf8_lossy(&file[entry..entry + 4]);
        println!(
            "    {name} {sum:#x} en {place}: {length}, {:#x}",
            hash(data)
        );
    }
}

unsafe fn letters(factory: Object, files: Vec<Vec<u8>>) {
    unsafe {
        let collection = collection_of(factory, &files);
        let face = face(collection, "Selawik", 400, 0);
        let own = glyphs(face, "AgÁHB");
        let advances = [20.0f32; 5];
        let run = GlyphRun {
            face,
            size: 20.0,
            count: 5,
            glyphs: own.as_ptr(),
            advances: advances.as_ptr(),
            offsets: ptr::null(),
            is_sideways: 0,
            level: 0,
        };
        let mut metrics = [[0i32; 7]; 5];
        call!(face, 10, *const u16: own.as_ptr(), u32: 5, *mut [i32; 7]: metrics.as_mut_ptr(),
            i32: 0 => i32);
        println!("  {own:?} {metrics:?}");
        crate::analyze::run_outline(&run);
    }
}

fn font(folder: &str) -> Made {
    let mut font = Made::read(&format!("{folder}\\selawk.ttf"));
    font.put(b"TEXT", TEXT.repeat(3).into_bytes());
    font
}

/// What has to be compressed for `PACKED`.
pub fn raw(folder: &str, target: &str) {
    let (_, stream) = pack(&font(folder), How::Changed, None);
    fs::write(target, stream).expect("no se puede escribir");
}

pub unsafe fn run(factory: Object, folder: &str) {
    let font = font(folder);
    unsafe {
        for (name, how, given) in [
            ("tal cual", How::Same, None),
            ("cambiada", How::Changed, None),
            ("con cajas", How::Boxed, None),
            ("comprimida", How::Changed, Some(PACKED)),
        ] {
            println!("{name}");
            let (packed, _) = pack(&font, how, given);
            let Some(file) = unpacked(factory, &packed) else {
                continue;
            };
            tables(&file);
            letters(factory, vec![file]);
        }
        println!("rotas");
        let (packed, _) = pack(&font, How::Changed, Some(PACKED));
        for (at, value) in [
            (0, b'W'),
            (3, b'F'),
            (8, 1),
            (13, 0),
            (23, 1),
            (48, 63),
            (49, 0x80),
        ] {
            let mut broken = packed.clone();
            broken[at] = value;
            println!(" {at} {value}");
            unpacked(factory, &broken);
        }
        for length in [0, 40, 60, packed.len() - 200] {
            println!(" hasta {length}");
            unpacked(factory, &packed[..length]);
        }
    }
}

/// A compressed font, to serve it.
pub fn packed(folder: &str) -> Vec<u8> {
    pack(&font(folder), How::Changed, Some(PACKED)).0
}
