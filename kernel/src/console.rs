//! Consolas de texto, con copia por el puerto serie.
//!
//! La principal ocupa toda la pantalla, debajo de las ventanas. Las demás se ven cada una
//! en la suya, que es de `consola.exe`; las letras las dibuja igualmente el núcleo.

mod pseudo;

use crate::arch::{cpu, processor};
use crate::limine::Framebuffer;
use crate::serial;
use crate::sync::{Mutex, MutexGuard};
use crate::terminal::Input;
use crate::{desktop, letters, limine, process, window};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::Status;
use comun::nt::console::{
    CharInfo, DEFAULT_OUTPUT, ENDED, InputRecord, NO_AUTO_RETURN, PROCESSED_OUTPUT, ScreenInfo,
    TITLE_CHANGED, VIRTUAL_OUTPUT, WRAP_OUTPUT,
};
use comun::window::Rect;
use core::fmt::{self, Write};
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU32, Ordering};

pub use pseudo::Pseudo;
use pseudo::{Outbox, Teller};

pub const CELL_W: usize = letters::WIDTH;
pub const CELL_H: usize = letters::HEIGHT;
const MAX_COLS: usize = 240;
const MAX_ROWS: usize = 135;
const MODEL_RGB: u8 = 1;
/// Líneas que se recuerdan de las que ya han subido, en las que tienen ventana.
const MAX_HISTORY: usize = 3000;

/// Colores de los 16 de la consola: fondo y texto normales, y los demás.
const PALETTE: [u32; 16] = [
    0x101830, 0x3465C8, 0x2FA84F, 0x3A9FD0, 0xC83C3C, 0x9A4FB0, 0xC8A032, 0xE6E6E6, 0x7A8194,
    0x6C9CFF, 0x5CE07A, 0x6CE0E8, 0xFF6C6C, 0xE07CE8, 0xFFE27A, 0xFFFFFF,
];
const DEFAULT_ATTRIBUTE: u16 = 0x07;
/// Atributos que no son colores.
const REVERSED: u16 = 0x4000;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    c: char,
    fg: u32,
    bg: u32,
}

impl Cell {
    const EMPTY: Self = Self {
        c: ' ',
        fg: PALETTE[7],
        bg: PALETTE[0],
    };

    fn new(c: char, attribute: u16) -> Self {
        let color = |bits: u16| PALETTE[bits as usize & 15];
        let (fg, bg) = (color(attribute), color(attribute >> 4));
        match attribute & REVERSED {
            0 => Self { c, fg, bg },
            _ => Self { c, fg: bg, bg: fg },
        }
    }

    fn attribute(&self) -> u16 {
        nearest(self.fg) | nearest(self.bg) << 4
    }
}

/// El color de la consola más parecido.
fn nearest(color: u32) -> u16 {
    let distance = |other: u32| -> i32 {
        let part = |shift: u32| (color >> shift & 0xFF) as i32 - (other >> shift & 0xFF) as i32;
        [16, 8, 0].map(|shift| part(shift).pow(2)).iter().sum()
    };
    let best = (0..16).min_by_key(|&i| distance(PALETTE[i as usize]));
    best.unwrap_or(7)
}

/// El color del texto sobre el del fondo, según cuánto tape la letra.
fn mix(text: u32, back: u32, covered: u8) -> u32 {
    let covered = covered as u32;
    let part = |shift: u32| {
        let (text, back) = (text >> shift & 0xFF, back >> shift & 0xFF);
        ((text * covered + back * (255 - covered) + 127) / 255) << shift
    };
    part(16) | part(8) | part(0)
}

type Row = [Cell; MAX_COLS];

/// Las celdas de la consola principal, que hace falta antes de que haya memoria.
static mut FIRST_CELLS: [Row; MAX_ROWS] = [[Cell::EMPTY; MAX_COLS]; MAX_ROWS];

enum Cells {
    First(*mut [Row; MAX_ROWS]),
    Own(Vec<Row>),
}

impl Deref for Cells {
    type Target = [Row];
    fn deref(&self) -> &[Row] {
        match self {
            // SAFETY: solo lo usa la consola principal, con su cerrojo tomado.
            Self::First(cells) => unsafe { &**cells },
            Self::Own(cells) => cells,
        }
    }
}

impl DerefMut for Cells {
    fn deref_mut(&mut self) -> &mut [Row] {
        match self {
            // SAFETY: como en `deref`.
            Self::First(cells) => unsafe { &mut **cells },
            Self::Own(cells) => cells,
        }
    }
}

/// Lo que tenía la pantalla normal al pasar a la alternativa.
struct Normal {
    cells: Vec<Cell>,
    cols: usize,
    cursor: (usize, usize),
}

/// Una línea, contando desde la primera que hubo, y una columna.
type Place = (usize, usize);

struct Screen {
    address: *mut u8,
    pitch: usize,
    /// Los píxeles, cuando se dibuja en memoria y es el escritorio quien los pasa
    /// a la pantalla.
    pixels: Vec<u32>,
    /// Lo que ha cambiado desde que se avisó al escritorio.
    changed: Rect,
    /// Desplazamientos del rojo, el verde y el azul en un píxel.
    shifts: [u8; 3],
    cols: usize,
    rows: usize,
    col: usize,
    row: usize,
    /// Color y estilo de lo próximo que se escriba.
    fg: u32,
    bg: u32,
    reversed: bool,
    /// Primera y última fila de la zona que se desplaza. Cero es hasta el final.
    region: (usize, usize),
    /// Líneas que ha subido la pantalla desde el arranque.
    scrolled: usize,
    cursor_visible: bool,
    cursor_size: u16,
    /// Dónde está dibujado el cursor.
    cursor: Option<(usize, usize)>,
    saved: (usize, usize),
    /// La pantalla normal, mientras un programa usa la alternativa.
    normal: Option<Normal>,
    /// Lo que hay que contestar a las preguntas de un programa.
    answers: String,
    /// Si se recuerdan las líneas que suben.
    remembers: bool,
    history: VecDeque<Box<[Cell]>>,
    /// Líneas que ya se han olvidado.
    forgotten: usize,
    /// Cuántas líneas hacia atrás se está mirando.
    back: usize,
    /// Lo que se ha marcado con el ratón: dónde se empezó y hasta dónde llega.
    selection: Option<(Place, Place)>,
    escape: Escape,
    /// Solo en las virtuales: lleva la cuenta de lo que se le ha dicho al terminal.
    teller: Option<Teller>,
    /// Lo que hay en pantalla. Leer del framebuffer es muy lento, así que al
    /// desplazar se consulta esta copia y se redibuja solo lo que cambia.
    cells: Cells,
}

