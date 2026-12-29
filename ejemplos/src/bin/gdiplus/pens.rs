//! Pens: their caps, their dashes and everything that is kept in them.

use super::*;
use crate::brushes::board;
use crate::paths;

const BLUE: u32 = 0xFF00_00FF;
const NONE: Object = ptr::null_mut();

unsafe fn pen(width: f32) -> Object {
    unsafe { get!(Object, GdipCreatePen1, u32: BLUE, f32: width, i32: 0) }
}

/// The outline of a line stroked with a pen, and how it looks.
unsafe fn stroked(name: &str, pen: Object, points: &[Point], is_closed: bool) {
    unsafe {
        let path = paths::new();
        run!(GdipAddPathLine2, Object: path, *const Point: points.as_ptr(),
            i32: points.len() as i32);
        if is_closed {
            run!(GdipClosePathFigure, Object: path);
        }
        board(name, |graphics| {
            run!(GdipDrawPath, Object: graphics, Object: pen, Object: path);
        });
        if std::env::var("PUNTOS").is_ok() {
            run!(GdipWidenPath, Object: path, Object: pen, Object: NONE, f32: 0.25);
            paths::show("  contorno", path);
        }
    }
}

const LINE: [Point; 2] = [[12.0, 24.0], [36.0, 24.0]];
const SLANTED: [Point; 2] = [[10.0, 12.0], [36.0, 34.0]];
const CORNER: [Point; 3] = [[8.0, 40.0], [24.0, 12.0], [40.0, 40.0]];
const SQUARE: [Point; 4] = [[12.0, 12.0], [36.0, 12.0], [36.0, 36.0], [12.0, 36.0]];

pub unsafe fn caps() {
    unsafe {
        println!("extremos");
        for cap in [0, 1, 2, 3, 0x10, 0x11, 0x12, 0x13, 0x14] {
            let pen = pen(6.0);
            run!(GdipSetPenStartCap, Object: pen, i32: cap);
            stroked(&format!("principio {cap:x}"), pen, &LINE, false);
            stroked(&format!("en una inclinada {cap:x}"), pen, &SLANTED, false);
            run!(GdipSetPenLineCap197819, Object: pen, i32: 0, i32: cap, i32: 0);
            stroked(&format!("final {cap:x}"), pen, &CORNER, false);
            run!(GdipSetPenWidth, Object: pen, f32: 1.0);
            stroked(&format!("fina {cap:x}"), pen, &LINE, false);
            println!(
                "    {} {}",
                get!(i32, GdipGetPenStartCap, Object: pen),
                get!(i32, GdipGetPenEndCap, Object: pen),
            );
        }
        for join in 0..4 {
            let pen = pen(6.0);
            run!(GdipSetPenLineJoin, Object: pen, i32: join);
            stroked(&format!("esquina {join}"), pen, &CORNER, false);
            run!(GdipSetPenMiterLimit, Object: pen, f32: 1.5);
            stroked(&format!("esquina recortada {join}"), pen, &CORNER, true);
            println!(
                "    {} {}",
                get!(i32, GdipGetPenLineJoin, Object: pen),
                get!(f32, GdipGetPenMiterLimit, Object: pen),
            );
        }
    }
}

pub unsafe fn dashes() {
    unsafe {
        println!("rayas");
        for cap in [0, 2, 3] {
            for (start, end) in [(0, 0), (2, 3)] {
                let pen = pen(4.0);
                run!(GdipSetPenLineCap197819, Object: pen, i32: start, i32: end, i32: cap);
                run!(GdipSetPenDashStyle, Object: pen, i32: 3);
                stroked(
                    &format!("rayas {cap} {start} {end}"),
                    pen,
                    &[[4.0, 24.0], [44.0, 24.0]],
                    false,
                );
                stroked(&format!("cerrada {cap} {start} {end}"), pen, &SQUARE, true);
                println!("    {}", get!(i32, GdipGetPenDashCap197819, Object: pen));
            }
        }
        let pen = pen(4.0);
        for cap in [1, 0x11, 9] {
            println!(
                "  extremo de raya {cap}: {} {}",
                call!(GdipSetPenDashCap197819, Object: pen, i32: cap),
                get!(i32, GdipGetPenDashCap197819, Object: pen)
            );
        }
        let mut dashes = [0.0f32; 8];
        for style in 0..7 {
            let status = call!(GdipSetPenDashStyle, Object: pen, i32: style);
            let count = get!(i32, GdipGetPenDashCount, Object: pen);
            let answer = call!(GdipGetPenDashArray, Object: pen, *mut f32: dashes.as_mut_ptr(),
                i32: count);
            println!(
                "  estilo {style}: {status} {count} {answer} {:?} {}",
                &dashes[..count.clamp(0, 8) as usize],
                get!(i32, GdipGetPenDashStyle, Object: pen)
            );
        }
        run!(GdipSetPenDashArray, Object: pen, *const f32: &1.0, i32: 1);
        run!(GdipSetPenDashOffset, Object: pen, f32: 0.5);
        stroked("propias", pen, &CORNER, false);
        run!(GdipSetPenDashArray, Object: pen, *const f32: [1.0f32, 0.5, 2.0].as_ptr(), i32: 3);
        stroked("propias, tres", pen, &CORNER, false);
        println!(
            "  mala: {}",
            call!(GdipSetPenDashArray, Object: pen, *const f32: &0.0, i32: 1)
        );
    }
}

