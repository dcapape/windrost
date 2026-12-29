//! What the newest contexts have: ink, gradient meshes, compressed images, image sources, color
//! tables and metafiles.

use crate::com::*;
use crate::context::{BitmapProperties, Board, FACTORY_1, PLAIN, image};
use std::ffi::c_void;

const CONTEXT_5: u128 = 0x7836D248_68CC_4DF6_B9E8_DE991BF62EB7;
const SIDE: u32 = 100;
const WHITE: Color = [1.0; 4];
const EMPTY: Color = [0.0; 4];
const RED: Color = [1.0, 0.0, 0.0, 1.0];

/// Does an object have that interface?
fn has(object: Object, number: u128) -> bool {
    ask(object, &id(number)).map(release).is_ok()
}

// --- Ink ---

/// Where it goes, and how thick it is there.
type Dot = [f32; 3];

const INK: usize = 95;
const STYLE: usize = 96;
const DRAW_INK: usize = 102;

unsafe fn ink(context: Object, start: Dot, segments: &[[Dot; 3]]) -> Object {
    unsafe {
        let ink = make!(context, INK, *const Dot: &start);
        let status = call!(ink, 6, *const [Dot; 3]: segments.as_ptr(), u32: segments.len() as u32
            => i32);
        assert!(status >= 0, "tinta: {status:#x}");
        ink
    }
}

/// A straight segment.
fn straight([x, y, r]: Dot, to: Dot) -> [Dot; 3] {
    let mix = |t: f32| {
        [
            x + (to[0] - x) * t,
            y + (to[1] - y) * t,
            r + (to[2] - r) * t,
        ]
    };
    [mix(1.0 / 3.0), mix(2.0 / 3.0), to]
}

unsafe fn inks(board: &Board, context: Object) {
    unsafe {
        let brush = board.brush(RED);
        let start = [20.0, 20.0, 5.0];
        let line = ink(context, start, &[straight(start, [80.0, 20.0, 15.0])]);
        let bent = ink(
            context,
            [10.0, 80.0, 6.0],
            &[[[30.0, 20.0, 6.0], [60.0, 120.0, 2.0], [90.0, 60.0, 8.0]]],
        );
        let dot = ink(context, [50.0, 50.0, 10.0], &[]);
        println!(
            "  tinta: {} {}",
            has(line, 0xB499923B_7029_478F_A8B3_432C7C5F5312),
            call!(line, 10 => u32)
        );
        let nib = |shape: u32, matrix: Matrix| {
            #[repr(C)]
            struct Properties {
                shape: u32,
                matrix: Matrix,
            }
            let given = Properties { shape, matrix };
            make!(context, STYLE, *const Properties: &given)
        };
        let square = nib(1, SAME);
        let flat = nib(0, [1.0, 0.0, 0.0, 0.28, 0.0, 0.0]);
        let moved = nib(1, [0.7, 0.7, -0.7, 0.7, 5.0, 0.0]);
        println!(
            "  plumilla: {} {}",
            has(flat, 0xBAE8B344_23FC_4071_8CB5_D05D6F073848),
            call!(square, 7 => u32)
        );
        const SPOTS: [(u32, u32); 14] = [
            (17, 20),
            (15, 16),
            (20, 12),
            (50, 11),
            (50, 8),
            (85, 20),
            (93, 32),
            (20, 65),
            (50, 71),
            (52, 73),
            (90, 60),
            (50, 50),
            (42, 42),
            (58, 50),
        ];
        for (what, own) in [("recta", line), ("curva", bent), ("punto", dot)] {
            for (how, style) in [
                ("redonda", 0),
                ("cuadrada", square),
                ("plana", flat),
                ("girada", moved),
            ] {
                board.show(&format!("{what} {how}"), WHITE, &SPOTS, |_| {
                    call!(context, DRAW_INK, u64: own, u64: brush, u64: style => ());
                });
                let mut area: Rect = [0.0; 4];
                let status = call!(own, 13, u64: style, u64: 0, *mut Rect: &mut area => i32);
                println!(
                    "    ocupa {:#x} {:?}",
                    status,
                    area.map(|part| part.round())
                );
            }
        }
        // As a figure.
        let mut path = 0;
        let factory = {
            let mut factory = 0;
            call!(context, 3, *mut u64: &mut factory => ());
            factory
        };
        call!(factory, 10, *mut u64: &mut path => i32);
        let sink = make!(path, 17);
        let status = call!(line, 12, u64: square, u64: 0, f32: 0.25, u64: sink => i32);
        println!("  como figura {status:#x} {:#x}", call!(sink, 9 => i32));
        let mut area = 0.0f32;
        call!(path, 13, u64: 0, f32: 0.01, *mut f32: &mut area => i32);
        println!("    área {}", (area / 100.0).round());
        for object in [sink, path, factory] {
            release(object);
        }
        // Its segments.
        let all = [
            straight(start, [40.0, 20.0, 5.0]),
            straight(start, [60.0, 20.0, 5.0]),
        ];
        let mut read = [[[0.0f32; 3]; 3]; 2];
        println!(
            "  tramos {:#x} {} {:#x} {:#x} {:#x} {:#x} {}",
            call!(line, 6, *const [Dot; 3]: all.as_ptr(), u32: 2 => i32),
            call!(line, 10 => u32),
            call!(line, 7, u32: 1 => i32),
            call!(line, 9, *const [Dot; 3]: &all[1] => i32),
            call!(line, 11, u32: 0, *mut [Dot; 3]: read.as_mut_ptr(), u32: 2 => i32),
            call!(line, 7, u32: 9 => i32),
            call!(line, 10 => u32),
        );
        println!("  leídos {:?}", read.map(|own| own[2]));
        println!(
            "  mal {:#x} {:#x}",
            call!(line, 8, u32: 7, *const [Dot; 3]: all.as_ptr(), u32: 1 => i32),
            call!(line, 11, u32: 1, *mut [Dot; 3]: read.as_mut_ptr(), u32: 2 => i32),
        );
        let mut first = [0.0f32; 3];
        call!(line, 4, *const Dot: &[1.0, 2.0, 3.0] => ());
        call!(line, 5, *mut Dot: &mut first => *mut Dot);
        println!("  empieza {first:?}");
        for object in [line, bent, dot, square, flat, moved, brush] {
            release(object);
        }
    }
}

