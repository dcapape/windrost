//! Draws in memory and says the color of a few pixels, far from the edges.

use crate::com::*;
use crate::shapes::{self, Stroke};

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateDIBSection(
        context: u64,
        header: *const Header,
        colors: u32,
        bits: *mut *mut u32,
        section: u64,
        offset: u32,
    ) -> u64;
    fn CreateSolidBrush(color: u32) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn DeleteObject(object: u64) -> i32;
    fn GdiFlush() -> i32;
    fn SelectObject(context: u64, object: u64) -> u64;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FillRect(context: u64, area: *const [i32; 4], brush: u64) -> i32;
}

#[repr(C)]
struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    rest: [u32; 6],
}

/// `D2D1_RENDER_TARGET_PROPERTIES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Properties {
    pub kind: u32,
    pub format: [u32; 2],
    pub dpi: [f32; 2],
    pub usage: u32,
    pub level: u32,
}

pub const BGRA: u32 = 87;
pub const PREMULTIPLIED: u32 = 1;
const IGNORED: u32 = 3;

const WIDTH: i32 = 200;
const HEIGHT: i32 = 160;

/// A GDI image and a Direct2D target that draws on it.
pub struct Page {
    context: u64,
    bitmap: u64,
    bits: *const u32,
    pub target: Object,
}

impl Page {
    pub fn new(factory: Object, alpha: u32, usage: u32) -> Self {
        let header = Header {
            size: size_of::<Header>() as u32,
            width: WIDTH,
            height: -HEIGHT,
            planes: 1,
            bits: 32,
            rest: [0; 6],
        };
        let properties = Properties {
            kind: 0,
            format: [BGRA, alpha],
            dpi: [0.0; 2],
            usage,
            level: 0,
        };
        unsafe {
            let context = CreateCompatibleDC(0);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(context, &header, 0, &mut bits, 0, 0);
            SelectObject(context, bitmap);
            let target = make!(factory, 16, *const Properties: &properties);
            let page = Self {
                context,
                bitmap,
                bits,
                target,
            };
            let area = [0, 0, WIDTH, HEIGHT];
            let status = call!(target, 57, u64: context, *const [i32; 4]: &area => i32);
            assert!(status == 0, "atar: {status:#x}");
            page
        }
    }

    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        unsafe {
            GdiFlush();
            *self.bits.add((y * WIDTH + x) as usize)
        }
    }

    /// Draws something over a white background and says some pixels.
    pub fn draw(&self, name: &str, spots: &[(i32, i32)], paint: impl FnOnce(Object)) {
        unsafe {
            call!(self.target, 48 => ());
            call!(self.target, 47, *const Color: &[1.0; 4] => ());
            paint(self.target);
            let status = call!(self.target, 49, u64: 0, u64: 0 => i32);
            let found: Vec<String> = spots
                .iter()
                .map(|&(x, y)| rough(self.pixel(x, y)))
                .collect();
            println!("{name}: {status:#x} {}", found.join(" "));
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        println!("  quedan {}", release(self.target));
        unsafe {
            DeleteDC(self.context);
            DeleteObject(self.bitmap);
        }
    }
}

/// The color of a pixel, in steps of 16: each program rounds in its own way.
fn rough(pixel: u32) -> String {
    let parts = pixel.to_be_bytes();
    let [_, red, green, blue] = parts.map(|part| (part as u32 + 8) / 16);
    format!("{red}.{green}.{blue}")
}

pub fn solid(target: Object, color: Color) -> Object {
    unsafe { make!(target, 8, *const Color: &color, u64: 0) }
}

fn fill_rect(target: Object, rect: Rect, brush: Object) {
    unsafe { call!(target, 17, *const Rect: &rect, u64: brush => ()) }
}

const RED: Color = [1.0, 0.0, 0.0, 1.0];
const GREEN: Color = [0.0, 1.0, 0.0, 1.0];
const BLUE: Color = [0.0, 0.0, 1.0, 1.0];

/// `D2D1_GRADIENT_STOP`.
#[repr(C)]
pub struct Stop(pub f32, pub Color);

pub fn stops(target: Object, stops: &[Stop], gamma: u32, extend: u32) -> Object {
    let count = stops.len() as u32;
    unsafe { make!(target, 9, *const Stop: stops.as_ptr(), u32: count, u32: gamma, u32: extend) }
}

