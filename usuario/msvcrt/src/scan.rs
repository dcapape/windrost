//! La familia de `scanf`.

use crate::convert::{parse_float, parse_integer};
use crate::locale::{decode, encode, push_units};
use crate::streams::File;
use crate::strings::{Unit, length, slice};
use alloc::vec::Vec;
use core::ffi::VaList;

/// De dónde se leen los caracteres.
trait Source {
    fn next(&mut self) -> Option<u32>;
    fn back(&mut self, c: u32);
}

struct Text<'a, T> {
    text: &'a [T],
    at: usize,
}

impl<T: Unit> Source for Text<'_, T> {
    fn next(&mut self) -> Option<u32> {
        let c = self.text.get(self.at)?.code();
        self.at += 1;
        Some(c)
    }

    fn back(&mut self, _: u32) {
        self.at -= 1;
    }
}

struct Stream {
    file: *mut File,
    wide: bool,
}

impl Source for Stream {
    fn next(&mut self) -> Option<u32> {
        // SAFETY: el archivo es válido y está bloqueado durante la lectura.
        unsafe {
            if self.wide {
                crate::streams::get_wide(self.file).map(u32::from)
            } else {
                crate::streams::get(self.file).map(u32::from)
            }
        }
    }

    fn back(&mut self, c: u32) {
        // SAFETY: igual que arriba.
        unsafe {
            if self.wide {
                crate::streams::ungetwc(c as u16, self.file);
            } else {
                crate::streams::ungetc(c as i32, self.file);
            }
        }
    }
}

fn is_space(c: u32) -> bool {
    matches!(c, 9..=13 | 32)
}

fn skip_spaces(source: &mut dyn Source, read: &mut usize) {
    while let Some(c) = source.next() {
        if !is_space(c) {
            source.back(c);
            break;
        }
        *read += 1;
    }
}

/// Reúne los caracteres que pueden formar parte de un número.
fn number(
    source: &mut dyn Source,
    width: usize,
    read: &mut usize,
    accepts: impl Fn(&[u32], u32) -> bool,
) -> Vec<u32> {
    let mut text = Vec::new();
    while text.len() < width {
        let Some(c) = source.next() else {
            break;
        };
        if !accepts(&text, c) {
            source.back(c);
            break;
        }
        text.push(c);
    }
    *read += text.len();
    text
}

fn integer_accepts(base: u32) -> impl Fn(&[u32], u32) -> bool {
    move |text, c| {
        let Some(c) = char::from_u32(c) else {
            return false;
        };
        let signed = matches!(text.first(), Some(0x2B | 0x2D));
        let digits = &text[signed as usize..];
        let is_hex = base == 16 || base == 0 && digits.len() >= 2 && digits[1] | 0x20 == 0x78;
        match c {
            '+' | '-' => text.is_empty(),
            'x' | 'X' => (base == 16 || base == 0) && digits == [0x30],
            _ => {
                let base = match base {
                    _ if is_hex => 16,
                    0 if digits.first() == Some(&0x30) => 8,
                    0 => 10,
                    base => base,
                };
                c.is_digit(base)
            }
        }
    }
}

fn float_accepts(text: &[u32], c: u32) -> bool {
    let Some(c) = char::from_u32(c) else {
        return false;
    };
    let exponent = text.iter().position(|&c| c | 0x20 == 0x65);
    match c {
        '0'..='9' => true,
        '.' => exponent.is_none() && !text.contains(&0x2E),
        'e' | 'E' => exponent.is_none() && text.iter().any(|c| (0x30..0x3A).contains(c)),
        '+' | '-' => text.is_empty() || exponent == Some(text.len() - 1),
        _ => false,
    }
}

/// Conjunto de `%[…]`.
struct Set {
    ranges: Vec<(u32, u32)>,
    negated: bool,
}