// --- Gradient meshes ---

#[repr(C)]
#[derive(Clone, Copy)]
struct Patch {
    /// By columns: `points[4 * column + row]`.
    points: [Point; 16],
    /// 00, 03, 30 and 33.
    colors: [Color; 4],
    /// Top, left, bottom and right.
    edges: [u32; 4],
}

const BLACK: Color = [0.0, 0.0, 0.0, 1.0];
const BLUE: Color = [0.0, 0.0, 1.0, 1.0];
const GREEN: Color = [0.0, 1.0, 0.0, 1.0];

/// A straight patch.
fn patch([left, top, right, bottom]: Rect, edges: u32) -> Patch {
    let points = std::array::from_fn(|at| {
        let (first, second) = ((at / 4) as f32 / 3.0, (at % 4) as f32 / 3.0);
        [left + (right - left) * first, top + (bottom - top) * second]
    });
    Patch {
        points,
        // They change evenly, however it is split into triangles.
        colors: [BLACK, GREEN, BLUE, [0.0, 1.0, 1.0, 1.0]],
        edges: [edges; 4],
    }
}

unsafe fn meshes(board: &Board, context: Object) {
    unsafe {
        let make =
            |all: &[Patch]| make!(context, 97, *const Patch: all.as_ptr(), u32: all.len() as u32);
        let show = |name: &str, spots: &[(u32, u32)], mesh: Object| {
            board.show(name, EMPTY, spots, |_| {
                call!(context, 32, u32: 1 => ());
                call!(context, 103, u64: mesh => ());
                call!(context, 32, u32: 0 => ());
            });
            let mut area: Rect = [0.0; 4];
            let status = call!(context, 101, u64: mesh, *mut Rect: &mut area => i32);
            println!("    ocupa {status:#x} {:?}", area.map(|part| part.round()));
        };
        const GRID: [(u32, u32); 9] = [
            (12, 12),
            (50, 12),
            (87, 12),
            (12, 50),
            (50, 50),
            (87, 50),
            (12, 87),
            (50, 87),
            (87, 87),
        ];
        let plain = make(&[patch([10.0, 10.0, 90.0, 90.0], 0)]);
        println!(
            "  malla {} {}",
            has(plain, 0xF292E401_C050_4CDE_83D7_04962D3B23C2),
            call!(plain, 4 => u32)
        );
        show("malla recta", &GRID, plain);
        const EDGES: [(u32, u32); 6] = [(9, 50), (10, 50), (11, 50), (50, 10), (50, 89), (50, 90)];
        for edges in [0, 1, 2] {
            // The smoothed one, right between pixels.
            let shift = if edges == 1 { 0.0 } else { 0.5 };
            let area = [10.0 + shift, 10.0 + shift, 90.0 - shift, 90.0 - shift];
            let own = make(&[patch(area, edges)]);
            show(&format!("borde {edges}"), &EDGES, own);
            release(own);
        }
        let mut curved = patch([10.0, 10.0, 90.0, 90.0], 0);
        curved.points[1] = [40.0, 30.0];
        curved.points[2] = [40.0, 60.0];
        curved.points[13] = [60.0, 30.0];
        curved.points[14] = [60.0, 60.0];
        curved.colors[3] = [1.0, 1.0, 1.0, 0.0];
        let curved = make(&[curved]);
        show("malla curva", &GRID, curved);
        let two = make(&[
            patch([10.0, 10.0, 50.0, 90.0], 0),
            patch([50.0, 10.0, 90.0, 90.0], 0),
        ]);
        show("dos", &GRID, two);
        let mut read = [patch([0.0; 4], 0); 2];
        let status = call!(two, 5, u32: 1, *mut Patch: read.as_mut_ptr(), u32: 1 => i32);
        println!(
            "  trozos {status:#x} {:?} {:?}",
            read[0].points[1], read[0].edges
        );
        println!(
            "  mal {:#x}",
            call!(two, 5, u32: 1, *mut Patch: read.as_mut_ptr(), u32: 2 => i32)
        );
        let mut none = 0;
        let mut bad = patch([0.0; 4], 0);
        bad.edges[0] = 3;
        println!(
            "  no vale {:#x} {:#x}",
            call!(context, 97, u64: 0, u32: 0, *mut u64: &mut none => i32),
            call!(context, 97, *const Patch: &bad, u32: 1, *mut u64: &mut none => i32),
        );
        for object in [plain, curved, two] {
            release(object);
        }
    }
}

