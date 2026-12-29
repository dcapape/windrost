//! `std::codecvt`: from the bytes of a file to the characters of the program and back. There is
//! one that converts nothing, that of the encoding of the locale, and those of UTF-8 to UTF-16 and
//! UTF-32.
//!
//! The last two are adapted from `<xlocale>` of Microsoft's standard library.

use crate::call_virtual;
use crate::convert::*;
use crate::crt::{State, between};
use crate::kind::{Address, Kind, Wide};
use crate::locale::{Class, Facet, Locale, category, facet_delete};
use crate::locinfo::Info;
use crate::throw::allocate;
use core::marker::PhantomData;
use core::ptr;

/// What the functions return.
pub mod result {
    pub const OK: i32 = 0;
    pub const PARTIAL: i32 = 1;
    pub const ERROR: i32 = 2;
    /// There is nothing to convert.
    pub const NOTHING: i32 = 3;
}
use result::*;

/// The `char` one is only a facet; the `wchar_t` ones go on with a `Conversion`.
#[repr(C)]
pub struct Codecvt<K: Kind> {
    pub table: *const usize,
    _references: u64,
    _kind: PhantomData<K>,
}

mod slot {
    pub const ALWAYS_NOCONV: usize = 3;
    pub const MAX_LENGTH: usize = 4;
    pub const ENCODING: usize = 5;
    pub const IN: usize = 6;
    pub const OUT: usize = 7;
    pub const UNSHIFT: usize = 8;
    pub const LENGTH: usize = 9;
}

type Bytes = *const u8;

impl<K: Kind> Class for Codecvt<K> {
    const CATEGORY: i32 = 2;
    fn id() -> Address {
        K::tables().id_codecvt
    }
    fn saved() -> Address {
        K::tables().sv_codecvt
    }
    unsafe fn new(info: *mut Info) -> *mut Facet {
        let conversion = if K::WIDE { size_of::<Conversion>() } else { 0 };
        let this = allocate(size_of::<Self>() + conversion).cast::<Self>();
        ctor(this, info, 0).cast()
    }
}

impl<K: Kind> Codecvt<K> {
    unsafe fn conversion(this: *const Self) -> *mut Conversion {
        this.add(1).cast_mut().cast()
    }

    pub unsafe fn always_noconv(this: *mut Self) -> bool {
        call_virtual!(this, slot::ALWAYS_NOCONV, fn() -> bool,)
    }
}

// --- The base ---

//= codecvt_base::ctor(u64)
pub unsafe extern "C" fn base(this: *mut Facet, references: usize) -> *mut Facet {
    unsafe extern "C" {
        static vt_codecvt_base: usize;
    }
    this.write(Facet::new(&raw const vt_codecvt_base, references));
    this
}
//= codecvt_base::default ctor closure()
pub unsafe extern "C" fn base_default(this: *mut Facet) {
    base(this, 0);
}
//= codecvt_base::dtor() | codecvt<char,narrow,mbstate>::dtor()
//= codecvt<char16,char,mbstate>::dtor() | codecvt<char32,char,mbstate>::dtor()
//= codecvt<char,narrow,mbstate>::_Init(const _Locinfo&)
//= codecvt<char16,char,mbstate>::_Init(const _Locinfo&)
//= codecvt<char32,char,mbstate>::_Init(const _Locinfo&)
pub extern "C" fn base_end(_this: *mut Facet) {}

//= codecvt_base::always_noconv()
pub unsafe extern "C" fn always_noconv(this: *mut Codecvt<Wide>) -> bool {
    Codecvt::always_noconv(this)
}
//= codecvt_base::max_length()
pub unsafe extern "C" fn max_length(this: *mut Codecvt<Wide>) -> i32 {
    call_virtual!(this, slot::MAX_LENGTH, fn() -> i32,)
}
//= codecvt_base::encoding()
pub unsafe extern "C" fn encoding(this: *mut Codecvt<Wide>) -> i32 {
    call_virtual!(this, slot::ENCODING, fn() -> i32,)
}
//= codecvt_base::do_always_noconv() | codecvt<char16,char,mbstate>::do_always_noconv()
//= codecvt<char32,char,mbstate>::do_always_noconv()
pub extern "C" fn base_always_noconv(_this: *const Facet) -> bool {
    false
}
//= codecvt_base::do_max_length() | codecvt_base::do_encoding()
pub extern "C" fn base_one(_this: *const Facet) -> i32 {
    1
}

