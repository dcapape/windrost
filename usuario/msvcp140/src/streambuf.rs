//! `std::basic_streambuf`: where a stream reads from and writes to. This one, the base, has
//! neither end; it only keeps the two areas in memory and calls the functions of its table when
//! they run out.

use crate::kind::{Int, Kind};
use crate::locale::Locale;
use crate::throw::boxed;
use core::ptr;

/// The pointers with `_at` lead to the ones used. They are its own except with files, which use
/// those of the `FILE`.
#[repr(C)]
pub struct Buffer<K: Kind> {
    pub table: *const usize,
    pub get_first: *mut K::E,
    pub put_first: *mut K::E,
    get_first_at: *mut *mut K::E,
    put_first_at: *mut *mut K::E,
    get_next: *mut K::E,
    put_next: *mut K::E,
    get_next_at: *mut *mut K::E,
    put_next_at: *mut *mut K::E,
    get_count: i32,
    put_count: i32,
    get_count_at: *mut i32,
    put_count_at: *mut i32,
    pub locale: *mut Locale,
}

/// `std::fpos`: a position in bytes, that of the C library, and the state of the conversion.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Position {
    pub offset: i64,
    pub file: i64,
    pub state: crate::crt::State,
}

impl Position {
    pub const FAILED: Self = Self::at(-1);

    pub const fn at(offset: i64) -> Self {
        let state = crate::crt::State {
            wide: 0,
            byte: 0,
            state: 0,
        };
        Self {
            offset,
            file: 0,
            state,
        }
    }

    pub fn total(&self) -> i64 {
        self.offset + self.file
    }
}

/// Positions in its table.
mod slot {
    pub const LOCK: usize = 1;
    pub const UNLOCK: usize = 2;
    pub const OVERFLOW: usize = 3;
    pub const PBACKFAIL: usize = 4;
    pub const SHOWMANYC: usize = 5;
    pub const UNDERFLOW: usize = 6;
    pub const UFLOW: usize = 7;
    pub const XSGETN: usize = 8;
    pub const XSPUTN: usize = 9;
    pub const SEEKOFF: usize = 10;
    pub const SEEKPOS: usize = 11;
    pub const SETBUF: usize = 12;
    pub const SYNC: usize = 13;
    pub const IMBUE: usize = 14;
}

/// Calls a function of the table of an object.
#[macro_export]
macro_rules! call_virtual {
    ($this:expr, $slot:expr, fn($($type:ty),*) $(-> $result:ty)?, $($value:expr),*) => {{
        let this = $this;
        let function = *(*this).table.add($slot);
        let function: unsafe extern "C" fn(*mut _, $($type),*) $(-> $result)? =
            core::mem::transmute(function);
        function(this, $($value),*)
    }};
}

impl<K: Kind> Buffer<K> {
    pub unsafe fn get_first(this: *mut Self) -> *mut K::E {
        *(*this).get_first_at
    }
    pub unsafe fn get_next(this: *mut Self) -> *mut K::E {
        *(*this).get_next_at
    }
    pub unsafe fn get_end(this: *mut Self) -> *mut K::E {
        (*(*this).get_next_at).wrapping_offset(*(*this).get_count_at as isize)
    }
    pub unsafe fn put_first(this: *mut Self) -> *mut K::E {
        *(*this).put_first_at
    }
    pub unsafe fn put_next(this: *mut Self) -> *mut K::E {
        *(*this).put_next_at
    }
    pub unsafe fn put_end(this: *mut Self) -> *mut K::E {
        (*(*this).put_next_at).wrapping_offset(*(*this).put_count_at as isize)
    }

    /// How much is left to read without asking for more.
    pub unsafe fn available(this: *mut Self) -> i64 {
        if Self::get_next(this).is_null() {
            0
        } else {
            *(*this).get_count_at as i64
        }
    }
    /// How much room is left to write.
    pub unsafe fn room(this: *mut Self) -> i64 {
        if Self::put_next(this).is_null() {
            0
        } else {
            *(*this).put_count_at as i64
        }
    }

