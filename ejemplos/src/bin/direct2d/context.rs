//! Los contextos de dispositivo (`ID2D1DeviceContext`): dibujan en la imagen que se les diga,
//! en listas que se repiten, y ponen unas imágenes sobre otras de muchas maneras.

use crate::com::*;
use crate::paint::{BGRA, PREMULTIPLIED, Page};

pub const CONTEXT: u128 = 0xE8F7FE7A_191C_466D_AD95_975678BDA998;
pub const FACTORY_1: u128 = 0xBB12D362_DAEE_4B9A_AA1D_14BA401CFA1F;

/// `D2D1_BITMAP_PROPERTIES1`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BitmapProperties {
    pub format: [u32; 2],
    pub dpi: [f32; 2],
    pub options: u32,
    pub color: u64,
}

pub const PLAIN: BitmapProperties = BitmapProperties {
    format: [BGRA, PREMULTIPLIED],
    dpi: [96.0; 2],
    options: 0,
    color: 0,
};

const TARGET: u32 = 1;
const CANNOT_DRAW: u32 = 2;
const CPU_READ: u32 = 4;

#[repr(C)]
struct Mapped {
    pitch: u32,
    bits: *const u8,
}

/// Un contexto suelto, con una imagen donde dibuja y otra desde la que se lee.
pub struct Board {
    pub context: Object,
    pub target: Object,
    reader: Object,
    size: Pixels,
}

impl Board {
    /// El dispositivo sale de un sitio corriente, que en Windows también lo tiene.
    pub fn new(factory: Object, width: u32, height: u32) -> Self {
        unsafe {
            let page = Page::new(factory, PREMULTIPLIED, 0);
            let first = ask(page.target, &id(CONTEXT)).expect("sin ID2D1DeviceContext");
            let mut device = 0;
            call!(first, 73, *mut u64: &mut device => ());
            let context = make!(device, 4, u32: 0);
            for object in [device, first] {
                release(object);
            }
            let size = Pixels(width, height);
            let make = |options: u32| {
                let properties = BitmapProperties { options, ..PLAIN };
                make!(context, 57, Pixels: size, u64: 0, u32: 0,
                    *const BitmapProperties: &properties)
            };
            let (target, reader) = (make(TARGET), make(CPU_READ | CANNOT_DRAW));
            call!(context, 74, u64: target => ());
            Self {
                context,
                target,
                reader,
                size,
            }
        }
    }

    /// Una imagen con esos píxeles, ya multiplicados por su opacidad.
    pub fn bitmap(&self, width: u32, height: u32, pixels: &[u32]) -> Object {
        assert_eq!(pixels.len(), (width * height) as usize);
        unsafe {
            make!(self.context, 57, Pixels: Pixels(width, height), *const u32: pixels.as_ptr(),
                u32: width * 4, *const BitmapProperties: &PLAIN)
        }
    }

    pub fn brush(&self, color: Color) -> Object {
        unsafe { make!(self.context, 8, *const Color: &color, u64: 0) }
    }

    pub fn pixels(&self) -> Vec<u32> {
        unsafe {
            let status = call!(self.reader, 8, u64: 0, u64: self.target, u64: 0 => i32);
            assert!(status >= 0, "copiar: {status:#x}");
            let mut mapped = Mapped {
                pitch: 0,
                bits: std::ptr::null(),
            };
            let status = call!(self.reader, 14, u32: 1, *mut Mapped: &mut mapped => i32);
            assert!(status >= 0, "leer: {status:#x}");
            let mut all = Vec::new();
            for y in 0..self.size.1 {
                let row = mapped.bits.add((y * mapped.pitch) as usize).cast::<u32>();
                all.extend_from_slice(std::slice::from_raw_parts(row, self.size.0 as usize));
            }
            call!(self.reader, 15 => i32);
            all
        }
    }

    /// Dibuja algo sobre un fondo y dice cómo acaba.
    pub fn draw(&self, back: Color, paint: impl FnOnce(Object)) -> (i32, Vec<u32>) {
        unsafe {
            call!(self.context, 48 => ());
            call!(self.context, 47, *const Color: &back => ());
            paint(self.context);
            let status = call!(self.context, 49, u64: 0, u64: 0 => i32);
            (status, self.pixels())
        }
    }

    /// Lo mismo, y escribe unos píxeles.
    pub fn show(&self, name: &str, back: Color, spots: &[(u32, u32)], paint: impl FnOnce(Object)) {
        let (status, pixels) = self.draw(back, paint);
        let all: Vec<_> = spots
            .iter()
            .map(|&(x, y)| rough(pixels[(y * self.size.0 + x) as usize]))
            .collect();
        println!("  {name}: {status:#x} {}", all.join(" "));
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        unsafe { call!(self.context, 74, u64: 0 => ()) };
        let left = [self.target, self.reader, self.context].map(release);
        println!("  quedan {left:?}");
    }
}