// --- What the programs call, the same in all of them ---

//= codecvt<char,narrow,mbstate>::in(mbstate&,const char*,const char*,const char*&,char*,char*,char*&)
//= codecvt<char16,char,mbstate>::in(mbstate&,const char*,const char*,const char*&,char16*,char16*,char16*&)
//= codecvt<char32,char,mbstate>::in(mbstate&,const char*,const char*,const char*&,char32*,char32*,char32*&)
//= codecvt<E,char,mbstate>::in(mbstate&,const char*,const char*,const char*&,E*,E*,E*&)
pub unsafe extern "C" fn convert_in(
    this: *mut Codecvt<Wide>,
    state: *mut State,
    first: Bytes,
    last: Bytes,
    next: *mut Bytes,
    to: *mut u8,
    to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    type F = *mut u8;
    call_virtual!(
        this,
        slot::IN,
        fn(*mut State, Bytes, Bytes, *mut Bytes, F, F, *mut F) -> i32,
        state,
        first,
        last,
        next,
        to,
        to_last,
        to_next
    )
}

//= codecvt<char,narrow,mbstate>::out(mbstate&,const char*,const char*,const char*&,char*,char*,char*&)
//= codecvt<char16,char,mbstate>::out(mbstate&,const char16*,const char16*,const char16*&,char*,char*,char*&)
//= codecvt<char32,char,mbstate>::out(mbstate&,const char32*,const char32*,const char32*&,char*,char*,char*&)
//= codecvt<E,char,mbstate>::out(mbstate&,const E*,const E*,const E*&,char*,char*,char*&)
pub unsafe extern "C" fn convert_out(
    this: *mut Codecvt<Wide>,
    state: *mut State,
    first: Bytes,
    last: Bytes,
    next: *mut Bytes,
    to: *mut u8,
    to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    type F = *mut u8;
    call_virtual!(
        this,
        slot::OUT,
        fn(*mut State, Bytes, Bytes, *mut Bytes, F, F, *mut F) -> i32,
        state,
        first,
        last,
        next,
        to,
        to_last,
        to_next
    )
}

//= codecvt<char,narrow,mbstate>::unshift(mbstate&,char*,char*,char*&)
//= codecvt<char16,char,mbstate>::unshift(mbstate&,char*,char*,char*&)
//= codecvt<char32,char,mbstate>::unshift(mbstate&,char*,char*,char*&)
//= codecvt<E,char,mbstate>::unshift(mbstate&,char*,char*,char*&)
pub unsafe extern "C" fn unshift(
    this: *mut Codecvt<Wide>,
    state: *mut State,
    to: *mut u8,
    to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    type F = *mut u8;
    let slot = slot::UNSHIFT;
    call_virtual!(
        this,
        slot,
        fn(*mut State, F, F, *mut F) -> i32,
        state,
        to,
        to_last,
        to_next
    )
}

//= codecvt<char,narrow,mbstate>::length(mbstate&,const char*,const char*,u64)
//= codecvt<char16,char,mbstate>::length(mbstate&,const char*,const char*,u64)
//= codecvt<char32,char,mbstate>::length(mbstate&,const char*,const char*,u64)
//= codecvt<E,char,mbstate>::length(mbstate&,const char*,const char*,u64)
pub unsafe extern "C" fn length(
    this: *mut Codecvt<Wide>,
    state: *mut State,
    first: Bytes,
    last: Bytes,
    count: usize,
) -> i32 {
    let slot = slot::LENGTH;
    call_virtual!(
        this,
        slot,
        fn(*mut State, Bytes, Bytes, usize) -> i32,
        state,
        first,
        last,
        count
    )
}

// --- Of `char` and of `wchar_t` ---

