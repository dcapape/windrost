//! Text consoles, with a copy through the serial port.
//!
//! The main one takes up the whole screen, below the windows. The others are each seen in their
//! own, which belongs to `consola.exe`; the letters are still drawn by the kernel.

pub mod pages;
mod pseudo;

use crate::arch::{cpu, processor};
use crate::limine::Framebuffer;
use crate::sync::{Mutex, MutexGuard};
use crate::terminal::Input;
use crate::{desktop, display, letters, process, window};
use crate::{report, serial};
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

pub use pages::Page;
pub use pseudo::Pseudo;
use pseudo::{Outbox, Teller};

pub const CELL_W: usize = letters::WIDTH;
pub const CELL_H: usize = letters::HEIGHT;
const MAX_COLS: usize = 240;
const MAX_ROWS: usize = 135;
const MODEL_RGB: u8 = 1;
/// Lines remembered of those that have already scrolled up, in consoles that have a window.
const MAX_HISTORY: usize = 3000;

/// The console's 16 colors: normal background and text, and the rest.
const PALETTE: [u32; 16] = [
    0x101830, 0x3465C8, 0x2FA84F, 0x3A9FD0, 0xC83C3C, 0x9A4FB0, 0xC8A032, 0xE6E6E6, 0x7A8194,
    0x6C9CFF, 0x5CE07A, 0x6CE0E8, 0xFF6C6C, 0xE07CE8, 0xFFE27A, 0xFFFFFF,
];
const DEFAULT_ATTRIBUTE: u16 = 0x07;
/// Attributes that are not colors.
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

/// The closest console color.
fn nearest(color: u32) -> u16 {
    let distance = |other: u32| -> i32 {
        let part = |shift: u32| (color >> shift & 0xFF) as i32 - (other >> shift & 0xFF) as i32;
        [16, 8, 0].map(|shift| part(shift).pow(2)).iter().sum()
    };
    let best = (0..16).min_by_key(|&i| distance(PALETTE[i as usize]));
    best.unwrap_or(7)
}

/// The text color over the background color, according to how much the letter covers.
fn mix(text: u32, back: u32, covered: u8) -> u32 {
    let covered = covered as u32;
    let part = |shift: u32| {
        let (text, back) = (text >> shift & 0xFF, back >> shift & 0xFF);
        ((text * covered + back * (255 - covered) + 127) / 255) << shift
    };
    part(16) | part(8) | part(0)
}

type Row = [Cell; MAX_COLS];

/// The cells of the main console, which is needed before there is memory.
static mut FIRST_CELLS: [Row; MAX_ROWS] = [[Cell::EMPTY; MAX_COLS]; MAX_ROWS];

enum Cells {
    First(*mut [Row; MAX_ROWS]),
    Own(Vec<Row>),
}

impl Deref for Cells {
    type Target = [Row];
    fn deref(&self) -> &[Row] {
        match self {
            // SAFETY: only the main console uses it, with its lock held.
            Self::First(cells) => unsafe { &**cells },
            Self::Own(cells) => cells,
        }
    }
}

impl DerefMut for Cells {
    fn deref_mut(&mut self) -> &mut [Row] {
        match self {
            // SAFETY: as in `deref`.
            Self::First(cells) => unsafe { &mut **cells },
            Self::Own(cells) => cells,
        }
    }
}

/// What the normal screen had on switching to the alternate one.
struct Normal {
    cells: Vec<Cell>,
    cols: usize,
    cursor: (usize, usize),
}

/// A line, counting from the first there was, and a column.
type Place = (usize, usize);

struct Screen {
    address: *mut u8,
    pitch: usize,
    /// The pixels, when drawing is done in memory and it is the desktop that passes them to the
    /// screen.
    pixels: Vec<u32>,
    /// What has changed since the desktop was notified.
    changed: Rect,
    /// Shifts of red, green and blue in a pixel.
    shifts: [u8; 3],
    cols: usize,
    rows: usize,
    col: usize,
    row: usize,
    /// Color and style of the next thing written.
    fg: u32,
    bg: u32,
    reversed: bool,
    /// First and last row of the scrolling region. Zero means to the end.
    region: (usize, usize),
    /// Lines the screen has scrolled up since boot.
    scrolled: usize,
    cursor_visible: bool,
    cursor_size: u16,
    /// Where the cursor is drawn.
    cursor: Option<(usize, usize)>,
    saved: (usize, usize),
    /// The normal screen, while a program uses the alternate one.
    normal: Option<Normal>,
    /// What has to be answered to a program's queries.
    answers: String,
    /// Whether the lines that scroll up are remembered.
    remembers: bool,
    history: VecDeque<Box<[Cell]>>,
    /// Lines that have already been forgotten.
    forgotten: usize,
    /// How many lines back the view is.
    back: usize,
    /// What has been selected with the mouse: where it began and how far it reaches.
    selection: Option<(Place, Place)>,
    escape: Escape,
    /// Only in virtual ones: keeps track of what the terminal has been told.
    teller: Option<Teller>,
    /// What is on the screen. Reading from the framebuffer is very slow, so when scrolling this
    /// copy is consulted and only what changes is redrawn.
    cells: Cells,
}