    pub unsafe fn advance_get(this: *mut Self, count: i32) {
        *(*this).get_count_at -= count;
        *(*this).get_next_at = (*(*this).get_next_at).wrapping_offset(count as isize);
    }
    pub unsafe fn advance_put(this: *mut Self, count: i32) {
        *(*this).put_count_at -= count;
        *(*this).put_next_at = (*(*this).put_next_at).wrapping_offset(count as isize);
    }

    /// Takes a character that is known to be there.
    pub unsafe fn take(this: *mut Self) -> K::E {
        let elem = *Self::get_next(this);
        Self::advance_get(this, 1);
        elem
    }
    pub unsafe fn store(this: *mut Self, elem: K::E) {
        *Self::put_next(this) = elem;
        Self::advance_put(this, 1);
    }

    pub unsafe fn set_get(this: *mut Self, first: *mut K::E, next: *mut K::E, end: *mut K::E) {
        *(*this).get_first_at = first;
        *(*this).get_next_at = next;
        *(*this).get_count_at = distance(next, end);
    }
    pub unsafe fn set_put(this: *mut Self, first: *mut K::E, next: *mut K::E, end: *mut K::E) {
        *(*this).put_first_at = first;
        *(*this).put_next_at = next;
        *(*this).put_count_at = distance(next, end);
    }

    // --- The functions of the table ---

    pub unsafe fn lock(this: *mut Self) {
        call_virtual!(this, slot::LOCK, fn(),)
    }
    pub unsafe fn unlock(this: *mut Self) {
        call_virtual!(this, slot::UNLOCK, fn(),)
    }
    pub unsafe fn overflow(this: *mut Self, int: K::I) -> K::I {
        call_virtual!(this, slot::OVERFLOW, fn(K::I) -> K::I, int)
    }
    pub unsafe fn pbackfail(this: *mut Self, int: K::I) -> K::I {
        call_virtual!(this, slot::PBACKFAIL, fn(K::I) -> K::I, int)
    }
    pub unsafe fn underflow(this: *mut Self) -> K::I {
        call_virtual!(this, slot::UNDERFLOW, fn() -> K::I,)
    }
    pub unsafe fn uflow(this: *mut Self) -> K::I {
        call_virtual!(this, slot::UFLOW, fn() -> K::I,)
    }
}

/// From one address to the other, in elements. One of the two can be null.
fn distance<E>(from: *mut E, to: *mut E) -> i32 {
    (to.addr() as isize - from.addr() as isize) as i32 / size_of::<E>() as i32
}

// --- Make and unmake ---

