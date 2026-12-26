//! Entrada de la consola: la cola de sucesos del teclado y la edición de líneas,
//! que en Windows hace `conhost`.

use crate::console;
use crate::keyboard::key;
use crate::process::{self, UserThread};
use crate::scheduler;
use crate::sync::{Mutex, SpinLock};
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

/// Cola de tamaño fijo: así vale un cerrojo que no bloquea.
struct Queue {
    records: [InputRecord; QUEUE_SIZE],
    start: usize,
    length: usize,
}

static QUEUE: SpinLock<Queue> = SpinLock::new(Queue {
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
});

/// Cuántos sucesos hay, para mirarlo desde el planificador.
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// Teclas pulsadas que ya ha recibido algún programa.
static KEYS_READ: AtomicUsize = AtomicUsize::new(0);
static MODE: AtomicU32 = AtomicU32::new(DEFAULT_INPUT);
/// Veces que se ha pulsado Ctrl+C: interrumpe las lecturas.
static INTERRUPTIONS: AtomicUsize = AtomicUsize::new(0);
/// La última interrupción no viene del teclado, así que no se escribe `^C`.
static QUIET: AtomicBool = AtomicBool::new(false);
/// Hay un hilo leyendo texto. Los demás esperan su turno.
static READING: AtomicBool = AtomicBool::new(false);

struct Text {
    /// Leído de una línea y aún sin entregar.
    units: Vec<u16>,
    bytes: Vec<u8>,
    history: Vec<Vec<u16>>,
}

static TEXT: Mutex<Text> = Mutex::new(Text {
    units: Vec::new(),
    bytes: Vec::new(),
    history: Vec::new(),
});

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

/// Recibe una tecla. Solo lo llama el hilo de entrada.
pub fn push(record: InputRecord) {
    let is_control = record.state & (LEFT_CONTROL | RIGHT_CONTROL) != 0
        && record.state & RIGHT_ALT == 0
        && record.down != 0;
    if is_control && record.key == key::PAUSE {
        flush();
        interrupt(CONTROL_BREAK);
        return;
    }
    if is_control && record.key == b'C' as u16 && mode() & PROCESSED_INPUT != 0 {
        interrupt(CONTROL_C);
        return;
    }
    add(&[record]);
}

/// Interrumpe la lectura de texto en marcha. Devuelve si había alguna.
pub fn cancel() -> bool {
    let reading = READING.load(Relaxed);
    if reading {
        QUIET.store(true, Relaxed);
        INTERRUPTIONS.fetch_add(1, Relaxed);
        scheduler::wake(wait_key());
    }
    reading
}

fn interrupt(event: u32) {
    KEYS_READ.fetch_add(1, Relaxed);
    QUIET.store(false, Relaxed);
    INTERRUPTIONS.fetch_add(1, Relaxed);
    scheduler::wake(wait_key());
    process::send_control(event, 0);
}

pub fn add(records: &[InputRecord]) {
    {
        let mut queue = QUEUE.lock();
        records.iter().for_each(|&record| queue.push(record));
        COUNT.store(queue.length, Relaxed);
    }
    scheduler::wake(wait_key());
}

/// Contesta a una pregunta que un programa le hace al terminal.
pub fn answer(text: &str) {
    for character in text.encode_utf16() {
        add(&[InputRecord {
            kind: InputRecord::KEY,
            down: 1,
            repeat: 1,
            character,
            ..InputRecord::default()
        }]);
    }
}

pub fn flush() {
    let mut queue = QUEUE.lock();
    queue.length = 0;
    COUNT.store(0, Relaxed);
}

pub fn wait_key() -> usize {
    &raw const COUNT as usize
}

pub fn has_input() -> bool {
    COUNT.load(Relaxed) > 0
}

pub fn count() -> usize {
    COUNT.load(Relaxed)
}

/// Cuántas teclas pulsadas han recibido los programas desde el arranque.
pub fn keys_read() -> usize {
    KEYS_READ.load(Relaxed)
}

