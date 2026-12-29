//! Streams: `FILE` and the functions of `stdio.h`.

use crate::Global;
use crate::convert::modern;
use crate::errno::{self, EINVAL};
use crate::files::{self, Encoding, Entry};
use crate::locale::{decode, encode, push_units, to_bytes};
use crate::strings::{bytes, slice, wide};
use crate::sys::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

/// `FILE` of `msvcrt`. Programs compiled with its macros look at `flags` and, on seeing `count` at
/// zero, call `_filbuf` or `_flsbuf`. It is only something else in the streams of the C++ library,
/// which reads by itself what is between `base` and `next` plus `count`: see [`share`].
#[repr(C)]
pub struct File {
    next: u64,
    count: i32,
    stream: *mut Stream,
    flags: i32,
    file: i32,
    base: u64,
    name: u64,
}

const _: () = assert!(size_of::<File>() == 48);

const READ: i32 = 1;
const WRITE: i32 = 2;
const END: i32 = 0x10;
const ERROR: i32 = 0x20;
const BOTH: i32 = 0x80;
/// The C++ library has asked where the buffer is.
const SHARED: i32 = 0x100_0000;

#[derive(Clone, Copy, PartialEq)]
enum Buffering {
    Full,
    /// It is flushed at the end of each call: console and `stderr`.
    Call,
}

struct Stream {
    section: CriticalSection,
    buffering: Buffering,
    capacity: usize,
    /// Bytes of the file: to be read from `at`, or to be written.
    buffer: Vec<u8>,
    at: usize,
    /// Positions of the line feeds whose carriage return has already been removed from `buffer`.
    lines: Vec<usize>,
    writing: bool,
    /// What was returned with `ungetc`.
    returned: Vec<u16>,
    /// Second half of a UTF-16 character.
    half: Option<u16>,
    /// Process of `_popen`.
    process: u64,
    /// How many times the thread that has it has locked it.
    uses: u32,
}

const CAPACITY: usize = 4096;
const FIXED: usize = 20;

/// The first three are `stdin`, `stdout` and `stderr`.
#[unsafe(no_mangle)]
pub static _iob: Global<[File; FIXED]> = Global::new([const { File::EMPTY }; FIXED]);

/// All the open streams.
struct Open(Vec<*mut File>);
static OPEN: Lock<Open> = Lock::new(Open(Vec::new()));

impl File {
    const EMPTY: Self = Self {
        next: 0,
        count: 0,
        stream: ptr::null_mut(),
        flags: 0,
        file: -1,
        base: 0,
        name: 0,
    };
}

fn attach(file: *mut File, number: i32, flags: i32, buffering: Buffering) {
    let mut stream = Box::new(Stream {
        section: CriticalSection([0; 40]),
        buffering,
        capacity: CAPACITY,
        buffer: Vec::new(),
        at: 0,
        lines: Vec::new(),
        writing: false,
        returned: Vec::new(),
        half: None,
        process: 0,
        uses: 0,
    });
    // SAFETY: `file` is an own block not used yet.
    unsafe {
        InitializeCriticalSection(&mut stream.section);
        *file = File {
            stream: Box::into_raw(stream),
            flags,
            file: number,
            ..File::EMPTY
        };
    }
    OPEN.lock().0.push(file);
}

pub fn init() {
    crate::locale::init_locks();
    files::init();
    for (index, flags) in [READ, WRITE, WRITE].into_iter().enumerate() {
        let is_device = files::entry(index as i32).is_some_and(|entry| entry.device);
        let buffering = if index == 2 || index == 1 && is_device {
            Buffering::Call
        } else {
            Buffering::Full
        };
        attach(standard(index), index as i32, flags, buffering);
    }
    errno::set(0);
}

fn standard(index: usize) -> *mut File {
    _iob.get().cast::<File>().wrapping_add(index)
}

pub fn input() -> *mut File {
    standard(0)
}

pub fn output() -> *mut File {
    standard(1)
}

pub fn write_error(text: &[u8]) {
    // SAFETY: `stderr` existe siempre.
    unsafe { write(standard(2), text) };
}

