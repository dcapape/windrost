//! `std::basic_filebuf`: the buffer of a file of the C library. The programs have their own copy;
//! the one here is only for the standard streams, which are always open.
//!
//! Adapted from `<fstream>` and `fiopen.cpp` of Microsoft's standard library.

use crate::codecvt::{self, Codecvt, result};
use crate::crt::*;
use crate::kind::{Elem, Int, Kind};
use crate::locale::Locale;
use crate::streambuf::{self, Buffer, Position};
use crate::text::Text;
use core::ptr;

#[repr(C)]
pub struct FileBuffer<K: Kind> {
    buffer: Buffer<K>,
    /// Null if there is nothing to convert.
    codecvt: *mut Codecvt<K>,
    /// The character put back when it does not fit in the file.
    back: K::E,
    has_written: bool,
    state: State,
    file: *mut File,
    /// The area to read while `back` is the one in use.
    saved_first: *mut K::E,
    saved_end: *mut K::E,
}

type This<K> = *mut FileBuffer<K>;

unsafe fn base<K: Kind>(this: This<K>) -> *mut Buffer<K> {
    this.cast()
}

pub unsafe fn ctor<K: Kind>(this: This<K>, file: *mut File) {
    streambuf::ctor(base(this));
    (*this).buffer.table = K::tables().vt_filebuf.table();
    init(this, file);
}

/// The `char` ones use the buffer of the file itself.
unsafe fn init<K: Kind>(this: This<K>, file: *mut File) {
    (*this).has_written = false;
    streambuf::init(base(this));
    if !file.is_null() && !K::WIDE {
        let (mut first, mut next, mut count) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        _get_stream_buffer_pointers(file, &mut first, &mut next, &mut count);
        let (first, next) = (first.cast(), next.cast());
        streambuf::init_with(base(this), first, next, count, first, next, count);
    }
    (*this).file = file;
    (*this).state = State::default();
    (*this).codecvt = ptr::null_mut();
}

unsafe fn set_codecvt<K: Kind>(this: This<K>, codecvt: *mut Codecvt<K>) {
    if Codecvt::always_noconv(codecvt) {
        (*this).codecvt = ptr::null_mut();
    } else {
        (*this).codecvt = codecvt;
        streambuf::init(base(this));
    }
}

unsafe fn uses_back<K: Kind>(this: This<K>) -> bool {
    ptr::eq(Buffer::get_first(base(this)), &raw const (*this).back)
}
unsafe fn leave_back<K: Kind>(this: This<K>) {
    if uses_back(this) {
        let first = (*this).saved_first;
        Buffer::set_get(base(this), first, first, (*this).saved_end);
    }
}
unsafe fn enter_back<K: Kind>(this: This<K>) {
    if !uses_back(this) {
        (*this).saved_first = Buffer::get_first(base(this));
        (*this).saved_end = Buffer::get_end(base(this));
    }
    let back = &raw mut (*this).back;
    Buffer::set_get(base(this), back, back, back.add(1));
}

unsafe fn write_elem<K: Kind>(this: This<K>, elem: K::E) -> bool {
    if K::WIDE {
        fputwc(elem.code() as u16, (*this).file) != u16::MAX
    } else {
        fputc(elem.code() as i32, (*this).file) != -1
    }
}
unsafe fn read_elem<K: Kind>(this: This<K>) -> K::I {
    if K::WIDE {
        K::I::new(fgetwc((*this).file) as u32)
    } else {
        K::I::new(fgetc((*this).file) as u32)
    }
}
unsafe fn write_bytes(file: *mut File, bytes: &[u8]) -> bool {
    bytes.is_empty() || fwrite(bytes.as_ptr(), 1, bytes.len(), file) == bytes.len()
}

/// Leaves the file as if nothing were half converted.
unsafe fn finish_writing<K: Kind>(this: This<K>) -> bool {
    if (*this).codecvt.is_null() || !(*this).has_written {
        return true;
    }
    if Buffer::overflow(base(this), K::I::EOF) == K::I::EOF {
        return false;
    }
    let mut bytes = [0; 32];
    let range = bytes.as_mut_ptr_range();
    let mut end = range.start;
    let codecvt = (*this).codecvt.cast();
    let result = codecvt::unshift(
        codecvt,
        &raw mut (*this).state,
        range.start,
        range.end,
        &mut end,
    );
    match result {
        result::OK | result::PARTIAL => {
            (*this).has_written = result != result::OK;
            let count = end.offset_from(range.start) as usize;
            write_bytes((*this).file, &bytes[..count]) && !(*this).has_written
        }
        result::NOTHING => {
            (*this).has_written = false;
            true
        }
        _ => false,
    }
}