// --- Compressed images ---

unsafe fn blocks(board: &Board, context: Object) {
    // From red to blue, with four steps, and one with a hole.
    const COLORS: [u8; 8] = [
        0x00,
        0xF8,
        0x1F,
        0x00,
        0b11_10_01_00,
        0b11_10_01_00,
        0,
        0x55,
    ];
    const HOLES: [u8; 8] = [
        0x1F,
        0x00,
        0x00,
        0xF8,
        0b11_10_01_00,
        0b11_10_01_00,
        0,
        0xFF,
    ];
    // Dark colors, which do not exceed any of the opacities.
    const DARK: [u8; 8] = [
        0x00,
        0x40,
        0x08,
        0x00,
        0b11_10_01_00,
        0b11_10_01_00,
        0,
        0x55,
    ];
    const BC2: [u8; 8] = [0x94, 0xC8, 0xFF, 0xFF, 0xAF, 0xFF, 0xF8, 0xFF];
    const BC3: [u8; 8] = [0xFF, 0x50, 0x88, 0xC6, 0xFA, 0x00, 0x00, 0x00];
    const LOW: [u8; 8] = [0x50, 0xF0, 0x88, 0xC6, 0x1E, 0x10, 0x9F, 0x00];
    unsafe {
        let join = |parts: &[[u8; 8]]| parts.concat();
        let all = [
            ("BC1", 71, 16, join(&[COLORS, HOLES])),
            ("BC2", 74, 32, join(&[BC2, DARK, BC2, DARK])),
            ("BC3", 77, 32, join(&[BC3, DARK, LOW, DARK])),
        ];
        for (name, kind, pitch, data) in &all {
            println!("  {name}: vale {}", call!(context, 68, u32: *kind => i32));
            let make = |size: Pixels, alpha: u32, options: u32, given: bool| {
                let properties = BitmapProperties {
                    format: [*kind, alpha],
                    options,
                    ..PLAIN
                };
                let data = if given {
                    data.as_ptr()
                } else {
                    std::ptr::null()
                };
                let mut made = 0;
                let status = call!(context, 57, Pixels: size, *const u8: data, u32: *pitch,
                    *const BitmapProperties: &properties, *mut u64: &mut made => i32);
                (status, made)
            };
            for (size, alpha, options) in [
                (Pixels(8, 4), 3, 0),
                (Pixels(8, 4), 0, 0),
                (Pixels(8, 4), 1, 1),
                (Pixels(8, 4), 1, 6),
                (Pixels(7, 4), 1, 0),
                (Pixels(8, 3), 1, 0),
            ] {
                let (status, made) = make(size, alpha, options, true);
                println!("    {} {} {alpha} {options}: {status:#x}", size.0, size.1);
                if made != 0 {
                    release(made);
                }
            }
            let (status, made) = make(Pixels(8, 4), 1, 0, true);
            println!("    {status:#x}");
            if made == 0 {
                continue;
            }
            let mut format = [0u32; 2];
            call!(made, 6, *mut [u32; 2]: &mut format => *mut [u32; 2]);
            println!("    formato {format:?}");
            let mut spots = Vec::new();
            for y in 0..4 {
                spots.extend((0..8).map(|x| (x, y)));
            }
            let draw = |bitmap: Object| {
                board.show("bloques", EMPTY, &spots, |_| {
                    call!(context, 85, u64: bitmap, u64: 0, f32: 1.0, u32: 0, u64: 0, u64: 0 => ());
                });
            };
            draw(made);
            let area = [0u32, 0, 4, 4];
            let bad = [0u32, 0, 3, 4];
            println!(
                "    copiar {:#x} {:#x}",
                call!(made, 10, *const [u32; 4]: &area, *const u8: data.as_ptr().add(data.len() / 2),
                    u32: *pitch => i32),
                call!(made, 10, *const [u32; 4]: &bad, *const u8: data.as_ptr(), u32: *pitch => i32),
            );
            draw(made);
            release(made);
        }
    }
}

