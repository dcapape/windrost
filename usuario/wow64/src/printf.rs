//! Functions with as many arguments as their text says: in 32-bit code each one takes up one place or two,
//! and in 64-bit code always one.

use crate::gateway::Call;
use crate::{bytes, call, function, low, read};
use alloc::vec::Vec;

/// A unit of a text, of one or two bytes.
trait Unit: Copy + Default + From<u8> + PartialEq {
    fn byte(self) -> u8;
}

impl Unit for u8 {
    fn byte(self) -> u8 {
        self
    }
}

impl Unit for u16 {
    /// What is not ASCII is never part of a format.
    fn byte(self) -> u8 {
        u8::try_from(self).unwrap_or(0)
    }
}

/// The text up to its end, which also goes.
unsafe fn text<T: Unit>(at: u32) -> Vec<T> {
    let size = size_of::<T>() as u32;
    let mut all = Vec::new();
    for index in 0.. {
        let unit: T = unsafe { read(at + index * size) };
        all.push(unit);
        if unit == T::default() {
            break;
        }
    }
    all
}

/// The arguments of `printf` and its text, where the size of an address no longer depends on who reads it.
unsafe fn printed<T: Unit>(pattern: u32, mut list: u32) -> (Vec<T>, Vec<u64>) {
    let pattern = unsafe { text::<T>(pattern) };
    let (mut new, mut values) = (Vec::with_capacity(pattern.len()), Vec::new());
    let mut next = |size: u32| {
        list += size;
        list - size
    };
    let mut at = 0;
    let byte = |at: usize| pattern.get(at).map_or(0, |unit| unit.byte());
    while at < pattern.len() {
        new.push(pattern[at]);
        at += 1;
        if byte(at - 1) != b'%' {
            continue;
        }
        let start = new.len();
        // Marks, width and precision.
        while matches!(
            byte(at),
            b'-' | b'+' | b' ' | b'#' | b'0'..=b'9' | b'.' | b'*'
        ) {
            if byte(at) == b'*' {
                values.push(unsafe { read::<i32>(next(4)) } as u64);
            }
            new.push(pattern[at]);
            at += 1;
        }
        let mut is_long = false;
        loop {
            let three = [byte(at), byte(at + 1), byte(at + 2)];
            let (length, keep) = match three {
                [b'I', b'6', b'4'] => (3, true),
                [b'I', b'3', b'2'] => (3, false),
                [b'l', b'l', _] => (2, true),
                // 32 bits, which is how an `int` is.
                [b'I' | b'z' | b't', ..] => (1, false),
                [b'j', ..] => (1, true),
                [b'h' | b'l' | b'L' | b'w', ..] => {
                    new.push(pattern[at]);
                    at += 1;
                    continue;
                }
                _ => break,
            };
            if keep {
                is_long = true;
                new.extend(pattern[at..at + length].iter().copied());
            }
            at += length;
        }
        match byte(at) {
            0 => break,
            b'%' => {}
            b'a' | b'A' | b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => {
                values.push(unsafe { read(next(8)) });
            }
            b'p' | b'P' => {
                // Eight digits, and not sixteen.
                if new.len() == start {
                    new.extend([b'0', b'8'].map(T::from));
                }
                values.push(unsafe { read::<u32>(next(4)) } as u64);
                new.push(T::from(b'X'));
                at += 1;
                continue;
            }
            _ if is_long => values.push(unsafe { read(next(8)) }),
            b'd' | b'i' => values.push(unsafe { read::<i32>(next(4)) } as u64),
            _ => values.push(unsafe { read::<u32>(next(4)) } as u64),
        }
        new.push(pattern[at]);
        at += 1;
    }
    if new.last() != Some(&T::default()) {
        new.push(T::default());
    }
    // So that there is somewhere to read from.
    values.push(0);
    (new, values)
}