// --- Its table ---

//= @filebuf<E>::delete
pub unsafe extern "C" fn delete<K: Kind>(this: This<K>, flags: u32) -> This<K> {
    if !(*this).file.is_null() {
        leave_back(this);
    }
    streambuf::dtor(base(this));
    if flags & 1 != 0 {
        free(this.cast());
    }
    this
}
//= @filebuf<E>::_Lock
pub unsafe extern "C" fn lock<K: Kind>(this: This<K>) {
    if !(*this).file.is_null() {
        _lock_file((*this).file);
    }
}
//= @filebuf<E>::_Unlock
pub unsafe extern "C" fn unlock<K: Kind>(this: This<K>) {
    if !(*this).file.is_null() {
        _unlock_file((*this).file);
    }
}

//= @filebuf<E>::overflow
pub unsafe extern "C" fn overflow<K: Kind>(this: This<K>, int: K::I) -> K::I {
    let buffer = base(this);
    if int == K::I::EOF {
        return K::not_eof(int);
    }
    let elem = K::of(int);
    if Buffer::room(buffer) > 0 {
        Buffer::store(buffer, elem);
        return int;
    }
    if (*this).file.is_null() {
        return K::I::EOF;
    }
    leave_back(this);
    if (*this).codecvt.is_null() {
        return if write_elem(this, elem) {
            int
        } else {
            K::I::EOF
        };
    }
    let mut bytes = [0; 32];
    let range = bytes.as_mut_ptr_range();
    let mut end = range.start;
    let first = (&raw const elem).cast::<u8>();
    let last = (&raw const elem).add(1).cast();
    let mut next = first;
    let result = codecvt::convert_out(
        (*this).codecvt.cast(),
        &raw mut (*this).state,
        first,
        last,
        &mut next,
        range.start,
        range.end,
        &mut end,
    );
    let is_good = match result {
        result::OK | result::PARTIAL => {
            let count = end.offset_from(range.start) as usize;
            let is_written = write_bytes((*this).file, &bytes[..count]);
            (*this).has_written |= is_written;
            is_written && next != first
        }
        result::NOTHING => write_elem(this, elem),
        _ => false,
    };
    if is_good { int } else { K::I::EOF }
}

//= @filebuf<E>::pbackfail
pub unsafe extern "C" fn pbackfail<K: Kind>(this: This<K>, int: K::I) -> K::I {
    let buffer = base(this);
    let next = Buffer::get_next(buffer);
    let can_go_back = !next.is_null() && Buffer::get_first(buffer) < next;
    if can_go_back && (int == K::I::EOF || K::int(*next.sub(1)) == int) {
        streambuf::gndec(buffer);
        return K::not_eof(int);
    }
    if (*this).file.is_null() || int == K::I::EOF {
        return K::I::EOF;
    }
    if (*this).codecvt.is_null() {
        let is_back = if K::WIDE {
            ungetwc(int.code() as u16, (*this).file) != u16::MAX
        } else {
            ungetc(int.code() as u8 as i32, (*this).file) != -1
        };
        if is_back {
            return int;
        }
    }
    if ptr::eq(next, &raw const (*this).back) {
        return K::I::EOF;
    }
    (*this).back = K::of(int);
    enter_back(this);
    int
}

//= @filebuf<E>::underflow
pub unsafe extern "C" fn underflow<K: Kind>(this: This<K>) -> K::I {
    let buffer = base(this);
    if Buffer::available(buffer) > 0 {
        return K::int(*Buffer::get_next(buffer));
    }
    let next = Buffer::uflow(buffer);
    if next != K::I::EOF {
        Buffer::pbackfail(buffer, next);
    }
    next
}

