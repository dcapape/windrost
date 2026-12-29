//! Metafiles: what is said of them, drawing them, going through them and recording them.

use super::*;
use crate::images::strip;

const NONE: Object = ptr::null_mut();

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: u64) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn SetEnhMetaFileBits(size: u32, data: *const u8) -> u64;
    fn DeleteEnhMetaFile(metafile: u64) -> i32;
    fn GetEnhMetaFileBits(metafile: u64, size: u32, target: *mut u8) -> u32;
    fn SetMetaFileBitsEx(size: u32, data: *const u8) -> u64;
    fn CreateSolidBrush(color: u32) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn Rectangle(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
}

/// `MetafileHeader`.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Header {
    kind: i32,
    size: u32,
    version: u32,
    flags: u32,
    dots: [f32; 2],
    bounds: [i32; 4],
    own: [u32; 22],
    plus_size: i32,
    logical: [i32; 2],
}

/// A drawing of GDI: a rectangle, an ellipse and a line. Each one is as Windows wrote it.
const PLAIN: &[u8] = include_bytes!("metafiles/plain.emf");
/// The same drawing the old way, with the header that says how big it is.
const PLACED: &[u8] = include_bytes!("metafiles/placed.wmf");
/// What `all_kinds` draws, only for GDI+ and also for GDI.
const PLUS: &[u8] = include_bytes!("metafiles/plus.emf");
const BOTH: &[u8] = include_bytes!("metafiles/both.emf");
/// What the header of an old one measures.
const PLACE: usize = 22;

unsafe fn bits(metafile: u64) -> Vec<u8> {
    unsafe {
        let mut data = vec![0; GetEnhMetaFileBits(metafile, 0, ptr::null_mut()) as usize];
        GetEnhMetaFileBits(metafile, data.len() as u32, data.as_mut_ptr());
        data
    }
}

fn show(name: &str, header: &Header) {
    let [across, down] = header.dots;
    println!(
        "  {name}: tipo {} {} {:x} {:x} {across:.1} {down:.1} {:?} {} {:?}",
        header.kind,
        if header.size > 0 {
            "con tamaño"
        } else {
            "sin tamaño"
        },
        header.version,
        header.flags,
        header.bounds,
        header.plus_size,
        header.logical
    );
}

unsafe fn tell(name: &str, image: Object) {
    unsafe {
        let mut header = Header::default();
        let status = call!(GdipGetMetafileHeaderFromMetafile, Object: image,
            *mut Header: &mut header);
        if status != 0 {
            println!("  {name}: {status}");
            return;
        }
        show(name, &header);
        let mut raw = [0u32; 4];
        let status = call!(GdipGetImageRawFormat, Object: image, *mut [u32; 4]: &mut raw);
        if status != 0 {
            println!("    sin formato: {status}");
            return;
        }
        let mut flags = 0u32;
        run!(GdipGetImageFlags, Object: image, *mut u32: &mut flags);
        let mut bounds = [0f32; 4];
        let mut unit = 0i32;
        run!(GdipGetImageBounds, Object: image, *mut [f32; 4]: &mut bounds, *mut i32: &mut unit);
        let (mut width, mut height) = (0f32, 0f32);
        run!(GdipGetImageDimension, Object: image, *mut f32: &mut width, *mut f32: &mut height);
        println!(
            "    {} {:x} {flags:x} {:x} {:?} {:?} {unit} {width:.0} {height:.0} {:.1}",
            get!(i32, GdipGetImageType, Object: image),
            raw[0],
            get!(i32, GdipGetImagePixelFormat, Object: image),
            size(image),
            bounds.map(f32::round),
            get!(f32, GdipGetImageHorizontalResolution, Object: image)
        );
    }
}

/// How it looks, as a few letters for each row.
unsafe fn look(image: Object, width: i32, height: i32) {
    unsafe {
        for y in (4..height).step_by(5) {
            let line: Vec<String> = (4..width)
                .step_by(8)
                .map(|x| {
                    let [a, r, g, b] = pixel(image, x, y).to_be_bytes();
                    // As they are painted: with little opacity the color is barely known.
                    let [r, g, b] = [r, g, b].map(|part| part as u32 * a as u32 / 255);
                    match a {
                        0 => "-".to_string(),
                        _ => format!("{r}.{g}.{b}/{a}"),
                    }
                })
                .collect();
            println!("    {}", line.join(" "));
        }
    }
}