#[unsafe(no_mangle)]
pub extern "C" fn __iob_func() -> *mut File {
    standard(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn __acrt_iob_func(index: u32) -> *mut File {
    standard(index as usize)
}

/// A stream while a thread uses it.
pub struct Locked(*mut File);

/// Locks the stream until the result is released.
pub unsafe fn lock(file: *mut File) -> Locked {
    unsafe {
        _lock_file(file);
        if let Some(stream) = (*file).stream.as_mut() {
            stream.uses += 1;
            if stream.uses == 1 {
                take_back(&mut *file, stream);
            }
        }
    }
    Locked(file)
}

/// Notes what the C++ library has read by itself since the last time.
fn take_back(file: &mut File, stream: &mut Stream) {
    if file.base != 0 {
        stream.at = (file.next - stream.buffer.as_ptr() as u64) as usize;
        (file.base, file.next, file.count) = (0, 0, 0);
    }
}

/// Lets the C++ library read by itself, and go back over what has been read. It only sees up to the
/// next byte that text mode would change: for that one it has to call.
fn share(file: &mut File, stream: &Stream) {
    if file.flags & SHARED == 0 || stream.writing || !stream.returned.is_empty() {
        return;
    }
    if let Some((start, end)) = stream.plain(file.file) {
        let base = stream.buffer.as_ptr() as u64;
        file.base = base + start as u64;
        file.next = base + stream.at as u64;
        file.count = (end - stream.at) as i32;
    }
}

impl Stream {
    /// Bytes of the file that have been read ahead.
    fn unread(&self) -> usize {
        let removed = self.lines.iter().filter(|&&line| line >= self.at).count();
        self.buffer.len() - self.at + removed
    }

    fn forget(&mut self) {
        self.buffer.clear();
        self.lines.clear();
        self.at = 0;
    }

    /// Removes the carriage returns of the line endings starting from `start`.
    fn join_lines(&mut self, start: usize) {
        let mut to = start;
        for from in start..self.buffer.len() {
            let byte = self.buffer[from];
            if byte == b'\r' && self.buffer.get(from + 1) == Some(&b'\n') {
                self.lines.push(to);
                continue;
            }
            self.buffer[to] = byte;
            to += 1;
        }
        self.buffer.truncate(to);
    }

    /// The bytes around the current one that are read as they are; `None` if there are none.
    fn plain(&self, number: i32) -> Option<(usize, usize)> {
        let entry = files::entry(number)?;
        if self.buffer.is_empty() || entry.encoding != Encoding::Local {
            return None;
        }
        if !entry.text {
            return Some((0, self.buffer.len()));
        }
        // Those already have the line endings of `join_lines`, except one that is cut in half.
        let changes = |at: usize| match self.buffer[at] {
            b'\r' => at + 1 == self.buffer.len(),
            byte => byte == 0x1A,
        };
        let end = (self.at..self.buffer.len()).find(|&at| changes(at));
        Some((0, end.unwrap_or(self.buffer.len())))
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        // SAFETY: this thread locked it.
        unsafe {
            if let Some(stream) = (*self.0).stream.as_mut() {
                stream.uses -= 1;
                if stream.uses == 0 {
                    share(&mut *self.0, stream);
                }
            }
            _unlock_file(self.0);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _lock_file(file: *mut File) {
    unsafe {
        if !(*file).stream.is_null() {
            EnterCriticalSection(&raw mut (*(*file).stream).section);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _unlock_file(file: *mut File) {
    unsafe {
        if !(*file).stream.is_null() {
            LeaveCriticalSection(&raw mut (*(*file).stream).section);
        }
    }
}

impl Locked {
    fn file(&mut self) -> &mut File {
        // SAFETY: the lock gives exclusive access.
        unsafe { &mut *self.0 }
    }

    /// `None` if the stream is closed.
    fn parts(&mut self) -> Option<(&mut File, &mut Stream, Entry)> {
        // SAFETY: same as above; the stream is a separate block.
        let (file, stream) = unsafe {
            let file = &mut *self.0;
            (&mut *self.0, file.stream.as_mut()?)
        };
        let entry = files::entry(file.file);
        if entry.is_none() {
            file.flags |= ERROR;
        }
        Some((file, stream, entry?))
    }

    /// Writes what is pending.
    fn flush(&mut self) -> bool {
        let Some((file, stream, entry)) = self.parts() else {
            return false;
        };
        file.count = 0;
        if !stream.writing || stream.buffer.is_empty() {
            return true;
        }
        let done = files::write_raw(entry, &stream.buffer) == Some(stream.buffer.len());
        stream.buffer.clear();
        if !done {
            file.flags |= ERROR;
        }
        done
    }

    /// Prepares the stream for writing, forgetting what was read ahead.
    fn start_writing(&mut self) -> bool {
        let Some((file, stream, entry)) = self.parts() else {
            return false;
        };
        file.count = 0;
        if file.flags & (WRITE | BOTH) == 0 {
            file.flags |= ERROR;
            errno::set(errno::EBADF);
            return false;
        }
        if !stream.writing {
            let unread = stream.unread();
            if unread > 0 {
                files::seek(entry, -(unread as i64), 1);
            }
            stream.forget();
            stream.returned.clear();
            stream.writing = true;
        }
        file.flags &= !END;
        true
    }

    fn start_reading(&mut self) -> bool {
        let Some((file, stream, _)) = self.parts() else {
            return false;
        };
        file.count = 0;
        if file.flags & (READ | BOTH) == 0 {
            file.flags |= ERROR;
            errno::set(errno::EBADF);
            return false;
        }
        if stream.writing {
            self.flush();
            if let Some((_, stream, _)) = self.parts() {
                stream.writing = false;
                stream.at = 0;
            }
        }
        true
    }

    /// Makes sure there is one more byte to read starting from `ahead`.
    fn fill(&mut self, ahead: usize) -> bool {
        let Some((file, stream, entry)) = self.parts() else {
            return false;
        };
        if stream.at + ahead < stream.buffer.len() {
            return true;
        }
        if file.flags & END != 0 && entry.device {
            return false;
        }
        // Before waiting for the keyboard, what has already been written is shown.
        if entry.device && file.file == 0 {
            // SAFETY: `stdout` existe siempre.
            unsafe { fflush(output()) };
        }
        let read = stream.at;
        stream.buffer.drain(..read);
        stream.lines.retain_mut(|line| {
            let is_unread = *line >= read;
            *line = line.wrapping_sub(read);
            is_unread
        });
        stream.at = 0;
        let start = stream.buffer.len();
        stream.buffer.resize(start + stream.capacity.max(16), 0);
        let count = files::read_raw(entry, &mut stream.buffer[start..]);
        stream.buffer.truncate(start + count.unwrap_or(0));
        if file.flags & SHARED != 0 && entry.text && entry.encoding == Encoding::Local {
            stream.join_lines(start.saturating_sub(1));
        }
        match count {
            None => file.flags |= ERROR,
            Some(0) if ahead == 0 => file.flags |= END,
            Some(count) => return count > 0,
        }
        false
    }

    /// Next byte, with line endings already translated.
    fn byte(&mut self) -> Option<u8> {
        if let Some((file, stream, _)) = self.parts()
            && let Some(c) = stream.returned.pop()
        {
            file.flags &= !END;
            return Some(c as u8);
        }
        if !self.start_reading() || !self.fill(0) {
            return None;
        }
        let (file, stream, entry) = self.parts()?;
        let byte = stream.buffer[stream.at];
        if !entry.text {
            stream.at += 1;
            return Some(byte);
        }
        if byte == 0x1A && !entry.device {
            file.flags |= END;
            return None;
        }
        if byte == b'\r' && self.fill(1) {
            let (_, stream, _) = self.parts()?;
            // Both may already have been joined into one.
            let is_joined = stream.buffer[stream.at] == b'\n';
            stream.at += 1;
            if is_joined {
                return Some(b'\n');
            }
            // The return of a joined line feed has already been removed: this one is another.
            let is_whole = stream.lines.contains(&stream.at);
            if stream.buffer[stream.at] == b'\n' && !is_whole {
                stream.at += 1;
                return Some(b'\n');
            }
            return Some(byte);
        }
        self.parts()?.1.at += 1;
        Some(byte)
    }

    fn unit(&mut self) -> Option<u16> {
        let (_, stream, entry) = self.parts()?;
        if let Some(c) = stream.returned.pop() {
            return Some(c);
        }
        if let Some(half) = stream.half.take() {
            return Some(half);
        }
        if entry.encoding == Encoding::Utf16 || !entry.text {
            let mut read = || {
                if !self.start_reading() || !self.fill(0) {
                    return None;
                }
                let (_, stream, _) = self.parts()?;
                stream.at += 1;
                Some(stream.buffer[stream.at - 1])
            };
            let unit = u16::from_le_bytes([read()?, read()?]);
            if unit == b'\r' as u16 && entry.text {
                // The following line feed comes out in the next read.
                let next = u16::from_le_bytes([read()?, read()?]);
                if next == b'\n' as u16 {
                    return Some(next);
                }
                self.parts()?.1.returned.push(next);
            }
            return Some(unit);
        }
        let mut character = alloc::vec![self.byte()?];
        let is_utf8 = entry.encoding == Encoding::Utf8;
        while character.len() < 4 {
            let complete = if is_utf8 {
                core::str::from_utf8(&character).is_ok()
            } else {
                decode(&character).is_some()
            };
            if complete {
                break;
            }
            character.push(self.byte()?);
        }
        let mut units = Vec::new();
        if is_utf8 {
            let text = core::str::from_utf8(&character).ok()?;
            units.extend(text.encode_utf16());
        } else {
            push_units(decode(&character)?.1, &mut units);
        }
        self.parts()?.1.half = units.get(1).copied();
        units.first().copied()
    }

    /// Adds text to what is pending to be written.
    fn put(&mut self, data: &[u8]) -> bool {
        if !self.start_writing() {
            return false;
        }
        let Some((_, stream, entry)) = self.parts() else {
            return false;
        };
        if entry.text && data.contains(&b'\n') {
            files::expand_lines(data, &mut stream.buffer);
        } else {
            stream.buffer.extend_from_slice(data);
        }
        if stream.buffering == Buffering::Call || stream.buffer.len() >= stream.capacity {
            return self.flush();
        }
        true
    }

    fn put_wide(&mut self, text: &[u16]) -> bool {
        let Some((_, _, entry)) = self.parts() else {
            return false;
        };
        if !entry.text && entry.encoding == Encoding::Local {
            let bytes: Vec<u8> = text.iter().flat_map(|c| c.to_le_bytes()).collect();
            return self.put(&bytes);
        }
        if entry.encoding != Encoding::Local {
            return self.start_writing() && self.flush() && files::write_unicode(entry, text);
        }
        match to_bytes(text) {
            Some(bytes) => self.put(&bytes),
            None => {
                // What comes before does get written.
                let mut start = Vec::new();
                for &c in text {
                    if !encode(c as u32, &mut start) {
                        break;
                    }
                }
                self.put(&start);
                self.file().flags |= ERROR;
                false
            }
        }
    }

    fn position(&mut self) -> i64 {
        let Some((_, stream, entry)) = self.parts() else {
            return -1;
        };
        let position = files::seek(entry, 0, 1);
        if position < 0 {
            return -1;
        }
        if stream.writing {
            return position + stream.buffer.len() as i64;
        }
        let unread = stream.unread() + stream.returned.len();
        position - unread as i64
    }

    fn seek(&mut self, mut distance: i64, origin: i32) -> bool {
        if origin == 1 {
            let position = self.position();
            if position < 0 {
                return false;
            }
            distance += position;
        }
        let flushed = self.flush();
        let Some((file, stream, entry)) = self.parts() else {
            return false;
        };
        stream.forget();
        stream.writing = false;
        stream.returned.clear();
        stream.half = None;
        file.flags &= !END;
        files::seek(entry, distance, if origin == 1 { 0 } else { origin }) >= 0 && flushed
    }
}

// --- Opening and closing ---

fn new_file() -> *mut File {
    let start = _iob.get().cast::<File>();
    let open = OPEN.lock();
    let mut fixed = (3..FIXED).map(|index| start.wrapping_add(index));
    // SAFETY: they are elements of `_iob`, which are only taken with this lock.
    let free = fixed.find(|&file| unsafe { (*file).stream.is_null() } && !open.0.contains(&file));
    drop(open);
    free.unwrap_or_else(|| Box::into_raw(Box::new(File::EMPTY)))
}

fn open_number(number: i32, reads: bool, writes: bool) -> *mut File {
    let flags = match (reads, writes) {
        (true, true) => BOTH,
        (true, false) => READ,
        _ => WRITE,
    };
    let is_device = files::entry(number).is_some_and(|entry| entry.device);
    let buffering = if is_device && writes {
        Buffering::Call
    } else {
        Buffering::Full
    };
    let file = new_file();
    attach(file, number, flags, buffering);
    file
}

fn open(path: &[u16], mode: &[u16], share: i32) -> *mut File {
    let Some((flags, reads, writes)) = files::parse_mode(mode) else {
        errno::set(EINVAL);
        return ptr::null_mut();
    };
    let number = files::open(path, flags, share, 0x180);
    if number < 0 {
        return ptr::null_mut();
    }
    open_number(number, reads, writes)
}

/// Flushes and closes the stream. Also returns the process of `_popen`.
unsafe fn close(file: *mut File) -> (i32, u64) {
    unsafe {
        if file.is_null() || (*file).stream.is_null() {
            errno::set(EINVAL);
            return (-1, 0);
        }
        let mut locked = lock(file);
        let flushed = locked.flush();
        OPEN.lock().0.retain(|&open| open != file);
        let stream = (*file).stream;
        let number = (*file).file;
        LeaveCriticalSection(&raw mut (*stream).section);
        core::mem::forget(locked);
        DeleteCriticalSection(&raw mut (*stream).section);
        let process = Box::from_raw(stream).process;
        *file = File::EMPTY;
        let fixed = _iob.get().cast::<File>();
        if !(fixed..fixed.add(FIXED)).contains(&file) {
            drop(Box::from_raw(file));
        }
        let closed = files::_close(number);
        (if flushed && closed == 0 { 0 } else { -1 }, process)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fclose(file: *mut File) -> i32 {
    unsafe { close(file).0 }
}

macro_rules! open_family {
    ($unit:ty, $fopen:ident $fopen_s:ident $fsopen:ident $freopen:ident $freopen_s:ident
     $fdopen:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fopen(name: *const $unit, mode: *const $unit) -> *mut File {
            unsafe { $fsopen(name, mode, 0x40) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fsopen(
            name: *const $unit,
            mode: *const $unit,
            share: i32,
        ) -> *mut File {
            if name.is_null() || mode.is_null() {
                errno::set(EINVAL);
                return ptr::null_mut();
            }
            unsafe { open(&path(name), &<$unit>::to_wide(slice(mode)), share) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fopen_s(
            file: *mut *mut File,
            name: *const $unit,
            mode: *const $unit,
        ) -> i32 {
            unsafe {
                *file = $fsopen(name, mode, 0x80);
                if (*file).is_null() {
                    errno::thread_data().errno
                } else {
                    0
                }
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $freopen(
            name: *const $unit,
            mode: *const $unit,
            file: *mut File,
        ) -> *mut File {
            unsafe { reopen(&path(name), &<$unit>::to_wide(slice(mode)), file) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $freopen_s(
            result: *mut *mut File,
            name: *const $unit,
            mode: *const $unit,
            file: *mut File,
        ) -> i32 {
            unsafe {
                *result = $freopen(name, mode, file);
                if (*result).is_null() {
                    errno::thread_data().errno
                } else {
                    0
                }
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fdopen(number: i32, mode: *const $unit) -> *mut File {
            let mode = files::parse_mode(&<$unit>::to_wide(unsafe { slice(mode) }));
            match (files::entry(number), mode) {
                (Some(_), Some((flags, reads, writes))) => {
                    if flags & (files::O_TEXT | files::O_BINARY) != 0 {
                        files::_setmode(number, flags & (files::O_TEXT | files::O_BINARY));
                    }
                    open_number(number, reads, writes)
                }
                _ => {
                    errno::set(EINVAL);
                    ptr::null_mut()
                }
            }
        }
    };
}

open_family!(u8, fopen fopen_s _fsopen freopen freopen_s _fdopen);
open_family!(u16, _wfopen _wfopen_s _wfsopen _wfreopen _wfreopen_s _wfdopen);

/// Changes the file of a stream, keeping its address and its number.
unsafe fn reopen(path: &[u16], mode: &[u16], file: *mut File) -> *mut File {
    let Some((flags, reads, writes)) = files::parse_mode(mode) else {
        errno::set(EINVAL);
        return ptr::null_mut();
    };
    unsafe {
        let old = (*file).file;
        let shared = (*file).flags & SHARED;
        close(file);
        let mut number = files::open(path, flags, 0x40, 0x180);
        if number < 0 {
            return ptr::null_mut();
        }
        if old >= 0 && number != old {
            files::_dup2(number, old);
            files::_close(number);
            number = old;
        }
        let flags = match (reads, writes) {
            (true, true) => BOTH,
            (true, false) => READ,
            _ => WRITE,
        };
        let buffering = if file == standard(2) {
            Buffering::Call
        } else {
            Buffering::Full
        };
        attach(file, number, flags | shared, buffering);
    }
    file
}

pub fn with_process(number: i32, reads: bool, process: u64) -> *mut File {
    let file = open_number(number, reads, !reads);
    // SAFETY: it has just been created.
    unsafe { (*(*file).stream).process = process };
    file
}

/// Closes the stream and returns the process there was at the other end.
pub unsafe fn close_process(file: *mut File) -> Option<u64> {
    let (_, process) = unsafe { close(file) };
    (process != 0).then_some(process)
}

/// Flushes all the streams. Returns how many there were.
pub fn flush_all() -> i32 {
    let open = OPEN.lock().0.clone();
    for &file in &open {
        // SAFETY: the list only has open streams.
        unsafe { lock(file).flush() };
    }
    open.len() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _flushall() -> i32 {
    flush_all()
}

#[unsafe(no_mangle)]
pub extern "C" fn _fcloseall() -> i32 {
    let open = OPEN.lock().0.clone();
    let mut closed = 0;
    for file in open {
        if (0..3).all(|i| file != standard(i)) {
            // SAFETY: same as above.
            unsafe { close(file) };
            closed += 1;
        }
    }
    closed
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fflush(file: *mut File) -> i32 {
    if file.is_null() {
        flush_all();
        return 0;
    }
    if unsafe { lock(file) }.flush() { 0 } else { -1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fflush_nolock(file: *mut File) -> i32 {
    unsafe { fflush(file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn setvbuf(file: *mut File, _buffer: *mut u8, mode: i32, size: usize) -> i32 {
    const UNBUFFERED: i32 = 4;
    if mode & !0x44 != 0 {
        return -1;
    }
    let mut file = unsafe { lock(file) };
    file.flush();
    if let Some((_, stream, _)) = file.parts() {
        stream.buffering = if mode == UNBUFFERED {
            Buffering::Call
        } else {
            Buffering::Full
        };
        if size > 0 && mode != UNBUFFERED {
            stream.capacity = size;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn setbuf(file: *mut File, buffer: *mut u8) {
    let mode = if buffer.is_null() { 4 } else { 0 };
    unsafe { setvbuf(file, buffer, mode, 512) };
}

// --- State and position ---

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fileno(file: *mut File) -> i32 {
    if file.is_null() {
        errno::set(EINVAL);
        return -1;
    }
    unsafe { (*file).file }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn feof(file: *mut File) -> i32 {
    unsafe { (*file).flags & END }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ferror(file: *mut File) -> i32 {
    unsafe { (*file).flags & ERROR }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn clearerr(file: *mut File) {
    unsafe { (*file).flags &= !(END | ERROR) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn clearerr_s(file: *mut File) -> i32 {
    unsafe { clearerr(file) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fseeki64(file: *mut File, distance: i64, origin: i32) -> i32 {
    if unsafe { lock(file) }.seek(distance, origin) {
        0
    } else {
        -1
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fseek(file: *mut File, distance: i32, origin: i32) -> i32 {
    unsafe { _fseeki64(file, distance as i64, origin) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ftelli64(file: *mut File) -> i64 {
    unsafe { lock(file) }.position()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ftell(file: *mut File) -> i32 {
    unsafe { _ftelli64(file) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rewind(file: *mut File) {
    unsafe {
        _fseeki64(file, 0, 0);
        clearerr(file);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetpos(file: *mut File, position: *mut i64) -> i32 {
    unsafe {
        *position = _ftelli64(file);
        if *position < 0 { -1 } else { 0 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsetpos(file: *mut File, position: *const i64) -> i32 {
    unsafe { _fseeki64(file, *position, 0) }
}

// --- Leer ---

pub unsafe fn get(file: *mut File) -> Option<u8> {
    unsafe { lock(file) }.byte()
}

pub unsafe fn get_wide(file: *mut File) -> Option<u16> {
    unsafe { lock(file) }.unit()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetc(file: *mut File) -> i32 {
    unsafe { get(file) }.map_or(-1, i32::from)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn getc(file: *mut File) -> i32 {
    unsafe { fgetc(file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _getc_nolock(file: *mut File) -> i32 {
    unsafe { fgetc(file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fgetc_nolock(file: *mut File) -> i32 {
    unsafe { fgetc(file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _filbuf(file: *mut File) -> i32 {
    unsafe { fgetc(file) }
}

#[unsafe(no_mangle)]
pub extern "C" fn getchar() -> i32 {
    // SAFETY: `stdin` existe siempre.
    unsafe { fgetc(input()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _fgetchar() -> i32 {
    getchar()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetwc(file: *mut File) -> u16 {
    unsafe { get_wide(file) }.unwrap_or(u16::MAX)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn getwc(file: *mut File) -> u16 {
    unsafe { fgetwc(file) }
}

#[unsafe(no_mangle)]
pub extern "C" fn getwchar() -> u16 {
    // SAFETY: `stdin` existe siempre.
    unsafe { fgetwc(input()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ungetc(c: i32, file: *mut File) -> i32 {
    if c == -1 {
        return -1;
    }
    let mut file = unsafe { lock(file) };
    if !file.start_reading() {
        return -1;
    }
    let Some((file, stream, _)) = file.parts() else {
        return -1;
    };
    file.flags &= !END;
    // As in Windows, it takes the place of what was read, so it can still go back further.
    if file.flags & SHARED != 0
        && stream.returned.is_empty()
        && let Some((start, _)) = stream.plain(file.file)
        && start < stream.at
    {
        stream.at -= 1;
        stream.buffer[stream.at] = c as u8;
    } else {
        stream.returned.push(c as u8 as u16);
    }
    c & 0xFF
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ungetc_nolock(c: i32, file: *mut File) -> i32 {
    unsafe { ungetc(c, file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ungetwc(c: u16, file: *mut File) -> u16 {
    if c == u16::MAX {
        return c;
    }
    let mut file = unsafe { lock(file) };
    let Some((file, stream, entry)) = file.parts() else {
        return u16::MAX;
    };
    file.flags &= !END;
    let takes_two = entry.encoding == Encoding::Utf16 || !entry.text;
    if takes_two && !stream.writing && stream.returned.is_empty() && stream.at >= 2 {
        // In its place, so that the position of the file is right.
        stream.at -= 2;
        stream.buffer[stream.at..][..2].copy_from_slice(&c.to_le_bytes());
    } else {
        stream.returned.push(c);
    }
    c
}

/// Reads a line into `target`; returns whether there was anything.
unsafe fn line<T: Copy + PartialEq + From<u8>>(
    target: *mut T,
    size: i32,
    mut next: impl FnMut() -> Option<T>,
) -> bool {
    if target.is_null() || size <= 0 {
        errno::set(EINVAL);
        return false;
    }
    let mut count = 0;
    while count < size as usize - 1 {
        let Some(c) = next() else {
            break;
        };
        unsafe { *target.add(count) = c };
        count += 1;
        if c == T::from(b'\n') {
            break;
        }
    }
    if count > 0 || size == 1 {
        unsafe { *target.add(count) = T::from(0) };
        return true;
    }
    false
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgets(target: *mut u8, size: i32, file: *mut File) -> *mut u8 {
    let mut file = unsafe { lock(file) };
    if unsafe { line(target, size, || file.byte()) } {
        target
    } else {
        ptr::null_mut()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetws(target: *mut u16, size: i32, file: *mut File) -> *mut u16 {
    let mut file = unsafe { lock(file) };
    if unsafe { line(target, size, || file.unit()) } {
        target
    } else {
        ptr::null_mut()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gets_s(target: *mut u8, size: usize) -> *mut u8 {
    let mut file = unsafe { lock(input()) };
    let mut text = Vec::new();
    let mut ended = true;
    while let Some(c) = file.byte() {
        ended = false;
        if c == b'\n' {
            break;
        }
        text.push(c);
    }
    if ended || text.len() >= size {
        return ptr::null_mut();
    }
    unsafe { crate::strings::put(target, &text) };
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gets(target: *mut u8) -> *mut u8 {
    unsafe { gets_s(target, usize::MAX) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fread(
    target: *mut u8,
    size: usize,
    count: usize,
    file: *mut File,
) -> usize {
    let total = size.saturating_mul(count);
    if total == 0 {
        return 0;
    }
    let target = unsafe { core::slice::from_raw_parts_mut(target, total) };
    let mut file = unsafe { lock(file) };
    let mut done = 0;
    while done < total {
        // Binary files are copied in blocks.
        if let Some((_, stream, entry)) = file.parts()
            && !entry.text
            && !stream.writing
            && stream.returned.is_empty()
            && stream.at < stream.buffer.len()
        {
            let available = &stream.buffer[stream.at..];
            let block = available.len().min(total - done);
            target[done..done + block].copy_from_slice(&available[..block]);
            stream.at += block;
            done += block;
            continue;
        }
        let Some(byte) = file.byte() else {
            break;
        };
        target[done] = byte;
        done += 1;
    }
    done / size
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fread_s(
    target: *mut u8,
    room: usize,
    size: usize,
    count: usize,
    file: *mut File,
) -> usize {
    if size.saturating_mul(count) > room {
        errno::set(errno::ERANGE);
        return 0;
    }
    unsafe { fread(target, size, count, file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fread_nolock(
    target: *mut u8,
    size: usize,
    count: usize,
    file: *mut File,
) -> usize {
    unsafe { fread(target, size, count, file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _getw(file: *mut File) -> i32 {
    let mut value = [0; 4];
    let count = unsafe { fread(value.as_mut_ptr(), 1, 4, file) };
    if count == 4 {
        i32::from_le_bytes(value)
    } else {
        -1
    }
}

// --- Escribir ---

pub unsafe fn write(file: *mut File, text: &[u8]) -> i32 {
    if unsafe { lock(file) }.put(text) {
        text.len() as i32
    } else {
        -1
    }
}

pub unsafe fn write_wide(file: *mut File, text: &[u16]) -> i32 {
    if unsafe { lock(file) }.put_wide(text) {
        text.len() as i32
    } else {
        -1
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputc(c: i32, file: *mut File) -> i32 {
    if unsafe { write(file, &[c as u8]) } < 0 {
        -1
    } else {
        c & 0xFF
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn putc(c: i32, file: *mut File) -> i32 {
    unsafe { fputc(c, file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _putc_nolock(c: i32, file: *mut File) -> i32 {
    unsafe { fputc(c, file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fputc_nolock(c: i32, file: *mut File) -> i32 {
    unsafe { fputc(c, file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _flsbuf(c: i32, file: *mut File) -> i32 {
    unsafe { fputc(c, file) }
}

#[unsafe(no_mangle)]
pub extern "C" fn putchar(c: i32) -> i32 {
    // SAFETY: `stdout` existe siempre.
    unsafe { fputc(c, output()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _fputchar(c: i32) -> i32 {
    putchar(c)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputwc(c: u16, file: *mut File) -> u16 {
    if unsafe { write_wide(file, &[c]) } < 0 {
        u16::MAX
    } else {
        c
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn putwc(c: u16, file: *mut File) -> u16 {
    unsafe { fputwc(c, file) }
}

#[unsafe(no_mangle)]
pub extern "C" fn putwchar(c: u16) -> u16 {
    // SAFETY: `stdout` existe siempre.
    unsafe { fputwc(c, output()) }
}

/// These functions return zero in `msvcrt` and another number in `ucrtbase` only if the text is not
/// empty; no program should look at more than the sign.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputs(text: *const u8, file: *mut File) -> i32 {
    unsafe { write(file, bytes(text)) }.min(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputws(text: *const u16, file: *mut File) -> i32 {
    unsafe { write_wide(file, wide(text)) }.min(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn puts(text: *const u8) -> i32 {
    let line = unsafe { [bytes(text), b"\n"].concat() };
    unsafe { write(output(), &line) }.min(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _putws(text: *const u16) -> i32 {
    let line = unsafe { [wide(text), &[b'\n' as u16]].concat() };
    unsafe { write_wide(output(), &line) }.min(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _putw(value: i32, file: *mut File) -> i32 {
    unsafe { write(file, &value.to_le_bytes()) };
    value
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fwrite(
    data: *const u8,
    size: usize,
    count: usize,
    file: *mut File,
) -> usize {
    let total = size.saturating_mul(count);
    if total == 0 {
        return 0;
    }
    let data = unsafe { core::slice::from_raw_parts(data, total) };
    if unsafe { lock(file) }.put(data) {
        count
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fwrite_nolock(
    data: *const u8,
    size: usize,
    count: usize,
    file: *mut File,
) -> usize {
    unsafe { fwrite(data, size, count, file) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_printf_count_output() -> i32 {
    !modern() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_printf_count_output(_value: i32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_output_format() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_output_format(_format: u32) -> u32 {
    0
}

/// Where a stream says what it has read ahead, so that the C++ library reads it without calling.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_stream_buffer_pointers(
    file: *mut File,
    base: *mut *mut u64,
    next: *mut *mut u64,
    count: *mut *mut i32,
) -> i32 {
    if file.is_null() {
        errno::set(EINVAL);
        return EINVAL;
    }
    unsafe {
        let mut locked = lock(file);
        if locked.file().flags & SHARED == 0 {
            locked.file().flags |= SHARED;
            if let Some((_, stream, entry)) = locked.parts()
                && !stream.writing
                && entry.text
                && entry.encoding == Encoding::Local
            {
                stream.buffer.drain(..stream.at);
                stream.at = 0;
                stream.join_lines(0);
            }
        }
        drop(locked);
        if !base.is_null() {
            *base = &raw mut (*file).base;
        }
        if !next.is_null() {
            *next = &raw mut (*file).next;
        }
        if !count.is_null() {
            *count = &raw mut (*file).count;
        }
    }
    0
}
