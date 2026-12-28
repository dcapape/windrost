//! `lz32`: the files that `COMPRESS.EXE` compressed, with names ending in `_`. Those that are not
//! compressed are read as is.

use crate::file::GetFileSizeEx;
use crate::misc::{_lclose, _llseek, _lread, _lwrite, OpenFile, OpenedFile};
use crate::text::{copy_text, wide};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

const BAD_HANDLE: i32 = -1;
const CANNOT_READ: i32 = -3;
const CANNOT_WRITE: i32 = -4;
const BAD_VALUE: i32 = -7;
/// The numbers from here start at this one, so as not to confuse them with files.
const FIRST: i32 = 0x400;
const MOST: usize = 0x400;

/// The two signatures, and the letter missing from the name.
const SIGNATURE: [u8; 9] = *b"SZDD\x88\xF0\x27\x33\x41";
const HEADER: usize = 14;

/// An open one, already decompressed: they are from when files fit on a floppy disk.
struct Opened {
    file: i32,
    content: Vec<u8>,
    at: usize,
}

static OPENED: Lock<Vec<Option<Opened>>> = Lock::new(Vec::new());

fn read_all(file: i32) -> Option<Vec<u8>> {
    let mut size = 0;
    // SAFETY: the destinations are valid.
    unsafe {
        if GetFileSizeEx(file as u32 as u64, &mut size) == 0 {
            return None;
        }
        let size = u32::try_from(size).ok()?;
        let mut content = alloc::vec![0; size as usize];
        _llseek(file, 0, 0);
        let read = _lread(file, content.as_mut_ptr(), size);
        (read == size).then_some(content)
    }
}

/// Groups of eight pieces: one byte says which are single letters and which are chunks of the
/// latest output, with their position and length in two bytes.
fn unpack(packed: &[u8], size: usize) -> Option<Vec<u8>> {
    const WINDOW: usize = 0x1000;
    let mut window = [b' '; WINDOW];
    let mut at = WINDOW - 16;
    let mut plain = Vec::new();
    let mut source = packed.iter().copied();
    let mut put = |byte: u8, window: &mut [u8; WINDOW], at: &mut usize| {
        plain.push(byte);
        window[*at] = byte;
        *at = (*at + 1) % WINDOW;
        plain.len() == size
    };
    if size == 0 {
        return Some(Vec::new());
    }
    'all: loop {
        let kinds = source.next()?;
        for bit in 0..8 {
            if kinds >> bit & 1 != 0 {
                if put(source.next()?, &mut window, &mut at) {
                    break 'all;
                }
                continue;
            }
            let (low, high) = (source.next()? as usize, source.next()? as usize);
            let from = low | (high & 0xF0) << 4;
            for step in 0..(high & 0xF) + 3 {
                let byte = window[(from + step) % WINDOW];
                if put(byte, &mut window, &mut at) {
                    break 'all;
                }
            }
        }
    }
    Some(plain)
}

/// The number with which it is read. It is the same as that of the file if it is not compressed.
#[unsafe(no_mangle)]
pub extern "system" fn LZInit(file: i32) -> i32 {
    let Some(content) = read_all(file) else {
        return BAD_HANDLE;
    };
    if content.len() < HEADER || content[..9] != SIGNATURE {
        _llseek(file, 0, 0);
        return file;
    }
    let size = u32::from_le_bytes([content[10], content[11], content[12], content[13]]);
    let Some(content) = unpack(&content[HEADER..], size as usize) else {
        return CANNOT_READ;
    };
    let new = Some(Opened {
        file,
        content,
        at: 0,
    });
    let mut all = OPENED.lock();
    let place = all.iter().position(Option::is_none);
    match place {
        Some(place) => {
            all[place] = new;
            FIRST + place as i32
        }
        None if all.len() < MOST => {
            all.push(new);
            FIRST + all.len() as i32 - 1
        }
        None => {
            // LZERROR_GLOBALLOC
            -5
        }
    }
}

