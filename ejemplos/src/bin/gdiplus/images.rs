//! Images: their colors changed when drawing, pieces, histograms, palettes and saving them.

use super::*;
use crate::brushes::board;

const NONE: Object = ptr::null_mut();
type Mixer = [[f32; 5]; 5];

/// Grays, inks, mixtures and some translucent ones.
const COLORS: [u32; 24] = [
    0xFF00_0000,
    0xFF20_2020,
    0xFF40_4040,
    0xFF60_6060,
    0xFF80_8080,
    0xFFA0_A0A0,
    0xFFC0_C0C0,
    0xFFE0_E0E0,
    0xFFFF_FFFF,
    0xFFFF_0000,
    0xFF00_FF00,
    0xFF00_00FF,
    0xFFFF_FF00,
    0xFF00_FFFF,
    0xFFFF_00FF,
    0xFF10_80F0,
    0xFFC8_6432,
    0xFF32_9664,
    0xFF7F_4020,
    0xFF20_407F,
    0x80FF_8040,
    0x4020_C0E0,
    0xC060_6060,
    0x0000_0000,
];

pub unsafe fn strip(format: i32) -> Object {
    unsafe {
        let image = bitmap(24, 1, format);
        for (x, &color) in COLORS.iter().enumerate() {
            run!(GdipBitmapSetPixel, Object: image, i32: x as i32, i32: 0, u32: color);
        }
        image
    }
}

/// The first row, color by color, with what is allowed to differ: red, green, blue and opacity.
pub unsafe fn row(image: Object) -> String {
    unsafe { parts(image, 1) }
}

/// The same from 0 to 32, for what is only similar.
pub unsafe fn loose_row(image: Object) -> String {
    unsafe { parts(image, 8) }
}

unsafe fn parts(image: Object, by: u32) -> String {
    unsafe {
        let (width, _) = size(image);
        let colors = (0..width as i32).map(|x| {
            let parts = pixel(image, x, 0).to_be_bytes().map(u32::from);
            let [alpha, red, green, blue] = parts.map(|part| (part + by / 2) / by);
            match alpha {
                0 => "-".into(),
                _ => format!("{red}.{green}.{blue}/{alpha}"),
            }
        });
        colors.collect::<Vec<_>>().join(" ")
    }
}

const SAME: Mixer = [
    [1.0, 0.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 0.0, 1.0],
];

const GRAY: Mixer = [
    [0.3, 0.3, 0.3, 0.0, 0.0],
    [0.59, 0.59, 0.59, 0.0, 0.0],
    [0.11, 0.11, 0.11, 0.0, 0.0],
    [0.0, 0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 0.0, 1.0],
];