/// Apunta los sucesos que se entregan. Las respuestas del terminal no llevan tecla.
fn note_read(records: &[InputRecord]) {
    let is_press = |record: &&InputRecord| record.down != 0 && record.key != 0;
    let presses = records.iter().filter(is_press).count();
    KEYS_READ.fetch_add(presses, Relaxed);
}

pub fn mode() -> u32 {
    MODE.load(Relaxed)
}

pub fn set_mode(mode: u32) {
    MODE.store(mode, Relaxed);
}

/// Deja la entrada como al arrancar, para el siguiente programa.
pub fn reset() {
    set_mode(DEFAULT_INPUT);
    let mut text = TEXT.lock();
    text.units.clear();
    text.bytes.clear();
}

fn pop() -> Option<InputRecord> {
    let mut queue = QUEUE.lock();
    let record = queue.pop();
    COUNT.store(queue.length, Relaxed);
    note_read(record.as_slice());
    record
}

/// Espera al siguiente suceso. Falla si se pulsa Ctrl+C o el hilo debe terminar.
fn next(thread: &UserThread, interruptions: usize) -> Result<InputRecord, Status> {
    loop {
        if thread.is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        if INTERRUPTIONS.load(Relaxed) != interruptions {
            return Err(Status::CANCELLED);
        }
        if let Some(record) = pop() {
            return Ok(record);
        }
        scheduler::block_while(wait_key(), || {
            !has_input() && !thread.is_doomed() && INTERRUPTIONS.load(Relaxed) == interruptions
        });
    }
}

/// Sucesos tal cual: espera a que haya alguno, salvo que se pida lo contrario.
pub fn records(
    thread: &UserThread,
    maximum: usize,
    peek: bool,
    wait: bool,
) -> Result<Vec<InputRecord>, Status> {
    let mut found = Vec::with_capacity(maximum.min(QUEUE_SIZE));
    loop {
        {
            let mut queue = QUEUE.lock();
            for index in 0..maximum.min(queue.length) {
                let record = queue.records[(queue.start + index) % QUEUE_SIZE];
                found.push(record);
            }
            if !peek {
                queue.start = (queue.start + found.len()) % QUEUE_SIZE;
                queue.length -= found.len();
                COUNT.store(queue.length, Relaxed);
                note_read(&found);
            }
        }
        if !found.is_empty() || !wait || maximum == 0 {
            return Ok(found);
        }
        if thread.is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        scheduler::block_while(wait_key(), || !has_input() && !thread.is_doomed());
    }
}

/// Turno para leer texto.
struct Turn;

impl Turn {
    fn take(thread: &UserThread) -> Result<Self, Status> {
        let key = &raw const READING as usize;
        while READING.swap(true, Relaxed) {
            if thread.is_doomed() {
                return Err(Status::THREAD_IS_TERMINATING);
            }
            scheduler::block_while(key, || READING.load(Relaxed) && !thread.is_doomed());
        }
        Ok(Self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        READING.store(false, Relaxed);
        scheduler::wake(&raw const READING as usize);
    }
}

/// Lee texto UTF-16, como `ReadConsoleW`. `initial` es lo que ya hay escrito.
pub fn read(
    thread: &UserThread,
    maximum: usize,
    initial: Vec<u16>,
    control: &ReadControl,
) -> Result<Vec<u16>, Status> {
    let _turn = Turn::take(thread)?;
    read_units(thread, maximum, initial, control.wakeup)
}

fn read_units(
    thread: &UserThread,
    maximum: usize,
    initial: Vec<u16>,
    wakeup: u32,
) -> Result<Vec<u16>, Status> {
    if TEXT.lock().units.is_empty() {
        let units = match mode() & LINE_INPUT {
            0 => characters(thread)?,
            _ => Editor::new(initial, wakeup).run(thread)?,
        };
        TEXT.lock().units = units;
    }
    let mut text = TEXT.lock();
    let count = maximum.min(text.units.len());
    Ok(text.units.drain(..count).collect())
}

/// Lee texto UTF-8, como `ReadFile`. Vacío es el final de la entrada.
pub fn read_bytes(thread: &UserThread, maximum: usize) -> Result<Vec<u8>, Status> {
    let _turn = Turn::take(thread)?;
    if TEXT.lock().bytes.is_empty() {
        let units = read_units(thread, usize::MAX, Vec::new(), 0)?;
        if units.first() == Some(&CONTROL_Z) && mode() & PROCESSED_INPUT != 0 {
            return Ok(Vec::new());
        }
        let decoded = char::decode_utf16(units);
        let mut bytes = Vec::new();
        for c in decoded.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)) {
            bytes.extend(c.encode_utf8(&mut [0; 4]).bytes());
        }
        TEXT.lock().bytes = bytes;
    }
    let mut text = TEXT.lock();
    let count = maximum.min(text.bytes.len());
    Ok(text.bytes.drain(..count).collect())
}

