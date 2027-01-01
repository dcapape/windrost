//! The texts of the drivers: those of `Rtl...` and those of the C library.

use super::format::{AnsiString, format};
use super::layout::units;
use super::memory;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Status, UnicodeString};
use core::arch::naked_asm;

/// # Safety
/// The text must be null or end.
pub unsafe fn wide_length(text: *const u16) -> usize {
    if text.is_null() {
        return 0;
    }
    (0..)
        .take_while(|&index| unsafe { *text.add(index) } != 0)
        .count()
}

unsafe fn narrow_length(text: *const u8) -> usize {
    if text.is_null() {
        return 0;
    }
    (0..)
        .take_while(|&index| unsafe { *text.add(index) } != 0)
        .count()
}

unsafe fn wide_units<'a>(text: *const u16) -> &'a [u16] {
    match text.is_null() {
        true => &[],
        false => unsafe { core::slice::from_raw_parts(text, wide_length(text)) },
    }
}

/// # Safety
/// As in `wide_length`.
pub unsafe fn from_wide(text: *const u16) -> String {
    char::decode_utf16(unsafe { wide_units(text) }.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

pub extern "win64" fn upcase_char(unit: u16) -> u16 {
    change_case(unit, |c| {
        let mut upper = c.to_uppercase();
        upper.next().filter(|_| upper.next().is_none())
    })
}

pub extern "win64" fn downcase_char(unit: u16) -> u16 {
    change_case(unit, |c| {
        let mut lower = c.to_lowercase();
        lower.next().filter(|_| lower.next().is_none())
    })
}

/// Only those that stay as one unit.
fn change_case(unit: u16, change: impl Fn(char) -> Option<char>) -> u16 {
    let changed = char::from_u32(unit as u32).and_then(change);
    changed
        .and_then(|c| u16::try_from(c as u32).ok())
        .unwrap_or(unit)
}

pub unsafe extern "win64" fn init_unicode(string: *mut UnicodeString, text: *const u16) {
    const MOST: usize = 0xFFFC;
    let size = (unsafe { wide_length(text) } * 2).min(MOST) as u16;
    unsafe {
        string.write(UnicodeString {
            length: size,
            maximum_length: if text.is_null() { 0 } else { size + 2 },
            buffer: text.cast_mut(),
        });
    }
}

pub unsafe extern "win64" fn init_ansi(string: *mut AnsiString, text: *const u8) {
    let size = unsafe { narrow_length(text) }.min(0xFFFE) as u16;
    unsafe {
        string.write(AnsiString {
            length: size,
            maximum_length: if text.is_null() { 0 } else { size + 1 },
            buffer: text.cast_mut(),
        });
    }
}

/// Leaves the units after the first `start` bytes, with a null if it fits. Returns whether they all
/// have fitted.
unsafe fn put(target: *mut UnicodeString, start: u16, source: &[u16]) -> bool {
    unsafe {
        let room = (*target).maximum_length.saturating_sub(start) as usize / 2;
        let count = source.len().min(room);
        let place = (*target).buffer.add(start as usize / 2);
        place.copy_from(source.as_ptr(), count);
        if count < room {
            *place.add(count) = 0;
        }
        (*target).length = start + count as u16 * 2;
        count == source.len()
    }
}

pub unsafe extern "win64" fn copy_unicode(
    target: *mut UnicodeString,
    source: *const UnicodeString,
) {
    unsafe {
        if (*target).buffer.is_null() {
            (*target).length = 0;
            return;
        }
        put(target, 0, units(source));
    }
}

unsafe fn append(target: *mut UnicodeString, source: &[u16]) -> Status {
    unsafe {
        let start = (*target).length;
        if start as usize + source.len() * 2 > (*target).maximum_length as usize {
            return Status::BUFFER_TOO_SMALL;
        }
        if !source.is_empty() {
            put(target, start, source);
        }
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn append_wide(target: *mut UnicodeString, source: *const u16) -> Status {
    unsafe { append(target, wide_units(source)) }
}

pub unsafe extern "win64" fn append_unicode(
    target: *mut UnicodeString,
    source: *const UnicodeString,
) -> Status {
    unsafe { append(target, units(source)) }
}

fn compare_units(one: &[u16], other: &[u16], ignores_case: bool) -> i32 {
    let fold = |unit: u16| match ignores_case {
        true => upcase_char(unit),
        false => unit,
    };
    for (&a, &b) in one.iter().zip(other) {
        let (a, b) = (fold(a), fold(b));
        if a != b {
            return a as i32 - b as i32;
        }
    }
    one.len() as i32 - other.len() as i32
}

pub unsafe extern "win64" fn compare_unicode(
    one: *const UnicodeString,
    other: *const UnicodeString,
    ignores_case: u8,
) -> i32 {
    unsafe { compare_units(units(one), units(other), ignores_case != 0) }
}

pub unsafe extern "win64" fn equal_unicode(
    one: *const UnicodeString,
    other: *const UnicodeString,
    ignores_case: u8,
) -> u8 {
    unsafe { (compare_unicode(one, other, ignores_case) == 0) as u8 }
}

pub unsafe extern "win64" fn prefix_unicode(
    start: *const UnicodeString,
    whole: *const UnicodeString,
    ignores_case: u8,
) -> u8 {
    let (start, whole) = unsafe { (units(start), units(whole)) };
    let own = whole.get(..start.len());
    own.is_some_and(|own| compare_units(start, own, ignores_case != 0) == 0) as u8
}

unsafe fn allocate_for(target: *mut UnicodeString, size: usize) -> Status {
    if size > 0xFFFE {
        return Status::INVALID_PARAMETER;
    }
    let block = memory::allocate(size.max(2), true);
    if block.is_null() {
        return Status::NO_MEMORY;
    }
    unsafe {
        target.write(UnicodeString {
            length: 0,
            maximum_length: size as u16,
            buffer: block.cast(),
        });
    }
    Status::SUCCESS
}

unsafe fn change_all(
    target: *mut UnicodeString,
    source: *const UnicodeString,
    allocates: u8,
    change: extern "win64" fn(u16) -> u16,
) -> Status {
    unsafe {
        let changed: Vec<u16> = units(source).iter().map(|&unit| change(unit)).collect();
        if allocates != 0 {
            let status = allocate_for(target, changed.len() * 2);
            if status != Status::SUCCESS {
                return status;
            }
        } else if ((*target).maximum_length as usize) < changed.len() * 2 {
            return Status::BUFFER_OVERFLOW;
        }
        put(target, 0, &changed);
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn upcase_unicode(
    target: *mut UnicodeString,
    source: *const UnicodeString,
    allocates: u8,
) -> Status {
    unsafe { change_all(target, source, allocates, upcase_char) }
}

pub unsafe extern "win64" fn downcase_unicode(
    target: *mut UnicodeString,
    source: *const UnicodeString,
    allocates: u8,
) -> Status {
    unsafe { change_all(target, source, allocates, downcase_char) }
}

pub unsafe extern "win64" fn ansi_to_unicode(
    target: *mut UnicodeString,
    source: *const AnsiString,
    allocates: u8,
) -> Status {
    unsafe {
        let bytes: &[u8] = match (*source).buffer.is_null() {
            true => &[],
            false => core::slice::from_raw_parts((*source).buffer, (*source).length as usize),
        };
        let wide: Vec<u16> = String::from_utf8_lossy(bytes).encode_utf16().collect();
        let size = wide.len() * 2 + 2;
        if allocates != 0 {
            let status = allocate_for(target, size);
            if status != Status::SUCCESS {
                return status;
            }
        } else if ((*target).maximum_length as usize) < size {
            return Status::BUFFER_OVERFLOW;
        }
        put(target, 0, &wide);
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn unicode_to_ansi(
    target: *mut AnsiString,
    source: *const UnicodeString,
    allocates: u8,
) -> Status {
    unsafe {
        let text = super::layout::text(source);
        let size = text.len() + 1;
        if size > 0xFFFF {
            return Status::INVALID_PARAMETER;
        }
        if allocates != 0 {
            let block = memory::allocate(size, true);
            if block.is_null() {
                return Status::NO_MEMORY;
            }
            ((*target).buffer, (*target).maximum_length) = (block, size as u16);
        } else if ((*target).maximum_length as usize) < size {
            return Status::BUFFER_OVERFLOW;
        }
        (*target)
            .buffer
            .copy_from_nonoverlapping(text.as_ptr(), text.len());
        *(*target).buffer.add(text.len()) = 0;
        (*target).length = text.len() as u16;
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn free_unicode(string: *mut UnicodeString) {
    unsafe {
        memory::free((*string).buffer.cast());
        string.write_bytes(0, 1);
    }
}

pub unsafe extern "win64" fn free_ansi(string: *mut AnsiString) {
    unsafe {
        memory::free((*string).buffer);
        string.write_bytes(0, 1);
    }
}

fn in_base(mut value: u64, base: u32) -> Option<Vec<u16>> {
    let base = match base {
        0 => 10,
        2 | 8 | 10 | 16 => base as u64,
        _ => return None,
    };
    let mut digits = Vec::new();
    loop {
        digits.push(b"0123456789ABCDEF"[(value % base) as usize] as u16);
        value /= base;
        if value == 0 {
            break;
        }
    }
    digits.reverse();
    Some(digits)
}

pub unsafe extern "win64" fn int64_to_unicode(
    value: u64,
    base: u32,
    target: *mut UnicodeString,
) -> Status {
    let Some(digits) = in_base(value, base) else {
        return Status::INVALID_PARAMETER;
    };
    unsafe {
        if ((*target).maximum_length as usize) < digits.len() * 2 {
            return Status::BUFFER_OVERFLOW;
        }
        put(target, 0, &digits);
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn integer_to_unicode(
    value: u32,
    base: u32,
    target: *mut UnicodeString,
) -> Status {
    unsafe { int64_to_unicode(value as u64, base, target) }
}

pub unsafe extern "win64" fn unicode_to_integer(
    source: *const UnicodeString,
    base: u32,
    value: *mut u32,
) -> Status {
    let text = unsafe { super::layout::text(source) };
    let text = text.trim_start_matches(|c: char| c <= ' ');
    let (is_negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let prefixes = [("0x", 16), ("0o", 8), ("0b", 2)];
    let found = prefixes
        .iter()
        .find_map(|&(prefix, own)| Some((text.strip_prefix(prefix)?, own)));
    let (text, base) = match (base, found) {
        (0, Some(found)) => found,
        (0, None) => (text, 10),
        (2 | 8 | 10 | 16, _) => (text, base),
        _ => return Status::INVALID_PARAMETER,
    };
    let digits = text.chars().map_while(|c| c.to_digit(base));
    let number = digits.fold(0u32, |number, digit| {
        number.wrapping_mul(base).wrapping_add(digit)
    });
    unsafe {
        *value = match is_negative {
            true => number.wrapping_neg(),
            false => number,
        };
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn hash_unicode(
    string: *const UnicodeString,
    ignores_case: u8,
    _algorithm: u32,
    hash: *mut u32,
) -> Status {
    const FACTOR: u32 = 65599;
    let add = |hash: u32, &unit: &u16| {
        let unit = match ignores_case {
            0 => unit,
            _ => upcase_char(unit),
        };
        hash.wrapping_mul(FACTOR).wrapping_add(unit as u32)
    };
    unsafe { *hash = units(string).iter().fold(0, add) };
    Status::SUCCESS
}

/// As it is written, between braces.
pub fn guid_text(g: &[u8; 16]) -> String {
    let mut text = alloc::format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-",
        u32::from_le_bytes([g[0], g[1], g[2], g[3]]),
        u16::from_le_bytes([g[4], g[5]]),
        u16::from_le_bytes([g[6], g[7]]),
        g[8],
        g[9]
    );
    for byte in &g[10..] {
        text += &alloc::format!("{byte:02X}");
    }
    text.push('}');
    text
}

pub unsafe extern "win64" fn guid_to_unicode(
    guid: *const [u8; 16],
    target: *mut UnicodeString,
) -> Status {
    let text = guid_text(unsafe { &*guid });
    let wide: Vec<u16> = text.encode_utf16().collect();
    let status = unsafe { allocate_for(target, wide.len() * 2 + 2) };
    if status == Status::SUCCESS {
        unsafe { put(target, 0, &wide) };
    }
    status
}

pub unsafe extern "win64" fn unicode_to_guid(
    source: *const UnicodeString,
    guid: *mut [u8; 16],
) -> Status {
    let text = unsafe { super::layout::text(source) };
    let inner = text.strip_prefix('{').and_then(|t| t.strip_suffix('}'));
    let parse = |inner: &str| {
        let sizes = [8, 4, 4, 4, 12];
        let mut bytes = Vec::new();
        let mut parts = inner.split('-');
        for (index, size) in sizes.into_iter().enumerate() {
            let part = parts.next().filter(|part| part.len() == size)?;
            let value = u64::from_str_radix(part, 16).ok()?;
            let whole = value.to_be_bytes();
            let mut own = whole[8 - size / 2..].to_vec();
            if index < 3 {
                own.reverse();
            }
            bytes.extend(own);
        }
        <[u8; 16]>::try_from(bytes)
            .ok()
            .filter(|_| parts.next().is_none())
    };
    match inner.and_then(parse) {
        Some(bytes) => {
            unsafe { *guid = bytes };
            Status::SUCCESS
        }
        None => Status::INVALID_PARAMETER,
    }
}

// The C library.

pub unsafe extern "win64" fn strlen(text: *const u8) -> usize {
    unsafe { narrow_length(text) }
}

pub unsafe extern "win64" fn wcslen(text: *const u16) -> usize {
    unsafe { wide_length(text) }
}

pub unsafe extern "win64" fn strnlen(text: *const u8, most: usize) -> usize {
    (0..most)
        .take_while(|&index| unsafe { *text.add(index) } != 0)
        .count()
}

pub unsafe extern "win64" fn wcsnlen(text: *const u16, most: usize) -> usize {
    (0..most)
        .take_while(|&index| unsafe { *text.add(index) } != 0)
        .count()
}

/// The two kinds of character that the functions below work with.
trait Unit: Copy + PartialEq + Into<u32> {
    const NULL: Self;
    fn lower(self) -> Self;
}

impl Unit for u8 {
    const NULL: Self = 0;
    fn lower(self) -> Self {
        self.to_ascii_lowercase()
    }
}

impl Unit for u16 {
    const NULL: Self = 0;
    fn lower(self) -> Self {
        downcase_char(self)
    }
}

unsafe fn compare<T: Unit>(one: *const T, other: *const T, most: usize, ignores_case: bool) -> i32 {
    for index in 0..most {
        let (mut a, mut b) = unsafe { (*one.add(index), *other.add(index)) };
        if ignores_case {
            (a, b) = (a.lower(), b.lower());
        }
        if a != b {
            return if a.into() < b.into() { -1 } else { 1 };
        }
        if a == T::NULL {
            break;
        }
    }
    0
}

unsafe fn copy<T: Unit>(target: *mut T, source: *const T) -> *mut T {
    unsafe {
        let mut index = 0;
        loop {
            let unit = *source.add(index);
            *target.add(index) = unit;
            if unit == T::NULL {
                return target;
            }
            index += 1;
        }
    }
}

/// `strncpy`: fills with nulls what is left.
unsafe fn copy_some<T: Unit>(target: *mut T, source: *const T, count: usize) -> *mut T {
    unsafe {
        let mut has_ended = false;
        for index in 0..count {
            let unit = if has_ended {
                T::NULL
            } else {
                *source.add(index)
            };
            has_ended |= unit == T::NULL;
            *target.add(index) = unit;
        }
    }
    target
}

unsafe fn end_of<T: Unit>(text: *const T) -> usize {
    (0..)
        .take_while(|&index| unsafe { *text.add(index) } != T::NULL)
        .count()
}

unsafe fn concatenate<T: Unit>(target: *mut T, source: *const T, most: usize) -> *mut T {
    unsafe {
        let start = end_of(target);
        let mut index = 0;
        while index < most && *source.add(index) != T::NULL {
            *target.add(start + index) = *source.add(index);
            index += 1;
        }
        *target.add(start + index) = T::NULL;
    }
    target
}

unsafe fn find<T: Unit>(text: *const T, wanted: T, from_end: bool) -> *const T {
    unsafe {
        let length = end_of(text);
        let mut all = 0..=length;
        let is = |&index: &usize| *text.add(index) == wanted;
        let found = match from_end {
            true => all.rev().find(is),
            false => all.find(is),
        };
        found.map_or(core::ptr::null(), |index| text.add(index))
    }
}

unsafe fn find_text<T: Unit>(text: *const T, wanted: *const T) -> *const T {
    unsafe {
        let (length, size) = (end_of(text), end_of(wanted));
        let mut places = 0..(length + 1).saturating_sub(size);
        let found = places.find(|&at| (0..size).all(|i| *text.add(at + i) == *wanted.add(i)));
        found.map_or(core::ptr::null(), |index| text.add(index))
    }
}

/// `strcpy_s` and `strcat_s`: with nothing left halfway.
unsafe fn copy_safe<T: Unit>(target: *mut T, size: usize, source: *const T, appends: bool) -> i32 {
    const INVALID: i32 = 22;
    const TOO_SMALL: i32 = 34;
    if target.is_null() || size == 0 {
        return INVALID;
    }
    unsafe {
        if source.is_null() {
            *target = T::NULL;
            return INVALID;
        }
        let start = match appends {
            true => (0..size).take_while(|&i| *target.add(i) != T::NULL).count(),
            false => 0,
        };
        if start + end_of(source) >= size {
            *target = T::NULL;
            return if start == size { INVALID } else { TOO_SMALL };
        }
        copy(target.add(start), source);
    }
    0
}

macro_rules! both {
    ($($narrow:ident, $wide:ident($($name:ident: $kind:ident),*) $(-> $result:ident)? = $body:expr;)*) => { $(
        pub unsafe extern "win64" fn $narrow($($name: <u8 as Kinds>::$kind),*) $(-> <u8 as Kinds>::$result)? {
            unsafe { $body }
        }
        pub unsafe extern "win64" fn $wide($($name: <u16 as Kinds>::$kind),*) $(-> <u16 as Kinds>::$result)? {
            unsafe { $body }
        }
    )* };
}

pub trait Kinds {
    type Text;
    type Target;
    type Size;
    type Number;
    type Letter;
}

impl Kinds for u8 {
    type Text = *const u8;
    type Target = *mut u8;
    type Size = usize;
    type Number = i32;
    type Letter = i32;
}

impl Kinds for u16 {
    type Text = *const u16;
    type Target = *mut u16;
    type Size = usize;
    type Number = i32;
    type Letter = u16;
}

both! {
    strcmp, wcscmp(one: Text, other: Text) -> Number = compare(one, other, usize::MAX, false);
    strncmp, wcsncmp(one: Text, other: Text, most: Size) -> Number = compare(one, other, most, false);
    stricmp, wcsicmp(one: Text, other: Text) -> Number = compare(one, other, usize::MAX, true);
    strnicmp, wcsnicmp(one: Text, other: Text, most: Size) -> Number = compare(one, other, most, true);
    strcpy, wcscpy(target: Target, source: Text) -> Target = copy(target, source);
    strncpy, wcsncpy(target: Target, source: Text, count: Size) -> Target = copy_some(target, source, count);
    strcat, wcscat(target: Target, source: Text) -> Target = concatenate(target, source, usize::MAX);
    strncat, wcsncat(target: Target, source: Text, count: Size) -> Target = concatenate(target, source, count);
    strchr, wcschr(text: Text, wanted: Letter) -> Text = find(text, wanted as _, false);
    strrchr, wcsrchr(text: Text, wanted: Letter) -> Text = find(text, wanted as _, true);
    strstr, wcsstr(text: Text, wanted: Text) -> Text = find_text(text, wanted);
    strcpy_s, wcscpy_s(target: Target, size: Size, source: Text) -> Number = copy_safe(target, size, source, false);
    strcat_s, wcscat_s(target: Target, size: Size, source: Text) -> Number = copy_safe(target, size, source, true);
}

/// `_strlwr`.
pub unsafe extern "win64" fn strlwr(text: *mut u8) -> *mut u8 {
    unsafe {
        let mut next = text;
        while *next != 0 {
            *next = (*next).to_ascii_lowercase();
            next = next.add(1);
        }
    }
    text
}

/// `_strupr`.
pub unsafe extern "win64" fn strupr(text: *mut u8) -> *mut u8 {
    unsafe {
        let mut next = text;
        while *next != 0 {
            *next = (*next).to_ascii_uppercase();
            next = next.add(1);
        }
    }
    text
}

pub extern "win64" fn tolower(letter: i32) -> i32 {
    u8::try_from(letter).map_or(letter, |c| c.to_ascii_lowercase() as i32)
}

pub extern "win64" fn toupper(letter: i32) -> i32 {
    u8::try_from(letter).map_or(letter, |c| c.to_ascii_uppercase() as i32)
}

pub extern "win64" fn towlower(letter: u16) -> u16 {
    downcase_char(letter)
}

pub extern "win64" fn towupper(letter: u16) -> u16 {
    upcase_char(letter)
}

fn is(letter: i32, check: impl Fn(&u8) -> bool) -> i32 {
    u8::try_from(letter).is_ok_and(|c| check(&c)) as i32
}

pub extern "win64" fn isdigit(letter: i32) -> i32 {
    is(letter, u8::is_ascii_digit)
}

pub extern "win64" fn isxdigit(letter: i32) -> i32 {
    is(letter, u8::is_ascii_hexdigit)
}

pub extern "win64" fn isspace(letter: i32) -> i32 {
    is(letter, |c| matches!(c, b' ' | 9..=13))
}

pub extern "win64" fn isalpha(letter: i32) -> i32 {
    is(letter, u8::is_ascii_alphabetic)
}

pub extern "win64" fn isalnum(letter: i32) -> i32 {
    is(letter, u8::is_ascii_alphanumeric)
}

pub extern "win64" fn isupper(letter: i32) -> i32 {
    is(letter, u8::is_ascii_uppercase)
}

pub extern "win64" fn islower(letter: i32) -> i32 {
    is(letter, u8::is_ascii_lowercase)
}

pub extern "win64" fn isprint(letter: i32) -> i32 {
    is(letter, |c| matches!(c, 32..=126))
}

pub unsafe extern "win64" fn atoi(text: *const u8) -> i32 {
    unsafe {
        let bytes = core::slice::from_raw_parts(text, narrow_length(text));
        let start = bytes.iter().position(|&c| isspace(c as i32) == 0);
        let bytes = &bytes[start.unwrap_or(bytes.len())..];
        let (sign, digits) = match bytes {
            [b'-', rest @ ..] => (-1, rest),
            [b'+', rest @ ..] => (1, rest),
            all => (1, all),
        };
        let digits = digits.iter().take_while(|c| c.is_ascii_digit());
        let value = digits.fold(0i32, |value, &c| {
            value.wrapping_mul(10).wrapping_add((c - b'0') as i32)
        });
        value.wrapping_mul(sign)
    }
}

// Formats.

unsafe fn narrow_format(text: *const u8, arguments: *const u64) -> Vec<u8> {
    unsafe {
        let bytes = core::slice::from_raw_parts(text, narrow_length(text));
        let wide: Vec<u16> = bytes.iter().map(|&byte| byte as u16).collect();
        let whole = format(&wide, arguments, false);
        // The narrow ones have come through as they were.
        whole
            .iter()
            .map(|&unit| u8::try_from(unit).unwrap_or(b'?'))
            .collect()
    }
}

/// How `_vsnprintf` leaves it: without a null if it does not fit, and -1 if there was more.
unsafe fn leave<T: Unit>(target: *mut T, count: usize, whole: &[T]) -> i32 {
    unsafe {
        if target.is_null() {
            return whole.len() as i32;
        }
        let fits = whole.len().min(count);
        target.copy_from_nonoverlapping(whole.as_ptr(), fits);
        if fits < count {
            *target.add(fits) = T::NULL;
        }
        match whole.len() > count {
            true => -1,
            false => whole.len() as i32,
        }
    }
}

pub unsafe extern "win64" fn vsnprintf(
    target: *mut u8,
    count: usize,
    text: *const u8,
    arguments: *const u64,
) -> i32 {
    unsafe { leave(target, count, &narrow_format(text, arguments)) }
}

pub unsafe extern "win64" fn vsnwprintf(
    target: *mut u16,
    count: usize,
    text: *const u16,
    arguments: *const u64,
) -> i32 {
    unsafe { leave(target, count, &format(wide_units(text), arguments, true)) }
}

pub unsafe extern "win64" fn vsprintf(
    target: *mut u8,
    text: *const u8,
    arguments: *const u64,
) -> i32 {
    unsafe { vsnprintf(target, usize::MAX, text, arguments) }
}

unsafe extern "win64" fn vswprintf(
    target: *mut u16,
    text: *const u16,
    arguments: *const u64,
) -> i32 {
    unsafe { vsnwprintf(target, usize::MAX, text, arguments) }
}

unsafe fn leave_safe<T: Unit>(target: *mut T, size: usize, whole: &[T]) -> i32 {
    unsafe {
        if target.is_null() || size == 0 {
            return -1;
        }
        if whole.len() >= size {
            *target = T::NULL;
            return -1;
        }
        leave(target, size, whole)
    }
}

unsafe extern "win64" fn vsprintf_s(
    target: *mut u8,
    size: usize,
    text: *const u8,
    arguments: *const u64,
) -> i32 {
    unsafe { leave_safe(target, size, &narrow_format(text, arguments)) }
}

/// With all the bits on in `count`, as much as fits is wanted.
pub unsafe extern "win64" fn vsnprintf_s(
    target: *mut u8,
    size: usize,
    count: usize,
    text: *const u8,
    arguments: *const u64,
) -> i32 {
    const WHAT_FITS: usize = usize::MAX;
    unsafe {
        let whole = narrow_format(text, arguments);
        let wanted = match count {
            WHAT_FITS => size.saturating_sub(1),
            count => count,
        };
        if whole.len() <= wanted {
            return leave_safe(target, size, &whole);
        }
        leave_safe(target, size, &whole[..wanted]);
        -1
    }
}

unsafe extern "win64" fn vswprintf_s(
    target: *mut u16,
    size: usize,
    text: *const u16,
    arguments: *const u64,
) -> i32 {
    unsafe { leave_safe(target, size, &format(wide_units(text), arguments, true)) }
}

unsafe extern "win64" fn vprint(text: *const u8, arguments: *const u64) -> Status {
    unsafe { say(text, arguments) };
    Status::SUCCESS
}

unsafe extern "win64" fn vprint_ex(
    _component: u32,
    _level: u32,
    text: *const u8,
    arguments: *const u64,
) -> Status {
    unsafe { vprint(text, arguments) }
}

pub unsafe extern "win64" fn vprint_public(
    component: u32,
    level: u32,
    text: *const u8,
    arguments: *const u64,
) -> Status {
    unsafe { vprint_ex(component, level, text, arguments) }
}

pub unsafe extern "win64" fn vprint_with_prefix(
    prefix: *const u8,
    _component: u32,
    _level: u32,
    text: *const u8,
    arguments: *const u64,
) -> Status {
    unsafe {
        let bytes = core::slice::from_raw_parts(prefix, narrow_length(prefix));
        crate::serial::write_str(&String::from_utf8_lossy(bytes));
        vprint(text, arguments)
    }
}

/// What the drivers print goes to the serial port, where a debugger would listen.
unsafe fn say(text: *const u8, arguments: *const u64) {
    let whole = unsafe { narrow_format(text, arguments) };
    crate::serial::write_str(&String::from_utf8_lossy(&whole));
}

/// Functions with any number of arguments: the first four go to their place in the stack, next to
/// the others, and the function that is given their address does the rest.
macro_rules! variadic {
    ($($name:ident = $inner:ident after $count:literal;)*) => { $(
        #[unsafe(naked)]
        pub unsafe extern "win64" fn $name() {
            naked_asm!(
                "mov [rsp + 8], rcx",
                "mov [rsp + 16], rdx",
                "mov [rsp + 24], r8",
                "mov [rsp + 32], r9",
                "lea rax, [rsp + 8 + 8 * {count}]",
                "sub rsp, 40",
                ".if {count} == 1",
                "mov rdx, rax",
                ".elseif {count} == 2",
                "mov r8, rax",
                ".else",
                "mov r9, rax",
                ".endif",
                "call {inner}",
                "add rsp, 40",
                "ret",
                count = const $count,
                inner = sym $inner,
            )
        }
    )* };
}

variadic! {
    print = vprint after 1;
    print_ex = vprint_ex after 3;
    sprintf = vsprintf after 2;
    swprintf = vswprintf after 2;
    snprintf = vsnprintf after 3;
    snwprintf = vsnwprintf after 3;
    sprintf_s = vsprintf_s after 3;
    swprintf_s = vswprintf_s after 3;
}

// Between the texts of one byte, which here are always UTF-8, and those of two. The sizes are in bytes,
// and nothing ends in a null.

/// The start of a text that fits in that, without leaving half a letter.
fn fitting(text: &str, size: usize) -> &[u8] {
    let end = (0..=size.min(text.len()))
        .rev()
        .find(|&end| text.is_char_boundary(end));
    &text.as_bytes()[..end.unwrap_or(0)]
}

unsafe fn put_bytes(target: *mut u8, written: *mut u32, bytes: &[u8]) {
    unsafe {
        target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        if !written.is_null() {
            *written = bytes.len() as u32;
        }
    }
}

/// `RtlUnicodeToMultiByteN`: what does not fit is left out.
pub unsafe extern "win64" fn unicode_to_multi_byte(
    target: *mut u8,
    size: u32,
    written: *mut u32,
    source: *const u16,
    length: u32,
) -> Status {
    unsafe {
        let text =
            String::from_utf16_lossy(core::slice::from_raw_parts(source, length as usize / 2));
        put_bytes(target, written, fitting(&text, size as usize));
    }
    Status::SUCCESS
}

/// `RtlMultiByteToUnicodeN`.
pub unsafe extern "win64" fn multi_byte_to_unicode(
    target: *mut u16,
    size: u32,
    written: *mut u32,
    source: *const u8,
    length: u32,
) -> Status {
    unsafe {
        let bytes = core::slice::from_raw_parts(source, length as usize);
        let wide: Vec<u16> = String::from_utf8_lossy(bytes).encode_utf16().collect();
        let count = wide.len().min(size as usize / 2);
        target.copy_from_nonoverlapping(wide.as_ptr(), count);
        if !written.is_null() {
            *written = count as u32 * 2;
        }
    }
    Status::SUCCESS
}

/// What is not a letter is changed, and it is said.
fn converted(is_whole: bool) -> Status {
    if is_whole {
        Status::SUCCESS
    } else {
        Status::SOME_NOT_MAPPED
    }
}

/// `RtlUTF8ToUnicodeN`. Without a place to put it, it says how much is needed.
pub unsafe extern "win64" fn utf8_to_unicode(
    target: *mut u16,
    size: u32,
    written: *mut u32,
    source: *const u8,
    length: u32,
) -> Status {
    if source.is_null() || target.is_null() && written.is_null() {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        let bytes = core::slice::from_raw_parts(source, length as usize);
        let wide: Vec<u16> = String::from_utf8_lossy(bytes).encode_utf16().collect();
        let status = converted(core::str::from_utf8(bytes).is_ok());
        let fits = target.is_null() || wide.len() * 2 <= size as usize;
        let count = match fits {
            true => wide.len(),
            false => size as usize / 2,
        };
        if !target.is_null() {
            target.copy_from_nonoverlapping(wide.as_ptr(), count);
        }
        if !written.is_null() {
            *written = count as u32 * 2;
        }
        if fits {
            status
        } else {
            Status::BUFFER_TOO_SMALL
        }
    }
}

/// `RtlUnicodeToUTF8N`.
pub unsafe extern "win64" fn unicode_to_utf8(
    target: *mut u8,
    size: u32,
    written: *mut u32,
    source: *const u16,
    length: u32,
) -> Status {
    if source.is_null() || target.is_null() && written.is_null() {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        let wide = core::slice::from_raw_parts(source, length as usize / 2);
        let text = String::from_utf16_lossy(wide);
        let status = converted(String::from_utf16(wide).is_ok());
        if target.is_null() {
            *written = text.len() as u32;
            return status;
        }
        put_bytes(target, written, fitting(&text, size as usize));
        if text.len() <= size as usize {
            status
        } else {
            Status::BUFFER_TOO_SMALL
        }
    }
}

/// `RtlAnsiCharToUnicodeChar`: the next letter, going over its bytes.
pub unsafe extern "win64" fn next_char(place: *mut *const u8) -> u16 {
    unsafe {
        let start = *place;
        let length = match *start {
            0..0xC0 => 1,
            0xC0..0xE0 => 2,
            0xE0..0xF0 => 3,
            _ => 4,
        };
        // It does not go past the end of the text.
        let length = (1..length)
            .find(|&at| *start.add(at) & 0xC0 != 0x80)
            .unwrap_or(length);
        *place = start.add(length);
        let bytes = core::slice::from_raw_parts(start, length);
        let letter = core::str::from_utf8(bytes)
            .ok()
            .and_then(|text| text.chars().next());
        letter.map_or(0xFFFD, |letter| letter.encode_utf16(&mut [0; 2])[0])
    }
}