//= @filebuf<E>::uflow
pub unsafe extern "C" fn uflow<K: Kind>(this: This<K>) -> K::I {
    let buffer = base(this);
    if Buffer::available(buffer) > 0 {
        return K::int(Buffer::take(buffer));
    }
    let file = (*this).file;
    if file.is_null() {
        return K::I::EOF;
    }
    leave_back(this);
    if (*this).codecvt.is_null() {
        return read_elem(this);
    }
    let mut bytes = Text::<u8>::new();
    loop {
        let byte = fgetc(file);
        if byte == -1 {
            return K::I::EOF;
        }
        bytes.push(byte as u8);
        let mut elem = K::E::default();
        let first = (&raw mut elem).cast::<u8>();
        let last = (&raw mut elem).add(1).cast();
        let mut end = first;
        let range = bytes.slice().as_ptr_range();
        let mut next = range.start;
        let result = codecvt::convert_in(
            (*this).codecvt.cast(),
            &raw mut (*this).state,
            range.start,
            range.end,
            &mut next,
            first,
            last,
            &mut end,
        );
        match result {
            result::OK | result::PARTIAL => {
                let used = next.offset_from(range.start) as usize;
                if end != first {
                    for &byte in bytes.slice()[used..].iter().rev() {
                        ungetc(byte as i32, file);
                    }
                    return K::int(elem);
                }
                bytes.skip(used);
            }
            result::NOTHING => return K::I::new(bytes.slice()[0] as u32),
            _ => return K::I::EOF,
        }
    }
}

//= @filebuf<E>::xsgetn
pub unsafe extern "C" fn xsgetn<K: Kind>(this: This<K>, to: *mut K::E, count: i64) -> i64 {
    let buffer = base(this);
    if K::WIDE || !(*this).codecvt.is_null() {
        return streambuf::base_xsgetn(buffer, to, count);
    }
    let mut done = Buffer::available(buffer).min(count).max(0);
    if done > 0 {
        ptr::copy_nonoverlapping(Buffer::get_next(buffer), to, done as usize);
        Buffer::advance_get(buffer, done as i32);
    }
    if done < count && !(*this).file.is_null() {
        /// From a console it returns what there is, so it is not asked for everything at once.
        const MOST: i64 = 4095;
        leave_back(this);
        while done < count {
            let size = (count - done).min(MOST) as usize;
            let read = fread(to.add(done as usize).cast(), 1, size, (*this).file);
            done += read as i64;
            if read != size {
                break;
            }
        }
    }
    done
}

//= @filebuf<E>::xsputn
pub unsafe extern "C" fn xsputn<K: Kind>(this: This<K>, from: *const K::E, count: i64) -> i64 {
    let buffer = base(this);
    if K::WIDE || !(*this).codecvt.is_null() {
        return streambuf::base_xsputn(buffer, from, count);
    }
    let mut done = Buffer::room(buffer).min(count).max(0);
    if done > 0 {
        ptr::copy_nonoverlapping(from, Buffer::put_next(buffer), done as usize);
        Buffer::advance_put(buffer, done as i32);
    }
    if done < count && !(*this).file.is_null() {
        let from = from.add(done as usize).cast();
        done += fwrite(from, 1, (count - done) as usize, (*this).file) as i64;
    }
    done
}

//= @filebuf<E>::seekoff
pub unsafe extern "C" fn seekoff<K: Kind>(
    this: This<K>,
    to: *mut Position,
    mut offset: i64,
    way: i32,
    _mode: i32,
) -> *mut Position {
    const CURRENT: i32 = 1;
    let next = Buffer::get_next(base(this));
    let is_back = ptr::eq(next, &raw const (*this).back);
    if is_back && way == CURRENT && (*this).codecvt.is_null() {
        offset -= size_of::<K::E>() as i64;
    }
    to.write(Position::FAILED);
    let file = (*this).file;
    if file.is_null() || !finish_writing(this) {
        return to;
    }
    let mut position = 0;
    let moves = offset != 0 || way != CURRENT;
    if (moves && _fseeki64(file, offset, way) != 0) || fgetpos(file, &mut position) != 0 {
        return to;
    }
    leave_back(this);
    *to = Position {
        offset: position,
        file: 0,
        state: (*this).state,
    };
    to
}

//= @filebuf<E>::seekpos
pub unsafe extern "C" fn seekpos<K: Kind>(
    this: This<K>,
    to: *mut Position,
    position: *const Position,
    _mode: i32,
) -> *mut Position {
    let place = (*position).total();
    let state = (*position).state;
    to.write(Position::FAILED);
    let file = (*this).file;
    if !file.is_null() && finish_writing(this) && fsetpos(file, &place) == 0 {
        (*this).state = state;
        leave_back(this);
        *to = Position {
            offset: place,
            file: 0,
            state,
        };
    }
    to
}