/// Una secuencia de escape a medio recibir.
struct Escape {
    state: EscapeState,
    /// `?` u otro signo delante de los números.
    prefix: char,
    numbers: [u16; 16],
    count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EscapeState {
    None,
    /// Tras el carácter de escape.
    Start,
    /// `ESC [`: números y una letra.
    Control,
    /// `ESC ]`: un texto, que se descarta. Acaba con `ESC \` o con un pitido.
    Text,
    /// Los demás textos, como los de `ESC P` y `ESC _`, que solo acaban con `ESC \`.
    LongText,
    /// Falta un solo carácter, que no importa.
    Skip,
}

// SAFETY: el puntero al framebuffer es válido desde cualquier CPU.
unsafe impl Send for Screen {}

impl Screen {
    const fn new(cells: Cells) -> Self {
        Self {
            address: core::ptr::null_mut(),
            pitch: 0,
            pixels: Vec::new(),
            changed: Rect::new(0, 0, 0, 0),
            shifts: [16, 8, 0],
            cols: 0,
            rows: 0,
            col: 0,
            row: 0,
            fg: PALETTE[7],
            bg: PALETTE[0],
            reversed: false,
            region: (0, 0),
            scrolled: 0,
            cursor_visible: true,
            cursor_size: 25,
            cursor: None,
            saved: (0, 0),
            normal: None,
            answers: String::new(),
            remembers: false,
            history: VecDeque::new(),
            forgotten: 0,
            back: 0,
            selection: None,
            escape: Escape {
                state: EscapeState::None,
                prefix: '\0',
                numbers: [0; 16],
                count: 0,
            },
            teller: None,
            cells,
        }
    }
}

struct Output {
    ready: bool,
    mode: u32,
    screen: Screen,
}

/// Una consola: la pantalla y el teclado que comparten los procesos unidos a ella.
pub struct Console {
    /// Cero es la principal.
    id: u32,
    output: Mutex<Output>,
    title: Mutex<Vec<u16>>,
    /// La ventana en la que se ve, o cero.
    window: AtomicU32,
    pub input: Input,
    /// Solo en las virtuales.
    outbox: Option<Outbox>,
}

static MAIN: Console = Console {
    id: 0,
    output: Mutex::new(Output {
        ready: false,
        mode: DEFAULT_OUTPUT,
        screen: Screen::new(Cells::First(&raw mut FIRST_CELLS)),
    }),
    title: Mutex::new(Vec::new()),
    window: AtomicU32::new(0),
    input: Input::new(),
    outbox: None,
};

/// La consola principal, o una con ventana, que dura lo que alguien la use.
#[derive(Clone)]
pub struct Shared(Option<Arc<Console>>);

impl Shared {
    pub const MAIN: Self = Self(None);
}

impl Deref for Shared {
    type Target = Console;
    fn deref(&self) -> &Console {
        self.0.as_deref().unwrap_or(&MAIN)
    }
}

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// Las que tienen ventana, o la van a tener.
static OTHERS: Mutex<Vec<Weak<Console>>> = Mutex::new(Vec::new());

/// Una consola nueva, que verá quien abra su ventana.
pub fn create() -> Shared {
    /// Lo que mide mientras no hay ventana.
    const SIZE: (usize, usize) = (100, 30);
    create_with(SIZE, None)
}

fn create_with((cols, rows): (usize, usize), outbox: Option<Outbox>) -> Shared {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let cells = Cells::Own(alloc::vec![[Cell::EMPTY; MAX_COLS]; MAX_ROWS]);
    let mut screen = Screen::new(cells);
    screen.remembers = true;
    screen.resize(cols.clamp(1, MAX_COLS), rows.clamp(1, MAX_ROWS));
    screen.teller = outbox.is_some().then(Teller::new);
    let console = Arc::new(Console {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        output: Mutex::new(Output {
            ready: true,
            mode: DEFAULT_OUTPUT,
            screen,
        }),
        title: Mutex::new(Vec::new()),
        window: AtomicU32::new(0),
        input: Input::new(),
        outbox,
    });
    let mut others = OTHERS.lock();
    others.retain(|other| other.strong_count() > 0);
    others.push(Arc::downgrade(&console));
    Shared(Some(console))
}

pub fn find(id: u32) -> Option<Shared> {
    let others = OTHERS.lock();
    let mut others = others.iter().filter_map(Weak::upgrade);
    let found = others.find(|other| other.id == id)?;
    Some(Shared(Some(found)))
}

/// Un proceso unido a esta consola ha terminado. Si era el último, su ventana se cierra.
pub fn process_ended(console: &Shared) {
    pseudo::end_if_empty(console);
    let window = console.window.load(Ordering::Relaxed);
    if window != 0 && process::on_console(console).is_empty() {
        let _ = window::post(window, ENDED, 0, 0);
    }
}

/// Activa la salida por pantalla. Si el formato no es RGB de 32 bits, la
/// consola sigue solo por el puerto serie.
pub fn init(fb: &Framebuffer) {
    if fb.bpp != 32 || fb.memory_model != MODEL_RGB {
        return;
    }
    let console = &mut *MAIN.output.lock();
    let screen = &mut console.screen;
    screen.address = fb.address;
    screen.pitch = fb.pitch as usize;
    screen.shifts = [fb.red_mask_shift, fb.green_mask_shift, fb.blue_mask_shift];
    screen.cols = (fb.width as usize / CELL_W).min(MAX_COLS);
    screen.rows = (fb.height as usize / CELL_H).min(MAX_ROWS);

    let background = screen.native(PALETTE[0]);
    for y in 0..fb.height as usize {
        for x in 0..fb.width as usize {
            // SAFETY: (x, y) está dentro de las dimensiones del framebuffer.
            unsafe { screen.put_pixel(x, y, background) };
        }
    }
    console.ready = screen.cols > 0 && screen.rows > 0;
}

pub fn is_ready() -> bool {
    MAIN.output.lock().ready
}

/// Deja de escribir en la pantalla: lo dibujado queda en memoria y el escritorio
/// lo recoge con `copy_to`.
pub fn draw_in_memory(width: usize, height: usize) {
    let mut console = MAIN.output.lock();
    let screen = &mut console.screen;
    screen.shifts = [16, 8, 0];
    screen.pixels = alloc::vec![PALETTE[0]; width * height];
    screen.address = screen.pixels.as_mut_ptr().cast();
    screen.pitch = width * 4;
    screen.redraw();
    screen.show_cursor();
}

impl Screen {
    /// Lo vuelve a dibujar todo, menos el cursor.
    fn redraw(&mut self) {
        for y in 0..self.rows {
            let line = self.first_line() + y;
            match line.checked_sub(self.forgotten + self.history.len()) {
                Some(row) => (0..self.cols).for_each(|col| self.draw_cell(col, row, 0)),
                None => {
                    for col in 0..self.cols {
                        self.paint((col, y), self.at((line, col)), 0);
                    }
                }
            }
        }
    }