impl Set {
    fn parse(at: impl Fn(usize) -> u32, i: &mut usize) -> Self {
        let negated = at(*i) == '^' as u32;
        *i += negated as usize;
        let mut ranges = Vec::new();
        let start = *i;
        while at(*i) != 0 && (at(*i) != ']' as u32 || *i == start) {
            let low = at(*i);
            let end = at(*i + 2);
            if at(*i + 1) == '-' as u32 && end != ']' as u32 && end != 0 {
                ranges.push((low.min(end), low.max(end)));
                *i += 3;
            } else {
                ranges.push((low, low));
                *i += 1;
            }
        }
        *i += 1;
        Self { ranges, negated }
    }

    fn contains(&self, c: u32) -> bool {
        let mut ranges = self.ranges.iter();
        ranges.any(|&(low, high)| (low..=high).contains(&c)) != self.negated
    }
}

struct Arguments(*const u64);

impl Arguments {
    unsafe fn next(&mut self) -> u64 {
        unsafe {
            let value = *self.0;
            self.0 = self.0.add(1);
            value
        }
    }
}

/// `secure`: tras cada texto viene el tamaño de su destino, como en `scanf_s`.
unsafe fn scan<T: Unit>(
    source: &mut dyn Source,
    pattern: *const T,
    arguments: *const u64,
    secure: bool,
    wide_strings: bool,
) -> i32 {
    let is_wide = size_of::<T>() == 2;
    let pattern = unsafe { slice(pattern) };
    let at = |i: usize| pattern.get(i).map_or(0, |c| c.code());
    let mut arguments = Arguments(arguments);
    let (mut i, mut read, mut assigned) = (0, 0, 0);
    let mut reached_end = false;
    while i < pattern.len() {
        let c = at(i);
        i += 1;
        if is_space(c) {
            skip_spaces(source, &mut read);
            continue;
        }
        if c != '%' as u32 {
            match source.next() {
                Some(found) if found == c => read += 1,
                Some(found) => {
                    source.back(found);
                    break;
                }
                None => {
                    reached_end = true;
                    break;
                }
            }
            continue;
        }
        let suppressed = at(i) == '*' as u32;
        i += suppressed as usize;
        let mut width = 0;
        while let digit @ 0x30..=0x39 = at(i) {
            width = width * 10 + digit as usize - 0x30;
            i += 1;
        }
        // Tamaño de los enteros, y si los textos se piden de un tipo concreto.
        let (mut size, mut long, mut forced) = (4, 0, None);
        loop {
            match char::from_u32(at(i)) {
                Some('h') => {
                    size = if size == 2 { 1 } else { 2 };
                    forced = Some(false);
                }
                Some('l' | 'w') => {
                    long += 1;
                    size = if long == 2 { 8 } else { 4 };
                    forced = Some(true);
                }
                Some('L') => long = 1,
                Some('z' | 't' | 'j') => size = 8,
                Some('I') if at(i + 1) == '6' as u32 && at(i + 2) == '4' as u32 => {
                    size = 8;
                    i += 2;
                }
                Some('I') if at(i + 1) == '3' as u32 && at(i + 2) == '2' as u32 => i += 2,
                Some('I') => size = 8,
                _ => break,
            }
            i += 1;
        }
        let Some(kind) = char::from_u32(at(i)).filter(|&c| c != '\0') else {
            break;
        };
        i += 1;
        if !matches!(kind, 'c' | 'C' | '[' | 'n') {
            skip_spaces(source, &mut read);
        }
        let store = |target: u64, value: u64| unsafe {
            match size {
                1 => *(target as *mut u8) = value as u8,
                2 => *(target as *mut u16) = value as u16,
                4 => *(target as *mut u32) = value as u32,
                _ => *(target as *mut u64) = value,
            }
        };
        let limit = if width == 0 { usize::MAX } else { width };
        match kind {
            '%' => match source.next() {
                Some(0x25) => read += 1,
                Some(c) => {
                    source.back(c);
                    break;
                }
                None => {
                    reached_end = true;
                    break;
                }
            },
            'n' => {
                if !suppressed {
                    store(unsafe { arguments.next() }, read as u64);
                }
            }
            'd' | 'i' | 'u' | 'x' | 'X' | 'o' | 'p' => {
                let base = match kind {
                    'i' => 0,
                    'x' | 'X' | 'p' => 16,
                    'o' => 8,
                    _ => 10,
                };
                let before = read;
                let text = number(source, limit, &mut read, integer_accepts(base));
                let found = parse_integer(|i| text.get(i).copied().unwrap_or(0), base);
                if found.used == 0 {
                    reached_end = read == before && at_end(source);
                    break;
                }
                let value = if found.negative {
                    found.magnitude.wrapping_neg()
                } else {
                    found.magnitude
                };
                if !suppressed {
                    let target = unsafe { arguments.next() };
                    if kind == 'p' {
                        unsafe { *(target as *mut u64) = value };
                    } else {
                        store(target, value);
                    }
                    assigned += 1;
                }
            }
            'e' | 'E' | 'f' | 'F' | 'g' | 'G' | 'a' | 'A' => {
                let before = read;
                let text = number(source, limit, &mut read, float_accepts);
                let found = parse_float(|i| text.get(i).copied().unwrap_or(0), false);
                if found.used == 0 {
                    reached_end = read == before && at_end(source);
                    break;
                }
                if !suppressed {
                    let target = unsafe { arguments.next() };
                    unsafe {
                        if long > 0 {
                            *(target as *mut f64) = found.value;
                        } else {
                            *(target as *mut f32) = found.value as f32;
                        }
                    }
                    assigned += 1;
                }
            }
            's' | 'S' | 'c' | 'C' | '[' => {
                let is_upper = kind.is_ascii_uppercase();
                let natural = is_wide && (wide_strings || is_upper) || !is_wide && is_upper;
                let natural = if is_wide && wide_strings && is_upper {
                    false
                } else {
                    natural
                };
                let to_wide = forced.unwrap_or(natural);
                let set = (kind == '[').then(|| Set::parse(at, &mut i));
                let is_char = matches!(kind, 'c' | 'C');
                let limit = if is_char && width == 0 { 1 } else { limit };
                let mut text = Vec::new();
                let mut ended = false;
                while text.len() < limit {
                    let Some(c) = source.next() else {
                        ended = true;
                        break;
                    };
                    let fits = match &set {
                        Some(set) => set.contains(c),
                        None => is_char || !is_space(c),
                    };
                    if !fits {
                        source.back(c);
                        break;
                    }
                    text.push(c);
                }
                read += text.len();
                if text.is_empty() || is_char && text.len() < limit {
                    reached_end = ended;
                    break;
                }
                if suppressed {
                    continue;
                }
                unsafe {
                    let target = arguments.next();
                    let room = if secure {
                        arguments.next() as u32 as usize
                    } else {
                        usize::MAX
                    };
                    if !store_text(&text, target, room, to_wide, is_wide, !is_char) {
                        break;
                    }
                }
                assigned += 1;
            }
            _ => break,
        }
    }
    if assigned == 0 && reached_end {
        -1
    } else {
        assigned
    }
}