/// A partially received escape sequence.
struct Escape {
    state: EscapeState,
    /// `?` or another sign before the numbers.
    prefix: char,
    numbers: [u16; 16],
    count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EscapeState {
    None,
    /// After the escape character.
    Start,
    /// `ESC [`: numbers and a letter.
    Control,
    /// `ESC ]`: a text, which is discarded. It ends with `ESC \` or with a bell.
    Text,
    /// The other texts, such as those of `ESC P` and `ESC _`, which only end with `ESC \`.
    LongText,
    /// A single character is missing, which does not matter.
    Skip,
}

// SAFETY: the pointer to the framebuffer is valid from any CPU.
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
    page: Page,
    screen: Screen,
}

/// A console: the screen and keyboard shared by the processes attached to it.
pub struct Console {
    /// Zero is the main one.
    id: u32,
    /// The one of what is read. That of what is written goes with the output.
    input_page: Mutex<Page>,
    output: Mutex<Output>,
    title: Mutex<Vec<u16>>,
    /// The window it is seen in, or zero.
    window: AtomicU32,
    pub input: Input,
    /// Only in virtual ones.
    outbox: Option<Outbox>,
}

static MAIN: Console = Console {
    id: 0,
    input_page: Mutex::new(Page::UTF8),
    output: Mutex::new(Output {
        ready: false,
        mode: DEFAULT_OUTPUT,
        page: Page::UTF8,
        screen: Screen::new(Cells::First(&raw mut FIRST_CELLS)),
    }),
    title: Mutex::new(Vec::new()),
    window: AtomicU32::new(0),
    input: Input::new(),
    outbox: None,
};

/// The main console, or one with a window, which lasts as long as someone uses it.
#[derive(Clone)]
pub struct Shared(Option<Arc<Console>>);

impl Shared {
    pub const MAIN: Self = Self(None);

    pub fn is_same(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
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

/// Those that have a window, or are going to have one.
static OTHERS: Mutex<Vec<Weak<Console>>> = Mutex::new(Vec::new());

/// A new console, which will be seen by whoever opens its window.
pub fn create() -> Shared {
    /// Its size while there is no window.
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
        input_page: Mutex::new(Page::UTF8),
        output: Mutex::new(Output {
            ready: true,
            mode: DEFAULT_OUTPUT,
            page: Page::UTF8,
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

/// A process attached to this console has ended. If it was the last one, its window is closed.
pub fn process_ended(console: &Shared) {
    pseudo::end_if_empty(console);
    let window = console.window.load(Ordering::Relaxed);
    if window != 0 && process::on_console(console).is_empty() {
        let _ = window::post(window, ENDED, 0, 0);
    }
}

/// Enables screen output. If the format is not 32-bit RGB, the console continues only through the
/// serial port.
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
            // SAFETY: (x, y) is within the dimensions of the framebuffer.
            unsafe { screen.put_pixel(x, y, background) };
        }
    }
    console.ready = screen.cols > 0 && screen.rows > 0;
}

/// How many characters fit in a line of the main one.
pub fn columns() -> usize {
    MAIN.output.lock().screen.cols
}

pub fn is_ready() -> bool {
    MAIN.output.lock().ready
}

/// Stops writing to the screen: what is drawn stays in memory and the desktop collects it with
/// `copy_to`.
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

/// Adapts the main one to another size of the screen.
pub fn fit(width: usize, height: usize) {
    let cols = (width / CELL_W).clamp(1, MAX_COLS);
    let rows = (height / CELL_H).clamp(1, MAX_ROWS);
    MAIN.set_size(cols, rows);
    // It has to cover the whole screen, also what is left over.
    draw_in_memory(width, height);
}

impl Screen {
    /// Redraws everything, except the cursor.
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

    /// The first visible line.
    fn first_line(&self) -> usize {
        self.forgotten + self.history.len() - self.back
    }

    /// What is on a line, either one of those remembered or one of those on the screen.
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

    /// Changes size. What is written stays where it is, and if it does not fit, it scrolls up.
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

    /// Saves a line that is about to disappear off the top.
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
            // What is being viewed does not move.
            self.back = (self.back + 1).min(self.history.len());
        }
    }

