//! `std::basic_istream` and `std::basic_iostream`: the streams to read, and those to read and
//! write.
//!
//! Adapted from `<istream>` of Microsoft's standard library.

use crate::crt::free;
use crate::ctype::Ctype;
use crate::ios::{self, Base, Ios, attempt, flag, setstate, state};
use crate::iterator::In;
use crate::kind::{Int, Kind};
use crate::numget::{self, NumGet};
use crate::ostream::{self, Ostream, flush, ios_of, set_table, whole};
use crate::seh;
use crate::streambuf::{self, Buffer, Position};
use core::ptr;

#[repr(C)]
pub struct Istream<K: Kind> {
    pub places: *const i32,
    /// How many characters the last operation without format took.
    count: i64,
    _kind: core::marker::PhantomData<K>,
}

/// Bytes from the start of a stream to its `Ios` when nobody derives from it.
pub const IOS: usize = 24;

unsafe fn ios<K: Kind>(this: *mut Istream<K>) -> *mut Ios<K> {
    ios_of(this)
}

unsafe fn prepare<K: Kind>(this: *mut Istream<K>, is_whole: i32) {
    if is_whole != 0 {
        (*this).places = K::tables().bt_istream.0.cast();
        ios::ctor(ios(this));
    }
    set_table::<K, _>(this, K::tables().vt_istream.table(), IOS);
    (*this).count = 0;
}

//= istream<E>::ctor(sbuf<E>*,bool)
pub unsafe extern "C" fn ctor<K: Kind>(
    this: *mut Istream<K>,
    buffer: *mut Buffer<K>,
    is_standard: bool,
    is_whole: i32,
) -> *mut Istream<K> {
    ctor_maybe(this, buffer, is_standard, false, is_whole)
}
//= istream<E>::ctor(sbuf<E>*,bool,bool)
pub unsafe extern "C" fn ctor_maybe<K: Kind>(
    this: *mut Istream<K>,
    buffer: *mut Buffer<K>,
    is_standard: bool,
    skip_init: bool,
    is_whole: i32,
) -> *mut Istream<K> {
    prepare(this, is_whole);
    if !skip_init {
        ios::init(ios(this), buffer, is_standard);
    }
    this
}
//= istream<E>::ctor(_Uninitialized)
pub unsafe extern "C" fn ctor_nothing<K: Kind>(
    this: *mut Istream<K>,
    _nothing: i32,
    is_whole: i32,
) -> *mut Istream<K> {
    prepare(this, is_whole);
    ios::add_standard(ios(this).cast());
    this
}
//= istream<E>::ctor(istream<E>&&)
pub unsafe extern "C" fn ctor_move<K: Kind>(
    this: *mut Istream<K>,
    from: *mut Istream<K>,
    is_whole: i32,
) -> *mut Istream<K> {
    ctor(this, ptr::null_mut(), false, is_whole);
    ios::take(ios(this), ios(from));
    ptr::swap(&raw mut (*this).count, &raw mut (*from).count);
    this
}

/// It receives where its `Ios` would be.
//= istream<E>::dtor()
pub unsafe extern "C" fn dtor<K: Kind>(ios: *mut Ios<K>) {
    let this = ios.byte_sub(IOS).cast::<Istream<K>>();
    set_table::<K, _>(this, K::tables().vt_istream.table(), IOS);
}
//= istream<E>::vbase dtor()
pub unsafe extern "C" fn dtor_whole<K: Kind>(this: *mut Istream<K>) {
    dtor::<K>(this.byte_add(IOS).cast());
    ios::dtor::<K>(this.byte_add(IOS).cast());
}
//= @istream<E>::delete
pub unsafe extern "C" fn delete<K: Kind>(ios: *mut Ios<K>, flags: u32) -> *mut Istream<K> {
    let this = whole::<K>(ios, IOS).cast::<Istream<K>>();
    dtor_whole(this);
    if flags & 1 != 0 {
        free(this.cast());
    }
    this
}