    /// La primera línea que se ve.
    fn first_line(&self) -> usize {
        self.forgotten + self.history.len() - self.back
    }

    /// Lo que hay en una línea de las que se recuerdan o de las de la pantalla.
    fn at(&self, (line, col): Place) -> Cell {
        let Some(line) = line.checked_sub(self.forgotten) else {
            return Cell::EMPTY;
        };
        match line.checked_sub(self.history.len()) {
            None => self.history[line].get(col).copied(),
            Some(row) => self.cells.get(row).map(|row| row[col]),
        }
        .unwrap_or(Cell::EMPTY)
    }

    /// Cambia de tamaño. Lo escrito se queda donde está, y si no cabe, sube.
    fn resize(&mut self, cols: usize, rows: usize) {
        let (old_cols, old_rows) = (self.cols, self.rows);
        self.cursor = None;
        let risen = (self.row + 1).saturating_sub(rows);
        for row in 0..risen {
            if self.normal.is_none() {
                self.remember(row);
            }
        }
        self.cells[..old_rows].rotate_left(risen);
        for (row, cells) in self.cells.iter_mut().enumerate() {
            let kept = if row + risen < old_rows { old_cols } else { 0 };
            cells[kept.min(cols)..].fill(Cell::EMPTY);
        }
        self.row -= risen;
        self.scrolled += risen;
        self.col = self.col.min(cols);
        (self.cols, self.rows) = (cols, rows);
        (self.region, self.back, self.selection) = ((0, 0), 0, None);
        if self.teller.is_some() {
            return;
        }
        let (width, height) = (cols * CELL_W, rows * CELL_H);
        self.pixels = alloc::vec![PALETTE[0]; width * height];
        self.address = self.pixels.as_mut_ptr().cast();
        self.pitch = width * 4;
        self.redraw();
        self.show_cursor();
    }

    /// Guarda una línea que va a desaparecer por arriba.
    fn remember(&mut self, row: usize) {
        if !self.remembers {
            return;
        }
        let line = &self.cells[row][..self.cols];
        let blank = line.iter().rev().take_while(|&&cell| cell == Cell::EMPTY);
        let length = line.len() - blank.count();
        self.history.push_back(line[..length].into());
        if self.history.len() > MAX_HISTORY {
            self.history.pop_front();
            self.forgotten += 1;
        }
        if self.back > 0 {
            // Lo que se está mirando no se mueve.
            self.back = (self.back + 1).min(self.history.len());
        }
    }

    /// Mira más atrás, o más adelante si es negativo.
    fn look(&mut self, lines: i32) {
        let back = self.back.saturating_add_signed(lines as isize);
        let back = back.min(self.history.len());
        if back != self.back {
            self.hide_cursor();
            self.back = back;
            self.redraw();
            self.show_cursor();
        }
    }

    fn select(&mut self, selection: Option<(Place, Place)>) {
        if selection != self.selection {
            self.hide_cursor();
            self.selection = selection;
            self.redraw();
            self.show_cursor();
        }
    }

