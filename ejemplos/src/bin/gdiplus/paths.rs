//! Paths: how each figure is stored, what is asked about them and how they change.

use super::*;
use crate::brushes::board;

const BLUE: u32 = 0xFF00_00FF;

pub unsafe fn new() -> Object {
    unsafe { get!(Object, GdipCreatePath, i32: 0) }
}

fn short(value: f32) -> f32 {
    (value + 0.2).round() + 0.0
}

/// The points and their kinds.
unsafe fn data(path: Object) -> (Vec<Point>, Vec<u8>) {
    unsafe {
        let count = get!(i32, GdipGetPointCount, Object: path);
        let mut points = vec![[0.0f32; 2]; count as usize + 1];
        let mut kinds = vec![0u8; count as usize + 1];
        if count > 0 {
            run!(GdipGetPathPoints, Object: path, *mut Point: points.as_mut_ptr(), i32: count);
            run!(GdipGetPathTypes, Object: path, *mut u8: kinds.as_mut_ptr(), i32: count);
        }
        points.truncate(count as usize);
        kinds.truncate(count as usize);
        (points, kinds)
    }
}

pub unsafe fn show(name: &str, path: Object) {
    unsafe {
        let (points, kinds) = data(path);
        let texts = points
            .iter()
            .zip(&kinds)
            .map(|([x, y], kind)| format!("{kind:x}:{},{}", short(*x), short(*y)));
        println!("  {name}: {}", texts.collect::<Vec<_>>().join(" "));
    }
}

/// The points on the outline are many: only what they occupy and how they look when filled.
unsafe fn show_shape(name: &str, path: Object) {
    unsafe {
        let brush = get!(Object, GdipCreateSolidFill, u32: BLUE);
        board(name, |graphics| {
            run!(GdipFillPath, Object: graphics, Object: brush, Object: path);
        });
        let bounds = get_bounds(path, ptr::null_mut(), ptr::null_mut());
        println!("    {:?}", bounds.map(|value| (value + 0.2).round() + 0.0));
        run!(GdipDeleteBrush, Object: brush);
    }
}

unsafe fn get_bounds(path: Object, matrix: Object, pen: Object) -> Rect {
    unsafe {
        let mut bounds = [0.0f32; 4];
        run!(GdipGetPathWorldBounds, Object: path, *mut Rect: &mut bounds, Object: matrix,
            Object: pen);
        bounds
    }
}

const ZIGZAG: [Point; 4] = [[4.0, 40.0], [16.0, 8.0], [28.0, 36.0], [44.0, 12.0]];
const WHOLE: [[i32; 2]; 4] = [[4, 40], [16, 8], [28, 36], [44, 12]];

