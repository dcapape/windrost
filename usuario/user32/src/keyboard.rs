//! The keyboards that can be typed with, and what each key gives with each of them.

use crate::message::{post, send};
use crate::native::*;
use crate::text::{units, wide};
use crate::{Bool, FALSE, TRUE, icon, text};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::keyboard::{
    Chosen, FILE, Given, KeyboardOptions, Layout, Listed, OPTIONS, SPANISH, flag, table, with,
};
use comun::user::Lock;

/// Whichever is in use.
const IN_USE: u64 = 0;
/// More than the kernel allows.
const MOST: usize = 64;

/// Those there are, and which one is in use.
fn chosen() -> (Vec<Chosen>, usize) {
    let mut all = alloc::vec![Chosen::default(); MOST];
    let (mut count, mut used) = (0u32, 0u32);
    let asked = [
        all.as_mut_ptr() as u64,
        MOST as u64,
        address(&mut count),
        address(&mut used),
    ];
    _ = request(operation::KEYBOARDS, 0, asked);
    all.truncate(count as usize);
    (all, used as usize)
}

/// An `HKL`, which is extended with its sign.
fn extended(handle: u32) -> u64 {
    handle as i32 as i64 as u64
}

fn in_use() -> Chosen {
    let (all, used) = chosen();
    all.get(used).copied().unwrap_or_default()
}

/// Gives a layout to a function. Those already asked for are kept: each `HKL` always has the same.
fn look<T>(handle: u64, action: impl FnOnce(&Layout) -> T) -> T {
    static KNOWN: Lock<Vec<(u32, Arc<[u16]>)>> = Lock::new(Vec::new());
    let handle = match handle {
        IN_USE => in_use().handle,
        handle => handle as u32,
    };
    let known = {
        let known = KNOWN.lock();
        let mut known = known.iter();
        known
            .find(|(other, _)| *other == handle)
            .map(|(_, words)| words.clone())
    };
    let words = known.or_else(|| {
        let words = read_layout(handle)?;
        KNOWN.lock().push((handle, words.clone()));
        Some(words)
    });
    let layout = words.as_deref().and_then(Layout::new);
    // With an unknown one, that of always, which is never wrong.
    action(&layout.or(Layout::new(&SPANISH)).unwrap())
}

fn read_layout(handle: u32) -> Option<Arc<[u16]>> {
    const USUAL: usize = 1 << 12;
    let mut words = alloc::vec![0u16; USUAL];
    loop {
        let mut count = 0u32;
        let asked = [
            handle as u64,
            words.as_mut_ptr() as u64,
            words.len() as u64,
            address(&mut count),
        ];
        request(operation::KEYBOARD_LAYOUT, 0, asked).ok()?;
        let count = count as usize;
        if count <= words.len() {
            words.truncate(count);
            return Some(words.into());
        }
        words = alloc::vec![0; count];
    }
}

// --- What each key is ---

/// Its code on the numeric keypad.
pub fn numpad_code(key: u8) -> Option<u8> {
    const DIGITS: [u8; 10] = [0x52, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49];
    match key {
        0x60..=0x69 => Some(DIGITS[key as usize - 0x60]),
        0x6E => Some(0x53),
        _ => None,
    }
}

/// The key that stands for both sides.
fn both_sides(key: u32) -> u32 {
    match key {
        0xA0 | 0xA1 => 0x10,
        0xA2 | 0xA3 => 0x11,
        0xA4 | 0xA5 => 0x12,
        key => key,
    }
}