    fn is_selected(&self, place: Place) -> bool {
        self.selection
            .is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&place))
    }

    /// El texto marcado. Las líneas llenas siguen en la siguiente.
    fn selected(&self) -> String {
        let mut text = String::new();
        let Some((a, b)) = self.selection else {
            return text;
        };
        let (start, end) = (a.min(b), a.max(b));
        for line in start.0..=end.0 {
            let first = if line == start.0 { start.1 } else { 0 };
            let last = if line == end.0 { end.1 } else { self.cols - 1 };
            let cells = (first..=last).map(|col| self.at((line, col)).c);
            let row: String = cells.collect();
            let is_full = last + 1 == self.cols && !row.ends_with(' ');
            text.push_str(row.trim_end());
            if line < end.0 && !is_full {
                text.push_str("\r\n");
            }
        }
        text
    }

    /// Un color en el formato del framebuffer.
    fn native(&self, color: u32) -> u32 {
        let [red, green, blue] = self.shifts;
        (color >> 16 & 0xFF) << red | (color >> 8 & 0xFF) << green | (color & 0xFF) << blue
    }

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

    fn set_cell(&mut self, col: usize, row: usize, cell: Cell) {
        if self.cells[row][col] != cell {
            self.cells[row][col] = cell;
            self.draw_cell(col, row, 0);
        }
    }

    /// Dibuja una celda, con las últimas filas del revés si está el cursor.
    fn draw_cell(&mut self, col: usize, row: usize, cursor_height: usize) {
        let y = row + self.back;
        if y < self.rows {
            self.paint((col, y), self.cells[row][col], cursor_height);
        }
    }

    fn paint(&mut self, (col, y): (usize, usize), cell: Cell, cursor_height: usize) {
        if self.teller.is_some() {
            return; // las dibuja el terminal que la enseña
        }
        let (left, top) = ((col * CELL_W) as i32, (y * CELL_H) as i32);
        let area = Rect::sized(left, top, CELL_W as i32, CELL_H as i32);
        self.changed = self.changed.union(&area);
        let (fg, bg) = match self.is_selected((self.first_line() + y, col)) {
            true => (cell.bg, cell.fg),
            false => (cell.fg, cell.bg),
        };
        for (dy, row) in letters::shape(cell.c).into_iter().enumerate() {
            let inverted = dy + cursor_height >= CELL_H;
            for (dx, covered) in row.into_iter().enumerate() {
                let covered = if inverted { 255 - covered } else { covered };
                let color = self.native(mix(fg, bg, covered));
                // SAFETY: col < cols e y < rows, calculados según el tamaño.
                unsafe { self.put_pixel(col * CELL_W + dx, top as usize + dy, color) };
            }
        }
    }

    fn hide_cursor(&mut self) {
        if let Some((col, row)) = self.cursor.take() {
            self.draw_cell(col, row, 0);
        }
    }

    fn show_cursor(&mut self) {
        if self.cursor_visible {
            let at = (self.col.min(self.cols - 1), self.row);
            let height = (CELL_H * self.cursor_size as usize / 100).clamp(2, CELL_H);
            self.draw_cell(at.0, at.1, height);
            self.cursor = Some(at);
        }
    }

    /// Celda con el color actual.
    fn cell(&self, c: char) -> Cell {
        let (fg, bg) = match self.reversed {
            true => (self.bg, self.fg),
            false => (self.fg, self.bg),
        };
        Cell { c, fg, bg }
    }

    fn set_attribute(&mut self, attribute: u16) {
        let cell = Cell::new(' ', attribute & 0xFF);
        (self.fg, self.bg) = (cell.fg, cell.bg);
        self.reversed = attribute & REVERSED != 0;
    }

    fn newline(&mut self) {
        let (top, bottom) = self.limits();
        if self.row != bottom {
            self.row = (self.row + 1).min(self.rows - 1);
            return;
        }
        if (top, bottom) == (0, self.rows - 1) {
            self.scrolled += 1;
            if self.normal.is_none() {
                self.remember(0);
            }
        }
        self.scroll(top, 1, true);
    }

    fn limits(&self) -> (usize, usize) {
        match self.region {
            (_, 0) => (0, self.rows - 1),
            region => region,
        }
    }

    /// Sube o baja las filas desde `top` hasta el final de la zona.
    fn scroll(&mut self, top: usize, count: usize, up: bool) {
        let bottom = self.limits().1;
        if top > bottom {
            return;
        }
        let empty = self.cell(' ');
        let count = count.min(bottom + 1 - top);
        let move_row = |screen: &mut Self, row: usize| {
            let from = match up {
                true => Some(row + count).filter(|&from| from <= bottom),
                false => row.checked_sub(count).filter(|&from| from >= top),
            };
            for col in 0..screen.cols {
                let cell = from.map_or(empty, |from| screen.cells[from][col]);
                screen.set_cell(col, row, cell);
            }
        };
        match up {
            true => (top..=bottom).for_each(|row| move_row(self, row)),
            false => (top..=bottom).rev().for_each(|row| move_row(self, row)),
        }
    }

    /// Cambia entre la pantalla normal y la alternativa, que empieza vacía.
    fn alternate(&mut self, on: bool) {
        if on && self.normal.is_none() {
            let rows = self.cells[..self.rows].iter();
            let cells = rows.flat_map(|row| &row[..self.cols]).copied().collect();
            self.normal = Some(Normal {
                cells,
                cols: self.cols,
                cursor: (self.col, self.row),
            });
            self.erase(0, self.cols * self.rows);
        } else if !on && let Some(normal) = self.normal.take() {
            // Puede haber cambiado de tamaño mientras tanto.
            for at in 0..self.cols * self.rows {
                let (col, row) = (at % self.cols, at / self.cols);
                let old = (col < normal.cols).then(|| normal.cells.get(row * normal.cols + col));
                let cell = old.flatten().copied().unwrap_or(Cell::EMPTY);
                self.set_cell(col, row, cell);
            }
            self.col = normal.cursor.0.min(self.cols);
            self.row = normal.cursor.1.min(self.rows - 1);
        }
    }

    fn put_char(&mut self, c: char, mode: u32) {
        if mode & VIRTUAL_OUTPUT != 0 {
            if c == '\x1B' && self.escape.state == EscapeState::None {
                self.catch_up();
            }
            if self.escape(c) {
                self.tell_escape(c);
                return;
            }
        }
        if mode & PROCESSED_OUTPUT != 0 {
            match c {
                '\n' => {
                    self.catch_up();
                    let returns = mode & NO_AUTO_RETURN == 0;
                    if returns {
                        self.col = 0;
                    }
                    self.newline();
                    return self.tell_control(if returns { "\r\n" } else { "\n" });
                }
                '\r' => {
                    self.catch_up();
                    self.col = 0;
                    return self.tell_control("\r");
                }
                '\t' => {
                    let next = (self.col / 8 + 1) * 8;
                    while self.col < next.min(self.cols) {
                        self.tell_char(' ', false);
                        self.set_cell(self.col, self.row, self.cell(' '));
                        self.col += 1;
                    }
                    return;
                }
                '\x08' => {
                    self.col = self.col.saturating_sub(1);
                    return;
                }
                '\x07' => return self.tell_control("\x07"),
                _ => {}
            }
        }
        let mut wraps = false;
        if self.col >= self.cols {
            if mode & WRAP_OUTPUT != 0 {
                self.col = 0;
                self.newline();
                wraps = true;
            } else {
                self.col = self.cols - 1;
            }
        }
        self.tell_char(c, wraps);
        self.set_cell(self.col, self.row, self.cell(c));
        self.col += 1;
    }

    /// Interpreta las secuencias de escape. Devuelve si el carácter era de una.
    fn escape(&mut self, c: char) -> bool {
        match self.escape.state {
            EscapeState::None => {
                if c != '\x1B' {
                    return false;
                }
                self.escape.state = EscapeState::Start;
            }
            EscapeState::Start => {
                self.escape.state = EscapeState::None;
                match c {
                    '[' => {
                        self.escape = Escape {
                            state: EscapeState::Control,
                            prefix: '\0',
                            numbers: [0; 16],
                            count: 0,
                        }
                    }
                    ']' => self.escape.state = EscapeState::Text,
                    'P' | 'X' | '^' | '_' => self.escape.state = EscapeState::LongText,
                    '(' | ')' | '#' => self.escape.state = EscapeState::Skip,
                    '7' => self.saved = (self.col, self.row),
                    '8' => (self.col, self.row) = self.saved,
                    'D' => self.newline(),
                    'E' => {
                        self.col = 0;
                        self.newline();
                    }
                    'M' if self.row == self.limits().0 => self.scroll(self.row, 1, false),
                    'M' => self.row = self.row.saturating_sub(1),
                    'c' => {
                        self.set_attribute(DEFAULT_ATTRIBUTE);
                        self.erase(0, self.cols * self.rows);
                        (self.col, self.row) = (0, 0);
                    }
                    _ => {}
                }
            }
            EscapeState::Skip => self.escape.state = EscapeState::None,
            EscapeState::Text if c == '\x07' => self.escape.state = EscapeState::None,
            EscapeState::Text | EscapeState::LongText => {
                if c == '\x1B' {
                    self.escape.state = EscapeState::Skip;
                }
            }
            EscapeState::Control => {
                let last = self.escape.count.min(15);
                match c {
                    '0'..='9' => {
                        let number = &mut self.escape.numbers[last];
                        *number = number
                            .saturating_mul(10)
                            .saturating_add(c as u16 - '0' as u16);
                    }
                    ';' | ':' => self.escape.count += 1,
                    '<'..='?' => self.escape.prefix = c,
                    '@'..='~' => {
                        self.escape.state = EscapeState::None;
                        self.control(c);
                    }
                    _ => {}
                }
            }
        }
        true
    }

    /// Ejecuta una secuencia `ESC [ … letra`.
    fn control(&mut self, command: char) {
        let numbers = self.escape.numbers;
        let first = numbers[0] as usize;
        let count = first.max(1);
        let (last_col, last_row) = (self.cols - 1, self.rows - 1);
        let col = self.col.min(last_col);
        let here = self.row * self.cols + col;
        let line = self.row * self.cols;
        match (self.escape.prefix, command) {
            ('?', 'h' | 'l') => match numbers[0] {
                25 => self.cursor_visible = command == 'h',
                47 | 1047 | 1049 => self.alternate(command == 'h'),
                _ => {}
            },
            ('\0', 'm') => self.style(),
            ('\0', 'A') => self.row = self.row.saturating_sub(count),
            ('\0', 'B') => self.row = (self.row + count).min(last_row),
            ('\0', 'C') => self.col = (col + count).min(last_col),
            ('\0', 'D') => self.col = col.saturating_sub(count),
            ('\0', 'E') => (self.col, self.row) = (0, (self.row + count).min(last_row)),
            ('\0', 'F') => (self.col, self.row) = (0, self.row.saturating_sub(count)),
            ('\0', 'G') => self.col = (count - 1).min(last_col),
            ('\0', 'd') => self.row = (count - 1).min(last_row),
            ('\0', 'H' | 'f') => {
                self.row = (count - 1).min(last_row);
                self.col = (numbers[1].max(1) as usize - 1).min(last_col);
            }
            ('\0', 'J') => match first {
                0 => self.erase(here, self.cols * self.rows),
                1 => self.erase(0, here + 1),
                _ => {
                    self.erase(0, self.cols * self.rows);
                    if first == 3 {
                        self.look(i32::MIN);
                        self.forgotten += self.history.len();
                        self.history.clear();
                    }
                }
            },
            ('\0', 'K') => match first {
                0 => self.erase(here, line + self.cols),
                1 => self.erase(line, here + 1),
                _ => self.erase(line, line + self.cols),
            },
            ('\0', 'X') => self.erase(here, (here + count).min(line + self.cols)),
            ('\0', 'P') => self.shift(col, count, true),
            ('\0', '@') => self.shift(col, count, false),
            ('\0', 'S') => self.scroll(self.limits().0, count, true),
            ('\0', 'T') => self.scroll(self.limits().0, count, false),
            ('\0', 'L' | 'M') if (self.limits().0..=self.limits().1).contains(&self.row) => {
                self.scroll(self.row, count, command == 'M');
                self.col = 0;
            }
            ('\0', 'r') => {
                let bottom = match numbers[1] as usize {
                    0 => last_row,
                    bottom => (bottom - 1).min(last_row),
                };
                if count - 1 < bottom {
                    self.region = (count - 1, bottom);
                    (self.col, self.row) = (0, 0);
                }
            }
            // Preguntas: la respuesta llega como si se tecleara.
            ('\0', 'n') if first == 5 => self.answers.push_str("\x1B[0n"),
            ('\0', 'n') if first == 6 => {
                let answer = alloc::format!("\x1B[{};{}R", self.row + 1, col + 1);
                self.answers.push_str(&answer);
            }
            ('\0', 'c') if first == 0 => self.answers.push_str("\x1B[?61;22c"),
            ('\0', 's') => self.saved = (self.col, self.row),
            ('\0', 'u') => (self.col, self.row) = self.saved,
            _ => {}
        }
    }

    /// Quita o mete celdas en la línea del cursor.
    fn shift(&mut self, col: usize, count: usize, remove: bool) {
        let (row, cols) = (self.row, self.cols);
        let old = self.cells[row];
        for at in col..cols {
            let from = match remove {
                true => Some(at + count).filter(|&from| from < cols),
                false => at.checked_sub(count).filter(|&from| from >= col),
            };
            let cell = from.map_or(self.cell(' '), |from| old[from]);
            self.set_cell(at, row, cell);
        }
    }

    fn erase(&mut self, start: usize, end: usize) {
        let cell = self.cell(' ');
        for at in start..end {
            self.set_cell(at % self.cols, at / self.cols, cell);
        }
    }

    /// Colores y estilos: `ESC [ … m`.
    fn style(&mut self) {
        /// Los ocho colores de un terminal, en el orden de los de la consola.
        const ORDER: [usize; 8] = [0, 4, 2, 6, 1, 5, 3, 7];
        let numbers = self.escape.numbers;
        let count = self.escape.count.min(15) + 1;
        let mut at = 0;
        while at < count {
            let number = numbers[at] as usize;
            match number {
                0 => self.set_attribute(DEFAULT_ATTRIBUTE),
                1 => {
                    if let Some(i) = PALETTE[..7].iter().position(|&c| c == self.fg) {
                        self.fg = PALETTE[i + 8];
                    } else if self.fg == PALETTE[7] {
                        self.fg = PALETTE[15];
                    }
                }
                7 => self.reversed = true,
                27 => self.reversed = false,
                30..=37 => self.fg = PALETTE[ORDER[number - 30]],
                40..=47 => self.bg = PALETTE[ORDER[number - 40]],
                90..=97 => self.fg = PALETTE[ORDER[number - 90] + 8],
                100..=107 => self.bg = PALETTE[ORDER[number - 100] + 8],
                39 => self.fg = PALETTE[7],
                49 => self.bg = PALETTE[0],
                38 | 48 => {
                    let (color, used) = match numbers.get(at + 1) {
                        Some(5) if at + 2 < 16 => {
                            let index = numbers[at + 2] as usize;
                            let color = match index {
                                0..8 => PALETTE[ORDER[index]],
                                8..16 => PALETTE[ORDER[index - 8] + 8],
                                16..232 => {
                                    let level = |n: usize| match n % 6 {
                                        0 => 0,
                                        n => 55 + 40 * n as u32,
                                    };
                                    let index = index - 16;
                                    level(index / 36) << 16 | level(index / 6) << 8 | level(index)
                                }
                                _ => (8 + 10 * (index.min(255) as u32 - 232)) * 0x01_0101,
                            };
                            (color, 2)
                        }
                        Some(2) if at + 4 < 16 => {
                            let part = |i: usize| (numbers[at + i] as u32).min(255);
                            (part(2) << 16 | part(3) << 8 | part(4), 4)
                        }
                        _ => return,
                    };
                    match number {
                        38 => self.fg = color,
                        _ => self.bg = color,
                    }
                    at += used;
                }
                _ => {}
            }
            at += 1;
        }
    }
}

