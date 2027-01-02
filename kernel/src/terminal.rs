//! Console input: the queue of keyboard events and line editing, which on Windows is done by
//! `conhost`. Each console has its own.

use crate::console::{Console, Line, Shared};
use crate::keyboard::key;
use crate::process::{self, UserThread};
use crate::scheduler;
use crate::sync::{Mutex, SpinLock};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::nt::console::{
    CONTROL_BREAK, CONTROL_C, DEFAULT_INPUT, ECHO_INPUT, ENHANCED, InputRecord, LEFT_CONTROL,
    LINE_INPUT, PROCESSED_INPUT, RIGHT_ALT, RIGHT_CONTROL, ReadControl, SHIFT, VIRTUAL_INPUT,
};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};

const QUEUE_SIZE: usize = 256;
const HISTORY_SIZE: usize = 50;
const CONTROL_Z: u16 = 0x1A;

/// Fixed-size queue: that way a lock that does not block is enough.
struct Queue {
    records: [InputRecord; QUEUE_SIZE],
    start: usize,
    length: usize,
}

struct Text {
    /// Read from a line and not delivered yet.
    units: Vec<u16>,
    bytes: Vec<u8>,
    history: Vec<Vec<u16>>,
}

/// What is typed in a console.
pub struct Input {
    queue: SpinLock<Queue>,
    /// How many events there are, to look at it from the scheduler.
    count: AtomicUsize,
    /// Pressed keys that some program has already received.
    keys_read: AtomicUsize,
    mode: AtomicU32,
    /// Times Ctrl+C has been pressed: it interrupts reads.
    interruptions: AtomicUsize,
    /// The last interruption does not come from the keyboard, so `^C` is not written.
    quiet: AtomicBool,
    /// There is a thread reading text. The others wait their turn.
    reading: AtomicBool,
    text: Mutex<Text>,
}

impl Queue {
    fn push(&mut self, record: InputRecord) {
        if self.length < QUEUE_SIZE {
            self.records[(self.start + self.length) % QUEUE_SIZE] = record;
            self.length += 1;
        }
    }

    fn pop(&mut self) -> Option<InputRecord> {
        if self.length == 0 {
            return None;
        }
        let record = self.records[self.start];
        self.start = (self.start + 1) % QUEUE_SIZE;
        self.length -= 1;
        Some(record)
    }
}

impl Shared {
    /// Receives a key. Only the input thread calls it.
    pub fn push(&self, record: InputRecord) {
        let is_control = record.state & (LEFT_CONTROL | RIGHT_CONTROL) != 0
            && record.state & RIGHT_ALT == 0
            && record.down != 0;
        if is_control && record.key == key::PAUSE {
            self.input.flush();
            self.interrupt(CONTROL_BREAK);
            return;
        }
        let processed = self.input.mode() & PROCESSED_INPUT != 0;
        if is_control && record.key == b'C' as u16 && processed {
            self.interrupt(CONTROL_C);
            return;
        }
        if record.down != 0 && record.character != 0 {
            // Typing brings the end back into view.
            self.look(i32::MIN);
            self.unselect();
        }
        self.input.add(&[record]);
    }

    fn interrupt(&self, event: u32) {
        let input = &self.input;
        input.keys_read.fetch_add(1, Relaxed);
        input.quiet.store(false, Relaxed);
        input.interruptions.fetch_add(1, Relaxed);
        scheduler::wake(input.wait_key());
        process::send_control(self, event, 0);
    }
}

impl Input {
    pub const fn new() -> Self {
        Self {
            queue: SpinLock::new(Queue {
                records: [InputRecord {
                    kind: 0,
                    padding: 0,
                    down: 0,
                    repeat: 0,
                    key: 0,
                    scan: 0,
                    character: 0,
                    state: 0,
                }; QUEUE_SIZE],
                start: 0,
                length: 0,
            }),
            count: AtomicUsize::new(0),
            keys_read: AtomicUsize::new(0),
            mode: AtomicU32::new(DEFAULT_INPUT),
            interruptions: AtomicUsize::new(0),
            quiet: AtomicBool::new(false),
            reading: AtomicBool::new(false),
            text: Mutex::new(Text {
                units: Vec::new(),
                bytes: Vec::new(),
                history: Vec::new(),
            }),
        }
    }

    /// Interrupts the text read in progress. Returns whether there was one.
    pub fn cancel(&self) -> bool {
        let reading = self.reading.load(Relaxed);
        if reading {
            self.quiet.store(true, Relaxed);
            self.interruptions.fetch_add(1, Relaxed);
            scheduler::wake(self.wait_key());
        }
        reading
    }

