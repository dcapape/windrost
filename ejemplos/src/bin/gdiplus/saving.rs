//! Saving images: what each format admits, and what is read back.

use super::*;
use crate::images::strip;

const NONE: Object = ptr::null_mut();
type Guid = [u32; 4];

const COMPRESSION: Guid = [0xE09D_739D, 0x44EE_CCD4, 0xBF3F_BA8E, 0x58FC_E48B];
const DEPTH: Guid = [0x6608_7055, 0x4C7C_AD66, 0xA238_189A, 0x3783_0B31];
const QUALITY: Guid = [0x1D5B_E4B5, 0x452D_FA4A, 0xB35D_DD9C, 0xEBE7_0551];
const TRANSFORMATION: Guid = [0x8D0E_B2D1, 0x4EA8_A58E, 0x8010_14AA, 0xF9B6_B774];
const SAVE_FLAG: Guid = [0x2922_66FC, 0x47BF_AC40, 0x5BA8_FC8C, 0xDE55_A689];

const BMP: u8 = 0;
const JPEG: u8 = 1;
const GIF: u8 = 2;
const TIFF: u8 = 5;
const PNG: u8 = 6;

#[repr(C)]
#[derive(Clone, Copy)]
struct Parameter {
    kind: Guid,
    count: u32,
    of: u32,
    value: *const u8,
}

#[repr(C)]
struct Parameters {
    count: u64,
    list: [Parameter; 2],
}

/// Some options, each one with a `LONG`.
fn options(values: &'static [(Guid, u32)]) -> Parameters {
    let one = |at: usize| {
        let (kind, value) = values.get(at).unwrap_or(&values[0]);
        Parameter {
            kind: *kind,
            count: 1,
            of: 4,
            value: (&raw const *value).cast(),
        }
    };
    Parameters {
        count: values.len() as u64,
        list: [one(0), one(1)],
    }
}

/// The image saved and read again.
unsafe fn saved(image: Object, class: u8, values: &'static [(Guid, u32)]) -> (i32, Vec<u8>) {
    unsafe {
        let stream = stream::new(Vec::new());
        let given = options_or_none(values);
        let status = call!(GdipSaveImageToStream, Object: image, *mut Memory: stream,
            *const [u8; 16]: &encoder(class),
            *const Parameters: given.as_ref().map_or(ptr::null(), |given| &raw const *given));
        (status, (*stream).data.clone())
    }
}

fn options_or_none(values: &'static [(Guid, u32)]) -> Option<Parameters> {
    (!values.is_empty()).then(|| options(values))
}

unsafe fn opened(data: Vec<u8>) -> Object {
    unsafe { get!(Object, GdipCreateBitmapFromStream, *mut Memory: stream::new(data)) }
}

/// How much the colors differ, on average, and the most.
unsafe fn distance(one: Object, other: Object) -> (u32, u32) {
    unsafe {
        let (width, height) = size(one);
        let (mut sum, mut most) = (0, 0);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let parts = |image: Object| pixel(image, x, y).to_be_bytes().map(u32::from);
                for (one, other) in parts(one).into_iter().zip(parts(other)).skip(1) {
                    sum += one.abs_diff(other);
                    most = most.max(one.abs_diff(other));
                }
            }
        }
        (sum / (width * height * 3), most)
    }
}

/// Something like a photo: smooth, with an edge.
unsafe fn photo(width: i32, height: i32) -> Object {
    unsafe {
        let image = bitmap(width, height, RGB_24);
        for y in 0..height {
            for x in 0..width {
                let part = |value: i32| (value as u32).min(255);
                let edge = if x + y > width { 60 } else { 0 };
                let color = part(x * 3 + edge) << 16 | part(y * 4) << 8 | part(200 - x - y + edge);
                run!(GdipBitmapSetPixel, Object: image, i32: x, i32: y, u32: 0xFF00_0000 | color);
            }
        }
        image
    }
}

