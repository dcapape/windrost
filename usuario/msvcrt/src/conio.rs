//! Keyboard and screen without going through the streams (`conio.h`).

use crate::sys::CloseHandle;
use comun::user::Lock;
use core::ptr;

const GENERIC_READ_WRITE: u32 = 0xC000_0000;
const SHARE_ALL: u32 = 3;
const OPEN_EXISTING: u32 = 3;
const KEY_EVENT: u16 = 1;
const ENHANCED: u32 = 0x100;
const EOF: i32 = -1;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KeyRecord {
    kind: u16,
    down: i32,
    repeat: u16,
    key: u16,
    scan: u16,
    character: u16,
    state: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetConsoleMode(console: u64, mode: *mut u32) -> i32;
    fn SetConsoleMode(console: u64, mode: u32) -> i32;
    fn PeekConsoleInputW(console: u64, target: *mut KeyRecord, count: u32, read: *mut u32) -> i32;
    fn ReadConsoleInputW(console: u64, target: *mut KeyRecord, count: u32, read: *mut u32) -> i32;
    fn WriteConsoleW(
        console: u64,
        text: *const u16,
        count: u32,
        written: *mut u32,
        reserved: u64,
    ) -> i32;
}

/// The console, even if input or output are redirected.
struct Console(u64);

impl Console {
    fn open(name: &core::ffi::CStr) -> Option<Self> {
        let mut path = [0; 8];
        for (target, &byte) in path.iter_mut().zip(name.to_bytes()) {
            *target = byte as u16;
        }
        // SAFETY: the path ends in a null.
        let handle = unsafe {
            crate::sys::CreateFileW(
                path.as_ptr(),
                GENERIC_READ_WRITE,
                SHARE_ALL,
                ptr::null(),
                OPEN_EXISTING,
                0,
                0,
            )
        };
        (handle != u64::MAX).then_some(Self(handle))
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: the handle is from here.
        unsafe { CloseHandle(self.0) };
    }
}

/// Values the next read will give: what was returned with `_ungetch` or the second half of a key
/// without a character.
static PENDING: Lock<Option<i32>> = Lock::new(None);

/// What a key gives: its character, or zero and its code if it types nothing.
fn value(record: &KeyRecord) -> Option<(i32, Option<i32>)> {
    const MODIFIERS: [u16; 6] = [0x10, 0x11, 0x12, 0x14, 0x90, 0x91];
    if record.kind != KEY_EVENT || record.down == 0 {
        return None;
    }
    if record.character != 0 {
        return Some((record.character as i32, None));
    }
    let is_plain = !MODIFIERS.contains(&record.key) && record.scan != 0;
    let first = match record.state & ENHANCED {
        0 => 0,
        _ => 0xE0,
    };
    is_plain.then_some((first, Some(record.scan as i32)))
}

#[unsafe(no_mangle)]
pub extern "C" fn _getwch() -> u16 {
    if let Some(pending) = PENDING.lock().take() {
        return pending as u16;
    }
    let Some(console) = Console::open(c"CONIN$") else {
        return EOF as u16;
    };
    let mut mode = 0;
    // SAFETY: the pointers are valid during each call.
    unsafe {
        GetConsoleMode(console.0, &mut mode);
        // Without handling Ctrl+C: it arrives as character 3.
        SetConsoleMode(console.0, 0);
        let result = loop {
            let (mut record, mut count) = (KeyRecord::default(), 0);
            if ReadConsoleInputW(console.0, &mut record, 1, &mut count) == 0 {
                break EOF;
            }
            if let Some((first, second)) = value(&record) {
                *PENDING.lock() = second;
                break first;
            }
        };
        SetConsoleMode(console.0, mode);
        result as u16
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _getch() -> i32 {
    match _getwch() {
        u16::MAX => EOF,
        c => c as i32,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _getche() -> i32 {
    let c = _getch();
    if c > 0 && c != 0xE0 {
        _putch(c);
    }
    c
}

#[unsafe(no_mangle)]
pub extern "C" fn _ungetch(c: i32) -> i32 {
    let mut pending = PENDING.lock();
    if c == EOF || pending.is_some() {
        return EOF;
    }
    *pending = Some(c);
    c
}

#[unsafe(no_mangle)]
pub extern "C" fn _getwche() -> u16 {
    let c = _getwch();
    if c > 0 && c != 0xE0 && c != u16::MAX {
        _putwch(c);
    }
    c
}

#[unsafe(no_mangle)]
pub extern "C" fn _ungetwch(c: u16) -> u16 {
    match c {
        u16::MAX => c,
        c if _ungetch(c as i32) == EOF => u16::MAX,
        c => c,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _kbhit() -> i32 {
    if PENDING.lock().is_some() {
        return 1;
    }
    let Some(console) = Console::open(c"CONIN$") else {
        return 0;
    };
    let (mut records, mut count) = ([KeyRecord::default(); 64], 0);
    // SAFETY: the destination has that size.
    unsafe { PeekConsoleInputW(console.0, records.as_mut_ptr(), 64, &mut count) };
    let waiting = &records[..(count as usize).min(64)];
    waiting.iter().any(|record| value(record).is_some()) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _putwch(c: u16) -> u16 {
    let Some(console) = Console::open(c"CONOUT$") else {
        return u16::MAX;
    };
    let mut written = 0;
    // SAFETY: the text is a single character.
    unsafe { WriteConsoleW(console.0, &c, 1, &mut written, 0) };
    c
}

#[unsafe(no_mangle)]
pub extern "C" fn _putch(c: i32) -> i32 {
    _putwch(c as u8 as u16) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _cputs(text: *const u8) -> i32 {
    let Some(console) = Console::open(c"CONOUT$") else {
        return EOF;
    };
    // SAFETY: the program gives a string that ends in a null.
    let text = unsafe { core::ffi::CStr::from_ptr(text.cast()) };
    show(&console, text.to_bytes());
    0
}

fn show(console: &Console, text: &[u8]) {
    for chunk in text.utf8_chunks() {
        for c in chunk.valid().chars() {
            let (mut units, mut written) = ([0; 2], 0);
            let units = c.encode_utf16(&mut units);
            let count = units.len() as u32;
            // SAFETY: the text is valid during the call.
            unsafe { WriteConsoleW(console.0, units.as_ptr(), count, &mut written, 0) };
        }
    }
}

/// The internals of `_cprintf`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __conio_common_vcprintf(
    options: u64,
    pattern: *const u8,
    _locale: u64,
    list: *const u64,
) -> i32 {
    let Some(console) = Console::open(c"CONOUT$") else {
        return EOF;
    };
    // SAFETY: the caller guarantees it.
    let Some(text) = (unsafe { crate::format::text(pattern, list, options) }) else {
        return EOF;
    };
    show(&console, &text);
    text.len() as i32
}
