//! Virtual consoles: a program opens another in a console that it shows itself, as a terminal does.
//! What is typed reaches the other one through a pipe, and what it writes comes out through the
//! other pipe. Two threads of this process serve them; the kernel does the rest.

use crate::console::Coordinates;
use crate::container::Capabilities;
use crate::native::NtConsoleControl;
use crate::overlapped::{ReadFile, WriteFile};
use crate::process::DuplicateHandle;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::nt::console::*;
use comun::user::Lock;
use core::ptr;

type Hresult = u32;

const E_INVALIDARG: Hresult = 0x8007_0057;
const E_HANDLE: Hresult = 0x8007_0006;
const E_UNEXPECTED: Hresult = 0x8000_FFFF;

/// What is behind an `HPCON`.
pub struct Console {
    /// The kernel one.
    handle: u64,
    /// The thread that reads what is typed.
    reader: u64,
}

/// The open `HPCON`s, so as to ignore others.
static OPEN: Lock<Vec<u64>> = Lock::new(Vec::new());

fn control(operation: u32, console: u64, [a, b, c]: [u64; 3]) -> Result<(), Status> {
    // SAFETY: the kernel checks the addresses.
    unsafe { NtConsoleControl(operation, console, a, b, c, 0) }
        .ok()
        .map(drop)
}

fn close(handle: u64) {
    crate::file::CloseHandle(handle);
}

/// The kernel handle of an `HPCON`.
pub unsafe fn kernel_handle(console: u64) -> Option<u64> {
    let is_open = OPEN.lock().contains(&console);
    // SAFETY: those in the list are still alive.
    is_open.then(|| unsafe { (*(console as *const Console)).handle })
}

/// What each thread receives: its handle to the console and its end of the pipe.
struct Work {
    console: u64,
    pipe: u64,
    /// The terminal has to be asked where the cursor is.
    asks: bool,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePseudoConsole(
    size: Coordinates,
    input: u64,
    output: u64,
    flags: u32,
    target: *mut u64,
) -> Hresult {
    const INHERIT_CURSOR: u32 = 1;
    if target.is_null() || size.x <= 0 || size.y <= 0 {
        return E_INVALIDARG;
    }
    let copy = |handle: u64| {
        const ALL: u64 = u64::MAX;
        const SAME_ACCESS: u32 = 2;
        let mut new = 0;
        // SAFETY: the kernel checks the handle.
        let done = unsafe { DuplicateHandle(ALL, handle, ALL, &mut new, 0, 0, SAME_ACCESS) };
        (done != 0).then_some(new)
    };
    let mut console = 0_u64;
    let arguments = [size.x as u64, size.y as u64, &raw mut console as u64];
    if control(NEW_PSEUDO, 0, arguments).is_err() {
        return E_UNEXPECTED;
    }
    let handles = [copy(input), copy(output), copy(console), copy(console)];
    let [Some(input), Some(output), Some(for_input), Some(for_output)] = handles else {
        handles.into_iter().flatten().for_each(close);
        close(console);
        return E_HANDLE;
    };
    let asks = flags & INHERIT_CURSOR != 0;
    let start = |routine: unsafe extern "system" fn(*mut Work) -> u32, console, pipe| {
        let work = Box::into_raw(Box::new(Work {
            console,
            pipe,
            asks,
        }));
        // SAFETY: the thread keeps what is its own.
        unsafe {
            let (routine, work) = (routine as usize as u64, work as u64);
            crate::thread::CreateThread(ptr::null(), 0, routine, work, 0, ptr::null_mut())
        }
    };
    close(start(send_output, for_output, output));
    let reader = start(take_input, for_input, input);
    let console = Box::into_raw(Box::new(Console {
        handle: console,
        reader,
    })) as u64;
    OPEN.lock().push(console);
    // SAFETY: the caller guarantees it.
    unsafe { *target = console };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ResizePseudoConsole(console: u64, size: Coordinates) -> Hresult {
    if size.x <= 0 || size.y <= 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the list says whether it is a real one.
    let Some(console) = (unsafe { kernel_handle(console) }) else {
        return E_INVALIDARG;
    };
    match control(RESIZE, console, [size.x as u64, size.y as u64, 0]) {
        Ok(()) => 0,
        Err(_) => E_UNEXPECTED,
    }
}

/// Ends the programs in it. Whatever is left to write still comes out.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ClosePseudoConsole(console: u64) {
    finish(console, false);
}

/// Lets it continue until all its programs exit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleasePseudoConsole(console: u64) -> Hresult {
    // SAFETY: the list says whether it is a real one.
    match unsafe { kernel_handle(console) } {
        Some(console) => match control(CLOSE_PSEUDO, console, [1, 0, 0]) {
            Ok(()) => 0,
            Err(_) => E_UNEXPECTED,
        },
        None => E_INVALIDARG,
    }
}