pub unsafe fn parameters() {
    unsafe {
        println!("lo que admite cada formato");
        let (mut count, mut size) = (0u32, 0u32);
        run!(GdipGetImageEncodersSize, *mut u32: &mut count, *mut u32: &mut size);
        println!("  {count} codificadores");
        for class in [BMP, JPEG, GIF, TIFF, PNG] {
            let mut size = 0u32;
            let image = photo(16, 16);
            let status = call!(GdipGetEncoderParameterListSize, Object: image,
                *const [u8; 16]: &encoder(class), *mut u32: &mut size);
            println!("  {class}: {status} {size}");
            if status != 0 {
                continue;
            }
            let mut data = vec![0u64; size.div_ceil(8) as usize];
            let status = call!(GdipGetEncoderParameterList, Object: image,
                *const [u8; 16]: &encoder(class), u32: size, *mut u64: data.as_mut_ptr());
            println!("    {status}, {} opciones", data[0] as u32);
            let list = data.as_ptr().add(1).cast::<Parameter>();
            for at in 0..data[0] as usize {
                let own = *list.add(at);
                let bytes = match own.of {
                    3 => 2,
                    4 => 4,
                    6 => 8,
                    9 => 8,
                    _ => 1,
                };
                let bytes = std::slice::from_raw_parts(own.value, own.count as usize * bytes);
                println!("    {:x?} {} de {}: {bytes:?}", own.kind, own.count, own.of);
            }
            println!(
                "    con menos: {}",
                call!(GdipGetEncoderParameterList, Object: image,
                *const [u8; 16]: &encoder(class), u32: size - 1, *mut u64: data.as_mut_ptr())
            );
        }
    }
}

pub unsafe fn formats() {
    unsafe {
        println!("guardar");
        for format in [
            0x3_0101, 0x3_0402, 0x3_0803, 0x2_1005, 0x2_1006, 0x6_1007, RGB_24, 0x2_2009, ARGB,
            0xE_200B,
        ] {
            let image = strip(ARGB);
            if format & 0x1_0000 != 0 {
                let mut palette = [0u32; 258];
                palette[1] = 256;
                let kind = if format == 0x3_0101 { 2 } else { 3 };
                run!(GdipInitializePalette, *mut u32: palette.as_mut_ptr(), i32: kind, i32: 0,
                    i32: 0, Object: NONE);
                run!(GdipBitmapConvertFormat, Object: image, i32: format, i32: 1, i32: kind,
                    *mut u32: palette.as_mut_ptr(), f32: 0.0);
            } else {
                run!(GdipBitmapConvertFormat, Object: image, i32: format, i32: 0, i32: 0,
                    Object: NONE, f32: 0.0);
            }
            for class in [BMP, JPEG, GIF, TIFF, PNG] {
                let (status, data) = saved(image, class, &[]);
                if status != 0 {
                    println!("  {format:x} en {class}: {status}");
                    continue;
                }
                let again = opened(data);
                let (_, most) = distance(image, again);
                let clear = (0..24).filter(|&x| pixel(again, x, 0) >> 24 < 255).count();
                let is_exact = matches!(class, BMP | PNG | TIFF);
                println!(
                    "  {format:x} en {class}: {:?} {:x} {}, {clear} no opacos",
                    size(again),
                    get!(i32, GdipGetImagePixelFormat, Object: again),
                    if is_exact {
                        most.to_string()
                    } else {
                        "-".into()
                    }
                );
            }
        }
    }
}

