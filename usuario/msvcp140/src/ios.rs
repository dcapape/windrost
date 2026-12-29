//! `std::ios_base` and `std::basic_ios`: what every stream has whatever it does: how things are
//! written, how it went, its locale and its buffer.
//!
//! Adapted from `<xiosbase>`, `<ios>` and `ios.cpp` of Microsoft's standard library.

use crate::crt::{_CxxThrowException, free};
use crate::ctype::Ctype;
use crate::kind::Kind;
use crate::locale::{Locale, boxed_current};
use crate::ostream::Ostream;
use crate::streambuf::{Buffer, pubimbue};
use crate::throw::{boxed, stream_failure};
use crate::{lock, seh};
use core::{mem, ptr};

/// How things are written: `fmtflags`.
pub mod flag {
    pub const SKIPWS: i32 = 1;
    pub const UNITBUF: i32 = 2;
    pub const UPPERCASE: i32 = 4;
    pub const SHOWBASE: i32 = 8;
    pub const SHOWPOINT: i32 = 0x10;
    pub const SHOWPOS: i32 = 0x20;
    pub const LEFT: i32 = 0x40;
    pub const RIGHT: i32 = 0x80;
    pub const INTERNAL: i32 = 0x100;
    pub const DEC: i32 = 0x200;
    pub const OCT: i32 = 0x400;
    pub const HEX: i32 = 0x800;
    pub const SCIENTIFIC: i32 = 0x1000;
    pub const FIXED: i32 = 0x2000;
    pub const BOOLALPHA: i32 = 0x4000;
    pub const ADJUST: i32 = LEFT | RIGHT | INTERNAL;
    pub const BASE: i32 = DEC | OCT | HEX;
    /// Both at once are the hexadecimal ones.
    pub const FLOAT: i32 = SCIENTIFIC | FIXED;
    pub const ALL: i32 = 0xFFFF;
}

/// How it went: `iostate`.
pub mod state {
    pub const EOF: i32 = 1;
    pub const FAIL: i32 = 2;
    pub const BAD: i32 = 4;
    pub const ALL: i32 = 0x17;
}

/// `std::ios_base`.
#[repr(C)]
pub struct Base {
    pub table: *const usize,
    /// Its number if it is one of the standard ones, which are destroyed only once.
    standard: usize,
    pub state: i32,
    pub exceptions: i32,
    pub flags: i32,
    pub precision: i64,
    pub width: i64,
    words: *mut Word,
    callbacks: *mut Callback,
    pub locale: *mut Locale,
}

/// What a program keeps in a stream, with `iword` and `pword`.
#[repr(C)]
pub struct Word {
    next: *mut Word,
    index: i32,
    number: i32,
    pointer: u64,
}

type Notify = extern "C" fn(event: i32, ios: *mut Base, index: i32);

struct Callback {
    next: *mut Callback,
    index: i32,
    function: Notify,
}

mod event {
    pub const ERASE: i32 = 0;
    pub const IMBUE: i32 = 1;
    pub const COPY: i32 = 2;
}

unsafe extern "C" {
    static vt_ios_base: usize;
    /// `ios_base::_Index`.
    static mut ios_index: i32;
    /// `ios_base::_Sync`.
    static mut ios_sync: bool;
}

//= ios_base::ctor()
pub unsafe extern "C" fn base(this: *mut Base) -> *mut Base {
    this.write(mem::zeroed());
    (*this).table = &raw const vt_ios_base;
    this
}

//= ios_base::_Init()
pub unsafe extern "C" fn base_init(this: *mut Base) {
    let table = (*this).table;
    this.write(Base {
        table,
        standard: 0,
        state: 0,
        exceptions: 0,
        flags: flag::SKIPWS | flag::DEC,
        precision: 6,
        width: 0,
        words: ptr::null_mut(),
        callbacks: ptr::null_mut(),
        locale: ptr::null_mut(),
    });
    (*this).locale = boxed_current();
}

