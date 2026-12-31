//! Texts with one byte per unit: `STRING`, in the encoding of the functions ending in `A`, in that
//! of the consoles (`Oem`) and in UTF-8. In windrost the three are UTF-8. At the end, the code pages
//! that a program brings in a table.

use crate::heap::RtlAllocateHeap;
use crate::path::units;
use crate::strings::{
    AnsiString, BUFFER_TOO_SMALL, RtlAnsiStringToUnicodeString, RtlFreeAnsiString,
    RtlUnicodeStringToAnsiSize, RtlUnicodeStringToAnsiString, bytes, compare, give, upper,
};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Status, UnicodeString};
use core::cmp::Ordering;
use core::ptr;

/// Only the usual letters: the bytes of the others say nothing on their own.
#[unsafe(no_mangle)]
pub extern "system" fn RtlUpperChar(c: u8) -> u8 {
    c.to_ascii_uppercase()
}

fn compare_bytes(a: &[u8], b: &[u8], ignore_case: u8) -> Ordering {
    match ignore_case {
        0 => a.cmp(b),
        _ => a.to_ascii_uppercase().cmp(&b.to_ascii_uppercase()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCompareString(
    a: *const AnsiString,
    b: *const AnsiString,
    ignore_case: u8,
) -> i32 {
    unsafe { compare_bytes(bytes(a), bytes(b), ignore_case) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEqualString(
    a: *const AnsiString,
    b: *const AnsiString,
    ignore_case: u8,
) -> u8 {
    unsafe { compare_bytes(bytes(a), bytes(b), ignore_case).is_eq() as u8 }
}

/// Whether the second starts with the first.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPrefixString(
    prefix: *const AnsiString,
    string: *const AnsiString,
    ignore_case: u8,
) -> u8 {
    let (prefix, string) = unsafe { (bytes(prefix), bytes(string)) };
    let start = string.get(..prefix.len());
    start.is_some_and(|start| compare_bytes(prefix, start, ignore_case).is_eq()) as u8
}

/// The sizes are in units, and either text may have nulls inside.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCompareUnicodeStrings(
    a: *const u16,
    a_length: usize,
    b: *const u16,
    b_length: usize,
    ignore_case: u8,
) -> i32 {
    unsafe { compare(piece(a, a_length), piece(b, b_length), ignore_case) as i32 }
}

unsafe fn piece<'a, T>(start: *const T, count: usize) -> &'a [T] {
    match count {
        0 => &[],
        count => unsafe { core::slice::from_raw_parts(start, count) },
    }
}

/// What fits, without a null. With no source, it is left empty.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyString(target: *mut AnsiString, source: *const AnsiString) {
    unsafe {
        let source = match source.is_null() {
            true => &[],
            false => bytes(source),
        };
        let count = source.len().min((*target).maximum_length as usize);
        (*target).buffer.copy_from(source.as_ptr(), count);
        (*target).length = count as u16;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUpperString(target: *mut AnsiString, source: *const AnsiString) {
    unsafe {
        RtlCopyString(target, source);
        for at in 0..(*target).length as usize {
            let c = (*target).buffer.add(at);
            *c = RtlUpperChar(*c);
        }
    }
}

unsafe fn append(target: *mut AnsiString, more: &[u8]) -> Status {
    unsafe {
        let target = &mut *target;
        let length = target.length as usize;
        if length + more.len() > target.maximum_length as usize {
            return BUFFER_TOO_SMALL;
        }
        target
            .buffer
            .add(length)
            .copy_from(more.as_ptr(), more.len());
        target.length = (length + more.len()) as u16;
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAppendStringToString(
    target: *mut AnsiString,
    source: *const AnsiString,
) -> Status {
    unsafe { append(target, bytes(source)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAppendAsciizToString(
    target: *mut AnsiString,
    source: *const u8,
) -> Status {
    if source.is_null() {
        return Status::SUCCESS;
    }
    unsafe { append(target, core::ffi::CStr::from_ptr(source.cast()).to_bytes()) }
}

// --- To UTF-16 and back ---

macro_rules! widen {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            target: *mut UnicodeString,
            source: *const AnsiString,
            is_new: u8,
        ) -> Status {
            unsafe { RtlAnsiStringToUnicodeString(target, source, is_new) }
        }
    )* };
}

widen! { RtlOemStringToUnicodeString RtlUTF8StringToUnicodeString }

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeStringToUTF8String(
    target: *mut AnsiString,
    source: *const UnicodeString,
    is_new: u8,
) -> Status {
    unsafe { RtlUnicodeStringToAnsiString(target, source, is_new) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeUTF8String(string: *mut AnsiString) {
    unsafe { RtlFreeAnsiString(string) }
}

fn uppercase(text: &[u16]) -> Vec<u16> {
    text.iter().map(|&unit| upper(unit)).collect()
}

macro_rules! narrow_uppercase {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            target: *mut AnsiString,
            source: *const UnicodeString,
            is_new: u8,
        ) -> Status {
            unsafe {
                let mut text = uppercase(units(&*source));
                let source = UnicodeString {
                    buffer: text.as_mut_ptr(),
                    ..*source
                };
                RtlUnicodeStringToAnsiString(target, &source, is_new)
            }
        }
    )* };
}

narrow_uppercase! { RtlUpcaseUnicodeStringToOemString RtlUpcaseUnicodeStringToAnsiString }

/// Without a null at the end. An empty text does not have a block.
unsafe fn give_counted(target: *mut AnsiString, text: &[u16], is_new: u8) -> Status {
    let text = String::from_utf16_lossy(text);
    let Ok(size) = u16::try_from(text.len()) else {
        return Status::INVALID_PARAMETER;
    };
    unsafe {
        let target = &mut *target;
        if is_new != 0 {
            let block = match size {
                0 => ptr::null_mut(),
                size => RtlAllocateHeap(0, 0, size as usize),
            };
            if size > 0 && block.is_null() {
                return Status::NO_MEMORY;
            }
            (target.buffer, target.maximum_length) = (block, size);
        } else if target.maximum_length < size {
            return Status::BUFFER_OVERFLOW;
        }
        target.buffer.copy_from(text.as_ptr(), text.len());
        target.length = size;
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeStringToCountedOemString(
    target: *mut AnsiString,
    source: *const UnicodeString,
    is_new: u8,
) -> Status {
    unsafe { give_counted(target, units(&*source), is_new) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUpcaseUnicodeStringToCountedOemString(
    target: *mut AnsiString,
    source: *const UnicodeString,
    is_new: u8,
) -> Status {
    unsafe { give_counted(target, &uppercase(units(&*source)), is_new) }
}

fn wide(text: &[u8]) -> Vec<u16> {
    String::from_utf8_lossy(text).encode_utf16().collect()
}

/// The first `count` of them, and how many bytes that is.
unsafe fn copy_out<T: Copy>(text: &[T], count: usize, target: *mut T, written: *mut u32) -> Status {
    unsafe {
        target.copy_from(text.as_ptr(), count);
        if let Some(written) = written.as_mut() {
            *written = (count * size_of::<T>()) as u32;
        }
    }
    Status::SUCCESS
}

macro_rules! pieces {
    ($(widen $widen:ident;)* $(narrow $narrow:ident $change:expr;)*) => {
        $(
            /// The sizes are in bytes. What does not fit is left out, and it is not an error.
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $widen(
                target: *mut u16,
                room: u32,
                written: *mut u32,
                source: *const u8,
                size: u32,
            ) -> Status {
                unsafe {
                    let text = wide(piece(source, size as usize));
                    copy_out(&text, text.len().min(room as usize / 2), target, written)
                }
            }
        )*
        $(
            /// The sizes are in bytes. What does not fit is left out, and it is not an error.
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $narrow(
                target: *mut u8,
                room: u32,
                written: *mut u32,
                source: *const u16,
                size: u32,
            ) -> Status {
                unsafe {
                    let text: Vec<u16> = $change(piece(source, size as usize / 2));
                    let text = String::from_utf16_lossy(&text);
                    let count = text.floor_char_boundary(room as usize);
                    copy_out(text.as_bytes(), count, target, written)
                }
            }
        )*
    };
}

pieces! {
    widen RtlMultiByteToUnicodeN;
    widen RtlOemToUnicodeN;
    narrow RtlUnicodeToMultiByteN <[u16]>::to_vec;
    narrow RtlUnicodeToOemN <[u16]>::to_vec;
    narrow RtlUpcaseUnicodeToMultiByteN uppercase;
    narrow RtlUpcaseUnicodeToOemN uppercase;
}

/// What it will take in bytes, without the null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlMultiByteToUnicodeSize(
    target: *mut u32,
    text: *const u8,
    size: u32,
) -> Status {
    unsafe { *target = wide(piece(text, size as usize)).len() as u32 * 2 };
    Status::SUCCESS
}

macro_rules! sizes {
    (widen $($widen:ident)*; narrow $($narrow:ident)*;) => {
        $(
            /// What it will take in bytes, with the null.
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $widen(source: *const AnsiString) -> u32 {
                (wide(unsafe { bytes(source) }).len() as u32 + 1) * 2
            }
        )*
        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $narrow(source: *const UnicodeString) -> u32 {
                unsafe { RtlUnicodeStringToAnsiSize(source) }
            }
        )*
    };
}

sizes! {
    widen RtlxAnsiStringToUnicodeSize RtlxOemStringToUnicodeSize RtlAnsiStringToUnicodeSize
        RtlOemStringToUnicodeSize;
    narrow RtlxUnicodeStringToAnsiSize RtlxUnicodeStringToOemSize RtlUnicodeStringToOemSize;
}

// --- Other texts ---

/// That the sizes make sense. There are no options yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlValidateUnicodeString(
    flags: u32,
    string: *const UnicodeString,
) -> Status {
    let Some(string) = (unsafe { string.as_ref() }) else {
        return Status::INVALID_PARAMETER;
    };
    let is_whole = string.length % 2 == 0 && string.maximum_length % 2 == 0;
    let has_place = !string.buffer.is_null() || string.maximum_length == 0;
    match flags == 0 && is_whole && has_place && string.length <= string.maximum_length {
        true => Status::SUCCESS,
        false => Status::INVALID_PARAMETER,
    }
}

/// The only algorithm there is is `HASH_STRING_ALGORITHM_X65599`, which is also the default one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlHashUnicodeString(
    string: *const UnicodeString,
    ignore_case: u8,
    algorithm: u32,
    hash: *mut u32,
) -> Status {
    const DEFAULT: u32 = 0;
    const X65599: u32 = 1;
    unsafe {
        let (Some(string), Some(hash)) = (string.as_ref(), hash.as_mut()) else {
            return Status::INVALID_PARAMETER;
        };
        if !matches!(algorithm, DEFAULT | X65599) {
            return Status::INVALID_PARAMETER;
        }
        *hash = units(string).iter().fold(0_u32, |hash, &unit| {
            let unit = if ignore_case != 0 { upper(unit) } else { unit };
            hash.wrapping_mul(65599).wrapping_add(unit as u32)
        });
    }
    Status::SUCCESS
}

/// In the given base: 2, 8, 10 or 16. Zero is base 10.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInt64ToUnicodeString(
    value: u64,
    base: u32,
    target: *mut UnicodeString,
) -> Status {
    let text = match base {
        0 | 10 => alloc::format!("{value}"),
        2 => alloc::format!("{value:b}"),
        8 => alloc::format!("{value:o}"),
        16 => alloc::format!("{value:X}"),
        _ => return Status::INVALID_PARAMETER,
    };
    let text: Vec<u16> = text.encode_utf16().collect();
    unsafe { give(target, &text, 0) }
}

/// Compares two altitudes of file system filters: decimal numbers of any length, which may have a
/// fraction.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCompareAltitudes(
    a: *const UnicodeString,
    b: *const UnicodeString,
) -> i32 {
    const ZERO: u16 = b'0' as u16;
    fn parts(text: &[u16]) -> (&[u16], &[u16]) {
        let point = text.iter().position(|&unit| unit == b'.' as u16);
        let (mut whole, mut fraction) = match point {
            Some(at) => (&text[..at], &text[at + 1..]),
            None => (text, &[][..]),
        };
        while let [ZERO, rest @ ..] = whole {
            whole = rest;
        }
        while let [rest @ .., ZERO] = fraction {
            fraction = rest;
        }
        (whole, fraction)
    }
    let ((a, a_fraction), (b, b_fraction)) = unsafe { (parts(units(&*a)), parts(units(&*b))) };
    let order = a.len().cmp(&b.len()).then(a.cmp(b));
    order.then(a_fraction.cmp(b_fraction)) as i32
}

// --- GUID ---

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`, in a new block.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlStringFromGUID(
    guid: *const [u8; 16],
    target: *mut UnicodeString,
) -> Status {
    let guid = unsafe { *guid };
    let a = u32::from_le_bytes([guid[0], guid[1], guid[2], guid[3]]);
    let b = u16::from_le_bytes([guid[4], guid[5]]);
    let c = u16::from_le_bytes([guid[6], guid[7]]);
    let mut text = alloc::format!("{{{a:08X}-{b:04X}-{c:04X}-{:02X}{:02X}-", guid[8], guid[9]);
    for byte in &guid[10..] {
        text += &alloc::format!("{byte:02X}");
    }
    text.push('}');
    let text: Vec<u16> = text.encode_utf16().collect();
    unsafe { give(target, &text, 1) }
}

fn read_guid(text: &[u16]) -> Option<[u8; 16]> {
    /// Which digits each byte is in: the first three numbers go backwards in memory.
    const PLACES: [usize; 16] = [7, 5, 3, 1, 12, 10, 17, 15, 20, 22, 25, 27, 29, 31, 33, 35];
    let marks = [
        (0, '{'),
        (9, '-'),
        (14, '-'),
        (19, '-'),
        (24, '-'),
        (37, '}'),
    ];
    if text.len() != 38 || marks.iter().any(|&(at, mark)| text[at] != mark as u16) {
        return None;
    }
    let digit = |at: usize| char::from_u32(text[at] as u32)?.to_digit(16);
    let mut guid = [0; 16];
    for (byte, at) in guid.iter_mut().zip(PLACES) {
        *byte = (digit(at)? << 4 | digit(at + 1)?) as u8;
    }
    Some(guid)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGUIDFromString(
    text: *const UnicodeString,
    target: *mut [u8; 16],
) -> Status {
    match read_guid(unsafe { units(&*text) }) {
        Some(guid) => unsafe { target.write_unaligned(guid) },
        None => return Status::INVALID_PARAMETER,
    }
    Status::SUCCESS
}

// --- Code pages that the program brings ---

/// `CPTABLEINFO`: where each part of a `C_….NLS` file is.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CodePage {
    number: u16,
    /// How many bytes a character can take.
    longest: u16,
    default: u16,
    unicode_default: u16,
    translated_default: u16,
    unicode_translated_default: u16,
    /// Whether some characters take two bytes.
    is_double: u16,
    lead_bytes: [u8; 12],
    /// From a byte to a unit.
    to_unicode: *const u16,
    /// From a unit to one byte or to two.
    from_unicode: *const u8,
    ranges: *const u16,
    /// For each first byte, where its table is, counting from here. Zero if it is not a first byte.
    offsets: *const u16,
}

const UTF8: u16 = 65001;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitCodePageTable(file: *const u16, target: *mut CodePage) {
    unsafe {
        let field = |at: usize| *file.add(at);
        let mut page = CodePage {
            number: field(1),
            longest: field(2),
            default: field(3),
            unicode_default: field(4),
            translated_default: field(5),
            unicode_translated_default: field(6),
            is_double: 0,
            lead_bytes: file.add(7).cast::<[u8; 12]>().read(),
            to_unicode: ptr::null(),
            from_unicode: ptr::null(),
            ranges: ptr::null(),
            offsets: ptr::null(),
        };
        if page.number != UTF8 {
            // After the header, how long what goes before the table back is.
            let start = file.add(field(0) as usize);
            page.from_unicode = start.add(*start as usize + 1).cast();
            page.to_unicode = start.add(1);
            // There may be another table, with the drawings of the control characters.
            let glyphs = start.add(257);
            page.ranges = match *glyphs {
                0 => glyphs.add(1),
                _ => glyphs.add(257),
            };
            if *page.ranges != 0 {
                page.is_double = 1;
                page.offsets = page.ranges.add(1);
            }
        }
        *target = page;
    }
}

impl CodePage {
    unsafe fn decode(&self, text: &[u8]) -> Vec<u16> {
        if self.number == UTF8 {
            return wide(text);
        }
        let mut found = Vec::with_capacity(text.len());
        let mut rest = text;
        while let [first, more @ ..] = rest {
            rest = more;
            unsafe {
                let table = match self.is_double {
                    0 => 0,
                    _ => *self.offsets.add(*first as usize),
                };
                found.push(match (table, more) {
                    (0, _) => *self.to_unicode.add(*first as usize),
                    // Half a character.
                    (_, []) => self.unicode_default,
                    (table, [second, more @ ..]) => {
                        rest = more;
                        *self.offsets.add(table as usize + *second as usize)
                    }
                });
            }
        }
        found
    }

    /// Only whole characters, up to `room` bytes.
    unsafe fn encode(&self, text: &[u16], room: usize) -> Vec<u8> {
        if self.number == UTF8 {
            let text = String::from_utf16_lossy(text);
            return text.as_bytes()[..text.floor_char_boundary(room)].to_vec();
        }
        let mut found = Vec::new();
        for &unit in text {
            let [low, high] = unsafe {
                match self.is_double {
                    0 => [*self.from_unicode.add(unit as usize), 0],
                    _ => self
                        .from_unicode
                        .cast::<[u8; 2]>()
                        .add(unit as usize)
                        .read(),
                }
            };
            let bytes: &[u8] = match high {
                0 => &[low],
                high => &[high, low],
            };
            if found.len() + bytes.len() > room {
                break;
            }
            found.extend(bytes);
        }
        found
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCustomCPToUnicodeN(
    page: *const CodePage,
    target: *mut u16,
    room: u32,
    written: *mut u32,
    source: *const u8,
    size: u32,
) -> Status {
    unsafe {
        let text = (*page).decode(piece(source, size as usize));
        copy_out(&text, text.len().min(room as usize / 2), target, written)
    }
}

macro_rules! to_custom {
    ($($name:ident $change:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            page: *const CodePage,
            target: *mut u8,
            room: u32,
            written: *mut u32,
            source: *const u16,
            size: u32,
        ) -> Status {
            unsafe {
                let text: Vec<u16> = $change(piece(source, size as usize / 2));
                let text = (*page).encode(&text, room as usize);
                copy_out(&text, text.len(), target, written)
            }
        }
    )* };
}

to_custom! {
    RtlUnicodeToCustomCPN <[u16]>::to_vec;
    RtlUpcaseUnicodeToCustomCPN uppercase;
}