pub unsafe fn options_used() {
    unsafe {
        println!("con opciones");
        let image = photo(61, 43);
        for values in [
            &[(QUALITY, 5u32)] as &'static [(Guid, u32)],
            &[(QUALITY, 50)],
            &[],
            &[(QUALITY, 95)],
            &[(QUALITY, 100)],
        ] {
            let (status, data) = saved(image, JPEG, values);
            let again = opened(data.clone());
            let (average, _) = distance(image, again);
            let limit = match values {
                [(_, 5)] => (20, 1800),
                [(_, 50)] => (5, 2000),
                [] => (4, 2500),
                [(_, 95)] => (3, 4000),
                _ => (3, 8000),
            };
            println!(
                "  JPEG {:?}: {status} {:x?} {:?}, se parece: {}, ocupa poco: {}",
                values.first().map(|value| value.1),
                &data[..3],
                size(again),
                average <= limit.0,
                data.len() <= limit.1
            );
            if std::env::var_os("SUMAS").is_some() {
                println!("    {average} {}", data.len());
            }
        }
        for turn in [13u32, 14, 15, 16, 17] {
            let values: &'static [(Guid, u32)] = match turn {
                13 => &[(TRANSFORMATION, 13)],
                14 => &[(TRANSFORMATION, 14)],
                15 => &[(TRANSFORMATION, 15)],
                16 => &[(TRANSFORMATION, 16)],
                _ => &[(TRANSFORMATION, 17)],
            };
            let first = photo(64, 48);
            let (_, data) = saved(first, JPEG, &[]);
            let (status, data) = saved(opened(data), JPEG, values);
            if status != 0 {
                println!("  JPEG girado {turn}: {status}");
                continue;
            }
            let again = opened(data);
            let (width, height) = size(again);
            let corners = [(2, 2), (width as i32 - 3, 2), (2, height as i32 - 3)];
            let corners = corners.map(|(x, y)| {
                let [_, r, g, b] = pixel(again, x, y).to_be_bytes().map(|part| (part + 8) / 16);
                format!("{r}.{g}.{b}/0")
            });
            println!(
                "  JPEG girado {turn}: ({width}, {height}) {}",
                corners.join(" ")
            );
        }
        let (status, data) = saved(photo(64, 48), JPEG, &[(TRANSFORMATION, 13)]);
        println!("  girado sin ser JPEG: {status} {}", data.len());
        let (_, data) = saved(photo(61, 43), JPEG, &[]);
        let (status, data) = saved(opened(data), JPEG, &[(TRANSFORMATION, 13)]);
        println!(
            "  girado sin medida justa: {status} {:?}",
            size(opened(data))
        );
        println!("  lo que se cuenta de la imagen");
        for class in [JPEG, TIFF, PNG] {
            let image = photo(12, 10);
            for (id, kind, value) in [
                (0x10Eu32, 2u16, &b"una foto\0"[..]),
                (0x112, 3, &[6, 0]),
                (0x9003, 2, &b"2026:12:29 10:00:00\0"[..]),
                (0x829A, 5, &[1, 0, 0, 0, 125, 0, 0, 0]),
            ] {
                #[repr(C)]
                struct Item {
                    id: u32,
                    length: u32,
                    kind: u16,
                    value: *const u8,
                }
                let item = Item {
                    id,
                    length: value.len() as u32,
                    kind,
                    value: value.as_ptr(),
                };
                run!(GdipSetPropertyItem, Object: image, *const Item: &item);
            }
            run!(GdipBitmapSetResolution, Object: image, f32: 200.0, f32: 100.0);
            let (status, data) = saved(image, class, &[]);
            let again = opened(data);
            let across = get!(f32, GdipGetImageHorizontalResolution, Object: again);
            let down = get!(f32, GdipGetImageVerticalResolution, Object: again);
            println!("    en {class}: {status} {across:.0} {down:.0}");
            for id in [0x10Eu32, 0x112, 0x9003, 0x829A] {
                let mut size = 0u32;
                let status = call!(GdipGetPropertyItemSize, Object: again, u32: id,
                    *mut u32: &mut size);
                if status != 0 {
                    println!("      {id:x}: {status}");
                    continue;
                }
                let mut data = vec![0u64; size.div_ceil(8) as usize];
                run!(GdipGetPropertyItem, Object: again, u32: id, u32: size,
                    *mut u64: data.as_mut_ptr());
                let bytes = data[3..].iter().flat_map(|word| word.to_le_bytes());
                let bytes: Vec<u8> = bytes.take(size as usize - 24).collect();
                println!("      {id:x}: {bytes:?}");
            }
        }
        let gray = bitmap(20, 10, 0x3_0803);
        let mut palette = [0u32; 258];
        palette[1] = 256;
        for at in 0..256 {
            palette[at + 2] = 0xFF00_0000 | (at as u32 * 0x1_0101);
        }
        run!(GdipSetImagePalette, Object: gray, *const u32: palette.as_ptr());
        for class in [JPEG, TIFF, PNG, GIF, BMP] {
            let (status, data) = saved(gray, class, &[]);
            let again = opened(data.clone());
            let format = get!(i32, GdipGetImagePixelFormat, Object: again);
            println!("  de grises en {class}: {status} {format:x}");
            if class == TIFF {
                println!("    {:?} {:?}", tag(&data, 262), tag(&data, 278));
            }
        }
        let mut graphics = NONE;
        let status = call!(GdipGetImageGraphicsContext, Object: gray, *mut Object: &mut graphics);
        println!("  dibujar en grises: {status}");
        if status == 0 {
            run!(GdipGraphicsClear, Object: graphics, u32: 0xFF12_3456);
            println!(
                "    {}",
                pixel(gray, 0, 0).abs_diff(0xFF33_3333) <= 0x1_0101
            );
        }
        palette[1] = 2;
        palette[2] = 0;
        palette[3] = 0xFFFF_0000;
        run!(GdipSetImagePalette, Object: gray, *const u32: palette.as_ptr());
        for class in [TIFF, PNG, GIF, BMP] {
            let (status, data) = saved(gray, class, &[]);
            let again = opened(data);
            let format = get!(i32, GdipGetImagePixelFormat, Object: again);
            let first = pixel(again, 0, 0);
            println!("  con un color transparente en {class}: {status} {format:x} {first:x}");
        }
        for values in [
            &[(COMPRESSION, 2u32)] as &'static [(Guid, u32)],
            &[(COMPRESSION, 3)],
            &[(COMPRESSION, 4)],
            &[(COMPRESSION, 5)],
            &[(COMPRESSION, 6)],
            &[(COMPRESSION, 7)],
            &[(DEPTH, 1)],
            &[(DEPTH, 4)],
            &[(DEPTH, 8)],
            &[(DEPTH, 24)],
            &[(DEPTH, 32)],
            &[(DEPTH, 5)],
            &[(COMPRESSION, 6), (DEPTH, 8)],
            &[(COMPRESSION, 4), (DEPTH, 1)],
            &[(COMPRESSION, 5), (DEPTH, 1)],
        ] {
            let (status, data) = saved(image, TIFF, values);
            let texts: Vec<u32> = values.iter().map(|value| value.1).collect();
            if status != 0 {
                println!("  TIFF {texts:?}: {status}");
                continue;
            }
            let compression = tag(&data, 259);
            let depths = (tag(&data, 258), tag(&data, 277), tag(&data, 262));
            let mut again = NONE;
            let opens = call!(GdipCreateBitmapFromStream, *mut Memory: stream::new(data.clone()),
                *mut Object: &mut again);
            if opens != 0 {
                println!("  TIFF {texts:?}: no se abre, {opens}");
                continue;
            }
            println!(
                "  TIFF {texts:?}: compresión {compression:?}, {depths:?}, {:x} se parece: {}",
                get!(i32, GdipGetImagePixelFormat, Object: again),
                distance(image, again).0 < 90
            );
        }
        let (status, _) = saved(image, PNG, &[(QUALITY, 5)]);
        println!("  PNG con calidad: {status}");
        let (status, _) = saved(image, JPEG, &[(QUALITY, 200)]);
        println!("  JPEG con 200: {status}");
    }
}