//= ios_base::dtor()
pub unsafe extern "C" fn base_end(this: *mut Base) {
    (*this).table = &raw const vt_ios_base;
    base_destroy(this);
}
//= @ios_base::delete
pub unsafe extern "C" fn base_delete(this: *mut Base, flags: u32) -> *mut Base {
    base_end(this);
    if flags & 1 != 0 {
        free(this.cast());
    }
    this
}

/// There are eight, but the last one also serves for whatever comes after.
const STANDARD: usize = 8;
static mut STANDARD_STREAMS: [*mut Base; STANDARD + 2] = [ptr::null_mut(); STANDARD + 2];
static mut STANDARD_COUNTS: [i8; STANDARD + 2] = [0; STANDARD + 2];

//= static void ios_base::_Addstd(ios_base*)
pub unsafe extern "C" fn add_standard(this: *mut Base) {
    lock::with(lock::STREAM, || {
        let streams = &mut *(&raw mut STANDARD_STREAMS);
        let is_free = |&at: &usize| streams[at].is_null() || ptr::eq(streams[at], this);
        let at = (1..STANDARD).find(is_free).unwrap_or(STANDARD);
        (*this).standard = at;
        streams[at] = this;
        STANDARD_COUNTS[at] += 1;
    });
}

//= static void ios_base::_Ios_base_dtor(ios_base*)
pub unsafe extern "C" fn base_destroy(this: *mut Base) {
    let standard = (*this).standard;
    if standard > 0 {
        STANDARD_COUNTS[standard] -= 1;
        if STANDARD_COUNTS[standard] > 0 {
            return;
        }
    }
    base_tidy(this);
    Locale::delete((*this).locale);
}

//= ios_base::_Callfns(ios_base::event)
pub unsafe extern "C" fn notify(this: *mut Base, event: i32) {
    let mut at = (*this).callbacks;
    while let Some(callback) = at.as_ref() {
        (callback.function)(event, this, callback.index);
        at = callback.next;
    }
}

//= ios_base::_Tidy()
pub unsafe extern "C" fn base_tidy(this: *mut Base) {
    notify(this, event::ERASE);
    let mut word = mem::replace(&mut (*this).words, ptr::null_mut());
    while !word.is_null() {
        let next = (*word).next;
        free(word.cast());
        word = next;
    }
    let mut callback = mem::replace(&mut (*this).callbacks, ptr::null_mut());
    while !callback.is_null() {
        let next = (*callback).next;
        free(callback.cast());
        callback = next;
    }
}

//= ios_base::_Findarr(int)
pub unsafe extern "C" fn find_word(this: *mut Base, index: i32) -> *mut Word {
    let mut unused: *mut Word = ptr::null_mut();
    let mut at = (*this).words;
    while let Some(word) = at.as_ref() {
        if word.index == index {
            return at;
        }
        if unused.is_null() && word.number == 0 && word.pointer == 0 {
            unused = at;
        }
        at = word.next;
    }
    if !unused.is_null() {
        (*unused).index = index;
        return unused;
    }
    (*this).words = boxed(Word {
        next: (*this).words,
        index,
        number: 0,
        pointer: 0,
    });
    (*this).words
}

//= ios_base::iword(int)
pub unsafe extern "C" fn iword(this: *mut Base, index: i32) -> *mut i32 {
    &raw mut (*find_word(this, index)).number
}
//= ios_base::pword(int)
pub unsafe extern "C" fn pword(this: *mut Base, index: i32) -> *mut u64 {
    &raw mut (*find_word(this, index)).pointer
}

//= ios_base::register_callback(void(*)(ios_base::event,ios_base&,int),int)
pub unsafe extern "C" fn register_callback(this: *mut Base, function: Notify, index: i32) {
    (*this).callbacks = boxed(Callback {
        next: (*this).callbacks,
        index,
        function,
    });
}

//= static int ios_base::xalloc()
pub extern "C" fn xalloc() -> i32 {
    // SAFETY: only with the lock.
    lock::with(lock::STREAM, || unsafe {
        ios_index += 1;
        ios_index - 1
    })
}

