//! Regions, clipping, containers and other things about where one draws.

use super::*;
use crate::brushes::{board, fill_all};
use crate::paths;

const BLUE: u32 = 0xFF00_00FF;
const NONE: Object = ptr::null_mut();
type Whole = [i32; 4];

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateEllipticRgn(left: i32, top: i32, right: i32, bottom: i32) -> Object;
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> Object;
    fn CombineRgn(target: Object, one: Object, other: Object, mode: i32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetIconInfo(icon: Object, info: *mut IconInfo) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct IconInfo {
    is_icon: i32,
    x: u32,
    y: u32,
    mask: u64,
    color: u64,
}

/// The first pixel of a GDI bitmap, as GDI+ reads it.
unsafe fn bits_of(handle: u64) -> (u32, (u32, u32)) {
    unsafe {
        let mut image: Object = NONE;
        let status = call!(GdipCreateBitmapFromHBITMAP, u64: handle, u64: 0,
            *mut Object: &mut image);
        match status {
            // They can differ a little when multiplying.
            0 => ((pixel(image, 3, 3) + 0x02_0202) & 0xFFF8_F8F8, size(image)),
            _ => (status as u32, (0, 0)),
        }
    }
}

unsafe fn solid(color: u32) -> Object {
    unsafe { get!(Object, GdipCreateSolidFill, u32: color) }
}

unsafe fn region(rect: Rect) -> Object {
    unsafe { get!(Object, GdipCreateRegionRect, *const Rect: &rect) }
}

unsafe fn triangle() -> Object {
    unsafe {
        let path = paths::new();
        run!(GdipAddPathPolygon, Object: path,
            *const Point: [[8.0f32, 8.0], [40.0, 8.0], [8.0, 40.0]].as_ptr(), i32: 3);
        path
    }
}

/// The rectangles of a region: how many there are, the first ones and what they occupy.
unsafe fn scans(name: &str, region: Object, matrix: Object) {
    unsafe {
        let mut count = 0u32;
        run!(GdipGetRegionScansCount, Object: region, *mut u32: &mut count, Object: matrix);
        let mut rects = vec![[0.0f32; 4]; count as usize + 1];
        let mut whole = vec![[0i32; 4]; count as usize + 1];
        let mut given = count as i32;
        run!(GdipGetRegionScans, Object: region, *mut Rect: rects.as_mut_ptr(),
            *mut i32: &mut given, Object: matrix);
        run!(GdipGetRegionScansI, Object: region, *mut Whole: whole.as_mut_ptr(),
            *mut i32: &mut given, Object: matrix);
        rects.truncate(count as usize);
        let area: f32 = rects.iter().map(|rect| rect[2] * rect[3]).sum();
        println!(
            "  {name}: {count} {given} {area} {:?} {:?}",
            &rects[..rects.len().min(3)],
            &whole[..rects.len().min(3)]
        );
    }
}

unsafe fn data(region: Object) -> Vec<u8> {
    unsafe {
        let size = get!(u32, GdipGetRegionDataSize, Object: region);
        let mut bytes = vec![0u8; size as usize];
        let mut filled = 0u32;
        run!(GdipGetRegionData, Object: region, *mut u8: bytes.as_mut_ptr(), u32: size,
            *mut u32: &mut filled);
        assert!(filled == size, "{filled} de {size}");
        bytes
    }
}

/// The checksum of the data of a region.
fn sum(bytes: &[u8]) -> u32 {
    let step = |sum: u32| match sum & 1 {
        0 => sum >> 1,
        _ => sum >> 1 ^ 0xEDB8_8320,
    };
    let add = |sum: u32, &byte: &u8| (0..8).fold(sum ^ byte as u32, |sum, _| step(sum));
    bytes.iter().fold(0, add)
}

/// Without the last decimals. Those of the region without limits are too big.
fn loose<const N: usize>(values: [f32; N]) -> [f32; N] {
    let round = |value: f32| match value.abs() {
        100_000.0.. => value.signum() * 100_000.0,
        _ => (value * 100.0 + 0.02).round() / 100.0 + 0.0,
    };
    values.map(round)
}

unsafe fn show_data(name: &str, region: Object) {
    unsafe {
        let bytes = data(region);
        let words = bytes.chunks(4).map(|word| {
            let mut four = [0; 4];
            four[..word.len()].copy_from_slice(word);
            // The last bits of the numbers with decimals depend on how they are calculated.
            match u32::from_le_bytes(four) {
                0x8000_0000 => String::from("0"),
                word @ ..0x100_0000 => format!("{word:x}"),
                word => format!("{:x}~", (word + 0x80) >> 8),
            }
        });
        let mut words: Vec<String> = words.collect();
        words[1] = String::from(match u32::from_le_bytes([4, 5, 6, 7].map(|at| bytes[at])) {
            own if own == sum(&bytes[8..]) => "bien",
            _ => "mal",
        });
        println!("  {name}: {} {}", bytes.len(), words.join(" "));
        let mut copy: Object = NONE;
        let status = call!(GdipCreateRegionRgnData, *const u8: bytes.as_ptr(),
            i32: bytes.len() as i32, *mut Object: &mut copy);
        if status != 0 {
            println!("    de vuelta: {status}");
            return;
        }
        println!("    de vuelta: {}", data(copy) == bytes);
    }
}

pub unsafe fn regions() {
    unsafe {
        println!("regiones");
        let same = get!(Object, GdipCreateMatrix);
        let slanted = get!(Object, GdipCreateMatrix2, f32: 1.0, f32: 0.5, f32: 0.0, f32: 1.0,
            f32: 2.0, f32: 0.0);
        let double = get!(Object, GdipCreateMatrix2, f32: 2.0, f32: 0.0, f32: 0.0, f32: 2.0,
            f32: 0.0, f32: 0.0);
        let rect = region([4.4, 5.6, 10.0, 8.0]);
        scans("rectángulo", rect, same);
        scans("al doble", rect, double);
        scans("inclinado", rect, slanted);
        show_data("sus datos", rect);
        let other = region([10.0, 8.0, 20.0, 20.0]);
        for mode in 0..6 {
            let one = get!(Object, GdipCloneRegion, Object: rect);
            run!(GdipCombineRegionRegion, Object: one, Object: other, i32: mode);
            scans(&format!("unión {mode}"), one, same);
            show_data("  datos", one);
        }
        let shape = get!(Object, GdipCreateRegionPath, Object: triangle());
        scans("triángulo", shape, same);
        show_data("sus datos", shape);
        scans("triángulo al doble", shape, double);
        run!(GdipTransformRegion, Object: shape, Object: double);
        scans("cambiado", shape, same);
        show_data("sus datos", shape);
        run!(GdipTranslateRegion, Object: shape, f32: 1.0, f32: 2.0);
        show_data("movido", shape);
        run!(GdipTransformRegion, Object: rect, Object: double);
        show_data("rectángulo cambiado", rect);
        run!(GdipTransformRegion, Object: rect, Object: slanted);
        show_data("rectángulo inclinado", rect);
        let whole = get!(Object, GdipCreateRegion);
        show_data("entera", whole);
        scans("entera", whole, same);
        run!(GdipSetEmpty, Object: whole);
        show_data("vacía", whole);
        scans("vacía", whole, same);
        // With no curves: GDI does not draw them exactly like this in windrost.
        let handle = CreateRectRgn(2, 5, 20, 9);
        for [left, top, right, bottom] in [[9, 2, 12, 3], [5, 3, 16, 12]] {
            let other = CreateRectRgn(left, top, right, bottom);
            CombineRgn(handle, handle, other, 2);
        }
        let round = get!(Object, GdipCreateRegionHrgn, Object: handle);
        scans("de GDI", round, same);
        println!("    {} bytes", data(round).len());

        let round = paths::new();
        run!(GdipSetPathFillMode, Object: round, i32: 1);
        run!(GdipAddPathEllipse, Object: round, f32: 0.5, f32: 0.0, f32: 8.0, f32: 4.0);
        show_data(
            "con curvas",
            get!(Object, GdipCreateRegionPath, Object: round),
        );
        let image = bitmap(48, 48, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        println!(
            "  modo sin tocar {}",
            get!(i32, GdipGetSmoothingMode, Object: graphics)
        );
        let part = region([4.4, 5.6, 10.0, 8.0]);
        for scale in [1.0, 2.0] {
            run!(GdipScaleWorldTransform, Object: graphics, f32: scale, f32: scale, i32: 0);
            let (mut bounds, mut whole) = ([0.0f32; 4], [0; 4]);
            run!(GdipGetRegionBounds, Object: part, Object: graphics, *mut Rect: &mut bounds);
            run!(GdipGetRegionBoundsI, Object: part, Object: graphics, *mut Whole: &mut whole);
            println!("  límites {bounds:?} {whole:?}");
            run!(GdipSetClipRect, Object: graphics, f32: 4.4, f32: 5.6, f32: 10.0, f32: 8.0,
                i32: 0);
            println!("    recorte {}", clip_of(graphics));
        }

        let mix = region([4.0, 4.0, 10.0, 10.0]);
        run!(GdipCombineRegionPath, Object: mix, Object: triangle(), i32: 4);
        for (x, y) in [(4, 4), (13, 4), (14, 4), (4, 14), (10, 10), (7, 7), (8, 8)] {
            let mut answers = [-1; 3];
            run!(GdipIsVisibleRegionPointI, Object: mix, i32: x, i32: y, Object: NONE,
                *mut i32: &mut answers[0]);
            run!(GdipIsVisibleRegionRectI, Object: mix, i32: x, i32: y, i32: 3, i32: 3,
                Object: NONE, *mut i32: &mut answers[1]);
            run!(GdipIsVisibleRegionRect, Object: mix, f32: x as f32, f32: y as f32, f32: 0.0,
                f32: 0.0, Object: NONE, *mut i32: &mut answers[2]);
            println!("  se ve {x},{y}: {answers:?}");
        }
    }
}

unsafe fn clip_of(graphics: Object) -> String {
    unsafe {
        let clip = get!(Rect, GdipGetClipBounds, Object: graphics);
        let whole = get!(Whole, GdipGetClipBoundsI, Object: graphics);
        let seen = get!(Rect, GdipGetVisibleClipBounds, Object: graphics);
        let [clip, seen] = [clip, seen].map(loose);
        let whole = whole.map(|value| value.clamp(-100_000, 100_000));
        let seen_whole = get!(Whole, GdipGetVisibleClipBoundsI, Object: graphics);
        format!(
            "{clip:?} {whole:?} se ve {seen:?} {seen_whole:?} vacío {} {}",
            get!(i32, GdipIsClipEmpty, Object: graphics),
            get!(i32, GdipIsVisibleClipEmpty, Object: graphics)
        )
    }
}

unsafe fn world(graphics: Object) -> [f32; 6] {
    unsafe {
        let matrix = get!(Object, GdipCreateMatrix);
        run!(GdipGetWorldTransform, Object: graphics, Object: matrix);
        get!([f32; 6], GdipGetMatrixElements, Object: matrix)
            .map(|value| (value * 1000.0).round() / 1000.0 + 0.0)
    }
}

pub unsafe fn clips() {
    unsafe {
        println!("recortes");
        let blue = solid(BLUE);
        board("con un trazado", |g| {
            println!("    {}", clip_of(g));
            run!(GdipSetClipPath, Object: g, Object: triangle(), i32: 0);
            println!("    {}", clip_of(g));
            run!(GdipTranslateClipI, Object: g, i32: 4, i32: -4);
            println!("    {}", clip_of(g));
            fill_all(g, blue);
        });
        board("con una región girada", |g| {
            run!(GdipTranslateWorldTransform, Object: g, f32: 24.0, f32: 0.0, i32: 0);
            run!(GdipRotateWorldTransform, Object: g, f32: 45.0, i32: 0);
            run!(GdipSetClipRegion, Object: g, Object: region([0.0, 0.0, 24.0, 24.0]), i32: 0);
            println!("    {}", clip_of(g));
            run!(GdipResetWorldTransform, Object: g);
            println!("    {}", clip_of(g));
            fill_all(g, blue);
        });
        board("con otro dibujo", |g| {
            let image = bitmap(16, 16, ARGB);
            let other = get!(Object, GdipGetImageGraphicsContext, Object: image);
            run!(GdipSetClipRectI, Object: other, i32: 4, i32: 4, i32: 30, i32: 20, i32: 0);
            run!(GdipSetClipGraphics, Object: g, Object: other, i32: 0);
            println!("    {}", clip_of(g));
            run!(GdipSetClipHrgn, Object: g, Object: CreateEllipticRgn(8, 8, 40, 40), i32: 1);
            println!("    {}", clip_of(g));
            fill_all(g, blue);
            for (x, y) in [(4, 4), (20, 12), (33, 23), (34, 23), (60, 60)] {
                let mut answers = [-1; 4];
                run!(GdipIsVisiblePointI, Object: g, i32: x, i32: y, *mut i32: &mut answers[0]);
                run!(GdipIsVisiblePoint, Object: g, f32: x as f32 + 0.4, f32: y as f32 - 0.4,
                    *mut i32: &mut answers[1]);
                run!(GdipIsVisibleRectI, Object: g, i32: x, i32: y, i32: 4, i32: 4,
                    *mut i32: &mut answers[2]);
                run!(GdipIsVisibleRect, Object: g, f32: x as f32, f32: y as f32, f32: 0.0,
                    f32: 9.0, *mut i32: &mut answers[3]);
                println!("    se ve {x},{y}: {answers:?}");
            }
        });
        board("región pintada", |g| {
            let shape = get!(Object, GdipCreateRegionPath, Object: triangle());
            run!(GdipCombineRegionRect, Object: shape, *const Rect: &[8.0, 8.0, 16.0, 16.0],
                i32: 4);
            run!(GdipFillRegion, Object: g, Object: blue, Object: shape);
            run!(GdipTranslateWorldTransform, Object: g, f32: 8.0, f32: 8.0, i32: 0);
            run!(GdipRotateWorldTransform, Object: g, f32: 30.0, i32: 0);
            run!(GdipFillRegion, Object: g, Object: solid(RED),
                Object: region([10.0, 4.0, 10.0, 6.0]));
        });
    }
}

pub unsafe fn containers() {
    unsafe {
        println!("contenedores");
        let blue = solid(BLUE);
        board("sin medidas", |g| {
            run!(GdipScaleWorldTransform, Object: g, f32: 2.0, f32: 2.0, i32: 0);
            run!(GdipSetClipRectI, Object: g, i32: 0, i32: 0, i32: 12, i32: 12, i32: 0);
            run!(GdipSetInterpolationMode, Object: g, i32: 5);
            let container = get!(u32, GdipBeginContainer2, Object: g);
            println!(
                "    {:?} {} modos {} {} {}",
                world(g),
                clip_of(g),
                get!(i32, GdipGetSmoothingMode, Object: g),
                get!(i32, GdipGetInterpolationMode, Object: g),
                get!(i32, GdipGetPageUnit, Object: g)
            );
            run!(GdipTranslateWorldTransform, Object: g, f32: 4.0, f32: 4.0, i32: 0);
            run!(GdipResetClip, Object: g);
            fill_all(g, blue);
            run!(GdipEndContainer, Object: g, u32: container);
            println!(
                "    {:?} {} {}",
                world(g),
                clip_of(g),
                get!(i32, GdipGetSmoothingMode, Object: g)
            );
        });
        for unit in 0..8 {
            board(&format!("con medidas en {unit}"), |g| {
                run!(GdipTranslateWorldTransform, Object: g, f32: 2.0, f32: 3.0, i32: 0);
                let mut container = 0u32;
                let status = call!(GdipBeginContainer, Object: g,
                    *const Rect: &[8.0, 8.0, 16.0, 24.0], *const Rect: &[10.0, 0.0, 32.0, 32.0],
                    i32: unit, *mut u32: &mut container);
                println!("    {status} {:?} {}", world(g), clip_of(g));
                run!(GdipFillRectangle, Object: g, Object: blue, f32: 10.0, f32: 0.0, f32: 32.0,
                    f32: 16.0);
                if status == 0 {
                    run!(GdipEndContainer, Object: g, u32: container);
                }
            });
        }
        board("guardados", |g| {
            let one = get!(u32, GdipSaveGraphics, Object: g);
            run!(GdipTranslateWorldTransform, Object: g, f32: 2.0, f32: 3.0, i32: 0);
            let two = get!(u32, GdipBeginContainerI, Object: g, *const Whole: &[0, 0, 8, 8],
                *const Whole: &[0, 0, 16, 16], i32: 2);
            let three = get!(u32, GdipSaveGraphics, Object: g);
            println!("    distintos {}", one != two && two != three);
            println!("    {}", call!(GdipRestoreGraphics, Object: g, u32: two));
            println!("    {:?}", world(g));
            println!("    {}", call!(GdipEndContainer, Object: g, u32: one));
            println!("    {:?}", world(g));
            println!("    {}", call!(GdipRestoreGraphics, Object: g, u32: one));
            println!("    {:?}", world(g));
            println!("    {}", call!(GdipRestoreGraphics, Object: g, u32: 12345));
        });
    }
}

pub unsafe fn others() {
    unsafe {
        println!("otras");
        board("medidas", |g| {
            run!(GdipSetPageUnit, Object: g, i32: 3);
            run!(GdipSetPageScale, Object: g, f32: 2.0);
            run!(GdipTranslateWorldTransform, Object: g, f32: 3.0, f32: 4.0, i32: 0);
            for (to, from) in [
                (0, 1),
                (1, 0),
                (2, 0),
                (0, 2),
                (1, 2),
                (2, 1),
                (2, 2),
                (3, 0),
            ] {
                let mut points = [[1.0f32, 2.0], [30.0, 40.0]];
                let status = call!(GdipTransformPoints, Object: g, i32: to, i32: from,
                    *mut Point: points.as_mut_ptr(), i32: 2);
                let mut whole = [[1, 2], [30, 40]];
                call!(GdipTransformPointsI, Object: g, i32: to, i32: from,
                    *mut [i32; 2]: whole.as_mut_ptr(), i32: 2);
                println!(
                    "    de {from} a {to}: {status} {:?} {whole:?}",
                    points.map(loose)
                );
            }
            run!(GdipResetPageTransform, Object: g);
            println!(
                "    {} {}",
                get!(i32, GdipGetPageUnit, Object: g),
                get!(f32, GdipGetPageScale, Object: g)
            );
            println!(
                "    contraste {}",
                get!(u32, GdipGetTextContrast, Object: g)
            );
            println!(
                "    {} {} {}",
                call!(GdipSetTextContrast, Object: g, u32: 12),
                call!(GdipSetTextContrast, Object: g, u32: 13),
                get!(u32, GdipGetTextContrast, Object: g)
            );
            let mut color = 0x80FF_8040u32;
            println!(
                "    más cercano {} {color:x}",
                call!(GdipGetNearestColor, Object: g, *mut u32: &mut color)
            );
            println!(
                "    comentario {}",
                call!(GdipComment, Object: g, u32: 4,
                *const u8: [1u8, 2, 3, 4].as_ptr())
            );
        });
        let mut matrix: Object = NONE;
        run!(GdipCreateMatrix3, *const Rect: &[2.0, 4.0, 10.0, 20.0],
            *const Point: [[1.0f32, 1.0], [21.0, 3.0], [0.0, 41.0]].as_ptr(),
            *mut Object: &mut matrix);
        println!(
            "  matriz {:?}",
            loose(get!([f32; 6], GdipGetMatrixElements, Object: matrix))
        );
        run!(GdipCreateMatrix3I, *const Whole: &[0, 0, 10, 20],
            *const [i32; 2]: [[1, 1], [11, 1], [1, 21]].as_ptr(), *mut Object: &mut matrix);
        println!(
            "  matriz {:?}",
            loose(get!([f32; 6], GdipGetMatrixElements, Object: matrix))
        );
        let turned = get!(Object, GdipCreateMatrix2, f32: 0.5, f32: 1.5, f32: -2.5, f32: 1.0,
            f32: 9.0, f32: 9.0);
        let mut points = [[1, 2], [-3, 4]];
        run!(GdipVectorTransformMatrixPointsI, Object: turned, *mut [i32; 2]: points.as_mut_ptr(),
            i32: 2);
        println!("  distancias {points:?}");

        // An image that is kept ready to be drawn.
        let image = bitmap(16, 16, ARGB);
        let own = get!(Object, GdipGetImageGraphicsContext, Object: image);
        run!(GdipGraphicsClear, Object: own, u32: 0x8000_00FF);
        board("preparada", |g| {
            let cached = get!(Object, GdipCreateCachedBitmap, Object: image, Object: g);
            println!(
                "    {}",
                call!(GdipDrawCachedBitmap, Object: g, Object: cached, i32: 20,
                i32: 4)
            );
            run!(GdipTranslateWorldTransform, Object: g, f32: 2.0, f32: 3.0, i32: 0);
            println!(
                "    {}",
                call!(GdipDrawCachedBitmap, Object: g, Object: cached, i32: 0,
                i32: 24)
            );
            run!(GdipRotateWorldTransform, Object: g, f32: 3.0, i32: 0);
            println!(
                "    {}",
                call!(GdipDrawCachedBitmap, Object: g, Object: cached, i32: 0,
                i32: 0)
            );
            run!(GdipDeleteCachedBitmap, Object: cached);
        });

        // Icons.
        let half = get!(Object, GdipCreateSolidFill, u32: RED);
        run!(GdipFillRectangleI, Object: own, Object: half, i32: 0, i32: 0, i32: 8, i32: 8);
        let icon = get!(Object, GdipCreateHICONFromBitmap, Object: image);
        let back = get!(Object, GdipCreateBitmapFromHICON, Object: icon);
        println!(
            "  icono {:?} {:x} {:x} {:x} formato {:x}",
            size(back),
            pixel(back, 2, 2),
            pixel(back, 12, 2),
            pixel(back, 12, 12),
            get!(i32, GdipGetImagePixelFormat,
            Object: back)
        );
        for alpha in [0x01u32, 0x40, 0x7F, 0x80, 0xC0, 0xFE, 0xFF] {
            run!(GdipGraphicsClear, Object: own, u32: alpha << 24 | 0x40_80C0);
            let icon = get!(Object, GdipCreateHICONFromBitmap, Object: image);
            let back = get!(Object, GdipCreateBitmapFromHICON, Object: icon);
            let mut info = IconInfo::default();
            GetIconInfo(icon, &mut info);
            println!(
                "  icono con {alpha:x}: {:x} {:x?} {:x?}",
                pixel(back, 3, 3),
                bits_of(info.color),
                bits_of(info.mask)
            );
        }
        println!("  paleta {}", !get_palette().is_null());
    }
}

unsafe fn get_palette() -> Object {
    type Function = unsafe extern "system" fn() -> Object;
    unsafe {
        let function: Function = mem::transmute(function("GdipCreateHalftonePalette"));
        function()
    }
}

/// Letters placed one by one.
pub unsafe fn letters(fonts: Object) {
    unsafe {
        println!("letras sueltas");
        let family = get!(Object, GdipCreateFontFamilyFromName,
            *const u16: wide("Selawik").as_ptr(), Object: fonts);
        let font = get!(Object, GdipCreateFont, Object: family, f32: 20.0, i32: 0, i32: 2);
        let black = solid(0xFF00_0000);
        let text = wide("Hola");
        let points = [[4.0f32, 24.0], [20.0, 24.0], [30.0, 28.0], [38.0, 30.0]];
        for flags in [0, 1, 4, 5, 2] {
            let mut bounds = [0.0f32; 4];
            board(&format!("modo {flags}"), |g| {
                run!(GdipSetTextRenderingHint, Object: g, i32: 4);
                let status = call!(GdipDrawDriverString, Object: g, *const u16: text.as_ptr(),
                    i32: 4, Object: font, Object: black, *const Point: points.as_ptr(),
                    i32: flags, Object: NONE);
                let measured = call!(GdipMeasureDriverString, Object: g,
                    *const u16: text.as_ptr(), i32: 4, Object: font,
                    *const Point: points.as_ptr(), i32: flags, Object: NONE,
                    *mut Rect: &mut bounds);
                // What Windows measures lying down is nothing.
                let bounds = bounds.map(|value| if flags == 2 { 0.0 } else { value.round() });
                println!("    {status} {measured} {bounds:?}");
            });
        }
    }
}