// --- Image sources ---

/// An image that says how it is (`IWICBitmapSource`).
#[repr(C)]
struct Source {
    table: *const [*const c_void; 8],
    size: [u32; 2],
    format: [u8; 16],
    dpi: f64,
    pixels: Vec<u32>,
}

unsafe extern "system" fn query_source(
    this: u64,
    wanted: *const [u8; 16],
    target: *mut u64,
) -> i32 {
    const SOURCE: u128 = 0x00000120_A8F2_4877_BA0A_FD2B6645FB94;
    const UNKNOWN: u128 = 0x00000000_0000_0000_C000_000000000046;
    unsafe {
        let is_right = [SOURCE, UNKNOWN].iter().any(|own| *wanted == id(*own));
        *target = if is_right { this } else { 0 };
        if is_right { 0 } else { 0x8000_4002_u32 as i32 }
    }
}

extern "system" fn one(_: u64) -> u32 {
    1
}

unsafe extern "system" fn source_size(this: *const Source, x: *mut u32, y: *mut u32) -> i32 {
    unsafe { [*x, *y] = (*this).size };
    0
}

unsafe extern "system" fn source_format(this: *const Source, target: *mut [u8; 16]) -> i32 {
    unsafe { *target = (*this).format };
    0
}

unsafe extern "system" fn source_dpi(this: *const Source, x: *mut f64, y: *mut f64) -> i32 {
    unsafe { (*x, *y) = ((*this).dpi, (*this).dpi) };
    0
}

extern "system" fn no_palette(_: u64, _palette: u64) -> i32 {
    0x8898_2F45_u32 as i32
}

unsafe extern "system" fn copy_source(
    this: *const Source,
    area: *const [i32; 4],
    pitch: u32,
    _size: u32,
    target: *mut u8,
) -> i32 {
    unsafe {
        let own = &*this;
        let [width, height] = own.size;
        let whole = [0, 0, width as i32, height as i32];
        let [x, y, width_of, rows] = area.as_ref().copied().unwrap_or(whole);
        for row in 0..rows {
            let from = own
                .pixels
                .as_ptr()
                .add(((y + row) * width as i32 + x) as usize);
            let to = target.add((row as u32 * pitch) as usize);
            std::ptr::copy_nonoverlapping(from.cast(), to, width_of as usize * 4);
        }
    }
    0
}

const BGRA_WIC: u128 = 0x6FDDC324_4E03_4BFE_B185_3D77768DC910;
const STRAIGHT_WIC: u128 = 0x6FDDC324_4E03_4BFE_B185_3D77768DC90F;

