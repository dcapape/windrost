//! Color letters: their palettes, the layers they are split into and the drawings they carry inside
//! the file.

use super::*;
use crate::made::{Made, collection_of, glyphs};

/// `DWRITE_COLOR_GLYPH_RUN1`.
#[repr(C)]
struct Layer {
    run: GlyphRun,
    description: *const Description,
    origin: [f32; 2],
    color: [f32; 4],
    /// Up to where `DWRITE_COLOR_GLYPH_RUN` ends.
    palette: [u16; 4],
    format: u32,
    measuring: u32,
}

const TEXT: &str = "HagHl";

/// A PNG of a single color, uncompressed.
fn picture(width: u32, height: u32) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..height {
        raw.push(0);
        raw.extend([255, 128, 0, 255].repeat(width as usize));
    }
    let mut data = vec![0x78, 1, 1];
    data.extend((raw.len() as u16).to_le_bytes());
    data.extend((!raw.len() as u16).to_le_bytes());
    data.extend(&raw);
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), byte| {
        let a = (a + *byte as u32) % 65521;
        (a, (b + a) % 65521)
    });
    data.extend((b << 16 | a).to_be_bytes());
    let mut header = [width, height].map(u32::to_be_bytes).concat();
    header.extend([8, 6, 0, 0, 0]);
    let mut file = b"\x89PNG\r\n\x1A\n".to_vec();
    for (name, body) in [(b"IHDR", header), (b"IDAT", data), (b"IEND", Vec::new())] {
        file.extend((body.len() as u32).to_be_bytes());
        let mut whole = name.to_vec();
        whole.extend(&body);
        let sum = sum_of(&whole);
        file.extend(whole);
        file.extend((!sum).to_be_bytes());
    }
    file
}

/// A `gzip` that carries it as is, uncompressed.
fn packed_of(data: &[u8]) -> Vec<u8> {
    let mut file = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255, 1];
    let length = data.len() as u16;
    file.extend(length.to_le_bytes());
    file.extend((!length).to_le_bytes());
    file.extend(data);
    file.extend((!sum_of(data)).to_le_bytes());
    file.extend((length as u32).to_le_bytes());
    file
}

fn sum_of(data: &[u8]) -> u32 {
    data.iter().fold(!0u32, |sum, byte| {
        (0..8).fold(sum ^ *byte as u32, |sum, _| {
            sum >> 1 ^ if sum & 1 == 1 { 0xEDB8_8320 } else { 0 }
        })
    })
}

/// The fonts: with layers, with SVG drawings, with images of both kinds, and with nothing.
unsafe fn fonts(factory: Object, folder: &str) -> Vec<(&'static str, Object)> {
    unsafe {
        let path = format!("{folder}\\Cousine-Regular.ttf");
        let plain = face(collection(factory, folder), "Cousine", 400, 0);
        let own = glyphs(plain, "HAgl");
        let [h, a, g] = [own[0], own[1], own[2]];
        let mut layers = Made::read(&path);
        layers.add_colors(
            &[(g, &[(g, 0xFFFF)]), (h, &[(h, 0), (a, 2), (own[3], 1)])],
            &[
                &[[255, 0, 0, 255], [0, 255, 0, 128], [10, 20, 30, 255]],
                &[[0, 0, 255, 255], [1, 2, 3, 4], [51, 102, 153, 204]],
            ],
        );
        let mut svg = Made::read(&path);
        svg.add_svg(&[
            (
                g,
                g,
                b"<svg xmlns='http://www.w3.org/2000/svg'><g id='glyph'/></svg>",
            ),
            (
                h,
                h + 1,
                b"<svg xmlns='http://www.w3.org/2000/svg' id='dos'/>",
            ),
        ]);
        let pictures = [(20, picture(10, 14)), (40, picture(20, 28))];
        let mut apple = Made::read(&path);
        apple.add_pictures(h, &pictures);
        let mut google = Made::read(&path);
        google.add_bitmaps(h, &pictures);
        let packed = "<svg id='comprimido'/>";
        let mut gzip = Made::read(&path);
        gzip.add_svg(&[(h, h, &packed_of(packed.as_bytes()))]);
        let mut all = Made::read(&path);
        all.add_colors(&[(h, &[(h, 0), (a, 0)])], &[&[[1, 2, 3, 4]]]);
        all.add_svg(&[
            (g, h.max(g), b"<svg/>"),
            (a.max(h) + 40, 200, b"<svg id='tres'/>"),
        ]);
        all.add_pictures(a, &pictures);
        let mut other = Made::read(&format!("{folder}\\selawk.ttf"));
        let own = glyphs(face(collection(factory, folder), "Selawik", 400, 0), "Hg");
        other.add_colors(
            &[(own[1], &[(own[1], 0)]), (own[0], &[(own[0], 0)])],
            &[&[[1, 2, 3, 255]]],
        );
        let made = [
            ("con capas", layers),
            ("con SVG", svg),
            ("con sbix", apple),
            ("con CBDT", google),
            ("con SVG comprimido", gzip),
            ("con todo", all),
            ("con otra letra", other),
            ("sin nada", Made::read(&path)),
        ];
        let all = made.into_iter().map(|(name, font)| {
            let collection = collection_of(factory, &[font.whole()]);
            (name, collection)
        });
        all.collect()
    }
}