//= @filebuf<E>::setbuf
pub unsafe extern "C" fn setbuf<K: Kind>(
    this: This<K>,
    area: *mut K::E,
    count: i64,
) -> *mut Buffer<K> {
    const FULL: i32 = 0;
    const NONE: i32 = 4;
    let mode = if area.is_null() && count == 0 {
        NONE
    } else {
        FULL
    };
    let size = count as usize * size_of::<K::E>();
    let file = (*this).file;
    if file.is_null() || setvbuf(file, area.cast(), mode, size) != 0 {
        return ptr::null_mut();
    }
    init(this, file);
    base(this)
}

//= @filebuf<E>::sync
pub unsafe extern "C" fn sync<K: Kind>(this: This<K>) -> i32 {
    let file = (*this).file;
    if file.is_null() || Buffer::overflow(base(this), K::I::EOF) == K::I::EOF {
        return 0;
    }
    if fflush(file) >= 0 { 0 } else { -1 }
}

//= @filebuf<E>::imbue
pub unsafe extern "C" fn imbue<K: Kind>(this: This<K>, locale: *const Locale) {
    set_codecvt(this, (*locale).facet::<Codecvt<K>>().cast());
}

// --- `_Fiopen` ---

/// The ways of opening that exist, with how the C library writes them.
const MODES: [(i32, &[u8; 4]); 20] = {
    use mode::*;
    [
        (IN, b"r\0\0\0"),
        (OUT, b"w\0\0\0"),
        (OUT | TRUNC, b"w\0\0\0"),
        (OUT | APP, b"a\0\0\0"),
        (IN | BINARY, b"rb\0\0"),
        (OUT | BINARY, b"wb\0\0"),
        (OUT | TRUNC | BINARY, b"wb\0\0"),
        (OUT | APP | BINARY, b"ab\0\0"),
        (IN | OUT, b"r+\0\0"),
        (IN | OUT | TRUNC, b"w+\0\0"),
        (IN | OUT | APP, b"a+\0\0"),
        (IN | OUT | BINARY, b"r+b\0"),
        (IN | OUT | TRUNC | BINARY, b"w+b\0"),
        (IN | OUT | APP | BINARY, b"a+b\0"),
        (OUT | NOREPLACE, b"wx\0\0"),
        (OUT | TRUNC | NOREPLACE, b"wx\0\0"),
        (IN | OUT | TRUNC | NOREPLACE, b"w+x\0"),
        (OUT | BINARY | NOREPLACE, b"wbx\0"),
        (OUT | BINARY | TRUNC | NOREPLACE, b"wbx\0"),
        (IN | OUT | TRUNC | BINARY | NOREPLACE, b"w+bx"),
    ]
};

mod mode {
    pub const IN: i32 = 1;
    pub const OUT: i32 = 2;
    pub const ATE: i32 = 4;
    pub const APP: i32 = 8;
    pub const TRUNC: i32 = 0x10;
    pub const BINARY: i32 = 0x20;
    pub const NOCREATE: i32 = 0x40;
    pub const NOREPLACE: i32 = 0x80;
}

unsafe fn open_with(mode: i32, open: impl FnOnce([u8; 5]) -> *mut File) -> *mut File {
    const END: i32 = 2;
    let mut wanted = mode & !(mode::ATE | mode::NOCREATE);
    if mode & mode::NOCREATE != 0 {
        wanted |= mode::IN;
    }
    if mode & mode::APP != 0 {
        wanted |= mode::OUT;
    }
    let Some((_, letters)) = MODES.iter().find(|(mode, _)| *mode == wanted) else {
        return ptr::null_mut();
    };
    let mut text = [0; 5];
    text[..4].copy_from_slice(*letters);
    let file = open(text);
    if !file.is_null() && mode & mode::ATE != 0 && fseek(file, 0, END) != 0 {
        fclose(file);
        return ptr::null_mut();
    }
    file
}

//= _Fiopen(const char*,int,int)
pub unsafe extern "C" fn open(name: *const u8, mode: i32, share: i32) -> *mut File {
    open_with(mode, |letters| _fsopen(name, letters.as_ptr(), share))
}
//= _Fiopen(const wchar*,int,int) | _Fiopen(const ushort*,int,int)
pub unsafe extern "C" fn open_wide(name: *const u16, mode: i32, share: i32) -> *mut File {
    open_with(mode, |letters| {
        _wfsopen(name, letters.map(u16::from).as_ptr(), share)
    })
}