/// El color y la opacidad, de 8 en 8.
pub fn rough(pixel: u32) -> String {
    let [alpha, red, green, blue] = pixel.to_be_bytes().map(|part| (part as u32 + 4) / 8);
    format!("{red}.{green}.{blue}/{alpha}")
}

const WHITE: Color = [1.0; 4];
const EMPTY: Color = [0.0; 4];
const SPOTS: [(u32, u32); 4] = [(5, 5), (15, 5), (15, 15), (35, 25)];

fn rect(context: Object, area: Rect, brush: Object) {
    unsafe { call!(context, 17, *const Rect: &area, u64: brush => ()) }
}

pub fn image(
    context: Object,
    image: Object,
    at: Option<Point>,
    part: Option<Rect>,
    how: u32,
    mode: u32,
) {
    let at = at.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
    let part = part.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
    unsafe {
        call!(context, 83, u64: image, *const Point: at, *const Rect: part, u32: how, u32: mode
            => ());
    }
}

fn move_by(context: Object, matrix: Matrix) {
    unsafe { call!(context, 30, *const Matrix: &matrix => ()) }
}

unsafe fn told(context: Object, name: &str) {
    unsafe {
        let mut found = 0;
        call!(context, 75, *mut u64: &mut found => ());
        let (mut size, mut units, mut dpi) = (Pixels(9, 9), [9.0f32; 2], [9.0f32; 2]);
        call!(context, 54, *mut Pixels: &mut size => *mut Pixels);
        call!(context, 53, *mut [f32; 2]: &mut units => *mut [f32; 2]);
        let [x, y] = &mut dpi;
        call!(context, 52, *mut f32: x, *mut f32: y => ());
        let mut format = [9u32; 2];
        call!(context, 50, *mut [u32; 2]: &mut format => *mut [u32; 2]);
        println!(
            "  {name}: tiene {}, mide {} {} {units:?}, puntos {dpi:?}, formato {format:?}, \
             mezcla {}, unidades {}, lo mayor {}",
            found != 0,
            size.0,
            size.1,
            call!(context, 79 => u32),
            call!(context, 81 => u32),
            call!(context, 55 => u32),
        );
        if found != 0 {
            release(found);
        }
    }
}

unsafe fn formats(context: Object) {
    unsafe {
        let all: Vec<u32> = (0..132)
            // Sin las que van comprimidas (BC1, BC2 y BC3), que en mi-os faltan.
            .filter(|format| ![71, 74, 77].contains(format))
            .filter(|&format| call!(context, 68, u32: format => i32) != 0)
            .collect();
        println!("  formatos {all:?}");
        let all: Vec<u32> = (0..8)
            .filter(|&precision| call!(context, 69, u32: precision => i32) != 0)
            .collect();
        println!("  precisiones {all:?}");
        for (kind, alpha) in [
            (87, 1),
            (87, 3),
            (87, 0),
            (87, 2),
            (28, 1),
            (65, 1),
            (65, 2),
            (88, 3),
            (88, 1),
            (0, 0),
            (10, 1),
            (2, 1),
            (61, 3),
            (91, 1),
            (24, 1),
        ] {
            for options in [0, 1] {
                let given = BitmapProperties {
                    format: [kind, alpha],
                    options,
                    ..PLAIN
                };
                let mut made = 0;
                let status = call!(context, 57, Pixels: Pixels(4, 4), u64: 0, u32: 0,
                    *const BitmapProperties: &given, *mut u64: &mut made => i32);
                print!("  [{kind} {alpha} {options}] {status:#x}");
                if made != 0 {
                    release(made);
                }
            }
            println!();
        }
        for options in 0..16 {
            let given = BitmapProperties { options, ..PLAIN };
            let mut made = 0;
            let status = call!(context, 57, Pixels: Pixels(4, 4), u64: 0, u32: 0,
                *const BitmapProperties: &given, *mut u64: &mut made => i32);
            print!("  opciones {options}: {status:#x}");
            if made != 0 {
                let mut mapped = Mapped {
                    pitch: 0,
                    bits: std::ptr::null(),
                };
                let map = call!(made, 14, u32: 1, *mut Mapped: &mut mapped => i32);
                print!(" {} leer {map:#x}", call!(made, 12 => u32));
                if map >= 0 {
                    print!(
                        " otra vez {:#x}",
                        call!(made, 14, u32: 1, *mut Mapped: &mut mapped => i32)
                    );
                    print!(" soltar {:#x}", call!(made, 15 => i32));
                }
                print!(" soltar {:#x}", call!(made, 15 => i32));
                let mut color = 9;
                call!(made, 11, *mut u64: &mut color => ());
                print!(" color {}", color != 0);
                let mut surface = 9;
                let is_given = call!(made, 13, *mut u64: &mut surface => i32) >= 0;
                print!(" superficie {is_given}");
                if is_given {
                    release(surface);
                }
                call!(context, 74, u64: made => ());
                let mut found = 0;
                call!(context, 75, *mut u64: &mut found => ());
                print!(" destino {}", found == made);
                if found != 0 {
                    release(found);
                }
                call!(context, 48 => ());
                call!(context, 47, *const Color: &WHITE => ());
                let mut tags = [0u64; 2];
                let [a, b] = &mut tags;
                print!(
                    " acabar {:#x}",
                    call!(context, 49, *mut u64: a, *mut u64: b => i32)
                );
                call!(context, 74, u64: 0 => ());
                release(made);
            }
            println!();
        }
    }
}