/// Starts with no areas, and with the pointers leading to its own.
//= sbuf<E>::_Init()
pub unsafe extern "C" fn init<K: Kind>(this: *mut Buffer<K>) {
    (*this).get_first_at = &raw mut (*this).get_first;
    (*this).put_first_at = &raw mut (*this).put_first;
    (*this).get_next_at = &raw mut (*this).get_next;
    (*this).put_next_at = &raw mut (*this).put_next;
    (*this).get_count_at = &raw mut (*this).get_count;
    (*this).put_count_at = &raw mut (*this).put_count;
    setp(this, ptr::null_mut(), ptr::null_mut());
    setg(this, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
}

//= sbuf<E>::_Init(E**,E**,int*,E**,E**,int*)
pub unsafe extern "C" fn init_with<K: Kind>(
    this: *mut Buffer<K>,
    get_first: *mut *mut K::E,
    get_next: *mut *mut K::E,
    get_count: *mut i32,
    put_first: *mut *mut K::E,
    put_next: *mut *mut K::E,
    put_count: *mut i32,
) {
    (*this).get_first_at = get_first;
    (*this).put_first_at = put_first;
    (*this).get_next_at = get_next;
    (*this).put_next_at = put_next;
    (*this).get_count_at = get_count;
    (*this).put_count_at = put_count;
}

//= sbuf<E>::ctor()
pub unsafe extern "C" fn ctor<K: Kind>(this: *mut Buffer<K>) -> *mut Buffer<K> {
    this.write(core::mem::zeroed());
    (*this).table = K::tables().vt_sbuf.table();
    (*this).locale = boxed(Locale::current());
    init(this);
    this
}

//= sbuf<E>::ctor(_Uninitialized)
pub unsafe extern "C" fn ctor_nothing<K: Kind>(
    this: *mut Buffer<K>,
    _nothing: i32,
) -> *mut Buffer<K> {
    this.write(core::mem::zeroed());
    (*this).table = K::tables().vt_sbuf.table();
    this
}

//= sbuf<E>::ctor(const sbuf<E>&)
pub unsafe extern "C" fn ctor_copy<K: Kind>(
    this: *mut Buffer<K>,
    from: *mut Buffer<K>,
) -> *mut Buffer<K> {
    this.write(core::mem::zeroed());
    (*this).table = K::tables().vt_sbuf.table();
    (*this).locale = boxed((*(*from).locale).clone());
    init(this);
    copy_areas(this, from);
    this
}

unsafe fn copy_areas<K: Kind>(this: *mut Buffer<K>, from: *mut Buffer<K>) {
    type B<K> = Buffer<K>;
    B::set_put(
        this,
        B::put_first(from),
        B::put_next(from),
        B::put_end(from),
    );
    B::set_get(
        this,
        B::get_first(from),
        B::get_next(from),
        B::get_end(from),
    );
}

//= sbuf<E>::operator=(const sbuf<E>&)
pub unsafe extern "C" fn assign<K: Kind>(
    this: *mut Buffer<K>,
    from: *mut Buffer<K>,
) -> *mut Buffer<K> {
    if !ptr::eq(this, from) {
        copy_areas(this, from);
        let mut old = Locale::NONE;
        pubimbue(this, &mut old, (*from).locale);
    }
    this
}

//= sbuf<E>::swap(sbuf<E>&)
pub unsafe extern "C" fn swap<K: Kind>(this: *mut Buffer<K>, other: *mut Buffer<K>) {
    type B<K> = Buffer<K>;
    if ptr::eq(this, other) {
        return;
    }
    let put = (B::put_first(this), B::put_next(this), B::put_end(this));
    let get = (B::get_first(this), B::get_next(this), B::get_end(this));
    copy_areas(this, other);
    B::set_put(other, put.0, put.1, put.2);
    B::set_get(other, get.0, get.1, get.2);
    ptr::swap(&raw mut (*this).locale, &raw mut (*other).locale);
}

//= sbuf<E>::dtor()
pub unsafe extern "C" fn dtor<K: Kind>(this: *mut Buffer<K>) {
    (*this).table = K::tables().vt_sbuf.table();
    Locale::delete((*this).locale);
}

//= @sbuf<E>::delete
pub unsafe extern "C" fn delete<K: Kind>(this: *mut Buffer<K>, flags: u32) -> *mut Buffer<K> {
    dtor(this);
    if flags & 1 != 0 {
        crate::crt::free(this.cast());
    }
    this
}

// --- The areas ---

//= sbuf<E>::eback()
pub unsafe extern "C" fn eback<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    Buffer::get_first(this)
}
//= sbuf<E>::gptr()
pub unsafe extern "C" fn gptr<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    Buffer::get_next(this)
}
//= sbuf<E>::egptr()
pub unsafe extern "C" fn egptr<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    Buffer::get_end(this)
}
//= sbuf<E>::pbase()
pub unsafe extern "C" fn pbase<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    Buffer::put_first(this)
}
//= sbuf<E>::pptr()
pub unsafe extern "C" fn pptr<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    Buffer::put_next(this)
}
//= sbuf<E>::epptr()
pub unsafe extern "C" fn epptr<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    Buffer::put_end(this)
}
//= sbuf<E>::gbump(int)
pub unsafe extern "C" fn gbump<K: Kind>(this: *mut Buffer<K>, count: i32) {
    Buffer::advance_get(this, count);
}
//= sbuf<E>::pbump(int)
pub unsafe extern "C" fn pbump<K: Kind>(this: *mut Buffer<K>, count: i32) {
    Buffer::advance_put(this, count);
}
//= sbuf<E>::setg(E*,E*,E*)
pub unsafe extern "C" fn setg<K: Kind>(
    this: *mut Buffer<K>,
    first: *mut K::E,
    next: *mut K::E,
    end: *mut K::E,
) {
    Buffer::set_get(this, first, next, end);
}
//= sbuf<E>::setp(E*,E*)
pub unsafe extern "C" fn setp<K: Kind>(this: *mut Buffer<K>, first: *mut K::E, end: *mut K::E) {
    Buffer::set_put(this, first, first, end);
}
//= sbuf<E>::setp(E*,E*,E*)
pub unsafe extern "C" fn setp_next<K: Kind>(
    this: *mut Buffer<K>,
    first: *mut K::E,
    next: *mut K::E,
    end: *mut K::E,
) {
    Buffer::set_put(this, first, next, end);
}
//= sbuf<E>::_Gndec()
pub unsafe extern "C" fn gndec<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    Buffer::advance_get(this, -1);
    Buffer::get_next(this)
}
//= sbuf<E>::_Gninc()
pub unsafe extern "C" fn gninc<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    let at = Buffer::get_next(this);
    Buffer::advance_get(this, 1);
    at
}
//= sbuf<E>::_Gnpreinc()
pub unsafe extern "C" fn gnpreinc<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    Buffer::advance_get(this, 1);
    Buffer::get_next(this)
}
//= sbuf<E>::_Pninc()
pub unsafe extern "C" fn pninc<K: Kind>(this: *mut Buffer<K>) -> *mut K::E {
    let at = Buffer::put_next(this);
    Buffer::advance_put(this, 1);
    at
}
//= sbuf<E>::_Gnavail()
pub unsafe extern "C" fn gnavail<K: Kind>(this: *mut Buffer<K>) -> i64 {
    Buffer::available(this)
}
//= sbuf<E>::_Pnavail()
pub unsafe extern "C" fn pnavail<K: Kind>(this: *mut Buffer<K>) -> i64 {
    Buffer::room(this)
}