//= codecvt<E,char,mbstate>::ctor(const _Locinfo&,u64) | codecvt<char,narrow,mbstate>::ctor(const _Locinfo&,u64)
pub unsafe extern "C" fn ctor<K: Kind>(
    this: *mut Codecvt<K>,
    info: *mut Info,
    references: usize,
) -> *mut Codecvt<K> {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_codecvt.table(), references));
    init(this, info);
    this
}

//= codecvt<E,char,mbstate>::ctor(u64) | codecvt<char,narrow,mbstate>::ctor(u64)
pub unsafe extern "C" fn ctor_classic<K: Kind>(
    this: *mut Codecvt<K>,
    references: usize,
) -> *mut Codecvt<K> {
    Info::with(c"C".as_ptr().cast(), |info| {
        ctor(this, info, references);
    });
    this
}

//= codecvt<E,char,mbstate>::default ctor closure() | codecvt<char,narrow,mbstate>::default ctor closure()
pub unsafe extern "C" fn ctor_default<K: Kind>(this: *mut Codecvt<K>) {
    ctor_classic(this, 0);
}

//= codecvt<E,char,mbstate>::_Init(const _Locinfo&)
pub unsafe extern "C" fn init<K: Kind>(this: *mut Codecvt<K>, _info: *mut Info) {
    if K::WIDE {
        Codecvt::conversion(this).write(_Getcvt());
    }
}

//= codecvt<E,char,mbstate>::dtor()
pub extern "C" fn dtor<K: Kind>(_this: *mut Codecvt<K>) {}

//= @codecvt<E>::delete
pub unsafe extern "C" fn delete<K: Kind>(this: *mut Codecvt<K>, flags: u32) -> *mut Facet {
    facet_delete(this.cast(), flags)
}

//= static u64 codecvt<E,char,mbstate>::_Getcat(const locale::facet**,const locale*)
//= static u64 codecvt<char,narrow,mbstate>::_Getcat(const locale::facet**,const locale*)
pub unsafe extern "C" fn getcat<K: Kind>(to: *mut *const Facet, locale: *const Locale) -> usize {
    category::<Codecvt<K>>(to, locale)
}

//= codecvt<char,narrow,mbstate>::do_always_noconv()
pub extern "C" fn do_always_noconv(_this: *const Facet) -> bool {
    true
}

//= codecvt<char,narrow,mbstate>::do_in(mbstate&,const char*,const char*,const char*&,char*,char*,char*&)
//= codecvt<char,narrow,mbstate>::do_out(mbstate&,const char*,const char*,const char*&,char*,char*,char*&)
pub unsafe extern "C" fn nothing(
    _this: *const Facet,
    _state: *mut State,
    first: Bytes,
    _last: Bytes,
    next: *mut Bytes,
    to: *mut u8,
    _to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    *next = first;
    *to_next = to;
    NOTHING
}

//= codecvt<char,narrow,mbstate>::do_unshift(mbstate&,char*,char*,char*&)
//= codecvt<char32,char,mbstate>::do_unshift(mbstate&,char*,char*,char*&)
pub unsafe extern "C" fn nothing_unshift(
    _this: *const Facet,
    _state: *mut State,
    to: *mut u8,
    _to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    *to_next = to;
    NOTHING
}

//= codecvt<char,narrow,mbstate>::do_length(mbstate&,const char*,const char*,u64)
pub unsafe extern "C" fn nothing_length(
    _this: *const Facet,
    _state: *mut State,
    first: Bytes,
    last: Bytes,
    count: usize,
) -> i32 {
    between(first, last).len().min(i32::MAX as usize).min(count) as i32
}

//= codecvt<E,char,mbstate>::do_always_noconv()
pub extern "C" fn wide_always_noconv<K: Kind>(_this: *const Codecvt<K>) -> bool {
    false
}
//= codecvt<E,char,mbstate>::do_max_length()
pub unsafe extern "C" fn wide_max_length<K: Kind>(this: *const Codecvt<K>) -> i32 {
    (*Codecvt::conversion(this)).max_bytes as i32
}
//= codecvt<E,char,mbstate>::do_encoding()
pub unsafe extern "C" fn wide_encoding<K: Kind>(this: *const Codecvt<K>) -> i32 {
    (wide_max_length(this) == 1) as i32
}

