//! `std::num_get`: reads numbers. It gathers what looks like a number, without what depends on the
//! locale (the thousands separators and its decimal point), and the C library converts it.
//!
//! Adapted from `<xlocnum>` of Microsoft's standard library.

use crate::call_virtual;
use crate::convert::*;
use crate::crt::localeconv;
use crate::ctype::{Ctype, widen_many};
use crate::ios::{Base, flag, state};
use crate::iterator::{In, Source};
use crate::kind::{Address, Kind};
use crate::locale::{Class, Facet, Locale, category, facet_delete};
use crate::locinfo::Info;
use crate::punct::NumPunct;
use crate::text::Text;
use crate::throw::allocate;
use core::marker::PhantomData;
use core::ptr;

#[repr(C)]
pub struct NumGet<K: Kind> {
    pub table: *const usize,
    _references: u64,
    _kind: PhantomData<K>,
}

impl<K: Kind> Class for NumGet<K> {
    const CATEGORY: i32 = 4;
    fn id() -> Address {
        K::tables().id_num_get
    }
    fn saved() -> Address {
        K::tables().sv_num_get
    }
    unsafe fn new(info: *mut Info) -> *mut Facet {
        ctor(allocate(size_of::<Self>()).cast::<Self>(), info, 0).cast()
    }
}

impl<K: Kind> NumGet<K> {
    pub unsafe fn of(locale: *const Locale) -> *mut Self {
        (*locale).facet::<Self>().cast()
    }
}

//= num_get<E>::ctor(const _Locinfo&,u64)
pub unsafe extern "C" fn ctor<K: Kind>(
    this: *mut NumGet<K>,
    _info: *mut Info,
    references: usize,
) -> *mut NumGet<K> {
    ctor_classic(this, references)
}
//= num_get<E>::ctor(u64)
pub unsafe extern "C" fn ctor_classic<K: Kind>(
    this: *mut NumGet<K>,
    references: usize,
) -> *mut NumGet<K> {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_num_get.table(), references));
    this
}
//= num_get<E>::default ctor closure()
pub unsafe extern "C" fn ctor_default<K: Kind>(this: *mut NumGet<K>) {
    ctor_classic(this, 0);
}
//= num_get<E>::_Init(const _Locinfo&) | num_get<E>::dtor()
pub extern "C" fn nothing<K: Kind>(_this: *mut NumGet<K>) {}
//= @num_get<E>::delete
pub unsafe extern "C" fn delete<K: Kind>(this: *mut NumGet<K>, flags: u32) -> *mut Facet {
    facet_delete(this.cast(), flags)
}
//= static u64 num_get<E>::_Getcat(const locale::facet**,const locale*)
pub unsafe extern "C" fn getcat<K: Kind>(to: *mut *const Facet, locale: *const Locale) -> usize {
    category::<NumGet<K>>(to, locale)
}

type Ios = *mut Base;
type Iter<K> = *mut In<K>;

/// The functions that call the table. The place of each one is the last number.
macro_rules! gets {
    ($($name:ident: $type:ty = $at:literal;)*) => { $(
        pub unsafe extern "C" fn $name<K: Kind>(
            this: *mut NumGet<K>,
            to: Iter<K>,
            first: Iter<K>,
            last: Iter<K>,
            ios: Ios,
            state: *mut i32,
            value: *mut $type,
        ) -> Iter<K> {
            let (mut first, mut last) = (*first, *last);
            type I<K> = Iter<K>;
            call_virtual!(
                this, $at, fn(I<K>, I<K>, I<K>, Ios, *mut i32, *mut $type) -> I<K>,
                to, &mut first, &mut last, ios, state, value
            )
        }
    )* };
}