pub unsafe fn curves() {
    unsafe {
        println!("curvas");
        let points = ZIGZAG.as_ptr();
        let path = new();
        run!(GdipAddPathCurve, Object: path, *const Point: points, i32: 4);
        show("curva", path);
        println!(
            "    otra: {}",
            call!(GdipAddPathCurve2I, Object: path,
            *const [i32; 2]: WHOLE.as_ptr(), i32: 3, f32: 1.0)
        );
        show("seguida", path);
        for (offset, segments) in [(0, 1), (1, 1), (1, 2), (0, 3), (2, 2), (0, 0), (-1, 1)] {
            let path = new();
            let status = call!(GdipAddPathCurve3, Object: path, *const Point: points, i32: 4,
                i32: offset, i32: segments, f32: 0.8);
            show(&format!("desde {offset}, {segments} ({status})"), path);
        }
        let path = new();
        run!(GdipAddPathClosedCurve, Object: path, *const Point: points, i32: 4);
        run!(GdipAddPathClosedCurve2, Object: path, *const Point: points, i32: 3, f32: 0.0);
        show("cerradas", path);
        for count in 0..4 {
            let path = new();
            let statuses = [
                call!(GdipAddPathCurve, Object: path, *const Point: points, i32: count),
                call!(GdipAddPathClosedCurve, Object: path, *const Point: points, i32: count),
                call!(GdipAddPathBeziers, Object: path, *const Point: points, i32: count),
                call!(GdipAddPathPolygon, Object: path, *const Point: points, i32: count),
                call!(GdipAddPathLine2, Object: path, *const Point: points, i32: count),
            ];
            show(&format!("con {count} {statuses:?}"), path);
        }
        let path = new();
        run!(GdipAddPathBeziers, Object: path, *const Point: points, i32: 4);
        run!(GdipAddPathBezierI, Object: path, i32: 44, i32: 12, i32: 4, i32: 5, i32: 6, i32: 7,
            i32: 8, i32: 9);
        run!(GdipAddPathLine2I, Object: path, *const [i32; 2]: WHOLE.as_ptr(), i32: 3);
        show("bezier", path);

        for (start, sweep) in [
            (0.0, 90.0),
            (30.0, 100.0),
            (-45.0, -200.0),
            (10.0, 360.0),
            (10.0, 500.0),
            (0.0, 0.0),
            (0.0, 260.0),
        ] {
            let path = new();
            let status = call!(GdipAddPathPie, Object: path, f32: 4.0, f32: 8.0, f32: 40.0,
                f32: 20.0, f32: start, f32: sweep);
            show(&format!("porción {start} {sweep} ({status})"), path);
            let path = new();
            let status = call!(GdipAddPathArc, Object: path, f32: 4.0, f32: 8.0, f32: 40.0,
                f32: 20.0, f32: start, f32: sweep);
            show(&format!("arco {start} {sweep} ({status})"), path);
        }
        let path = new();
        run!(GdipAddPathLine, Object: path, f32: 1.0, f32: 2.0, f32: 3.0, f32: 4.0);
        run!(GdipAddPathPieI, Object: path, i32: 0, i32: 0, i32: 10, i32: 10, f32: 0.0, f32: 45.0);
        run!(GdipAddPathLine, Object: path, f32: 1.0, f32: 2.0, f32: 3.0, f32: 4.0);
        run!(GdipAddPathRectangles, Object: path,
            *const Rect: [[1.0f32, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]].as_ptr(), i32: 2);
        run!(GdipAddPathRectanglesI, Object: path, *const [i32; 4]: &[1, 2, 3, 4], i32: 1);
        show("mezcla", path);
        println!(
            "    vacío {}, negativo {}",
            call!(GdipAddPathRectangle, Object: path, f32: 0.0, f32: 0.0, f32: 0.0, f32: 5.0),
            call!(GdipAddPathRectangle, Object: path, f32: 9.0, f32: 9.0, f32: -4.0, f32: -5.0),
        );
        run!(GdipAddPathEllipse, Object: path, f32: 9.0, f32: 9.0, f32: 4.0, f32: 6.0);
        show("más", path);
    }
}

