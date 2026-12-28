//! Files with a number (`_open`, `_read`…), which is what the streams work on.

use crate::errno::{self, EACCES, EBADF, EINVAL, EMFILE, ENOENT};
use crate::sys::*;
use alloc::vec::Vec;
use comun::user::Lock;

const O_WRONLY: i32 = 1;
const O_RDWR: i32 = 2;
const O_APPEND: i32 = 8;
const O_RANDOM: i32 = 0x10;
const O_SEQUENTIAL: i32 = 0x20;
const O_TEMPORARY: i32 = 0x40;
const O_NOINHERIT: i32 = 0x80;
const O_CREAT: i32 = 0x100;
const O_TRUNC: i32 = 0x200;
const O_EXCL: i32 = 0x400;
const O_SHORT_LIVED: i32 = 0x1000;
pub const O_TEXT: i32 = 0x4000;
pub const O_BINARY: i32 = 0x8000;
const O_WTEXT: i32 = 0x1_0000;
const O_U16TEXT: i32 = 0x2_0000;
const O_U8TEXT: i32 = 0x4_0000;
const ANY_MODE: i32 = O_TEXT | O_BINARY | O_WTEXT | O_U16TEXT | O_U8TEXT;

const MAXIMUM: usize = 2048;
const CONTROL_Z: u8 = 0x1A;

/// How UTF-16 texts are stored.
#[derive(Clone, Copy, PartialEq)]
pub enum Encoding {
    /// One byte per character, according to the locale.
    Local,
    Utf16,
    Utf8,
}

#[derive(Clone, Copy)]
pub struct Entry {
    pub handle: u64,
    pub text: bool,
    pub append: bool,
    pub device: bool,
    pub encoding: Encoding,
    /// Extra byte read when looking for the line feed after a carriage return.
    pending: Option<u8>,
}

static TABLE: Lock<Vec<Option<Entry>>> = Lock::new(Vec::new());

const FILE_TYPE_DISK: u32 = 1;
const FILE_TYPE_CHAR: u32 = 2;
const FILE_TYPE_PIPE: u32 = 3;

impl Entry {
    fn new(handle: u64, text: bool) -> Self {
        // SAFETY: admite cualquier valor.
        let device = unsafe { GetFileType(handle) } == FILE_TYPE_CHAR;
        Self {
            handle,
            text,
            append: false,
            device,
            encoding: Encoding::Local,
            pending: None,
        }
    }

    fn set_mode(&mut self, mode: i32) {
        self.text = mode & O_BINARY == 0;
        self.encoding = match mode {
            _ if mode & (O_U16TEXT | O_WTEXT) != 0 => Encoding::Utf16,
            _ if mode & O_U8TEXT != 0 => Encoding::Utf8,
            _ => Encoding::Local,
        };
    }
}

const STANDARD: [u32; 3] = [-10_i32 as u32, -11_i32 as u32, -12_i32 as u32];

pub fn init() {
    let mut table = TABLE.lock();
    for which in STANDARD {
        // SAFETY: it has no requirements.
        let handle = unsafe { GetStdHandle(which) };
        let valid = handle != 0 && handle != INVALID_HANDLE;
        table.push(valid.then(|| Entry::new(handle, true)));
    }
}

/// Data of an open file; if it is not open, records the error.
pub fn entry(file: i32) -> Option<Entry> {
    let found = usize::try_from(file).ok();
    let found = found.and_then(|file| TABLE.lock().get(file).copied().flatten());
    if found.is_none() {
        errno::thread_data().os_error = 0;
        errno::set(EBADF);
    }
    found
}

fn change(file: i32, action: impl FnOnce(&mut Entry)) {
    if let Some(Some(entry)) = TABLE.lock().get_mut(file as usize) {
        action(entry);
    }
}

fn add(entry: Entry) -> i32 {
    let mut table = TABLE.lock();
    let free = table.iter().position(Option::is_none);
    let index = free.unwrap_or(table.len());
    if index >= MAXIMUM {
        drop(table);
        errno::set(EMFILE);
        return -1;
    }
    if index == table.len() {
        table.push(None);
    }
    table[index] = Some(entry);
    drop(table);
    set_standard(index, entry.handle);
    index as i32
}

/// The first three are also those of Windows.
fn set_standard(index: usize, handle: u64) {
    if let Some(&which) = STANDARD.get(index) {
        // SAFETY: it has no requirements.
        unsafe { SetStdHandle(which, handle) };
    }
}