pub unsafe fn attributes() {
    unsafe {
        println!("atributos");
        let test = |name: &str, set: &dyn Fn(Object)| {
            let attributes = get!(Object, GdipCreateImageAttributes);
            set(attributes);
            let image = strip(ARGB);
            let target = bitmap(24, 1, ARGB);
            let graphics = get!(Object, GdipGetImageGraphicsContext, Object: target);
            run!(GdipDrawImageRectRectI, Object: graphics, Object: image, i32: 0, i32: 0,
                i32: 24, i32: 1, i32: 0, i32: 0, i32: 24, i32: 1, i32: 2, Object: attributes,
                Object: NONE, Object: NONE);
            let colors = row(target);
            let count = if name == "grises aparte" { 22 } else { 24 };
            let some: Vec<&str> = colors.split(' ').take(count).collect();
            println!("  {name}: {}", some.join(" "));
        };
        test("nada", &|_| ());
        test("a grises", &|own| {
            run!(GdipSetImageAttributesColorMatrix, Object: own, i32: 1, i32: 1,
                *const Mixer: &GRAY, *const Mixer: ptr::null(), i32: 0);
        });
        let mut other = SAME;
        other[0] = [0.5, 0.25, 0.0, 0.0, 0.0];
        other[1][3] = -0.5;
        other[4] = [0.1, -0.2, 0.4, 0.0, 1.0];
        test("mezcla", &|own| {
            run!(GdipSetImageAttributesColorMatrix, Object: own, i32: 0, i32: 1,
                *const Mixer: &other, *const Mixer: ptr::null(), i32: 0);
        });
        test("mezcla sin grises", &|own| {
            run!(GdipSetImageAttributesColorMatrix, Object: own, i32: 1, i32: 1,
                *const Mixer: &other, *const Mixer: ptr::null(), i32: 1);
        });
        let mut half = SAME;
        half[0][0] = 0.5;
        // In Windows, with this what was translucent becomes opaque: only the first ones count.
        test("grises aparte", &|own| {
            run!(GdipSetImageAttributesColorMatrix, Object: own, i32: 1, i32: 1,
                *const Mixer: &other, *const Mixer: &half, i32: 2);
        });
        for gamma in [0.5f32, 2.2] {
            test(&format!("gamma {gamma}"), &|own| {
                run!(GdipSetImageAttributesGamma, Object: own, i32: 1, i32: 1, f32: gamma);
            });
        }
        for threshold in [0.3f32, 0.5, 0.502] {
            test(&format!("umbral {threshold}"), &|own| {
                run!(GdipSetImageAttributesThreshold, Object: own, i32: 1, i32: 1,
                    f32: threshold);
            });
        }
        test("sin algunos", &|own| {
            run!(GdipSetImageAttributesColorKeys, Object: own, i32: 1, i32: 1,
                u32: 0xFF20_2020, u32: 0xFF80_80FF);
        });
        test("cambiados", &|own| {
            let map = [
                [0xFFFF_0000u32, 0xFF12_3456],
                [0x80FF_8040, 0x4000_FF00],
                [0xFFFF, 0xFF],
            ];
            run!(GdipSetImageAttributesRemapTable, Object: own, i32: 1, i32: 1, u32: 3,
                *const [u32; 2]: map.as_ptr());
        });
        // The inks are left out: Windows calculates them with a color profile.
        test("varios", &|own| {
            run!(GdipSetImageAttributesColorMatrix, Object: own, i32: 1, i32: 1,
                *const Mixer: &half, *const Mixer: ptr::null(), i32: 0);
            run!(GdipSetImageAttributesGamma, Object: own, i32: 1, i32: 1, f32: 2.0);
            run!(GdipSetImageAttributesColorKeys, Object: own, i32: 1, i32: 1,
                u32: 0xFF7E_0000, u32: 0xFF81_FFFF);
            let map = [[0xFFFF_FFFFu32, 0xFF80_0000]];
            run!(GdipSetImageAttributesRemapTable, Object: own, i32: 1, i32: 1, u32: 1,
                *const [u32; 2]: map.as_ptr());
        });
        test("de todos y de imágenes", &|own| {
            run!(GdipSetImageAttributesGamma, Object: own, i32: 0, i32: 1, f32: 2.0);
            run!(GdipSetImageAttributesThreshold, Object: own, i32: 1, i32: 1, f32: 0.5);
        });
        test("sin nada", &|own| {
            run!(GdipSetImageAttributesGamma, Object: own, i32: 1, i32: 1, f32: 2.0);
            run!(GdipSetImageAttributesNoOp, Object: own, i32: 1, i32: 1);
        });
        test("de imágenes, ninguno", &|own| {
            run!(GdipSetImageAttributesGamma, Object: own, i32: 0, i32: 1, f32: 2.0);
            run!(GdipSetImageAttributesToIdentity, Object: own, i32: 1);
        });
        test("quitado", &|own| {
            run!(GdipSetImageAttributesGamma, Object: own, i32: 0, i32: 1, f32: 2.0);
            run!(GdipSetImageAttributesThreshold, Object: own, i32: 1, i32: 1, f32: 0.5);
            run!(GdipResetImageAttributes, Object: own, i32: 1);
        });
    }
}

