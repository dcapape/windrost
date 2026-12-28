//! El escritorio: junta la consola, las ventanas y el puntero en la pantalla.
//!
//! Cada ventana guarda sus píxeles, así que nadie tiene que volver a dibujar al
//! mover otra por encima. La consola es el fondo.

use crate::console;
use crate::limine;
use crate::memory::OutOfMemory;
use crate::scheduler;
use crate::sync::SpinLock;
use crate::window;
use alloc::vec::Vec;
use comun::window::{Rect, cursor};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Por debajo de la entrada y por encima de los programas.
const PRIORITY: u8 = 18;
const MAX_DAMAGED: usize = 8;

/// Zonas de la pantalla que hay que volver a componer.
struct Damage {
    areas: [Rect; MAX_DAMAGED],
    count: usize,
}

static DAMAGE: SpinLock<Damage> = SpinLock::new(Damage {
    areas: [Rect::new(0, 0, 0, 0); MAX_DAMAGED],
    count: 0,
});
static PENDING: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
/// Tic en el que vence el siguiente temporizador de una ventana.
static ALARM: AtomicU64 = AtomicU64::new(u64::MAX);

/// La pantalla y el lienzo en el que se compone antes de copiarlo en ella.
pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
    screen: *mut u8,
    pitch: usize,
    shifts: [u8; 3],
}

// SAFETY: el puntero a la pantalla vale desde cualquier hilo.
unsafe impl Send for Canvas {}

impl Canvas {
    pub const EMPTY: Self = Self {
        width: 0,
        height: 0,
        pixels: Vec::new(),
        screen: core::ptr::null_mut(),
        pitch: 0,
        shifts: [16, 8, 0],
    };

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    /// Copia píxeles opacos. `area` está en la pantalla y `(x, y)` es dónde cae
    /// la esquina del origen.
    pub fn copy(&mut self, source: &[u32], width: i32, (x, y): (i32, i32), area: &Rect) {
        for row in area.top..area.bottom {
            let from = ((row - y) * width + area.left - x) as usize;
            let to = (row * self.width + area.left) as usize;
            let count = area.width() as usize;
            self.pixels[to..to + count].copy_from_slice(&source[from..from + count]);
        }
    }

    /// Mezcla píxeles según una función de su color y el de debajo.
    pub fn blend(
        &mut self,
        source: &[u32],
        width: i32,
        (x, y): (i32, i32),
        area: &Rect,
        mix: impl Fn(u32, u32) -> u32,
    ) {
        for row in area.top..area.bottom {
            let from = ((row - y) * width + area.left - x) as usize;
            let to = (row * self.width + area.left) as usize;
            let count = area.width() as usize;
            let under = &mut self.pixels[to..to + count];
            for (under, &over) in under.iter_mut().zip(&source[from..from + count]) {
                *under = mix(over, *under);
            }
        }
    }

    /// Pasa una zona a la pantalla.
    fn show(&self, area: &Rect) {
        let native = self.shifts == [16, 8, 0];
        for row in area.top..area.bottom {
            let from = (row * self.width + area.left) as usize;
            let line = &self.pixels[from..from + area.width() as usize];
            // SAFETY: la zona cae dentro de la pantalla, que mide lo que el lienzo.
            unsafe {
                let to = self
                    .screen
                    .add(row as usize * self.pitch + area.left as usize * 4)
                    .cast::<u32>();
                if native {
                    core::ptr::copy_nonoverlapping(line.as_ptr(), to, line.len());
                    continue;
                }
                for (index, pixel) in line.iter().enumerate() {
                    let part = |from: u32, to: u8| (pixel >> from & 0xFF) << to;
                    let [red, green, blue] = self.shifts;
                    to.add(index)
                        .write_volatile(part(16, red) | part(8, green) | part(0, blue));
                }
            }
        }
    }
}

/// Mezcla dos colores. Con 255 solo queda el primero.
pub fn mix(over: u32, under: u32, alpha: u32) -> u32 {
    let part = |shift: u32| {
        let (over, under) = (over >> shift & 0xFF, under >> shift & 0xFF);
        ((over * alpha + under * (255 - alpha) + 127) / 255) << shift
    };
    part(16) | part(8) | part(0)
}

/// Pasa a componer la pantalla en memoria. Si no la hay, o no es de 32 bits, no
/// hay ventanas y la consola sigue como estaba.
pub fn init() -> Result<(), OutOfMemory> {
    let Some(fb) = limine::framebuffer().filter(|_| console::is_ready()) else {
        return Ok(());
    };
    let size = (fb.width * fb.height) as usize;
    window::init(Canvas {
        width: fb.width as i32,
        height: fb.height as i32,
        pixels: alloc::vec![0; size],
        screen: fb.address,
        pitch: fb.pitch as usize,
        shifts: [fb.red_mask_shift, fb.green_mask_shift, fb.blue_mask_shift],
    });
    console::draw_in_memory(fb.width as usize, fb.height as usize);
    READY.store(true, Relaxed);
    damage(Rect::sized(0, 0, fb.width as i32, fb.height as i32));
    scheduler::spawn("escritorio", PRIORITY, serve)?;
    Ok(())
}