/// Sin edición de líneas: los caracteres que haya, y al menos uno.
fn characters(thread: &UserThread) -> Result<Vec<u16>, Status> {
    let interruptions = INTERRUPTIONS.load(Relaxed);
    let mut units = Vec::new();
    while units.is_empty() || has_input() {
        let record = next(thread, interruptions)?;
        if record.kind != InputRecord::KEY || record.down == 0 {
            continue;
        }
        let start = units.len();
        if mode() & VIRTUAL_INPUT != 0
            && let Some(sequence) = escape_sequence(&record)
        {
            units.extend(sequence.encode_utf16());
        } else if record.character != 0 {
            units.push(record.character);
        }
        if mode() & ECHO_INPUT != 0 {
            console::echo(&units[start..]);
        }
    }
    Ok(units)
}

/// Lo que manda un terminal por las teclas que no escriben nada.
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

/// Edición de una línea en pantalla.
struct Editor {
    line: Vec<u16>,
    cursor: usize,
    wakeup: u32,
    echo: Option<console::Line>,
    /// Entrada del historial que se está viendo.
    entry: usize,
}

impl Editor {
    fn new(initial: Vec<u16>, wakeup: u32) -> Self {
        let echo = mode() & ECHO_INPUT != 0;
        Self {
            cursor: initial.len(),
            echo: echo.then(|| console::Line::begin(&initial)),
            line: initial,
            wakeup,
            entry: TEXT.lock().history.len(),
        }
    }

    fn run(mut self, thread: &UserThread) -> Result<Vec<u16>, Status> {
        let interruptions = INTERRUPTIONS.load(Relaxed);
        loop {
            let record = match next(thread, interruptions) {
                Ok(record) => record,
                Err(error) => {
                    self.draw(self.line.len());
                    if error == Status::CANCELLED && !QUIET.load(Relaxed) {
                        console::echo(&"^C\n".encode_utf16().collect::<Vec<_>>());
                    }
                    return Err(error);
                }
            };
            if record.kind != InputRecord::KEY || record.down == 0 {
                continue;
            }
            for _ in 0..record.repeat.max(1) {
                if self.press(&record) {
                    return Ok(self.line);
                }
            }
        }
    }

    /// Atiende una tecla. Devuelve si la línea está terminada.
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
            console::finish_line(&self.line);
        }
        if self.line.iter().any(|&c| c != 32) {
            let history = &mut TEXT.lock().history;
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
        let text = TEXT.lock();
        if entry > text.history.len() {
            return;
        }
        self.entry = entry;
        self.line = text.history.get(entry).cloned().unwrap_or_default();
        self.cursor = self.line.len();
    }

    fn draw(&mut self, cursor: usize) {
        if let Some(echo) = &mut self.echo {
            echo.draw(&self.line, cursor);
        }
    }
}