unsafe fn sources(board: &Board, context: Object) {
    let table: [*const c_void; 8] = [
        query_source as *const c_void,
        one as *const c_void,
        one as *const c_void,
        source_size as *const c_void,
        source_format as *const c_void,
        source_dpi as *const c_void,
        no_palette as *const c_void,
        copy_source as *const c_void,
    ];
    // Four pieces: red, green, blue and half black.
    let pixels: Vec<u32> = (0..32)
        .map(|at| match (at % 8 / 4, at / 16) {
            (0, 0) => 0xFFFF_0000,
            (1, 0) => 0xFF00_FF00,
            (0, _) => 0xFF00_00FF,
            _ => 0x8000_0000,
        })
        .collect();
    let mut source = Source {
        table: &table,
        size: [8, 4],
        format: id(BGRA_WIC),
        dpi: 192.0,
        pixels,
    };
    unsafe {
        let given = &raw const source as u64;
        let mut own = 0;
        let status = call!(context, 98, u64: given, u32: 0, u32: 0, *mut u64: &mut own => i32);
        println!("  fuente {status:#x}");
        const SPOTS: [(u32, u32); 6] = [(1, 1), (6, 1), (1, 3), (6, 3), (10, 3), (3, 6)];
        if own != 0 {
            println!(
                "    {} {} {}",
                has(own, 0x65019F75_8DA2_497C_B32C_DFA34E48EDE6),
                has(own, 0xC9B664E5_74A1_4378_9AC2_EEFC37A3F4D8),
                has(own, 0x77395441_1C8F_4555_8683_F50DAB0FE792),
            );
            let mut area: Rect = [0.0; 4];
            let status = call!(context, 70, u64: own, *mut Rect: &mut area => i32);
            println!("    ocupa {status:#x} {area:?}");
            board.show("fuente", WHITE, &SPOTS, |_| {
                image(context, own, None, None, 0, 0);
            });
            let mut kept = 9;
            println!(
                "    ceder {:#x} {:#x} {kept}",
                call!(own, 4 => i32),
                call!(own, 5, *mut i32: &mut kept => i32)
            );
            let (some, mut found) = ([0u32, 0, 4, 4], 0);
            println!(
                "    guardar {:#x} {:#x} {}",
                call!(own, 6, *const [u32; 4]: &some => i32),
                call!(own, 7, *const [u32; 4]: &some => i32),
                {
                    call!(own, 8, *mut u64: &mut found => ());
                    found == given
                },
            );
            board.show("aún", WHITE, &SPOTS, |_| {
                image(context, own, None, None, 0, 0);
            });
            #[repr(C)]
            struct Turn {
                orientation: u32,
                scale: [f32; 2],
                how: u32,
                options: u32,
            }
            for orientation in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9] {
                let turn = Turn {
                    orientation,
                    scale: [3.0, 2.0],
                    how: 0,
                    options: 0,
                };
                let mut turned = 0;
                let status = call!(context, 105, u64: own, *const Turn: &turn, *mut u64: &mut turned
                    => i32);
                println!("  girada {orientation} {status:#x}");
                if turned == 0 {
                    continue;
                }
                let mut area: Rect = [0.0; 4];
                call!(context, 70, u64: turned, *mut Rect: &mut area => i32);
                println!(
                    "    {} {area:?}",
                    has(turned, 0x7F1F79E5_2796_416C_8F55_700F911445E5)
                );
                board.show(
                    "girada",
                    WHITE,
                    &[
                        (2, 2),
                        (10, 2),
                        (2, 6),
                        (10, 6),
                        (20, 2),
                        (20, 6),
                        (2, 14),
                        (10, 14),
                    ],
                    |_| {
                        image(context, turned, None, None, 0, 0);
                    },
                );
                release(turned);
            }
            release(own);
        }
        source.format = id(STRAIGHT_WIC);
        source.pixels[8..12].fill(0x80FF_0000);
        for (options, alpha) in [(0, 0), (1, 1), (2, 3), (0, 2), (8, 0)] {
            let mut own = 0;
            let given = &raw const source as u64;
            let status =
                call!(context, 98, u64: given, u32: options, u32: alpha, *mut u64: &mut own => i32);
            println!("  sin multiplicar {options} {alpha}: {status:#x}");
            if own != 0 {
                board.show("fuente", WHITE, &SPOTS, |_| {
                    image(context, own, None, None, 0, 0);
                });
                release(own);
            }
        }
    }
}

// --- Color tables ---

