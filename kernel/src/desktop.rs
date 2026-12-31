//! The desktop: brings together the console, the windows and the pointer on the screen.
//!
//! Each window keeps its pixels, so nobody has to redraw when another is moved over it. The console
//! is the background.

use crate::console;
use crate::display::{self, Lines};
use crate::limine;
use crate::memory::OutOfMemory;
use crate::scheduler;
use crate::sync::SpinLock;
use crate::window;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::mouse::PointerLook;
use comun::window::{DisplayMode, Rect, cursor};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Below input and above programs.
const PRIORITY: u8 = 18;
const MAX_DAMAGED: usize = 8;

/// Areas of the screen that have to be composed again.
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
/// Tick at which the next timer of a window expires.
static ALARM: AtomicU64 = AtomicU64::new(u64::MAX);

/// The screen and the canvas on which it is composed before being copied to it.
pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
    /// What each level of red, green and blue becomes on the screen, if it is not the same.
    pub table: Option<Vec<[u8; 256]>>,
    /// Where the first pixel goes, and the bytes from each one to the next and to the one below:
    /// that is how the screen is turned.
    first: *mut u8,
    across: isize,
    down: isize,
    turn: u32,
    shifts: [u8; 3],
}

// SAFETY: the pointer to the screen is valid from any thread.
unsafe impl Send for Canvas {}

impl Canvas {
    pub const EMPTY: Self = Self {
        width: 0,
        height: 0,
        pixels: Vec::new(),
        table: None,
        first: core::ptr::null_mut(),
        across: 0,
        down: 0,
        turn: 0,
        shifts: [16, 8, 0],
    };

    /// One for that mode, with the colors of the one there was.
    pub fn new(mode: &DisplayMode, lines: Lines, old: &mut Self) -> Self {
        let pitch = lines.pitch as isize;
        let (right, bottom) = (
            (lines.width as isize - 1) * 4,
            (lines.height as isize - 1) * pitch,
        );
        // The first quarter turn leaves the top of what is shown at the left of the screen.
        let (first, across, down) = match mode.turn {
            1 => (bottom, -pitch, 4),
            2 => (bottom + right, -4, -pitch),
            3 => (right, pitch, -4),
            _ => (0, 4, pitch),
        };
        Self {
            width: mode.width as i32,
            height: mode.height as i32,
            pixels: alloc::vec![0; (mode.width * mode.height) as usize],
            table: old.table.take(),
            first: lines.address.wrapping_offset(first),
            across,
            down,
            turn: mode.turn,
            shifts: old.shifts,
        }
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    /// The pixel that is at a place of the screen as it is, without turning: from 0 to `0xFFFF` in
    /// each direction.
    pub fn at(&self, [x, y]: [u32; 2]) -> (i32, i32) {
        const WHOLE: i64 = 0xFFFF;
        let scaled = |value: u32, size: i32| {
            let place = value as i64 * size as i64 / WHOLE;
            place.min(size as i64 - 1) as i32
        };
        let (width, height) = (self.width, self.height);
        match self.turn {
            1 => (width - 1 - scaled(y, width), scaled(x, height)),
            2 => (width - 1 - scaled(x, width), height - 1 - scaled(y, height)),
            3 => (scaled(y, width), height - 1 - scaled(x, height)),
            _ => (scaled(x, width), scaled(y, height)),
        }
    }

    /// Copies opaque pixels. `area` is on the screen and `(x, y)` is where the corner of the source
    /// falls.
    pub fn copy(&mut self, source: &[u32], width: i32, (x, y): (i32, i32), area: &Rect) {
        for row in area.top..area.bottom {
            let from = ((row - y) * width + area.left - x) as usize;
            let to = (row * self.width + area.left) as usize;
            let count = area.width() as usize;
            self.pixels[to..to + count].copy_from_slice(&source[from..from + count]);
        }
    }

    /// Blends pixels according to a function of their color and the one below.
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

    /// Passes an area to the screen.
    fn show(&self, area: &Rect) {
        let native = self.shifts == [16, 8, 0] && self.across == 4 && self.table.is_none();
        for row in area.top..area.bottom {
            let from = (row * self.width + area.left) as usize;
            let line = &self.pixels[from..from + area.width() as usize];
            // SAFETY: the area falls inside the screen, which is the size of the canvas.
            unsafe {
                let offset = row as isize * self.down + area.left as isize * self.across;
                let mut to = self.first.offset(offset);
                if native {
                    core::ptr::copy_nonoverlapping(line.as_ptr(), to.cast(), line.len());
                    continue;
                }
                let [red, green, blue] = self.shifts;
                for &pixel in line {
                    let [_, r, g, b] = pixel.to_be_bytes();
                    let [r, g, b] = match self.table.as_deref() {
                        Some([reds, greens, blues]) => {
                            [reds[r as usize], greens[g as usize], blues[b as usize]]
                        }
                        _ => [r, g, b],
                    };
                    let color = (r as u32) << red | (g as u32) << green | (b as u32) << blue;
                    to.cast::<u32>().write_volatile(color);
                    to = to.wrapping_offset(self.across);
                }
            }
        }
    }
}

/// Blends two colors. With 255 only the first remains.
pub fn mix(over: u32, under: u32, alpha: u32) -> u32 {
    let part = |shift: u32| {
        let (over, under) = (over >> shift & 0xFF, under >> shift & 0xFF);
        ((over * alpha + under * (255 - alpha) + 127) / 255) << shift
    };
    part(16) | part(8) | part(0)
}

/// Switches to composing the screen in memory. If there is none, or it is not 32-bit, there are no
/// windows and the console stays as it was.
pub fn init() -> Result<(), OutOfMemory> {
    let Some(fb) = limine::framebuffer().filter(|_| console::is_ready()) else {
        return Ok(());
    };
    let (width, height) = (fb.width as u32, fb.height as u32);
    display::init(width, height)?;
    let mode = DisplayMode {
        width,
        height,
        turn: 0,
    };
    let mut first = Canvas::EMPTY;
    first.shifts = shifts();
    window::init(Canvas::new(&mode, display::lines(), &mut first));
    console::draw_in_memory(fb.width as usize, fb.height as usize);
    READY.store(true, Relaxed);
    damage(Rect::sized(0, 0, fb.width as i32, fb.height as i32));
    scheduler::spawn("escritorio", PRIORITY, serve)?;
    Ok(())
}

/// Those of red, green and blue in a pixel of the screen. They are the same in all the modes.
pub fn shifts() -> [u8; 3] {
    limine::framebuffer().map_or([16, 8, 0], |fb| {
        [fb.red_mask_shift, fb.green_mask_shift, fb.blue_mask_shift]
    })
}

pub fn is_ready() -> bool {
    READY.load(Relaxed)
}

fn key() -> usize {
    &raw const PENDING as usize
}

/// Records that an area has changed. It takes no blocking lock.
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

/// Changes the tick at which the timers have to be checked.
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
            // There is no need to compose faster than can be seen.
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

/// Composes an area and shows it. `windows` draws the windows over the background.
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

/// Pointer shapes: `#` is the border, `.` the fill. The first line has the column and row of the
/// hot spot.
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

/// How the pointer looks.
#[derive(PartialEq)]
pub enum Pointer {
    Hidden,
    /// One of the system's shapes.
    Shape(u32, PointerLook),
    Picture(Arc<Picture>),
}

/// A program's image, with the color multiplied by the opacity.
#[derive(PartialEq)]
pub struct Picture {
    pub pixels: Vec<u32>,
    pub size: (i32, i32),
    pub hot: (i32, i32),
    /// If it is animated, which of the images in `pixels` goes in each step and how long it lasts.
    pub steps: Vec<[u32; 2]>,
}

impl Pointer {
    /// The space it takes on the screen.
    pub fn area(&self, x: i32, y: i32) -> Rect {
        match self {
            Self::Hidden => Rect::default(),
            Self::Shape(kind, look) => match shape(*kind) {
                Some(((left, top), _)) => {
                    let size = look.size as i32;
                    let side = CURSOR_SIZE * size;
                    // The middle of the point that marks the place.
                    let at = |start| start * size + size / 2;
                    Rect::sized(x - at(left), y - at(top), side, side)
                }
                None => Rect::default(),
            },
            Self::Picture(picture) => {
                let ((left, top), (width, height)) = (picture.hot, picture.size);
                Rect::sized(x - left, y - top, width, height)
            }
        }
    }