unsafe fn blends(board: &Board) {
    unsafe {
        let brushes = [
            board.brush([1.0, 0.5, 0.0, 1.0]),
            board.brush([0.0, 0.5, 1.0, 0.5]),
        ];
        let context = board.context;
        for blend in 0..6 {
            board.show(&format!("mezcla {blend}"), [0.2, 0.4, 0.6, 0.8], &SPOTS, |context| {
                call!(context, 78, u32: blend => ());
                rect(context, [0.0, 0.0, 10.0, 10.0], brushes[0]);
                rect(context, [10.0, 0.0, 30.0, 10.0], brushes[1]);
                rect(context, [10.0, 10.0, 15.5, 30.0], brushes[1]);
                call!(context, 21, *const [f32; 4]: &[35.0, 25.0, 8.0, 5.0], u64: brushes[0] => ());
            });
        }
        call!(context, 78, u32: 0 => ());
        for (name, unit) in [("unidades", 0u32), ("píxeles", 1)] {
            call!(context, 51, f32: 192.0, f32: 192.0 => ());
            call!(context, 80, u32: unit => ());
            told(context, name);
            board.show(name, WHITE, &SPOTS, |context| {
                rect(context, [0.0, 0.0, 10.0, 10.0], brushes[0]);
            });
        }
        call!(context, 80, u32: 0 => ());
        call!(context, 51, f32: 96.0, f32: 96.0 => ());
        for brush in brushes {
            release(brush);
        }
    }
}

/// Cuatro colores, uno por esquina.
pub fn corners(board: &Board) -> Object {
    let colors = [0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0x8040_2000];
    let pixels: Vec<u32> = (0..64)
        .map(|at| colors[(at % 8 / 4 + at / 8 / 4 * 2) as usize])
        .collect();
    board.bitmap(8, 8, &pixels)
}

pub unsafe fn bounds(context: Object, name: &str, object: Object) {
    unsafe {
        let (mut own, mut whole) = ([9.0f32; 4], [9.0f32; 4]);
        let first = call!(context, 70, u64: object, *mut Rect: &mut own => i32);
        let second = call!(context, 71, u64: object, *mut Rect: &mut whole => i32);
        println!(
            "  {name} ocupa {first:#x} {:?}, {second:#x} {:?}",
            short(own),
            short(whole)
        );
    }
}

unsafe fn images(board: &Board) {
    unsafe {
        let bitmap = corners(board);
        let back = [0.1, 0.2, 0.4, 0.5];
        bounds(board.context, "la imagen", bitmap);
        let spots = [(2, 2), (6, 2), (6, 6), (12, 6), (16, 14), (30, 20)];
        // La 12, que da la vuelta a los colores, se queda con más color que opacidad.
        for mode in (0..14).filter(|&mode| mode != 12) {
            board.show(&format!("unir {mode}"), back, &spots, |context| {
                image(context, bitmap, Some([1.0, 1.0]), None, 0, mode);
            });
        }
        for mode in [0, 2, 11, 10] {
            board.show(
                &format!("unir {mode} con recorte"),
                back,
                &spots,
                |context| {
                    call!(context, 45, *const Rect: &[4.0, 0.0, 14.0, 10.0], u32: 0 => ());
                    image(context, bitmap, None, Some([2.0, 2.0, 12.0, 6.0]), 0, mode);
                    call!(context, 46 => ());
                },
            );
        }
        for how in 0..7 {
            board.show(&format!("agrandar {how}"), EMPTY, &spots, |context| {
                move_by(context, [3.0, 0.0, 0.0, 2.5, 1.0, 1.0]);
                image(context, bitmap, None, None, how, 0);
                move_by(context, SAME);
            });
            board.show(&format!("imagen {how}"), EMPTY, &spots, |context| {
                call!(context, 85, u64: bitmap, *const Rect: &[1.0, 1.0, 30.0, 25.0], f32: 0.75,
                    u32: how, *const Rect: &[1.0, 1.0, 7.0, 7.0], u64: 0 => ());
            });
        }
        let lean = [
            1.0f32, 0.0, 0.0, 0.004, //
            0.0, 1.0, 0.0, 0.002, //
            0.0, 0.0, 1.0, 0.0, //
            3.0, 2.0, 0.0, 1.0,
        ];
        board.show("en perspectiva", EMPTY, &spots, |context| {
            call!(context, 85, u64: bitmap, *const Rect: &[0.0, 0.0, 30.0, 25.0], f32: 1.0,
                u32: 1, u64: 0, *const [f32; 16]: &lean => ());
        });
        for (x, y) in [(0, 0), (1, 0), (2, 1), (1, 2)] {
            #[repr(C)]
            struct Own(Rect, [u32; 3]);
            let own = Own([1.0, 1.0, 7.0, 7.0], [x, y, 0]);
            let brush = make!(board.context, 65, u64: bitmap, *const Own: &own, u64: 0);
            board.show(&format!("pincel {x} {y}"), WHITE, &spots, |context| {
                rect(context, [1.0, 1.0, 35.0, 28.0], brush);
            });
            release(brush);
        }
        release(bitmap);
    }
}