// --- What the streams call ---

//= sbuf<E>::pubseekoff(i64,int,int) | sbuf<E>::pubseekoff(i64,uint,uint)
pub unsafe extern "C" fn pubseekoff<K: Kind>(
    this: *mut Buffer<K>,
    to: *mut Position,
    offset: i64,
    way: i32,
    mode: i32,
) -> *mut Position {
    type P = *mut Position;
    let slot = slot::SEEKOFF;
    call_virtual!(this, slot, fn(P, i64, i32, i32) -> P, to, offset, way, mode)
}

//= sbuf<E>::pubseekpos(fpos<mbstate>,int) | sbuf<E>::pubseekpos(fpos<mbstate>,uint)
pub unsafe extern "C" fn pubseekpos<K: Kind>(
    this: *mut Buffer<K>,
    to: *mut Position,
    position: *mut Position,
    mode: i32,
) -> *mut Position {
    type P = *mut Position;
    let mut position = *position;
    call_virtual!(
        this,
        slot::SEEKPOS,
        fn(P, P, i32) -> P,
        to,
        &mut position,
        mode
    )
}

//= sbuf<E>::pubsetbuf(E*,i64)
pub unsafe extern "C" fn pubsetbuf<K: Kind>(
    this: *mut Buffer<K>,
    buffer: *mut K::E,
    count: i64,
) -> *mut Buffer<K> {
    call_virtual!(
        this,
        slot::SETBUF,
        fn(*mut K::E, i64) -> *mut Buffer<K>,
        buffer,
        count
    )
}

//= sbuf<E>::pubimbue(const locale&)
pub unsafe extern "C" fn pubimbue<K: Kind>(
    this: *mut Buffer<K>,
    to: *mut Locale,
    locale: *const Locale,
) -> *mut Locale {
    to.write((*(*this).locale).clone());
    call_virtual!(this, slot::IMBUE, fn(*const Locale), locale);
    *(*this).locale = (*locale).clone();
    to
}