impl Output {
    fn write(&mut self, text: &str, mode: u32) {
        if self.screen.teller.is_none() {
            serial::write_str(text);
        }
        if self.ready {
            self.screen.hide_cursor();
            text.chars().for_each(|c| self.screen.put_char(c, mode));
            self.screen.show_cursor();
        }
    }
}

impl Write for Output {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.write(s, DEFAULT_OUTPUT);
        Ok(())
    }
}

/// Escribe en la consola principal.
pub fn print(args: fmt::Arguments) {
    let mut output = MAIN.output.lock();
    // `write_str` nunca falla.
    let _ = output.write_fmt(args);
    MAIN.show(output);
}

/// Deja la consola principal como al arrancar, para el siguiente programa.
pub fn reset() {
    MAIN.reset();
    MAIN.input.reset();
}

impl Console {
    /// Suelta la pantalla y avisa al escritorio de lo que ha cambiado. No antes: el
    /// escritorio toma los dos cerrojos en el otro orden.
    fn show(&self, mut output: MutexGuard<Output>) {
        let changed = core::mem::take(&mut output.screen.changed);
        let in_memory = !output.screen.pixels.is_empty();
        let answers = core::mem::take(&mut output.screen.answers);
        output.screen.catch_up();
        if let (Some(outbox), Some(teller)) = (&self.outbox, &mut output.screen.teller)
            && !teller.text.is_empty()
        {
            outbox.add(&teller.text);
            teller.text.clear();
        }
        drop(output);
        if !answers.is_empty() {
            self.input.answer(&answers);
        }
        if let Some(outbox) = &self.outbox {
            return outbox.wait_room();
        }
        if !in_memory || changed.is_empty() {
            return;
        }
        match self.id {
            0 => desktop::damage(changed),
            _ => window::console_changed(self.window(), &changed),
        }
    }