fn check(result: i32) -> i32 {
    if result != 0 {
        0
    } else {
        errno::from_last();
        -1
    }
}

// --- Opening and closing ---

fn default_mode() -> i32 {
    // SAFETY: it is an integer the program chooses.
    unsafe { crate::start::_fmode.get().read_volatile() }
}

const SHARE_READ: i32 = 1;
const SHARE_WRITE: i32 = 2;
const S_IWRITE: i32 = 0x80;

/// `share` is one of the `_SH_` constants.
pub fn open(path: &[u16], flags: i32, share: i32, permissions: i32) -> i32 {
    const CREATE_NEW: u32 = 1;
    const CREATE_ALWAYS: u32 = 2;
    const OPEN_EXISTING: u32 = 3;
    const OPEN_ALWAYS: u32 = 4;
    const TRUNCATE_EXISTING: u32 = 5;
    let access = match flags & 3 {
        0 => GENERIC_READ,
        O_WRONLY => GENERIC_WRITE,
        _ => GENERIC_READ | GENERIC_WRITE,
    };
    let shared = match share {
        0x10 => 0,
        0x20 => SHARE_READ,
        0x30 => SHARE_WRITE,
        0x80 if access == GENERIC_READ => SHARE_READ,
        0x80 => 0,
        _ => SHARE_READ | SHARE_WRITE,
    };
    let creation = match flags & (O_CREAT | O_TRUNC | O_EXCL) {
        0 | O_EXCL => OPEN_EXISTING,
        O_CREAT => OPEN_ALWAYS,
        O_TRUNC => TRUNCATE_EXISTING,
        both if both & O_CREAT == 0 => TRUNCATE_EXISTING,
        both if both & O_EXCL != 0 => CREATE_NEW,
        _ => CREATE_ALWAYS,
    };
    let mut attributes = 0x80;
    if flags & O_CREAT != 0 && permissions & !umask_value() & S_IWRITE == 0 {
        attributes = 1;
    }
    let (mut access, mut shared) = (access, shared as u32);
    if flags & O_TEMPORARY != 0 {
        attributes |= 0x0400_0000;
        access |= 0x1_0000;
        shared |= 4;
    }
    if flags & O_SHORT_LIVED != 0 {
        attributes |= 0x100;
    }
    if flags & O_SEQUENTIAL != 0 {
        attributes |= 0x0800_0000;
    } else if flags & O_RANDOM != 0 {
        attributes |= 0x1000_0000;
    }
    let security = Security {
        length: size_of::<Security>() as u32,
        descriptor: 0,
        inherit: (flags & O_NOINHERIT == 0) as i32,
    };
    // SAFETY: the path ends in a null.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            shared,
            &security,
            creation,
            attributes,
            0,
        )
    };
    if handle == INVALID_HANDLE {
        errno::from_last();
        return -1;
    }
    let mode = if flags & ANY_MODE != 0 {
        flags
    } else {
        default_mode()
    };
    let mut entry = Entry::new(handle, true);
    entry.set_mode(mode);
    entry.append = flags & O_APPEND != 0;
    if entry.encoding != Encoding::Local && !entry.device {
        detect_mark(&mut entry, flags);
    }
    let file = add(entry);
    if file < 0 {
        // SAFETY: it has just been opened.
        unsafe { CloseHandle(handle) };
    }
    file
}