    pub fn add(&self, records: &[InputRecord]) {
        {
            let mut queue = self.queue.lock();
            records.iter().for_each(|&record| queue.push(record));
            self.count.store(queue.length, Relaxed);
        }
        scheduler::wake(self.wait_key());
    }

    /// Answers a question that a program asks the terminal.
    pub fn answer(&self, text: &str) {
        for character in text.encode_utf16() {
            self.add(&[InputRecord {
                kind: InputRecord::KEY,
                down: 1,
                repeat: 1,
                character,
                ..InputRecord::default()
            }]);
        }
    }

    pub fn flush(&self) {
        let mut queue = self.queue.lock();
        queue.length = 0;
        self.count.store(0, Relaxed);
    }

    pub fn wait_key(&self) -> usize {
        &raw const self.count as usize
    }

    pub fn has_input(&self) -> bool {
        self.count() > 0
    }

    pub fn count(&self) -> usize {
        self.count.load(Relaxed)
    }

    /// How many pressed keys the programs have received since boot.
    pub fn keys_read(&self) -> usize {
        self.keys_read.load(Relaxed)
    }

    /// Records the events that are delivered. The terminal's answers carry no key.
    fn note_read(&self, records: &[InputRecord]) {
        let is_press = |record: &&InputRecord| record.down != 0 && record.key != 0;
        let presses = records.iter().filter(is_press).count();
        self.keys_read.fetch_add(presses, Relaxed);
    }

    pub fn mode(&self) -> u32 {
        self.mode.load(Relaxed)
    }

    pub fn set_mode(&self, mode: u32) {
        self.mode.store(mode, Relaxed);
    }

    /// Leaves the input as at boot, for the next program.
    pub fn reset(&self) {
        self.set_mode(DEFAULT_INPUT);
        let mut text = self.text.lock();
        text.units.clear();
        text.bytes.clear();
    }

    fn pop(&self) -> Option<InputRecord> {
        let mut queue = self.queue.lock();
        let record = queue.pop();
        self.count.store(queue.length, Relaxed);
        self.note_read(record.as_slice());
        record
    }

    /// Waits for a key to be pressed, for the kernel itself.
    pub fn next_press(&self) -> InputRecord {
        loop {
            match self.pop() {
                Some(record) if record.down != 0 => return record,
                Some(_) => {}
                None => scheduler::block_while(self.wait_key(), || !self.has_input()),
            }
        }
    }

    /// Waits for the next event. Fails if Ctrl+C is pressed or the thread must end.
    fn next(&self, thread: &UserThread, interruptions: usize) -> Result<InputRecord, Status> {
        let interrupted = || self.interruptions.load(Relaxed) != interruptions;
        let waiting = thread.wait_io(self.wait_key());
        loop {
            if thread.is_doomed() {
                return Err(Status::THREAD_IS_TERMINATING);
            }
            if interrupted() || waiting.is_cancelled() {
                return Err(Status::CANCELLED);
            }
            if let Some(record) = self.pop() {
                return Ok(record);
            }
            scheduler::block_while(self.wait_key(), || {
                !self.has_input()
                    && !thread.is_doomed()
                    && !interrupted()
                    && !waiting.is_cancelled()
            });
        }
    }

    /// Events as is: waits until there is one, unless asked otherwise.
    pub fn records(
        &self,
        thread: &UserThread,
        maximum: usize,
        peek: bool,
        wait: bool,
    ) -> Result<Vec<InputRecord>, Status> {
        let mut found = Vec::with_capacity(maximum.min(QUEUE_SIZE));
        loop {
            {
                let mut queue = self.queue.lock();
                for index in 0..maximum.min(queue.length) {
                    let record = queue.records[(queue.start + index) % QUEUE_SIZE];
                    found.push(record);
                }
                if !peek {
                    queue.start = (queue.start + found.len()) % QUEUE_SIZE;
                    queue.length -= found.len();
                    self.count.store(queue.length, Relaxed);
                    self.note_read(&found);
                }
            }
            if !found.is_empty() || !wait || maximum == 0 {
                return Ok(found);
            }
            if thread.is_doomed() {
                return Err(Status::THREAD_IS_TERMINATING);
            }
            scheduler::block_while(self.wait_key(), || !self.has_input() && !thread.is_doomed());
        }
    }
}

/// Turn to read text.
struct Turn<'a>(&'a AtomicBool);