pub unsafe fn parts() {
    unsafe {
        println!("trazados");
        let start = |points: &[Point]| {
            let path = new();
            run!(GdipAddPathLine2, Object: path, *const Point: points.as_ptr(),
                i32: points.len() as i32);
            path
        };
        for is_connected in [1, 0] {
            for is_closed in [false, true] {
                let one = start(&ZIGZAG[..2]);
                if is_closed {
                    run!(GdipClosePathFigure, Object: one);
                }
                let other = start(&ZIGZAG[1..]);
                run!(GdipAddPathPath, Object: one, Object: other, i32: is_connected);
                run!(GdipAddPathLine, Object: one, f32: 1.0, f32: 1.0, f32: 2.0, f32: 2.0);
                show(&format!("unidos {is_connected} {is_closed}"), one);
            }
        }
        let path = start(&ZIGZAG);
        run!(GdipSetPathMarker, Object: path);
        run!(GdipStartPathFigure, Object: path);
        run!(GdipAddPathCurve, Object: path, *const Point: ZIGZAG.as_ptr(), i32: 3);
        run!(GdipClosePathFigure, Object: path);
        run!(GdipSetPathMarker, Object: path);
        run!(GdipAddPathLine, Object: path, f32: 1.0, f32: 1.0, f32: 2.0, f32: 2.0);
        run!(GdipAddPathLine, Object: path, f32: 2.0, f32: 2.0, f32: 9.0, f32: 2.0);
        show("marcas", path);
        println!(
            "    último {:?}",
            get!(Point, GdipGetPathLastPoint, Object: path)
        );

        let copy = get!(Object, GdipClonePath, Object: path);
        run!(GdipReversePath, Object: copy);
        show("del revés", copy);
        let copy = get!(Object, GdipClonePath, Object: path);
        run!(GdipClearPathMarkers, Object: copy);
        run!(GdipClosePathFigures, Object: copy);
        run!(GdipAddPathLine, Object: copy, f32: 1.0, f32: 1.0, f32: 2.0, f32: 2.0);
        show("sin marcas", copy);
        iterate(path);
        iterate(new());

        // The structure with the points and the kinds.
        #[repr(C)]
        struct Data {
            count: i32,
            points: *mut Point,
            kinds: *mut u8,
        }
        let (mut points, mut kinds) = ([[0.0f32; 2]; 32], [0u8; 32]);
        let mut whole = Data {
            count: 32,
            points: points.as_mut_ptr(),
            kinds: kinds.as_mut_ptr(),
        };
        let count = get!(i32, GdipGetPointCount, Object: path);
        for room in [count, count - 1, 32] {
            whole.count = room;
            let status = call!(GdipGetPathData, Object: path, *mut Data: &mut whole);
            println!("  datos {}: {status} {}", room - count, whole.count);
        }
        let mut whole = [[0i32; 2]; 32];
        println!(
            "  enteros {} {:?}",
            call!(GdipGetPathPointsI, Object: path, *mut [i32; 2]: whole.as_mut_ptr(), i32: count),
            &whole[..count as usize]
        );
        println!("  bordes {:?}", get_whole_bounds(path));
        for area in [
            [8.0f32, 8.0, 24.0, 16.0],
            [8.4, 8.6, 24.4, 16.6],
            [-8.4, -8.6, 2.0, 2.0],
        ] {
            let path = new();
            run!(GdipAddPathRectangles, Object: path, *const Rect: &area, i32: 1);
            println!("    de {area:?}: {:?}", get_whole_bounds(path));
        }

        for kinds in [
            [0u8, 1, 1, 0x81],
            [1, 1, 1, 1],
            [0, 3, 3, 3],
            [0, 3, 3, 1],
            [0, 1, 0, 1],
            [0, 0, 0, 0],
            [0, 0x21, 0x11, 0x81],
            [0, 2, 5, 1],
        ] {
            let mut made: Object = ptr::null_mut();
            let status = call!(GdipCreatePath2, *const Point: ZIGZAG.as_ptr(),
                *const u8: kinds.as_ptr(), i32: 4, i32: 1, *mut Object: &mut made);
            if status == 0 && !made.is_null() {
                show(&format!("hecho {kinds:x?}"), made);
            } else {
                println!("  hecho {kinds:x?}: {status} {}", made.is_null());
            }
        }
        let made = get!(Object, GdipCreatePath2I, *const [i32; 2]: WHOLE.as_ptr(),
            *const u8: [0u8, 1, 1, 0x81].as_ptr(), i32: 4, i32: 1);
        show("de enteros", made);
        println!("    modo {}", get!(i32, GdipGetPathFillMode, Object: made));
    }
}

unsafe fn get_whole_bounds(path: Object) -> [i32; 4] {
    unsafe {
        let mut bounds = [0; 4];
        run!(GdipGetPathWorldBoundsI, Object: path, *mut [i32; 4]: &mut bounds,
            Object: ptr::null_mut(), Object: ptr::null_mut());
        bounds
    }
}

