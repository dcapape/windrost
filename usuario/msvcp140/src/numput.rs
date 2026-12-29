//! `std::num_put`: writes numbers. The C library formats them, and here are added what depends on
//! the locale (the decimal point and the thousands separator) and the filling up to the width.
//!
//! Adapted from `<xlocnum>` of Microsoft's standard library.

use crate::call_virtual;
use crate::crt::{__stdio_common_vsprintf, frexp, localeconv};
use crate::ctype::{Ctype, widen_many};
use crate::ios::{Base, flag};
use crate::iterator::Out;
use crate::kind::{Address, Elem, Kind};
use crate::locale::{Class, Facet, Locale, category, facet_delete};
use crate::locinfo::Info;
use crate::punct::NumPunct;
use crate::text::Text;
use crate::throw::allocate;
use core::marker::PhantomData;
use core::slice;

#[repr(C)]
pub struct NumPut<K: Kind> {
    pub table: *const usize,
    _references: u64,
    _kind: PhantomData<K>,
}

impl<K: Kind> Class for NumPut<K> {
    const CATEGORY: i32 = 4;
    fn id() -> Address {
        K::tables().id_num_put
    }
    fn saved() -> Address {
        K::tables().sv_num_put
    }
    unsafe fn new(info: *mut Info) -> *mut Facet {
        ctor(allocate(size_of::<Self>()).cast::<Self>(), info, 0).cast()
    }
}

impl<K: Kind> NumPut<K> {
    pub unsafe fn of(locale: *const Locale) -> *mut Self {
        (*locale).facet::<Self>().cast()
    }
}

//= num_put<E>::ctor(const _Locinfo&,u64)
pub unsafe extern "C" fn ctor<K: Kind>(
    this: *mut NumPut<K>,
    _info: *mut Info,
    references: usize,
) -> *mut NumPut<K> {
    ctor_classic(this, references)
}
//= num_put<E>::ctor(u64)
pub unsafe extern "C" fn ctor_classic<K: Kind>(
    this: *mut NumPut<K>,
    references: usize,
) -> *mut NumPut<K> {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_num_put.table(), references));
    this
}
//= num_put<E>::default ctor closure()
pub unsafe extern "C" fn ctor_default<K: Kind>(this: *mut NumPut<K>) {
    ctor_classic(this, 0);
}
//= num_put<E>::_Init(const _Locinfo&) | num_put<E>::dtor()
pub extern "C" fn nothing<K: Kind>(_this: *mut NumPut<K>) {}
//= @num_put<E>::delete
pub unsafe extern "C" fn delete<K: Kind>(this: *mut NumPut<K>, flags: u32) -> *mut Facet {
    facet_delete(this.cast(), flags)
}
//= static u64 num_put<E>::_Getcat(const locale::facet**,const locale*)
pub unsafe extern "C" fn getcat<K: Kind>(to: *mut *const Facet, locale: *const Locale) -> usize {
    category::<NumPut<K>>(to, locale)
}

type Ios = *mut Base;
type Dest<K> = *mut Out<K>;

/// The functions that call the table. The place of each one is the last number.
macro_rules! puts {
    ($($name:ident: $type:ty = $slot:ident $at:literal;)*) => { $(
        pub const $slot: usize = $at;
        pub unsafe extern "C" fn $name<K: Kind>(
            this: *mut NumPut<K>,
            to: Dest<K>,
            dest: Dest<K>,
            ios: Ios,
            fill: K::E,
            value: $type,
        ) -> Dest<K> {
            let mut dest = *dest;
            type D<K> = Dest<K>;
            call_virtual!(
                this, $slot, fn(D<K>, D<K>, Ios, K::E, $type) -> D<K>,
                to, &mut dest, ios, fill, value
            )
        }
    )* };
}

//= num_put<E>::put(out<E>,ios_base&,E,const void*) => put_pointer
//= num_put<E>::put(out<E>,ios_base&,E,ldouble) => put_long_double
//= num_put<E>::put(out<E>,ios_base&,E,double) => put_double
//= num_put<E>::put(out<E>,ios_base&,E,u64) => put_u64
//= num_put<E>::put(out<E>,ios_base&,E,i64) => put_i64
//= num_put<E>::put(out<E>,ios_base&,E,ulong) => put_ulong
//= num_put<E>::put(out<E>,ios_base&,E,long) => put_long
//= num_put<E>::put(out<E>,ios_base&,E,bool) => put_bool
puts! {
    put_pointer: u64 = POINTER 3;
    put_long_double: f64 = LONG_DOUBLE 4;
    put_double: f64 = DOUBLE 5;
    put_u64: u64 = U64 6;
    put_i64: i64 = I64 7;
    put_ulong: u32 = ULONG 8;
    put_long: i32 = LONG 9;
    put_bool: bool = BOOL 10;
}