    /// Looks further back, or further forward if negative.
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

    /// The selected text. Full lines continue on the next one.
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

    /// A color in the framebuffer's format.
    fn native(&self, color: u32) -> u32 {
        let [red, green, blue] = self.shifts;
        (color >> 16 & 0xFF) << red | (color >> 8 & 0xFF) << green | (color & 0xFF) << blue
    }

    /// # Safety
    /// (x, y) must fall inside the framebuffer.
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

    /// Draws a cell, with the last rows inverted if the cursor is there.
    fn draw_cell(&mut self, col: usize, row: usize, cursor_height: usize) {
        let y = row + self.back;
        if y < self.rows {
            self.paint((col, y), self.cells[row][col], cursor_height);
        }
    }

    fn paint(&mut self, (col, y): (usize, usize), cell: Cell, cursor_height: usize) {
        if self.teller.is_some() {
            return; // the terminal showing it draws them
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
                // SAFETY: col < cols and y < rows, calculated from the size.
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

    /// Cell with the current color.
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

    /// Moves the rows from `top` to the end of the region up or down.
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

    /// Switches between the normal screen and the alternate one, which starts empty.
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
            // It may have changed size in the meantime.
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

    /// Interprets escape sequences. Returns whether the character belonged to one.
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

    /// Executes a sequence `ESC [ … letra`.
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
            // Queries: the answer arrives as if it were typed.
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

    /// Removes or inserts cells in the cursor's line.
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

    /// Colors and styles: `ESC [ … m`.
    fn style(&mut self) {
        /// The eight colors of a terminal, in the order of the console's.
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

/// Writes to the main console.
pub fn print(args: fmt::Arguments) {
    let mut output = MAIN.output.lock();
    // `write_str` nunca falla.
    let _ = output.write_fmt(args);
    report::keep(args);
    MAIN.show(output);
}

/// Leaves the main console as at boot, for the next program.
pub fn reset() {
    MAIN.reset();
    MAIN.input.reset();
}

impl Console {
    /// Releases the screen and notifies the desktop of what has changed. Not before: the desktop
    /// takes the two locks in the other order.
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

    /// Copies an area to the desktop's canvas, with its corner at `corner`.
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

    /// Says which window it is seen in. It can only be in one.
    pub fn set_window(&self, window: u32) -> Result<(), Status> {
        let free = self
            .window
            .compare_exchange(0, window, Ordering::Relaxed, Ordering::Relaxed);
        free.map(drop).map_err(|_| Status::ACCESS_DENIED)
    }

    /// Changes its size and tells the program, as if it were one more key.
    pub fn resize(&self, cols: usize, rows: usize) -> Result<(), Status> {
        if self.id == 0 {
            return Err(Status::NOT_SUPPORTED);
        }
        let least = if self.outbox.is_some() {
            (1, 1)
        } else {
            (8, 2)
        };
        self.set_size(cols.clamp(least.0, MAX_COLS), rows.clamp(least.1, MAX_ROWS));
        Ok(())
    }

    fn set_size(&self, cols: usize, rows: usize) {
        const SIZE_CHANGED: u16 = 4;
        let mut output = self.output.lock();
        if (cols, rows) == (output.screen.cols, output.screen.rows) {
            return;
        }
        output.screen.resize(cols, rows);
        output.screen.tell_all();
        self.show(output);
        self.input.add(&[InputRecord {
            kind: SIZE_CHANGED,
            // The field that says whether a key is down holds the two dimensions here.
            down: (rows as u32) << 16 | cols as u32,
            ..InputRecord::default()
        }]);
    }

    /// Views earlier lines, or later ones if negative.
    pub fn look(&self, lines: i32) {
        let mut output = self.output.lock();
        output.screen.look(lines);
        self.show(output);
    }

    /// Selects text from the given cell, or from where it was already begun.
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

    /// Writes a program's text.
    pub fn write(&self, text: &str) {
        let mut output = self.output.lock();
        let mode = output.mode;
        output.write(text, mode);
        self.show(output);
    }

    /// Writes what a program sends as bytes, which are in the page of the console.
    pub fn write_bytes(&self, bytes: &[u8]) {
        let text = self.output.lock().page.decode(bytes);
        self.write(&text);
    }

    /// The code pages of what is read and what is written.
    pub fn pages(&self) -> [u32; 2] {
        let input = self.input_page.lock().number;
        [input, self.output.lock().page.number]
    }

    pub fn set_page(&self, is_output: bool, page: Page) {
        match is_output {
            true => self.output.lock().page = page,
            false => *self.input_page.lock() = page,
        }
    }

    /// What is typed, as the programs that read bytes get it.
    pub fn typed_bytes(&self, text: &str) -> Vec<u8> {
        self.input_page.lock().encode(text)
    }

    /// Writes what is typed.
    pub fn echo(&self, units: &[u16]) {
        self.write(&String::from_utf16_lossy(units));
    }

    pub fn mode(&self) -> u32 {
        self.output.lock().mode
    }

    pub fn set_mode(&self, mode: u32) {
        self.output.lock().mode = mode;
    }

    /// Leaves the mode and the colors as at boot.
    fn reset(&self) {
        *self.input_page.lock() = Page::UTF8;
        let mut output = self.output.lock();
        output.mode = DEFAULT_OUTPUT;
        output.page = Page::UTF8;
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
            // Without a screen, the classic dimensions are given.
            columns: if output.ready { screen.cols } else { 80 } as u16,
            rows: if output.ready { screen.rows } else { 25 } as u16,
            column: screen.col.min(screen.cols.saturating_sub(1)) as u16,
            row: screen.row as u16,
            attribute: nearest(screen.fg) | nearest(screen.bg) << 4 | reversed,
            cursor_size: screen.cursor_size,
            cursor_visible: screen.cursor_visible as u32,
        }
    }

    /// Changes something on the screen without writing text.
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

    /// Finishes a line. Only now does it come out through the serial port, whole.
    pub fn finish_line(&self, line: &[u16]) {
        serial::write_str(&visible(line));
        self.write("\n");
    }
}

/// Consecutive cells from a position, wrapping to the next line on reaching the edge.
fn cells(screen: &Screen, col: u16, row: u16, count: usize) -> core::ops::Range<usize> {
    let start = row as usize * screen.cols + (col as usize).min(screen.cols);
    let total = screen.cols * screen.rows;
    start.min(total)..start.saturating_add(count).min(total)
}

/// A line being typed that is redrawn with each key.
pub struct Line {
    col: usize,
    row: usize,
    /// Value of `scrolled` when the line began at `row`.
    scrolled: usize,
    drawn: usize,
}

impl Line {
    /// Begins wherever the cursor is, after what is already written.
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

    /// Takes the cursor to a position of the line, even if the screen has scrolled.
    fn go_to(&self, screen: &mut Screen, offset: usize) {
        let start = self.row * screen.cols + self.col + offset;
        let risen = (screen.scrolled - self.scrolled) * screen.cols;
        let at = start.saturating_sub(risen);
        (screen.col, screen.row) = (at % screen.cols, at / screen.cols);
        // Just on filling the last line, the wrap has not yet happened.
        if screen.row >= screen.rows {
            (screen.col, screen.row) = (screen.cols, screen.rows - 1);
        }
    }
}

/// Control characters are shown as `^Z`.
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

/// Processor giving the last message, plus one. Zero if all is well.
static PANICKING: AtomicU32 = AtomicU32::new(0);

pub fn panicking() -> bool {
    PANICKING.load(Ordering::Relaxed) != 0
}

/// Is this processor the one giving the last message?
pub fn panicking_here() -> bool {
    PANICKING.load(Ordering::Relaxed) == processor::index() as u32 + 1
}

/// Leaves the console ready for the last message: stops everything else, including the other
/// processors, and takes the lock away from whoever held it. If this was already under way, it
/// halts the CPU.
///
/// # Safety
/// No other thread may run again.
pub unsafe fn enter_panic() {
    cpu::disable_interrupts();
    let this = processor::index() as u32 + 1;
    let first = PANICKING.compare_exchange(0, this, Ordering::AcqRel, Ordering::Relaxed);
    if first.is_err() {
        processor::halt();
    }
    processor::halt_others();
    unsafe { MAIN.output.force_unlock() };
    // The desktop no longer works: the message goes straight to the screen.
    let mut console = MAIN.output.lock();
    let screen = &mut console.screen;
    if !screen.pixels.is_empty() {
        core::mem::forget(core::mem::take(&mut screen.pixels));
        // Turned or not, it is written as it comes.
        let lines = display::lines();
        screen.address = lines.address;
        screen.pitch = lines.pitch;
        screen.shifts = desktop::shifts();
        screen.cols = screen.cols.min(lines.width as usize / CELL_W);
        screen.rows = screen.rows.min(lines.height as usize / CELL_H);
        screen.row = screen.row.min(screen.rows - 1);
        screen.col = screen.col.min(screen.cols);
        screen.redraw();
    }
}

#[macro_export]
macro_rules! println {
    ($($arg:tt)*) => {
        $crate::console::print(format_args!("{}\n", format_args!($($arg)*)))
    };
}