/// A 4×4 square with each quarter in one color.
fn quarters(target: Object, alpha: u32) -> Object {
    let mut pixels = [0_u32; 16];
    for (at, pixel) in pixels.iter_mut().enumerate() {
        *pixel = match (at % 4 < 2, at / 4 < 2) {
            (true, true) => 0xFFFF_0000,
            (false, true) => 0xFF00_FF00,
            (true, false) => 0xFF00_00FF,
            (false, false) => 0x0000_0000,
        };
    }
    #[repr(C)]
    struct Bitmap([u32; 2], [f32; 2]);
    let properties = Bitmap([BGRA, alpha], [96.0; 2]);
    unsafe {
        make!(target, 4, Pixels: Pixels(4, 4), *const u32: pixels.as_ptr(), u32: 16,
            *const Bitmap: &properties)
    }
}

pub fn run(factory: Object) {
    let page = Page::new(factory, IGNORED, 0);
    fills(factory, &page);
    gradients(&page);
    bitmaps(&page);
    clips(factory, &page);
    within(factory, &page);
    letters(&page);
    states(factory, &page);
    drop(page);
    over(factory);
    with_gdi(factory);
}

fn fills(factory: Object, page: &Page) {
    let spots = [(5, 5), (30, 30), (100, 80), (150, 80), (199, 159)];
    page.draw("rectángulos", &spots, |target| {
        let (red, half) = (solid(target, RED), solid(target, [0.0, 0.0, 1.0, 0.5]));
        fill_rect(target, [20.0, 20.0, 120.0, 100.0], red);
        fill_rect(target, [80.0, 60.0, 180.0, 140.0], half);
        release(red);
        release(half);
    });
    page.draw(
        "elipse",
        &[(50, 50), (100, 80), (150, 110), (25, 80)],
        |target| {
            let blue = solid(target, BLUE);
            unsafe {
                call!(target, 21, *const [f32; 4]: &[100.0, 80.0, 80.0, 40.0], u64: blue => ());
            }
            release(blue);
        },
    );
    let spots = [(20, 50), (50, 50), (100, 22), (100, 50), (180, 50)];
    page.draw("lápiz", &spots, |target| {
        let green = solid(target, GREEN);
        let rect = [20.0, 20.0, 180.0, 140.0];
        unsafe { call!(target, 16, *const Rect: &rect, u64: green, f32: 10.0, u64: 0 => ()) };
        release(green);
    });
    page.draw(
        "trazos",
        &[(12, 80), (30, 80), (50, 80), (70, 80)],
        |target| {
            let stroke = Stroke {
                start: 0,
                end: 0,
                dash: 0,
                join: 0,
                miter: 1.0,
                pattern: 1,
                offset: 0.0,
            };
            let (red, style) = (solid(target, RED), shapes::style(factory, &stroke, &[]));
            unsafe {
                call!(target, 15, Spot: Spot(0.0, 80.0), Spot: Spot(200.0, 80.0), u64: red,
                f32: 10.0, u64: style => ());
            }
            release(red);
            release(style);
        },
    );
    // Rotated 45 degrees around the center, and with twice the dots per inch.
    let spots = [(100, 80), (100, 50), (75, 55), (70, 80), (125, 105)];
    page.draw("girado", &spots, |target| unsafe {
        use std::f32::consts::FRAC_1_SQRT_2 as HALF;
        let turn = [HALF, HALF, -HALF, HALF, 100.0, 80.0];
        call!(target, 30, *const Matrix: &turn => ());
        let red = solid(target, RED);
        fill_rect(target, [-25.0, -25.0, 25.0, 25.0], red);
        call!(target, 30, *const Matrix: &SAME => ());
        release(red);
    });
    page.draw(
        "a 192",
        &[(30, 30), (59, 59), (62, 62), (119, 119)],
        |target| unsafe {
            call!(target, 51, f32: 192.0, f32: 192.0 => ());
            let mut size = [0.0_f32; 2];
            call!(target, 53, *mut [f32; 2]: &mut size => u64);
            let mut pixels = [0_u32; 2];
            call!(target, 54, *mut [u32; 2]: &mut pixels => u64);
            println!("  mide {size:?}, {pixels:?}");
            let red = solid(target, RED);
            fill_rect(target, [10.0, 10.0, 30.0, 30.0], red);
            release(red);
            call!(target, 51, f32: 0.0, f32: 0.0 => ());
        },
    );
    let spots = [(50, 50), (50, 20), (62, 65)];
    let star = [
        [50.0, 0.0],
        [80.0, 90.0],
        [0.0, 35.0],
        [100.0, 35.0],
        [20.0, 90.0],
    ];
    let star = shapes::polygon(factory, &star);
    page.draw("estrella", &spots, |target| {
        let red = solid(target, RED);
        unsafe { call!(target, 23, u64: star, u64: red, u64: 0 => ()) };
        release(red);
    });
    // A triangle mesh.
    page.draw("malla", &spots, |target| unsafe {
        let mesh = make!(target, 14);
        let sink = make!(mesh, 4);
        call!(star, 10, u64: 0, f32: 0.25, u64: sink => i32);
        println!("  {:#x}", call!(sink, 4 => i32));
        release(sink);
        let blue = solid(target, BLUE);
        call!(target, 32, u32: 1 => ());
        call!(target, 24, u64: mesh, u64: blue => ());
        call!(target, 32, u32: 0 => ());
        release(blue);
        release(mesh);
    });
    release(star);
}