    /// Copia una zona en el lienzo del escritorio, con su esquina en `corner`.
    pub fn copy_to(&self, canvas: &mut desktop::Canvas, corner: (i32, i32), area: &Rect) {
        let output = self.output.lock();
        let screen = &output.screen;
        let width = (screen.pitch / 4) as i32;
        if width == 0 {
            return;
        }
        let height = (screen.pixels.len() / width as usize) as i32;
        let area = area.intersect(&Rect::sized(corner.0, corner.1, width, height));
        if !area.is_empty() {
            canvas.copy(&screen.pixels, width, corner, &area);
        }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn window(&self) -> u32 {
        self.window.load(Ordering::Relaxed)
    }

    /// Dice en qué ventana se ve. Solo puede ser en una.
    pub fn set_window(&self, window: u32) -> Result<(), Status> {
        let free = self
            .window
            .compare_exchange(0, window, Ordering::Relaxed, Ordering::Relaxed);
        free.map(drop).map_err(|_| Status::ACCESS_DENIED)
    }

    /// Cambia su tamaño y se lo cuenta al programa, como si fuera una tecla más.
    pub fn resize(&self, cols: usize, rows: usize) -> Result<(), Status> {
        const SIZE_CHANGED: u16 = 4;
        if self.id == 0 {
            return Err(Status::NOT_SUPPORTED);
        }
        let least = if self.outbox.is_some() {
            (1, 1)
        } else {
            (8, 2)
        };
        let (cols, rows) = (cols.clamp(least.0, MAX_COLS), rows.clamp(least.1, MAX_ROWS));
        let mut output = self.output.lock();
        if (cols, rows) == (output.screen.cols, output.screen.rows) {
            return Ok(());
        }
        output.screen.resize(cols, rows);
        output.screen.tell_all();
        self.show(output);
        self.input.add(&[InputRecord {
            kind: SIZE_CHANGED,
            // Donde va si es una tecla están aquí las dos medidas.
            down: (rows as u32) << 16 | cols as u32,
            ..InputRecord::default()
        }]);
        Ok(())
    }

    /// Mira líneas anteriores, o posteriores si es negativo.
    pub fn look(&self, lines: i32) {
        let mut output = self.output.lock();
        output.screen.look(lines);
        self.show(output);
    }

    /// Marca texto desde la celda que se diga, o desde donde ya se empezó.
    pub fn select(&self, (col, y): (usize, usize), extend: bool) {
        let mut output = self.output.lock();
        let screen = &mut output.screen;
        let line = screen.first_line() + y.min(screen.rows - 1);
        let place = (line, col.min(screen.cols - 1));
        let start = screen.selection.filter(|_| extend);
        let start = start.map_or(place, |(start, _)| start);
        screen.select(Some((start, place)));
        self.show(output);
    }

    pub fn unselect(&self) {
        let mut output = self.output.lock();
        output.screen.select(None);
        self.show(output);
    }

    pub fn selected(&self) -> String {
        self.output.lock().screen.selected()
    }

    /// Escribe el texto de un programa.
    pub fn write(&self, text: &str) {
        let mut output = self.output.lock();
        let mode = output.mode;
        output.write(text, mode);
        self.show(output);
    }

    /// Escribe lo que se teclea.
    pub fn echo(&self, units: &[u16]) {
        self.write(&String::from_utf16_lossy(units));
    }

    pub fn mode(&self) -> u32 {
        self.output.lock().mode
    }

    pub fn set_mode(&self, mode: u32) {
        self.output.lock().mode = mode;
    }

    /// Deja el modo y los colores como al arrancar.
    fn reset(&self) {
        let mut output = self.output.lock();
        output.mode = DEFAULT_OUTPUT;
        let ready = output.ready;
        let screen = &mut output.screen;
        screen.set_attribute(DEFAULT_ATTRIBUTE);
        screen.escape.state = EscapeState::None;
        if ready {
            screen.hide_cursor();
            screen.alternate(false);
            screen.show_cursor();
        }
        screen.region = (0, 0);
        (screen.cursor_visible, screen.cursor_size) = (true, 25);
        self.show(output);
    }

    pub fn info(&self) -> ScreenInfo {
        let output = self.output.lock();
        let screen = &output.screen;
        let reversed = if screen.reversed { REVERSED } else { 0 };
        ScreenInfo {
            // Sin pantalla se dan las medidas clásicas.
            columns: if output.ready { screen.cols } else { 80 } as u16,
            rows: if output.ready { screen.rows } else { 25 } as u16,
            column: screen.col.min(screen.cols.saturating_sub(1)) as u16,
            row: screen.row as u16,
            attribute: nearest(screen.fg) | nearest(screen.bg) << 4 | reversed,
            cursor_size: screen.cursor_size,
            cursor_visible: screen.cursor_visible as u32,
        }
    }

    /// Cambia algo de la pantalla sin escribir texto.
    fn change<T>(
        &self,
        action: impl FnOnce(&mut Screen) -> Result<T, Status>,
    ) -> Result<T, Status> {
        let mut output = self.output.lock();
        if !output.ready {
            return Err(Status::NOT_SUPPORTED);
        }
        output.screen.hide_cursor();
        let result = action(&mut output.screen);
        output.screen.show_cursor();
        self.show(output);
        result
    }

    pub fn set_position(&self, col: u16, row: u16) -> Result<(), Status> {
        self.change(|screen| {
            let (col, row) = (col as usize, row as usize);
            if col >= screen.cols || row >= screen.rows {
                return Err(Status::INVALID_PARAMETER);
            }
            (screen.col, screen.row) = (col, row);
            Ok(())
        })
    }

    pub fn set_attribute(&self, attribute: u16) {
        self.output.lock().screen.set_attribute(attribute);
    }

    pub fn set_cursor(&self, size: u16, visible: bool) -> Result<(), Status> {
        if !(1..=100).contains(&size) {
            return Err(Status::INVALID_PARAMETER);
        }
        self.change(|screen| {
            (screen.cursor_size, screen.cursor_visible) = (size, visible);
            Ok(())
        })
    }

    pub fn read_cells(&self, col: u16, row: u16, count: usize) -> Result<Vec<CharInfo>, Status> {
        self.change(|screen| {
            let range = cells(screen, col, row, count);
            let read = |at: usize| {
                let cell = &screen.cells[at / screen.cols][at % screen.cols];
                CharInfo {
                    character: cell.c as u32 as u16,
                    attribute: cell.attribute(),
                }
            };
            Ok(range.map(read).collect())
        })
    }

    pub fn write_cells(&self, col: u16, row: u16, new: &[CharInfo]) -> Result<usize, Status> {
        self.change(|screen| {
            let range = cells(screen, col, row, new.len());
            let count = range.len();
            for (at, cell) in range.zip(new) {
                let c = char::from_u32(cell.character as u32);
                let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
                let c = if c == '\0' { ' ' } else { c };
                let cell = Cell::new(c, cell.attribute);
                let (col, row) = (at % screen.cols, at / screen.cols);
                if screen.cells[row][col] != cell {
                    screen.set_cell(col, row, cell);
                    screen.tell_cell(col, row);
                }
            }
            Ok(count)
        })
    }

    pub fn title(&self) -> Vec<u16> {
        self.title.lock().clone()
    }

    pub fn set_title(&self, title: Vec<u16>) {
        if self.outbox.is_some() {
            let mut output = self.output.lock();
            output.screen.tell_title(&String::from_utf16_lossy(&title));
            self.show(output);
        }
        *self.title.lock() = title;
        let window = self.window();
        if window != 0 {
            let _ = window::post(window, TITLE_CHANGED, 0, 0);
        }
    }

    /// Da por terminada una línea. Por el puerto serie solo sale ahora, entera.
    pub fn finish_line(&self, line: &[u16]) {
        serial::write_str(&visible(line));
        self.write("\n");
    }
}

/// Celdas seguidas desde una posición, saltando de línea al llegar al borde.
fn cells(screen: &Screen, col: u16, row: u16, count: usize) -> core::ops::Range<usize> {
    let start = row as usize * screen.cols + (col as usize).min(screen.cols);
    let total = screen.cols * screen.rows;
    start.min(total)..start.saturating_add(count).min(total)
}

/// Una línea que se está escribiendo y se redibuja con cada tecla.
pub struct Line {
    col: usize,
    row: usize,
    /// Valor de `scrolled` cuando la línea empezaba en `row`.
    scrolled: usize,
    drawn: usize,
}

impl Line {
    /// Empieza donde esté el cursor, detrás de lo que ya haya escrito.
    pub fn begin(console: &Console, initial: &[u16]) -> Self {
        let output = console.output.lock();
        let screen = &output.screen;
        let drawn = visible(initial).chars().count();
        let at = (screen.row * screen.cols + screen.col).saturating_sub(drawn);
        let cols = screen.cols.max(1);
        Self {
            col: at % cols,
            row: at / cols,
            scrolled: screen.scrolled,
            drawn,
        }
    }

