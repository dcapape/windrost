//! Consolas virtuales (`CreatePseudoConsole`): las enseña otro programa, que hace de terminal.
//!
//! Lo que un programa escribe se le manda casi tal cual, porque ya entiende las secuencias de
//! escape. Lo que hace con funciones, como mover el cursor o cambiar celdas, se le cuenta con
//! secuencias que hacen lo mismo. Las letras no se dibujan aquí.

use super::*;
use crate::scheduler;
use core::sync::atomic::{AtomicBool, AtomicUsize};

/// Cómo cree el terminal que está todo, y lo que falta por mandarle.
pub struct Teller {
    pub text: String,
    /// La secuencia que se está recibiendo.
    sequence: String,
    /// Dónde tiene el cursor. Puede no saberse.
    at: Option<(usize, usize)>,
    style: Style,
    visible: bool,
}

type Style = (u32, u32, bool);

const NORMAL: Style = (PALETTE[7], PALETTE[0], false);

impl Teller {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            sequence: String::new(),
            at: Some((0, 0)),
            style: NORMAL,
            visible: true,
        }
    }

    fn go_to(&mut self, at: (usize, usize)) {
        if self.at != Some(at) {
            // Escribir en memoria no falla.
            let _ = write!(self.text, "\x1B[{};{}H", at.1 + 1, at.0 + 1);
            self.at = Some(at);
        }
    }

    fn set_style(&mut self, style: Style) {
        /// Los ocho colores de la consola, en el orden de los de un terminal.
        const ORDER: [usize; 8] = [0, 4, 2, 6, 1, 5, 3, 7];
        if self.style == style {
            return;
        }
        self.style = style;
        let (fg, bg, reversed) = style;
        self.text.push_str("\x1B[0");
        for (color, normal, start) in [(fg, PALETTE[7], 30), (bg, PALETTE[0], 40)] {
            if color == normal {
                continue;
            }
            let _ = match PALETTE.iter().position(|&one| one == color) {
                Some(index @ 0..8) => write!(self.text, ";{}", start + ORDER[index]),
                Some(index) => write!(self.text, ";{}", start + 60 + ORDER[index - 8]),
                None => {
                    let [_, red, green, blue] = color.to_be_bytes();
                    write!(self.text, ";{};2;{red};{green};{blue}", start + 8)
                }
            };
        }
        self.text.push_str(if reversed { ";7m" } else { "m" });
    }

    /// Escribe un carácter donde esté el cursor.
    fn put(&mut self, c: char) {
        self.text.push(match c {
            '\0'..' ' | '\x7F' => '?',
            c => c,
        });
        self.at = match (self.at, c as u32) {
            // Los anchos ocupan dos celdas en unos terminales y una en otros.
            (_, 0x1100..0x2000 | 0x2E80..0xE000 | 0xF900.. | 0x300..0x370) => None,
            (at, _) => at.map(|(col, row)| (col + 1, row)),
        };
    }
}

impl Screen {
    fn here(&self) -> (usize, usize) {
        (self.col, self.row)
    }

    fn own_style(&self) -> Style {
        (self.fg, self.bg, self.reversed)
    }

    /// Deja el terminal como está la pantalla.
    pub fn catch_up(&mut self) {
        let (at, style) = (self.here(), self.own_style());
        let visible = self.cursor_visible;
        let Some(teller) = &mut self.teller else {
            return;
        };
        if self.escape.state != EscapeState::None {
            return;
        }
        teller.go_to(at);
        teller.set_style(style);
        if teller.visible != visible {
            teller.visible = visible;
            let last = if visible { 'h' } else { 'l' };
            let _ = write!(teller.text, "\x1B[?25{last}");
        }
    }

    /// Lo que se acaba de mandar ha dejado el terminal como la pantalla.
    fn is_told(&mut self) {
        let (at, style, visible) = (self.here(), self.own_style(), self.cursor_visible);
        if let Some(teller) = &mut self.teller {
            (teller.at, teller.style, teller.visible) = (Some(at), style, visible);
        }
    }

    /// Repite un carácter de una secuencia de escape, que ya se ha interpretado.
    pub fn tell_escape(&mut self, c: char) {
        let ended = self.escape.state == EscapeState::None;
        let Some(teller) = &mut self.teller else {
            return;
        };
        teller.sequence.push(c);
        if !ended {
            return;
        }
        let sequence = core::mem::take(&mut teller.sequence);
        // Las preguntas ya se han contestado aquí.
        let is_question = sequence.starts_with("\x1B[") && matches!(c, 'n' | 'c');
        if !is_question {
            teller.text.push_str(&sequence);
            self.is_told();
        }
    }

    /// Repite un carácter de control de los que mueven el cursor. Se llama después de hacerlo.
    pub fn tell_control(&mut self, text: &str) {
        if let Some(teller) = &mut self.teller {
            teller.text.push_str(text);
            self.is_told();
        }
    }

    /// Repite un carácter que se va a escribir donde está el cursor. `wraps` si antes ha
    /// saltado de línea por llegar al borde.
    pub fn tell_char(&mut self, c: char, wraps: bool) {
        let (at, style) = (self.here(), self.own_style());
        let cols = self.cols;
        let Some(teller) = &mut self.teller else {
            return;
        };
        if wraps {
            // El terminal salta solo si también ha llegado al borde escribiendo.
            if teller.at.is_none_or(|(col, _)| col != cols) {
                teller.text.push_str("\r\n");
            }
            teller.at = Some(at);
        }
        teller.go_to(at);
        teller.set_style(style);
        teller.put(c);
    }