fn gradients(page: &Page) {
    let spots = [(10, 80), (60, 80), (100, 80), (140, 80), (190, 80)];
    for (name, gamma, extend) in [
        ("fundido", 0, 0),
        ("fundido por la luz", 1, 0),
        ("fundido repetido", 0, 1),
        ("fundido al revés", 0, 2),
    ] {
        page.draw(name, &spots, |target| unsafe {
            let all = [Stop(0.0, RED), Stop(0.5, GREEN), Stop(1.0, BLUE)];
            let stops = stops(target, &all, gamma, extend);
            let line = [50.0_f32, 0.0, 150.0, 0.0];
            let brush = make!(target, 10, *const [f32; 4]: &line, u64: 0, u64: stops);
            let mut end = [0.0; 2];
            call!(brush, 11, *mut Point: &mut end => u64);
            assert!(end == [150.0, 0.0], "final: {end:?}");
            fill_rect(target, [0.0, 0.0, 200.0, 160.0], brush);
            release(brush);
            release(stops);
        });
    }
    let spots = [(100, 80), (130, 80), (100, 95), (170, 80), (5, 5)];
    for (name, offset) in [("en círculo", 0.0), ("en círculo, desde un lado", 40.0)] {
        page.draw(name, &spots, |target| unsafe {
            let stops = stops(target, &[Stop(0.0, RED), Stop(1.0, BLUE)], 0, 0);
            let round = [100.0_f32, 80.0, offset, 0.0, 80.0, 40.0];
            let brush = make!(target, 11, *const [f32; 6]: &round, u64: 0, u64: stops);
            fill_rect(target, [0.0, 0.0, 200.0, 160.0], brush);
            release(brush);
            release(stops);
        });
    }
    page.draw("con opacidad", &spots, |target| unsafe {
        let brush = solid(target, RED);
        call!(brush, 4, f32: 0.25 => ());
        let opacity = call!(brush, 6 => f32);
        let mut color = [0.0; 4];
        call!(brush, 9, *mut Color: &mut color => u64);
        println!("  {opacity} {color:?}");
        fill_rect(target, [0.0, 0.0, 200.0, 160.0], brush);
        release(brush);
    });
}

fn bitmaps(page: &Page) {
    let spots = [(30, 30), (90, 30), (30, 90), (90, 90), (150, 30)];
    for (name, alpha) in [("imagen", PREMULTIPLIED), ("imagen opaca", IGNORED)] {
        page.draw(name, &spots, |target| unsafe {
            let bitmap = quarters(target, alpha);
            let area = [0.0, 0.0, 120.0, 120.0];
            call!(target, 26, u64: bitmap, *const Rect: &area, f32: 1.0, u32: 0, u64: 0 => ());
            release(bitmap);
        });
    }
    page.draw("trozo de imagen", &spots, |target| unsafe {
        let bitmap = quarters(target, PREMULTIPLIED);
        let (area, part) = ([0.0, 0.0, 120.0, 120.0], [2.0, 0.0, 4.0, 2.0]);
        call!(target, 26, u64: bitmap, *const Rect: &area, f32: 0.5, u32: 0,
            *const Rect: &part => ());
        release(bitmap);
    });
    page.draw(
        "imagen suave",
        &[(3, 3), (15, 3), (40, 3), (40, 40)],
        |target| unsafe {
            let bitmap = quarters(target, PREMULTIPLIED);
            let area = [0.0, 0.0, 80.0, 80.0];
            call!(target, 26, u64: bitmap, *const Rect: &area, f32: 1.0, u32: 1, u64: 0 => ());
            release(bitmap);
        },
    );
    // With both sides equal and with both different.
    let spots = [
        (5, 5),
        (15, 5),
        (45, 5),
        (55, 5),
        (5, 45),
        (15, 55),
        (75, 75),
    ];
    for modes in [[0_u32, 0, 0], [1, 1, 0], [2, 2, 0], [1, 0, 0], [0, 2, 0]] {
        page.draw(
            &format!("pincel de imagen {modes:?}"),
            &spots,
            |target| unsafe {
                let bitmap = quarters(target, PREMULTIPLIED);
                let brush = make!(target, 7, u64: bitmap, *const [u32; 3]: &modes, u64: 0);
                let grow = [10.0, 0.0, 0.0, 10.0, 0.0, 0.0];
                call!(brush, 5, *const Matrix: &grow => ());
                fill_rect(target, [0.0, 0.0, 200.0, 160.0], brush);
                let mut kept = 0;
                call!(brush, 15, *mut u64: &mut kept => ());
                assert!(kept == bitmap, "no es la misma imagen");
                release(kept);
                release(brush);
                release(bitmap);
            },
        );
    }
}