//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,void*&) => get_pointer
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,ldouble&) => get_long_double
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,double&) => get_double
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,float&) => get_float
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,u64&) => get_u64
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,i64&) => get_i64
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,ulong&) => get_ulong
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,long&) => get_long
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,uint&) => get_uint
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,ushort&) => get_ushort
//= g: num_get<E>::get(in<E>,in<E>,ios_base&,int&,E&) => get_ushort
//= num_get<E>::get(in<E>,in<E>,ios_base&,int&,bool&) => get_bool
gets! {
    get_pointer: u64 = 3;
    get_long_double: f64 = 4;
    get_double: f64 = 5;
    get_float: f32 = 6;
    get_u64: u64 = 7;
    get_i64: i64 = 8;
    get_ulong: u32 = 9;
    get_long: i32 = 10;
    get_uint: u32 = 11;
    get_ushort: u16 = 12;
    get_bool: bool = 13;
}

/// How many digits there are between separators, from left to right.
pub struct Groups {
    sizes: Text<u8>,
}

impl Groups {
    pub fn new(has_digit: bool) -> Self {
        Self {
            sizes: Text::from(&[has_digit as u8]),
        }
    }

    fn last(&mut self) -> &mut u8 {
        // There is always at least one.
        self.sizes
            .slice_mut()
            .last_mut()
            .unwrap_or_else(|| unreachable!())
    }

    pub fn digit(&mut self) {
        let last = self.last();
        *last = (*last + 1).min(i8::MAX as u8);
    }

    pub fn separator(&mut self) {
        self.sizes.push(0);
    }

    /// Whether there is no digit yet in the current one.
    pub fn is_empty(&mut self) -> bool {
        *self.last() == 0
    }

    /// Whether they are not of the sizes of the locale, which go from right to left.
    pub fn is_wrong(&mut self, sizes: &[u8]) -> bool {
        if self.sizes.length() == 1 {
            return false;
        }
        if self.is_empty() {
            return true;
        }
        let mut sizes = sizes.iter();
        let mut size = 0;
        self.sizes
            .slice()
            .iter()
            .enumerate()
            .rev()
            .any(|(at, &count)| {
                // The last one is repeated.
                size = sizes.next().copied().unwrap_or(size);
                let is_wrong = if at == 0 { count > size } else { count != size };
                (1..=126).contains(&size) && is_wrong
            })
    }
}

/// Where the number is gathered, as the caller gave it.
struct Writer(*mut u8);

impl Writer {
    unsafe fn push(&mut self, byte: u8) {
        self.0.write(byte);
        self.0 = self.0.add(1);
    }
}

/// What the numbers are made of.
const ATOMS: &[u8; 28] = b"0123456789ABCDEFabcdef-+XxPp";
const HEX_DIGITS: usize = 22;
const MINUS: usize = 22;
const PLUS: usize = 23;
const UPPER_X: usize = 24;
const LOWER_X: usize = 25;
const UPPER_P: usize = 26;
const LOWER_P: usize = 27;
const UPPER_E: usize = 14;
const LOWER_E: usize = 20;

/// What of a locale is used to read a number.
struct Format<K: Kind> {
    atoms: [K::E; ATOMS.len()],
    sizes: Text<u8>,
    separator: Option<K::E>,
}

impl<K: Kind> Format<K> {
    unsafe fn of(locale: *const Locale) -> Self {
        let punct = NumPunct::<K>::of(locale);
        let sizes = NumPunct::grouping(punct);
        let mut separator = None;
        if sizes.length() != 0 {
            separator = Some(NumPunct::thousands_sep(punct));
        }
        let mut atoms = [K::E::default(); ATOMS.len()];
        let range = ATOMS.as_ptr_range();
        widen_many(
            Ctype::<K>::of(locale),
            range.start,
            range.end,
            atoms.as_mut_ptr(),
        );
        Self {
            atoms,
            sizes,
            separator: separator.filter(|&separator| separator != K::E::default()),
        }
    }

    /// Which of the first digits it is.
    fn digit(&self, elem: Option<K::E>, digits: usize) -> Option<usize> {
        let elem = elem?;
        self.atoms[..digits].iter().position(|&atom| atom == elem)
    }

    /// The separators that are where they should not.
    unsafe fn loose_separators(&self, source: &mut Source<K>) -> bool {
        match self.separator {
            Some(separator) => source.accept_all(separator),
            None => false,
        }
    }

    unsafe fn accept(&self, source: &mut Source<K>, atom: usize) -> bool {
        source.accept(self.atoms[atom])
    }
}