    /// How long a step lasts, in milliseconds, if it moves.
    pub fn time(&self, step: usize) -> Option<u32> {
        match self {
            Self::Picture(picture) if picture.steps.len() > 1 => {
                Some(picture.steps[step % picture.steps.len()][1])
            }
            _ => None,
        }
    }

    fn draw(&self, canvas: &mut Canvas, area: &Rect, (x, y): (i32, i32), step: usize) {
        match self {
            Self::Hidden => {}
            Self::Shape(kind, look) => draw_cursor(canvas, area, *kind, look, self.area(x, y)),
            Self::Picture(picture) => {
                let Picture {
                    pixels,
                    size,
                    steps,
                    ..
                } = &**picture;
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

/// Puts on top a color that already comes multiplied by its opacity.
pub fn over_with_alpha(over: u32, under: u32, alpha: u32) -> u32 {
    let rest = 255 - (over >> 24) * alpha / 255;
    let part = |shift: u32| {
        let over = (over >> shift & 0xFF) * alpha / 255;
        (over + (under >> shift & 0xFF) * rest / 255).min(255) << shift
    };
    part(16) | part(8) | part(0)
}

/// What there is at a point of a shape that has been enlarged. Each of its points is a square of
/// `size` pixels, and the corners of the squares are cut where two of the same meet diagonally: that
/// way the slanted lines have no steps.
fn enlarged(rows: &[&str], (x, y): (i32, i32), size: i32) -> u8 {
    let dot = |column: i32, row: i32| -> u8 {
        let line = usize::try_from(row).ok().and_then(|row| rows.get(row));
        let dot = line.and_then(|line| line.as_bytes().get(usize::try_from(column).ok()?));
        dot.copied().unwrap_or(b' ')
    };
    let (column, row) = (x / size, y / size);
    let own = dot(column, row);
    // How far it is from the nearest corner, and which one it is.
    let from_side = |at: i32| match 2 * at + 1 < size {
        true => (at, -1),
        false => (size - 1 - at, 1),
    };
    let ((across, side), (down, end)) = (from_side(x % size), from_side(y % size));
    if 2 * (across + down + 1) > size {
        return own;
    }
    let (beside, above) = (dot(column + side, row), dot(column, row + end));
    let (other_side, other_end) = (dot(column - side, row), dot(column, row - end));
    match beside == above && beside != other_side && above != other_end {
        true => beside,
        false => own,
    }
}

fn draw_cursor(canvas: &mut Canvas, area: &Rect, kind: u32, look: &PointerLook, at: Rect) {
    let Some((_, rows)) = shape(kind) else {
        return;
    };
    let shown = at.intersect(area);
    for row in shown.top..shown.bottom {
        for column in shown.left..shown.right {
            let place = (column - at.left, row - at.top);
            let color = match enlarged(rows, place, look.size as i32) {
                b'#' => look.line,
                b'.' => look.fill,
                _ => continue,
            };
            canvas.pixels[(row * canvas.width + column) as usize] = color;
        }
    }
}