unsafe fn lists(board: &Board) {
    unsafe {
        let context = board.context;
        let spots = [(2, 2), (8, 7), (12, 6), (22, 14), (30, 20)];
        let list = make!(context, 67);
        let brush = board.brush([1.0, 0.0, 0.0, 1.0]);
        for is_closed in [false, true] {
            let list = make!(context, 67);
            if is_closed {
                println!("  cerrar una vacía {:#x}", call!(list, 5 => i32));
            }
            bounds(context, "vacía", list);
            board.show("vacía", WHITE, &spots, |context| {
                image(context, list, None, None, 0, 0)
            });
            release(list);
        }
        call!(context, 74, u64: list => ());
        told(context, "en una lista");
        call!(context, 48 => ());
        rect(context, [1.0, 1.0, 9.0, 9.0], brush);
        call!(brush, 8, *const Color: &[0.0, 0.0, 1.0, 0.5] => ());
        call!(context, 21, *const [f32; 4]: &[12.0, 8.0, 6.0, 6.0], u64: brush => ());
        call!(context, 45, *const Rect: &[20.0, 10.0, 25.0, 30.0], u32: 0 => ());
        call!(context, 47, *const Color: &[0.0, 1.0, 0.0, 1.0] => ());
        call!(context, 46 => ());
        println!("  acabar {:#x}", call!(context, 49, u64: 0, u64: 0 => i32));
        call!(context, 74, u64: board.target => ());
        println!("  cerrar {:#x}", call!(list, 5 => i32));
        call!(brush, 8, *const Color: &[0.0, 0.0, 0.0, 1.0] => ());
        bounds(context, "la lista", list);
        board.show("repetida", WHITE, &spots, |context| {
            image(context, list, None, None, 0, 0)
        });
        board.show("agrandada", WHITE, &spots, |context| {
            move_by(context, [2.0, 0.0, 0.0, 2.0, 0.0, 0.0]);
            image(
                context,
                list,
                Some([1.0, 0.0]),
                Some([4.0, 4.0, 15.0, 12.0]),
                0,
                0,
            );
            move_by(context, SAME);
        });
        println!("  cerrar otra vez {:#x}", call!(list, 5 => i32));
        board.show("estropeada", WHITE, &spots, |context| {
            image(context, list, None, None, 0, 0)
        });
        release(brush);
        release(list);
    }
}

pub fn run(factory: Object) {
    unsafe {
        println!("contexto de siempre");
        let page = Page::new(factory, PREMULTIPLIED, 0);
        let context = ask(page.target, &id(CONTEXT)).expect("sin ID2D1DeviceContext");
        told(context, "de GDI");
        let back = ask(context, &own_id(0x2CD90694)).expect("sin ID2D1RenderTarget");
        println!("  el mismo {}", back == page.target);
        release(back);
        release(context);
        drop(page);
        println!("contexto suelto");
        let board = Board::new(factory, 40, 30);
        told(board.context, "con imagen");
        call!(board.context, 74, u64: 0 => ());
        told(board.context, "sin nada");
        call!(board.context, 48 => ());
        call!(board.context, 47, u64: 0 => ());
        println!(
            "  dibujar sin destino {:#x}",
            call!(board.context, 49, u64: 0, u64: 0 => i32)
        );
        formats(board.context);
        call!(board.context, 74, u64: board.target => ());
        println!("mezclas");
        blends(&board);
        println!("imágenes");
        images(&board);
        println!("listas");
        lists(&board);
    }
}