//= sbuf<E>::getloc()
pub unsafe extern "C" fn getloc<K: Kind>(this: *mut Buffer<K>, to: *mut Locale) -> *mut Locale {
    to.write((*(*this).locale).clone());
    to
}

//= sbuf<E>::in_avail()
pub unsafe extern "C" fn in_avail<K: Kind>(this: *mut Buffer<K>) -> i64 {
    match Buffer::available(this) {
        count @ 1.. => count,
        _ => call_virtual!(this, slot::SHOWMANYC, fn() -> i64,),
    }
}

//= sbuf<E>::pubsync()
pub unsafe extern "C" fn pubsync<K: Kind>(this: *mut Buffer<K>) -> i32 {
    call_virtual!(this, slot::SYNC, fn() -> i32,)
}

//= sbuf<E>::sbumpc()
pub unsafe extern "C" fn sbumpc<K: Kind>(this: *mut Buffer<K>) -> K::I {
    if Buffer::available(this) > 0 {
        K::int(Buffer::take(this))
    } else {
        Buffer::uflow(this)
    }
}

//= sbuf<E>::sgetc()
pub unsafe extern "C" fn sgetc<K: Kind>(this: *mut Buffer<K>) -> K::I {
    if Buffer::available(this) > 0 {
        K::int(*Buffer::get_next(this))
    } else {
        Buffer::underflow(this)
    }
}

//= sbuf<E>::sgetn(E*,i64)
pub unsafe extern "C" fn sgetn<K: Kind>(this: *mut Buffer<K>, to: *mut K::E, count: i64) -> i64 {
    call_virtual!(this, slot::XSGETN, fn(*mut K::E, i64) -> i64, to, count)
}

//= sbuf<E>::snextc()
pub unsafe extern "C" fn snextc<K: Kind>(this: *mut Buffer<K>) -> K::I {
    if Buffer::available(this) > 1 {
        Buffer::advance_get(this, 1);
        return K::int(*Buffer::get_next(this));
    }
    if sbumpc(this) == K::I::EOF {
        K::I::EOF
    } else {
        sgetc(this)
    }
}

unsafe fn can_go_back<K: Kind>(this: *mut Buffer<K>) -> bool {
    let next = Buffer::get_next(this);
    !next.is_null() && Buffer::get_first(this) < next
}

//= sbuf<E>::sputbackc(E)
pub unsafe extern "C" fn sputbackc<K: Kind>(this: *mut Buffer<K>, elem: K::E) -> K::I {
    if can_go_back(this) && *Buffer::get_next(this).sub(1) == elem {
        return K::int(*gndec(this));
    }
    Buffer::pbackfail(this, K::int(elem))
}

//= sbuf<E>::sungetc()
pub unsafe extern "C" fn sungetc<K: Kind>(this: *mut Buffer<K>) -> K::I {
    if can_go_back(this) {
        K::int(*gndec(this))
    } else {
        Buffer::pbackfail(this, K::I::EOF)
    }
}

//= sbuf<E>::stossc()
pub unsafe extern "C" fn stossc<K: Kind>(this: *mut Buffer<K>) {
    if Buffer::available(this) > 0 {
        Buffer::advance_get(this, 1);
    } else {
        Buffer::uflow(this);
    }
}

//= sbuf<E>::sputc(E)
pub unsafe extern "C" fn sputc<K: Kind>(this: *mut Buffer<K>, elem: K::E) -> K::I {
    if Buffer::room(this) > 0 {
        Buffer::store(this, elem);
        K::int(elem)
    } else {
        Buffer::overflow(this, K::int(elem))
    }
}

//= sbuf<E>::sputn(const E*,i64)
pub unsafe extern "C" fn sputn<K: Kind>(
    this: *mut Buffer<K>,
    from: *const K::E,
    count: i64,
) -> i64 {
    call_virtual!(this, slot::XSPUTN, fn(*const K::E, i64) -> i64, from, count)
}