unsafe fn drawn(metafile: Object, width: i32, height: i32) -> Object {
    unsafe {
        let image = bitmap(width, height, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        let status = call!(GdipDrawImageRectI, Object: graphics, Object: metafile, i32: 0, i32: 0,
            i32: width, i32: height);
        if status != 0 {
            println!("    dibujar: {status}");
        }
        run!(GdipDeleteGraphics, Object: graphics);
        image
    }
}

unsafe extern "system" fn count(kind: u32, flags: u32, size: u32, _: Object, list: Object) -> i32 {
    let list = unsafe { &mut *list.cast::<Vec<(u32, u32, u32)>>() };
    list.push((kind, flags, size));
    1
}

unsafe fn records(image: Object) -> Vec<(u32, u32, u32)> {
    unsafe {
        let target = bitmap(10, 10, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: target);
        let mut list: Vec<(u32, u32, u32)> = Vec::new();
        let place = [0i32, 0, 10, 10];
        let status = call!(GdipEnumerateMetafileDestRectI, Object: graphics, Object: image,
            *const [i32; 4]: &place, *const c_void: count as *const c_void,
            Object: (&raw mut list).cast(), Object: NONE);
        println!("    recorrer: {status}");
        list
    }
}

unsafe fn file(name: &str, data: &[u8]) -> Object {
    unsafe {
        println!(" {name}");
        let mut header = Header::default();
        let status = call!(GdipGetMetafileHeaderFromStream,
            *mut Memory: stream::new(data.to_vec()), *mut Header: &mut header);
        println!("  cabecera: {status}");
        show("cabecera", &header);
        let mut image = NONE;
        let status = call!(GdipCreateMetafileFromStream, *mut Memory: stream::new(data.to_vec()),
            *mut Object: &mut image);
        println!("  metarchivo: {status}");
        tell("metarchivo", image);
        image
    }
}

/// How many steps of each kind there are.
fn summary(list: &[(u32, u32, u32)]) -> String {
    let mut kinds: Vec<u32> = list.iter().map(|record| record.0).collect();
    kinds.sort();
    let count = |kind: u32| list.iter().filter(|record| record.0 == kind).count();
    let mut seen = kinds.clone();
    seen.dedup();
    let words: Vec<String> = seen
        .iter()
        .map(|&kind| format!("{kind:x}:{}", count(kind)))
        .collect();
    words.join(" ")
}

pub unsafe fn plain_ones() {
    unsafe {
        println!("metarchivos de GDI");
        let image = file("nuevo", PLAIN);
        println!("    {:x?}", records(image));
        look(drawn(image, 150, 75), 150, 75);
        let placed = file("con sitio", PLACED);
        println!("    {:x?}", records(placed));
        look(drawn(placed, 148, 74), 148, 74);
        for name in ["GdipLoadImageFromStream", "GdipCreateBitmapFromStream"] {
            let mut image = NONE;
            let stream = stream::new(PLAIN.to_vec());
            let status = match name.contains("Bitmap") {
                true => call!(GdipCreateBitmapFromStream, *mut Memory: stream,
                    *mut Object: &mut image),
                false => call!(GdipLoadImageFromStream, *mut Memory: stream,
                    *mut Object: &mut image),
            };
            let kind = get!(i32, GdipGetImageType, Object: image);
            let format = get!(i32, GdipGetImagePixelFormat, Object: image);
            println!("  {name}: {status} {kind} {:?} {format:x}", size(image));
        }
        handles(image);
        questions(image);
        by_hand(image);
    }
}

/// The ones of GDI, from one side to the other.
unsafe fn handles(image: Object) {
    unsafe {
        let metafile = SetEnhMetaFileBits(PLAIN.len() as u32, PLAIN.as_ptr());
        let mut own = NONE;
        let status = call!(GdipCreateMetafileFromEmf, u64: metafile, i32: 0,
            *mut Object: &mut own);
        println!("  de un HEMF: {status}");
        tell("HEMF", own);
        let mut header = Header::default();
        let status = call!(GdipGetMetafileHeaderFromEmf, u64: metafile,
            *mut Header: &mut header);
        println!("  cabecera: {status}");
        show("HEMF", &header);
        let mut copy = NONE;
        let status = call!(GdipCloneImage, Object: image, *mut Object: &mut copy);
        println!("  copia: {status}");
        tell("copia", copy);
        for name in ["a HEMF", "  y otra vez"] {
            let mut handle = 0u64;
            let status = call!(GdipGetHemfFromMetafile, Object: copy, *mut u64: &mut handle);
            println!("  {name}: {status} {}", handle != 0);
            if handle != 0 {
                println!("    igual: {}", bits(handle) == PLAIN);
                DeleteEnhMetaFile(handle);
            }
        }
        let status = call!(GdipGetMetafileHeaderFromMetafile, Object: copy,
            *mut Header: &mut header);
        println!("    después: {status}");
        let target = bitmap(4, 4, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: target);
        println!(
            "    dibujar: {}",
            call!(GdipDrawImageI, Object: graphics, Object: copy, i32: 0, i32: 0)
        );
        let rest = &PLACED[PLACE..];
        let old = SetMetaFileBitsEx(rest.len() as u32, rest.as_ptr());
        let place: Vec<u16> = PLACED[..PLACE]
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        for place in [place.as_ptr(), ptr::null()] {
            let mut image = NONE;
            let status = call!(GdipCreateMetafileFromWmf, u64: old, i32: 0, *const u16: place,
                *mut Object: &mut image);
            println!("  de un HMETAFILE: {status}");
            if !place.is_null() {
                tell("HMETAFILE", image);
            }
            let mut header = Header::default();
            let status = call!(GdipGetMetafileHeaderFromWmf, u64: old, *const u16: place,
                *mut Header: &mut header);
            println!("  cabecera: {status}");
            show("HMETAFILE", &header);
        }
        // Old ones made from a new one.
        let mut wmf = vec![0u8; 1 << 12];
        for flags in [0i32, 1, 2, 4] {
            let size = call_size(metafile, &mut wmf, flags) as usize;
            let mut image = NONE;
            let status = call!(GdipLoadImageFromStream,
                *mut Memory: stream::new(wmf[..size].to_vec()), *mut Object: &mut image);
            println!(
                "  EmfToWmfBits {flags}: {} {:x?} {status}",
                size > 0,
                &wmf[..4]
            );
            if flags == 1 {
                // It has the new one inside.
                tell("dentro", image);
            }
        }
        DeleteEnhMetaFile(metafile);
    }
}

/// What is asked of a metafile as of any image.
unsafe fn questions(image: Object) {
    unsafe {
        let mut count = 9u32;
        let status = call!(GdipImageGetFrameDimensionsCount, Object: image, *mut u32: &mut count);
        println!("  dimensiones: {status} {count}");
        let mut id = [0u32; 4];
        let status = call!(GdipImageGetFrameDimensionsList, Object: image,
            *mut [u32; 4]: &mut id, u32: 1);
        println!("  cuál: {status} {:x}", id[0]);
        let status = call!(GdipImageGetFrameCount, Object: image, *const [u32; 4]: &id,
            *mut u32: &mut count);
        println!("  cuántas: {status} {count}");
        let status = call!(GdipImageSelectActiveFrame, Object: image, *const [u32; 4]: &id,
            u32: 0);
        println!("  elegir: {status}");
        let mut size_of_palette = 9i32;
        let status = call!(GdipGetImagePaletteSize, Object: image,
            *mut i32: &mut size_of_palette);
        println!("  paleta: {status} {size_of_palette}");
        let status = call!(GdipGetPropertyCount, Object: image, *mut u32: &mut count);
        println!("  propiedades: {status} {count}");
        let mut other = NONE;
        let status = call!(GdipCreateTexture, Object: image, i32: 0, *mut Object: &mut other);
        println!("  textura: {status}");
        let status = call!(GdipImageForceValidation, Object: image);
        println!("  validar: {status}");
        let status = call!(GdipGetImageGraphicsContext, Object: image, *mut Object: &mut other);
        println!("  dibujar en uno leído: {status}");
        let status = call!(GdipImageRotateFlip, Object: image, i32: 1);
        println!("  girarlo: {status}");
        let status = call!(GdipGetImageThumbnail, Object: image, u32: 20, u32: 10, u64: 0, u64: 0,
            *mut Object: &mut other);
        println!("  miniatura: {status}");
        let mut limit = 7u32;
        let status = call!(GdipGetMetafileDownLevelRasterizationLimit, Object: image,
            *mut u32: &mut limit);
        println!("  límite: {status} {limit}");
        for value in [0u32, 5, 10, 300] {
            let status = call!(GdipSetMetafileDownLevelRasterizationLimit, Object: image,
                u32: value);
            println!("    {value}: {status}");
        }
        for class in [0u8, 1, 2, 5, 6] {
            let stream = stream::new(Vec::new());
            let status = call!(GdipSaveImageToStream, Object: image, *mut Memory: stream,
                *const [u8; 16]: &encoder(class), Object: NONE);
            let data = (*stream).data.clone();
            let again = get!(Object, GdipCreateBitmapFromStream, *mut Memory: stream::new(data));
            let format = get!(i32, GdipGetImagePixelFormat, Object: again);
            println!(
                "  guardar en {class}: {status} {:?} {format:x}",
                size(again)
            );
        }
        let changed = get!(Object, GdipConvertToEmfPlus,
            Object: get!(Object, GdipGetImageGraphicsContext, Object: bitmap(10, 10, ARGB)),
            Object: image, *mut i32: ptr::null_mut(), i32: 4, *const u16: ptr::null());
        let mut header = Header::default();
        run!(GdipGetMetafileHeaderFromMetafile, Object: changed, *mut Header: &mut header);
        // How many dots it has depends on the screen.
        let Header {
            kind,
            bounds,
            logical,
            ..
        } = header;
        println!(
            "  convertido: {kind} {bounds:?} {logical:?} {:?}",
            size(changed)
        );
        look(drawn(changed, 150, 75), 150, 75);
    }
}

/// Going through one, playing only what is wanted.
unsafe fn by_hand(image: Object) {
    unsafe {
        let target = bitmap(150, 75, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: target);
        let mut played = Played { image, left: 2 };
        let place = [0i32, 0, 150, 75];
        let status = call!(GdipEnumerateMetafileDestRectI, Object: graphics, Object: image,
            *const [i32; 4]: &place, *const c_void: play as *const c_void,
            Object: (&raw mut played).cast(), Object: NONE);
        println!("  a mano: {status}");
        look(target, 150, 75);
        let status = call!(GdipPlayMetafileRecord, Object: image, u32: 14, u32: 0, u32: 0,
            *const u8: ptr::null());
        println!("  fuera: {status}");
        let mut stop = Played { image, left: -1 };
        let status = call!(GdipEnumerateMetafileDestRectI, Object: graphics, Object: image,
            *const [i32; 4]: &place, *const c_void: play as *const c_void,
            Object: (&raw mut stop).cast(), Object: NONE);
        println!("  parar: {status}");
        let point = [0f32, 0.0];
        let status = call!(GdipEnumerateMetafileDestPoint, Object: graphics, Object: image,
            *const Point: &point, *const c_void: ptr::null(), Object: NONE, Object: NONE);
        println!("  sin función: {status}");
    }
}

/// The ones of GDI+, which Windows recorded.
pub unsafe fn plus_ones() {
    unsafe {
        println!("metarchivos de GDI+");
        for (name, data) in [("solo", PLUS), ("con lo mismo para GDI", BOTH)] {
            let image = file(name, data);
            println!("    {}", summary(&records(image)));
            for (width, height) in [(320, 160), (200, 100)] {
                println!("   {width} por {height}");
                look(drawn(image, width, height), width, height);
            }
        }
        // A piece of it, and turned.
        let image = load(PLUS);
        let target = bitmap(120, 80, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: target);
        run!(GdipDrawImageRectRect, Object: graphics, Object: image, f32: 0.0, f32: 0.0,
            f32: 80.0, f32: 80.0, f32: 0.0, f32: 0.0, f32: 80.0, f32: 80.0, i32: 2,
            Object: NONE, Object: NONE, Object: NONE);
        run!(GdipDrawImagePointsRect, Object: graphics, Object: image,
            *const [Point; 3]: &[[118.0, 2.0], [118.0, 78.0], [82.0, 2.0]], i32: 3, f32: 80.0,
            f32: 0.0, f32: 80.0, f32: 40.0, i32: 2, Object: NONE, Object: NONE, Object: NONE);
        println!("  a trozos");
        look(target, 120, 80);
    }
}

unsafe fn load(data: &[u8]) -> Object {
    unsafe { get!(Object, GdipLoadImageFromStream, *mut Memory: stream::new(data.to_vec())) }
}

/// Which kinds of steps there are, whoever recorded it.
fn has(list: &[(u32, u32, u32)], kinds: [u32; 4]) -> [bool; 4] {
    kinds.map(|kind| list.iter().any(|record| record.0 == kind))
}

pub unsafe fn recorded_ones() {
    unsafe {
        println!("grabar metarchivos");
        for (kind, frame, unit) in [(6, None, 7), (2, None, 7), (4, Some([0.0; 4]), 0)] {
            let (status, ..) = recorded(kind, frame, unit);
            println!(" de tipo {kind}, {unit}: {status}");
        }
        for kind in [3, 4, 5] {
            let (status, image, stream) = recorded(kind, Some([0.0, 0.0, 320.0, 160.0]), 2);
            println!(" de tipo {kind}: {status}");
            let format = call!(GdipGetImageRawFormat, Object: image, *mut [u32; 4]: &mut [0; 4]);
            println!("  sin formato: {format}");
            let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
            let mut other = NONE;
            let status = call!(GdipGetImageGraphicsContext, Object: image,
                *mut Object: &mut other);
            println!("  otro a la vez: {status}");
            all_kinds(graphics);
            // With GDI, and one inside another. What GDI draws depends on the scale of the screen,
            // so it is not in those that are looked at.
            let context = get!(u64, GdipGetDC, Object: graphics);
            let brush = CreateSolidBrush(0x00_8000);
            let before = SelectObject(context, brush);
            if kind == 3 {
                Rectangle(context, 5, 125, 60, 155);
            }
            DeleteObject(SelectObject(context, before));
            run!(GdipReleaseDC, Object: graphics, u64: context);
            run!(GdipDrawImageRectI, Object: graphics, Object: load(PLUS), i32: 80, i32: 120,
                i32: 80, i32: 40);
            let status = call!(GdipComment, Object: graphics, u32: 4,
                *const u8: b"hola".as_ptr());
            println!("  comentario: {status}");
            run!(GdipDeleteGraphics, Object: graphics);
            let list = records(image);
            match kind {
                3 => println!("  hay: {:?}", has(&list, [1, 70, 14, 0x4001])),
                _ => println!("  hay: {:?}", has(&list, [0x4001, 0x4003, 0x4004, 0x4002])),
            }
            // What GDI cannot do, each one does in its own way.
            if kind != 3 {
                look(drawn(image, 320, 160), 320, 160);
            }
            let again = load(&(*stream).data);
            println!("  leído: {:?}", size(again).0 > 0);
        }
        // The image goes before the drawing.
        let (_, image, stream) = recorded(4, Some([0.0, 0.0, 20.0, 20.0]), 2);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        run!(GdipGraphicsClear, Object: graphics, u32: 0xFF12_3456);
        run!(GdipDisposeImage, Object: image);
        run!(GdipDeleteGraphics, Object: graphics);
        println!("  sin la imagen: {}", !(*stream).data.is_empty());
    }
}

unsafe fn call_size(metafile: u64, target: &mut [u8], flags: i32) -> u32 {
    unsafe {
        call!(GdipEmfToWmfBits, u64: metafile, u32: target.len() as u32,
            *mut u8: target.as_mut_ptr(), i32: 8, i32: flags) as u32
    }
}

/// Something of everything.
unsafe fn recorded(kind: i32, frame: Option<[f32; 4]>, unit: i32) -> (i32, Object, *mut Memory) {
    unsafe {
        let context = CreateCompatibleDC(0);
        let stream = stream::new(Vec::new());
        let mut image = NONE;
        let status = call!(GdipRecordMetafileStream, *mut Memory: stream, u64: context, i32: kind,
            *const [f32; 4]: frame.as_ref().map_or(ptr::null(), |frame| frame), i32: unit,
            *const u16: wide("una prueba").as_ptr(), *mut Object: &mut image);
        DeleteDC(context);
        (status, image, stream)
    }
}

/// Each thing in its own square of 40 by 40.
unsafe fn all_kinds(graphics: Object) {
    unsafe {
        let mut at = 0;
        let mut next = || {
            let place = ((at % 8) as f32 * 40.0, (at / 8) as f32 * 40.0);
            at += 1;
            run!(GdipResetWorldTransform, Object: graphics);
            run!(GdipTranslateWorldTransform, Object: graphics, f32: place.0, f32: place.1,
                i32: 0);
        };
        let solid = brush(0xFF20_60A0);
        let path = get!(Object, GdipCreatePath, i32: 0);
        run!(GdipAddPathEllipse, Object: path, f32: 4.0, f32: 4.0, f32: 32.0, f32: 32.0);
        run!(GdipAddPathRectangle, Object: path, f32: 12.0, f32: 12.0, f32: 16.0, f32: 16.0);
        let square = [2f32, 2.0, 36.0, 36.0];
        let points: [Point; 4] = [[4.0, 30.0], [14.0, 6.0], [24.0, 34.0], [36.0, 8.0]];
        run!(GdipFillPath, Object: graphics, Object: solid, Object: path);
        next();
        // Brushes.
        let hatch = get!(Object, GdipCreateHatchBrush, i32: 12, u32: 0xFFFF_0000,
            u32: 0xFFFF_FF00);
        let line = get!(Object, GdipCreateLineBrushFromRect, *const [f32; 4]: &square,
            u32: 0xFFFF_0000, u32: 0x800000FF, i32: 1, i32: 0);
        run!(GdipSetLineBlend, Object: line, *const [f32; 3]: &[0.0, 0.8, 1.0],
            *const [f32; 3]: &[0.0, 0.3, 1.0], i32: 3);
        let several = get!(Object, GdipCreateLineBrushFromRect, *const [f32; 4]: &square,
            u32: 0, u32: 0, i32: 0, i32: 3);
        run!(GdipSetLinePresetBlend, Object: several,
            *const [u32; 3]: &[0xFFFF0000, 0xFF00FF00, 0xFF0000FF],
            *const [f32; 3]: &[0.0, 0.5, 1.0], i32: 3);
        run!(GdipRotateLineTransform, Object: several, f32: 30.0, i32: 0);
        let center = get!(Object, GdipCreatePathGradientFromPath, Object: path);
        run!(GdipSetPathGradientCenterColor, Object: center, u32: 0xFFFF_FFFF);
        let mut count = 1;
        run!(GdipSetPathGradientSurroundColorsWithCount, Object: center,
            *const [u32; 1]: &[0xFF80_0000], *mut i32: &mut count);
        let texture = get!(Object, GdipCreateTexture, Object: strip(ARGB), i32: 0);
        run!(GdipScaleTextureTransform, Object: texture, f32: 1.0, f32: 2.0, i32: 0);
        for brush in [hatch, line, several, center, texture] {
            run!(GdipFillRectangle, Object: graphics, Object: brush, f32: 2.0, f32: 2.0,
                f32: 36.0, f32: 36.0);
            next();
        }
        // Figures.
        run!(GdipFillPie, Object: graphics, Object: solid, f32: 4.0, f32: 4.0, f32: 32.0,
            f32: 32.0, f32: 20.0, f32: 230.0);
        next();
        run!(GdipFillPolygon, Object: graphics, Object: solid, *const [Point; 4]: &points,
            i32: 4, i32: 0);
        next();
        run!(GdipFillClosedCurve2, Object: graphics, Object: solid, *const [Point; 4]: &points,
            i32: 4, f32: 0.5, i32: 0);
        next();
        let region = get!(Object, GdipCreateRegionPath, Object: path);
        run!(GdipCombineRegionRectI, Object: region, *const [i32; 4]: &[0, 20, 40, 20], i32: 3);
        run!(GdipFillRegion, Object: graphics, Object: solid, Object: region);
        next();
        // Pens.
        let thin = pen(0xFF00_0000, 1.0);
        let thick = pen(0xFF80_2080, 5.0);
        run!(GdipSetPenStartCap, Object: thick, i32: 2);
        run!(GdipSetPenEndCap, Object: thick, i32: 0x14);
        run!(GdipSetPenLineJoin, Object: thick, i32: 2);
        run!(GdipDrawLines, Object: graphics, Object: thick, *const [Point; 4]: &points, i32: 4);
        next();
        let dashed = pen(0xFF00_6000, 3.0);
        run!(GdipSetPenDashArray, Object: dashed, *const [f32; 2]: &[2.0, 1.0], i32: 2);
        run!(GdipSetPenDashOffset, Object: dashed, f32: 0.5);
        run!(GdipDrawRectangle, Object: graphics, Object: dashed, f32: 4.0, f32: 4.0, f32: 30.0,
            f32: 30.0);
        next();
        let striped = pen(0xFF00_0060, 9.0);
        run!(GdipSetPenCompoundArray, Object: striped, *const [f32; 4]: &[0.0, 0.3, 0.7, 1.0],
            i32: 4);
        run!(GdipDrawArc, Object: graphics, Object: striped, f32: 8.0, f32: 8.0, f32: 24.0,
            f32: 24.0, f32: 0.0, f32: 270.0);
        next();
        let arrow = pen(0xFF60_0000, 2.0);
        let cap = get!(Object, GdipCreateAdjustableArrowCap, f32: 5.0, f32: 4.0, i32: 1);
        run!(GdipSetPenCustomEndCap, Object: arrow, Object: cap);
        run!(GdipSetPenBrushFill, Object: arrow, Object: line);
        run!(GdipDrawBezier, Object: graphics, Object: arrow, f32: 4.0, f32: 30.0, f32: 14.0,
            f32: 0.0, f32: 24.0, f32: 40.0, f32: 32.0, f32: 12.0);
        next();
        run!(GdipDrawEllipse, Object: graphics, Object: thin, f32: 4.0, f32: 8.0, f32: 30.0,
            f32: 20.0);
        run!(GdipDrawPie, Object: graphics, Object: thin, f32: 8.0, f32: 4.0, f32: 20.0,
            f32: 30.0, f32: 200.0, f32: 100.0);
        next();
        run!(GdipDrawCurve2, Object: graphics, Object: thin, *const [Point; 4]: &points, i32: 4,
            f32: 0.7);
        run!(GdipDrawClosedCurve2, Object: graphics, Object: dashed,
            *const [Point; 4]: &points, i32: 4, f32: 0.3);
        next();
        run!(GdipDrawPath, Object: graphics, Object: thin, Object: path);
        run!(GdipDrawRectangles, Object: graphics, Object: thin,
            *const [[f32; 4]; 2]: &[[1.5, 1.5, 9.0, 9.0], [20.0, 20.0, 9.0, 9.0]], i32: 2);
        next();
        // Images.
        let image = strip(ARGB);
        run!(GdipSetInterpolationMode, Object: graphics, i32: 5);
        run!(GdipDrawImagePointsRect, Object: graphics, Object: image,
            *const [Point; 3]: &[[8.0, 2.0], [38.0, 10.0], [2.0, 30.0]], i32: 3, f32: 2.0,
            f32: 0.0, f32: 16.0, f32: 8.0, i32: 2, Object: NONE, Object: NONE, Object: NONE);
        next();
        let attributes = get!(Object, GdipCreateImageAttributes);
        run!(GdipSetImageAttributesWrapMode, Object: attributes, i32: 3, u32: 0, i32: 0);
        let mut mixer = [0f32; 25];
        [2, 6, 10, 18, 24]
            .into_iter()
            .for_each(|at| mixer[at] = 1.0);
        run!(GdipSetImageAttributesColorMatrix, Object: attributes, i32: 0, i32: 1,
            *const [f32; 25]: &mixer, Object: NONE, i32: 0);
        run!(GdipDrawImageRectRect, Object: graphics, Object: image, f32: 2.0, f32: 2.0,
            f32: 36.0, f32: 36.0, f32: -12.0, f32: -4.0, f32: 48.0, f32: 24.0, i32: 2,
            Object: attributes, Object: NONE, Object: NONE);
        run!(GdipSetInterpolationMode, Object: graphics, i32: 7);
        next();
        for format in [RGB_24, 0x3_0803] {
            let image = strip(format);
            run!(GdipDrawImageRectI, Object: graphics, Object: image, i32: 2, i32: 2, i32: 30,
                i32: 30);
            next();
        }
        // States.
        run!(GdipSetClipPath, Object: graphics, Object: path, i32: 0);
        run!(GdipFillRectangleI, Object: graphics, Object: hatch, i32: 0, i32: 0, i32: 40,
            i32: 24);
        run!(GdipSetClipRegion, Object: graphics, Object: region, i32: 4);
        run!(GdipTranslateClip, Object: graphics, f32: 2.0, f32: 0.0);
        run!(GdipFillRectangleI, Object: graphics, Object: solid, i32: 0, i32: 0, i32: 40,
            i32: 40);
        run!(GdipResetClip, Object: graphics);
        next();
        let mut inner = 0u32;
        run!(GdipBeginContainer, Object: graphics, *const [f32; 4]: &[4.0, 4.0, 30.0, 30.0],
            *const [f32; 4]: &[0.0, 0.0, 60.0, 60.0], i32: 2, *mut u32: &mut inner);
        run!(GdipSetPageUnit, Object: graphics, i32: 3);
        run!(GdipRotateWorldTransform, Object: graphics, f32: 10.0, i32: 0);
        run!(GdipFillRectangleI, Object: graphics, Object: solid, i32: 5, i32: 5, i32: 30,
            i32: 20);
        run!(GdipDrawLineI, Object: graphics, Object: thin, i32: 5, i32: 30, i32: 40, i32: 30);
        run!(GdipEndContainer, Object: graphics, u32: inner);
        next();
        run!(GdipSetSmoothingMode, Object: graphics, i32: 4);
        run!(GdipSetPixelOffsetMode, Object: graphics, i32: 4);
        run!(GdipFillPath, Object: graphics, Object: line, Object: path);
        run!(GdipDrawLine, Object: graphics, Object: thin, f32: 2.0, f32: 3.0, f32: 38.0,
            f32: 20.0);
        next();
        run!(GdipSetCompositingMode, Object: graphics, i32: 1);
        run!(GdipFillRectangle, Object: graphics, Object: line, f32: 3.5, f32: 3.5, f32: 20.0,
            f32: 20.0);
        run!(GdipSetCompositingMode, Object: graphics, i32: 0);
        next();
    }
}

struct Played {
    image: Object,
    /// How many figures are drawn; the rest are left out.
    left: i32,
}

unsafe extern "system" fn play(
    kind: u32,
    flags: u32,
    size: u32,
    data: *const u8,
    played: *mut Played,
) -> i32 {
    unsafe {
        let played = &mut *played;
        if played.left < 0 {
            return 0;
        }
        /// `EMR_RECTANGLE`, `EMR_ELLIPSE` and `EMR_LINETO`.
        const FIGURES: [u32; 3] = [43, 42, 54];
        if FIGURES.contains(&kind) {
            played.left -= 1;
            if played.left == 0 {
                played.left = 1000;
                return 1;
            }
        }
        call!(GdipPlayMetafileRecord, Object: played.image, u32: kind, u32: flags, u32: size,
            *const u8: data);
        1
    }
}
