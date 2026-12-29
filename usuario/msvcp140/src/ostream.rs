//! `std::basic_ostream`: the streams to write.
//!
//! Adapted from `<ostream>` of Microsoft's standard library.

use crate::crt::{__uncaught_exceptions, free};
use crate::ios::{self, Base, Ios, attempt, flag, setstate, state};
use crate::iterator::Out;
use crate::kind::{Int, Kind};
use crate::numput::{self, NumPut};
use crate::seh;
use crate::streambuf::{self, Buffer, Position};
use core::ptr;

/// The rest, `Ios`, is wherever its table says: a class that derives from two streams has only one.
#[repr(C)]
pub struct Ostream<K: Kind> {
    pub places: *const i32,
    _kind: core::marker::PhantomData<K>,
}

/// Bytes from the start of a stream to its `Ios` when nobody derives from it.
pub const IOS: usize = 16;

/// The `Ios` of anything that starts with the table of places.
pub unsafe fn ios_of<K: Kind, S>(this: *mut S) -> *mut Ios<K> {
    let places = *this.cast::<*const i32>();
    this.byte_offset(*places.add(1) as isize).cast()
}

/// The table goes in the `Ios`. Just before it is how far it is from where its functions expect.
pub unsafe fn set_table<K: Kind, S>(this: *mut S, table: *const usize, expected: usize) {
    let ios = ios_of::<K, S>(this);
    (*ios).base.table = table;
    let place = ios.byte_offset_from(this) as i32;
    ios.cast::<i32>().sub(1).write(place - expected as i32);
}

unsafe fn ios<K: Kind>(this: *mut Ostream<K>) -> *mut Ios<K> {
    ios_of(this)
}

unsafe fn prepare<K: Kind>(this: *mut Ostream<K>, is_whole: i32) {
    if is_whole != 0 {
        (*this).places = K::tables().bt_ostream.0.cast();
        ios::ctor(ios(this));
    }
    set_table::<K, _>(this, K::tables().vt_ostream.table(), IOS);
}

//= ostream<E>::ctor(sbuf<E>*,bool)
pub unsafe extern "C" fn ctor<K: Kind>(
    this: *mut Ostream<K>,
    buffer: *mut Buffer<K>,
    is_standard: bool,
    is_whole: i32,
) -> *mut Ostream<K> {
    prepare(this, is_whole);
    ios::init(ios(this), buffer, is_standard);
    this
}
//= ostream<E>::ctor(_Uninitialized,bool)
pub unsafe extern "C" fn ctor_nothing<K: Kind>(
    this: *mut Ostream<K>,
    _nothing: i32,
    is_standard: bool,
    is_whole: i32,
) -> *mut Ostream<K> {
    prepare(this, is_whole);
    if is_standard {
        ios::add_standard(ios(this).cast());
    }
    this
}
//= ostream<E>::ctor(ostream<E>&&)
pub unsafe extern "C" fn ctor_move<K: Kind>(
    this: *mut Ostream<K>,
    from: *mut Ostream<K>,
    is_whole: i32,
) -> *mut Ostream<K> {
    ctor(this, ptr::null_mut(), false, is_whole);
    ios::take(ios(this), ios(from));
    this
}

/// It receives where its `Ios` would be, as all the functions of the table of a virtual base.
//= ostream<E>::dtor()
pub unsafe extern "C" fn dtor<K: Kind>(ios: *mut Ios<K>) {
    let this = ios.byte_sub(IOS).cast::<Ostream<K>>();
    set_table::<K, _>(this, K::tables().vt_ostream.table(), IOS);
}
//= ostream<E>::vbase dtor()
pub unsafe extern "C" fn dtor_whole<K: Kind>(this: *mut Ostream<K>) {
    dtor::<K>(this.byte_add(IOS).cast());
    ios::dtor::<K>(this.byte_add(IOS).cast());
}
//= @ostream<E>::delete
pub unsafe extern "C" fn delete<K: Kind>(ios: *mut Ios<K>, flags: u32) -> *mut Ostream<K> {
    let this = whole::<K>(ios, IOS).cast::<Ostream<K>>();
    dtor_whole(this);
    if flags & 1 != 0 {
        free(this.cast());
    }
    this
}

/// From the `Ios` to the start of the stream, for a function of its table.
pub unsafe fn whole<K: Kind>(ios: *mut Ios<K>, expected: usize) -> *mut u8 {
    let moved = *ios.cast::<i32>().sub(1);
    ios.cast::<u8>().offset(-(moved as isize)).sub(expected)
}

//= ostream<E>::swap(ostream<E>&)
pub unsafe extern "C" fn swap<K: Kind>(this: *mut Ostream<K>, other: *mut Ostream<K>) {
    if !ptr::eq(this, other) {
        ios::swap(ios(this), ios(other));
    }
}
//= ostream<E>::operator=(ostream<E>&&)
pub unsafe extern "C" fn assign<K: Kind>(
    this: *mut Ostream<K>,
    other: *mut Ostream<K>,
) -> *mut Ostream<K> {
    swap(this, other);
    this
}