pub fn is_ready() -> bool {
    READY.load(Relaxed)
}

fn key() -> usize {
    &raw const PENDING as usize
}

/// Apunta que una zona ha cambiado. No toma ningún cerrojo que bloquee.
pub fn damage(area: Rect) {
    if area.is_empty() || console::panicking() {
        return;
    }
    {
        let mut damage = DAMAGE.lock();
        let count = damage.count;
        let near = |other: &Rect| !other.intersect(&area).is_empty();
        let at = damage.areas[..count].iter().position(near);
        match at {
            Some(at) => damage.areas[at] = damage.areas[at].union(&area),
            None if count < MAX_DAMAGED => {
                damage.areas[count] = area;
                damage.count += 1;
            }
            None => damage.areas[0] = damage.areas[0].union(&area),
        }
        PENDING.store(true, Relaxed);
    }
    scheduler::wake(key());
}

/// Cambia el tic en el que hay que mirar los temporizadores.
pub fn set_alarm(at: u64) {
    if ALARM.swap(at, Relaxed) > at {
        scheduler::wake(key());
    }
}

fn serve() {
    loop {
        let (areas, count) = {
            let mut damage = DAMAGE.lock();
            PENDING.store(false, Relaxed);
            (damage.areas, core::mem::take(&mut damage.count))
        };
        if ALARM.load(Relaxed) <= scheduler::ticks() {
            window::ring();
        }
        if count > 0 {
            window::compose(&areas[..count]);
            // No hace falta componer más deprisa de lo que se ve.
            scheduler::sleep_ms(10);
            continue;
        }
        let alarm = ALARM.load(Relaxed);
        let until = (alarm != u64::MAX).then_some(alarm);
        scheduler::block(scheduler::WaitFor::Key(key()), until, || {
            !PENDING.load(Relaxed) && ALARM.load(Relaxed) == alarm && scheduler::ticks() < alarm
        });
    }
}

/// Compone una zona y la enseña. `windows` dibuja las ventanas sobre el fondo.
pub fn compose(
    canvas: &mut Canvas,
    area: &Rect,
    pointer: (&Pointer, (i32, i32), usize),
    windows: impl FnOnce(&mut Canvas, &Rect),
) {
    let area = area.intersect(&canvas.bounds());
    if area.is_empty() {
        return;
    }
    windows(canvas, &area);
    let (pointer, at, step) = pointer;
    pointer.draw(canvas, &area, at, step);
    canvas.show(&area);
}

const CURSOR_SIZE: i32 = 16;

/// Formas del puntero: `#` es el borde, `.` el relleno. La primera línea tiene la
/// columna y la fila del punto activo.
#[rustfmt::skip]
static SHAPES: [((i32, i32), [&str; CURSOR_SIZE as usize]); cursor::LAST as usize] = [
    ((0, 0), [
        "#", "##", "#.#", "#..#", "#...#", "#....#", "#.....#", "#......#", "#.......#",
        "#........#", "#.....#####", "#..#..#", "#.# #..#", "##  #..#", "#    #..#", "     ###",
    ]),
    ((4, 8), [
        "#### ####", "#...#...#", "####.####", "   #.#", "   #.#", "   #.#", "   #.#", "   #.#",
        "   #.#", "   #.#", "   #.#", "   #.#", "   #.#", "####.####", "#...#...#", "#### ####",
    ]),
    ((6, 8), [
        "#############", "#...........#", "#############", " #.........#", " #.#.#.#.#.#", "  #.#.#.#.#",
        "   #.#.#.#", "    #.#.#", "    #...#", "   #..#..#", "  #...#...#", " #...#.#...#",
        " #..#.#.#..#", "#############", "#...........#", "#############",
    ]),
    ((7, 7), [
        "      ###", "      #.#", "      #.#", "      #.#", "      #.#", "      #.#", "#######.#######",
        "#.............#", "#######.#######", "      #.#", "      #.#", "      #.#", "      #.#",
        "      #.#", "      ###", "",
    ]),
    ((5, 0), [
        "     ##", "    #..#", "    #..#", "    #..#", "    #..###", "    #..#..###", "    #..#..#..#",
        " ## #..#..#..#", "#..##........#", "#...#........#", " #...........#", "  #..........#",
        "  #.........#", "   #........#", "    #......#", "    ########",
    ]),
    ((7, 7), [
        "       #", "      #.#", "     #...#", "    #.....#", "   ####.####", "      #.#", "      #.#",
        "      #.#", "      #.#", "      #.#", "   ####.####", "    #.....#", "     #...#", "      #.#",
        "       #", "",
    ]),
    ((7, 7), [
        "", "", "", "    #     #", "   ##     ##", "  #.#     #.#", " #..#######..#", "#.............#",
        " #..#######..#", "  #.#     #.#", "   ##     ##", "    #     #", "", "", "", "",
    ]),
    ((7, 7), [
        "########", "#.....#", "#....#", "#.....#", "#......#", "#.#.....#", "## #.....#", "#   #.....#   #",
        "     #.....# ##", "      #.....#.#", "       #......#", "        #.....#", "         #....#",
        "        #.....#", "       ########", "",
    ]),
    ((7, 7), [
        "       ########", "        #.....#", "         #....#", "        #.....#", "       #......#",
        "      #.....#.#", "     #.....# ##", "#   #.....#   #", "## #.....#", "#.#.....#", "#......#",
        "#.....#", "#....#", "#.....#", "########", "",
    ]),
    ((7, 7), [
        "       #", "      #.#", "     #...#", "    #######", "   #  #.#  #", "  ##  #.#  ##", " #.####.####.#",
        "#.............#", " #.####.####.#", "  ##  #.#  ##", "   #  #.#  #", "    #######", "     #...#",
        "      #.#", "       #", "",
    ]),
    ((7, 7), [
        "    #######", "  ##.......##", " #....###....#", " #..##   #...#", "#..#    #.....#", "#..#   #...#..#",
        "#.#   #...# #.#", "#.#  #...#  #.#", "#.# #...#   #.#", "#..#...#   #..#", "#.....#    #..#",
        " #...#   ##..#", " #....###....#", "  ##.......##", "    #######", "",
    ]),
];