impl<'a> Turn<'a> {
    fn take(thread: &UserThread, reading: &'a AtomicBool) -> Result<Self, Status> {
        let key = &raw const *reading as usize;
        while reading.swap(true, Relaxed) {
            if thread.is_doomed() {
                return Err(Status::THREAD_IS_TERMINATING);
            }
            scheduler::block_while(key, || reading.load(Relaxed) && !thread.is_doomed());
        }
        Ok(Self(reading))
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.store(false, Relaxed);
        scheduler::wake(&raw const *self.0 as usize);
    }
}

impl Console {
    /// Reads UTF-16 text, like `ReadConsoleW`. `initial` is what is already written.
    pub fn read(
        &self,
        thread: &UserThread,
        maximum: usize,
        initial: Vec<u16>,
        control: &mut ReadControl,
    ) -> Result<Vec<u16>, Status> {
        let _turn = Turn::take(thread, &self.input.reading)?;
        self.read_units(thread, maximum, initial, control)
    }

    fn read_units(
        &self,
        thread: &UserThread,
        maximum: usize,
        initial: Vec<u16>,
        control: &mut ReadControl,
    ) -> Result<Vec<u16>, Status> {
        let text = &self.input.text;
        if text.lock().units.is_empty() {
            let units = match self.input.mode() & LINE_INPUT {
                0 => self.characters(thread)?,
                _ => {
                    let (line, state) = Editor::new(self, initial, control.wakeup).run(thread)?;
                    control.state = state;
                    line
                }
            };
            text.lock().units = units;
        }
        let mut text = text.lock();
        let count = maximum.min(text.units.len());
        Ok(text.units.drain(..count).collect())
    }

    /// Reads text as bytes, in the page of the console, like `ReadFile`. Empty is the end of the input.
    pub fn read_bytes(&self, thread: &UserThread, maximum: usize) -> Result<Vec<u8>, Status> {
        let _turn = Turn::take(thread, &self.input.reading)?;
        let text = &self.input.text;
        if text.lock().bytes.is_empty() {
            let mut control = ReadControl::default();
            let units = self.read_units(thread, usize::MAX, Vec::new(), &mut control)?;
            let processed = self.input.mode() & PROCESSED_INPUT != 0;
            if units.first() == Some(&CONTROL_Z) && processed {
                return Ok(Vec::new());
            }
            let bytes = self.typed_bytes(&String::from_utf16_lossy(&units));
            text.lock().bytes = bytes;
        }
        let mut text = text.lock();
        let count = maximum.min(text.bytes.len());
        Ok(text.bytes.drain(..count).collect())
    }

    /// Without line editing: the characters there are, and at least one.
    fn characters(&self, thread: &UserThread) -> Result<Vec<u16>, Status> {
        let input = &self.input;
        let interruptions = input.interruptions.load(Relaxed);
        let mut units = Vec::new();
        while units.is_empty() || input.has_input() {
            let record = input.next(thread, interruptions)?;
            if record.kind != InputRecord::KEY || record.down == 0 {
                continue;
            }
            let start = units.len();
            if input.mode() & VIRTUAL_INPUT != 0
                && let Some(sequence) = escape_sequence(&record)
            {
                units.extend(sequence.encode_utf16());
            } else if record.character != 0 {
                units.push(record.character);
            }
            if input.mode() & ECHO_INPUT != 0 {
                self.echo(&units[start..]);
            }
        }
        Ok(units)
    }
}

/// What a terminal sends for the keys that write nothing.
fn escape_sequence(record: &InputRecord) -> Option<&'static str> {
    Some(match record.key {
        key::UP => "\x1B[A",
        key::DOWN => "\x1B[B",
        key::RIGHT => "\x1B[C",
        key::LEFT => "\x1B[D",
        key::HOME => "\x1B[H",
        key::END => "\x1B[F",
        key::INSERT => "\x1B[2~",
        key::DELETE => "\x1B[3~",
        key::PRIOR => "\x1B[5~",
        key::NEXT => "\x1B[6~",
        key::BACK => "\x7F",
        key::TAB if record.state & SHIFT != 0 => "\x1B[Z",
        0x70 => "\x1BOP",
        0x71 => "\x1BOQ",
        0x72 => "\x1BOR",
        0x73 => "\x1BOS",
        0x74 => "\x1B[15~",
        0x75 => "\x1B[17~",
        0x76 => "\x1B[18~",
        0x77 => "\x1B[19~",
        0x78 => "\x1B[20~",
        0x79 => "\x1B[21~",
        0x7A => "\x1B[23~",
        0x7B => "\x1B[24~",
        _ => return None,
    })
}