/// Writes a field with its filling: before, after, or behind the first `prefix` characters.
unsafe fn field<K: Kind>(dest: &mut Out<K>, ios: Ios, fill: K::E, text: &[K::E], prefix: usize) {
    let width = (*ios).width.max(0) as usize;
    let count = width.saturating_sub(text.len());
    let (before, inside, after) = match (*ios).flags & flag::ADJUST {
        flag::LEFT => (0, 0, count),
        flag::INTERNAL => (0, count, 0),
        _ => (count, 0, 0),
    };
    dest.fill(fill, before);
    dest.put_all(&text[..prefix]);
    dest.fill(fill, inside);
    dest.put_all(&text[prefix..]);
    (*ios).width = 0;
    dest.fill(fill, after);
}

/// Puts the separators in the digits that go from `prefix` to `end`.
pub fn group<E: Elem>(
    text: &mut Text<E>,
    prefix: usize,
    mut end: usize,
    sizes: &[u8],
    separator: E,
) {
    let mut at = 0;
    while let Some(&size @ 1..=126) = sizes.get(at) {
        if size as usize >= end - prefix {
            break;
        }
        end -= size as usize;
        text.insert(end, 1, separator);
        // The last one is repeated.
        if matches!(sizes.get(at + 1), Some(1..=127)) {
            at += 1;
        }
    }
}

fn is_sign(byte: Option<&u8>) -> bool {
    matches!(byte, Some(b'+' | b'-'))
}

/// The sign and the `0x`, behind which the zeros of the filling go.
fn prefix_of(text: &[u8], is_hex: bool) -> usize {
    let prefix = is_sign(text.first()) as usize;
    let rest = &text[prefix..];
    prefix + 2 * (is_hex && matches!(rest, [b'0', b'x' | b'X', ..])) as usize
}

unsafe fn widened<K: Kind>(ios: Ios, text: &[u8]) -> Text<K::E> {
    let mut wide = Text::new();
    wide.repeat(text.len(), K::E::default());
    let range = text.as_ptr_range();
    widen_many(
        Ctype::<K>::of((*ios).locale),
        range.start,
        range.end,
        wide.pointer(),
    );
    wide
}

unsafe fn integer<K: Kind>(dest: &mut Out<K>, ios: Ios, fill: K::E, text: &[u8]) {
    let is_hex = (*ios).flags & flag::BASE == flag::HEX;
    let prefix = prefix_of(text, is_hex);
    let mut wide = widened::<K>(ios, text);
    let punct = NumPunct::<K>::of((*ios).locale);
    let sizes = NumPunct::grouping(punct);
    if matches!(sizes.slice().first(), Some(1..=126)) {
        let separator = NumPunct::thousands_sep(punct);
        group(&mut wide, prefix, text.len(), sizes.slice(), separator);
    }
    field(dest, ios, fill, wide.slice(), prefix);
}

unsafe fn real<K: Kind>(dest: &mut Out<K>, ios: Ios, fill: K::E, text: &[u8], is_finite: bool) {
    let is_hex = (*ios).flags & flag::FLOAT == flag::FLOAT;
    let prefix = prefix_of(text, is_hex);
    let find = |bytes: &[u8]| {
        let found = text.iter().position(|byte| bytes.contains(byte));
        found.unwrap_or(text.len())
    };
    let exponent = find(if is_hex { b"pP" } else { b"eE" });
    let point = find(&[*(*localeconv()).decimal_point]);
    let mut wide = widened::<K>(ios, text);
    let punct = NumPunct::<K>::of((*ios).locale);
    let sizes = NumPunct::grouping(punct);
    let separator = NumPunct::thousands_sep(punct);
    if point != text.len() {
        wide.slice_mut()[point] = NumPunct::decimal_point(punct);
    }
    if is_finite {
        let end = if point == text.len() { exponent } else { point };
        group(&mut wide, prefix, end.max(prefix), sizes.slice(), separator);
    }
    field(dest, ios, fill, wide.slice(), prefix);
}