unsafe fn palettes(face: Object) {
    unsafe {
        println!(
            "  de colores {}, paletas {} de {}",
            call!(face, 30, => i32),
            call!(face, 31, => u32),
            call!(face, 32, => u32)
        );
        for (palette, first, count) in [(0, 0, 3), (1, 1, 2), (2, 0, 1), (0, 2, 2), (0, 3, 0)] {
            let mut colors = [[9f32; 4]; 3];
            let status = call!(face, 33, u32: palette, u32: first, u32: count,
                *mut [f32; 4]: colors.as_mut_ptr() => i32);
            println!("  paleta {palette} {first} {count}: {status:#x} {colors:.3?}");
        }
    }
}

unsafe fn told(layer: &Layer, is_whole: bool) {
    unsafe {
        let run = &layer.run;
        let count = run.count as usize;
        let list = |list: *const f32| match list.is_null() {
            true => "-".to_string(),
            false => format!("{:.2?}", std::slice::from_raw_parts(list, count)),
        };
        println!(
            "    en {:.2?}, color {:.3?} {:#x}: {:?} {} {} de {}, nivel {}, tumbado {}",
            layer.origin,
            layer.color,
            layer.palette[0],
            std::slice::from_raw_parts(run.glyphs, count),
            list(run.advances),
            list(run.offsets.cast()),
            run.size,
            run.level,
            run.is_sideways,
        );
        if let Some(own) = layer.description.as_ref() {
            println!("      texto desde {}: {}", own.start, own.length);
        }
        if is_whole {
            println!(
                "      formato {:#x}, medida {}",
                layer.format, layer.measuring
            );
        }
    }
}

unsafe fn split(factory: Object, face: Object) {
    let units: Vec<u16> = TEXT.encode_utf16().collect();
    let map = [0u16, 1, 2, 3, 4];
    let name = [0u16];
    let description = Description {
        locale: name.as_ptr(),
        text: units.as_ptr(),
        length: 5,
        map: map.as_ptr(),
        start: 7,
    };
    unsafe {
        let own = glyphs(face, TEXT);
        let advances = [10.0f32, 11.0, 12.0, 13.0, 14.0];
        let offsets = [
            [1.0f32, 0.0],
            [0.0, 2.0],
            [0.0, 0.0],
            [3.0, 4.0],
            [0.0, 0.0],
        ];
        let matrix = [2.0f32, 0.0, 0.0, 2.0, 5.0, 6.0];
        for (count, level, is_sideways, has_places, palette, has_matrix) in [
            (5, 0, 0, true, 0, false),
            (5, 0, 0, false, 1, true),
            (5, 1, 0, true, 0, false),
            (5, 0, 1, true, 1, false),
            (5, 0, 0, true, 7, false),
            (5, 0, 0, true, 0xFFFF, false),
            (0, 0, 0, true, 0, false),
        ] {
            let run = GlyphRun {
                face,
                size: 20.0,
                count,
                glyphs: own.as_ptr(),
                advances: if has_places {
                    advances.as_ptr()
                } else {
                    ptr::null()
                },
                offsets: if has_places {
                    offsets.as_ptr()
                } else {
                    ptr::null()
                },
                is_sideways,
                level,
            };
            let matrix = if has_matrix {
                &raw const matrix
            } else {
                ptr::null()
            };
            let description = if has_places {
                &raw const description
            } else {
                ptr::null()
            };
            let mut layers: Object = ptr::null_mut();
            let status = call!(factory, 28, f32: 100.0, f32: 200.0, *const GlyphRun: &run,
                *const Description: description, u32: 0, *const [f32; 6]: matrix, u32: palette,
                *mut Object: &mut layers => i32);
            println!("  tramo {count} {level} {is_sideways} {has_places} {palette}: {status:#x}");
            each(layers, false);
        }
        for (text, formats, has_advances, level) in [
            ("aHg", 0xFFu32, true, 0),
            ("HgH", 0xFF, true, 0),
            ("HgH", 0xFE, true, 0),
            ("aHAgH", 0xFF, false, 1),
            ("la", 0xFF, true, 0),
        ] {
            let own = glyphs(face, text);
            let run = GlyphRun {
                face,
                size: 20.0,
                count: own.len() as u32,
                glyphs: own.as_ptr(),
                advances: if has_advances {
                    advances.as_ptr()
                } else {
                    ptr::null()
                },
                offsets: ptr::null(),
                is_sideways: 0,
                level,
            };
            let mut layers: Object = ptr::null_mut();
            let status = call!(factory, 40, [f32; 2]: [100.0, 200.0], *const GlyphRun: &run,
                *const Description: ptr::null(), u32: formats, u32: 1,
                *const [f32; 6]: ptr::null(), u32: 0, *mut Object: &mut layers => i32);
            println!("  «{text}» {formats:#x} {has_advances} {level}: {status:#x}");
            each(layers, true);
        }
        for formats in [0u32, 1, 4, 5, 7, 8, 0x10, 0xFF] {
            let run = GlyphRun {
                face,
                size: 20.0,
                count: 5,
                glyphs: own.as_ptr(),
                advances: advances.as_ptr(),
                offsets: offsets.as_ptr(),
                is_sideways: 0,
                level: 0,
            };
            let mut layers: Object = ptr::null_mut();
            let status = call!(factory, 40, [f32; 2]: [100.0, 200.0], *const GlyphRun: &run,
                *const Description: &description, u32: formats, u32: 0,
                *const [f32; 6]: ptr::null(), u32: 0, *mut Object: &mut layers => i32);
            println!("  formatos {formats:#x}: {status:#x}");
            each(layers, true);
        }
    }
}