unsafe fn tables(board: &Board, context: Object) {
    unsafe {
        // Two by two by two: each color becomes its opposite.
        let mut data = Vec::new();
        for blue in [255u8, 0] {
            for green in [255u8, 0] {
                for red in [255u8, 0] {
                    data.extend([red, green, blue, 255]);
                }
            }
        }
        let make = |precision: u32, extents: [u32; 3], size: u32, strides: [u32; 2]| {
            let mut made = 0;
            let status = call!(context, 99, u32: precision, *const [u32; 3]: &extents,
                *const u8: data.as_ptr(), u32: size, *const [u32; 2]: &strides,
                *mut u64: &mut made => i32);
            (status, made)
        };
        for (precision, extents, size, strides) in [
            (1, [2, 2, 2], 31, [8, 16]),
            (1, [2, 2, 1], 32, [8, 16]),
            (0, [2, 2, 2], 32, [8, 16]),
            (9, [2, 2, 2], 32, [8, 16]),
            (1, [2, 2, 2], 32, [4, 16]),
        ] {
            let (status, made) = make(precision, extents, size, strides);
            println!("  tabla {precision} {extents:?} {size}: {status:#x}");
            if made != 0 {
                release(made);
            }
        }
        let (status, table) = make(1, [2, 2, 2], 32, [8, 16]);
        println!(
            "  tabla {status:#x} {}",
            has(table, 0x53DD9855_A3B0_4D5B_82E1_26E25C5E5797)
        );
        let wanted = id(0x349E0EDA_0088_4A79_9CA3_C7E300202020);
        let effect = make!(context, 63, *const [u8; 16]: &wanted);
        let pixels = [0xFFFF_0000, 0xFF40_8020, 0x8000_4080, 0x0000_0000];
        let input = board.bitmap(4, 1, &pixels);
        call!(effect, 14, u32: 0, u64: input, i32: 1 => ());
        let output = |effect: Object| {
            let mut output = 0;
            call!(effect, 18, *mut u64: &mut output => ());
            output
        };
        let spots = [(0, 0), (1, 0), (2, 0), (3, 0)];
        let out = output(effect);
        board.show("sin tabla", EMPTY, &spots, |_| {
            image(context, out, None, None, 0, 0)
        });
        let status = call!(effect, 9, u32: 0, u32: 0, *const u64: &table, u32: 8 => i32);
        println!("  puesta {status:#x}");
        // With the second one, the colors would be greater than the opacity.
        for (mode, spots) in [(1u32, &spots[..]), (2, &spots[..2])] {
            call!(effect, 9, u32: 1, u32: 0, *const u32: &mode, u32: 4 => i32);
            board.show("con tabla", EMPTY, spots, |_| {
                image(context, out, None, None, 0, 0)
            });
        }
        let faint: Vec<u8> = data
            .iter()
            .enumerate()
            .map(|(at, value)| if at % 4 == 3 { 128 } else { *value })
            .collect();
        let mut other = 0;
        call!(context, 99, u32: 1, *const [u32; 3]: &[2, 2, 2], *const u8: faint.as_ptr(),
            u32: 32, *const [u32; 2]: &[8, 16], *mut u64: &mut other => i32);
        call!(effect, 9, u32: 0, u32: 0, *const u64: &other, u32: 8 => i32);
        call!(effect, 9, u32: 1, u32: 0, *const u32: &1, u32: 4 => i32);
        board.show("con otra", EMPTY, &spots, |_| {
            image(context, out, None, None, 0, 0)
        });
        for object in [out, effect, input, table, other] {
            release(object);
        }
    }
}

// --- Metafiles ---

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateEnhMetaFileW(device: u64, name: u64, area: *const [i32; 4], text: u64) -> u64;
    fn CloseEnhMetaFile(context: u64) -> u64;
    fn GetEnhMetaFileBits(file: u64, size: u32, target: *mut u8) -> u32;
    fn DeleteEnhMetaFile(file: u64) -> i32;
    fn CreateSolidBrush(color: u32) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn PatBlt(context: u64, x: i32, y: i32, width: i32, height: i32, how: u32) -> i32;
    fn Rectangle(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateStreamOnHGlobal(memory: u64, releases: i32, target: *mut u64) -> i32;
}