/// The base of the number, or nothing if there is none, and whether the separators were wrong.
struct Parsed {
    base: Option<i32>,
    bad_grouping: bool,
}

/// Room for an integer in the buffer.
const INTEGER: usize = 32;

unsafe fn parse_integer<K: Kind>(
    to: *mut u8,
    source: &mut Source<K>,
    flags: i32,
    locale: *const Locale,
) -> (Parsed, i32) {
    let format = Format::<K>::of(locale);
    let end = to.add(INTEGER - 1);
    let mut to = Writer(to);
    let mut bad_grouping = format.loose_separators(source);
    if format.accept(source, PLUS) {
        to.push(b'+');
    } else if format.accept(source, MINUS) {
        to.push(b'-');
    }
    bad_grouping |= format.loose_separators(source);
    let mut base = match flags & flag::BASE {
        flag::OCT => 8,
        flag::HEX => 16,
        0 => 0,
        _ => 10,
    };
    let (mut has_digit, mut has_nonzero) = (false, false);
    if format.accept(source, 0) {
        has_digit = true;
        let can_be_hex = matches!(base, 0 | 16);
        if can_be_hex && (format.accept(source, LOWER_X) || format.accept(source, UPPER_X)) {
            base = 16;
            has_digit = false;
        } else if base == 0 {
            base = 8;
        }
    }
    let digits = match base {
        0 | 10 => 10,
        8 => 8,
        _ => HEX_DIGITS,
    };
    let mut groups = Groups::new(has_digit);
    while let Some(next) = source.peek() {
        if let Some(digit) = format.digit(Some(next), digits) {
            // The digits that do not fit go one on top of the other: it will be too big anyway.
            to.0.write(ATOMS[digit]);
            if (has_nonzero || digit != 0) && to.0 < end {
                to.0 = to.0.add(1);
                has_nonzero = true;
            }
            has_digit = true;
            groups.digit();
        } else if format.separator != Some(next) {
            break;
        } else if groups.is_empty() {
            bad_grouping = true;
        } else {
            groups.separator();
        }
        source.advance();
    }
    bad_grouping |= format.loose_separators(source);
    bad_grouping |= has_digit && groups.is_wrong(format.sizes.slice());
    if has_digit && !has_nonzero {
        to.push(b'0');
    }
    if has_digit {
        to.push(0);
    }
    let parsed = Parsed {
        base: has_digit.then_some(base),
        bad_grouping: has_digit && bad_grouping,
    };
    (parsed, base)
}

/// Significant digits that are kept, now and by the old functions.
const DIGITS: i32 = 768;
const OLD_DIGITS: i32 = 36;
/// Room for a real in the buffer.
const REAL: usize = 8 + DIGITS as usize + 16;

/// The digits of a real.
struct Digits {
    to: Writer,
    count: i32,
    most: i32,
    /// Whether there was something other than a zero in those left out.
    is_inexact: bool,
}

impl Digits {
    /// Says whether it had to leave it out.
    unsafe fn push(&mut self, digit: usize) -> bool {
        if self.count >= self.most {
            self.is_inexact |= digit != 0;
            return true;
        }
        if digit != 0 || self.count != 0 {
            self.to.push(ATOMS[digit]);
            self.count += 1;
        }
        false
    }
}