pub unsafe fn compounds() {
    unsafe {
        println!("dobles");
        let pen = pen(12.0);
        println!(
            "  de primeras {}",
            get!(i32, GdipGetPenCompoundCount, Object: pen)
        );
        for bad in [
            &[0.0f32, 0.5, 0.2, 1.0][..],
            &[0.0, 1.5],
            &[0.0, 0.5, 1.0],
            &[0.2, 0.4],
            &[],
        ] {
            println!(
                "  {bad:?}: {}",
                call!(GdipSetPenCompoundArray, Object: pen,
                *const f32: bad.as_ptr(), i32: bad.len() as i32)
            );
        }
        run!(GdipSetPenCompoundArray, Object: pen,
            *const f32: [0.0f32, 0.25, 0.5, 1.0].as_ptr(), i32: 4);
        let count = get!(i32, GdipGetPenCompoundCount, Object: pen);
        let mut places = [0.0f32; 4];
        run!(GdipGetPenCompoundArray, Object: pen, *mut f32: places.as_mut_ptr(), i32: count);
        println!("  {count} {places:?}");
        stroked("doble", pen, &LINE, false);
        stroked("doble en esquina", pen, &CORNER, false);
        stroked("doble cerrada", pen, &SQUARE, true);
        run!(GdipSetPenLineJoin, Object: pen, i32: 2);
        stroked("doble redonda", pen, &CORNER, false);
        run!(GdipSetPenLineCap197819, Object: pen, i32: 2, i32: 1, i32: 0);
        stroked("doble con extremos", pen, &LINE, false);

        let inset = paths_pen(8.0);
        run!(GdipSetPenMode, Object: inset, i32: 1);
        stroked("por dentro", inset, &SQUARE, true);
        let turned: Vec<Point> = SQUARE.into_iter().rev().collect();
        stroked("por dentro del revés", inset, &turned, true);
        stroked("por dentro, abierta", inset, &CORNER, false);
        println!("    {}", get!(i32, GdipGetPenMode, Object: inset));
    }
}

unsafe fn paths_pen(width: f32) -> Object {
    unsafe { pen(width) }
}