/// The same for `scanf`: they are all addresses, and the sizes of the buffers.
unsafe fn scanned<T: Unit>(pattern: u32, list: u32) -> (Vec<T>, Vec<u64>) {
    let pattern = unsafe { text::<T>(pattern) };
    let (mut new, mut at) = (Vec::with_capacity(pattern.len()), 0);
    let byte = |at: usize| pattern.get(at).map_or(0, |unit| unit.byte());
    let mut count = 0;
    while at < pattern.len() {
        new.push(pattern[at]);
        at += 1;
        if byte(at - 1) != b'%' {
            continue;
        }
        count += 2;
        while matches!(byte(at), b'0'..=b'9' | b'*') {
            new.push(pattern[at]);
            at += 1;
        }
        // An address or a size has 32 bits.
        match [byte(at), byte(at + 1)] {
            [b'I', b'6'] => {}
            [b'I', b'3'] => at += 3,
            [b'I' | b'z' | b't', _] => at += 1,
            [b'p', _] => {
                new.push(T::from(b'x'));
                at += 1;
            }
            [b'%', _] => {
                new.push(pattern[at]);
                at += 1;
            }
            _ => {}
        }
    }
    // Those that are not there are not used, but the stack could end before.
    let end = crate::thread::teb_64();
    let end = unsafe { low((*end).stack_base) };
    let inside = |at: &u32| list >= end || *at < end;
    let places = (0..count).map(|index| list + index * 4).take_while(inside);
    (
        new,
        places
            .map(|at| unsafe { read::<u32>(at) } as u64)
            .chain([0])
            .collect(),
    )
}

/// What goes before the text: `i` for an address, `u` for a number, `p` for a `FILE *` and `q` for a 64-bit
/// one. After the text, `i` is the language.
struct Shape {
    name: &'static str,
    before: &'static str,
    after: &'static str,
    /// The one that takes a list, with the same things before.
    other: &'static str,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Narrow,
    Wide,
    NarrowScan,
    WideScan,
}

use Kind::{Narrow, NarrowScan, Wide, WideScan};

macro_rules! shapes {
    ($($kind:ident $before:literal $after:literal: $($name:ident => $other:ident),*;)*) => {
        const SHAPES: &[Shape] = &[$($(Shape {
            name: stringify!($name),
            before: $before,
            after: $after,
            other: stringify!($other),
            kind: $kind,
        },)*)*];
    };
}