/// `D2D1_LAYER_PARAMETERS`.
#[repr(C)]
struct Layer {
    bounds: Rect,
    mask: u64,
    is_rough: u32,
    matrix: Matrix,
    opacity: f32,
    brush: u64,
    options: u32,
}

const EVERYWHERE: Rect = [
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
    f32::INFINITY,
    f32::INFINITY,
];

fn clips(factory: Object, page: &Page) {
    let whole = [0.0, 0.0, 200.0, 160.0];
    let spots = [(30, 30), (70, 70), (110, 110), (150, 150), (5, 5)];
    page.draw("recorte", &spots, |target| unsafe {
        let (red, blue) = (solid(target, RED), solid(target, BLUE));
        call!(target, 45, *const Rect: &[20.0, 20.0, 120.0, 120.0], u32: 0 => ());
        fill_rect(target, whole, red);
        call!(target, 45, *const Rect: &[60.0, 60.0, 180.0, 180.0], u32: 0 => ());
        fill_rect(target, whole, blue);
        call!(target, 46 => ());
        call!(target, 46 => ());
        release(red);
        release(blue);
    });
    let round = shapes::ellipse(factory, [100.0, 80.0, 60.0, 60.0]);
    for (name, mask, opacity, with_brush) in [
        ("capa", 0, 1.0, false),
        ("capa con figura", round, 1.0, false),
        ("capa a medias", round, 0.5, false),
        ("capa con pincel", round, 1.0, true),
    ] {
        let spots = [(100, 80), (60, 80), (140, 80), (10, 10), (100, 30)];
        page.draw(name, &spots, |target| unsafe {
            let stops = stops(
                target,
                &[Stop(0.0, [0.0; 4]), Stop(1.0, [0.0, 0.0, 0.0, 1.0])],
                0,
                0,
            );
            let line = [40.0_f32, 0.0, 160.0, 0.0];
            let faded = make!(target, 10, *const [f32; 4]: &line, u64: 0, u64: stops);
            let layer = make!(target, 13, u64: 0);
            let given = Layer {
                bounds: EVERYWHERE,
                mask,
                is_rough: 0,
                matrix: SAME,
                opacity,
                brush: if with_brush { faded } else { 0 },
                options: 0,
            };
            let (red, blue) = (solid(target, RED), solid(target, BLUE));
            call!(target, 40, *const Layer: &given, u64: layer => ());
            fill_rect(target, whole, red);
            // On top of the same thing: the layer goes whole, and what is underneath is not seen.
            fill_rect(target, [80.0, 60.0, 120.0, 100.0], blue);
            call!(target, 41 => ());
            for object in [red, blue, layer, faded, stops] {
                release(object);
            }
        });
    }
    release(round);
}