//= num_put<E>::_Iput(out<E>,ios_base&,E,E*,u64) | num_put<E>::_Iput(out<E>,ios_base&,E,char*,u64)
pub unsafe extern "C" fn iput<K: Kind>(
    _this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    text: *const u8,
    count: usize,
) -> Dest<K> {
    let mut dest = *dest;
    integer(&mut dest, ios, fill, slice::from_raw_parts(text, count));
    to.write(dest);
    to
}

//= num_put<E>::_Fput(out<E>,ios_base&,E,const E*,u64) | num_put<E>::_Fput(out<E>,ios_base&,E,const char*,u64)
pub unsafe extern "C" fn fput<K: Kind>(
    _this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    text: *const u8,
    count: usize,
) -> Dest<K> {
    let mut dest = *dest;
    real(
        &mut dest,
        ios,
        fill,
        slice::from_raw_parts(text, count),
        true,
    );
    to.write(dest);
    to
}

//= num_put<E>::_Put(out<E>,const E*,u64)
pub unsafe extern "C" fn put_many<K: Kind>(
    _this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    text: *const K::E,
    count: usize,
) -> Dest<K> {
    let mut dest = *dest;
    dest.put_all(slice::from_raw_parts(text, count));
    to.write(dest);
    to
}

//= num_put<E>::_Rep(out<E>,E,u64)
pub unsafe extern "C" fn repeat<K: Kind>(
    _this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    elem: K::E,
    count: usize,
) -> Dest<K> {
    let mut dest = *dest;
    dest.fill(elem, count);
    to.write(dest);
    to
}

/// A format for `printf`, written where the caller says.
struct Format(*mut u8);

impl Format {
    unsafe fn add(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0.write(byte);
            self.0 = self.0.add(1);
        }
    }
}

//= num_put<E>::_Ifmt(E*,const E*,int) | num_put<E>::_Ifmt(char*,const char*,int)
pub unsafe extern "C" fn ifmt<K: Kind>(
    _this: *const NumPut<K>,
    to: *mut u8,
    kind: *const u8,
    flags: i32,
) -> *mut u8 {
    let mut format = Format(to);
    let (size, letter) = (*kind, *kind.add(1));
    format.add(b"%");
    if flags & flag::SHOWPOS != 0 {
        format.add(b"+");
    }
    if flags & flag::SHOWBASE != 0 {
        format.add(b"#");
    }
    format.add(if size == b'L' {
        b"I64"
    } else {
        slice::from_ref(&size)
    });
    let letter = match flags & flag::BASE {
        flag::OCT => b'o',
        flag::HEX if flags & flag::UPPERCASE != 0 => b'X',
        flag::HEX => b'x',
        _ => letter,
    };
    format.add(&[letter, 0]);
    to
}

//= num_put<E>::_Ffmt(E*,E,int) | num_put<E>::_Ffmt(char*,char,int)
pub unsafe extern "C" fn ffmt<K: Kind>(
    _this: *const NumPut<K>,
    to: *mut u8,
    size: u8,
    flags: i32,
) -> *mut u8 {
    let mut format = Format(to);
    format.add(b"%");
    if flags & flag::SHOWPOS != 0 {
        format.add(b"+");
    }
    if flags & flag::SHOWPOINT != 0 {
        format.add(b"#");
    }
    format.add(b".*");
    if size != 0 {
        format.add(&[size]);
    }
    let letter = match flags & flag::FLOAT {
        flag::FIXED => b'f',
        flag::SCIENTIFIC => b'e',
        flag::FLOAT => b'a',
        _ => b'g',
    };
    let is_upper = flags & flag::UPPERCASE != 0;
    format.add(&[if is_upper { letter - 32 } else { letter }, 0]);
    to
}

/// `sprintf`. Says how much it wrote.
unsafe fn print(to: &mut [u8], format: *const u8, arguments: &[u64]) -> usize {
    const STANDARD: u64 = 2;
    let (pointer, size) = (to.as_mut_ptr(), to.len());
    let count = __stdio_common_vsprintf(STANDARD, pointer, size, format, 0, arguments.as_ptr());
    count.max(0) as usize
}