// Those that are the same as their other one already take a list.
shapes! {
    Narrow "" "": printf => vprintf, printf_s => vprintf_s, vprintf => vprintf, vprintf_s => vprintf_s,
        _scprintf => _vscprintf, _vscprintf => _vscprintf;
    Narrow "p" "": fprintf => vfprintf, fprintf_s => vfprintf_s, vfprintf => vfprintf,
        vfprintf_s => vfprintf_s;
    Narrow "i" "": sprintf => vsprintf, vsprintf => vsprintf, wsprintfA => wvsprintfA,
        wvsprintfA => wvsprintfA;
    Narrow "iu" "": _snprintf => _vsnprintf, _vsnprintf => _vsnprintf, vsnprintf => vsnprintf,
        sprintf_s => vsprintf_s, vsprintf_s => vsprintf_s;
    Narrow "iuu" "": _snprintf_s => _vsnprintf_s, _vsnprintf_s => _vsnprintf_s;
    Wide "" "": wprintf => vwprintf, wprintf_s => vwprintf_s, vwprintf => vwprintf,
        vwprintf_s => vwprintf_s, _scwprintf => _vscwprintf, _vscwprintf => _vscwprintf;
    Wide "p" "": fwprintf => vfwprintf, fwprintf_s => vfwprintf_s, vfwprintf => vfwprintf,
        vfwprintf_s => vfwprintf_s;
    Wide "i" "": swprintf => vswprintf, vswprintf => vswprintf, wsprintfW => wvsprintfW,
        wvsprintfW => wvsprintfW;
    Wide "iu" "": _snwprintf => _vsnwprintf, _vsnwprintf => _vsnwprintf, swprintf_s => vswprintf_s,
        vswprintf_s => vswprintf_s;
    Wide "iuu" "": _snwprintf_s => _vsnwprintf_s, _vsnwprintf_s => _vsnwprintf_s;
    Narrow "qp" "i": __stdio_common_vfprintf => __stdio_common_vfprintf,
        __stdio_common_vfprintf_s => __stdio_common_vfprintf_s,
        __stdio_common_vfprintf_p => __stdio_common_vfprintf_p;
    Narrow "qiu" "i": __stdio_common_vsprintf => __stdio_common_vsprintf,
        __stdio_common_vsprintf_s => __stdio_common_vsprintf_s,
        __stdio_common_vsprintf_p => __stdio_common_vsprintf_p;
    Narrow "qiuu" "i": __stdio_common_vsnprintf_s => __stdio_common_vsnprintf_s;
    Wide "qp" "i": __stdio_common_vfwprintf => __stdio_common_vfwprintf,
        __stdio_common_vfwprintf_s => __stdio_common_vfwprintf_s,
        __stdio_common_vfwprintf_p => __stdio_common_vfwprintf_p;
    Wide "qiu" "i": __stdio_common_vswprintf => __stdio_common_vswprintf,
        __stdio_common_vswprintf_s => __stdio_common_vswprintf_s,
        __stdio_common_vswprintf_p => __stdio_common_vswprintf_p;
    Wide "qiuu" "i": __stdio_common_vsnwprintf_s => __stdio_common_vsnwprintf_s;
    NarrowScan "" "": scanf => vscanf, scanf_s => vscanf_s, vscanf => vscanf, vscanf_s => vscanf_s;
    NarrowScan "p" "": fscanf => vfscanf, fscanf_s => vfscanf_s, vfscanf => vfscanf,
        vfscanf_s => vfscanf_s;
    NarrowScan "i" "": sscanf => vsscanf, sscanf_s => vsscanf_s, vsscanf => vsscanf,
        vsscanf_s => vsscanf_s;
    NarrowScan "qp" "i": __stdio_common_vfscanf => __stdio_common_vfscanf;
    NarrowScan "qiu" "i": __stdio_common_vsscanf => __stdio_common_vsscanf;
    WideScan "" "": wscanf => vwscanf, wscanf_s => vwscanf_s, vwscanf => vwscanf,
        vwscanf_s => vwscanf_s;
    WideScan "p" "": fwscanf => vfwscanf, fwscanf_s => vfwscanf_s, vfwscanf => vfwscanf,
        vfwscanf_s => vfwscanf_s;
    WideScan "i" "": swscanf => vswscanf, swscanf_s => vswscanf_s, vswscanf => vswscanf,
        vswscanf_s => vswscanf_s;
    WideScan "qp" "i": __stdio_common_vfwscanf => __stdio_common_vfwscanf;
    WideScan "qiu" "i": __stdio_common_vswscanf => __stdio_common_vswscanf;
}

pub fn has(name: &str) -> bool {
    SHAPES.iter().any(|shape| shape.name == name)
}