/// Goes through a path in all the ways there are.
unsafe fn iterate(path: Object) {
    unsafe {
        let mut walker: Object = ptr::null_mut();
        run!(GdipCreatePathIter, *mut Object: &mut walker, Object: path);
        println!(
            "  recorrido: {} puntos, {} figuras, curvas {}, válido {}",
            get!(i32, GdipPathIterGetCount, Object: walker),
            get!(i32, GdipPathIterGetSubpathCount, Object: walker),
            get!(i32, GdipPathIterHasCurve, Object: walker),
            get!(i32, GdipPathIterIsValid, Object: walker),
        );
        let (mut count, mut first, mut last, mut is_closed) = (0, -1, -1, -1);
        for _ in 0..4 {
            let status = call!(GdipPathIterNextSubpath, Object: walker, *mut i32: &mut count,
                *mut i32: &mut first, *mut i32: &mut last, *mut i32: &mut is_closed);
            println!("    figura {status}: {count} {first}-{last} {is_closed}");
            let mut kind = 9u8;
            for _ in 0..3 {
                let status = call!(GdipPathIterNextPathType, Object: walker, *mut i32: &mut count,
                    *mut u8: &mut kind, *mut i32: &mut first, *mut i32: &mut last);
                println!("      tipo {status}: {count} {kind} {first}-{last}");
            }
        }
        run!(GdipPathIterRewind, Object: walker);
        for _ in 0..4 {
            let status = call!(GdipPathIterNextMarker, Object: walker, *mut i32: &mut count,
                *mut i32: &mut first, *mut i32: &mut last);
            println!("    marca {status}: {count} {first}-{last}");
        }
        run!(GdipPathIterRewind, Object: walker);
        let piece = new();
        for _ in 0..4 {
            let status = call!(GdipPathIterNextMarkerPath, Object: walker, *mut i32: &mut count,
                Object: piece);
            show(&format!("  trozo {status} {count}"), piece);
        }
        run!(GdipPathIterRewind, Object: walker);
        for _ in 0..4 {
            let status = call!(GdipPathIterNextSubpathPath, Object: walker, *mut i32: &mut count,
                Object: piece, *mut i32: &mut is_closed);
            show(&format!("  figura {status} {count} {is_closed}"), piece);
        }
        let (mut points, mut kinds) = ([[0.0f32; 2]; 32], [0u8; 32]);
        let status = call!(GdipPathIterEnumerate, Object: walker, *mut i32: &mut count,
            *mut Point: points.as_mut_ptr(), *mut u8: kinds.as_mut_ptr(), i32: 32);
        println!("    todos {status}: {count} {:x?}", &kinds[..4]);
        for (from, to) in [(1, 2), (2, 1), (0, 40), (-1, 2)] {
            count = -1;
            let status = call!(GdipPathIterCopyData, Object: walker, *mut i32: &mut count,
                *mut Point: points.as_mut_ptr(), *mut u8: kinds.as_mut_ptr(), i32: from, i32: to);
            println!("    copia {from}-{to} {status}: {count} {:?}", points[0]);
        }
        run!(GdipDeletePathIter, Object: walker);
    }
}