fn code_of(layout: &Layout, key: u8) -> Option<(u8, bool)> {
    let key = match key {
        0x10..=0x12 => 0xA0 + (key - 0x10) * 2,
        key => key,
    };
    let numeric = || numpad_code(key).map(|code| (code, false));
    layout.code(key).or_else(numeric)
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyExW(code: u32, kind: u32, layout: u64) -> u32 {
    const KEY_TO_CODE: u32 = 0;
    const CODE_TO_KEY: u32 = 1;
    const KEY_TO_CHARACTER: u32 = 2;
    const CODE_TO_SIDE: u32 = 3;
    const KEY_TO_EXTENDED: u32 = 4;
    const PREFIX: u32 = 0xE000;
    const WAITS: u32 = 1 << 31;
    const PAUSE: u32 = 0x13;
    const PAUSE_CODE: u32 = 0xE11D;
    look(layout, |layout| match kind {
        KEY_TO_EXTENDED if code == PAUSE => PAUSE_CODE,
        KEY_TO_CODE | KEY_TO_EXTENDED => match code_of(layout, code as u8) {
            Some((code, true)) if kind == KEY_TO_EXTENDED => PREFIX | code as u32,
            Some((code, _)) => code as u32,
            None => 0,
        },
        CODE_TO_KEY | CODE_TO_SIDE => {
            let is_extended = code & 0xFF00 != 0;
            let key = layout.key(code as u8, is_extended) as u32 & 0xFF;
            match kind {
                CODE_TO_SIDE => key,
                _ => both_sides(key),
            }
        }
        KEY_TO_CHARACTER => match code as u8 {
            letter @ b'A'..=b'Z' => letter as u32,
            key => match layout.give(key, 0, false) {
                Given::Character(unit) => unit as u32,
                Given::Accent(unit) => WAITS | unit as u32,
                _ => 0,
            },
        },
        _ => 0,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyW(code: u32, kind: u32) -> u32 {
    MapVirtualKeyExW(code, kind, IN_USE)
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyA(code: u32, kind: u32) -> u32 {
    MapVirtualKeyW(code, kind)
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyExA(code: u32, kind: u32, layout: u64) -> u32 {
    MapVirtualKeyExW(code, kind, layout)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyNameTextW(lparam: i32, target: *mut u16, size: i32) -> i32 {
    const RIGHT_SHIFT: u8 = 0x36;
    const LEFT_SHIFT: u8 = 0x2A;
    let mut code = (lparam >> 16) as u8;
    let mut is_extended = lparam >> 24 & 1 != 0;
    let any_side = lparam >> 25 & 1 != 0;
    let units = look(IN_USE, |layout| {
        let key = layout.key(code, is_extended) as u8;
        if any_side {
            match key {
                0xA1 => code = LEFT_SHIFT,
                0xA3 | 0xA5 => is_extended = false,
                _ => {}
            }
        }
        if code == RIGHT_SHIFT {
            is_extended = false;
        }
        if let Some(name) = layout.name(code, is_extended) {
            return Vec::from(name);
        }
        match layout.give(key, 0, false) {
            Given::Character(unit) | Given::Accent(unit) if unit > 0x20 => {
                let c = char::from_u32(unit as u32).unwrap_or_default();
                let mut upper = c.to_uppercase();
                match (upper.next(), upper.next()) {
                    (Some(c), None) => alloc::vec![c as u16],
                    _ => alloc::vec![unit],
                }
            }
            _ => usual_name(code, is_extended).encode_utf16().collect(),
        }
    });
    unsafe { text::give(&units, target, size) }
}

/// The names on the keyboard of always, whose layout may not have them.
fn usual_name(code: u8, is_extended: bool) -> &'static str {
    const FUNCTIONS: [&str; 12] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ];
    match (code, is_extended) {
        (0x01, _) => "ESC",
        (0x0E, _) => "RETROCESO",
        (0x0F, _) => "TABULACION",
        (0x1C, _) => "ENTRAR",
        (0x1D, false) => "CTRL",
        (0x1D, true) => "CTRL DERECHA",
        (0x2A, _) => "MAYÚSCULAS",
        (0x36, _) => "MAYÚSCULAS DERECHA",
        (0x38, false) => "ALT",
        (0x38, true) => "ALT GR",
        (0x39, _) => "BARRA ESPACIADORA",
        (0x3A, _) => "BLOQ MAYÚS",
        (0x3B..=0x44, _) => FUNCTIONS[code as usize - 0x3B],
        (0x57 | 0x58, _) => FUNCTIONS[code as usize - 0x57 + 10],
        (0x47, true) => "INICIO",
        (0x48, true) => "FLECHA ARRIBA",
        (0x49, true) => "RE PÁG",
        (0x4B, true) => "FLECHA IZQUIERDA",
        (0x4D, true) => "FLECHA DERECHA",
        (0x4F, true) => "FIN",
        (0x50, true) => "FLECHA ABAJO",
        (0x51, true) => "AV PÁG",
        (0x52, true) => "INSERTAR",
        (0x53, true) => "SUPR",
        _ => "",
    }
}

// --- What each key types ---

/// The key of a character, and in the high byte what must be pressed with it.
#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanExW(unit: u16, layout: u64) -> i16 {
    let found = look(layout, |layout| layout.find(unit));
    match (found, unit) {
        (Some((key, held)), _) => key as i16 | (held as i16) << 8,
        // Control with a letter.
        (None, 1..=26) => 0x40 + unit as i16 | (with::CONTROL as i16) << 8,
        _ => -1,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanW(unit: u16) -> i16 {
    VkKeyScanExW(unit, IN_USE)
}

/// A byte is only a letter if it is ASCII: the system code page is UTF-8.
#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanExA(letter: u8, layout: u64) -> i16 {
    match letter.is_ascii() {
        true => VkKeyScanExW(letter as u16, layout),
        false => -1,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanA(letter: u8) -> i16 {
    VkKeyScanExA(letter, IN_USE)
}

/// The accents that wait for the next letter, of each thread. They are only those of `ToUnicode`:
/// what is typed arrives already translated with `TranslateMessage`.
static WAITING: Lock<Vec<(u32, u16)>> = Lock::new(Vec::new());

/// What a key would give with the ones `state` says, or -1 and the accent if it stays waiting for
/// the letter.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToUnicodeEx(
    key: u32,
    scan: u32,
    state: *const [u8; 256],
    target: *mut u16,
    size: i32,
    flags: u32,
    layout: u64,
) -> i32 {
    const RELEASED: u32 = 0x8000;
    const REMEMBER_NOTHING: u32 = 4;
    const CAPITALS: usize = 0x14;
    if target.is_null() || size < 1 || scan & RELEASED != 0 {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let state = unsafe { state.as_ref() };
    let held = |key: u8| state.is_some_and(|state| state[key as usize] & 0x80 != 0);
    let capitals = state.is_some_and(|state| state[CAPITALS] & 1 != 0);
    let thread = thread_id();
    let mut waiting = WAITING.lock();
    let at = waiting.iter().position(|(other, _)| *other == thread);
    let before = at.map(|at| waiting[at].1);
    let (units, accent) = look(layout, |layout| {
        let given = layout.give(key as u8, layout.combination(held), capitals);
        let (unit, is_accent) = match given {
            Given::Nothing => return (Vec::new(), before),
            Given::Several(units) => return (Vec::from(units), None),
            Given::Character(unit) => (unit, false),
            Given::Accent(unit) => (unit, true),
        };
        match before {
            None if is_accent => (alloc::vec![unit], Some(unit)),
            None => (alloc::vec![unit], None),
            Some(before) => match layout.compose(before, unit) {
                Some((both, true)) => (alloc::vec![both], Some(both)),
                Some((both, false)) => (alloc::vec![both], None),
                None => (alloc::vec![before, unit], None),
            },
        }
    });
    if flags & REMEMBER_NOTHING == 0 {
        if let Some(at) = at {
            waiting.swap_remove(at);
        }
        waiting.extend(accent.map(|accent| (thread, accent)));
    }
    let count = units.len().min(size as usize);
    // SAFETY: that many fit.
    unsafe { target.copy_from_nonoverlapping(units.as_ptr(), count) };
    if count > 0 && accent.is_some() {
        -1
    } else {
        count as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToUnicode(
    key: u32,
    scan: u32,
    state: *const [u8; 256],
    target: *mut u16,
    size: i32,
    flags: u32,
) -> i32 {
    unsafe { ToUnicodeEx(key, scan, state, target, size, flags, IN_USE) }
}

/// Like `ToUnicode`, in the system code page, which is UTF-8: an accented letter is two characters,
/// and more do not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToAsciiEx(
    key: u32,
    scan: u32,
    state: *const [u8; 256],
    target: *mut u16,
    flags: u32,
    layout: u64,
) -> i32 {
    let mut unit = 0;
    let count = unsafe { ToUnicodeEx(key, scan, state, &mut unit, 1, flags, layout) };
    if count != 1 {
        return 0;
    }
    let mut bytes = [0; 4];
    let c = char::from_u32(unit as u32).unwrap_or_default();
    match *c.encode_utf8(&mut bytes).as_bytes() {
        [byte] => {
            unsafe { *target = byte as u16 };
            1
        }
        [first, second] => {
            unsafe { *target = u16::from_le_bytes([first, second]) };
            2
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToAscii(
    key: u32,
    scan: u32,
    state: *const [u8; 256],
    target: *mut u16,
    flags: u32,
) -> i32 {
    unsafe { ToAsciiEx(key, scan, state, target, flags, IN_USE) }
}

// --- Which ones there are ---

/// The same for all threads, as in Windows unless it is asked otherwise.
#[unsafe(no_mangle)]
pub extern "system" fn GetKeyboardLayout(_: u32) -> u64 {
    extended(in_use().handle)
}

/// Its number, in eight digits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardLayoutNameW(target: *mut u16) -> Bool {
    let id = in_use().id;
    let digit = |at: u32| char::from_digit(id >> (28 - at * 4) & 0xF, 16).unwrap_or('0');
    let name: [u16; 9] = core::array::from_fn(|at| match at {
        8 => 0,
        at => digit(at as u32).to_ascii_uppercase() as u16,
    });
    // SAFETY: the nine that Windows states fit.
    unsafe { target.cast::<[u16; 9]>().write_unaligned(name) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardLayoutNameA(target: *mut [u8; 9]) -> Bool {
    let mut name = [0u16; 9];
    unsafe {
        let done = GetKeyboardLayoutNameW(name.as_mut_ptr());
        *target = name.map(|unit| unit as u8);
        done
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardLayoutList(count: i32, target: *mut u64) -> i32 {
    let (all, _) = chosen();
    if count <= 0 || target.is_null() {
        return all.len() as i32;
    }
    let all = all.iter().take(count as usize);
    let given = all.enumerate().map(|(at, one)| {
        // SAFETY: that many fit.
        unsafe { target.add(at).write_unaligned(extended(one.handle)) };
    });
    given.count() as i32
}

fn set_chosen(all: &[Chosen], used: usize) -> bool {
    let asked = [all.as_ptr() as u64, all.len() as u64, used as u64, 0];
    request(operation::SET_KEYBOARDS, 0, asked).is_ok()
}

/// One that was not there is only added until powering off.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadKeyboardLayoutW(name: *const u16, flags: u32) -> u64 {
    const USE_IT: u32 = 1;
    let name = alloc::string::String::from_utf16_lossy(unsafe { units(name) });
    let Ok(id) = u32::from_str_radix(name.trim(), 16) else {
        set_error(error::INVALID_PARAMETER);
        return 0;
    };
    let find = || {
        let (all, _) = chosen();
        all.into_iter().find(|one| one.id == id)
    };
    if find().is_none() {
        let (mut all, used) = chosen();
        all.push(Chosen {
            id,
            handle: 0,
            is_temporary: 1,
        });
        if !set_chosen(&all, used) {
            return 0;
        }
    }
    let handle = find().map_or(0, |one| extended(one.handle));
    if flags & USE_IT != 0 && handle != 0 {
        ActivateKeyboardLayout(handle, 0);
    }
    handle
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadKeyboardLayoutA(name: *const u8, flags: u32) -> u64 {
    unsafe { LoadKeyboardLayoutW(wide(name).as_ptr(), flags) }
}

/// Returns the one before. The next and the previous one can also be asked for.
#[unsafe(no_mangle)]
pub extern "system" fn ActivateKeyboardLayout(layout: u64, _flags: u32) -> u64 {
    let before = GetKeyboardLayout(0);
    match request(operation::USE_KEYBOARD, 0, [layout & 0xFFFF_FFFF, 0, 0, 0]) {
        Ok(()) => before,
        Err(_) => 0,
    }
}

/// Only those that a program has added are removed, and never the last one.
#[unsafe(no_mangle)]
pub extern "system" fn UnloadKeyboardLayout(layout: u64) -> Bool {
    let (mut all, used) = chosen();
    let current = all[used];
    let is_it = |one: &Chosen| one.handle == layout as u32;
    let Some(at) = all.iter().position(is_it) else {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    };
    if all[at].is_temporary == 0 || all.len() == 1 {
        return FALSE;
    }
    all.remove(at);
    let used = all.iter().position(|one| *one == current).unwrap_or(0);
    set_chosen(&all, used) as Bool
}

/// The window is asked to change it, or told that it has changed.
pub fn asked(window: u64, message: u32, wparam: u64, lparam: u64) {
    const FORWARD: u64 = 2;
    const BACKWARD: u64 = 4;
    const NEXT: u64 = 1;
    const PREVIOUS: u64 = 0;
    if message == wm::INPUT_LANGUAGE_CHANGE {
        for child in children(window) {
            send(child, message, wparam, lparam);
        }
        return;
    }
    let to = match wparam {
        _ if wparam & FORWARD != 0 => NEXT,
        _ if wparam & BACKWARD != 0 => PREVIOUS,
        _ => lparam,
    };
    ActivateKeyboardLayout(to, 0);
}

// --- How it behaves ---

fn options() -> KeyboardOptions {
    let mut numbers = KeyboardOptions::USUAL.numbers();
    _ = request(
        operation::KEYBOARD_OPTIONS,
        0,
        [address(&mut numbers), 0, 0, 0],
    );
    KeyboardOptions::from_numbers(numbers)
}

/// `STICKYKEYS` and `TOGGLEKEYS` are only the first two; the rest is that of `FILTERKEYS`.
type Structure = [u32; 6];

/// Those of `SystemParametersInfo` that are about the keyboard. `None` for the others.
pub unsafe fn parameter(action: u32, value: u32, target: *mut u8, flags: u32) -> Option<Bool> {
    const GET_SPEED: u32 = 0x0A;
    const SET_SPEED: u32 = 0x0B;
    const GET_DELAY: u32 = 0x16;
    const SET_DELAY: u32 = 0x17;
    const GET_FILTER: u32 = 0x32;
    const SET_FILTER: u32 = 0x33;
    const GET_TOGGLE: u32 = 0x34;
    const SET_TOGGLE: u32 = 0x35;
    const GET_STICKY: u32 = 0x3A;
    const SET_STICKY: u32 = 0x3B;
    const TELL_ALL: u32 = 2;
    const SHORT: usize = 2;
    let mut options = options();
    let numbers = target.cast::<u32>();
    let is_set = matches!(
        action,
        SET_SPEED | SET_DELAY | SET_FILTER | SET_TOGGLE | SET_STICKY
    );
    let size = match action {
        GET_SPEED | GET_DELAY => 1,
        SET_SPEED | SET_DELAY => 0,
        GET_FILTER | SET_FILTER => size_of::<Structure>() / 4,
        GET_TOGGLE | SET_TOGGLE | GET_STICKY | SET_STICKY => SHORT,
        _ => return None,
    };
    if size > 0 && target.is_null() {
        set_error(error::INVALID_PARAMETER);
        return Some(FALSE);
    }
    let mut asked: Structure = [0; 6];
    if size >= SHORT {
        for (at, number) in asked[..size].iter_mut().enumerate() {
            // SAFETY: the caller gives a structure of that size.
            *number = unsafe { numbers.add(at).read_unaligned() };
        }
        if asked[0] as usize != size * 4 {
            set_error(error::INVALID_PARAMETER);
            return Some(FALSE);
        }
    }
    if !is_set {
        let given: Structure = match action {
            GET_SPEED => [options.speed, 0, 0, 0, 0, 0],
            GET_DELAY => [options.delay, 0, 0, 0, 0, 0],
            GET_TOGGLE => [asked[0], options.toggle, 0, 0, 0, 0],
            GET_STICKY => [asked[0], options.sticky, 0, 0, 0, 0],
            _ => [
                asked[0],
                options.filter,
                options.wait,
                options.repeat_delay,
                options.repeat,
                options.bounce,
            ],
        };
        for (at, &number) in given[..size].iter().enumerate() {
            // SAFETY: the same as above.
            unsafe { numbers.add(at).write_unaligned(number) };
        }
        return Some(TRUE);
    }
    match action {
        SET_SPEED => options.speed = value.min(31),
        SET_DELAY => options.delay = value.min(3),
        SET_TOGGLE => options.toggle = asked[1] | flag::AVAILABLE,
        SET_STICKY => options.sticky = asked[1] | flag::AVAILABLE,
        _ => {
            options.filter = asked[1] | flag::AVAILABLE;
            options.wait = asked[2];
            options.repeat_delay = asked[3];
            options.repeat = asked[4];
            options.bounce = asked[5];
        }
    }
    let mut new: [u32; OPTIONS] = options.numbers();
    let asked = [address(&mut new), 0, 0, 0];
    if request(operation::SET_KEYBOARD_OPTIONS, 0, asked).is_err() {
        return Some(FALSE);
    }
    if flags & TELL_ALL != 0 {
        for window in children(0) {
            post(window, wm::SETTING_CHANGE, action as u64, 0);
        }
    }
    Some(TRUE)
}

// --- For `input.dll` and the settings window. Only in windrost. ---

/// A layout that can be chosen.
#[repr(C)]
pub struct Described {
    id: u32,
    /// The `HKL` it has if nobody says another language.
    handle: u32,
    title: [u16; 96],
    english: [u16; 96],
}

/// All those there are for choosing. Returns how many, even if they do not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosListKeyboards(target: *mut Described, count: u32) -> u32 {
    let path: Vec<u16> = FILE.encode_utf16().chain([0]).collect();
    // SAFETY: the name ends in a null.
    let file = unsafe { icon::read_file(&path) }.unwrap_or_default();
    let number = |at: usize| {
        let bytes = file.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
    };
    let all = number(0).unwrap_or(0);
    let mut found = 0;
    let mut add = |layout: Layout| {
        let copy = |table: usize| {
            let mut name = [0; 96];
            let own = layout.list(table);
            let size = own.len().min(95);
            name[..size].copy_from_slice(&own[..size]);
            name
        };
        if found < count {
            // SAFETY: that many fit.
            unsafe {
                target.add(found as usize).write(Described {
                    id: layout.id(),
                    handle: layout.handle(),
                    title: copy(table::TITLE),
                    english: copy(table::ENGLISH),
                })
            };
        }
        found += 1;
    };
    for at in 0..all {
        let row = 4 + at * size_of::<Listed>();
        let (Some(start), Some(size)) = (number(row + 4), number(row + 8)) else {
            break;
        };
        let Some(bytes) = file.get(start..start + size) else {
            break;
        };
        let words = bytes.as_chunks::<2>().0.iter();
        let words: Vec<u16> = words.map(|&word| u16::from_le_bytes(word)).collect();
        Layout::new(&words).into_iter().for_each(&mut add);
    }
    if all == 0 {
        add(Layout::new(&SPANISH).unwrap());
    }
    found
}

/// Those that can be typed with, and which one is in use.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosGetKeyboards(
    target: *mut Chosen,
    count: u32,
    used: *mut u32,
) -> u32 {
    let (all, own) = chosen();
    // SAFETY: the caller guarantees it.
    unsafe {
        for (at, one) in all.iter().take(count as usize).enumerate() {
            target.add(at).write(*one);
        }
        if !used.is_null() {
            *used = own as u32;
        }
    }
    all.len() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosSetKeyboards(all: *const Chosen, count: u32, used: u32) -> Bool {
    let all = unsafe { core::slice::from_raw_parts(all, count as usize) };
    set_chosen(all, used as usize) as Bool
}