//= istream<E>::swap(istream<E>&)
pub unsafe extern "C" fn swap<K: Kind>(this: *mut Istream<K>, other: *mut Istream<K>) {
    if !ptr::eq(this, other) {
        ios::swap(ios(this), ios(other));
        ptr::swap(&raw mut (*this).count, &raw mut (*other).count);
    }
}
//= istream<E>::operator=(istream<E>&&)
pub unsafe extern "C" fn assign<K: Kind>(
    this: *mut Istream<K>,
    other: *mut Istream<K>,
) -> *mut Istream<K> {
    swap(this, other);
    this
}

// --- The two ends of every operation: `sentry` ---

//= istream<E>::_Ipfx(bool) | istream<E>::ipfx(bool)
pub unsafe extern "C" fn ipfx<K: Kind>(this: *mut Istream<K>, keeps_spaces: bool) -> bool {
    let ios = ios(this);
    if (*ios).base.state != 0 {
        setstate(ios, state::FAIL, false);
        return false;
    }
    if !(*ios).tie.is_null() {
        flush((*ios).tie);
    }
    if !keeps_spaces && (*ios).base.flags & flag::SKIPWS != 0 {
        let mut is_end = false;
        let ctype = Ctype::<K>::of((*ios).base.locale);
        attempt(ios, || {
            let buffer = (*ios).buffer;
            let mut next = streambuf::sgetc(buffer);
            while next != K::I::EOF && Ctype::is_space(ctype, K::of(next)) {
                next = streambuf::snextc(buffer);
            }
            is_end = next == K::I::EOF;
        });
        if is_end {
            setstate(ios, state::EOF | state::FAIL, false);
        }
    }
    (*ios).base.state == 0
}
//= istream<E>::isfx()
pub extern "C" fn isfx<K: Kind>(_this: *mut Istream<K>) {}

/// Runs an operation, which receives whether it can read.
unsafe fn guarded<K: Kind>(this: *mut Istream<K>, keeps_spaces: bool, mut body: impl FnMut(bool)) {
    ios::locked(ios(this), || body(ipfx(this, keeps_spaces)), || {});
}

/// An operation that reads: if it throws, the stream is left bad, and otherwise as it says.
unsafe fn read_with<K: Kind>(
    this: *mut Istream<K>,
    keeps_spaces: bool,
    mut body: impl FnMut(*mut Ios<K>, &mut i32),
) -> *mut Istream<K> {
    let ios = ios(this);
    let mut state = 0;
    guarded(this, keeps_spaces, |is_good| {
        if is_good {
            attempt(ios, || body(ios, &mut state));
        }
        setstate(ios, state, false);
    });
    this
}

/// One without format, which counts what it takes. If it has to take something and does not, it
/// fails.
unsafe fn take_with<K: Kind>(
    this: *mut Istream<K>,
    must_take: bool,
    mut body: impl FnMut(*mut Buffer<K>, &mut i32),
) -> *mut Istream<K> {
    let ios = ios(this);
    (*this).count = 0;
    guarded(this, true, |is_good| {
        let mut state = 0;
        if is_good {
            attempt(ios, || body((*ios).buffer, &mut state));
        }
        if must_take && (*this).count == 0 {
            state |= state::FAIL;
        }
        setstate(ios, state, false);
    });
    this
}

unsafe fn count<K: Kind>(this: *mut Istream<K>) {
    (*this).count = (*this).count.saturating_add(1);
}

// --- Numbers ---

type Iter<K> = *mut In<K>;
type Get<K, T> = unsafe extern "C" fn(
    *mut NumGet<K>,
    Iter<K>,
    Iter<K>,
    Iter<K>,
    *mut Base,
    *mut i32,
    *mut T,
) -> Iter<K>;

unsafe fn number<K: Kind, T>(ios: *mut Ios<K>, get: Get<K, T>, state: &mut i32, value: *mut T) {
    let facet = NumGet::<K>::of((*ios).base.locale);
    let mut first = In::new((*ios).buffer);
    let mut last = In::new(ptr::null_mut());
    let mut end = last;
    get(
        facet,
        &mut end,
        &mut first,
        &mut last,
        ios.cast(),
        state,
        value,
    );
}

macro_rules! numbers {
    ($($name:ident: $type:ty;)*) => { $(
        pub unsafe extern "C" fn $name<K: Kind>(
            this: *mut Istream<K>,
            value: *mut $type,
        ) -> *mut Istream<K> {
            read_with(this, false, |ios, state| number(ios, numget::$name, state, value))
        }
    )* };
}