fn shape(shape: u32) -> Option<&'static ((i32, i32), [&'static str; CURSOR_SIZE as usize])> {
    SHAPES.get((shape as usize).wrapping_sub(1))
}

/// Cómo se ve el puntero.
#[derive(PartialEq)]
pub enum Pointer {
    /// Una de las formas del sistema.
    Shape(u32),
    /// Un dibujo de un programa, con el color multiplicado por la opacidad.
    Picture {
        pixels: Vec<u32>,
        size: (i32, i32),
        hot: (i32, i32),
        /// Si es animado, qué imagen de las de `pixels` va en cada paso y cuánto dura.
        steps: Vec<[u32; 2]>,
    },
}

impl Pointer {
    /// Lo que ocupa en la pantalla.
    pub fn area(&self, x: i32, y: i32) -> Rect {
        match self {
            Self::Shape(kind) => match shape(*kind) {
                Some(((left, top), _)) => Rect::sized(x - left, y - top, CURSOR_SIZE, CURSOR_SIZE),
                None => Rect::default(),
            },
            Self::Picture { size, hot, .. } => Rect::sized(x - hot.0, y - hot.1, size.0, size.1),
        }
    }

    /// Lo que dura un paso, en milisegundos, si se mueve.
    pub fn time(&self, step: usize) -> Option<u32> {
        match self {
            Self::Picture { steps, .. } if steps.len() > 1 => Some(steps[step % steps.len()][1]),
            _ => None,
        }
    }

    fn draw(&self, canvas: &mut Canvas, area: &Rect, (x, y): (i32, i32), step: usize) {
        match self {
            Self::Shape(kind) => draw_cursor(canvas, area, *kind, self.area(x, y)),
            Self::Picture {
                pixels,
                size,
                steps,
                ..
            } => {
                let frame = match steps.len() {
                    0 => 0,
                    count => steps[step % count][0] as usize,
                };
                let length = (size.0 * size.1) as usize;
                let pixels = &pixels[frame * length..][..length];
                let at = self.area(x, y);
                let shown = at.intersect(area);
                if shown.is_empty() {
                    return;
                }
                canvas.blend(pixels, size.0, (at.left, at.top), &shown, |over, under| {
                    over_with_alpha(over, under, 255)
                });
            }
        }
    }
}

/// Pone encima un color que ya viene multiplicado por su opacidad.
pub fn over_with_alpha(over: u32, under: u32, alpha: u32) -> u32 {
    let rest = 255 - (over >> 24) * alpha / 255;
    let part = |shift: u32| {
        let over = (over >> shift & 0xFF) * alpha / 255;
        (over + (under >> shift & 0xFF) * rest / 255).min(255) << shift
    };
    part(16) | part(8) | part(0)
}

fn draw_cursor(canvas: &mut Canvas, area: &Rect, kind: u32, at: Rect) {
    let Some((_, rows)) = shape(kind) else {
        return;
    };
    for (row, line) in (at.top..).zip(rows) {
        for (column, dot) in (at.left..).zip(line.bytes()) {
            if dot != b' ' && area.contains(column, row) {
                let color = if dot == b'#' { 0 } else { 0xFF_FFFF };
                canvas.pixels[(row * canvas.width + column) as usize] = color;
            }
        }
    }
}