/// Forty-eight by twenty-four pixels, with two bars and a box.
unsafe fn recorded() -> Vec<u8> {
    unsafe {
        let context = CreateEnhMetaFileW(0, 0, std::ptr::null(), 0);
        for (color, x) in [(0x0000FF, 0), (0xFF0000, 32)] {
            let brush = CreateSolidBrush(color);
            let before = SelectObject(context, brush);
            PatBlt(context, x, 0, 16, 24, 0x00F0_0021);
            SelectObject(context, before);
            DeleteObject(brush);
        }
        Rectangle(context, 20, 4, 28, 20);
        let file = CloseEnhMetaFile(context);
        let mut data = vec![0; GetEnhMetaFileBits(file, 0, std::ptr::null_mut()) as usize];
        GetEnhMetaFileBits(file, data.len() as u32, data.as_mut_ptr());
        DeleteEnhMetaFile(file);
        // As if from a screen with 96 dots per inch, whatever this one has.
        let mut put = |at: usize, values: &[u32]| {
            for (at, value) in (at..).step_by(4).zip(values) {
                data[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        };
        put(8, &[0, 0, 47, 23]);
        put(24, &[0, 0, 1270, 635]);
        put(72, &[960, 960, 254, 254]);
        put(100, &[254_000, 254_000]);
        data
    }
}

thread_local! {
    static RECORDS: std::cell::RefCell<Vec<(u32, u32, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

unsafe extern "system" fn query_sink(this: u64, wanted: *const [u8; 16], target: *mut u64) -> i32 {
    const SINK: u128 = 0x82237326_8111_4F7C_BCF4_B5C1175564FE;
    unsafe {
        let is_right = *wanted == id(SINK);
        *target = if is_right { this } else { 0 };
        if is_right { 0 } else { 0x8000_4002_u32 as i32 }
    }
}

extern "system" fn record(_: u64, kind: u32, data: u64, size: u32) -> i32 {
    RECORDS.with_borrow_mut(|all| all.push((kind, size, data != 0)));
    0
}

unsafe fn metafiles(board: &Board, context: Object, factory: Object) {
    unsafe {
        let factory = ask(factory, &id(FACTORY_1)).expect("sin ID2D1Factory1");
        let open = |data: &[u8]| {
            let (mut stream, mut count, mut place, mut made) = (0, 0, 0, 0);
            CreateStreamOnHGlobal(0, 1, &mut stream);
            call!(stream, 4, *const u8: data.as_ptr(), u32: data.len() as u32,
                *mut u32: &mut count => i32);
            call!(stream, 5, i64: 0, u32: 0, *mut u64: &mut place => i32);
            let status = call!(factory, 21, u64: stream, *mut u64: &mut made => i32);
            release(stream);
            (status, made)
        };
        let (status, none) = open(b"no es un metarchivo, ni de lejos");
        let mut area: Rect = [9.0; 4];
        let bounds = call!(none, 5, *mut Rect: &mut area => i32);
        println!("  nada {status:#x} {bounds:#x} {area:?}");
        board.show("nada", EMPTY, &[(5, 5)], |_| {
            call!(context, 84, u64: none, u64: 0 => ());
        });
        release(none);
        let data = recorded();
        let (status, own) = open(&data);
        println!(
            "  metarchivo {status:#x} {} {}",
            has(own, 0x2F543DC3_CFC1_4211_864F_CFD91C6F3395),
            has(own, 0x2E69F9E8_DD3F_4BF9_95BA_C04F49D788DF),
        );
        let mut area: Rect = [0.0; 4];
        let status = call!(own, 5, *mut Rect: &mut area => i32);
        println!("    ocupa {status:#x} {:?}", short(area));
        let newer = ask(own, &id(0x2E69F9E8_DD3F_4BF9_95BA_C04F49D788DF)).expect("sin el nuevo");
        let mut dpi: [f32; 2] = [0.0; 2];
        let [x, y] = &mut dpi;
        println!(
            "    de verdad {:#x}, puntos {:#x}",
            call!(newer, 7, *mut Rect: &mut area => i32),
            call!(newer, 6, *mut f32: x, *mut f32: y => i32),
        );
        println!("    {:?} {:?}", short(area), short(dpi));
        release(newer);
        for frame in [
            [0i32, 0, 1290, 640],
            [300, 200, 1270, 635],
            [-310, -5, 900, 500],
        ] {
            let mut data = data.clone();
            for (at, value) in (24..).step_by(4).zip(frame) {
                data[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
            let (_, own) = open(&data);
            let mut area: Rect = [0.0; 4];
            call!(own, 5, *mut Rect: &mut area => i32);
            println!("    con {frame:?}: {:?}", short(area));
            release(own);
        }
        let table: [*const c_void; 4] = [
            query_sink as *const c_void,
            one as *const c_void,
            one as *const c_void,
            record as *const c_void,
        ];
        let sink = &raw const table;
        let status = call!(own, 4, u64: &raw const sink as u64 => i32);
        let all = RECORDS.take();
        println!("    contado {status:#x}");
        println!(
            "    {:?}",
            all.iter()
                .filter(|own| [1, 14, 43, 76].contains(&own.0))
                .collect::<Vec<_>>()
        );
        const SPOTS: [(u32, u32); 7] = [
            (8, 10),
            (24, 10),
            (40, 10),
            (18, 10),
            (52, 26),
            (60, 10),
            (60, 80),
        ];
        board.show("en su sitio", EMPTY, &SPOTS, |_| {
            call!(context, 84, u64: own, u64: 0 => ());
        });
        board.show("movido", WHITE, &SPOTS, |_| {
            call!(context, 84, u64: own, *const Point: &[10.0, 5.0] => ());
        });
        let (place, part): (Rect, Rect) = ([0.0, 0.0, 96.0, 96.0], [0.0, 0.0, 24.0, 24.0]);
        board.show("estirado", EMPTY, &SPOTS, |_| {
            call!(context, 104, u64: own, *const Rect: &place, u64: 0 => ());
        });
        board.show("un trozo", EMPTY, &SPOTS, |_| {
            call!(context, 104, u64: own, *const Rect: &place, *const Rect: &part => ());
        });
        lists(board, context, own);
        release(own);
        release(factory);
    }
}

/// All of it, saved in a list and repeated.
unsafe fn lists(board: &Board, context: Object, file: Object) {
    unsafe {
        let list = make!(context, 67);
        let brush = board.brush(RED);
        let start = [10.0, 70.0, 4.0];
        let line = ink(context, start, &[straight(start, [40.0, 70.0, 4.0])]);
        let area = patch([60.0, 60.0, 80.0, 80.0], 0);
        let mesh = make!(context, 97, *const Patch: &area, u32: 1);
        call!(context, 74, u64: list => ());
        call!(context, 48 => ());
        call!(context, DRAW_INK, u64: line, u64: brush, u64: 0 => ());
        call!(context, 103, u64: mesh => ());
        call!(context, 84, u64: file, *const Point: &[10.0, 10.0] => ());
        let status = call!(context, 49, u64: 0, u64: 0 => i32);
        call!(context, 74, u64: board.target => ());
        println!("  lista {status:#x} {:#x}", call!(list, 5 => i32));
        let mut area: Rect = [0.0; 4];
        let status = call!(context, 70, u64: list, *mut Rect: &mut area => i32);
        println!("    ocupa {status:#x} {:?}", area.map(|part| part.round()));
        let spots = [
            (20, 70),
            (20, 62),
            (70, 70),
            (15, 20),
            (50, 20),
            (34, 20),
            (90, 90),
        ];
        board.show("lista", WHITE, &spots, |_| {
            image(context, list, None, None, 0, 0);
        });
        for object in [list, brush, line, mesh] {
            release(object);
        }
    }
}

// --- Colors ---

unsafe fn colors(context: Object) {
    unsafe {
        for space in [0u32, 1, 12, 17, 99] {
            let mut made = 0;
            let status = call!(context, 117, u32: space, *mut u64: &mut made => i32);
            println!("  espacio {space}: {status:#x}");
            if made != 0 {
                println!(
                    "    {} {} {} {} {}",
                    has(made, 0x1AB42875_C57F_4BE9_BD85_9CD78D6F55EE),
                    call!(made, 4 => u32),
                    call!(made, 5 => u32),
                    call!(made, 7 => u32),
                    call!(made, 8 => u32),
                );
                release(made);
            }
        }
        for space in [1u32, 2] {
            let made = make!(context, 59, u32: space, u64: 0, u32: 0);
            let newer = ask(made, &id(0x1AB42875_C57F_4BE9_BD85_9CD78D6F55EE)).expect("nuevo");
            let mut read = [0.0f32; 9];
            println!(
                "  de antes {space}: {} {} {:#x}",
                call!(newer, 7 => u32),
                call!(newer, 8 => u32),
                call!(newer, 9, *mut [f32; 9]: &mut read => i32),
            );
            release(newer);
            release(made);
        }
        // sRGB: red, green, blue, white and its gamma.
        let simple: [f32; 9] = [0.64, 0.33, 0.30, 0.60, 0.15, 0.06, 0.95047, 1.08883, 0.0];
        let mut made = 0;
        let status = call!(context, 118, *const [f32; 9]: &simple, *mut u64: &mut made => i32);
        println!("  sencillo {status:#x}");
        if made != 0 {
            let mut read = [0.0f32; 9];
            println!(
                "    {} {} {} {} {:#x} {read:?}",
                call!(made, 4 => u32),
                call!(made, 5 => u32),
                call!(made, 7 => u32),
                call!(made, 8 => u32),
                call!(made, 9, *mut [f32; 9]: &mut read => i32),
            );
            release(made);
        }
    }
}

pub fn run(factory: Object) {
    let board = Board::new(factory, SIDE, SIDE);
    let context = ask(board.context, &id(CONTEXT_5)).expect("sin ID2D1DeviceContext5");
    unsafe {
        inks(&board, context);
        meshes(&board, context);
        blocks(&board, context);
        sources(&board, context);
        tables(&board, context);
        metafiles(&board, context, factory);
        colors(context);
    }
    release(context);
}