    /// Cuenta una celda que se ha cambiado sin mover el cursor.
    pub fn tell_cell(&mut self, col: usize, row: usize) {
        let cell = self.cells[row][col];
        if let Some(teller) = &mut self.teller {
            teller.go_to((col, row));
            teller.set_style((cell.fg, cell.bg, false));
            teller.put(cell.c);
        }
    }

    /// Lo cuenta todo otra vez.
    pub fn tell_all(&mut self) {
        let Some(teller) = &mut self.teller else {
            return;
        };
        teller.set_style(NORMAL);
        teller.text.push_str("\x1B[r\x1B[H\x1B[2J");
        teller.at = Some((0, 0));
        for row in 0..self.rows {
            let cells = &self.cells[row][..self.cols];
            let blank = cells.iter().rev().take_while(|&&cell| cell == Cell::EMPTY);
            for col in 0..cells.len() - blank.count() {
                self.tell_cell(col, row);
            }
        }
    }

    pub fn tell_title(&mut self, title: &str) {
        if let Some(teller) = &mut self.teller {
            let title: String = title.chars().filter(|c| !c.is_control()).collect();
            let _ = write!(teller.text, "\x1B]0;{title}\x07");
        }
    }
}

/// Lo que espera a que se lo lleve quien enseña la consola.
pub struct Outbox {
    bytes: Mutex<Vec<u8>>,
    length: AtomicUsize,
    /// No admite programas nuevos: acaba cuando salgan los que hay.
    closing: AtomicBool,
    ended: AtomicBool,
    /// El proceso que la enseña.
    host: u64,
}

impl Outbox {
    fn key(&self) -> usize {
        &raw const self.length as usize
    }

    fn room_key(&self) -> usize {
        &raw const self.ended as usize
    }

    pub fn add(&self, text: &str) {
        if self.ended.load(Ordering::Acquire) {
            return;
        }
        let mut bytes = self.bytes.lock();
        bytes.extend_from_slice(text.as_bytes());
        self.length.store(bytes.len(), Ordering::Release);
        drop(bytes);
        scheduler::wake(self.key());
    }

    /// Un programa que escribe más deprisa de lo que se enseña tiene que esperar.
    pub fn wait_room(&self) {
        const MOST: usize = 128 << 10;
        let is_full =
            || self.length.load(Ordering::Acquire) > MOST && !self.closing.load(Ordering::Acquire);
        if !is_full() {
            return;
        }
        let Some(thread) = scheduler::current_thread() else {
            return;
        };
        if thread.process.id == self.host {
            return;
        }
        while is_full() && !thread.is_doomed() {
            scheduler::block_while(self.room_key(), || is_full() && !thread.is_doomed());
        }
    }

    fn end(&self) {
        self.ended.store(true, Ordering::Release);
        scheduler::wake(self.key());
    }
}

/// Una consola virtual, para quien la enseña. Al soltarla acaban sus programas.
pub struct Pseudo {
    console: Shared,
    released: AtomicBool,
}

impl Pseudo {
    pub fn new(host: u64, size: (usize, usize)) -> Self {
        let outbox = Outbox {
            bytes: Mutex::new(Vec::new()),
            length: AtomicUsize::new(0),
            closing: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            host,
        };
        Self {
            console: create_with(size, Some(outbox)),
            released: AtomicBool::new(false),
        }
    }

    pub fn console(&self) -> &Shared {
        &self.console
    }

    /// Espera a que haya algo para el terminal. Vacío es que ya no habrá más.
    pub fn read(&self, thread: &process::UserThread, most: usize) -> Result<Vec<u8>, Status> {
        let outbox = self.console.outbox.as_ref().ok_or(Status::NOT_SUPPORTED)?;
        let nothing =
            || outbox.length.load(Ordering::Acquire) == 0 && !outbox.ended.load(Ordering::Acquire);
        while nothing() {
            if thread.is_doomed() {
                return Err(Status::THREAD_IS_TERMINATING);
            }
            scheduler::block_while(outbox.key(), || nothing() && !thread.is_doomed());
        }
        let mut bytes = outbox.bytes.lock();
        let count = most.min(bytes.len());
        let taken = bytes.drain(..count).collect();
        outbox.length.store(bytes.len(), Ordering::Release);
        drop(bytes);
        scheduler::wake(outbox.room_key());
        Ok(taken)
    }

    /// Acaba con ella. Si se espera, no hasta que salgan todos sus programas.
    pub fn close(&self, wait: bool) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(outbox) = &self.console.outbox else {
            return;
        };
        outbox.closing.store(true, Ordering::Release);
        scheduler::wake(outbox.room_key());
        if !wait {
            process::send_control(&self.console, comun::nt::console::CONTROL_CLOSE, 0);
        }
        end_if_empty(&self.console);
    }
}

impl Drop for Pseudo {
    fn drop(&mut self) {
        self.close(false);
    }
}

/// Si ya no va a escribir nadie más, se le dice a quien la enseña.
pub fn end_if_empty(console: &Shared) {
    if let Some(outbox) = &console.outbox
        && outbox.closing.load(Ordering::Acquire)
        && process::on_console(console).is_empty()
    {
        outbox.end();
    }
}