pub unsafe fn changes(fonts: Object) {
    unsafe {
        println!("cambios");
        let figure = || {
            let path = new();
            run!(GdipAddPathRectangle, Object: path, f32: 8.0, f32: 8.0, f32: 24.0, f32: 16.0);
            path
        };
        let curve = || {
            let path = new();
            run!(GdipAddPathCurve, Object: path, *const Point: ZIGZAG.as_ptr(), i32: 4);
            path
        };
        let none: Object = ptr::null_mut();
        let half = get!(Object, GdipCreateMatrix2, f32: 0.5, f32: 0.0, f32: 0.0, f32: 0.5,
            f32: 10.0, f32: 0.0);
        for (width, matrix) in [(4.0, none), (6.0, half), (0.5, none)] {
            let pen = get!(Object, GdipCreatePen1, u32: BLUE, f32: width, i32: 0);
            for (name, make) in [
                ("rectángulo", &figure as &dyn Fn() -> Object),
                ("curva", &curve),
            ] {
                let path = make();
                println!(
                    "  bordes {width} {name}: {:?}",
                    get_bounds(path, matrix, pen).map(|value| value.round())
                );
                run!(GdipWidenPath, Object: path, Object: pen, Object: matrix, f32: 0.25);
                show_shape(&format!("ancho {width} {name}"), path);
                println!(
                    "    relleno {}",
                    get!(i32, GdipGetPathFillMode, Object: path)
                );
            }
        }

        let four = [[8.0f32, 4.0], [44.0, 0.0], [0.0, 44.0], [32.0, 36.0]];
        for (mode, count) in [(0, 4), (1, 4), (0, 3), (1, 3)] {
            let path = figure();
            run!(GdipWarpPath, Object: path, Object: none, *const Point: four.as_ptr(),
                i32: count, f32: 0.0, f32: 0.0, f32: 48.0, f32: 48.0, i32: mode, f32: 0.25);
            show_shape(&format!("deformado {mode} {count}"), path);
            let (points, _) = data(path);
            println!("    {:?}", points.first().map(|point| point.map(short)));
        }
        let path = figure();
        run!(GdipAddPathPath, Object: path, Object: curve(), i32: 0);
        let pen = get!(Object, GdipCreatePen1, u32: BLUE, f32: 4.0, i32: 0);
        for [x, y] in [
            [8.0f32, 8.0],
            [32.0, 24.0],
            [31.9, 23.9],
            [20.0, 16.0],
            [6.5, 10.0],
            [16.0, 9.0],
            [3.0, 3.0],
        ] {
            println!(
                "  punto {x},{y}: dentro {}, en el borde {}",
                {
                    let mut is_in = -1;
                    run!(GdipIsVisiblePathPoint, Object: path, f32: x, f32: y, Object: none,
                        *mut i32: &mut is_in);
                    is_in
                },
                {
                    let mut is_in = -1;
                    run!(GdipIsOutlineVisiblePathPoint, Object: path, f32: x, f32: y, Object: pen,
                        Object: none, *mut i32: &mut is_in);
                    is_in
                },
            );
        }

        let family = get!(Object, GdipCreateFontFamilyFromName, *const u16: wide("Cousine").as_ptr(), Object: fonts);
        for style in 0..5 {
            let font = get!(Object, GdipCreateFont, Object: family, f32: 20.0, i32: style, i32: 2);
            let graphics = {
                let image = bitmap(8, 8, ARGB);
                get!(Object, GdipGetImageGraphicsContext, Object: image)
            };
            let mut bounds = [0.0f32; 4];
            run!(GdipMeasureString, Object: graphics, *const u16: wide("Hola").as_ptr(), i32: -1,
                Object: font, *const Rect: &[0.0; 4], Object: none, *mut Rect: &mut bounds,
                *mut i32: ptr::null_mut(), *mut i32: ptr::null_mut());
            println!("  estilo {style}: {:.1}", bounds[2]);
        }
        for (style, format) in [(0, none), (1, none), (4, none), (8, none), (0, centered())] {
            let path = new();
            run!(GdipAddPathString, Object: path, *const u16: wide("Hola").as_ptr(), i32: -1,
                Object: family, i32: style, f32: 20.0, *const Rect: &[2.0, 10.0, 44.0, 30.0],
                Object: format);
            show_shape(&format!("letras {style} {}", format.is_null()), path);
            // Where each figure starts and ends, and the marks between letters.
            let kinds = data(path).1;
            let ends = kinds
                .iter()
                .enumerate()
                .filter(|(_, kind)| **kind & 7 == 0 || **kind > 7);
            let ends = ends.map(|(at, kind)| format!("{at}:{kind:x}"));
            println!("    {}", ends.collect::<Vec<_>>().join(" "));
        }
    }
}

