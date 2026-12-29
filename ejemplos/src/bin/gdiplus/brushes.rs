//! The brushes that are not a single color: gradients, textures and hatches.

use super::*;

/// The colors of a drawing, by squares of eight pixels: the average of each one.
pub unsafe fn blocks(image: Object) -> String {
    const SIDE: i32 = 8;
    unsafe {
        let (width, height) = size(image);
        let (columns, rows) = (width as i32 / SIDE, height as i32 / SIDE);
        let places = (0..rows).flat_map(|row| (0..columns).map(move |column| (column, row)));
        let texts = places.map(|(column, row)| {
            let mut sum = [0u32; 4];
            for at in 0..SIDE * SIDE {
                let (x, y) = (column * SIDE + at % SIDE, row * SIDE + at / SIDE);
                let [alpha, red, green, blue] = pixel(image, x, y).to_be_bytes().map(u32::from);
                let by = |part: u32| part * alpha / 255;
                for (sum, part) in sum.iter_mut().zip([by(red), by(green), by(blue), alpha]) {
                    *sum += part;
                }
            }
            // From 0 to 32.
            let [red, green, blue, alpha] =
                sum.map(|sum| (sum as f32 / (SIDE * SIDE * 8) as f32).round() as u32);
            match alpha {
                0 => "-".to_string(),
                _ => format!("{red}.{green}.{blue}/{alpha}"),
            }
        });
        texts.collect::<Vec<_>>().join(" ")
    }
}

pub const SIDE: i32 = 48;