//= istream<E>::operator>>(bool&) => get_bool
//= cw: istream<E>::operator>>(ushort&) => get_ushort
//= g: istream<E>::operator>>(E&) => get_ushort
//= istream<E>::operator>>(int&) => get_long
//= istream<E>::operator>>(long&) => get_long
//= istream<E>::operator>>(uint&) => get_uint
//= istream<E>::operator>>(ulong&) => get_ulong
//= istream<E>::operator>>(i64&) => get_i64
//= istream<E>::operator>>(u64&) => get_u64
//= istream<E>::operator>>(float&) => get_float
//= istream<E>::operator>>(double&) => get_double
//= istream<E>::operator>>(ldouble&) => get_long_double
//= istream<E>::operator>>(void*&) => get_pointer
numbers! {
    get_bool: bool;
    get_ushort: u16;
    get_long: i32;
    get_uint: u32;
    get_ulong: u32;
    get_i64: i64;
    get_u64: u64;
    get_float: f32;
    get_double: f64;
    get_long_double: f64;
    get_pointer: u64;
}

//= istream<E>::operator>>(short&)
pub unsafe extern "C" fn get_short<K: Kind>(
    this: *mut Istream<K>,
    value: *mut i16,
) -> *mut Istream<K> {
    read_with(this, false, |ios, state| {
        let mut long = 0;
        number(ios, numget::get_long, state, &mut long);
        let short = long.clamp(i16::MIN as i32, i16::MAX as i32);
        if short != long {
            *state |= state::FAIL;
        }
        *value = short as i16;
    })
}

//= istream<E>::operator>>(istream<E>&(*)(istream<E>&))
pub unsafe extern "C" fn apply<K: Kind>(
    this: *mut Istream<K>,
    function: extern "C" fn(*mut Istream<K>) -> *mut Istream<K>,
) -> *mut Istream<K> {
    function(this)
}
//= istream<E>::operator>>(ios<E>&(*)(ios<E>&)) | istream<E>::operator>>(ios_base&(*)(ios_base&))
pub unsafe extern "C" fn apply_ios<K: Kind>(
    this: *mut Istream<K>,
    function: extern "C" fn(*mut Ios<K>) -> *mut Ios<K>,
) -> *mut Istream<K> {
    function(ios(this));
    this
}

// --- As it is ---

//= istream<E>::gcount()
pub unsafe extern "C" fn gcount<K: Kind>(this: *const Istream<K>) -> i64 {
    (*this).count
}

//= istream<E>::get()
pub unsafe extern "C" fn get<K: Kind>(this: *mut Istream<K>) -> K::I {
    let mut elem = K::I::EOF;
    take_with(this, false, |buffer, state| {
        elem = streambuf::sgetc(buffer);
        if elem == K::I::EOF {
            *state = state::EOF | state::FAIL;
        } else {
            streambuf::sbumpc(buffer);
            (*this).count = 1;
        }
    });
    elem
}
//= istream<E>::get(E&)
pub unsafe extern "C" fn get_into<K: Kind>(
    this: *mut Istream<K>,
    to: *mut K::E,
) -> *mut Istream<K> {
    let next = get(this);
    if next != K::I::EOF {
        *to = K::of(next);
    }
    this
}
//= istream<E>::peek()
pub unsafe extern "C" fn peek<K: Kind>(this: *mut Istream<K>) -> K::I {
    let mut elem = K::I::EOF;
    take_with(this, false, |buffer, state| {
        elem = streambuf::sgetc(buffer);
        if elem == K::I::EOF {
            *state = state::EOF;
        }
    });
    elem
}

/// The end of a line in the encoding of the stream.
unsafe fn newline<K: Kind>(this: *mut Istream<K>) -> K::E {
    ios::widen(ios(this), b'\n')
}