/// The first number of an entry of the first image of a TIFF file.
fn tag(data: &[u8], id: u16) -> Option<u32> {
    let half = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
    let word = |at: usize| half(at) as u32 | (half(at + 2) as u32) << 16;
    let start = word(4) as usize;
    let entries = (0..half(start) as usize).map(|at| start + 2 + at * 12);
    let mut found = entries.filter(|&at| half(at) == id);
    let at = found.next()?;
    let is_long = half(at + 2) == 4;
    let (count, size) = (word(at + 4) as usize, if is_long { 4 } else { 2 });
    let place = if count * size > 4 {
        word(at + 8) as usize
    } else {
        at + 8
    };
    Some(if is_long {
        word(place)
    } else {
        half(place) as u32
    })
}

pub unsafe fn pages() {
    unsafe {
        println!("varias páginas");
        const MORE: &[(Guid, u32)] = &[(SAVE_FLAG, 18)];
        const PAGE: &[(Guid, u32)] = &[(SAVE_FLAG, 23)];
        const FLUSH: &[(Guid, u32)] = &[(SAVE_FLAG, 20)];
        const LAST: &[(Guid, u32)] = &[(SAVE_FLAG, 19)];
        const TIME: &[(Guid, u32)] = &[(SAVE_FLAG, 21)];
        for (class, page) in [
            (TIFF, PAGE),
            (GIF, PAGE),
            (GIF, TIME),
            (PNG, PAGE),
            (JPEG, PAGE),
        ] {
            let first = photo(20, 10);
            let second = photo(12, 14);
            let stream = stream::new(Vec::new());
            let status = call!(GdipSaveImageToStream, Object: first, *mut Memory: stream,
                *const [u8; 16]: &encoder(class), *const Parameters: &options(MORE));
            println!("  en {class}: {status}");
            println!(
                "    otra: {}",
                call!(GdipSaveAddImage, Object: first, Object: second,
                *const Parameters: &options(page))
            );
            println!(
                "    la misma: {}",
                call!(GdipSaveAdd, Object: first, *const Parameters: &options(page))
            );
            println!(
                "    fin: {}",
                call!(GdipSaveAdd, Object: first, *const Parameters: &options(FLUSH))
            );
            println!(
                "    después: {}",
                call!(GdipSaveAdd, Object: first, *const Parameters: &options(PAGE))
            );
            let data = (*stream).data.clone();
            if data.is_empty() {
                println!("    nada");
                continue;
            }
            let mut again = NONE;
            let status = call!(GdipCreateBitmapFromStream, *mut Memory: stream::new(data),
                *mut Object: &mut again);
            if status != 0 {
                println!("    no se abre: {status}");
                continue;
            }
            let mut kind = [0u8; 16];
            run!(GdipImageGetFrameDimensionsList, Object: again, *mut [u8; 16]: &mut kind, u32: 1);
            let mut count = 0u32;
            run!(GdipImageGetFrameCount, Object: again, *const [u8; 16]: &kind,
                *mut u32: &mut count);
            println!("    {count} imágenes");
            for at in 0..count {
                run!(GdipImageSelectActiveFrame, Object: again, *const [u8; 16]: &kind, u32: at);
                println!("    {at}: {:?}", size(again));
            }
        }
        let alone = photo(4, 4);
        println!(
            "  sin empezar: {} {}",
            call!(GdipSaveAdd, Object: alone, *const Parameters: &options(PAGE)),
            call!(GdipSaveAdd, Object: alone, Object: NONE)
        );
        let stream = stream::new(Vec::new());
        run!(GdipSaveImageToStream, Object: alone, *mut Memory: stream,
            *const [u8; 16]: &encoder(TIFF), Object: NONE);
        println!(
            "  sin decirlo: {}",
            call!(GdipSaveAdd, Object: alone, *const Parameters: &options(PAGE))
        );
        println!(
            "  solo fin: {}",
            call!(GdipSaveAdd, Object: alone, *const Parameters: &options(LAST))
        );
        for at in [0u32, 1] {
            let item = [0u64; 8];
            println!(
                "  datos de la imagen: {} {} {}",
                call!(GdipFindFirstImageItem, Object: alone, *const u64: item.as_ptr()),
                call!(GdipFindNextImageItem, Object: alone, *const u64: item.as_ptr()),
                call!(GdipGetImageItemData, Object: alone, *const u64: item.as_ptr().add(at as usize))
            );
        }
        // A file as a stream.
        let path = env::temp_dir().join("mi-os-gdiplus.bin");
        let name = wide(path.to_str().expect("ruta rara"));
        let (_, data) = saved(alone, PNG, &[]);
        fs::write(&path, &data).expect("no se guardó");
        let mut none = NONE;
        for control in 0..4 {
            let mut value = [0i32; 8];
            let status = call!(GdipTestControl, i32: control, *mut i32: value.as_mut_ptr());
            println!("  control {control}: {status} {}", value[0]);
        }
        println!(
            "  de un archivo: {}",
            call!(GdipCreateStreamOnFile, *const u16: name.as_ptr(), u32: 0x8000_0000,
                *mut Object: &mut none)
        );
        let _ = fs::remove_file(&path);
        let missing = wide(r"C:\no existe\nada.png");
        println!(
            "  el que no está: {} {}",
            call!(GdipCreateStreamOnFile, *const u16: missing.as_ptr(), u32: 0x8000_0000,
                *mut Object: &mut none),
            call!(GdipCreateStreamOnFile, *const u16: missing.as_ptr(), u32: 0,
                *mut Object: &mut none)
        );
    }
}