fn at_end(source: &mut dyn Source) -> bool {
    match source.next() {
        Some(c) => {
            source.back(c);
            false
        }
        None => true,
    }
}

/// Guarda el texto leído en el tipo que se pide. Devuelve si cabía.
unsafe fn store_text(
    text: &[u32],
    target: u64,
    room: usize,
    to_wide: bool,
    from_wide: bool,
    terminated: bool,
) -> bool {
    let end = terminated as usize;
    if to_wide {
        let mut units: Vec<u16> = Vec::new();
        if from_wide {
            units.extend(text.iter().map(|&c| c as u16));
        } else {
            let bytes: Vec<u8> = text.iter().map(|&c| c as u8).collect();
            let mut rest = &bytes[..];
            while let Some((size, c)) = decode(rest) {
                push_units(c, &mut units);
                rest = &rest[size..];
            }
        }
        units.resize(units.len() + end, 0);
        if units.len() > room {
            return false;
        }
        unsafe { (target as *mut u16).copy_from_nonoverlapping(units.as_ptr(), units.len()) };
    } else {
        let mut bytes: Vec<u8> = Vec::new();
        if from_wide {
            text.iter().for_each(|&c| {
                encode(c, &mut bytes);
            });
        } else {
            bytes.extend(text.iter().map(|&c| c as u8));
        }
        bytes.resize(bytes.len() + end, 0);
        if bytes.len() > room {
            return false;
        }
        unsafe { (target as *mut u8).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    }
    true
}

unsafe fn scan_text<T: Unit>(
    text: *const T,
    size: usize,
    pattern: *const T,
    list: *const u64,
    secure: bool,
    wide_strings: bool,
) -> i32 {
    unsafe {
        let text = core::slice::from_raw_parts(text, length(text, size));
        let mut source = Text { text, at: 0 };
        scan(&mut source, pattern, list, secure, wide_strings)
    }
}

unsafe fn scan_file<T: Unit>(
    file: *mut File,
    pattern: *const T,
    list: *const u64,
    secure: bool,
    wide_strings: bool,
) -> i32 {
    unsafe {
        let _locked = crate::streams::lock(file);
        let mut source = Stream {
            file,
            wide: size_of::<T>() == 2,
        };
        scan(&mut source, pattern, list, secure, wide_strings)
    }
}

fn pointer(arguments: VaList) -> *const u64 {
    // SAFETY: en Windows, una lista de argumentos es solo un puntero.
    unsafe { core::mem::transmute(arguments) }
}

macro_rules! family {
    ($unit:ty, $secure:expr, $vsscanf:ident $sscanf:ident $vfscanf:ident $fscanf:ident
     $vscanf:ident $scanf:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vsscanf(
            text: *const $unit,
            pattern: *const $unit,
            list: *const u64,
        ) -> i32 {
            unsafe { scan_text(text, usize::MAX, pattern, list, $secure, true) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $sscanf(
            text: *const $unit,
            pattern: *const $unit,
            args: ...
        ) -> i32 {
            unsafe { $vsscanf(text, pattern, pointer(args)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vfscanf(
            file: *mut File,
            pattern: *const $unit,
            list: *const u64,
        ) -> i32 {
            unsafe { scan_file(file, pattern, list, $secure, true) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fscanf(file: *mut File, pattern: *const $unit, args: ...) -> i32 {
            unsafe { $vfscanf(file, pattern, pointer(args)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $vscanf(pattern: *const $unit, list: *const u64) -> i32 {
            unsafe { $vfscanf(crate::streams::input(), pattern, list) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $scanf(pattern: *const $unit, args: ...) -> i32 {
            unsafe { $vfscanf(crate::streams::input(), pattern, pointer(args)) }
        }
    };
}

family!(u8, false, vsscanf sscanf vfscanf fscanf vscanf scanf);
family!(u8, true, vsscanf_s sscanf_s vfscanf_s fscanf_s vscanf_s scanf_s);
family!(u16, false, vswscanf swscanf vfwscanf fwscanf vwscanf wscanf);
family!(u16, true, vswscanf_s swscanf_s vfwscanf_s fwscanf_s vwscanf_s wscanf_s);

/// Con un local, que siempre es el mismo.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _sscanf_l(
    text: *const u8,
    pattern: *const u8,
    _locale: u64,
    args: ...
) -> i32 {
    unsafe { vsscanf(text, pattern, pointer(args)) }
}

macro_rules! common {
    ($unit:ty, $from_text:ident $from_file:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $from_text(
            options: u64,
            text: *const $unit,
            size: usize,
            pattern: *const $unit,
            _locale: u64,
            list: *const u64,
        ) -> i32 {
            let (secure, wide_strings) = (options & 1 != 0, options & 2 != 0);
            unsafe { scan_text(text, size, pattern, list, secure, wide_strings) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $from_file(
            options: u64,
            file: *mut File,
            pattern: *const $unit,
            _locale: u64,
            list: *const u64,
        ) -> i32 {
            let (secure, wide_strings) = (options & 1 != 0, options & 2 != 0);
            unsafe { scan_file(file, pattern, list, secure, wide_strings) }
        }
    };
}

common!(u8, __stdio_common_vsscanf __stdio_common_vfscanf);
common!(u16, __stdio_common_vswscanf __stdio_common_vfwscanf);