/// Reads up to a mark into a text, which always ends in zero, also if something throws.
unsafe fn text_until<K: Kind>(
    this: *mut Istream<K>,
    to: *mut K::E,
    room: i64,
    mark: K::E,
    is_line: bool,
) -> *mut Istream<K> {
    let length = core::cell::Cell::new(0);
    let read = || {
        take_with(this, true, |buffer, state| {
            if room <= 0 {
                return;
            }
            if room == 1 && !is_line {
                return;
            }
            let mut next = streambuf::sgetc(buffer);
            loop {
                if next == K::I::EOF {
                    *state |= state::EOF;
                    break;
                }
                let elem = K::of(next);
                if elem == mark {
                    // `getline` takes it, but does not deliver it.
                    if is_line {
                        count(this);
                        streambuf::sbumpc(buffer);
                    }
                    break;
                }
                if is_line && length.get() as i64 == room - 1 {
                    *state |= state::FAIL;
                    break;
                }
                *to.add(length.get()) = elem;
                length.set(length.get() + 1);
                count(this);
                next = streambuf::snextc(buffer);
                if !is_line && length.get() as i64 == room - 1 {
                    break;
                }
            }
        });
    };
    seh::finally(read, || {
        if room > 0 {
            *to.add(length.get()) = K::E::default();
        }
    });
    this
}

//= istream<E>::get(E*,i64,E)
pub unsafe extern "C" fn get_text<K: Kind>(
    this: *mut Istream<K>,
    to: *mut K::E,
    room: i64,
    mark: K::E,
) -> *mut Istream<K> {
    text_until(this, to, room, mark, false)
}
//= istream<E>::get(E*,i64)
pub unsafe extern "C" fn get_line<K: Kind>(
    this: *mut Istream<K>,
    to: *mut K::E,
    room: i64,
) -> *mut Istream<K> {
    text_until(this, to, room, newline(this), false)
}
//= istream<E>::getline(E*,i64,E)
pub unsafe extern "C" fn getline_until<K: Kind>(
    this: *mut Istream<K>,
    to: *mut K::E,
    room: i64,
    mark: K::E,
) -> *mut Istream<K> {
    text_until(this, to, room, mark, true)
}
//= istream<E>::getline(E*,i64)
pub unsafe extern "C" fn getline<K: Kind>(
    this: *mut Istream<K>,
    to: *mut K::E,
    room: i64,
) -> *mut Istream<K> {
    text_until(this, to, room, newline(this), true)
}

/// Goes on to another buffer until the end, a mark or not being able to write.
unsafe fn copy_until<K: Kind>(
    this: *mut Istream<K>,
    to: *mut Buffer<K>,
    mark: Option<K::E>,
) -> *mut Istream<K> {
    take_with(this, true, |buffer, state| {
        if to.is_null() {
            return;
        }
        let mut next = streambuf::sgetc(buffer);
        loop {
            if next == K::I::EOF {
                *state |= state::EOF;
                break;
            }
            let elem = K::of(next);
            let mut is_written = false;
            if mark != Some(elem) {
                // What the other one throws only ends the copy.
                let write = || is_written = streambuf::sputc(to, elem) != K::I::EOF;
                seh::catch(write, || {});
            }
            if !is_written {
                break;
            }
            count(this);
            next = streambuf::snextc(buffer);
        }
    })
}
//= istream<E>::operator>>(sbuf<E>*)
pub unsafe extern "C" fn get_all<K: Kind>(
    this: *mut Istream<K>,
    to: *mut Buffer<K>,
) -> *mut Istream<K> {
    copy_until(this, to, None)
}
//= istream<E>::get(sbuf<E>&,E)
pub unsafe extern "C" fn get_buffer<K: Kind>(
    this: *mut Istream<K>,
    to: *mut Buffer<K>,
    mark: K::E,
) -> *mut Istream<K> {
    copy_until(this, to, Some(mark))
}
//= istream<E>::get(sbuf<E>&)
pub unsafe extern "C" fn get_buffer_line<K: Kind>(
    this: *mut Istream<K>,
    to: *mut Buffer<K>,
) -> *mut Istream<K> {
    copy_until(this, to, Some(newline(this)))
}