fn finish(console: u64, wait: bool) {
    let mut open = OPEN.lock();
    let Some(at) = open.iter().position(|&one| one == console) else {
        return;
    };
    open.swap_remove(at);
    drop(open);
    // SAFETY: it was in the list, and nobody else can find it any more.
    let console = unsafe { Box::from_raw(console as *mut Console) };
    let _ = control(CLOSE_PSEUDO, console.handle, [wait as u64, 0, 0]);
    // Whoever reads what is typed may be waiting forever.
    crate::power::CancelSynchronousIo(console.reader);
    close(console.reader);
    close(console.handle);
}

/// The thread that sends to the terminal what is written.
unsafe extern "system" fn send_output(work: *mut Work) -> u32 {
    // SAFETY: it is the one that `CreatePseudoConsole` has prepared.
    let work = unsafe { Box::from_raw(work) };
    let mut buffer = alloc::vec![0_u8; 32 << 10];
    let mut is_listening = true;
    let mut send = |data: &[u8]| {
        let (mut rest, mut written) = (data, 0);
        while is_listening && !rest.is_empty() {
            let (start, count) = (rest.as_ptr(), rest.len() as u32);
            // SAFETY: the data lasts as long as the call.
            let done = unsafe { WriteFile(work.pipe, start, count, &mut written, ptr::null_mut()) };
            // Even if nobody is listening any more, the programs continue.
            is_listening = done != 0 && written > 0;
            rest = &rest[(written as usize).min(rest.len())..];
        }
    };
    if work.asks {
        send(b"\x1B[6n");
    }
    loop {
        let mut count = 0_u32;
        let (start, most) = (buffer.as_mut_ptr() as u64, buffer.len() as u64);
        let read = control(
            READ_PSEUDO,
            work.console,
            [start, most, &raw mut count as u64],
        );
        if read.is_err() || count == 0 {
            break;
        }
        send(&buffer[..count as usize]);
    }
    close(work.pipe);
    close(work.console);
    0
}

/// The thread that turns what the terminal sends into keys.
unsafe extern "system" fn take_input(work: *mut Work) -> u32 {
    // SAFETY: it is the one that `CreatePseudoConsole` has prepared.
    let work = unsafe { Box::from_raw(work) };
    let mut keys = Keys {
        console: work.console,
        asks: work.asks,
        pending: String::new(),
        half: None,
    };
    let (mut buffer, mut bytes) = ([0_u8; 4096], Vec::new());
    loop {
        let (mut count, size) = (0, buffer.len() as u32);
        // SAFETY: the memory lasts as long as the call.
        let done = unsafe {
            let start = buffer.as_mut_ptr();
            ReadFile(work.pipe, start, size, &mut count, ptr::null_mut())
        };
        if done == 0 || count == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..count as usize]);
        // A split character waits for the rest.
        let whole = match core::str::from_utf8(&bytes) {
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            _ => bytes.len(),
        };
        let rest = bytes.split_off(whole);
        let text = String::from_utf8_lossy(&bytes);
        if !keys.take(&text) {
            break;
        }
        bytes = rest;
    }
    close(work.pipe);
    close(work.console);
    0
}