unsafe fn parse_real<K: Kind>(
    to: *mut u8,
    most: i32,
    source: &mut Source<K>,
    locale: *const Locale,
) -> Parsed {
    let format = Format::<K>::of(locale);
    let mut to = Writer(to);
    let mut bad_grouping = format.loose_separators(source);
    if format.accept(source, PLUS) {
        to.push(b'+');
    } else if format.accept(source, MINUS) {
        to.push(b'-');
    }
    // In case what is lost makes the first digit carry.
    to.push(b'0');
    let (mut is_hex, mut has_digit) = (false, false);
    if format.accept(source, 0) {
        if source.is_end() {
            to.push(0);
            return Parsed {
                base: Some(10),
                bad_grouping,
            };
        }
        if format.accept(source, LOWER_X) || format.accept(source, UPPER_X) {
            is_hex = true;
            to.push(b'x');
        } else {
            has_digit = true;
        }
    }
    let base = if is_hex { HEX_DIGITS } else { 10 };
    // Of 10 or of 16.
    let mut power = 0i64;
    let mut digits = Digits {
        to,
        count: 0,
        most,
        is_inexact: false,
    };
    bad_grouping |= format.loose_separators(source);
    let mut groups = Groups::new(has_digit);
    while let Some(next) = source.peek() {
        if let Some(digit) = format.digit(Some(next), base) {
            has_digit = true;
            power += digits.push(digit) as i64;
            groups.digit();
        } else if format.separator != Some(next) {
            break;
        } else if groups.is_empty() {
            bad_grouping = true;
        } else {
            groups.separator();
        }
        source.advance();
    }
    bad_grouping |= format.loose_separators(source);
    bad_grouping |= groups.is_wrong(format.sizes.slice());
    if is_hex && has_digit && digits.count == 0 {
        digits.to.push(b'0');
    }
    let point = *(*localeconv()).decimal_point;
    if source.accept(NumPunct::decimal_point(NumPunct::<K>::of(locale))) {
        digits.to.push(point);
    }
    if digits.count == 0 {
        while format.accept(source, 0) {
            has_digit = true;
            power -= 1;
        }
    }
    while let Some(digit) = format.digit(source.peek(), base) {
        has_digit = true;
        digits.push(digit);
        source.advance();
    }
    let mut to = digits.to;
    if digits.is_inexact {
        // So that it is not taken for the exact half between two numbers.
        let mut last = to.0.sub(1);
        if *last == point {
            last = last.sub(1);
        }
        if *last == b'0' || *last == if is_hex { b'8' } else { b'5' } {
            *last += 1;
        }
    }
    let (lower, upper) = if is_hex {
        (LOWER_P, UPPER_P)
    } else {
        (LOWER_E, UPPER_E)
    };
    let mut exponent = 0i64;
    if has_digit && (format.accept(source, lower) || format.accept(source, upper)) {
        has_digit = false;
        let is_negative = !format.accept(source, PLUS) && format.accept(source, MINUS);
        while let Some(digit) = format.digit(source.peek(), 10) {
            has_digit = true;
            exponent = exponent.saturating_mul(10).saturating_add(digit as i64);
            source.advance();
        }
        if is_negative {
            exponent = -exponent;
        }
    }
    if !has_digit {
        return Parsed {
            base: None,
            bad_grouping: false,
        };
    }
    // Beyond this it is zero or infinite, whatever the digits.
    let bound = if is_hex { 4200 } else { 1100 };
    let power = if is_hex { power * 4 } else { power };
    let exponent = exponent.saturating_add(power).clamp(-bound, bound);
    if exponent != 0 {
        to.push(if is_hex { b'p' } else { b'e' });
        if exponent < 0 {
            to.push(b'-');
        }
        let exponent = exponent.unsigned_abs();
        for unit in [1000, 100, 10, 1] {
            if exponent >= unit {
                to.push(b'0' + (exponent / unit % 10) as u8);
            }
        }
    }
    to.push(0);
    Parsed {
        base: Some(if is_hex { 16 } else { 10 }),
        bad_grouping,
    }
}

/// Reads an integer: gathers it and gives it to `keep`, which says whether it was right.
unsafe fn read_integer<K: Kind>(
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    flags: i32,
    ios: Ios,
    state: *mut i32,
    keep: impl FnOnce(Option<(*const u8, i32)>) -> bool,
) -> Iter<K> {
    let mut source = Source::new(first, last);
    let mut text = [0; INTEGER];
    let (parsed, _) = parse_integer(text.as_mut_ptr(), &mut source, flags, (*ios).locale);
    let is_good = keep(parsed.base.map(|base| (text.as_ptr(), base)));
    finish(to, source, state, is_good && !parsed.bad_grouping)
}

unsafe fn finish<K: Kind>(
    to: Iter<K>,
    mut source: Source<K>,
    state: *mut i32,
    is_good: bool,
) -> Iter<K> {
    if !is_good {
        *state = state::FAIL;
    }
    if source.is_end() {
        *state |= state::EOF;
    }
    to.write(source.position());
    to
}