fn with<T>(number: i32, work: impl FnOnce(&mut Opened) -> T) -> Option<T> {
    let place = usize::try_from(number.checked_sub(FIRST)?).ok()?;
    OPENED.lock().get_mut(place)?.as_mut().map(work)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LZRead(number: i32, target: *mut u8, size: i32) -> i32 {
    let Ok(wanted) = usize::try_from(size) else {
        return BAD_VALUE;
    };
    let read = with(number, |opened| {
        let rest = opened.content.get(opened.at..).unwrap_or_default();
        let count = rest.len().min(wanted);
        // SAFETY: the caller guarantees it.
        unsafe { target.copy_from_nonoverlapping(rest.as_ptr(), count) };
        opened.at += count;
        count as i32
    });
    // SAFETY: igual.
    read.unwrap_or_else(|| match unsafe { _lread(number, target, size as u32) } {
        u32::MAX => CANNOT_READ,
        read => read as i32,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn LZSeek(number: i32, distance: i32, origin: i32) -> i32 {
    let moved = with(number, |opened| {
        let from = match origin {
            0 => 0,
            1 => opened.at as i64,
            2 => opened.content.len() as i64,
            _ => return BAD_VALUE,
        };
        match u32::try_from(from + distance as i64) {
            Ok(at) if at <= i32::MAX as u32 => {
                opened.at = at as usize;
                at as i32
            }
            _ => BAD_VALUE,
        }
    });
    moved.unwrap_or_else(|| _llseek(number, distance, origin))
}

#[unsafe(no_mangle)]
pub extern "system" fn LZClose(number: i32) {
    let place = usize::try_from(number.wrapping_sub(FIRST)).ok();
    let opened = place.and_then(|place| OPENED.lock().get_mut(place)?.take());
    _lclose(opened.map_or(number, |opened| opened.file));
}

/// Copies a whole file, decompressing it if needed. Returns its size.
#[unsafe(no_mangle)]
pub extern "system" fn LZCopy(source: i32, target: i32) -> i32 {
    // One that has not gone through `LZInit` yet is also valid.
    let own = match with(source, |_| ()) {
        Some(()) => source,
        None => LZInit(source),
    };
    if own < 0 {
        return own;
    }
    let mut buffer = alloc::vec![0; 0x8000];
    let mut total = 0;
    let result = loop {
        // SAFETY: the space is as large as stated.
        unsafe {
            match LZRead(own, buffer.as_mut_ptr(), buffer.len() as i32) {
                0 => break total,
                read if read < 0 => break read,
                read if _lwrite(target, buffer.as_ptr(), read as u32) != read as u32 => {
                    break CANNOT_WRITE;
                }
                read => total += read,
            }
        }
    };
    if own != source {
        // The file belongs to the program: only what is here is forgotten.
        OPENED.lock()[(own - FIRST) as usize] = None;
    }
    result
}

#[unsafe(no_mangle)]
pub extern "system" fn CopyLZFile(source: i32, target: i32) -> i32 {
    LZCopy(source, target)
}

/// They were for reserving the memory before copying several.
#[unsafe(no_mangle)]
pub extern "system" fn LZStart() -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn LZDone() {}

/// The `OpenFile` modes that do not read: create, delete and ask whether it is there.
const NOT_READING: u32 = 0x1000 | 0x200 | 0x4000 | 0x100 | 1 | 2;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LZOpenFileA(
    name: *const u8,
    opened: *mut OpenedFile,
    mode: u16,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut file = OpenFile(name, opened, mode as u32);
        if file == -1 && mode as u32 & NOT_READING == 0 {
            // It may be compressed, with the last letter changed to `_`.
            let mut other: Vec<u8> = core::ffi::CStr::from_ptr(name.cast()).to_bytes().into();
            let start = other.iter().rposition(|c| b"\\/:".contains(c));
            let dot = other.iter().rposition(|&c| c == b'.');
            match dot.filter(|&dot| Some(dot) > start) {
                Some(dot) if other.len() - dot > 3 => *other.last_mut().unwrap() = b'_',
                Some(_) => other.push(b'_'),
                None => other.extend(b"._"),
            }
            other.push(0);
            file = OpenFile(other.as_ptr(), opened, mode as u32);
        }
        match file {
            // LZERROR_BADINHANDLE
            -1 => BAD_HANDLE,
            file if mode as u32 & NOT_READING != 0 => file,
            file => LZInit(file),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LZOpenFileW(
    name: *const u16,
    opened: *mut OpenedFile,
    mode: u16,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let name = String::from_utf16_lossy(wide(name)) + "\0";
        LZOpenFileA(name.as_ptr(), opened, mode)
    }
}

/// The name it had before being compressed: the missing letter is inside the file.
unsafe fn expanded(name: *const u8) -> Result<String, i32> {
    // SAFETY: the caller guarantees it.
    let file = unsafe {
        let mut opened = core::mem::zeroed::<OpenedFile>();
        OpenFile(name, &mut opened, 0)
    };
    if file == -1 {
        return Err(BAD_VALUE);
    }
    let mut start = [0; HEADER];
    // SAFETY: igual.
    let mut name = unsafe {
        _lread(file, start.as_mut_ptr(), HEADER as u32);
        _lclose(file);
        String::from_utf8_lossy(core::ffi::CStr::from_ptr(name.cast()).to_bytes()).into_owned()
    };
    if start[..9] == SIGNATURE && name.ends_with('_') {
        name.pop();
        if start[9] != 0 {
            name.push(start[9].to_ascii_lowercase() as char);
        }
    }
    Ok(name)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExpandedNameA(name: *const u8, target: *mut u8) -> i32 {
    const MAX_PATH: u32 = 260;
    // SAFETY: the caller guarantees it.
    unsafe {
        match expanded(name) {
            Ok(name) => {
                copy_text(name.as_bytes(), target, MAX_PATH);
                1
            }
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExpandedNameW(name: *const u16, target: *mut u16) -> i32 {
    const MAX_PATH: u32 = 260;
    // SAFETY: the caller guarantees it.
    unsafe {
        let name = String::from_utf16_lossy(wide(name)) + "\0";
        match expanded(name.as_ptr()) {
            Ok(name) => {
                let name: Vec<u16> = name.encode_utf16().collect();
                copy_text(&name, target, MAX_PATH);
                1
            }
            Err(error) => error,
        }
    }
}