// --- The two ends of every operation: `sentry` ---

//= ostream<E>::opfx()
pub unsafe extern "C" fn opfx<K: Kind>(this: *mut Ostream<K>) -> bool {
    let ios = ios(this);
    let tie = (*ios).tie;
    if (*ios).base.state == 0 && !tie.is_null() && !ptr::eq(tie, this) {
        flush(tie);
    }
    (*ios).base.state == 0
}

//= ostream<E>::osfx() | ostream<E>::_Osfx()
pub unsafe extern "C" fn osfx<K: Kind>(this: *mut Ostream<K>) {
    let ios = ios(this);
    let flushes = (*ios).base.state == 0 && (*ios).base.flags & flag::UNITBUF != 0;
    if flushes {
        let body = || {
            if streambuf::pubsync((*ios).buffer) == -1 {
                setstate(ios, state::BAD, false);
            }
        };
        seh::catch(body, || {});
    }
}

/// Runs an operation, which receives whether it can write.
unsafe fn guarded<K: Kind>(this: *mut Ostream<K>, mut body: impl FnMut(bool)) {
    let after = || {
        if __uncaught_exceptions() == 0 {
            osfx(this);
        }
    };
    ios::locked(ios(this), || body(opfx(this)), after);
}

/// An operation that writes: if it throws, the stream is left bad, and otherwise as it returns.
unsafe fn write_with<K: Kind>(
    this: *mut Ostream<K>,
    without: i32,
    mut body: impl FnMut(*mut Ios<K>) -> i32,
) -> *mut Ostream<K> {
    let ios = ios(this);
    guarded(this, |is_good| {
        let mut state = if is_good { 0 } else { without };
        if is_good {
            attempt(ios, || state = body(ios));
        }
        setstate(ios, state, false);
    });
    this
}

// --- Numbers ---

type Dest<K> = *mut Out<K>;
type Put<K, T> =
    unsafe extern "C" fn(*mut NumPut<K>, Dest<K>, Dest<K>, *mut Base, <K as Kind>::E, T) -> Dest<K>;

unsafe fn insert<K: Kind, T: Copy>(
    this: *mut Ostream<K>,
    put: Put<K, T>,
    value: T,
) -> *mut Ostream<K> {
    write_with(this, 0, |ios| {
        let facet = NumPut::<K>::of((*ios).base.locale);
        let mut dest = Out::new((*ios).buffer);
        let mut end = dest;
        put(facet, &mut end, &mut dest, ios.cast(), (*ios).fill, value);
        if end.failed { state::BAD } else { 0 }
    })
}

macro_rules! numbers {
    ($($name:ident: $type:ty = $put:ident;)*) => { $(
        pub unsafe extern "C" fn $name<K: Kind>(
            this: *mut Ostream<K>,
            value: $type,
        ) -> *mut Ostream<K> {
            insert(this, numput::$put, value.into())
        }
    )* };
}

//= ostream<E>::operator<<(bool) => put_bool
//= ostream<E>::operator<<(int) => put_long
//= ostream<E>::operator<<(long) => put_long
//= ostream<E>::operator<<(uint) => put_ulong
//= ostream<E>::operator<<(ulong) => put_ulong
//= cw: ostream<E>::operator<<(ushort) => put_ushort
//= g: ostream<E>::operator<<(E) => put_ushort
//= ostream<E>::operator<<(i64) => put_i64
//= ostream<E>::operator<<(u64) => put_u64
//= ostream<E>::operator<<(float) => put_float
//= ostream<E>::operator<<(double) => put_double
//= ostream<E>::operator<<(ldouble) => put_long_double
//= ostream<E>::operator<<(const void*) => put_pointer
numbers! {
    put_bool: bool = put_bool;
    put_long: i32 = put_long;
    put_ushort: u16 = put_ulong;
    put_ulong: u32 = put_ulong;
    put_i64: i64 = put_i64;
    put_u64: u64 = put_u64;
    put_float: f32 = put_double;
    put_double: f64 = put_double;
    put_long_double: f64 = put_long_double;
    put_pointer: u64 = put_pointer;
}

//= ostream<E>::operator<<(short)
pub unsafe extern "C" fn put_short<K: Kind>(this: *mut Ostream<K>, value: i16) -> *mut Ostream<K> {
    // In octal and in hexadecimal, without more digits than its own.
    let is_bits = matches!((*ios(this)).base.flags & flag::BASE, flag::OCT | flag::HEX);
    insert(
        this,
        numput::put_long,
        if is_bits {
            value as u16 as i32
        } else {
            value as i32
        },
    )
}

//= ostream<E>::operator<<(ostream<E>&(*)(ostream<E>&))
pub unsafe extern "C" fn apply<K: Kind>(
    this: *mut Ostream<K>,
    function: extern "C" fn(*mut Ostream<K>) -> *mut Ostream<K>,
) -> *mut Ostream<K> {
    function(this)
}
//= ostream<E>::operator<<(ios<E>&(*)(ios<E>&)) | ostream<E>::operator<<(ios_base&(*)(ios_base&))
pub unsafe extern "C" fn apply_ios<K: Kind>(
    this: *mut Ostream<K>,
    function: extern "C" fn(*mut Ios<K>) -> *mut Ios<K>,
) -> *mut Ostream<K> {
    function(ios(this));
    this
}