macro_rules! integers {
    ($($name:ident: $type:ty = $convert:ident;)*) => { $(
        pub unsafe extern "C" fn $name<K: Kind>(
            _this: *const NumGet<K>,
            to: Iter<K>,
            first: Iter<K>,
            last: Iter<K>,
            ios: Ios,
            state: *mut i32,
            value: *mut $type,
        ) -> Iter<K> {
            read_integer(to, first, last, (*ios).flags, ios, state, |found| {
                let Some((text, base)) = found else {
                    *value = 0;
                    return false;
                };
                let (mut end, mut error) = (ptr::null(), 0);
                *value = $convert(text, &mut end, base, &mut error);
                end != text && error == 0
            })
        }
    )* };
}

//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,long&) => do_get_long
//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,ulong&) => do_get_ulong
//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,uint&) => do_get_ulong
//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,i64&) => do_get_i64
//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,u64&) => do_get_u64
integers! {
    do_get_long: i32 = _Stolx;
    do_get_ulong: u32 = _Stoulx;
    do_get_i64: i64 = _Stollx;
    do_get_u64: u64 = _Stoullx;
}

//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,ushort&)
//= g: num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,E&)
pub unsafe extern "C" fn do_get_ushort<K: Kind>(
    _this: *const NumGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    value: *mut u16,
) -> Iter<K> {
    read_integer(to, first, last, (*ios).flags, ios, state, |found| {
        let Some((text, base)) = found else {
            *value = 0;
            return false;
        };
        let is_negative = *text == b'-';
        let digits = text.add(is_negative as usize);
        let (mut end, mut error) = (ptr::null(), 0);
        let number = _Stoulx(digits, &mut end, base, &mut error);
        let is_good = end != digits && error == 0 && number <= u16::MAX as u32;
        *value = match (is_good, is_negative) {
            (false, _) => u16::MAX,
            (_, false) => number as u16,
            (_, true) => (number as u16).wrapping_neg(),
        };
        is_good
    })
}

//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,void*&)
pub unsafe extern "C" fn do_get_pointer<K: Kind>(
    _this: *const NumGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    value: *mut u64,
) -> Iter<K> {
    read_integer(to, first, last, flag::HEX, ios, state, |found| {
        *value = 0;
        let Some((text, base)) = found else {
            return false;
        };
        let (mut end, mut error) = (ptr::null(), 0);
        let address = _Stoullx(text, &mut end, base, &mut error);
        let is_good = end != text && error == 0;
        if is_good {
            *value = address;
        }
        is_good
    })
}

//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,bool&)
pub unsafe extern "C" fn do_get_bool<K: Kind>(
    _this: *const NumGet<K>,
    to: Iter<K>,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    state: *mut i32,
    value: *mut bool,
) -> Iter<K> {
    if (*ios).flags & flag::BOOLALPHA == 0 {
        return read_integer(to, first, last, (*ios).flags, ios, state, |found| {
            *value = false;
            let Some((text, base)) = found else {
                return false;
            };
            let (mut end, mut error) = (ptr::null(), 0);
            let number = _Stolx(text, &mut end, base, &mut error);
            *value = number != 0;
            end != text && error == 0 && matches!(number, 0 | 1)
        });
    }
    let punct = NumPunct::<K>::of((*ios).locale);
    // "\0false\0true"
    let mut names = Text::<K::E>::new();
    for name in [false, true] {
        names.push(K::E::default());
        names.append(NumPunct::bool_name(punct, name).slice());
    }
    let mut source = Source::new(first, last);
    let found = one_of(&mut source, names.slice(), true);
    *value = found == Some(1);
    finish(to, source, state, found.is_some())
}