/// Draw on an image and use it afterwards.
fn within(factory: Object, page: &Page) {
    let spots = [(30, 30), (70, 70), (110, 110), (190, 150)];
    page.draw("dibujo aparte", &spots, |target| unsafe {
        let mut own = 0;
        let size = [50.0_f32, 50.0];
        let status = call!(target, 12, *const [f32; 2]: &size, u64: 0, u64: 0, u32: 0,
            *mut u64: &mut own => i32);
        assert!(status == 0, "aparte: {status:#x}");
        let mut format = [0_u32; 2];
        call!(own, 50, *mut [u32; 2]: &mut format => u64);
        println!("  formato {format:?}");
        call!(own, 48 => ());
        call!(own, 47, u64: 0 => ());
        let green = solid(own, GREEN);
        fill_rect(own, [0.0, 0.0, 25.0, 25.0], green);
        println!("  {:#x}", call!(own, 49, u64: 0, u64: 0 => i32));
        let bitmap = make!(own, 57);
        let area = [20.0, 20.0, 120.0, 120.0];
        call!(target, 26, u64: bitmap, *const Rect: &area, f32: 1.0, u32: 0, u64: 0 => ());
        for object in [green, bitmap, own] {
            release(object);
        }
    });
    // The opaque part of an image, with the color of a brush.
    page.draw(
        "máscara",
        &[(30, 30), (90, 30), (30, 90), (90, 90)],
        |target| unsafe {
            let (bitmap, red) = (quarters(target, PREMULTIPLIED), solid(target, RED));
            call!(target, 32, u32: 1 => ());
            let area = [0.0, 0.0, 120.0, 120.0];
            call!(target, 25, u64: bitmap, u64: red, u32: 0, *const Rect: &area, u64: 0 => ());
            call!(target, 32, u32: 0 => ());
            release(bitmap);
            release(red);
        },
    );
    // A shape with the opacity of another brush: its own has to be an image one.
    let round = shapes::ellipse(factory, [60.0, 60.0, 55.0, 55.0]);
    page.draw(
        "con otro pincel",
        &[(40, 40), (80, 80), (5, 5)],
        |target| unsafe {
            let (bitmap, half) = (
                quarters(target, PREMULTIPLIED),
                solid(target, [0.0, 0.0, 0.0, 0.5]),
            );
            let brush = make!(target, 7, u64: bitmap, *const [u32; 3]: &[0, 0, 0], u64: 0);
            call!(brush, 5, *const Matrix: &[30.0, 0.0, 0.0, 30.0, 0.0, 0.0] => ());
            call!(target, 23, u64: round, u64: brush, u64: half => ());
            for object in [bitmap, half, brush] {
                release(object);
            }
        },
    );
    release(round);
}

/// The letters are not the same on both systems: it checks whether there is ink where there should
/// be.
fn letters(page: &Page) {
    let letters = crate::com::letters();
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (family, locale, text) = (wide("Segoe UI"), wide("es-es"), wide("Hola HHHH"));
    unsafe {
        let format = make!(letters, 15, *const u16: family.as_ptr(), u64: 0, u32: 400, u32: 0,
            u32: 5, f32: 32.0, *const u16: locale.as_ptr());
        let ink = |rect: [i32; 4]| {
            let [left, top, right, bottom] = rect;
            let mut dark = 0;
            for y in top..bottom {
                for x in left..right {
                    dark += (page.pixel(x, y) & 0xFF < 128) as i32;
                }
            }
            dark > 40
        };
        let count = text.len() as u32 - 1;
        page.draw("letras", &[(199, 0)], |target| {
            let black = solid(target, [0.0, 0.0, 0.0, 1.0]);
            let area = [10.0, 10.0, 190.0, 60.0];
            call!(target, 27, *const u16: text.as_ptr(), u32: count, u64: format,
                *const Rect: &area, u64: black, u32: 0, u32: 0 => ());
            let layout = make!(letters, 18, *const u16: text.as_ptr(), u32: count, u64: format,
                f32: 190.0, f32: 50.0);
            call!(target, 28, Spot: Spot(10.0, 100.0), u64: layout, u64: black, u32: 0 => ());
            release(layout);
            release(black);
        });
        println!(
            "  tinta: {} {} {} {}",
            ink([10, 10, 190, 60]),
            ink([10, 60, 190, 100]),
            ink([10, 100, 190, 150]),
            ink([0, 0, 200, 10])
        );
        release(format);
    }
    release(letters);
}