//= static bool ios_base::sync_with_stdio(bool)
pub extern "C" fn sync_with_stdio(sync: bool) -> bool {
    // SAFETY: only with the lock.
    lock::with(lock::STREAM, || unsafe {
        mem::replace(&mut *(&raw mut ios_sync), sync)
    })
}

//= ios_base::copyfmt(const ios_base&)
pub unsafe extern "C" fn base_copyfmt(this: *mut Base, from: *const Base) -> *mut Base {
    if ptr::eq(this, from) {
        return this;
    }
    base_tidy(this);
    *(*this).locale = (*(*from).locale).clone();
    (*this).flags = (*from).flags;
    (*this).precision = (*from).precision;
    (*this).width = (*from).width;
    let mut at = (*from).words;
    while let Some(word) = at.as_ref() {
        if word.number != 0 || word.pointer != 0 {
            let new = find_word(this, word.index);
            (*new).number = word.number;
            (*new).pointer = word.pointer;
        }
        at = word.next;
    }
    let mut at = (*from).callbacks;
    while let Some(callback) = at.as_ref() {
        register_callback(this, callback.function, callback.index);
        at = callback.next;
    }
    notify(this, event::COPY);
    set_exceptions(this, (*from).exceptions);
    this
}

//= ios_base::swap(ios_base&)
pub unsafe extern "C" fn base_swap(this: *mut Base, other: *mut Base) {
    if ptr::eq(this, other) {
        return;
    }
    // All but whether they are standard.
    let (table, standard) = ((*this).table, (*this).standard);
    let (other_table, other_standard) = ((*other).table, (*other).standard);
    ptr::swap(this, other);
    ((*this).table, (*this).standard) = (table, standard);
    ((*other).table, (*other).standard) = (other_table, other_standard);
}

//= ios_base::getloc()
pub unsafe extern "C" fn getloc(this: *const Base, to: *mut Locale) -> *mut Locale {
    to.write((*(*this).locale).clone());
    to
}
//= ios_base::imbue(const locale&)
pub unsafe extern "C" fn base_imbue(
    this: *mut Base,
    to: *mut Locale,
    locale: *const Locale,
) -> *mut Locale {
    getloc(this, to);
    *(*this).locale = (*locale).clone();
    notify(this, event::IMBUE);
    to
}

// --- How it went ---

//= ios_base::clear(int,bool)
pub unsafe extern "C" fn base_clear(this: *mut Base, state: i32, rethrow: bool) {
    let state = state & state::ALL;
    (*this).state = state;
    let wrong = state & (*this).exceptions;
    if wrong == 0 {
        return;
    }
    if rethrow {
        _CxxThrowException(ptr::null_mut(), ptr::null());
    }
    stream_failure(if wrong & state::BAD != 0 {
        c"ios_base::badbit set"
    } else if wrong & state::FAIL != 0 {
        c"ios_base::failbit set"
    } else {
        c"ios_base::eofbit set"
    })
}
//= ios_base::clear(int) | ios_base::clear(uint)
pub unsafe extern "C" fn base_clear_only(this: *mut Base, state: i32) {
    base_clear(this, state, false);
}
//= ios_base::setstate(int,bool)
pub unsafe extern "C" fn base_setstate_rethrow(this: *mut Base, state: i32, rethrow: bool) {
    base_clear(this, (*this).state | state, rethrow);
}
//= ios_base::setstate(int) | ios_base::setstate(uint)
pub unsafe extern "C" fn base_setstate(this: *mut Base, state: i32) {
    base_clear(this, (*this).state | state, false);
}
//= ios_base::rdstate()
pub unsafe extern "C" fn rdstate(this: *const Base) -> i32 {
    (*this).state
}
//= ios_base::good()
pub unsafe extern "C" fn good(this: *const Base) -> bool {
    (*this).state == 0
}
//= ios_base::eof()
pub unsafe extern "C" fn eof(this: *const Base) -> bool {
    (*this).state & state::EOF != 0
}
//= ios_base::fail() | ios_base::operator!()
pub unsafe extern "C" fn fail(this: *const Base) -> bool {
    (*this).state & (state::FAIL | state::BAD) != 0
}
//= ios_base::operator bool()
pub unsafe extern "C" fn is_right(this: *const Base) -> bool {
    !fail(this)
}
//= ios_base::bad()
pub unsafe extern "C" fn bad(this: *const Base) -> bool {
    (*this).state & state::BAD != 0
}
//= ios_base::exceptions()
pub unsafe extern "C" fn exceptions(this: *const Base) -> i32 {
    (*this).exceptions
}
//= ios_base::exceptions(int) | ios_base::exceptions(uint)
pub unsafe extern "C" fn set_exceptions(this: *mut Base, exceptions: i32) {
    (*this).exceptions = exceptions & state::ALL;
    base_clear(this, (*this).state, false);
}