const ESCAPE: char = '\x1B';

struct Keys {
    console: u64,
    asks: bool,
    /// An incomplete sequence.
    pending: String,
    /// The first half of a character sent as a Win32 key.
    half: Option<u16>,
}

/// The length of the escape sequence that a text starts with, or nothing if it is incomplete.
fn sequence_length(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().skip(1);
    let (at, first) = chars.next()?;
    match first {
        '[' => chars
            .find(|(_, c)| matches!(c, '@'..='~'))
            .map(|(at, _)| at + 1),
        'O' => chars.next().map(|(at, c)| at + c.len_utf8()),
        _ => Some(at + first.len_utf8()),
    }
}

impl Keys {
    /// Returns whether to continue.
    fn take(&mut self, new: &str) -> bool {
        self.pending.push_str(new);
        let text = core::mem::take(&mut self.pending);
        let mut rest = &text[..];
        let mut records = Vec::new();
        while let Some(first) = rest.chars().next() {
            if first != ESCAPE || rest.len() == 1 {
                // A lone escape is the key.
                self.character(first, 0, &mut records);
                rest = &rest[first.len_utf8()..];
                continue;
            }
            let Some(length) = sequence_length(rest) else {
                self.pending = rest.into();
                break;
            };
            let (sequence, after) = rest.split_at(length);
            self.sequence(sequence, &mut records);
            rest = after;
        }
        self.send(&records)
    }

    fn send(&self, mut records: &[InputRecord]) -> bool {
        /// What fits at once in the queue of the kernel.
        const ROOM: usize = 256;
        const AT_ONCE: usize = 64;
        while !records.is_empty() {
            let mut waiting = 0_u32;
            if control(COUNT, self.console, [&raw mut waiting as u64, 0, 0]).is_err() {
                return false;
            }
            // When pasting a lot, it has to wait for the program to read it.
            if waiting as usize + AT_ONCE > ROOM {
                crate::thread::Sleep(5);
                continue;
            }
            let (some, rest) = records.split_at(AT_ONCE.min(records.len()));
            let arguments = [some.as_ptr() as u64, some.len() as u64, 0];
            if control(WRITE_RECORDS, self.console, arguments).is_err() {
                return false;
            }
            records = rest;
        }
        true
    }

    /// Sequences reach the program that wants them as such.
    fn wants_sequences(&self) -> bool {
        let mut mode = 0_u32;
        control(GET_MODE, self.console, [&raw mut mode as u64, 0, 0]).is_ok()
            && mode & VIRTUAL_INPUT != 0
    }