/// All of them. Those of `wvsprintf` are `stdcall`.
pub unsafe fn run(call_: &mut Call) -> u64 {
    let Some(shape) = SHAPES.iter().find(|shape| shape.name == call_.name) else {
        return 0;
    };
    let (mut values, mut index) = (Vec::new(), 0);
    let mut take = |values: &mut Vec<u64>, codes: &str| {
        for code in codes.bytes() {
            values.push(match code {
                b'q' => {
                    index += 1;
                    call_.long(index - 1)
                }
                b'p' => crate::crt::file(call_.argument(index)),
                _ => call_.signed(index),
            });
            index += 1;
        }
        index
    };
    let pattern = call_.argument(take(&mut values, shape.before));
    let list = take(&mut values, "i");
    let list = if list > shape.before.len() {
        take(&mut values, shape.after)
    } else {
        list
    };
    let text_at = values.len() - 1 - shape.after.len();
    let list = match shape.name == shape.other {
        true => call_.argument(list),
        false => call_.place(list),
    };
    // Without a text, or the size of a buffer that says -1, the function itself answers.
    if pattern == 0 {
        return u32::MAX as u64;
    }
    let library = if shape.name.starts_with('w') && shape.name.contains("sprintf") {
        "user32.dll"
    } else {
        "msvcrt.dll"
    };
    let other = function(library, shape.other);
    let mut run = |text: u64, arguments: &[u64]| {
        values[text_at] = text;
        values.push(arguments.as_ptr() as u64);
        unsafe { call(other, &values) as u32 as u64 }
    };
    unsafe {
        match shape.kind {
            Narrow => {
                let (text, arguments) = printed::<u8>(pattern, list);
                run(text.as_ptr() as u64, &arguments)
            }
            Wide => {
                let (text, arguments) = printed::<u16>(pattern, list);
                run(text.as_ptr() as u64, &arguments)
            }
            NarrowScan => {
                let (text, arguments) = scanned::<u8>(pattern, list);
                run(text.as_ptr() as u64, &arguments)
            }
            WideScan => {
                let (text, arguments) = scanned::<u16>(pattern, list);
                run(text.as_ptr() as u64, &arguments)
            }
        }
    }
}

/// `FormatMessage(flags, source, code, language, buffer, size, arguments)`.
pub unsafe fn format_message(call_: &mut Call) -> u64 {
    const FROM_STRING: u32 = 0x400;
    const IS_ARRAY: u32 = 0x2000;
    const IGNORE_INSERTS: u32 = 0x200;
    unsafe {
        let flags = call_.argument(0);
        let mut list = call_.argument(6);
        let mut values = Vec::new();
        if list != 0 && flags & IGNORE_INSERTS == 0 {
            if flags & IS_ARRAY == 0 {
                list = read(list);
            }
            // As many as the largest one that the text mentions, with what it says of each one.
            let mut largest = 9;
            if flags & FROM_STRING != 0 {
                let units: Vec<u8> = match call_.name.ends_with('W') {
                    true => text::<u16>(call_.argument(1))
                        .into_iter()
                        .map(Unit::byte)
                        .collect(),
                    false => bytes(call_.argument(1)).to_vec(),
                };
                largest = inserts(&units);
            }
            values = (0..largest)
                .map(|index| read::<u32>(list + index * 4) as u64)
                .collect();
        }
        values.push(0);
        let arguments = match list {
            0 => 0,
            _ => values.as_ptr() as u64,
        };
        let arguments = [
            (flags | if list != 0 { IS_ARRAY } else { 0 }) as u64,
            call_.signed(1),
            call_.argument(2) as u64,
            call_.argument(3) as u64,
            call_.signed(4),
            call_.argument(5) as u64,
            arguments,
        ];
        // With `FORMAT_MESSAGE_ALLOCATE_BUFFER`, it leaves an address there.
        const ALLOCATES: u32 = 0x100;
        let mut block = 0u64;
        let target = call_.argument(4);
        if flags & ALLOCATES != 0 && target != 0 {
            let mut arguments = arguments;
            arguments[4] = &raw mut block as u64;
            let result = call(call_.target, &arguments);
            crate::write(target, (&raw const block).read_volatile() as u32);
            return result;
        }
        call(call_.target, &arguments)
    }
}

/// The largest `%1` to `%99` of a text.
fn inserts(text: &[u8]) -> u32 {
    let mut largest = 0;
    for (index, _) in text.iter().enumerate().filter(|(_, byte)| **byte == b'%') {
        let digits = text[index + 1..].iter().take(2);
        let number = digits.take_while(|byte| byte.is_ascii_digit());
        largest = largest.max(number.fold(0, |all, &digit| all * 10 + (digit - b'0') as u32));
    }
    largest
}