// --- How things are written ---

//= ios_base::flags()
pub unsafe extern "C" fn flags(this: *const Base) -> i32 {
    (*this).flags
}
//= ios_base::flags(int)
pub unsafe extern "C" fn set_flags(this: *mut Base, flags: i32) -> i32 {
    mem::replace(&mut (*this).flags, flags & flag::ALL)
}
//= ios_base::setf(int)
pub unsafe extern "C" fn setf(this: *mut Base, flags: i32) -> i32 {
    let old = (*this).flags;
    (*this).flags |= flags & flag::ALL;
    old
}
//= ios_base::setf(int,int)
pub unsafe extern "C" fn setf_masked(this: *mut Base, flags: i32, mask: i32) -> i32 {
    let old = (*this).flags;
    (*this).flags = (old & !mask) | (flags & mask & flag::ALL);
    old
}
//= ios_base::unsetf(int)
pub unsafe extern "C" fn unsetf(this: *mut Base, mask: i32) {
    (*this).flags &= !mask;
}
//= ios_base::precision()
pub unsafe extern "C" fn precision(this: *const Base) -> i64 {
    (*this).precision
}
//= ios_base::precision(i64)
pub unsafe extern "C" fn set_precision(this: *mut Base, precision: i64) -> i64 {
    mem::replace(&mut (*this).precision, precision)
}
//= ios_base::width()
pub unsafe extern "C" fn width(this: *const Base) -> i64 {
    (*this).width
}
//= ios_base::width(i64)
pub unsafe extern "C" fn set_width(this: *mut Base, width: i64) -> i64 {
    mem::replace(&mut (*this).width, width)
}

// --- `std::basic_ios` ---

#[repr(C)]
pub struct Ios<K: Kind> {
    pub base: Base,
    pub buffer: *mut Buffer<K>,
    pub tie: *mut Ostream<K>,
    pub fill: K::E,
}

/// Runs something that, if it throws, only leaves the stream bad, unless it was asked to throw.
pub unsafe fn attempt<K: Kind>(this: *mut Ios<K>, body: impl FnMut()) {
    seh::catch(body, || setstate(this, state::BAD, true));
}

/// Runs something with the buffer locked.
pub unsafe fn locked<K: Kind>(this: *mut Ios<K>, body: impl FnMut(), mut before: impl FnMut()) {
    if !(*this).buffer.is_null() {
        Buffer::lock((*this).buffer);
    }
    seh::finally(body, || {
        before();
        if !(*this).buffer.is_null() {
            Buffer::unlock((*this).buffer);
        }
    });
}