/// What is saved and the errors, which come out at the end.
fn states(factory: Object, page: &Page) {
    let target = page.target;
    unsafe {
        let kept = make!(factory, 12, u64: 0, u64: 0);
        call!(target, 38, u64: 7, u64: 8 => ());
        call!(target, 32, u32: 1 => ());
        call!(target, 42, u64: 0, u64: 0 => i32);
        call!(target, 43, u64: kept => ());
        call!(target, 38, u64: 0, u64: 0 => ());
        call!(target, 32, u32: 0 => ());
        call!(target, 44, u64: kept => ());
        let mut tags = [0_u64; 2];
        let [first, second] = &mut tags;
        call!(target, 39, *mut u64: first, *mut u64: second => ());
        println!("guardado: {tags:?} {}", call!(target, 33 => u32));
        call!(target, 38, u64: 0, u64: 0 => ());
        call!(target, 32, u32: 0 => ());
        release(kept);

        let end = |name: &str| {
            let mut tags = [0_u64; 2];
            let [first, second] = &mut tags;
            let status = call!(target, 49, *mut u64: first, *mut u64: second => i32);
            println!("{name}: {status:#x} {tags:?}");
        };
        end("acabar sin empezar");
        call!(target, 48 => ());
        call!(target, 45, *const Rect: &[0.0, 0.0, 9.0, 9.0], u32: 0 => ());
        end("recorte sin quitar");
        call!(target, 48 => ());
        call!(target, 38, u64: 3, u64: 4 => ());
        call!(target, 46 => ());
        call!(target, 38, u64: 5, u64: 6 => ());
        end("quitar de más");
        call!(target, 38, u64: 0, u64: 0 => ());
        call!(target, 48 => ());
        end("bien");
        let mut own = 0;
        call!(target, 12, u64: 0, u64: 0, u64: 0, u32: 0, *mut u64: &mut own => i32);
        let wanted = id(0xE0DB51C3_6F77_4BAE_B3D5_E47509B35838);
        let interop = ask(own, &wanted).expect("no hay GDI");
        let mut context = 0;
        call!(own, 48 => ());
        let refused = call!(interop, 3, u32: 0, *mut u64: &mut context => i32);
        call!(own, 49, u64: 0, u64: 0 => i32);
        println!("GDI sin pedirlo: {refused:#x}");
        release(interop);
        release(own);
        println!("máximo: {}", call!(target, 55 => u32) >= 8192);
        let bad = Properties {
            kind: 0,
            format: [BGRA, 2],
            dpi: [0.0; 2],
            usage: 0,
            level: 0,
        };
        let mut made = 0;
        let status = call!(factory, 16, *const Properties: &bad, *mut u64: &mut made => i32);
        println!("formato que no vale: {status:#x}");
        let size = Pixels(20_000, 20_000);
        let properties = [BGRA, PREMULTIPLIED, 0, 0];
        let status = call!(target, 4, Pixels: size, u64: 0, u32: 0,
            *const [u32; 4]: &properties, *mut u64: &mut made => i32);
        println!("imagen enorme: {status:#x}");
    }
}

/// Over what GDI had already drawn.
fn over(factory: Object) {
    let page = Page::new(factory, IGNORED, 0);
    unsafe {
        let brush = CreateSolidBrush(0x00_FF_80);
        FillRect(page.context, &[0, 0, WIDTH, HEIGHT], brush);
        DeleteObject(brush);
        call!(page.target, 48 => ());
        let half = solid(page.target, [0.0, 0.0, 1.0, 0.5]);
        fill_rect(page.target, [0.0, 0.0, 100.0, 160.0], half);
        release(half);
        let status = call!(page.target, 49, u64: 0, u64: 0 => i32);
        let (left, right) = (rough(page.pixel(50, 50)), rough(page.pixel(150, 50)));
        println!("sobre GDI: {status:#x} {left} {right}");
    }
}

/// GDI over what Direct2D has drawn.
fn with_gdi(factory: Object) {
    const FOR_GDI: u32 = 2;
    let page = Page::new(factory, IGNORED, FOR_GDI);
    let wanted = id(0xE0DB51C3_6F77_4BAE_B3D5_E47509B35838);
    let interop = ask(page.target, &wanted).expect("no hay GDI");
    let spots = [(20, 20), (60, 60), (100, 100), (190, 150)];
    page.draw("con GDI", &spots, |target| unsafe {
        let red = solid(target, RED);
        fill_rect(target, [0.0, 0.0, 80.0, 80.0], red);
        let mut context = 0;
        let status = call!(interop, 3, u32: 0, *mut u64: &mut context => i32);
        let brush = CreateSolidBrush(0xFF_00_00);
        FillRect(context, &[40, 40, 120, 120], brush);
        DeleteObject(brush);
        println!("  {status:#x} {:#x}", call!(interop, 4, u64: 0 => i32));
        release(red);
    });
    release(interop);
}