/// Caps drawn by the program, and arrows.
pub unsafe fn customs() {
    unsafe {
        println!("extremos propios");
        for (width, height, fill, inset) in
            [(4.0, 4.0, 1, 0.0), (3.0, 5.0, 1, 2.0), (4.0, 4.0, 0, 0.0)]
        {
            let cap = get!(Object, GdipCreateAdjustableArrowCap, f32: height, f32: width,
                i32: fill);
            run!(GdipSetAdjustableArrowCapMiddleInset, Object: cap, f32: inset);
            println!(
                "  flecha {} {} {} {}; tipo {} base {} {} escala {} unión {}",
                get!(f32, GdipGetAdjustableArrowCapHeight, Object: cap),
                get!(f32, GdipGetAdjustableArrowCapWidth, Object: cap),
                get!(f32, GdipGetAdjustableArrowCapMiddleInset, Object: cap),
                get!(i32, GdipGetAdjustableArrowCapFillState, Object: cap),
                get!(i32, GdipGetCustomLineCapType, Object: cap),
                get!(i32, GdipGetCustomLineCapBaseCap, Object: cap),
                get!(f32, GdipGetCustomLineCapBaseInset, Object: cap),
                get!(f32, GdipGetCustomLineCapWidthScale, Object: cap),
                get!(i32, GdipGetCustomLineCapStrokeJoin, Object: cap),
            );
            let pen = pen(3.0);
            run!(GdipSetPenCustomEndCap, Object: pen, Object: cap);
            stroked(
                &format!("flecha {width} {height} {fill} {inset}"),
                pen,
                &SLANTED,
                false,
            );
            stroked("  recta", pen, &LINE, false);
            println!(
                "    {} {}",
                get!(i32, GdipGetPenEndCap, Object: pen),
                get!(i32, GdipGetPenStartCap, Object: pen)
            );
            let copy = get!(Object, GdipGetPenCustomEndCap, Object: pen);
            println!(
                "    copia {}",
                get!(f32, GdipGetAdjustableArrowCapHeight, Object: copy)
            );
        }
        let shape = paths::new();
        run!(GdipAddPathLine2, Object: shape,
            *const Point: [[-2.0f32, 0.0], [0.0, 3.0], [2.0, 0.0]].as_ptr(), i32: 3);
        let mut cap: Object = NONE;
        println!(
            "  abierta: {}",
            call!(GdipCreateCustomLineCap, Object: shape, Object: NONE,
            i32: 0, f32: 0.0, *mut Object: &mut cap)
        );
        run!(GdipClosePathFigure, Object: shape);
        println!(
            "  cerrada: {}",
            call!(GdipCreateCustomLineCap, Object: shape, Object: NONE,
            i32: 0, f32: 0.0, *mut Object: &mut cap)
        );
        let line = paths::new();
        run!(GdipAddPathLine2, Object: line,
            *const Point: [[-2.0f32, -2.0], [0.0, 0.0], [2.0, -2.0]].as_ptr(), i32: 3);
        for (fill, stroke, base, inset) in [
            (shape, NONE, 0, 0.0),
            (NONE, line, 0, 0.0),
            (NONE, line, 2, 1.0),
            (NONE, shape, 1, 0.0),
        ] {
            let mut cap: Object = NONE;
            let status = call!(GdipCreateCustomLineCap, Object: fill, Object: stroke, i32: base,
                f32: inset, *mut Object: &mut cap);
            println!("  propio: {status}");
            if status != 0 {
                continue;
            }
            let pen = pen(3.0);
            run!(GdipSetPenCustomStartCap, Object: pen, Object: cap);
            stroked("propio", pen, &LINE, false);
            run!(GdipSetCustomLineCapWidthScale, Object: cap, f32: 2.0);
            run!(GdipSetCustomLineCapStrokeCaps, Object: cap, i32: 2, i32: 2);
            run!(GdipSetCustomLineCapStrokeJoin, Object: cap, i32: 2);
            run!(GdipSetPenCustomEndCap, Object: pen, Object: cap);
            stroked("propio, mayor", pen, &LINE, false);
            let (mut start, mut end) = (-1, -1);
            run!(GdipGetCustomLineCapStrokeCaps, Object: cap, *mut i32: &mut start,
                *mut i32: &mut end);
            println!(
                "    {start} {end}, tipo {}",
                get!(i32, GdipGetCustomLineCapType, Object: cap)
            );
            println!(
                "    base {} {}",
                call!(GdipSetCustomLineCapBaseCap, Object: cap, i32: 3),
                call!(GdipSetCustomLineCapBaseCap, Object: cap, i32: 0x11)
            );
        }
    }
}

/// The matrix of the pen and its brush.
pub unsafe fn matrices() {
    unsafe {
        println!("plumas con matriz");
        let pen = pen(4.0);
        run!(GdipScalePenTransform, Object: pen, f32: 2.0, f32: 0.5, i32: 0);
        stroked("estirada", pen, &SQUARE, true);
        run!(GdipRotatePenTransform, Object: pen, f32: 45.0, i32: 1);
        stroked("girada", pen, &SQUARE, true);
        run!(GdipTranslatePenTransform, Object: pen, f32: 5.0, f32: 5.0, i32: 1);
        stroked("movida", pen, &CORNER, false);
        run!(GdipResetPenTransform, Object: pen);
        println!(
            "  unidades {:?}",
            [0, 1, 2, 3, 6, 7].map(|unit| (
                call!(GdipSetPenUnit, Object: pen, i32: unit),
                get!(i32, GdipGetPenUnit, Object: pen),
            ))
        );
        let brush = get!(Object, GdipCreateLineBrush, *const Point: &[0.0, 0.0],
            *const Point: &[48.0, 0.0], u32: RED, u32: BLUE, i32: 0);
        let pen = get!(Object, GdipCreatePen2, Object: brush, f32: 6.0, i32: 0);
        stroked("con degradado", pen, &CORNER, true);
        println!(
            "  tipo {} color {}",
            get!(i32, GdipGetPenFillType, Object: pen),
            call!(GdipGetPenColor, Object: pen, *mut u32: &mut 0)
        );
    }
}