//= codecvt<E,char,mbstate>::do_in(mbstate&,const char*,const char*,const char*&,E*,E*,E*&)
pub unsafe extern "C" fn wide_in<K: Kind>(
    this: *const Codecvt<K>,
    _state: *mut State,
    first: Bytes,
    last: Bytes,
    next: *mut Bytes,
    to: *mut u16,
    to_last: *mut u16,
    to_next: *mut *mut u16,
) -> i32 {
    let mut state = State::default();
    *next = first;
    *to_next = to;
    while *next != last {
        if *to_next == to_last {
            return PARTIAL;
        }
        let left = last.offset_from(*next) as usize;
        match _Mbrtowc(*to_next, *next, left, &mut state, Codecvt::conversion(this)) {
            -2 => return PARTIAL,
            -1 => return ERROR,
            // The zero is also a character.
            bytes => *next = (*next).add(bytes.max(1) as usize),
        }
        *to_next = (*to_next).add(1);
    }
    OK
}

//= codecvt<E,char,mbstate>::do_out(mbstate&,const E*,const E*,const E*&,char*,char*,char*&)
pub unsafe extern "C" fn wide_out<K: Kind>(
    this: *const Codecvt<K>,
    state: *mut State,
    first: *const u16,
    last: *const u16,
    next: *mut *const u16,
    to: *mut u8,
    to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    *next = first;
    *to_next = to;
    while *next != last && *to_next != to_last {
        let mut bytes = [0; 5];
        let conversion = Codecvt::conversion(this);
        let count = _Wcrtomb(bytes.as_mut_ptr(), **next, state, conversion);
        if count < 0 {
            return ERROR;
        }
        if to_last.offset_from(*to_next) < count as isize {
            break;
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), *to_next, count as usize);
        *next = (*next).add(1);
        *to_next = (*to_next).add(count as usize);
    }
    if *next == last { OK } else { PARTIAL }
}

//= codecvt<E,char,mbstate>::do_unshift(mbstate&,char*,char*,char*&)
pub unsafe extern "C" fn wide_unshift<K: Kind>(
    this: *const Codecvt<K>,
    state: *mut State,
    to: *mut u8,
    to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    *to_next = to;
    let mut bytes = [0; 5];
    // What there is besides the zero itself.
    let count = _Wcrtomb(bytes.as_mut_ptr(), 0, state, Codecvt::conversion(this)) - 1;
    if count < 0 {
        return ERROR;
    }
    if to_last.addr().wrapping_sub(to.addr()) < count as usize {
        return PARTIAL;
    }
    ptr::copy_nonoverlapping(bytes.as_ptr(), to, count as usize);
    *to_next = to.add(count as usize);
    OK
}

//= codecvt<E,char,mbstate>::do_length(mbstate&,const char*,const char*,u64)
pub unsafe extern "C" fn wide_length<K: Kind>(
    this: *const Codecvt<K>,
    state: *mut State,
    first: Bytes,
    last: Bytes,
    count: usize,
) -> i32 {
    let bytes = between(first, last);
    let (mut at, mut count) = (0, count);
    while count > 0 && at < bytes.len() {
        let mut elem = 0;
        let left = bytes.len() - at;
        let conversion = Codecvt::conversion(this);
        match _Mbrtowc(&mut elem, &bytes[at], left, state, conversion) {
            ..0 => break,
            taken => at += taken.max(1) as usize,
        }
        count -= 1;
    }
    at.min(i32::MAX as usize) as i32
}

// --- UTF-8 to UTF-16 and to UTF-32 ---

const CONSUME_HEADER: i32 = 4;
const GENERATE_HEADER: i32 = 2;
const HEADER: u32 = 0xFEFF;
const LAST_CODE: u32 = 0x10_FFFF;

/// `codecvt<char16_t>` and `codecvt<char32_t>`.
#[repr(C)]
pub struct Unicode {
    base: Facet,
    last_code: u32,
    mode: i32,
}