//= ios<E>::ctor()
pub unsafe extern "C" fn ctor<K: Kind>(this: *mut Ios<K>) -> *mut Ios<K> {
    this.write(mem::zeroed());
    (*this).base.table = K::tables().vt_ios.table();
    this
}
//= ios<E>::ctor(sbuf<E>*)
pub unsafe extern "C" fn ctor_buffer<K: Kind>(
    this: *mut Ios<K>,
    buffer: *mut Buffer<K>,
) -> *mut Ios<K> {
    ctor(this);
    init(this, buffer, false);
    this
}
//= ios<E>::init(sbuf<E>*,bool)
pub unsafe extern "C" fn init<K: Kind>(
    this: *mut Ios<K>,
    buffer: *mut Buffer<K>,
    is_standard: bool,
) {
    base_init(&raw mut (*this).base);
    (*this).buffer = buffer;
    (*this).tie = ptr::null_mut();
    (*this).fill = widen(this, b' ');
    if buffer.is_null() {
        setstate(this, state::BAD, false);
    }
    if is_standard {
        add_standard(&raw mut (*this).base);
    }
}
//= ios<E>::dtor()
pub unsafe extern "C" fn dtor<K: Kind>(this: *mut Ios<K>) {
    base_end(&raw mut (*this).base);
}
//= @ios<E>::delete
pub unsafe extern "C" fn delete<K: Kind>(this: *mut Ios<K>, flags: u32) -> *mut Ios<K> {
    base_delete(&raw mut (*this).base, flags);
    this
}

//= ios<E>::clear(int,bool)
pub unsafe extern "C" fn clear<K: Kind>(this: *mut Ios<K>, state: i32, rethrow: bool) {
    let without_buffer = if (*this).buffer.is_null() {
        state::BAD
    } else {
        0
    };
    base_clear(&raw mut (*this).base, state | without_buffer, rethrow);
}
//= ios<E>::clear(uint)
pub unsafe extern "C" fn clear_only<K: Kind>(this: *mut Ios<K>, state: i32) {
    clear(this, state, false);
}
//= ios<E>::setstate(int,bool)
pub unsafe extern "C" fn setstate<K: Kind>(this: *mut Ios<K>, state: i32, rethrow: bool) {
    clear(this, (*this).base.state | state, rethrow);
}
//= ios<E>::setstate(uint)
pub unsafe extern "C" fn setstate_only<K: Kind>(this: *mut Ios<K>, state: i32) {
    setstate(this, state, false);
}

//= ios<E>::copyfmt(const ios<E>&)
pub unsafe extern "C" fn copyfmt<K: Kind>(this: *mut Ios<K>, from: *const Ios<K>) -> *mut Ios<K> {
    (*this).tie = (*from).tie;
    (*this).fill = (*from).fill;
    base_copyfmt(&raw mut (*this).base, &raw const (*from).base);
    this
}
//= ios<E>::swap(ios<E>&)
pub unsafe extern "C" fn swap<K: Kind>(this: *mut Ios<K>, other: *mut Ios<K>) {
    base_swap(&raw mut (*this).base, &raw mut (*other).base);
    ptr::swap(&raw mut (*this).fill, &raw mut (*other).fill);
    ptr::swap(&raw mut (*this).tie, &raw mut (*other).tie);
}
//= ios<E>::move(ios<E>&&) | ios<E>::move(ios<E>&)
pub unsafe extern "C" fn take<K: Kind>(this: *mut Ios<K>, from: *mut Ios<K>) {
    if !ptr::eq(this, from) {
        (*this).buffer = ptr::null_mut();
        (*this).tie = ptr::null_mut();
        swap(this, from);
    }
}