/// Unicode text files carry a mark at the beginning.
fn detect_mark(entry: &mut Entry, flags: i32) {
    let handle = entry.handle;
    let mut start = [0; 3];
    let mut read = 0;
    // SAFETY: the buffers are valid during the calls.
    unsafe {
        let mut size = 0;
        SetFilePointerEx(handle, 0, &mut size, 2);
        if size == 0 {
            if flags & 3 != 0 {
                let mark: &[u8] = match entry.encoding {
                    Encoding::Utf16 => &[0xFF, 0xFE],
                    _ => &[0xEF, 0xBB, 0xBF],
                };
                WriteFile(handle, mark.as_ptr(), mark.len() as u32, &mut read, 0);
            }
            return;
        }
        SetFilePointerEx(handle, 0, core::ptr::null_mut(), 0);
        ReadFile(handle, start.as_mut_ptr(), 3, &mut read, 0);
        let skip = match start {
            [0xFF, 0xFE, _] => {
                entry.encoding = Encoding::Utf16;
                2
            }
            [0xEF, 0xBB, 0xBF] => {
                entry.encoding = Encoding::Utf8;
                3
            }
            _ => {
                if flags & O_WTEXT != 0 {
                    entry.encoding = Encoding::Local;
                }
                0
            }
        };
        SetFilePointerEx(handle, skip, core::ptr::null_mut(), 0);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _close(file: i32) -> i32 {
    let Some(entry) = entry(file) else {
        return -1;
    };
    // Two numbers can share the output: it is only closed with the last one.
    TABLE.lock()[file as usize] = None;
    if TABLE
        .lock()
        .iter()
        .flatten()
        .any(|e| e.handle == entry.handle)
    {
        return 0;
    }
    set_standard(file as usize, 0);
    // SAFETY: nobody uses the number any more.
    check(unsafe { CloseHandle(entry.handle) })
}

macro_rules! open_family {
    ($unit:ty, $open:ident $sopen:ident $sopen_s:ident $creat:ident) => {
        /// The third argument is only looked at if the file is created.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $open(name: *const $unit, flags: i32, permissions: i32) -> i32 {
            open(&unsafe { path(name) }, flags, 0x40, permissions)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sopen(
            name: *const $unit,
            flags: i32,
            share: i32,
            permissions: i32,
        ) -> i32 {
            open(&unsafe { path(name) }, flags, share, permissions)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sopen_s(
            file: *mut i32,
            name: *const $unit,
            flags: i32,
            share: i32,
            permissions: i32,
        ) -> i32 {
            let result = open(&unsafe { path(name) }, flags, share, permissions);
            unsafe { *file = result };
            if result < 0 {
                errno::thread_data().errno
            } else {
                0
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $creat(name: *const $unit, permissions: i32) -> i32 {
            let flags = O_CREAT | O_TRUNC | O_RDWR;
            open(&unsafe { path(name) }, flags, 0x40, permissions)
        }
    };
}

open_family!(u8, _open _sopen _sopen_s _creat);
open_family!(u16, _wopen _wsopen _wsopen_s _wcreat);

/// Translates the `fopen` mode. The second value says whether it is read, and the third whether it
/// is written.
pub fn parse_mode(mode: &[u16]) -> Option<(i32, bool, bool)> {
    let mut letters = mode.iter().map(|&c| c as u8 as char).peekable();
    while letters.next_if_eq(&' ').is_some() {}
    let (mut flags, mut reads, mut writes) = match letters.next()? {
        'r' => (0, true, false),
        'w' => (O_WRONLY | O_CREAT | O_TRUNC, false, true),
        'a' => (O_WRONLY | O_CREAT | O_APPEND, false, true),
        _ => return None,
    };
    while let Some(letter) = letters.next() {
        match letter {
            '+' => {
                flags = flags & !O_WRONLY | O_RDWR;
                (reads, writes) = (true, true);
            }
            'b' => flags |= O_BINARY,
            't' => flags |= O_TEXT,
            'x' => flags |= O_EXCL,
            'S' => flags |= O_SEQUENTIAL,
            'R' => flags |= O_RANDOM,
            'T' => flags |= O_SHORT_LIVED,
            'D' => flags |= O_TEMPORARY,
            'N' => flags |= O_NOINHERIT,
            ',' => {
                let rest: Vec<u8> = letters.by_ref().map(|c| c as u8).collect();
                let name = rest.split(|&c| c == b'=').next_back().unwrap_or(&[]);
                let name = name.trim_ascii().to_ascii_uppercase();
                flags |= match &name[..] {
                    b"UTF-8" => O_U8TEXT,
                    b"UTF-16LE" => O_U16TEXT,
                    b"UNICODE" => O_WTEXT,
                    _ => return None,
                };
            }
            _ => {}
        }
    }
    Some((flags, reads, writes))
}

#[unsafe(no_mangle)]
pub extern "C" fn _setmode(file: i32, mode: i32) -> i32 {
    let Some(entry) = entry(file) else {
        return -1;
    };
    if mode & ANY_MODE == 0 {
        errno::set(EINVAL);
        return -1;
    }
    change(file, |entry| entry.set_mode(mode));
    match entry.encoding {
        Encoding::Utf16 => O_U16TEXT,
        Encoding::Utf8 => O_U8TEXT,
        Encoding::Local if entry.text => O_TEXT,
        Encoding::Local => O_BINARY,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_osfhandle(file: i32) -> u64 {
    entry(file).map_or(INVALID_HANDLE, |entry| entry.handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn _open_osfhandle(handle: u64, flags: i32) -> i32 {
    // SAFETY: admite cualquier valor.
    if unsafe { GetFileType(handle) } == 0 {
        errno::from_last();
        return -1;
    }
    let mut entry = Entry::new(handle, flags & (O_TEXT | ANY_MODE & !O_BINARY) != 0);
    entry.append = flags & O_APPEND != 0;
    add(entry)
}

fn duplicate(entry: Entry) -> Option<Entry> {
    let mut handle = 0;
    // SAFETY: the pointer is valid during the call.
    let done = unsafe {
        let process = GetCurrentProcess();
        DuplicateHandle(process, entry.handle, process, &mut handle, 0, 1, 2)
    };
    if done == 0 {
        errno::from_last();
        return None;
    }
    Some(Entry { handle, ..entry })
}

#[unsafe(no_mangle)]
pub extern "C" fn _dup(file: i32) -> i32 {
    entry(file).and_then(duplicate).map_or(-1, add)
}

#[unsafe(no_mangle)]
pub extern "C" fn _dup2(from: i32, to: i32) -> i32 {
    let Some(source) = entry(from) else {
        return -1;
    };
    if !(0..MAXIMUM as i32).contains(&to) {
        errno::set(EBADF);
        return -1;
    }
    if from == to {
        return 0;
    }
    let Some(copy) = duplicate(source) else {
        return -1;
    };
    let index = to as usize;
    let mut table = TABLE.lock();
    if table.len() <= index {
        table.resize(index + 1, None);
    }
    let old = table[index].replace(copy);
    let unused = old.filter(|old| table.iter().flatten().all(|e| e.handle != old.handle));
    drop(table);
    if let Some(old) = unused {
        // SAFETY: no number uses it any more.
        unsafe { CloseHandle(old.handle) };
    }
    set_standard(index, copy.handle);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _pipe(files: *mut i32, size: u32, mode: i32) -> i32 {
    let security = Security {
        length: size_of::<Security>() as u32,
        descriptor: 0,
        inherit: (mode & O_NOINHERIT == 0) as i32,
    };
    let (mut read, mut write) = (0, 0);
    if unsafe { CreatePipe(&mut read, &mut write, &security, size) } == 0 {
        return check(0);
    }
    let mode = if mode & ANY_MODE != 0 {
        mode
    } else {
        default_mode()
    };
    for (index, handle) in [read, write].into_iter().enumerate() {
        let mut entry = Entry::new(handle, true);
        entry.set_mode(mode);
        unsafe { *files.add(index) = add(entry) };
    }
    0
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreatePipe(read: *mut u64, write: *mut u64, security: *const Security, size: u32) -> i32;
}

// --- Reading and writing ---

/// Reads bytes as is. At the end of the file, or when the other end of a pipe is closed, returns
/// zero.
pub fn read_raw(entry: Entry, target: &mut [u8]) -> Option<usize> {
    const ERROR_BROKEN_PIPE: u32 = 109;
    let mut read = 0;
    let size = target.len().min(i32::MAX as usize) as u32;
    // SAFETY: the buffer is valid during the call.
    let done = unsafe { ReadFile(entry.handle, target.as_mut_ptr(), size, &mut read, 0) };
    // SAFETY: it has no requirements.
    if done == 0 && unsafe { GetLastError() } != ERROR_BROKEN_PIPE {
        if errno::from_last() == EACCES {
            errno::set(EBADF); // open for writing only
        }
        return None;
    }
    Some(read as usize)
}

/// Writes bytes as is, at the end if the file was opened for appending.
pub fn write_raw(entry: Entry, mut data: &[u8]) -> Option<usize> {
    if entry.append {
        // SAFETY: the null pointer is valid.
        unsafe { SetFilePointerEx(entry.handle, 0, core::ptr::null_mut(), 2) };
    }
    let total = data.len();
    while !data.is_empty() {
        let mut done = 0;
        let size = data.len().min(1 << 30) as u32;
        // SAFETY: the buffer is valid during the call.
        let result = unsafe { WriteFile(entry.handle, data.as_ptr(), size, &mut done, 0) };
        if result == 0 {
            if errno::from_last() == EACCES {
                errno::set(EBADF);
            }
            return None;
        }
        if done == 0 {
            errno::set(errno::ENOSPC);
            break;
        }
        data = &data[done as usize..];
    }
    Some(total - data.len())
}

/// Puts a carriage return before each line feed.
pub fn expand_lines<T: Copy + PartialEq + From<u8>>(data: &[T], output: &mut Vec<T>) {
    for &c in data {
        if c == T::from(b'\n') {
            output.push(T::from(b'\r'));
        }
        output.push(c);
    }
}

fn units(data: &[u8]) -> Vec<u16> {
    let pairs = data.as_chunks().0.iter();
    pairs.map(|&pair| u16::from_le_bytes(pair)).collect()
}

/// Writes UTF-16 text to a file that does not use the locale.
pub fn write_unicode(entry: Entry, text: &[u16]) -> bool {
    let mut lines = Vec::with_capacity(text.len());
    if entry.text {
        expand_lines(text, &mut lines);
    } else {
        lines.extend_from_slice(text);
    }
    if entry.device && entry.text {
        let (size, mut done) = (lines.len() as u32, 0);
        // SAFETY: the text is valid during the call.
        return unsafe { WriteConsoleW(entry.handle, lines.as_ptr(), size, &mut done, 0) } != 0;
    }
    let bytes: Vec<u8> = if entry.encoding == Encoding::Utf8 {
        let text = alloc::string::String::from_utf16_lossy(&lines);
        text.into_bytes()
    } else {
        lines.iter().flat_map(|c| c.to_le_bytes()).collect()
    };
    write_raw(entry, &bytes).is_some()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _write(file: i32, data: *const u8, size: u32) -> i32 {
    let Some(entry) = entry(file) else {
        return -1;
    };
    if size == 0 {
        return 0;
    }
    let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
    if entry.encoding != Encoding::Local {
        let done = write_unicode(entry, &units(data));
        return if done { size as i32 } else { -1 };
    }
    if !entry.text {
        return write_raw(entry, data).map_or(-1, |count| count as i32);
    }
    let mut lines = Vec::with_capacity(data.len() + 16);
    expand_lines(data, &mut lines);
    write_raw(entry, &lines).map_or(-1, |_| size as i32)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _read(file: i32, target: *mut u8, size: u32) -> i32 {
    let Some(entry) = entry(file) else {
        return -1;
    };
    if size == 0 {
        return 0;
    }
    let target = unsafe { core::slice::from_raw_parts_mut(target, size as usize) };
    let mut start = 0;
    if let Some(byte) = entry.pending {
        target[0] = byte;
        start = 1;
        change(file, |entry| entry.pending = None);
    }
    let count = if start == target.len() || start == 1 && entry.device {
        Some(0)
    } else {
        read_raw(entry, &mut target[start..])
    };
    let Some(count) = count.map(|count| count + start) else {
        return -1;
    };
    if !entry.text || entry.encoding == Encoding::Utf16 {
        return count as i32;
    }
    let (mut from, mut to) = (0, 0);
    while from < count {
        let mut byte = target[from];
        from += 1;
        if byte == CONTROL_Z && !entry.device {
            // End of the text, even if there is more.
            if from < count {
                let back = from as i64 - 1 - count as i64;
                // SAFETY: the null pointer is valid.
                unsafe { SetFilePointerEx(entry.handle, back, core::ptr::null_mut(), 1) };
            }
            break;
        }
        if byte == b'\r' {
            if from < count {
                if target[from] == b'\n' {
                    continue;
                }
            } else {
                let mut next = [0];
                if read_raw(entry, &mut next) == Some(1) {
                    if next[0] == b'\n' {
                        byte = b'\n';
                    } else {
                        change(file, |entry| entry.pending = Some(next[0]));
                    }
                }
            }
        }
        target[to] = byte;
        to += 1;
    }
    to as i32
}

// --- Position and size ---

pub fn seek(entry: Entry, distance: i64, origin: i32) -> i64 {
    let mut position = 0;
    if !(0..=2).contains(&origin) {
        errno::set(EINVAL);
        return -1;
    }
    // SAFETY: the pointer is valid during the call.
    let done = unsafe { SetFilePointerEx(entry.handle, distance, &mut position, origin as u32) };
    // SAFETY: admite cualquier valor.
    if done == 0 || unsafe { GetFileType(entry.handle) } != FILE_TYPE_DISK {
        errno::from_last();
        if done != 0 {
            errno::set(ESPIPE);
        }
        return -1;
    }
    position
}

const ESPIPE: i32 = 29;

#[unsafe(no_mangle)]
pub extern "C" fn _lseeki64(file: i32, mut distance: i64, origin: i32) -> i64 {
    let Some(entry) = entry(file) else {
        return -1;
    };
    if entry.pending.is_some() {
        distance -= (origin == 1) as i64;
        change(file, |entry| entry.pending = None);
    }
    seek(entry, distance, origin)
}

#[unsafe(no_mangle)]
pub extern "C" fn _lseek(file: i32, distance: i32, origin: i32) -> i32 {
    _lseeki64(file, distance as i64, origin) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _telli64(file: i32) -> i64 {
    _lseeki64(file, 0, 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn _tell(file: i32) -> i32 {
    _telli64(file) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _filelengthi64(file: i32) -> i64 {
    let position = _telli64(file);
    if position < 0 {
        return -1;
    }
    let size = _lseeki64(file, 0, 2);
    _lseeki64(file, position, 0);
    size
}

#[unsafe(no_mangle)]
pub extern "C" fn _filelength(file: i32) -> i32 {
    _filelengthi64(file) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _eof(file: i32) -> i32 {
    match (_telli64(file), _filelengthi64(file)) {
        (-1, _) | (_, -1) => -1,
        (position, size) => (position >= size) as i32,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _chsize_s(file: i32, size: i64) -> i32 {
    let position = _telli64(file);
    if position < 0 || size < 0 {
        errno::set(if size < 0 { EINVAL } else { EBADF });
        return errno::thread_data().errno;
    }
    let handle = _get_osfhandle(file);
    _lseeki64(file, size, 0);
    // SAFETY: it has no requirements.
    let result = check(unsafe { SetEndOfFile(handle) });
    _lseeki64(file, position, 0);
    if result == 0 {
        0
    } else {
        errno::thread_data().errno
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _chsize(file: i32, size: i32) -> i32 {
    if _chsize_s(file, size as i64) == 0 {
        0
    } else {
        -1
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _commit(file: i32) -> i32 {
    // SAFETY: it has no requirements.
    entry(file).map_or(-1, |entry| check(unsafe { FlushFileBuffers(entry.handle) }))
}

#[unsafe(no_mangle)]
pub extern "C" fn _isatty(file: i32) -> i32 {
    entry(file).map_or(0, |entry| (entry.device as i32) << 6)
}

/// Locking parts of a file is not needed with a single program at a time.
#[unsafe(no_mangle)]
pub extern "C" fn _locking(file: i32, _mode: i32, _size: i32) -> i32 {
    entry(file).map_or(-1, |_| 0)
}

// --- File data ---

const S_IFIFO: u16 = 0x1000;
const S_IFCHR: u16 = 0x2000;
const S_IFDIR: u16 = 0x4000;
const S_IFREG: u16 = 0x8000;

#[derive(Default)]
pub struct Status {
    device: u32,
    mode: u16,
    size: i64,
    /// Access, write and creation, in seconds since 1970.
    times: [i64; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StatusHead {
    device: u32,
    number: u16,
    mode: u16,
    links: i16,
    owner: [i16; 2],
    real_device: u32,
}

impl StatusHead {
    fn new(status: &Status) -> Self {
        Self {
            device: status.device,
            number: 0,
            mode: status.mode,
            links: 1,
            owner: [0; 2],
            real_device: status.device,
        }
    }
}

/// The four forms of `struct stat`.
#[repr(C)]
pub struct Stat<Size, Time> {
    head: StatusHead,
    size: Size,
    times: [Time; 3],
}

pub type Stat64 = Stat<i64, i64>;
pub type Stat64i32 = Stat<i32, i64>;
pub type Stat32 = Stat<i32, i32>;
pub type Stat32i64 = Stat<i64, i32>;

const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Stat64>() == 56 && offset_of!(Stat64, size) == 24);
    assert!(size_of::<Stat64i32>() == 48 && offset_of!(Stat64i32, size) == 20);
    assert!(size_of::<Stat32>() == 36);
};

fn from_file_time([low, high]: [u32; 2]) -> i64 {
    match (high as i64) << 32 | low as i64 {
        0 => 0,
        time => crate::time::from_windows(time),
    }
}

/// Permissions that Windows deduces from the attributes and the extension.
fn permissions(attributes: u32, path: &[u16]) -> u16 {
    const READ_ONLY: u32 = 1;
    const DIRECTORY: u32 = 0x10;
    let is_directory = attributes & DIRECTORY != 0;
    let mut mode = 0o444;
    if attributes & READ_ONLY == 0 {
        mode |= 0o222;
    }
    let end = path
        .len()
        .min(path.iter().position(|&c| c == 0).unwrap_or(usize::MAX));
    let tail: Vec<u8> = path[..end].iter().map(|&c| c as u8).collect();
    let extension = tail[tail.len().saturating_sub(4)..].to_ascii_lowercase();
    let runs = matches!(&extension[..], b".exe" | b".com" | b".bat" | b".cmd");
    if is_directory || runs {
        mode |= 0o111;
    }
    mode | if is_directory { S_IFDIR } else { S_IFREG }
}

fn status_of_path(path: &[u16]) -> Option<Status> {
    let length = path.len() - 1;
    if path[..length]
        .iter()
        .any(|&c| c == b'*' as u16 || c == b'?' as u16)
        || length == 0
    {
        errno::set(ENOENT);
        return None;
    }
    // A folder is only opened if explicitly requested.
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let mut information = FileInformation::default();
    // SAFETY: the path ends in a null and the rest of the pointers are valid.
    unsafe {
        let null = core::ptr::null();
        let handle = CreateFileW(path.as_ptr(), 0x80, 7, null, 3, BACKUP_SEMANTICS, 0);
        if handle == INVALID_HANDLE {
            errno::from_last();
            errno::set(ENOENT);
            return None;
        }
        let done = GetFileInformationByHandle(handle, &mut information);
        CloseHandle(handle);
        if done == 0 {
            errno::from_last();
            return None;
        }
    }
    let is_directory = information.attributes & 0x10 != 0;
    let size = (information.size_high as i64) << 32 | information.size_low as i64;
    Some(Status {
        device: crate::folders::drive_of(path) - 1,
        mode: permissions(information.attributes, path),
        size: if is_directory { 0 } else { size },
        times: [
            from_file_time(information.accessed),
            from_file_time(information.written),
            from_file_time(information.created),
        ],
    })
}

fn status_of_file(file: i32) -> Option<Status> {
    let entry = entry(file)?;
    // SAFETY: admite cualquier valor.
    let kind = match unsafe { GetFileType(entry.handle) } {
        FILE_TYPE_DISK => S_IFREG,
        FILE_TYPE_CHAR => S_IFCHR,
        FILE_TYPE_PIPE => S_IFIFO,
        _ => {
            errno::set(EBADF);
            return None;
        }
    };
    if kind != S_IFREG {
        return Some(Status {
            device: file as u32,
            mode: kind,
            ..Status::default()
        });
    }
    let mut information = FileInformation::default();
    // SAFETY: the pointer is valid during the call.
    if unsafe { GetFileInformationByHandle(entry.handle, &mut information) } == 0 {
        errno::from_last();
        return None;
    }
    let writable = if information.attributes & 1 == 0 {
        0o222
    } else {
        0
    };
    Some(Status {
        device: 0,
        mode: S_IFREG | 0o444 | writable,
        size: (information.size_high as i64) << 32 | information.size_low as i64,
        times: [
            from_file_time(information.accessed),
            from_file_time(information.written),
            from_file_time(information.created),
        ],
    })
}

macro_rules! stat_family {
    ($($kind:ty, $size:ty, $time:ty: $fstat:ident [$($narrow:ident)*] [$($wide:ident)*];)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fstat(file: i32, target: *mut $kind) -> i32 {
            stat_family!(@store $size, $time, status_of_file(file), target)
        }

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $narrow(name: *const u8, target: *mut $kind) -> i32 {
                stat_family!(@store $size, $time, status_of_path(&unsafe { path(name) }), target)
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $wide(name: *const u16, target: *mut $kind) -> i32 {
                stat_family!(@store $size, $time, status_of_path(&unsafe { path(name) }), target)
            }
        )*
    )* };
    (@store $size:ty, $time:ty, $status:expr, $target:ident) => {{
        let Some(status) = $status else {
            return -1;
        };
        let result = Stat {
            head: StatusHead::new(&status),
            size: status.size as $size,
            times: status.times.map(|time| time as $time),
        };
        unsafe { $target.write(result) };
        0
    }};
}

stat_family! {
    Stat64, i64, i64: _fstat64 [_stat64 _stati64] [_wstat64 _wstati64];
    Stat64i32, i32, i64: _fstat64i32 [_stat64i32 _stat] [_wstat64i32 _wstat];
    Stat32, i32, i32: _fstat32 [_stat32] [_wstat32];
    Stat32i64, i64, i32: _fstat32i64 [_stat32i64] [_wstat32i64];
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fstat(file: i32, target: *mut Stat64i32) -> i32 {
    unsafe { _fstat64i32(file, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fstati64(file: i32, target: *mut Stat64) -> i32 {
    unsafe { _fstat64(file, target) }
}

// --- Nombres ---

fn access(path: &[u16], mode: i32) -> i32 {
    // SAFETY: the path ends in a null.
    let attributes = unsafe { GetFileAttributesW(path.as_ptr()) };
    if attributes == u32::MAX {
        return check(0);
    }
    let read_only_file = attributes & 0x11 == 1;
    if read_only_file && mode & 2 != 0 {
        errno::set(EACCES);
        return -1;
    }
    0
}

fn change_permissions(path: &[u16], mode: i32) -> i32 {
    // SAFETY: the path ends in a null.
    unsafe {
        let attributes = GetFileAttributesW(path.as_ptr());
        if attributes == u32::MAX {
            return check(0);
        }
        let read_only = (mode & S_IWRITE == 0) as u32;
        check(SetFileAttributesW(
            path.as_ptr(),
            attributes & !1 | read_only,
        ))
    }
}

macro_rules! name_family {
    ($unit:ty, $remove:ident $unlink:ident $rename:ident $access:ident $access_s:ident
     $chmod:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $remove(name: *const $unit) -> i32 {
            check(unsafe { DeleteFileW(path(name).as_ptr()) })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $unlink(name: *const $unit) -> i32 {
            unsafe { $remove(name) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $rename(from: *const $unit, to: *const $unit) -> i32 {
            const COPY_ALLOWED: u32 = 2;
            check(unsafe { MoveFileExW(path(from).as_ptr(), path(to).as_ptr(), COPY_ALLOWED) })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $access(name: *const $unit, mode: i32) -> i32 {
            access(&unsafe { path(name) }, mode)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $access_s(name: *const $unit, mode: i32) -> i32 {
            match access(&unsafe { path(name) }, mode) {
                0 => 0,
                _ => errno::thread_data().errno,
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $chmod(name: *const $unit, mode: i32) -> i32 {
            change_permissions(&unsafe { path(name) }, mode)
        }
    };
}

name_family!(u8, remove _unlink rename _access _access_s _chmod);
name_family!(u16, _wremove _wunlink _wrename _waccess _waccess_s _wchmod);

static UMASK: Lock<i32> = Lock::new(0);

fn umask_value() -> i32 {
    *UMASK.lock()
}

#[unsafe(no_mangle)]
pub extern "C" fn _umask(mask: i32) -> i32 {
    core::mem::replace(&mut *UMASK.lock(), mask & 0x180)
}

/// How many streams can be open: here there is no limit other than memory.
static MAXIMUM_STREAMS: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(512);

#[unsafe(no_mangle)]
pub extern "C" fn _getmaxstdio() -> i32 {
    MAXIMUM_STREAMS.load(core::sync::atomic::Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn _setmaxstdio(new: i32) -> i32 {
    if !(20..=2048).contains(&new) {
        return -1;
    }
    MAXIMUM_STREAMS.store(new, core::sync::atomic::Ordering::Relaxed);
    new
}

/// What is behind all the ways of opening. `secure` is whether it watches the permissions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsopen_dispatch(
    path: *const u16,
    flags: i32,
    share: i32,
    mode: i32,
    file: *mut i32,
    _secure: i32,
) -> i32 {
    unsafe { _wsopen_s(file, path, flags, share, mode) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _sopen_dispatch(
    path: *const u8,
    flags: i32,
    share: i32,
    mode: i32,
    file: *mut i32,
    _secure: i32,
) -> i32 {
    unsafe { _sopen_s(file, path, flags, share, mode) }
}