unsafe fn each(layers: Object, is_whole: bool) {
    if layers.is_null() {
        return;
    }
    unsafe {
        let mut layer: *const Layer = ptr::null();
        let status = call!(layers, 4, *mut *const Layer: &mut layer => i32);
        // Which run it gives does not matter yet.
        println!("    antes de empezar: {status:#x}");
        loop {
            let mut has_more = 7i32;
            let status = call!(layers, 3, *mut i32: &mut has_more => i32);
            if status < 0 || has_more == 0 {
                println!("    acaba: {status:#x} {has_more}");
                let status = call!(layers, 3, *mut i32: &mut has_more => i32);
                println!("    y sigue: {status:#x} {has_more}");
                let status = call!(layers, 4, *mut *const Layer: &mut layer => i32);
                println!("    después: {status:#x}");
                break;
            }
            let slot = if is_whole { 5 } else { 4 };
            let status = call!(layers, slot, *mut *const Layer: &mut layer => i32);
            if status < 0 {
                println!("    sin capa: {status:#x}");
                continue;
            }
            told(&*layer, is_whole);
        }
        let quite = call!(layers, 2, => u32);
        println!("    quedan {quite}");
    }
}

/// `DWRITE_GLYPH_IMAGE_DATA`.
#[repr(C)]
struct Image {
    data: *const u8,
    size: u32,
    id: u32,
    density: u32,
    pixels: [u32; 2],
    places: [[i32; 2]; 4],
}

unsafe fn images(face: Object) {
    unsafe {
        let own = glyphs(face, "HgA");
        // Windows 11 adds one more kind for its new interfaces.
        println!(
            "  clases de toda la fuente {:#x}",
            call!(face, 50, => u32) & 0xFF
        );
        for (first, last) in [(0u32, u32::MAX), (20, 20), (21, 39), (41, 100)] {
            let formats = own.iter().map(|&glyph| {
                let mut formats = 9u32;
                let status = call!(face, 49, u16: glyph, u32: first, u32: last,
                    *mut u32: &mut formats => i32);
                format!("{status:#x} {formats:#x}")
            });
            println!(
                "  clases de {first} a {last}: {:?}",
                formats.collect::<Vec<_>>()
            );
        }
        for (format, glyph, size) in [
            (8, own[0], 20),
            (8, own[1], 50),
            (8, own[2], 20),
            (8, own[0] + 1, 20),
            (0x80, own[0], 20),
            (0x20, own[0], 20),
            (0x10, own[2], 0),
            (0, own[0], 20),
            (0x10, own[0], 10),
            (0x10, own[0], 20),
            (0x10, own[0], 25),
            (0x10, own[0], 30),
            (0x10, own[0], 31),
            (0x10, own[0], 90),
            (0x10, own[1], 20),
            (4, own[0], 20),
            (1, own[0], 20),
            (0x18, own[0], 20),
        ] {
            let mut image: Image = mem::zeroed();
            let mut context: Object = 9 as Object;
            let status = call!(face, 51, u16: glyph, u32: size, u32: format,
                *mut Image: &mut image, *mut Object: &mut context => i32);
            let data = match image.data.is_null() {
                true => &[],
                false => std::slice::from_raw_parts(image.data, image.size as usize),
            };
            let text = match format {
                8 => String::from_utf8_lossy(data).escape_debug().to_string(),
                _ => format!("{:x?}", data.get(..24)),
            };
            println!(
                "  dibujo {format:#x} {size}: {status:#x} {} {} {} {:?} {:?} {}",
                image.size,
                image.id != 0,
                image.density,
                image.pixels,
                image.places,
                context.is_null()
            );
            println!("    {text}");
            if status >= 0 {
                call!(face, 52, Object: context => ());
            }
        }
    }
}

pub unsafe fn run(factory: Object, folder: &str) {
    unsafe {
        for (name, collection) in fonts(factory, folder) {
            println!("{name}");
            let family = make!(collection, 4, u32: 0);
            let font = make!(family, 5, u32: 0);
            println!("  la letra es de colores: {}", call!(font, 18, => i32));
            let face = make!(font, 13);
            palettes(face);
            split(factory, face);
            images(face);
        }
    }
}
