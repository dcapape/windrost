//! Effects on images.

use super::*;
use crate::brushes::board;
use crate::images::{loose_row, row, strip};

const NONE: Object = ptr::null_mut();
type Class = [u32; 4];

pub const BLUR: Class = [0x633C_80A4, 0x482B_1843, 0x28BE_F29E, 0xD4FD_C534];
pub const SHARPEN: Class = [0x63CB_F3EE, 0x402C_C526, 0xC562_718F, 0x4251_BF40];
pub const MATRIX: Class = [0x718F_2615, 0x40E3_7933, 0x685F_11A5, 0x74DD_14FE];
pub const TABLE: Class = [0xA7CE_72A9, 0x40D7_0F7F, 0xC0D0_CCB3, 0x1232_5C2D];
pub const BRIGHTNESS: Class = [0xD3A1_DBE1, 0x4C17_8EC4, 0x97EA_4C9F, 0x3D34_1CAD];
pub const HUE: Class = [0x8B2D_D6C3, 0x4D87_EB07, 0x0871_F0A5, 0x5F9C_6AE2];
pub const LEVELS: Class = [0x99C3_54EC, 0x4F3A_2A31, 0xA817_348C, 0x253A_B303];
pub const TINT: Class = [0x1077_AF00, 0x4441_2848, 0xAD44_8994, 0x2C7A_2D4C];
pub const BALANCE: Class = [0x537E_597D, 0x48DA_251E, 0xCA29_6496, 0xF870_6B49];
pub const RED_EYE: Class = [0x74D2_9D05, 0x4266_69A4, 0xC53C_4995, 0x32B6_3628];
pub const CURVE: Class = [0xDD6A_0022, 0x4A67_58E4, 0x8ED4_9B9D, 0x3DA5_81B8];

pub unsafe fn effect<P>(class: &Class, parameters: &P) -> Object {
    unsafe {
        let effect = get!(Object, GdipCreateEffect, *const Class: class);
        run!(GdipSetEffectParameters, Object: effect, Object: (&raw const *parameters).cast_mut().cast(),
            u32: size_of::<P>() as u32);
        effect
    }
}

/// `is_loose`: Windows does something similar, but not the same.
unsafe fn apply(name: &str, effect: Object, is_loose: bool) {
    unsafe {
        let image = strip(ARGB);
        let status = call!(GdipBitmapApplyEffect, Object: image, Object: effect, Object: NONE,
            i32: 0, Object: NONE, Object: NONE);
        let colors = if is_loose {
            loose_row(image)
        } else {
            row(image)
        };
        println!("  {name}: {status} {colors}");
    }
}

/// How opaque a row is, in groups of four. In Windows the colors of what is blurred come out dark
/// where it is translucent, and here they do not: only the opacity is compared.
unsafe fn alphas(image: Object, columns: std::ops::Range<i32>, y: i32) -> String {
    unsafe {
        let parts: Vec<u32> = columns.map(|x| pixel(image, x, y) >> 24).collect();
        let (groups, _) = parts.as_chunks::<4>();
        let texts = groups.iter().map(|[a, b, c, d]| format!("{a}.{b}.{c}/{d}"));
        texts.collect::<Vec<_>>().join(" ")
    }
}