unsafe extern "C" {
    static vt_codecvt_16: usize;
    static vt_codecvt_32: usize;
    static mut id_codecvt_16: u8;
    static mut id_codecvt_32: u8;
    static mut sv_codecvt_16: u8;
    static mut sv_codecvt_32: u8;
}

unsafe fn unicode(
    this: *mut Unicode,
    table: *const usize,
    last_code: u32,
    mode: i32,
    references: usize,
) -> *mut Unicode {
    this.write(Unicode {
        base: Facet::new(table, references),
        last_code,
        mode,
    });
    this
}

//= codecvt<char16,char,mbstate>::ctor(const _Locinfo&,ulong,_Codecvt_mode,u64)
pub unsafe extern "C" fn utf16_with(
    this: *mut Unicode,
    _info: *mut Info,
    last_code: u32,
    mode: i32,
    references: usize,
) -> *mut Unicode {
    unicode(this, &raw const vt_codecvt_16, last_code, mode, references)
}
//= codecvt<char16,char,mbstate>::ctor(u64)
pub unsafe extern "C" fn utf16(this: *mut Unicode, references: usize) -> *mut Unicode {
    utf16_with(this, ptr::null_mut(), LAST_CODE, CONSUME_HEADER, references)
}
//= codecvt<char16,char,mbstate>::ctor(const _Locinfo&,u64)
pub unsafe extern "C" fn utf16_info(
    this: *mut Unicode,
    _info: *mut Info,
    references: usize,
) -> *mut Unicode {
    utf16(this, references)
}
//= codecvt<char16,char,mbstate>::default ctor closure()
pub unsafe extern "C" fn utf16_default(this: *mut Unicode) {
    utf16(this, 0);
}

//= codecvt<char32,char,mbstate>::ctor(const _Locinfo&,ulong,_Codecvt_mode,u64)
pub unsafe extern "C" fn utf32_with(
    this: *mut Unicode,
    _info: *mut Info,
    last_code: u32,
    mode: i32,
    references: usize,
) -> *mut Unicode {
    unicode(this, &raw const vt_codecvt_32, last_code, mode, references)
}
//= codecvt<char32,char,mbstate>::ctor(u64)
pub unsafe extern "C" fn utf32(this: *mut Unicode, references: usize) -> *mut Unicode {
    utf32_with(this, ptr::null_mut(), u32::MAX, CONSUME_HEADER, references)
}
//= codecvt<char32,char,mbstate>::ctor(const _Locinfo&,u64)
pub unsafe extern "C" fn utf32_info(
    this: *mut Unicode,
    _info: *mut Info,
    references: usize,
) -> *mut Unicode {
    utf32(this, references)
}
//= codecvt<char32,char,mbstate>::default ctor closure()
pub unsafe extern "C" fn utf32_default(this: *mut Unicode) {
    utf32(this, 0);
}

struct Utf16;
struct Utf32;

impl Class for Utf16 {
    const CATEGORY: i32 = 2;
    fn id() -> Address {
        Address(&raw mut id_codecvt_16)
    }
    fn saved() -> Address {
        Address(&raw mut sv_codecvt_16)
    }
    unsafe fn new(info: *mut Info) -> *mut Facet {
        utf16_info(allocate(size_of::<Unicode>()).cast(), info, 0).cast()
    }
}

impl Class for Utf32 {
    const CATEGORY: i32 = 2;
    fn id() -> Address {
        Address(&raw mut id_codecvt_32)
    }
    fn saved() -> Address {
        Address(&raw mut sv_codecvt_32)
    }
    unsafe fn new(info: *mut Info) -> *mut Facet {
        utf32_info(allocate(size_of::<Unicode>()).cast(), info, 0).cast()
    }
}

//= static u64 codecvt<char16,char,mbstate>::_Getcat(const locale::facet**,const locale*)
pub unsafe extern "C" fn utf16_getcat(to: *mut *const Facet, locale: *const Locale) -> usize {
    category::<Utf16>(to, locale)
}
//= static u64 codecvt<char32,char,mbstate>::_Getcat(const locale::facet**,const locale*)
pub unsafe extern "C" fn utf32_getcat(to: *mut *const Facet, locale: *const Locale) -> usize {
    category::<Utf32>(to, locale)
}