/// Editing of a line on screen.
struct Editor<'a> {
    console: &'a Console,
    line: Vec<u16>,
    cursor: usize,
    wakeup: u32,
    echo: Option<Line>,
    /// History entry being viewed.
    entry: usize,
}

impl<'a> Editor<'a> {
    fn new(console: &'a Console, initial: Vec<u16>, wakeup: u32) -> Self {
        let echo = console.input.mode() & ECHO_INPUT != 0;
        Self {
            console,
            cursor: initial.len(),
            echo: echo.then(|| Line::begin(console, &initial)),
            line: initial,
            wakeup,
            entry: console.input.text.lock().history.len(),
        }
    }

    /// Returns the line, and the state of the keys with the one that has ended it.
    fn run(mut self, thread: &UserThread) -> Result<(Vec<u16>, u32), Status> {
        let input = &self.console.input;
        let interruptions = input.interruptions.load(Relaxed);
        loop {
            let record = match input.next(thread, interruptions) {
                Ok(record) => record,
                Err(error) => {
                    self.draw(self.line.len());
                    if error == Status::CANCELLED && !input.quiet.load(Relaxed) {
                        self.console.write("^C\n");
                    }
                    return Err(error);
                }
            };
            if record.kind != InputRecord::KEY || record.down == 0 {
                continue;
            }
            for _ in 0..record.repeat.max(1) {
                if self.press(&record) {
                    return Ok((self.line, record.state));
                }
            }
        }
    }

    /// Handles a key. Returns whether the line is finished.
    fn press(&mut self, record: &InputRecord) -> bool {
        let is_control =
            record.state & (LEFT_CONTROL | RIGHT_CONTROL) != 0 && record.state & RIGHT_ALT == 0;
        let c = record.character;
        if (1..32).contains(&c) && self.wakeup >> c & 1 != 0 {
            self.line.insert(self.cursor, c);
            self.line.truncate(self.cursor + 1);
            return true;
        }
        match record.key {
            key::LEFT if is_control => {
                self.cursor = self.word_start();
            }
            key::RIGHT if is_control => {
                let rest = &self.line[self.cursor..];
                let word = rest.iter().take_while(|&&c| c != 32).count();
                let spaces = rest[word..].iter().take_while(|&&c| c == 32).count();
                self.cursor += word + spaces;
            }
            key::LEFT => self.cursor = self.cursor.saturating_sub(1),
            key::RIGHT => self.cursor = (self.cursor + 1).min(self.line.len()),
            key::HOME => self.cursor = 0,
            key::END => self.cursor = self.line.len(),
            key::DELETE => {
                if self.cursor < self.line.len() {
                    self.line.remove(self.cursor);
                }
            }
            key::UP => self.recall(self.entry.wrapping_sub(1)),
            key::DOWN => self.recall(self.entry + 1),
            key::BACK => {
                let start = match is_control {
                    true => self.word_start(),
                    false => self.cursor.saturating_sub(1),
                };
                self.line.drain(start..self.cursor);
                self.cursor = start;
            }
            key::ESCAPE => {
                self.line.clear();
                self.cursor = 0;
            }
            key::RETURN => {
                self.finish();
                return true;
            }
            _ if c != 0 && record.state & ENHANCED == 0 || c >= 32 => {
                self.line.insert(self.cursor, c);
                self.cursor += 1;
            }
            _ => return false,
        }
        self.draw(self.cursor);
        false
    }

    fn finish(&mut self) {
        self.draw(self.line.len());
        if self.echo.is_some() {
            self.console.finish_line(&self.line);
        }
        if self.line.iter().any(|&c| c != 32) {
            let history = &mut self.console.input.text.lock().history;
            if history.last() != Some(&self.line) {
                history.push(self.line.clone());
            }
            if history.len() > HISTORY_SIZE {
                history.remove(0);
            }
        }
        self.line.extend([13, 10]);
    }

    fn word_start(&self) -> usize {
        let before = &self.line[..self.cursor];
        let spaces = before.iter().rev().take_while(|&&c| c == 32).count();
        let rest = &before[..before.len() - spaces];
        let word = rest.iter().rev().take_while(|&&c| c != 32).count();
        rest.len() - word
    }

    fn recall(&mut self, entry: usize) {
        let text = self.console.input.text.lock();
        if entry > text.history.len() {
            return;
        }
        self.entry = entry;
        self.line = text.history.get(entry).cloned().unwrap_or_default();
        self.cursor = self.line.len();
    }

    fn draw(&mut self, cursor: usize) {
        if let Some(echo) = &mut self.echo {
            echo.draw(self.console, &self.line, cursor);
        }
    }
}