//= istream<E>::ignore(i64,int) | istream<E>::ignore(i64,ushort) | istream<E>::ignore(i64,E)
pub unsafe extern "C" fn ignore<K: Kind>(
    this: *mut Istream<K>,
    most: i64,
    mark: K::I,
) -> *mut Istream<K> {
    take_with(this, false, |buffer, state| {
        // The largest number is without limit.
        let mut left = most;
        while left > 0 {
            if most != i64::MAX {
                left -= 1;
            }
            let next = streambuf::sbumpc(buffer);
            if next == K::I::EOF {
                *state |= state::EOF;
                break;
            }
            count(this);
            if next == mark {
                break;
            }
        }
    })
}

//= istream<E>::read(E*,i64)
pub unsafe extern "C" fn read<K: Kind>(
    this: *mut Istream<K>,
    to: *mut K::E,
    count: i64,
) -> *mut Istream<K> {
    take_with(this, false, |buffer, state| {
        if count > 0 {
            (*this).count = streambuf::sgetn(buffer, to, count);
            if (*this).count != count {
                *state |= state::EOF | state::FAIL;
            }
        }
    })
}

//= istream<E>::readsome(E*,i64)
pub unsafe extern "C" fn readsome<K: Kind>(
    this: *mut Istream<K>,
    to: *mut K::E,
    count: i64,
) -> i64 {
    let ios = ios(this);
    (*this).count = 0;
    guarded(this, true, |is_good| {
        let mut state = 0;
        if !is_good {
            state = state::FAIL;
        } else {
            let available = streambuf::in_avail((*ios).buffer);
            if available < 0 {
                state = state::EOF;
            } else if count > 0 && available > 0 {
                read(this, to, count.min(available));
            }
        }
        setstate(ios, state, false);
    });
    (*this).count
}

/// Before going back, the end is forgotten.
unsafe fn forget_end<K: Kind>(this: *mut Istream<K>) -> i32 {
    let ios = ios(this);
    let old = (*ios).base.state;
    ios::clear(ios, old & !state::EOF, false);
    old
}

//= istream<E>::putback(E)
pub unsafe extern "C" fn putback<K: Kind>(this: *mut Istream<K>, elem: K::E) -> *mut Istream<K> {
    let old = forget_end(this);
    take_with(this, false, |buffer, state| {
        if streambuf::sputbackc(buffer, elem) == K::I::EOF {
            *state = state::BAD | old;
        }
    })
}
//= istream<E>::unget()
pub unsafe extern "C" fn unget<K: Kind>(this: *mut Istream<K>) -> *mut Istream<K> {
    let old = forget_end(this);
    take_with(this, false, |buffer, state| {
        if streambuf::sungetc(buffer) == K::I::EOF {
            *state = state::BAD | old;
        }
    })
}

//= istream<E>::sync()
pub unsafe extern "C" fn sync<K: Kind>(this: *mut Istream<K>) -> i32 {
    let ios = ios(this);
    let mut result = -1;
    guarded(this, true, |_| {
        if (*ios).buffer.is_null() {
            return;
        }
        let mut is_good = false;
        let failed = {
            let body = || is_good = streambuf::pubsync((*ios).buffer) != -1;
            seh::catch(body, || setstate(ios, state::BAD, true))
        };
        if is_good {
            result = 0;
        } else if !failed {
            setstate(ios, state::BAD, false);
        }
    });
    result
}

// --- Where it reads ---

const IN: i32 = 1;

unsafe fn seek<K: Kind>(
    this: *mut Istream<K>,
    mut body: impl FnMut(*mut Buffer<K>) -> Position,
) -> *mut Istream<K> {
    let ios = ios(this);
    forget_end(this);
    guarded(this, true, |_| {
        let mut state = 0;
        if !ios::fail(ios.cast()) {
            attempt(ios, || {
                if body((*ios).buffer).total() == -1 {
                    state = state::FAIL;
                }
            });
        }
        setstate(ios, state, false);
    });
    this
}