//= codecvt<char16,char,mbstate>::do_max_length()
pub unsafe extern "C" fn utf16_max_length(this: *const Unicode) -> i32 {
    match (*this).mode {
        mode if mode & CONSUME_HEADER != 0 => 9,
        mode if mode & GENERATE_HEADER != 0 => 7,
        _ => 6,
    }
}
//= codecvt<char16,char,mbstate>::do_encoding()
pub extern "C" fn utf16_encoding(_this: *const Unicode) -> i32 {
    0
}
//= codecvt<char32,char,mbstate>::do_max_length()
pub unsafe extern "C" fn utf32_max_length(this: *const Unicode) -> i32 {
    if (*this).mode & (CONSUME_HEADER | GENERATE_HEADER) != 0 {
        9
    } else {
        6
    }
}
//= codecvt<char32,char,mbstate>::do_encoding()
pub unsafe extern "C" fn utf32_encoding(this: *const Unicode) -> i32 {
    -(((*this).mode & (CONSUME_HEADER | GENERATE_HEADER) != 0) as i32)
}

fn is_continuation(byte: u8) -> bool {
    byte & 0xC0 == 0x80
}

/// What the first byte of a sequence carries, and how many follow.
fn first_byte(byte: u8) -> Option<(u32, isize)> {
    let byte = byte as u32;
    Some(match byte {
        0..0x80 => (byte, 0),
        0x80..0xC0 => return None,
        0xC0..0xE0 => (byte & 0x1F, 1),
        0xE0..0xF0 => (byte & 0xF, 2),
        0xF0..0xF8 => (byte & 7, 3),
        0xF8..0xFC => (byte & 3, 4),
        _ => (byte & 3, 5),
    })
}

/// The state is the second half of a character that takes two, or whether it has started.
/// The next byte, if it is one of those that go on with a character.
unsafe fn take_rest(next: *mut *const u8) -> Option<u32> {
    let byte = **next;
    if is_continuation(byte) {
        *next = (*next).add(1);
    }
    is_continuation(byte).then_some((byte & 0x3F) as u32)
}

//= codecvt<char16,char,mbstate>::do_in(mbstate&,const char*,const char*,const char*&,char16*,char16*,char16*&)
pub unsafe extern "C" fn utf16_in(
    this: *const Unicode,
    state: *mut u16,
    mut first: Bytes,
    last: Bytes,
    next: *mut Bytes,
    to: *mut u16,
    to_last: *mut u16,
    to_next: *mut *mut u16,
) -> i32 {
    *next = first;
    *to_next = to;
    let put = |elem: u16| {
        **to_next = elem;
        *to_next = (*to_next).add(1);
    };
    while *next != last && *to_next != to_last {
        if *state > 1 {
            let Some(rest) = take_rest(next) else {
                return ERROR;
            };
            put(*state | rest as u16);
            *state = 1;
            continue;
        }
        let Some((mut code, extra)) = first_byte(**next) else {
            *next = (*next).add(1);
            return ERROR;
        };
        // The last byte of the long ones is left for the second half.
        let left_over = (extra >= 3) as isize;
        first = *next;
        if extra > 0 && last.offset_from(*next) < extra + 1 - left_over {
            break;
        }
        *next = (*next).add(1);
        for _ in left_over..extra {
            let Some(rest) = take_rest(next) else {
                return ERROR;
            };
            code = code << 6 | rest;
        }
        if left_over > 0 {
            code <<= 6;
        }
        if code > (*this).last_code.min(LAST_CODE) {
            return ERROR;
        }
        if code > 0xFFFF {
            put((0xD800 | ((code >> 10) - 0x40)) as u16);
            *state = (0xDC00 | code & 0x3FF) as u16;
            continue;
        }
        if left_over > 0 {
            if *next == last {
                *next = first;
                break;
            }
            let Some(rest) = take_rest(next) else {
                *next = (*next).add(1);
                return ERROR;
            };
            code |= rest;
        }
        if *state == 0 {
            *state = 1;
            if (*this).mode & CONSUME_HEADER != 0 && code == HEADER {
                let rest = utf16_in(this, state, *next, last, next, to, to_last, to_next);
                if rest == PARTIAL {
                    *state = 0;
                    *next = first;
                }
                return rest;
            }
        }
        put(code as u16);
    }
    if first == *next { PARTIAL } else { OK }
}