// --- As it is ---

/// All that is left in another buffer.
//= ostream<E>::operator<<(sbuf<E>*)
pub unsafe extern "C" fn put_buffer<K: Kind>(
    this: *mut Ostream<K>,
    from: *mut Buffer<K>,
) -> *mut Ostream<K> {
    let ios = ios(this);
    guarded(this, |is_good| {
        let (mut state, mut copied) = (0, false);
        if is_good && !from.is_null() {
            let mut next = K::I::EOF;
            loop {
                let read = || {
                    next = if next == K::I::EOF {
                        streambuf::sgetc(from)
                    } else {
                        streambuf::snextc(from)
                    };
                };
                let fail = || {
                    let rethrow = (*ios).base.exceptions == state::FAIL;
                    setstate(ios, state::FAIL, rethrow);
                };
                if seh::catch(read, fail) || next == K::I::EOF {
                    break;
                }
                let mut is_done = false;
                attempt(ios, || {
                    if streambuf::sputc((*ios).buffer, K::of(next)) == K::I::EOF {
                        state = state::BAD;
                    }
                    is_done = true;
                });
                if state != 0 || !is_done {
                    break;
                }
                copied = true;
            }
        }
        (*ios).base.width = 0;
        let state = match (from.is_null(), copied) {
            (true, _) => state::BAD,
            (_, true) => state,
            (_, false) => state | state::FAIL,
        };
        setstate(ios, state, false);
    });
    this
}

//= ostream<E>::put(E)
pub unsafe extern "C" fn put<K: Kind>(this: *mut Ostream<K>, elem: K::E) -> *mut Ostream<K> {
    write_with(this, state::BAD, |ios| {
        let is_good = streambuf::sputc((*ios).buffer, elem) != K::I::EOF;
        if is_good { 0 } else { state::BAD }
    })
}

//= ostream<E>::write(const E*,i64)
pub unsafe extern "C" fn write<K: Kind>(
    this: *mut Ostream<K>,
    text: *const K::E,
    count: i64,
) -> *mut Ostream<K> {
    write_with(this, state::BAD, |ios| {
        let is_good = count <= 0 || streambuf::sputn((*ios).buffer, text, count) == count;
        if is_good { 0 } else { state::BAD }
    })
}

//= ostream<E>::flush()
pub unsafe extern "C" fn flush<K: Kind>(this: *mut Ostream<K>) -> *mut Ostream<K> {
    let buffer = (*ios(this)).buffer;
    if !buffer.is_null() {
        write_with(this, 0, |_| {
            if streambuf::pubsync(buffer) == -1 {
                state::BAD
            } else {
                0
            }
        });
    }
    this
}

// --- Where it writes ---

const OUT: i32 = 2;

/// Changes the position, unless it has already failed.
unsafe fn seek<K: Kind>(
    this: *mut Ostream<K>,
    mut body: impl FnMut(*mut Buffer<K>) -> Position,
) -> Position {
    let ios = ios(this);
    let mut position = Position::FAILED;
    guarded(this, |_| {
        if !ios::fail(ios.cast()) {
            attempt(ios, || position = body((*ios).buffer));
        }
    });
    position
}

unsafe fn seek_or_fail<K: Kind>(
    this: *mut Ostream<K>,
    mut body: impl FnMut(*mut Buffer<K>) -> Position,
) -> *mut Ostream<K> {
    let ios = ios(this);
    guarded(this, |_| {
        if !ios::fail(ios.cast()) {
            let mut state = 0;
            attempt(ios, || {
                if body((*ios).buffer).total() == -1 {
                    state = state::FAIL;
                }
            });
            setstate(ios, state, false);
        }
    });
    this
}

//= ostream<E>::seekp(fpos<mbstate>)
pub unsafe extern "C" fn seekp<K: Kind>(
    this: *mut Ostream<K>,
    position: *mut Position,
) -> *mut Ostream<K> {
    seek_or_fail(this, |buffer| {
        let mut new = Position::FAILED;
        *streambuf::pubseekpos(buffer, &mut new, position, OUT)
    })
}
//= ostream<E>::seekp(i64,int)
pub unsafe extern "C" fn seekp_from<K: Kind>(
    this: *mut Ostream<K>,
    offset: i64,
    way: i32,
) -> *mut Ostream<K> {
    seek_or_fail(this, |buffer| {
        let mut new = Position::FAILED;
        *streambuf::pubseekoff(buffer, &mut new, offset, way, OUT)
    })
}
//= ostream<E>::tellp()
pub unsafe extern "C" fn tellp<K: Kind>(this: *mut Ostream<K>, to: *mut Position) -> *mut Position {
    const CURRENT: i32 = 1;
    to.write(seek(this, |buffer| {
        let mut new = Position::FAILED;
        *streambuf::pubseekoff(buffer, &mut new, 0, CURRENT, OUT)
    }));
    to
}