unsafe fn put_integer<K: Kind>(
    this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: u64,
    kind: &[u8; 2],
) -> Dest<K> {
    let (mut text, mut format) = ([0; 64], [0; 8]);
    ifmt(this, format.as_mut_ptr(), kind.as_ptr(), (*ios).flags);
    let count = print(&mut text, format.as_ptr(), &[value]);
    iput(this, to, dest, ios, fill, text.as_ptr(), count)
}

//= num_put<E>::do_put(out<E>,ios_base&,E,long)
pub unsafe extern "C" fn do_put_long<K: Kind>(
    this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: i32,
) -> Dest<K> {
    put_integer(this, to, dest, ios, fill, value as u32 as u64, b"ld")
}
//= num_put<E>::do_put(out<E>,ios_base&,E,ulong)
pub unsafe extern "C" fn do_put_ulong<K: Kind>(
    this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: u32,
) -> Dest<K> {
    put_integer(this, to, dest, ios, fill, value as u64, b"lu")
}
//= num_put<E>::do_put(out<E>,ios_base&,E,i64)
pub unsafe extern "C" fn do_put_i64<K: Kind>(
    this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: i64,
) -> Dest<K> {
    put_integer(this, to, dest, ios, fill, value as u64, b"Ld")
}
//= num_put<E>::do_put(out<E>,ios_base&,E,u64)
pub unsafe extern "C" fn do_put_u64<K: Kind>(
    this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: u64,
) -> Dest<K> {
    put_integer(this, to, dest, ios, fill, value, b"Lu")
}

//= num_put<E>::do_put(out<E>,ios_base&,E,const void*)
pub unsafe extern "C" fn do_put_pointer<K: Kind>(
    this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: u64,
) -> Dest<K> {
    let mut text = [0; 64];
    let count = print(&mut text, c"%p".as_ptr().cast(), &[value]);
    iput(this, to, dest, ios, fill, text.as_ptr(), count)
}

//= num_put<E>::do_put(out<E>,ios_base&,E,bool)
pub unsafe extern "C" fn do_put_bool<K: Kind>(
    this: *mut NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: bool,
) -> Dest<K> {
    if (*ios).flags & flag::BOOLALPHA == 0 {
        return put_long(this, to, dest, ios, fill, value as i32);
    }
    let punct = NumPunct::<K>::of((*ios).locale);
    let name = NumPunct::bool_name(punct, value);
    let mut dest = *dest;
    field(&mut dest, ios, fill, name.slice(), 0);
    to.write(dest);
    to
}

unsafe fn put_real<K: Kind>(
    this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: f64,
    size: u8,
) -> Dest<K> {
    let mut flags = (*ios).flags;
    let kind = flags & flag::FLOAT;
    let is_hex = kind == flag::FLOAT;
    let precision = if is_hex { -1 } else { (*ios).precision as i32 };
    let mut room = if is_hex {
        13
    } else {
        precision.max(6) as usize
    };
    if kind == flag::FIXED && value.is_finite() && value.abs() > 1e10 {
        let mut exponent = 0;
        frexp(value, &mut exponent);
        room += exponent.unsigned_abs() as usize * 30103 / 100_000;
    }
    if !value.is_finite() {
        flags &= !flag::SHOWPOINT;
    }
    let (mut text, mut format) = (alloc::vec![0; room + 50], [0; 8]);
    ffmt(this, format.as_mut_ptr(), size, flags);
    let arguments = [precision as u32 as u64, value.to_bits()];
    let count = print(&mut text, format.as_ptr(), &arguments);
    let mut dest = *dest;
    real(&mut dest, ios, fill, &text[..count], value.is_finite());
    to.write(dest);
    to
}

//= num_put<E>::do_put(out<E>,ios_base&,E,double)
pub unsafe extern "C" fn do_put_double<K: Kind>(
    this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: f64,
) -> Dest<K> {
    put_real(this, to, dest, ios, fill, value, 0)
}

//= num_put<E>::do_put(out<E>,ios_base&,E,ldouble)
pub unsafe extern "C" fn do_put_long_double<K: Kind>(
    this: *const NumPut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    value: f64,
) -> Dest<K> {
    put_real(this, to, dest, ios, fill, value, b'L')
}