/// Draws something with smoothed edges and writes how it looks.
pub unsafe fn board(name: &str, paint: impl FnOnce(Object)) {
    unsafe {
        let image = bitmap(SIDE, SIDE, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        run!(GdipSetSmoothingMode, Object: graphics, i32: 4);
        paint(graphics);
        println!("  {name}: {}", blocks(image));
        if std::env::var_os("SUMAS").is_some() {
            let alpha = |x: i32, y: i32| pixel(image, x, y) >> 24;
            let columns = (0..SIDE).map(|x| (0..SIDE).map(|y| alpha(x, y)).sum::<u32>());
            let rows = (0..SIDE).map(|y| (0..SIDE).map(|x| alpha(x, y)).sum::<u32>());
            println!("    columnas {:?}", columns.collect::<Vec<_>>());
            println!("    filas {:?}", rows.collect::<Vec<_>>());
        }
        run!(GdipDeleteGraphics, Object: graphics);
        run!(GdipDisposeImage, Object: image);
    }
}

pub unsafe fn fill_all(graphics: Object, brush: Object) {
    unsafe {
        run!(GdipFillRectangleI, Object: graphics, Object: brush, i32: 0, i32: 0, i32: SIDE,
            i32: SIDE);
    }
}

const BLUE: u32 = 0xFF00_00FF;
const GREEN: u32 = 0xFF00_FF00;

unsafe fn line(from: Point, to: Point, wrap: i32) -> Object {
    unsafe {
        get!(Object, GdipCreateLineBrush, *const Point: &from, *const Point: &to, u32: RED,
            u32: BLUE, i32: wrap)
    }
}

unsafe fn elements(name: &str, brush: Object) -> [f32; 6] {
    unsafe {
        let matrix = get!(Object, GdipCreateMatrix);
        let status = object_call(name, brush, matrix);
        assert!(status == 0, "{name}: {status}");
        get!([f32; 6], GdipGetMatrixElements, Object: matrix)
    }
}

/// Those that only take two objects.
pub unsafe fn object_call(name: &str, one: Object, other: Object) -> i32 {
    type Function = unsafe extern "system" fn(Object, Object) -> i32;
    unsafe {
        let function: Function = mem::transmute(function(name));
        function(one, other)
    }
}

pub unsafe fn lines() {
    unsafe {
        println!("degradados rectos");
        for wrap in 0..5 {
            let mut brush: Object = ptr::null_mut();
            let status = call!(GdipCreateLineBrush, *const Point: &[8.0, 0.0],
                *const Point: &[24.0, 16.0], u32: RED, u32: 0x8000_00FF, i32: wrap,
                *mut Object: &mut brush);
            if status != 0 {
                println!("  borde {wrap}: {status}");
                continue;
            }
            board(&format!("borde {wrap}"), |graphics| {
                fill_all(graphics, brush)
            });
            println!(
                "    {:?} {:?} {}",
                get!([f32; 4], GdipGetLineRect, Object: brush),
                rounded(elements("GdipGetLineTransform", brush)),
                get!(i32, GdipGetLineWrapMode, Object: brush),
            );
        }
        let mut same: Object = ptr::null_mut();
        println!(
            "  sin largo: {}",
            call!(GdipCreateLineBrush, *const Point: &[8.0, 8.0], *const Point: &[8.0, 8.0],
                u32: RED, u32: BLUE, i32: 0, *mut Object: &mut same)
        );
        let area = [4.0f32, 8.0, 32.0, 16.0];
        for mode in 0..5 {
            let mut brush: Object = ptr::null_mut();
            let status = call!(GdipCreateLineBrushFromRect, *const Rect: &area, u32: RED,
                u32: BLUE, i32: mode, i32: 0, *mut Object: &mut brush);
            if status != 0 {
                println!("  modo {mode}: {status}");
                continue;
            }
            board(&format!("modo {mode}"), |graphics| {
                fill_all(graphics, brush)
            });
            println!("    {:?}", rounded(elements("GdipGetLineTransform", brush)));
        }
        for (angle, scalable) in [(30.0, 0), (30.0, 1), (-100.0, 0), (200.0, 1)] {
            let brush = get!(Object, GdipCreateLineBrushFromRectWithAngle, *const Rect: &area,
                u32: RED, u32: BLUE, f32: angle, i32: scalable, i32: 0);
            board(&format!("ángulo {angle} {scalable}"), |graphics| {
                fill_all(graphics, brush);
            });
            println!("    {:?}", rounded(elements("GdipGetLineTransform", brush)));
        }

        for to in [
            [48.0, 0.0],
            [0.0, 48.0],
            [48.0, 16.0],
            [-16.0, 40.0],
            [-16.0, -0.5],
        ] {
            let brush = line([4.0, 0.0], to, 0);
            println!(
                "  hasta {to:?}: {:?} {:?}",
                get!([f32; 4], GdipGetLineRect, Object: brush),
                rounded(elements("GdipGetLineTransform", brush)),
            );
        }
        for (focus, scale, count) in [(1.0, 1.0, 256), (0.5, 0.5, 511), (0.25, 1.0, 511)] {
            let brush = line([0.0, 0.0], [48.0, 0.0], 0);
            run!(GdipSetLineSigmaBlend, Object: brush, f32: focus, f32: scale);
            let (mut factors, mut places) = (vec![0.0f32; count], vec![0.0f32; count]);
            run!(GdipGetLineBlend, Object: brush, *mut f32: factors.as_mut_ptr(),
                *mut f32: places.as_mut_ptr(), i32: count as i32);
            let some = (0..count).step_by(count / 8);
            let some = some.map(|at| format!("{:.3}:{:.3}", places[at], factors[at]));
            println!(
                "  campana {focus} {scale}: {}",
                some.collect::<Vec<_>>().join(" ")
            );
        }
        let across = || line([0.0, 0.0], [48.0, 0.0], 0);
        let brush = across();
        run!(GdipSetLineBlend, Object: brush, *const f32: [0.0f32, 1.0, 0.25].as_ptr(),
            *const f32: [0.0f32, 0.5, 1.0].as_ptr(), i32: 3);
        board("mezcla", |graphics| fill_all(graphics, brush));
        let count = get!(i32, GdipGetLineBlendCount, Object: brush);
        let (mut factors, mut places) = ([0.0f32; 3], [0.0f32; 3]);
        run!(GdipGetLineBlend, Object: brush, *mut f32: factors.as_mut_ptr(),
            *mut f32: places.as_mut_ptr(), i32: 3);
        println!("    {count} {factors:?} {places:?}");
        for (focus, scale) in [(0.5, 1.0), (0.25, 0.5), (0.0, 1.0), (1.0, 1.0)] {
            for name in ["GdipSetLineSigmaBlend", "GdipSetLineLinearBlend"] {
                let brush = across();
                type Function = unsafe extern "system" fn(Object, f32, f32) -> i32;
                let set: Function = mem::transmute(function(name));
                let status = set(brush, focus, scale);
                board(
                    &format!("{} {focus} {scale} {status}", &name[11..]),
                    |graphics| {
                        fill_all(graphics, brush);
                    },
                );
                println!("    {}", get!(i32, GdipGetLineBlendCount, Object: brush));
            }
        }
        let brush = across();
        println!(
            "  sin colores: {} {}",
            get!(i32, GdipGetLineBlendCount, Object: brush),
            get!(i32, GdipGetLinePresetBlendCount, Object: brush)
        );
        let set = |places: [f32; 3]| {
            call!(GdipSetLinePresetBlend, Object: brush,
                *const u32: [RED, GREEN, BLUE].as_ptr(), *const f32: places.as_ptr(), i32: 3)
        };
        println!(
            "  colores: {} {} {}",
            set([0.0, 0.25, 0.75]),
            set([0.1, 0.25, 1.0]),
            set([0.0, 0.25, 1.0])
        );
        board("de tres colores", |graphics| fill_all(graphics, brush));
        let (mut colors, mut places) = ([0u32; 3], [0.0f32; 3]);
        run!(GdipGetLinePresetBlend, Object: brush, *mut u32: colors.as_mut_ptr(),
            *mut f32: places.as_mut_ptr(), i32: 3);
        println!(
            "    {} {colors:x?} {places:?}",
            get!(i32, GdipGetLinePresetBlendCount, Object: brush)
        );
        let brush = across();
        println!(
            "  gamma {}",
            get!(i32, GdipGetLineGammaCorrection, Object: brush)
        );
        run!(GdipSetLineGammaCorrection, Object: brush, i32: 1);
        board("con gamma", |graphics| fill_all(graphics, brush));
        let brush = across();
        run!(GdipSetLineColors, Object: brush, u32: GREEN, u32: 0);
        run!(GdipScaleLineTransform, Object: brush, f32: 0.5, f32: 1.0, i32: 0);
        run!(GdipRotateLineTransform, Object: brush, f32: 90.0, i32: 1);
        run!(GdipTranslateLineTransform, Object: brush, f32: 0.0, f32: 8.0, i32: 1);
        board("girado", |graphics| fill_all(graphics, brush));
        println!(
            "    {:?} {:x?}",
            rounded(elements("GdipGetLineTransform", brush)),
            get!([u32; 2], GdipGetLineColors, Object: brush)
        );
        run!(GdipResetLineTransform, Object: brush);
        board("sin girar, con la vista girada", |graphics| {
            run!(GdipRotateWorldTransform, Object: graphics, f32: 45.0, i32: 0);
            run!(GdipFillRectangleI, Object: graphics, Object: brush, i32: 0, i32: 0,
                i32: 40, i32: 20);
        });
        println!(
            "  tipo {}, copia {}",
            get!(i32, GdipGetBrushType, Object: brush),
            get!(i32, GdipGetBrushType, Object: get!(Object, GdipCloneBrush, Object: brush))
        );
        board("lápiz con degradado", |graphics| {
            let pen = get!(Object, GdipCreatePen2, Object: across(), f32: 10.0, i32: 2);
            println!(
                "  tipo del lápiz {}",
                get!(i32, GdipGetPenFillType, Object: pen)
            );
            run!(GdipDrawLineI, Object: graphics, Object: pen, i32: 0, i32: 24, i32: 48,
                i32: 24);
        });
    }
}

fn rounded<const N: usize>(all: [f32; N]) -> [f32; N] {
    all.map(|value| (value * 100.0).round() / 100.0 + 0.0)
}

pub unsafe fn centered() {
    unsafe {
        println!("degradados desde el centro");
        let square = [[8.0f32, 8.0], [40.0, 8.0], [40.0, 40.0], [8.0, 40.0]];
        let make = |points: &[Point], wrap: i32| {
            get!(Object, GdipCreatePathGradient, *const Point: points.as_ptr(),
                i32: points.len() as i32, i32: wrap)
        };
        let surround = |brush: Object, colors: &[u32]| {
            let mut count = colors.len() as i32;
            let status = call!(GdipSetPathGradientSurroundColorsWithCount, Object: brush,
                *const u32: colors.as_ptr(), *mut i32: &mut count);
            (status, count)
        };
        let brush = make(&square, 4);
        board("sin tocar", |graphics| fill_all(graphics, brush));
        println!(
            "    centro {:x} {:?}, {} puntos, {} colores, {:?}, borde {}, gamma {}",
            get!(u32, GdipGetPathGradientCenterColor, Object: brush),
            get!(Point, GdipGetPathGradientCenterPoint, Object: brush),
            get!(i32, GdipGetPathGradientPointCount, Object: brush),
            get!(i32, GdipGetPathGradientSurroundColorCount, Object: brush),
            get!(Rect, GdipGetPathGradientRect, Object: brush),
            get!(i32, GdipGetPathGradientWrapMode, Object: brush),
            get!(i32, GdipGetPathGradientGammaCorrection, Object: brush),
        );
        run!(GdipSetPathGradientCenterColor, Object: brush, u32: RED);
        println!("    alrededor {:?}", surround(brush, &[BLUE]));
        board("dos colores", |graphics| fill_all(graphics, brush));
        println!(
            "    alrededor {:?}",
            surround(brush, &[BLUE, GREEN, 0, 0xFF80_8080])
        );
        board("cinco colores", |graphics| fill_all(graphics, brush));
        println!("    alrededor {:?}", surround(brush, &[BLUE, GREEN]));
        board("tres colores", |graphics| fill_all(graphics, brush));
        println!("    alrededor {:?}", surround(brush, &[BLUE; 5]));
        let mut colors = [0u32; 4];
        let mut count = 4;
        let status = call!(GdipGetPathGradientSurroundColorsWithCount, Object: brush,
            *mut u32: colors.as_mut_ptr(), *mut i32: &mut count);
        println!("    son {status} {count} {colors:x?}");
        run!(GdipSetPathGradientCenterPoint, Object: brush, *const Point: &[16.0, 16.0]);
        surround(brush, &[BLUE]);
        board("centro movido", |graphics| fill_all(graphics, brush));
        run!(GdipSetPathGradientCenterPoint, Object: brush, *const Point: &[0.0, 24.0]);
        board("centro fuera", |graphics| fill_all(graphics, brush));
        run!(GdipSetPathGradientCenterPoint, Object: brush, *const Point: &[24.0, 24.0]);
        run!(GdipSetPathGradientFocusScales, Object: brush, f32: 0.5, f32: 0.25);
        board("con foco", |graphics| fill_all(graphics, brush));
        let (mut x, mut y) = (0.0f32, 0.0f32);
        run!(GdipGetPathGradientFocusScales, Object: brush, *mut f32: &mut x, *mut f32: &mut y);
        println!("    {x} {y}");
        run!(GdipSetPathGradientFocusScales, Object: brush, f32: 0.0, f32: 0.0);
        run!(GdipSetPathGradientBlend, Object: brush, *const f32: [0.0f32, 1.0, 0.0].as_ptr(),
            *const f32: [0.0f32, 0.5, 1.0].as_ptr(), i32: 3);
        board("mezcla", |graphics| fill_all(graphics, brush));
        run!(GdipSetPathGradientPresetBlend, Object: brush,
            *const u32: [GREEN, RED, BLUE].as_ptr(), *const f32: [0.0f32, 0.25, 1.0].as_ptr(),
            i32: 3);
        board("de tres colores", |graphics| fill_all(graphics, brush));
        println!(
            "    {} {}",
            get!(i32, GdipGetPathGradientPresetBlendCount, Object: brush),
            get!(i32, GdipGetPathGradientBlendCount, Object: brush)
        );
        run!(GdipSetPathGradientSigmaBlend, Object: brush, f32: 1.0, f32: 1.0);
        board("campana", |graphics| fill_all(graphics, brush));
        run!(GdipSetPathGradientLinearBlend, Object: brush, f32: 0.5, f32: 1.0);
        board("triángulo", |graphics| fill_all(graphics, brush));
        run!(GdipSetPathGradientLinearBlend, Object: brush, f32: 1.0, f32: 1.0);
        run!(GdipSetPathGradientGammaCorrection, Object: brush, i32: 1);
        board("con gamma", |graphics| fill_all(graphics, brush));
        for wrap in 0..4 {
            let small = make(&[[0.0, 0.0], [20.0, 0.0], [0.0, 20.0]], wrap);
            run!(GdipSetPathGradientCenterColor, Object: small, u32: RED);
            surround(small, &[BLUE, GREEN]);
            board(&format!("borde {wrap}"), |graphics| {
                fill_all(graphics, small)
            });
        }
        let path = get!(Object, GdipCreatePath, i32: 0);
        run!(GdipAddPathEllipseI, Object: path, i32: 4, i32: 8, i32: 40, i32: 32);
        let round = get!(Object, GdipCreatePathGradientFromPath, Object: path);
        run!(GdipSetPathGradientCenterColor, Object: round, u32: RED);
        println!(
            "  de una elipse: {:?}, {} puntos, {} colores, borde {}, alrededor {:?}",
            get!(Point, GdipGetPathGradientCenterPoint, Object: round).map(f32::round),
            get!(i32, GdipGetPathGradientPointCount, Object: round),
            get!(i32, GdipGetPathGradientSurroundColorCount, Object: round),
            get!(i32, GdipGetPathGradientWrapMode, Object: round),
            surround(round, &[BLUE]),
        );
        board("elipse", |graphics| fill_all(graphics, round));
        run!(GdipScalePathGradientTransform, Object: round, f32: 0.5, f32: 0.5, i32: 0);
        run!(GdipTranslatePathGradientTransform, Object: round, f32: 8.0, f32: 0.0, i32: 1);
        board("elipse pequeña", |graphics| fill_all(graphics, round));
        println!(
            "    {:?}",
            rounded(elements("GdipGetPathGradientTransform", round))
        );
        println!("  tipo {}", get!(i32, GdipGetBrushType, Object: round));
        let mut none: Object = ptr::null_mut();
        println!(
            "  con un punto: {}",
            call!(GdipCreatePathGradient, *const Point: square.as_ptr(), i32: 1, i32: 0,
                *mut Object: &mut none)
        );
    }
}

pub unsafe fn textures() {
    unsafe {
        println!("texturas");
        let image = bitmap(16, 16, ARGB);
        for at in 0..256 {
            let (x, y) = (at % 16, at / 16);
            let color = match (x < 8, y < 8) {
                (true, true) => RED,
                (false, true) => GREEN,
                (true, false) => BLUE,
                _ => 0x8000_0000,
            };
            run!(GdipBitmapSetPixel, Object: image, i32: x, i32: y, u32: color);
        }
        for wrap in 0..5 {
            let brush = get!(Object, GdipCreateTexture, Object: image, i32: wrap);
            board(&format!("borde {wrap}"), |graphics| {
                fill_all(graphics, brush)
            });
        }
        let part = get!(Object, GdipCreateTexture2, Object: image, i32: 0, f32: 8.0, f32: 0.0,
            f32: 8.0, f32: 16.0);
        board("un trozo", |graphics| fill_all(graphics, part));
        let mut none: Object = ptr::null_mut();
        println!(
            "  trozo de fuera: {}",
            call!(GdipCreateTexture2, Object: image, i32: 0, f32: 8.0, f32: 0.0, f32: 16.0,
                f32: 16.0, *mut Object: &mut none)
        );
        let attributes = get!(Object, GdipCreateImageAttributes);
        run!(GdipSetImageAttributesWrapMode, Object: attributes, i32: 3, u32: 0, i32: 0);
        let brush = get!(Object, GdipCreateTextureIAI, Object: image, Object: attributes, i32: 0,
            i32: 0, i32: 16, i32: 16);
        board("con atributos", |graphics| fill_all(graphics, brush));
        println!(
            "    borde {}",
            get!(i32, GdipGetTextureWrapMode, Object: brush)
        );
        run!(GdipSetTextureWrapMode, Object: brush, i32: 0);
        run!(GdipTranslateTextureTransform, Object: brush, f32: 8.0, f32: 0.0, i32: 0);
        run!(GdipScaleTextureTransform, Object: brush, f32: 2.0, f32: 1.0, i32: 0);
        board("movida y ancha", |graphics| {
            run!(GdipSetInterpolationMode, Object: graphics, i32: 5);
            fill_all(graphics, brush);
        });
        println!(
            "    {:?}",
            rounded(elements("GdipGetTextureTransform", brush))
        );
        run!(GdipResetTextureTransform, Object: brush);
        board("con la vista girada", |graphics| {
            run!(GdipRotateWorldTransform, Object: graphics, f32: 90.0, i32: 1);
            run!(GdipTranslateWorldTransform, Object: graphics, f32: 48.0, f32: 0.0, i32: 1);
            fill_all(graphics, brush);
        });
        let again = get!(Object, GdipGetTextureImage, Object: brush);
        println!(
            "  tipo {}, imagen {:?} {:#x}",
            get!(i32, GdipGetBrushType, Object: brush),
            size(again),
            pixel(again, 9, 9)
        );
    }
}

/// Each hatch, as eight rows of eight pixels.
pub unsafe fn hatches() {
    unsafe {
        println!("tramas");
        for style in -1..54 {
            let mut brush: Object = ptr::null_mut();
            let status = call!(GdipCreateHatchBrush, i32: style, u32: 0xFFFF_FFFF,
                u32: 0xFF00_0000, *mut Object: &mut brush);
            if status != 0 {
                println!("  {style}: {status}");
                continue;
            }
            let image = bitmap(16, 16, ARGB);
            let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
            run!(GdipFillRectangleI, Object: graphics, Object: brush, i32: 0, i32: 0, i32: 16,
                i32: 16);
            let rows = (0..8).map(|y| {
                let row = (0..8).map(|x| format!("{:02x}", pixel(image, x, y) & 255));
                row.collect::<String>()
            });
            println!("  {style}: {}", rows.collect::<Vec<_>>().join(" "));
            run!(GdipDeleteGraphics, Object: graphics);
            run!(GdipDisposeImage, Object: image);
        }
        let brush = get!(Object, GdipCreateHatchBrush, i32: 12, u32: RED, u32: BLUE);
        println!(
            "  estilo {} {:x} {:x}",
            get!(i32, GdipGetHatchStyle, Object: brush),
            get!(u32, GdipGetHatchForegroundColor, Object: brush),
            get!(u32, GdipGetHatchBackgroundColor, Object: brush),
        );
        let image = bitmap(16, 16, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        run!(GdipSetRenderingOrigin, Object: graphics, i32: 3, i32: 2);
        let line = get!(Object, GdipCreateHatchBrush, i32: 4, u32: RED, u32: BLUE);
        run!(GdipFillRectangleI, Object: graphics, Object: line, i32: 0, i32: 0, i32: 16,
            i32: 16);
        let red = |x: i32, y: i32| pixel(image, x, y) == RED;
        println!(
            "  origen: columna {:?}, fila {:?}",
            (0..8).find(|&x| red(x, 5) && red(x, 6)),
            (0..8).find(|&y| red(1, y) && red(2, y)),
        );
        let (mut x, mut y) = (0, 0);
        run!(GdipGetRenderingOrigin, Object: graphics, *mut i32: &mut x, *mut i32: &mut y);
        println!("    {x} {y}");
    }
}