//= ios<E>::tie()
pub unsafe extern "C" fn tie<K: Kind>(this: *const Ios<K>) -> *mut Ostream<K> {
    (*this).tie
}
//= ios<E>::tie(ostream<E>*)
pub unsafe extern "C" fn set_tie<K: Kind>(
    this: *mut Ios<K>,
    tie: *mut Ostream<K>,
) -> *mut Ostream<K> {
    mem::replace(&mut (*this).tie, tie)
}
//= ios<E>::rdbuf()
pub unsafe extern "C" fn rdbuf<K: Kind>(this: *const Ios<K>) -> *mut Buffer<K> {
    (*this).buffer
}
//= ios<E>::rdbuf(sbuf<E>*)
pub unsafe extern "C" fn replace_rdbuf<K: Kind>(
    this: *mut Ios<K>,
    buffer: *mut Buffer<K>,
) -> *mut Buffer<K> {
    let old = mem::replace(&mut (*this).buffer, buffer);
    clear(this, 0, false);
    old
}
//= ios<E>::set_rdbuf(sbuf<E>*)
pub unsafe extern "C" fn set_rdbuf<K: Kind>(this: *mut Ios<K>, buffer: *mut Buffer<K>) {
    (*this).buffer = buffer;
}
//= ios<E>::imbue(const locale&)
pub unsafe extern "C" fn imbue<K: Kind>(
    this: *mut Ios<K>,
    to: *mut Locale,
    locale: *const Locale,
) -> *mut Locale {
    base_imbue(&raw mut (*this).base, to, locale);
    if !(*this).buffer.is_null() {
        let mut old = mem::ManuallyDrop::new(Locale::NONE);
        pubimbue((*this).buffer, &raw mut *old, locale);
        drop(mem::ManuallyDrop::into_inner(old));
    }
    to
}
//= ios<E>::fill()
pub unsafe extern "C" fn fill<K: Kind>(this: *const Ios<K>) -> K::E {
    (*this).fill
}
//= ios<E>::fill(E)
pub unsafe extern "C" fn set_fill<K: Kind>(this: *mut Ios<K>, fill: K::E) -> K::E {
    mem::replace(&mut (*this).fill, fill)
}
//= ios<E>::narrow(E,E) | ios<E>::narrow(E,char)
pub unsafe extern "C" fn narrow<K: Kind>(this: *const Ios<K>, elem: K::E, default: u8) -> u8 {
    crate::ctype::narrow(Ctype::<K>::of((*this).base.locale), elem, default)
}
//= ios<E>::widen(E) | ios<E>::widen(char)
pub unsafe extern "C" fn widen<K: Kind>(this: *const Ios<K>, byte: u8) -> K::E {
    Ctype::widen(Ctype::<K>::of((*this).base.locale), byte)
}

// --- `<iomanip>` ---

/// `std::_Smanip`: a function that the stream calls with a value.
#[repr(C)]
pub struct Manipulator<T> {
    function: unsafe extern "C" fn(*mut Base, T),
    value: T,
}

unsafe extern "C" fn apply_reset(ios: *mut Base, mask: i32) {
    setf_masked(ios, 0, mask);
}
unsafe extern "C" fn apply_set(ios: *mut Base, mask: i32) {
    setf_masked(ios, flag::ALL, mask);
}
unsafe extern "C" fn apply_base(ios: *mut Base, base: i32) {
    let flags = match base {
        8 => flag::OCT,
        10 => flag::DEC,
        16 => flag::HEX,
        _ => 0,
    };
    setf_masked(ios, flags, flag::BASE);
}
unsafe extern "C" fn apply_precision(ios: *mut Base, precision: i64) {
    set_precision(ios, precision);
}
unsafe extern "C" fn apply_width(ios: *mut Base, width: i64) {
    set_width(ios, width);
}

macro_rules! manipulators {
    ($($name:ident: $type:ty = $function:ident;)*) => { $(
        pub unsafe extern "C" fn $name(
            to: *mut Manipulator<$type>,
            value: $type,
        ) -> *mut Manipulator<$type> {
            to.write(Manipulator {
                function: $function,
                value,
            });
            to
        }
    )* };
}

//= resetiosflags(int) => resetiosflags
//= setiosflags(int) => setiosflags
//= setbase(int) => setbase
//= setprecision(i64) => setprecision
//= setw(i64) => setw
manipulators! {
    resetiosflags: i32 = apply_reset;
    setiosflags: i32 = apply_set;
    setbase: i32 = apply_base;
    setprecision: i64 = apply_precision;
    setw: i64 = apply_width;
}

const _: () = assert!(size_of::<Base>() == 72 && size_of::<Ios<crate::kind::Wide>>() == 96);
