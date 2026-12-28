//! Virtual consoles (`CreatePseudoConsole`): another program shows them, acting as the terminal.
//!
//! What a program writes is sent to it almost as is, because it already understands escape
//! sequences. What it does with functions, such as moving the cursor or changing cells, is reported
//! with sequences that do the same. The letters are not drawn here.

use super::*;
use crate::scheduler;
use core::sync::atomic::{AtomicBool, AtomicUsize};

/// How the terminal believes everything is, and what is left to send it.
pub struct Teller {
    pub text: String,
    /// The sequence being received.
    sequence: String,
    /// Where it has the cursor. It may not be known.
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
            // Writing to memory does not fail.
            let _ = write!(self.text, "\x1B[{};{}H", at.1 + 1, at.0 + 1);
            self.at = Some(at);
        }
    }

    fn set_style(&mut self, style: Style) {
        /// The eight console colors, in the order of a terminal's.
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

    /// Writes a character wherever the cursor is.
    fn put(&mut self, c: char) {
        self.text.push(match c {
            '\0'..' ' | '\x7F' => '?',
            c => c,
        });
        self.at = match (self.at, c as u32) {
            // Wide ones take up two cells in some terminals and one in others.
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

    /// Leaves the terminal like the screen.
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

    /// What has just been sent has left the terminal like the screen.
    fn is_told(&mut self) {
        let (at, style, visible) = (self.here(), self.own_style(), self.cursor_visible);
        if let Some(teller) = &mut self.teller {
            (teller.at, teller.style, teller.visible) = (Some(at), style, visible);
        }
    }

    /// Repeats a character of an escape sequence, which has already been interpreted.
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
        // The queries have already been answered here.
        let is_question = sequence.starts_with("\x1B[") && matches!(c, 'n' | 'c');
        if !is_question {
            teller.text.push_str(&sequence);
            self.is_told();
        }
    }

    /// Repeats one of the control characters that move the cursor. It is called after doing it.
    pub fn tell_control(&mut self, text: &str) {
        if let Some(teller) = &mut self.teller {
            teller.text.push_str(text);
            self.is_told();
        }
    }

    /// Repeats a character about to be written where the cursor is. `wraps` if it has first wrapped
    /// to the next line on reaching the edge.
    pub fn tell_char(&mut self, c: char, wraps: bool) {
        let (at, style) = (self.here(), self.own_style());
        let cols = self.cols;
        let Some(teller) = &mut self.teller else {
            return;
        };
        if wraps {
            // The terminal wraps by itself only if it has also reached the edge by writing.
            if teller.at.is_none_or(|(col, _)| col != cols) {
                teller.text.push_str("\r\n");
            }
            teller.at = Some(at);
        }
        teller.go_to(at);
        teller.set_style(style);
        teller.put(c);
    }

    /// Reports a cell that has been changed without moving the cursor.
    pub fn tell_cell(&mut self, col: usize, row: usize) {
        let cell = self.cells[row][col];
        if let Some(teller) = &mut self.teller {
            teller.go_to((col, row));
            teller.set_style((cell.fg, cell.bg, false));
            teller.put(cell.c);
        }
    }

    /// Reports everything again.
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

/// What waits to be taken by whoever shows the console.
pub struct Outbox {
    bytes: Mutex<Vec<u8>>,
    length: AtomicUsize,
    /// It accepts no new programs: it ends when the existing ones exit.
    closing: AtomicBool,
    ended: AtomicBool,
    /// The process that shows it.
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

    /// A program that writes faster than it is shown has to wait.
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

/// A virtual console, for whoever shows it. Dropping it ends its programs.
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

    /// Waits until there is something for the terminal. Empty means there will be no more.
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

    /// Ends it. If waiting, not until all its programs exit.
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

/// If nobody else is going to write, whoever shows it is told.
pub fn end_if_empty(console: &Shared) {
    if let Some(outbox) = &console.outbox
        && outbox.closing.load(Ordering::Acquire)
        && process::on_console(console).is_empty()
    {
        outbox.end();
    }
}