/// Reads one of several names, which go one after the other with the same mark before each one, and
/// says which. The longest one is taken, but what is read is not put back.
pub unsafe fn one_of<K: Kind>(
    source: &mut Source<K>,
    names: &[K::E],
    is_exact: bool,
) -> Option<usize> {
    let mark = *names.first()?;
    let locale = Locale::current();
    let ctype = Ctype::<K>::of(&locale);
    let lower = |elem| {
        if is_exact {
            elem
        } else {
            Ctype::lower(ctype, elem)
        }
    };
    let count = names.iter().filter(|&&elem| elem == mark).count();
    let mut is_candidate = alloc::vec![true; count];
    let mut answer = None;
    for column in 0.. {
        let next = source.peek().map(lower);
        // Going on after a whole name undoes it: the characters are already lost.
        if column > 0 {
            answer = None;
        }
        let mut goes_on = false;
        for (at, name) in names[1..].split(|&elem| elem == mark).enumerate() {
            if !is_candidate[at] {
                continue;
            }
            match name.get(column) {
                None => {
                    is_candidate[at] = false;
                    answer = Some(at);
                }
                Some(&elem) if next == Some(lower(elem)) => goes_on = true,
                Some(_) => is_candidate[at] = false,
            }
        }
        if !goes_on || next.is_none() {
            break;
        }
        source.advance();
    }
    answer
}

macro_rules! reals {
    ($($name:ident: $type:ty = $convert:ident;)*) => { $(
        pub unsafe extern "C" fn $name<K: Kind>(
            _this: *const NumGet<K>,
            to: Iter<K>,
            first: Iter<K>,
            last: Iter<K>,
            ios: Ios,
            state: *mut i32,
            value: *mut $type,
        ) -> Iter<K> {
            let mut source = Source::new(first, last);
            let mut text = [0; REAL];
            let parsed = parse_real(text.as_mut_ptr(), DIGITS, &mut source, (*ios).locale);
            let mut is_good = false;
            *value = 0.0;
            if parsed.base.is_some() {
                let (mut end, mut error) = (ptr::null(), 0);
                *value = $convert(text.as_ptr(), &mut end, 0, &mut error);
                is_good = end != text.as_ptr() && error == 0 && !parsed.bad_grouping;
            }
            finish(to, source, state, is_good)
        }
    )* };
}

//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,float&) => do_get_float
//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,double&) => do_get_double
//= num_get<E>::do_get(in<E>,in<E>,ios_base&,int&,ldouble&) => do_get_double
reals! {
    do_get_float: f32 = _Stofx;
    do_get_double: f64 = _Stodx;
}

//= num_get<E>::_Getifld(E*,in<E>&,in<E>&,int,const locale&)
//= num_get<E>::_Getifld(char*,in<E>&,in<E>&,int,const locale&)
pub unsafe extern "C" fn getifld<K: Kind>(
    _this: *const NumGet<K>,
    text: *mut u8,
    first: Iter<K>,
    last: Iter<K>,
    flags: i32,
    locale: *const Locale,
) -> i32 {
    let (parsed, base) = parse_integer(text, &mut Source::new(first, last), flags, locale);
    if parsed.base.is_none() || parsed.bad_grouping {
        *text = 0;
    }
    base
}

//= num_get<E>::_Getffld(E*,in<E>&,in<E>&,ios_base&,int*)
//= num_get<E>::_Getffld(char*,in<E>&,in<E>&,ios_base&,int*)
//= num_get<E>::_Getffldx(E*,in<E>&,in<E>&,ios_base&,int*)
//= num_get<E>::_Getffldx(char*,in<E>&,in<E>&,ios_base&,int*)
pub unsafe extern "C" fn getffld<K: Kind>(
    _this: *const NumGet<K>,
    text: *mut u8,
    first: Iter<K>,
    last: Iter<K>,
    ios: Ios,
    exponent: *mut i32,
) -> i32 {
    /// How the programs that have room for more digits say it.
    const HAS_ROOM: i32 = 1_000_000_000;
    let most = if *exponent == HAS_ROOM {
        DIGITS
    } else {
        OLD_DIGITS
    };
    let parsed = parse_real(text, most, &mut Source::new(first, last), (*ios).locale);
    if parsed.base.is_none() || parsed.bad_grouping {
        *text = 0;
    }
    if parsed.base == Some(16) {
        *exponent = 0;
    }
    0
}