//= istream<E>::seekg(fpos<mbstate>)
pub unsafe extern "C" fn seekg<K: Kind>(
    this: *mut Istream<K>,
    position: *mut Position,
) -> *mut Istream<K> {
    seek(this, |buffer| {
        let mut new = Position::FAILED;
        *streambuf::pubseekpos(buffer, &mut new, position, IN)
    })
}
//= istream<E>::seekg(i64,int)
pub unsafe extern "C" fn seekg_from<K: Kind>(
    this: *mut Istream<K>,
    offset: i64,
    way: i32,
) -> *mut Istream<K> {
    seek(this, |buffer| {
        let mut new = Position::FAILED;
        *streambuf::pubseekoff(buffer, &mut new, offset, way, IN)
    })
}
//= istream<E>::tellg()
pub unsafe extern "C" fn tellg<K: Kind>(this: *mut Istream<K>, to: *mut Position) -> *mut Position {
    const CURRENT: i32 = 1;
    let ios = ios(this);
    let mut position = Position::FAILED;
    guarded(this, true, |_| {
        if !ios::fail(ios.cast()) {
            attempt(ios, || {
                let mut new = Position::FAILED;
                position = *streambuf::pubseekoff((*ios).buffer, &mut new, 0, CURRENT, IN);
            });
        }
    });
    to.write(position);
    to
}

// --- `std::basic_iostream` ---

#[repr(C)]
pub struct Iostream<K: Kind> {
    input: Istream<K>,
    output: Ostream<K>,
}

const WHOLE_IOS: usize = 32;

unsafe fn prepare_both<K: Kind>(this: *mut Iostream<K>, buffer: *mut Buffer<K>, is_whole: i32) {
    if is_whole != 0 {
        (*this).input.places = K::tables().bt_iostream_in.0.cast();
        (*this).output.places = K::tables().bt_iostream_out.0.cast();
        ios::ctor(ios(&raw mut (*this).input));
    }
    ctor(&raw mut (*this).input, buffer, false, 0);
    ostream::ctor_nothing(&raw mut (*this).output, 0, false, 0);
    set_table::<K, _>(this, K::tables().vt_iostream.table(), WHOLE_IOS);
}

//= iostream<E>::ctor(sbuf<E>*)
pub unsafe extern "C" fn both<K: Kind>(
    this: *mut Iostream<K>,
    buffer: *mut Buffer<K>,
    is_whole: i32,
) -> *mut Iostream<K> {
    prepare_both(this, buffer, is_whole);
    this
}
//= iostream<E>::ctor(iostream<E>&&)
pub unsafe extern "C" fn both_move<K: Kind>(
    this: *mut Iostream<K>,
    from: *mut Iostream<K>,
    is_whole: i32,
) -> *mut Iostream<K> {
    prepare_both(this, ptr::null_mut(), is_whole);
    ios::take(ios_of::<K, _>(this), ios_of::<K, _>(from));
    this
}
//= iostream<E>::dtor()
pub unsafe extern "C" fn both_end<K: Kind>(ios: *mut Ios<K>) {
    let this = ios.byte_sub(WHOLE_IOS).cast::<Iostream<K>>();
    set_table::<K, _>(this, K::tables().vt_iostream.table(), WHOLE_IOS);
}
//= iostream<E>::vbase dtor()
pub unsafe extern "C" fn both_end_whole<K: Kind>(this: *mut Iostream<K>) {
    both_end::<K>(this.byte_add(WHOLE_IOS).cast());
    ios::dtor::<K>(this.byte_add(WHOLE_IOS).cast());
}
//= @iostream<E>::delete
pub unsafe extern "C" fn both_delete<K: Kind>(ios: *mut Ios<K>, flags: u32) -> *mut Iostream<K> {
    let this = whole::<K>(ios, WHOLE_IOS).cast::<Iostream<K>>();
    both_end_whole(this);
    if flags & 1 != 0 {
        free(this.cast());
    }
    this
}
//= iostream<E>::swap(iostream<E>&)
pub unsafe extern "C" fn both_swap<K: Kind>(this: *mut Iostream<K>, other: *mut Iostream<K>) {
    if !ptr::eq(this, other) {
        ios::swap(ios_of::<K, _>(this), ios_of::<K, _>(other));
    }
}
//= iostream<E>::operator=(iostream<E>&&)
pub unsafe extern "C" fn both_assign<K: Kind>(
    this: *mut Iostream<K>,
    other: *mut Iostream<K>,
) -> *mut Iostream<K> {
    both_swap(this, other);
    this
}