    pub fn draw(&mut self, console: &Console, line: &[u16], cursor: usize) {
        let mut output = console.output.lock();
        if !output.ready {
            return;
        }
        let mode = PROCESSED_OUTPUT | WRAP_OUTPUT;
        let text = visible(line);
        let length = text.chars().count();
        let screen = &mut output.screen;
        screen.hide_cursor();
        self.go_to(screen, 0);
        text.chars().for_each(|c| screen.put_char(c, mode));
        (length..self.drawn).for_each(|_| screen.put_char(' ', mode));
        self.drawn = length;
        self.go_to(screen, visible(&line[..cursor]).chars().count());
        screen.show_cursor();
        console.show(output);
    }

    /// Lleva el cursor a una posición de la línea, aunque la pantalla haya subido.
    fn go_to(&self, screen: &mut Screen, offset: usize) {
        let start = self.row * screen.cols + self.col + offset;
        let risen = (screen.scrolled - self.scrolled) * screen.cols;
        let at = start.saturating_sub(risen);
        (screen.col, screen.row) = (at % screen.cols, at / screen.cols);
        // Justo al llenar la última línea, el salto aún no se ha dado.
        if screen.row >= screen.rows {
            (screen.col, screen.row) = (screen.cols, screen.rows - 1);
        }
    }
}

/// Los caracteres de control se ven como `^Z`.
fn visible(units: &[u16]) -> String {
    let mut text = String::new();
    for c in char::decode_utf16(units.iter().copied()) {
        match c.unwrap_or(char::REPLACEMENT_CHARACTER) {
            c @ '\0'..' ' => {
                text.push('^');
                text.push((c as u8 + 64) as char);
            }
            c => text.push(c),
        }
    }
    text
}

/// Procesador que está dando el último mensaje, más uno. Cero si todo va bien.
static PANICKING: AtomicU32 = AtomicU32::new(0);

pub fn panicking() -> bool {
    PANICKING.load(Ordering::Relaxed) != 0
}

/// ¿Es este procesador el que está dando el último mensaje?
pub fn panicking_here() -> bool {
    PANICKING.load(Ordering::Relaxed) == processor::index() as u32 + 1
}

/// Deja la consola lista para el último mensaje: para todo lo demás, incluidos los otros
/// procesadores, y le quita el cerrojo a quien lo tuviera. Si ya se estaba en ello,
/// detiene la CPU.
///
/// # Safety
/// Ningún otro hilo puede volver a ejecutarse.
pub unsafe fn enter_panic() {
    cpu::disable_interrupts();
    let this = processor::index() as u32 + 1;
    let first = PANICKING.compare_exchange(0, this, Ordering::AcqRel, Ordering::Relaxed);
    if first.is_err() {
        processor::halt();
    }
    processor::halt_others();
    unsafe { MAIN.output.force_unlock() };
    // El escritorio ya no funciona: el mensaje va directo a la pantalla.
    let mut console = MAIN.output.lock();
    let screen = &mut console.screen;
    if let Some(fb) = limine::framebuffer().filter(|_| !screen.pixels.is_empty()) {
        core::mem::forget(core::mem::take(&mut screen.pixels));
        screen.address = fb.address;
        screen.pitch = fb.pitch as usize;
        screen.shifts = [fb.red_mask_shift, fb.green_mask_shift, fb.blue_mask_shift];
        screen.redraw();
    }
}

#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => {
        $crate::console::print(format_args!("{}\n", format_args!($($arg)*)))
    };
}