/// Leaves the header that says that what follows is UTF-8.
unsafe fn put_header(to_next: *mut *mut u8) {
    const BYTES: [u8; 3] = [0xEF, 0xBB, 0xBF];
    ptr::copy_nonoverlapping(BYTES.as_ptr(), *to_next, BYTES.len());
    *to_next = (*to_next).add(BYTES.len());
}

//= codecvt<char16,char,mbstate>::do_out(mbstate&,const char16*,const char16*,const char16*&,char*,char*,char*&)
pub unsafe extern "C" fn utf16_out(
    this: *const Unicode,
    state: *mut u16,
    first: *const u16,
    last: *const u16,
    next: *mut *const u16,
    to: *mut u8,
    to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    *next = first;
    *to_next = to;
    while *next != last && *to_next != to_last {
        let elem = **next as u32;
        let mut is_half = false;
        let code = if *state > 1 {
            if !(0xDC00..0xE000).contains(&elem) {
                return ERROR;
            }
            (*state as u32) << 10 | (elem - 0xDC00)
        } else if (0xD800..0xDC00).contains(&elem) {
            // Of the first half only the first byte is known.
            is_half = true;
            (elem - 0xD800 + 0x40) << 10
        } else {
            elem
        };
        let (byte, mut extra) = match code {
            0..0x80 => (code, 0),
            0x80..0x800 => (0xC0 | code >> 6, 1),
            0x800..0x1_0000 => (0xE0 | code >> 12, 2),
            _ => (0xF0 | code >> 18, 3),
        };
        let mut count = match extra {
            3 if is_half => 1,
            3 => 3,
            _ => extra + 1,
        };
        let room = to_last.offset_from(*to_next);
        if room < count {
            break;
        }
        if *state == 0 && (*this).mode & GENERATE_HEADER != 0 {
            if room < 3 + count {
                break;
            }
            put_header(to_next);
        }
        *next = (*next).add(1);
        let put = |byte: u32| {
            **to_next = byte as u8;
            *to_next = (*to_next).add(1);
        };
        if is_half || extra < 3 {
            put(byte);
            count -= 1;
        }
        for _ in 0..count {
            extra -= 1;
            put(code >> (6 * extra) & 0x3F | 0x80);
        }
        *state = if is_half { (code >> 10) as u16 } else { 1 };
    }
    if first == *next { PARTIAL } else { OK }
}

//= codecvt<char16,char,mbstate>::do_unshift(mbstate&,char*,char*,char*&)
pub unsafe extern "C" fn utf16_unshift(
    _this: *const Unicode,
    state: *mut u16,
    to: *mut u8,
    _to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    *to_next = to;
    if *state > 1 { ERROR } else { OK }
}

//= codecvt<char32,char,mbstate>::do_in(mbstate&,const char*,const char*,const char*&,char32*,char32*,char32*&)
pub unsafe extern "C" fn utf32_in(
    this: *const Unicode,
    state: *mut u8,
    first: Bytes,
    last: Bytes,
    next: *mut Bytes,
    to: *mut u32,
    to_last: *mut u32,
    to_next: *mut *mut u32,
) -> i32 {
    *next = first;
    *to_next = to;
    while *next != last && *to_next != to_last {
        let Some((mut code, extra)) = first_byte(**next) else {
            *next = (*next).add(1);
            return ERROR;
        };
        if extra > 0 && last.offset_from(*next) < extra + 1 {
            break;
        }
        *next = (*next).add(1);
        for _ in 0..extra {
            if !is_continuation(**next) {
                return ERROR;
            }
            code = code << 6 | (**next & 0x3F) as u32;
            *next = (*next).add(1);
        }
        if *state == 0 {
            *state = 1;
            if (*this).mode & CONSUME_HEADER != 0 && code == HEADER {
                let rest = utf32_in(this, state, *next, last, next, to, to_last, to_next);
                if rest == PARTIAL {
                    *state = 0;
                    *next = first;
                }
                return rest;
            }
        }
        if code > (*this).last_code {
            return ERROR;
        }
        **to_next = code;
        *to_next = (*to_next).add(1);
    }
    if first == *next { PARTIAL } else { OK }
}