/// A small image with a line and a bar, from top to bottom: with a small radius, Windows 11 only
/// blurs across, and we do it both ways.
unsafe fn dots() -> Object {
    unsafe {
        let image = bitmap(48, 48, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        run!(GdipFillRectangleI, Object: graphics, Object: brush(RED), i32: 12, i32: 0, i32: 1,
            i32: 48);
        run!(GdipFillRectangleI, Object: graphics, Object: brush(0xFF00_00FF), i32: 24, i32: 0,
            i32: 24, i32: 48);
        run!(GdipDeleteGraphics, Object: graphics);
        image
    }
}

pub unsafe fn parameters() {
    unsafe {
        println!("parámetros");
        for (name, class) in [
            ("desenfoque", BLUR),
            ("enfoque", SHARPEN),
            ("matriz", MATRIX),
            ("tabla", TABLE),
            ("brillo", BRIGHTNESS),
            ("tono", HUE),
            ("niveles", LEVELS),
            ("tinte", TINT),
            ("equilibrio", BALANCE),
            ("ojos rojos", RED_EYE),
            ("curva", CURVE),
            ("ninguno", [1, 2, 3, 4]),
        ] {
            let mut effect: Object = NONE;
            let status = call!(GdipCreateEffect, *const Class: &class, *mut Object: &mut effect);
            if status != 0 {
                println!("  {name}: {status}");
                continue;
            }
            let mut size = 0u32;
            let asked = call!(GdipGetEffectParameterSize, Object: effect, *mut u32: &mut size);
            if [MATRIX, TABLE, RED_EYE].contains(&class) {
                // Windows does not hold up if they are read before setting them.
                println!("  {name}: {asked} {size}");
                continue;
            }
            let mut data = vec![0x55u32; 260];
            let mut room = 1040u32;
            let given = call!(GdipGetEffectParameters, Object: effect, *mut u32: &mut room,
                *mut u32: data.as_mut_ptr());
            println!(
                "  {name}: {asked} {size}, {given} {room} {:x?}",
                &data[..(room as usize / 4).min(6)]
            );
            let mut less = size.saturating_sub(1);
            println!(
                "    con menos {} {less}, poniendo menos {}",
                call!(GdipGetEffectParameters, Object: effect, *mut u32: &mut less,
                    *mut u32: data.as_mut_ptr()),
                call!(GdipSetEffectParameters, Object: effect, *const u32: data.as_ptr(),
                    u32: size.saturating_sub(1))
            );
            run!(GdipDeleteEffect, Object: effect);
        }
        for (class, values) in [
            (&BRIGHTNESS, [256, 0]),
            (&TINT, [181, 0]),
            (&BRIGHTNESS, [0, 101]),
        ] {
            let effect = get!(Object, GdipCreateEffect, *const Class: class);
            println!(
                "  fuera de lugar {values:?}: {}",
                call!(GdipSetEffectParameters,
                Object: effect, *const [i32; 2]: &values, u32: 8)
            );
        }
    }
}

pub unsafe fn colors() {
    unsafe {
        println!("efectos de color");
        for value in [
            [50, 0],
            [-50, 0],
            [0, 50],
            [0, -50],
            [0, 100],
            [255, 0],
            [30, 30],
        ] {
            apply(
                &format!("brillo {value:?}"),
                effect(&BRIGHTNESS, &value),
                false,
            );
        }
        for value in [
            [90, 0, 0],
            [-180, 0, 0],
            [30, 0, 0],
            [0, 50, 0],
            [0, -100, 0],
            [0, 0, 50],
            [0, 0, -50],
        ] {
            apply(&format!("tono {value:?}"), effect(&HUE, &value), true);
        }
        for value in [
            [100, 50, 0],
            [100, -50, 0],
            [80, 0, 0],
            [100, 0, 20],
            [70, 30, 10],
        ] {
            apply(
                &format!("niveles {value:?}"),
                effect(&LEVELS, &value),
                false,
            );
        }
        for value in [[0, 50], [120, 100], [-120, 100], [60, 30], [0, -50]] {
            apply(&format!("tinte {value:?}"), effect(&TINT, &value), true);
        }
        for value in [[50, 0, 0], [0, -50, 0], [0, 0, 100], [20, 20, 20]] {
            apply(
                &format!("equilibrio {value:?}"),
                effect(&BALANCE, &value),
                false,
            );
        }
        for (kind, amounts) in [
            (0, [100, -100]),
            (1, [50, -50]),
            (2, [50, -50]),
            (3, [50, -50]),
            (4, [50, -50]),
            (5, [50, -50]),
            (6, [200, 128]),
            (7, [20, 100]),
        ] {
            for amount in amounts {
                apply(
                    &format!("curva {kind} {amount}"),
                    effect(&CURVE, &[kind, 0, amount]),
                    matches!(kind, 2 | 3 | 4 | 7),
                );
            }
        }
        for channel in 1..4 {
            apply(
                &format!("curva en {channel}"),
                effect(&CURVE, &[1, channel, 50]),
                false,
            );
        }
        let mut table = [[0u8; 256]; 4];
        for at in 0..256 {
            table[0][at] = at as u8 / 2;
            table[1][at] = 255 - at as u8;
            table[2][at] = at as u8;
            table[3][at] = (at as u8 / 2) + 128;
        }
        apply("tabla", effect(&TABLE, &table), false);
        let mut mixer = [[0.0f32; 5]; 5];
        for at in 0..5 {
            mixer[at][at] = 1.0;
        }
        mixer[0] = [0.0, 0.0, 1.0, 0.0, 0.0];
        mixer[4][1] = 0.25;
        mixer[3][3] = 0.5;
        apply("matriz", effect(&MATRIX, &mixer), false);
    }
}

pub unsafe fn shapes() {
    unsafe {
        println!("efectos de forma");
        type Edges = [i32; 4];
        for radius in [0.0f32, 1.0, 2.0, 3.0, 5.0, 10.0] {
            for expand in [0i32, 1] {
                let own = effect(&BLUR, &(radius, expand));
                let image = dots();
                run!(GdipBitmapApplyEffect, Object: image, Object: own, Object: NONE, i32: 0,
                    Object: NONE, Object: NONE);
                println!(
                    "  desenfoque {radius} {expand}: {:?} {} {}",
                    size(image),
                    alphas(image, 4..24, 24),
                    alphas(image, 24..48, 24)
                );
            }
        }
        for (radius, amount) in [(1.0f32, 100.0f32), (3.0, 50.0), (2.0, 0.0)] {
            let own = effect(&SHARPEN, &(radius, amount));
            let image = bitmap(16, 1, ARGB);
            for x in 0..16 {
                let gray = if x < 8 { 0x60 } else { 0xA0 };
                run!(GdipBitmapSetPixel, Object: image, i32: x, i32: 0,
                    u32: 0xFF00_0000 | (gray * 0x1_0101));
            }
            run!(GdipBitmapApplyEffect, Object: image, Object: own, Object: NONE, i32: 0,
                Object: NONE, Object: NONE);
            println!("  enfoque {radius} {amount}: {}", row(image));
        }

        // Only a part, and to another image.
        let own = effect(&BLUR, &(2.0f32, 1i32));
        let image = dots();
        let part: Edges = [20, 12, 40, 24];
        run!(GdipBitmapApplyEffect, Object: image, Object: own, *const Edges: &part, i32: 0,
            Object: NONE, Object: NONE);
        println!(
            "  en una parte: {:?} {}",
            size(image),
            alphas(image, 12..48, 18)
        );
        for (name, own) in [
            ("desenfoque", own),
            ("brillo", effect(&BRIGHTNESS, &[50, 0])),
        ] {
            let mut image = dots();
            let mut result: Object = NONE;
            let mut output: Edges = [0; 4];
            let mut some = part;
            let status = call!(GdipBitmapCreateApplyEffect, *mut Object: &mut image, i32: 1,
                Object: own, *mut Edges: &mut some, *mut Edges: &mut output,
                *mut Object: &mut result, i32: 0, Object: NONE, Object: NONE);
            println!(
                "  {name} a otra: {status} {some:?} {output:?} {:?} {}",
                size(result),
                alphas(result, 0..20, 6)
            );
            let status = call!(GdipBitmapCreateApplyEffect, *mut Object: &mut image, i32: 1,
                Object: own, *mut Edges: ptr::null_mut(), *mut Edges: ptr::null_mut(),
                *mut Object: &mut result, i32: 0, Object: NONE, Object: NONE);
            println!("    entera: {status} {:?}", size(result));
        }
        // With the data used, for the ones that have a table.
        for (name, own) in [
            ("brillo", effect(&BRIGHTNESS, &[50, 0])),
            ("desenfoque", own),
        ] {
            let image = strip(ARGB);
            let mut data: *mut u8 = ptr::null_mut();
            let mut length = 0i32;
            run!(GdipBitmapApplyEffect, Object: image, Object: own, Object: NONE, i32: 1,
                *mut *mut u8: &mut data, *mut i32: &mut length);
            println!("  datos de {name}: {length} {}", data.is_null());
            if !data.is_null() {
                let bytes = std::slice::from_raw_parts(data, length as usize);
                let some: Vec<u8> = bytes.iter().step_by(37).copied().collect();
                println!("    {some:x?}");
            }
        }
        // Red eyes: a red dot on skin.
        let image = bitmap(16, 16, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        run!(GdipGraphicsClear, Object: graphics, u32: 0xFFE0_B090);
        run!(GdipFillEllipseI, Object: graphics, Object: brush(0xFFC0_2020), i32: 4, i32: 4,
            i32: 8, i32: 8);
        let area: Edges = [2, 2, 14, 14];
        // As in `gdipluseffects.h`: the areas go after, and their size counts.
        #[repr(C)]
        struct Areas {
            count: u32,
            areas: *const Edges,
            area: Edges,
        }
        let mut areas = Areas {
            count: 1,
            areas: ptr::null(),
            area,
        };
        areas.areas = &raw const areas.area;
        let own = effect(&RED_EYE, &areas);
        run!(GdipBitmapApplyEffect, Object: image, Object: own, Object: NONE, i32: 0,
            Object: NONE, Object: NONE);
        println!(
            "  ojos rojos: {:x} {} {:x}",
            pixel(image, 0, 0),
            (pixel(image, 8, 8) >> 16 & 0xFF) < 0xA0,
            pixel(image, 3, 3)
        );

        let image = bitmap(48, 48, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        run!(GdipGraphicsClear, Object: graphics, u32: RED);
        run!(GdipFillRectangleI, Object: graphics, Object: brush(0xFF00_00FF), i32: 24, i32: 0,
            i32: 24, i32: 48);
        run!(GdipDeleteGraphics, Object: graphics);
        let own = effect(&BLUR, &(3.0f32, 0i32));
        board("al dibujar", |g| {
            println!(
                "    {}",
                call!(GdipDrawImageFX, Object: g, Object: image,
                *const Rect: &[8.0, 8.0, 32.0, 32.0], Object: NONE, Object: own, Object: NONE,
                i32: 2)
            );
        });
        let own = effect(&BRIGHTNESS, &[100, 0]);
        board("con brillo", |g| {
            println!(
                "    {}",
                call!(GdipDrawImageFX, Object: g, Object: image,
                *const Rect: &[8.0, 8.0, 32.0, 32.0], Object: NONE, Object: own, Object: NONE,
                i32: 2)
            );
        });
    }
}
