//! Consola de texto sobre el framebuffer, con copia por el puerto serie.

use crate::arch::cpu;
use crate::font;
use crate::limine::Framebuffer;
use crate::serial;
use crate::sync::Mutex;
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicBool, Ordering};

const CELL_W: usize = 8;
/// Cada fila de la fuente (8x8) se dibuja dos veces.
const CELL_H: usize = 16;
const MAX_COLS: usize = 240;
const MAX_ROWS: usize = 135;
const MODEL_RGB: u8 = 1;

const FOREGROUND: (u8, u8, u8) = (0xE6, 0xE6, 0xE6);
const BACKGROUND: (u8, u8, u8) = (0x10, 0x18, 0x30);

struct Screen {
    address: *mut u8,
    pitch: usize,
    cols: usize,
    rows: usize,
    col: usize,
    row: usize,
    fg: u32,
    bg: u32,
    /// Lo que hay en pantalla. Leer del framebuffer es muy lento, así que al
    /// desplazar se consulta esta copia y se redibuja solo lo que cambia.
    cells: [[char; MAX_COLS]; MAX_ROWS],
}

// SAFETY: el puntero al framebuffer es válido desde cualquier CPU.
unsafe impl Send for Screen {}

struct Console {
    ready: bool,
    screen: Screen,
}

static CONSOLE: Mutex<Console> = Mutex::new(Console {
    ready: false,
    screen: Screen {
        address: core::ptr::null_mut(),
        pitch: 0,
        cols: 0,
        rows: 0,
        col: 0,
        row: 0,
        fg: 0,
        bg: 0,
        cells: [[' '; MAX_COLS]; MAX_ROWS],
    },
});

/// Activa la salida por pantalla. Si el formato no es RGB de 32 bits, la
/// consola sigue solo por el puerto serie.
pub fn init(fb: &Framebuffer) {
    if fb.bpp != 32 || fb.memory_model != MODEL_RGB {
        return;
    }
    let color = |(r, g, b): (u8, u8, u8)| {
        (r as u32) << fb.red_mask_shift
            | (g as u32) << fb.green_mask_shift
            | (b as u32) << fb.blue_mask_shift
    };

    let console = &mut *CONSOLE.lock();
    let screen = &mut console.screen;
    screen.address = fb.address;
    screen.pitch = fb.pitch as usize;
    screen.cols = (fb.width as usize / CELL_W).min(MAX_COLS);
    screen.rows = (fb.height as usize / CELL_H).min(MAX_ROWS);
    screen.fg = color(FOREGROUND);
    screen.bg = color(BACKGROUND);

    for y in 0..fb.height as usize {
        for x in 0..fb.width as usize {
            // SAFETY: (x, y) está dentro de las dimensiones del framebuffer.
            unsafe { screen.put_pixel(x, y, screen.bg) };
        }
    }
    console.ready = screen.cols > 0 && screen.rows > 0;
}

impl Screen {
    /// # Safety
    /// (x, y) debe caer dentro del framebuffer.
    unsafe fn put_pixel(&self, x: usize, y: usize, color: u32) {
        unsafe {
            self.address
                .add(y * self.pitch + x * 4)
                .cast::<u32>()
                .write_volatile(color)
        };
    }

    fn set_cell(&mut self, col: usize, row: usize, c: char) {
        if self.cells[row][col] == c {
            return;
        }
        self.cells[row][col] = c;
        for (line, bits) in font::glyph(c).into_iter().enumerate() {
            for dx in 0..CELL_W {
                let color = if bits >> dx & 1 == 1 {
                    self.fg
                } else {
                    self.bg
                };
                let (x, y) = (col * CELL_W + dx, row * CELL_H + line * 2);
                // SAFETY: col < cols y row < rows, calculados a partir del tamaño.
                unsafe {
                    self.put_pixel(x, y, color);
                    self.put_pixel(x, y + 1, color);
                }
            }
        }
    }

    fn newline(&mut self) {
        self.col = 0;
        if self.row + 1 < self.rows {
            self.row += 1;
            return;
        }
        for row in 0..self.rows {
            for col in 0..self.cols {
                let c = if row + 1 < self.rows {
                    self.cells[row + 1][col]
                } else {
                    ' '
                };
                self.set_cell(col, row, c);
            }
        }
    }

    fn put_char(&mut self, c: char) {
        match c {
            '\n' => return self.newline(),
            '\r' => {
                self.col = 0;
                return;
            }
            '\t' => {
                let next = (self.col / 8 + 1) * 8;
                while self.col < next.min(self.cols) {
                    self.put_char(' ');
                }
                return;
            }
            _ => {}
        }
        if self.col == self.cols {
            self.newline();
        }
        self.set_cell(self.col, self.row, c);
        self.col += 1;
    }
}

impl Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        serial::write_str(s);
        if self.ready {
            s.chars().for_each(|c| self.screen.put_char(c));
        }
        Ok(())
    }
}

pub fn print(args: fmt::Arguments) {
    // `write_str` nunca falla.
    let _ = CONSOLE.lock().write_fmt(args);
}

/// Escribe el texto de un programa.
pub fn write(text: &str) {
    print(format_args!("{text}"));
}

static PANICKING: AtomicBool = AtomicBool::new(false);

pub fn panicking() -> bool {
    PANICKING.load(Ordering::Relaxed)
}

/// Deja la consola lista para el último mensaje: para todo lo demás y le quita
/// el cerrojo a quien lo tuviera. Si ya se estaba en ello, detiene la CPU.
///
/// # Safety
/// Ningún otro hilo puede volver a ejecutarse.
pub unsafe fn enter_panic() {
    cpu::disable_interrupts();
    if PANICKING.swap(true, Ordering::Relaxed) {
        cpu::halt();
    }
    unsafe { CONSOLE.force_unlock() };
}

#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => {
        $crate::console::print(format_args!("{}\n", format_args!($($arg)*)))
    };
}