//= codecvt<char32,char,mbstate>::do_out(mbstate&,const char32*,const char32*,const char32*&,char*,char*,char*&)
pub unsafe extern "C" fn utf32_out(
    this: *const Unicode,
    state: *mut u8,
    first: *const u32,
    last: *const u32,
    next: *mut *const u32,
    to: *mut u8,
    to_last: *mut u8,
    to_next: *mut *mut u8,
) -> i32 {
    *next = first;
    *to_next = to;
    while *next != last && *to_next != to_last {
        let code = **next;
        if code > (*this).last_code {
            return ERROR;
        }
        let (byte, extra) = match code {
            0..0x80 => (code, 0),
            0x80..0x800 => (0xC0 | code >> 6, 1),
            0x800..0x1_0000 => (0xE0 | code >> 12, 2),
            0x1_0000..0x20_0000 => (0xF0 | code >> 18, 3),
            0x20_0000..0x400_0000 => (0xF8 | code >> 24, 4),
            _ => (0xFC | code >> 30 & 3, 5),
        };
        let room = to_last.offset_from(*to_next);
        if *state == 0 {
            *state = 1;
            if (*this).mode & GENERATE_HEADER != 0 {
                if room < 4 + extra {
                    return PARTIAL;
                }
                put_header(to_next);
            }
        }
        if to_last.offset_from(*to_next) < 1 + extra {
            break;
        }
        *next = (*next).add(1);
        **to_next = byte as u8;
        for (at, left) in (0..extra).rev().enumerate() {
            *(*to_next).add(at + 1) = (code >> (6 * left) & 0x3F | 0x80) as u8;
        }
        *to_next = (*to_next).add(1 + extra as usize);
    }
    if first == *next { PARTIAL } else { OK }
}

/// How many bytes make up to `count` characters, converting them one at a time.
unsafe fn unicode_length<S, E: Default>(
    this: *const Unicode,
    state: *mut S,
    first: Bytes,
    last: Bytes,
    mut count: usize,
    convert: unsafe extern "C" fn(
        *const Unicode,
        *mut S,
        Bytes,
        Bytes,
        *mut Bytes,
        *mut E,
        *mut E,
        *mut *mut E,
    ) -> i32,
) -> i32 {
    let mut at = first;
    while count > 0 && at != last {
        let (mut next, mut elem, mut to_next) = (at, E::default(), ptr::null_mut());
        let to = &raw mut elem;
        if convert(
            this,
            state,
            at,
            last,
            &mut next,
            to,
            to.add(1),
            &mut to_next,
        ) != OK
        {
            break;
        }
        count -= (to_next == to.add(1)) as usize;
        at = next;
    }
    at.offset_from(first).min(i32::MAX as isize) as i32
}

//= codecvt<char16,char,mbstate>::do_length(mbstate&,const char*,const char*,u64)
pub unsafe extern "C" fn utf16_length(
    this: *const Unicode,
    state: *mut u16,
    first: Bytes,
    last: Bytes,
    count: usize,
) -> i32 {
    unicode_length(this, state, first, last, count, utf16_in)
}

//= codecvt<char32,char,mbstate>::do_length(mbstate&,const char*,const char*,u64)
pub unsafe extern "C" fn utf32_length(
    this: *const Unicode,
    state: *mut u8,
    first: Bytes,
    last: Bytes,
    count: usize,
) -> i32 {
    unicode_length(this, state, first, last, count, utf32_in)
}