unsafe fn centered() -> Object {
    unsafe {
        let format = get!(Object, GdipCreateStringFormat, i32: 0, u16: 0);
        run!(GdipSetStringFormatAlign, Object: format, i32: 1);
        run!(GdipSetStringFormatLineAlign, Object: format, i32: 1);
        format
    }
}

/// What is drawn directly, without a path of its own.
pub unsafe fn shapes() {
    unsafe {
        println!("figuras sueltas");
        let pen = get!(Object, GdipCreatePen1, u32: BLUE, f32: 3.0, i32: 0);
        let brush = get!(Object, GdipCreateSolidFill, u32: RED);
        let (points, whole) = (ZIGZAG.as_ptr(), WHOLE.as_ptr());
        board("arco", |g| {
            run!(GdipDrawArc, Object: g, Object: pen, f32: 4.0, f32: 4.0, f32: 40.0, f32: 30.0,
                f32: 20.0, f32: 200.0);
        });
        board("arco entero", |g| {
            run!(GdipDrawArcI, Object: g, Object: pen, i32: 4, i32: 4, i32: 40, i32: 30,
                f32: 20.0, f32: 400.0);
        });
        board("porción", |g| {
            run!(GdipFillPie, Object: g, Object: brush, f32: 4.0, f32: 4.0, f32: 40.0, f32: 30.0,
                f32: 20.0, f32: 100.0);
            run!(GdipDrawPie, Object: g, Object: pen, f32: 4.0, f32: 4.0, f32: 40.0, f32: 30.0,
                f32: 20.0, f32: 100.0);
        });
        board("porción entera", |g| {
            run!(GdipFillPieI, Object: g, Object: brush, i32: 4, i32: 4, i32: 40, i32: 30,
                f32: 20.0, f32: -100.0);
            run!(GdipDrawPieI, Object: g, Object: pen, i32: 4, i32: 4, i32: 40, i32: 30,
                f32: 20.0, f32: -100.0);
        });
        board("bezier", |g| {
            run!(GdipDrawBeziers, Object: g, Object: pen, *const Point: points, i32: 4);
            run!(GdipDrawBezierI, Object: g, Object: pen, i32: 0, i32: 0, i32: 48, i32: 0,
                i32: 0, i32: 10, i32: 48, i32: 10);
        });
        board("curvas", |g| {
            run!(GdipDrawCurve, Object: g, Object: pen, *const Point: points, i32: 4);
            run!(GdipDrawCurve2I, Object: g, Object: pen, *const [i32; 2]: whole, i32: 4,
                f32: 1.5);
            run!(GdipDrawCurve3, Object: g, Object: pen, *const Point: points, i32: 4, i32: 1,
                i32: 2, f32: 0.0);
        });
        board("curva cerrada", |g| {
            run!(GdipFillClosedCurve, Object: g, Object: brush, *const Point: points, i32: 4);
            run!(GdipDrawClosedCurve2, Object: g, Object: pen, *const Point: points, i32: 4,
                f32: 1.0);
        });
        board("cerrada con modo", |g| {
            run!(GdipFillClosedCurve2I, Object: g, Object: brush, *const [i32; 2]: whole, i32: 4,
                f32: 1.0, i32: 1);
            run!(GdipDrawClosedCurveI, Object: g, Object: pen, *const [i32; 2]: whole, i32: 4);
        });
        board("polígono", |g| {
            run!(GdipFillPolygon2, Object: g, Object: brush, *const Point: points, i32: 4);
            run!(GdipDrawRectangles, Object: g, Object: pen,
                *const Rect: [[2.0f32, 2.0, 10.0, 10.0], [30.0, 30.0, 10.0, 10.0]].as_ptr(),
                i32: 2);
            run!(GdipDrawRectanglesI, Object: g, Object: pen, *const [i32; 4]: &[30, 2, 10, 8],
                i32: 1);
        });
    }
}