    fn sequence(&mut self, text: &str, records: &mut Vec<InputRecord>) {
        let Some(last) = text.chars().last() else {
            return;
        };
        let body = &text[2.min(text.len() - last.len_utf8())..text.len() - last.len_utf8()];
        let is_control = text.starts_with("\x1B[");
        let mut numbers = body.split(';').map(|part| part.parse().unwrap_or(0_u32));
        let mut number = || numbers.next().unwrap_or(0);
        if is_control && last == '_' {
            // `ESC [ tecla ; marca ; carácter ; pulsada ; estado ; veces _`
            let [key, scan, character, down, state, repeat] = [(); 6].map(|()| number());
            records.push(InputRecord {
                kind: InputRecord::KEY,
                down: down.min(1),
                repeat: repeat.max(1) as u16,
                key: key as u16,
                scan: scan as u16,
                character: character as u16,
                state,
                ..InputRecord::default()
            });
            return;
        }
        if is_control && last == 'R' && self.asks {
            self.asks = false;
            let (row, col) = (number(), number());
            let place = [col.max(1) as u64 - 1, row.max(1) as u64 - 1, 0];
            let _ = control(SET_POSITION, self.console, place);
            return;
        }
        if self.wants_sequences() {
            let mut units = [0; 2];
            for unit in text
                .chars()
                .flat_map(|c| c.encode_utf16(&mut units).to_vec())
            {
                records.push(press(0, unit, 0));
            }
            return;
        }
        // Alt and another key.
        if !is_control && !text.starts_with("\x1BO") {
            self.character(last, LEFT_ALT, records);
            return;
        }
        let (first, second) = (number(), number());
        let modifiers = match last {
            '~' | 'A'..='S' if second > 0 => second - 1,
            _ => 0,
        };
        let mut state = [(1, SHIFT), (2, LEFT_ALT), (4, LEFT_CONTROL)]
            .iter()
            .filter(|(bit, _)| modifiers & bit != 0)
            .fold(0, |state, (_, flag)| state | flag);
        let key = match (last, first) {
            ('A', _) => 0x26,
            ('B', _) => 0x28,
            ('C', _) => 0x27,
            ('D', _) => 0x25,
            ('E', _) => 0x0C,
            ('H', _) | ('~', 1 | 7) => 0x24,
            ('F', _) | ('~', 4 | 8) => 0x23,
            ('~', 2) => 0x2D,
            ('~', 3) => 0x2E,
            ('~', 5) => 0x21,
            ('~', 6) => 0x22,
            ('P'..='S', _) => 0x70 + (last as u16 - 'P' as u16),
            ('~', 11..=15) => 0x70 + first as u16 - 11,
            ('~', 17..=21) => 0x75 + first as u16 - 17,
            ('~', 23 | 24) => 0x7A + first as u16 - 23,
            ('Z', _) => {
                self.both(press(0x09, 0x09, SHIFT), records);
                return;
            }
            // The others do not belong to any key.
            _ => return,
        };
        if (0x21..=0x2E).contains(&key) {
            state |= ENHANCED;
        }
        self.both(press(key, 0, state), records);
    }

    /// What is typed to write a character.
    fn character(&mut self, c: char, state: u32, records: &mut Vec<InputRecord>) {
        let mut units = [0; 2];
        let units = c.encode_utf16(&mut units);
        let (key, unit, more) = match c {
            '\r' => (0x0D, 0x0D, 0),
            '\t' => (0x09, 0x09, 0),
            '\x7F' => (0x08, 0x08, 0),
            '\x08' => (0x08, 0x7F, LEFT_CONTROL),
            ESCAPE => (0x1B, 0x1B, 0),
            '\0' => (0x20, 0, LEFT_CONTROL),
            // Ctrl and a letter.
            '\x01'..='\x1A' => (c as u16 + 0x40, c as u16, LEFT_CONTROL),
            '\x1C'..='\x1F' => (0, c as u16, LEFT_CONTROL),
            'A'..='Z' => (c as u16, c as u16, SHIFT),
            'a'..='z' => (c as u16 - 0x20, c as u16, 0),
            '0'..='9' | ' ' => (c as u16, c as u16, 0),
            _ => {
                for &mut unit in units {
                    self.both(press(0, unit, state), records);
                }
                return;
            }
        };
        self.both(press(key, unit, state | more), records);
    }

    /// Presses a key and releases it.
    fn both(&mut self, record: InputRecord, records: &mut Vec<InputRecord>) {
        self.half = None;
        records.extend([record, InputRecord { down: 0, ..record }]);
    }
}

fn press(key: u16, character: u16, state: u32) -> InputRecord {
    InputRecord {
        kind: InputRecord::KEY,
        down: 1,
        repeat: 1,
        key,
        character,
        state,
        ..InputRecord::default()
    }
}

// --- The attributes of a new process ---

/// `PROC_THREAD_ATTRIBUTE_LIST`, which is specific to each system.
#[repr(C)]
pub struct Attributes {
    room: u32,
    count: u32,
    flags: u64,
}

/// One of those that follow.
#[repr(C)]
#[derive(Clone, Copy)]
struct Attribute {
    kind: u64,
    value: u64,
    size: u64,
}