unsafe fn quarters(side: i32) -> Object {
    unsafe {
        let image = bitmap(side, side, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        let half = side / 2;
        for (at, color) in [RED, 0xFF00_FF00, 0xFF00_00FF, 0xFFFF_FFFF]
            .into_iter()
            .enumerate()
        {
            run!(GdipFillRectangleI, Object: graphics, Object: brush(color),
                i32: at as i32 % 2 * half, i32: at as i32 / 2 * half, i32: half, i32: half);
        }
        run!(GdipDeleteGraphics, Object: graphics);
        image
    }
}

pub unsafe fn pieces() {
    unsafe {
        println!("trozos");
        let image = quarters(32);
        for density in [96.0f32, 192.0] {
            run!(GdipBitmapSetResolution, Object: image, f32: density, f32: density);
            for unit in 0..8 {
                board(&format!("a {density}, en {unit}"), |g| {
                    let size = match unit {
                        4 => 0.25,
                        6 => 6.0,
                        _ => 24.0,
                    };
                    println!(
                        "    {}",
                        call!(GdipDrawImagePointRect, Object: g, Object: image,
                        f32: 4.0, f32: 4.0, f32: size / 3.0, f32: 0.0, f32: size, f32: size,
                        i32: unit)
                    );
                });
            }
        }
        run!(GdipBitmapSetResolution, Object: image, f32: 96.0, f32: 96.0);
        board("entero", |g| {
            run!(GdipSetPageUnit, Object: g, i32: 3);
            run!(GdipDrawImagePointRectI, Object: g, Object: image, i32: 4, i32: 4, i32: 8,
                i32: 8, i32: 16, i32: 16, i32: 2);
        });
        let points = [[4.0f32, 8.0], [36.0, 4.0], [12.0, 40.0]];
        board("en un paralelogramo", |g| {
            run!(GdipDrawImagePointsRect, Object: g, Object: image, *const Point: points.as_ptr(),
                i32: 3, f32: 8.0, f32: 8.0, f32: 16.0, f32: 16.0, i32: 2, Object: NONE,
                Object: NONE, Object: NONE);
            let mut whole = [[0; 2]; 4];
            println!(
                "    {}",
                call!(GdipDrawImagePointsRectI, Object: g, Object: image,
                *const [i32; 2]: whole.as_mut_ptr(), i32: 4, i32: 0, i32: 0, i32: 8, i32: 8,
                i32: 2, Object: NONE, Object: NONE, Object: NONE)
            );
            println!(
                "    {}",
                call!(GdipDrawImagePointsRectI, Object: g, Object: image,
                *const [i32; 2]: whole.as_mut_ptr(), i32: 2, i32: 0, i32: 0, i32: 8, i32: 8,
                i32: 2, Object: NONE, Object: NONE, Object: NONE)
            );
        });
        for unit in [0, 1, 3] {
            board(&format!("rectángulo en {unit}"), |g| {
                println!(
                    "    {}",
                    call!(GdipDrawImageRectRectI, Object: g, Object: image,
                    i32: 4, i32: 4, i32: 40, i32: 40, i32: 0, i32: 0, i32: 12, i32: 24, i32: unit,
                    Object: NONE, Object: NONE, Object: NONE)
                );
            });
        }
        board("con otra vista", |g| {
            let matrix = get!(Object, GdipCreateMatrix2, f32: 0.5, f32: 0.0, f32: 0.0, f32: 1.0,
                f32: 8.0, f32: 4.0);
            println!(
                "    {}",
                call!(GdipDrawImageFX, Object: g, Object: image,
                *const Rect: &[8.0, 8.0, 24.0, 24.0], Object: matrix, Object: NONE,
                Object: NONE, i32: 2)
            );
        });
        board("entera", |g| {
            println!(
                "    {}",
                call!(GdipDrawImageFX, Object: g, Object: image,
                *const Rect: ptr::null(), Object: NONE, Object: NONE, Object: NONE, i32: 2)
            );
        });
    }
}

pub unsafe fn histograms() {
    unsafe {
        println!("histogramas");
        let image = strip(ARGB);
        for format in 0..9 {
            let mut count = 0u32;
            let status = call!(GdipBitmapGetHistogramSize, i32: format, *mut u32: &mut count);
            println!("  tamaño {format}: {status} {count}");
            let mut parts = [[0u32; 256]; 4];
            for used in 1..5 {
                let place = |at: usize, parts: &mut [[u32; 256]; 4]| match at < used {
                    true => parts[at].as_mut_ptr(),
                    false => ptr::null_mut(),
                };
                let places = [0, 1, 2, 3].map(|at| place(at, &mut parts));
                let status = call!(GdipBitmapGetHistogram, Object: image, i32: format,
                    u32: 256, *mut u32: places[0], *mut u32: places[1], *mut u32: places[2],
                    *mut u32: places[3]);
                if status != 0 {
                    println!("    con {used}: {status}");
                    continue;
                }
                for part in &parts[..used] {
                    let some = part.iter().enumerate().filter(|(_, count)| **count != 0);
                    let some = some.map(|(at, count)| format!("{at:x}:{count}"));
                    println!("    con {used}: {}", some.collect::<Vec<_>>().join(" "));
                }
            }
        }
        let mut one = [0u32; 256];
        println!(
            "  con menos sitio: {}",
            call!(GdipBitmapGetHistogram, Object: image, i32: 3,
            u32: 255, *mut u32: one.as_mut_ptr(), Object: NONE, Object: NONE, Object: NONE)
        );
    }
}

#[repr(C)]
struct Palette {
    flags: u32,
    count: u32,
    colors: [u32; 256],
}

fn text_of(palette: &Palette) -> String {
    let count = (palette.count as usize).min(256);
    let colors = palette.colors[..count].iter();
    let colors: Vec<String> = colors.map(|color| format!("{color:x}")).collect();
    format!("{:x} {count} {}", palette.flags, colors.join(" "))
}

/// Whether each color is one of the most similar ones in the palette: `-` if it is transparent.
unsafe fn near(image: Object, palette: &Palette) -> String {
    /// How much further away it can be, squared.
    const MORE: i32 = 6000;
    unsafe {
        let away = |one: u32, other: u32| -> i32 {
            let parts = one
                .to_be_bytes()
                .into_iter()
                .zip(other.to_be_bytes())
                .skip(1);
            parts
                .map(|(one, other)| (one as i32 - other as i32).pow(2))
                .sum()
        };
        let colors = &palette.colors[..palette.count as usize];
        let texts = COLORS.iter().enumerate().map(|(x, &color)| {
            let given = pixel(image, x as i32, 0);
            let least = colors
                .iter()
                .map(|&other| away(color, other))
                .min()
                .unwrap_or(0);
            match given >> 24 {
                0 => '-',
                _ if away(color, given) <= least + MORE => '=',
                _ => '?',
            }
        });
        texts.collect()
    }
}

pub unsafe fn palettes() {
    unsafe {
        println!("paletas");
        let image = strip(ARGB);
        for kind in 0..11 {
            for is_clear in [0, 1] {
                let mut palette = Palette {
                    flags: 9,
                    count: 256,
                    colors: [0x55; 256],
                };
                let status = call!(GdipInitializePalette, *mut Palette: &mut palette, i32: kind,
                    i32: 16, i32: is_clear, Object: image);
                // Each one chooses the optimal ones in its own way.
                match kind {
                    1 => println!(
                        "  {kind} {is_clear}: {status} {:x} {}",
                        palette.flags, palette.count
                    ),
                    _ => println!("  {kind} {is_clear}: {status} {}", text_of(&palette)),
                }
            }
        }
        let mut palette = Palette {
            flags: 0,
            count: 5,
            colors: [0; 256],
        };
        println!(
            "  sin sitio: {} {}",
            call!(GdipInitializePalette, *mut Palette: &mut palette,
            i32: 4, i32: 0, i32: 0, Object: NONE),
            palette.count
        );

        // A ramp, so that the pattern can be seen.
        let ramp = || {
            let image = bitmap(16, 16, ARGB);
            for at in 0..256 {
                let gray = at as u32;
                run!(GdipBitmapSetPixel, Object: image, i32: at % 16, i32: at / 16,
                    u32: 0xFF00_0000 | (gray * 0x1_0101));
            }
            image
        };
        const BIT_1: i32 = 0x3_0101;
        const BIT_4: i32 = 0x3_0402;
        const BIT_8: i32 = 0x3_0803;
        for dither in 0..11 {
            let image = ramp();
            let mut palette = Palette {
                flags: 0,
                count: 256,
                colors: [0; 256],
            };
            run!(GdipInitializePalette, *mut Palette: &mut palette, i32: 2, i32: 0, i32: 0,
                Object: NONE);
            let status = call!(GdipBitmapConvertFormat, Object: image, i32: BIT_1, i32: dither,
                i32: 2, *mut Palette: &mut palette, f32: 0.0);
            println!(
                "  trama {dither}: {status} {:x}",
                get!(i32, GdipGetImagePixelFormat, Object: image)
            );
            // The ones that spread the error are similar, but not the same.
            if status == 0 && dither == 9 {
                let count = |rows: i32| {
                    let points =
                        (0..64).filter(|at| pixel(image, at % 16, rows * 4 + at / 16) & 1 != 0);
                    points.count()
                };
                println!("  {}.{}.{}/{}", count(0), count(1), count(2), count(3));
            } else if status == 0 {
                for y in 0..16 {
                    let row = (0..16).map(|x| match pixel(image, x, y) & 1 {
                        0 => '.',
                        _ => '#',
                    });
                    println!("  |{}", row.collect::<String>());
                }
            }
        }
        for (format, kind, dither) in [
            (BIT_4, 2, 1),
            (BIT_8, 4, 1),
            (BIT_8, 4, 9),
            (BIT_8, 4, 2),
            (BIT_8, 7, 1),
            (BIT_8, 1, 1),
            (BIT_4, 3, 1),
            (RGB_24, 0, 0),
            (0x2_1005, 0, 0),
            (0x2_1006, 0, 3),
            (0x6_1007, 0, 0),
            (0xE_200B, 0, 0),
        ] {
            for alpha in [0.0f32, 50.0] {
                let image = strip(ARGB);
                let mut palette = Palette {
                    flags: 0,
                    count: 256,
                    colors: [0; 256],
                };
                let is_indexed = format & 0x1_0000 != 0;
                if is_indexed {
                    run!(GdipInitializePalette, *mut Palette: &mut palette, i32: kind, i32: 16,
                        i32: (alpha > 0.0) as i32, Object: image);
                }
                let place = if is_indexed {
                    &raw mut palette
                } else {
                    ptr::null_mut()
                };
                let status = call!(GdipBitmapConvertFormat, Object: image, i32: format,
                    i32: dither, i32: kind, *mut Palette: place, f32: alpha);
                let is_near = matches!(dither, 1 | 9) && status == 0;
                let colors = match is_near {
                    true if kind == 1 => String::new(),
                    true => near(image, &palette),
                    false => row(image),
                };
                println!(
                    "  a {format:x} {kind} {dither} {alpha}: {status} {:x} {colors}",
                    get!(i32, GdipGetImagePixelFormat, Object: image),
                );
            }
        }
    }
}