// --- What its table has ---

//= sbuf<E>::_Lock() | sbuf<E>::_Unlock()
pub extern "C" fn base_lock<K: Kind>(_this: *mut Buffer<K>) {}

//= sbuf<E>::overflow(int) | sbuf<E>::overflow(ushort) | sbuf<E>::overflow(E)
//= sbuf<E>::pbackfail(int) | sbuf<E>::pbackfail(ushort) | sbuf<E>::pbackfail(E)
pub extern "C" fn base_fail<K: Kind>(_this: *mut Buffer<K>, _int: K::I) -> K::I {
    K::I::EOF
}

//= sbuf<E>::underflow()
pub extern "C" fn base_underflow<K: Kind>(_this: *mut Buffer<K>) -> K::I {
    K::I::EOF
}

//= sbuf<E>::showmanyc()
pub extern "C" fn base_showmanyc<K: Kind>(_this: *mut Buffer<K>) -> i64 {
    0
}

//= sbuf<E>::sync()
pub extern "C" fn base_sync<K: Kind>(_this: *mut Buffer<K>) -> i32 {
    0
}

//= sbuf<E>::imbue(const locale&)
pub extern "C" fn base_imbue<K: Kind>(_this: *mut Buffer<K>, _locale: *const Locale) {}

//= sbuf<E>::setbuf(E*,i64)
pub extern "C" fn base_setbuf<K: Kind>(
    this: *mut Buffer<K>,
    _buffer: *mut K::E,
    _count: i64,
) -> *mut Buffer<K> {
    this
}

//= sbuf<E>::uflow()
pub unsafe extern "C" fn base_uflow<K: Kind>(this: *mut Buffer<K>) -> K::I {
    if Buffer::underflow(this) == K::I::EOF {
        K::I::EOF
    } else {
        K::int(Buffer::take(this))
    }
}

//= sbuf<E>::xsgetn(E*,i64)
pub unsafe extern "C" fn base_xsgetn<K: Kind>(
    this: *mut Buffer<K>,
    to: *mut K::E,
    count: i64,
) -> i64 {
    let mut done = 0;
    while done < count {
        let size = Buffer::available(this).min(count - done);
        if size > 0 {
            ptr::copy_nonoverlapping(Buffer::get_next(this), to.add(done as usize), size as usize);
            Buffer::advance_get(this, size as i32);
            done += size;
            continue;
        }
        let next = Buffer::uflow(this);
        if next == K::I::EOF {
            break;
        }
        *to.add(done as usize) = K::of(next);
        done += 1;
    }
    done.max(0)
}

//= sbuf<E>::xsputn(const E*,i64)
pub unsafe extern "C" fn base_xsputn<K: Kind>(
    this: *mut Buffer<K>,
    from: *const K::E,
    count: i64,
) -> i64 {
    let mut done = 0;
    while done < count {
        let from = from.add(done as usize);
        let size = Buffer::room(this).min(count - done);
        if size > 0 {
            ptr::copy_nonoverlapping(from, Buffer::put_next(this), size as usize);
            Buffer::advance_put(this, size as i32);
            done += size;
            continue;
        }
        if Buffer::overflow(this, K::int(*from)) == K::I::EOF {
            break;
        }
        done += 1;
    }
    done
}

//= sbuf<E>::seekoff(i64,int,int)
pub unsafe extern "C" fn base_seekoff<K: Kind>(
    _this: *mut Buffer<K>,
    to: *mut Position,
    _offset: i64,
    _way: i32,
    _mode: i32,
) -> *mut Position {
    to.write(Position::FAILED);
    to
}

//= sbuf<E>::seekpos(fpos<mbstate>,int)
pub unsafe extern "C" fn base_seekpos<K: Kind>(
    _this: *mut Buffer<K>,
    to: *mut Position,
    _position: *mut Position,
    _mode: i32,
) -> *mut Position {
    to.write(Position::FAILED);
    to
}