pub const PARENT_PROCESS: u64 = 0x2_0000;
const HANDLE_LIST: u64 = 0x2_0002;
const JOB_LIST: u64 = 0x2_000D;
const CAPABILITIES: u64 = 0x2_0009;
const PACKAGES_POLICY: u64 = 0x2_000F;
const PSEUDO_CONSOLE: u64 = 0x2_0016;

unsafe fn slots(list: *mut Attributes) -> *mut Attribute {
    // SAFETY: they go right after it.
    unsafe { list.add(1).cast() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeProcThreadAttributeList(
    list: *mut Attributes,
    count: u32,
    flags: u32,
    size: *mut usize,
) -> crate::Bool {
    const MOST: u32 = 64;
    if flags != 0 || count > MOST || size.is_null() {
        return crate::fail(crate::error::INVALID_PARAMETER);
    }
    let needed = size_of::<Attributes>() + count as usize * size_of::<Attribute>();
    // SAFETY: the caller guarantees it.
    unsafe {
        let given = core::mem::replace(&mut *size, needed);
        if list.is_null() || given < needed {
            return crate::fail(crate::error::INSUFFICIENT_BUFFER);
        }
        *list = Attributes {
            room: count,
            count: 0,
            flags: 0,
        };
    }
    crate::TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UpdateProcThreadAttribute(
    list: *mut Attributes,
    flags: u32,
    kind: u64,
    value: u64,
    size: u64,
    _previous: u64,
    _returned: u64,
) -> crate::Bool {
    const BAD_LENGTH: u32 = 24;
    const ALREADY_EXISTS: u32 = 698;
    if list.is_null() || flags != 0 {
        return crate::fail(crate::error::INVALID_PARAMETER);
    }
    let fits = match kind {
        PARENT_PROCESS | PSEUDO_CONSOLE => size == 8,
        CAPABILITIES => size == size_of::<Capabilities>() as u64,
        PACKAGES_POLICY => size == 4,
        HANDLE_LIST | JOB_LIST => size > 0 && size.is_multiple_of(8),
        _ => true,
    };
    if !fits {
        return crate::fail(BAD_LENGTH);
    }
    // SAFETY: `InitializeProcThreadAttributeList` prepared the list.
    unsafe {
        let used = core::slice::from_raw_parts(slots(list), (*list).count as usize);
        if used.iter().any(|one| one.kind == kind) {
            return crate::fail(ALREADY_EXISTS);
        }
        if (*list).count == (*list).room {
            return crate::fail(crate::error::INSUFFICIENT_BUFFER);
        }
        let new = Attribute { kind, value, size };
        slots(list).add((*list).count as usize).write(new);
        (*list).count += 1;
    }
    crate::TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteProcThreadAttributeList(_list: *mut Attributes) {}

/// What windrost understands of a list. The rest are security limits that it does not have.
#[derive(Default)]
pub struct Wanted {
    pub console: u64,
    pub parent: u64,
    pub handles: Option<(*const u64, u64)>,
    pub jobs: Option<(*const u64, u64)>,
    pub confinement: Option<Capabilities>,
    /// It does not want to belong to the group of all the confined ones.
    pub is_less: bool,
}

pub unsafe fn wanted(list: *mut Attributes) -> Wanted {
    let mut wanted = Wanted::default();
    if list.is_null() {
        return wanted;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        for one in core::slice::from_raw_parts(slots(list), (*list).count as usize) {
            match one.kind {
                // The value is the handle itself, not its address.
                PSEUDO_CONSOLE => wanted.console = kernel_handle(one.value).unwrap_or(u64::MAX),
                PARENT_PROCESS => wanted.parent = *(one.value as *const u64),
                HANDLE_LIST => wanted.handles = Some((one.value as *const u64, one.size / 8)),
                JOB_LIST => wanted.jobs = Some((one.value as *const u64, one.size / 8)),
                CAPABILITIES => wanted.confinement = Some(*(one.value as *const Capabilities)),
                PACKAGES_POLICY => wanted.is_less = *(one.value as *const u32) & 1 != 0,
                _ => {}
            }
        }
    }
    wanted
}
