//! The facets that Windows' library does not export but which are in every locale:
//! `std::numpunct`, `std::collate`, `std::messages` and those of money. The programs only see
//! their tables.
//!
//! Adapted from `<xlocnum>`, `<locale>`, `<xlocmes>` and `<xlocmon>` of Microsoft's standard
//! library.

use crate::convert::*;
use crate::crt::{__stdio_common_vsprintf, between, free, localeconv, text};
use crate::ctype::{Ctype, widen_byte, widen_many, widen_text};
use crate::ios::{Base, flag, state};
use crate::iterator::{In, Out, Source};
use crate::kind::{Address, Elem, Kind};
use crate::locale::{Class, Facet, Locale, facet_delete};
use crate::locinfo::Info;
use crate::numget::Groups;
use crate::text::Text;
use crate::throw::allocate;
use crate::{call_virtual, deleting};
use core::marker::PhantomData;
use core::ptr;

/// The four functions of `Class` are always the same but for the names.
macro_rules! class {
    (
        $type:ident, $category:literal, $id:ident, $saved:ident, |$this:ident, $info:ident| $init:block
        $(, |$standard:ident| $change:block)?
    ) => {
        impl<K: Kind> Class for $type<K> {
            const CATEGORY: i32 = $category;
            fn id() -> Address {
                K::tables().$id
            }
            fn saved() -> Address {
                K::tables().$saved
            }
            unsafe fn new($info: *mut Info) -> *mut Facet {
                let $this = allocate(size_of::<Self>()).cast::<Self>();
                $init
                $this.cast()
            }
            $(unsafe fn standard(info: *mut Info) -> *mut Facet {
                let $standard = Self::new(info).cast::<Self>();
                $change
                $standard.cast()
            })?
        }
    };
}

// --- `std::numpunct` ---

#[repr(C)]
pub struct NumPunct<K: Kind> {
    table: *const usize,
    _references: u64,
    grouping: *mut u8,
    decimal_point: K::E,
    thousands_sep: K::E,
    false_name: *mut K::E,
    true_name: *mut K::E,
}

class!(
    NumPunct,
    4,
    id_numpunct,
    sv_numpunct,
    |this, _info| {
        this.cast::<Facet>()
            .write(Facet::new(K::tables().vt_numpunct.table(), 0));
        let conversion = _Getcvt();
        let conventions = &*localeconv();
        (*this).grouping = widen_text(conventions.grouping, &conversion);
        (*this).false_name = widen_text(c"false".as_ptr().cast(), &conversion);
        (*this).true_name = widen_text(c"true".as_ptr().cast(), &conversion);
        (*this).decimal_point = widen_byte(*conventions.decimal_point, &conversion);
        (*this).thousands_sep = widen_byte(*conventions.thousands_sep, &conversion);
    },
    |this| {
        *(*this).grouping = 0;
        (*this).decimal_point = K::elem(b'.');
        (*this).thousands_sep = K::elem(b',');
    }
);

mod slot {
    pub const DECIMAL_POINT: usize = 3;
    pub const THOUSANDS_SEP: usize = 4;
    pub const GROUPING: usize = 5;
    // Of numbers.
    pub const FALSE_NAME: usize = 6;
    pub const TRUE_NAME: usize = 7;
    // Of money.
    pub const CURRENCY: usize = 6;
    pub const POSITIVE: usize = 7;
    pub const NEGATIVE: usize = 8;
    pub const FRACTION: usize = 9;
    pub const POSITIVE_FORMAT: usize = 10;
    pub const NEGATIVE_FORMAT: usize = 11;
}

/// A function of the table that returns a text.
unsafe fn text_of<E: Elem>(this: *mut Facet, slot: usize) -> Text<E> {
    let mut text = Text::new();
    call_virtual!(this, slot, fn(*mut Text<E>) -> *mut Text<E>, &mut text);
    text
}

impl<K: Kind> NumPunct<K> {
    pub unsafe fn of(locale: *const Locale) -> *mut Self {
        (*locale).facet::<Self>().cast()
    }
    pub unsafe fn decimal_point(this: *mut Self) -> K::E {
        call_virtual!(this, slot::DECIMAL_POINT, fn() -> K::E,)
    }
    pub unsafe fn thousands_sep(this: *mut Self) -> K::E {
        call_virtual!(this, slot::THOUSANDS_SEP, fn() -> K::E,)
    }
    pub unsafe fn grouping(this: *mut Self) -> Text<u8> {
        text_of(this.cast(), slot::GROUPING)
    }
    pub unsafe fn bool_name(this: *mut Self, value: bool) -> Text<K::E> {
        let slot = if value {
            slot::TRUE_NAME
        } else {
            slot::FALSE_NAME
        };
        text_of(this.cast(), slot)
    }
}

unsafe fn numpunct_end<K: Kind>(this: *mut NumPunct<K>) {
    free((*this).grouping);
    free((*this).false_name.cast());
    free((*this).true_name.cast());
}
//= @numpunct<E>::delete
deleting!(NumPunct, numpunct_end, numpunct_delete);

//= @numpunct<E>::do_decimal_point
pub unsafe extern "C" fn numpunct_decimal_point<K: Kind>(this: *const NumPunct<K>) -> K::E {
    (*this).decimal_point
}
//= @numpunct<E>::do_thousands_sep
pub unsafe extern "C" fn numpunct_thousands_sep<K: Kind>(this: *const NumPunct<K>) -> K::E {
    (*this).thousands_sep
}
//= @numpunct<E>::do_grouping
pub unsafe extern "C" fn numpunct_grouping<K: Kind>(
    this: *const NumPunct<K>,
    to: *mut Text<u8>,
) -> *mut Text<u8> {
    to.write(Text::from(text((*this).grouping)));
    to
}
//= @numpunct<E>::do_falsename
pub unsafe extern "C" fn numpunct_false_name<K: Kind>(
    this: *const NumPunct<K>,
    to: *mut Text<K::E>,
) -> *mut Text<K::E> {
    to.write(Text::from(text((*this).false_name)));
    to
}
//= @numpunct<E>::do_truename
pub unsafe extern "C" fn numpunct_true_name<K: Kind>(
    this: *const NumPunct<K>,
    to: *mut Text<K::E>,
) -> *mut Text<K::E> {
    to.write(Text::from(text((*this).true_name)));
    to
}

// --- `std::collate` ---

#[repr(C)]
pub struct Collate<K: Kind> {
    table: *const usize,
    _references: u64,
    collation: Collation,
    _kind: PhantomData<K>,
}

class!(Collate, 1, id_collate, sv_collate, |this, _info| {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_collate.table(), 0));
    (*this).collation = _Getcoll();
});

unsafe fn collate_end<K: Kind>(this: *mut Collate<K>) {
    free((*this).collation.locale.cast_mut().cast());
}
//= @collate<E>::delete
deleting!(Collate, collate_end, collate_delete);

//= @collate<E>::do_compare
pub unsafe extern "C" fn collate_compare<K: Kind>(
    this: *const Collate<K>,
    first: *const K::E,
    first_end: *const K::E,
    second: *const K::E,
    second_end: *const K::E,
) -> i32 {
    let collation = &raw const (*this).collation;
    let result = if K::WIDE {
        let (first, second) = (first.cast(), second.cast());
        _Wcscoll(
            first,
            first_end.cast(),
            second,
            second_end.cast(),
            collation,
        )
    } else {
        let (first, second) = (first.cast(), second.cast());
        _Strcoll(
            first,
            first_end.cast(),
            second,
            second_end.cast(),
            collation,
        )
    };
    result.signum()
}

//= @collate<E>::do_transform
pub unsafe extern "C" fn collate_transform<K: Kind>(
    this: *const Collate<K>,
    to: *mut Text<K::E>,
    first: *const K::E,
    last: *const K::E,
) -> *mut Text<K::E> {
    let collation = &raw const (*this).collation;
    let mut key = Text::new();
    let mut count = between(first, last).len();
    while key.length() < count {
        key.repeat(count - key.length(), K::E::default());
        let range = key.slice_mut().as_mut_ptr_range();
        count = if K::WIDE {
            let to = (range.start.cast(), range.end.cast());
            _Wcsxfrm(to.0, to.1, first.cast(), last.cast(), collation)
        } else {
            let to = (range.start.cast(), range.end.cast());
            _Strxfrm(to.0, to.1, first.cast(), last.cast(), collation)
        };
        if count == usize::MAX {
            count = 0;
        }
    }
    key.set_length(count);
    to.write(key);
    to
}

//= @collate<E>::do_hash
pub unsafe extern "C" fn collate_hash<K: Kind>(
    this: *const Collate<K>,
    first: *const K::E,
    last: *const K::E,
) -> i32 {
    // FNV-1a.
    const START: u64 = 14_695_981_039_346_656_037;
    const PRIME: u64 = 1_099_511_628_211;
    let mut key = Text::new();
    collate_transform(this, &raw mut key, first, last);
    let bytes = key.pointer().cast::<u8>();
    let bytes = core::slice::from_raw_parts(bytes, key.length() * size_of::<K::E>());
    let hash = bytes.iter().fold(START, |hash, &byte| {
        (hash ^ byte as u64).wrapping_mul(PRIME)
    });
    hash as i32
}

// --- `std::messages`: there are no catalogues ---

#[repr(C)]
pub struct Messages<K: Kind> {
    base: Facet,
    _kind: PhantomData<K>,
}

class!(Messages, 6, id_messages, sv_messages, |this, _info| {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_messages.table(), 0));
});

//= @messages<E>::delete | @money_get<E>::delete | @money_put<E>::delete
pub unsafe extern "C" fn messages_delete<K: Kind>(this: *mut Facet, flags: u32) -> *mut Facet {
    facet_delete(this, flags)
}

//= @messages<E>::do_open
pub extern "C" fn messages_open<K: Kind>(
    _this: *const Messages<K>,
    _name: *const Text<u8>,
    _locale: *const Locale,
) -> i64 {
    -1
}
//= @messages<E>::do_get
pub unsafe extern "C" fn messages_get<K: Kind>(
    _this: *const Messages<K>,
    to: *mut Text<K::E>,
    _catalogue: i64,
    _set: i32,
    _message: i32,
    default: *const Text<K::E>,
) -> *mut Text<K::E> {
    to.write(Text::from((*default).slice()));
    to
}
//= @messages<E>::do_close
pub extern "C" fn messages_close<K: Kind>(_this: *const Messages<K>, _catalogue: i64) {}

// --- `std::moneypunct` ---

type Pattern = [u8; 4];

/// The parts of a pattern.
mod part {
    pub const SYMBOL: u8 = b'$';
    pub const SIGN: u8 = b'+';
    pub const VALUE: u8 = b'v';
    pub const SPACE: u8 = b' ';
}

/// The one of the international names (`EUR `) and that of the symbols (`€`) only differ in what
/// they take from the C library.
#[repr(C)]
pub struct MoneyPunct<K: Kind, const INTERNATIONAL: bool> {
    table: *const usize,
    _references: u64,
    grouping: *mut u8,
    decimal_point: K::E,
    thousands_sep: K::E,
    symbol: *mut K::E,
    positive: *mut K::E,
    negative: *mut K::E,
    fraction: i32,
    positive_format: Pattern,
    negative_format: Pattern,
}

/// Whichever of the two.
type Money<K> = MoneyPunct<K, false>;

impl<K: Kind, const INTERNATIONAL: bool> Class for MoneyPunct<K, INTERNATIONAL> {
    const CATEGORY: i32 = 3;
    fn id() -> Address {
        let tables = K::tables();
        if INTERNATIONAL {
            tables.id_moneypunct_intl
        } else {
            tables.id_moneypunct
        }
    }
    fn saved() -> Address {
        let tables = K::tables();
        if INTERNATIONAL {
            tables.sv_moneypunct_intl
        } else {
            tables.sv_moneypunct
        }
    }
    unsafe fn new(_info: *mut Info) -> *mut Facet {
        const WITHOUT_SIGN: i8 = 4;
        let tables = K::tables();
        let table = if INTERNATIONAL {
            tables.vt_moneypunct_intl
        } else {
            tables.vt_moneypunct
        }
        .table();
        let conversion = _Getcvt();
        let from = &*localeconv();
        let sign = |place: i8, sign, default| {
            let has_sign = (0..=WITHOUT_SIGN).contains(&place);
            widen_text(if has_sign { sign } else { default }, &conversion)
        };
        let (symbol, fraction) = if INTERNATIONAL {
            (from.int_curr_symbol, from.int_frac_digits)
        } else {
            (from.currency_symbol, from.frac_digits)
        };
        let format = |space: i8, symbol_first: i8, sign: i8| {
            if INTERNATIONAL {
                pattern(-1, -1, -1)
            } else {
                pattern(space, symbol_first, sign)
            }
        };
        let this = allocate(size_of::<Self>()).cast::<Self>();
        this.write(Self {
            table,
            _references: 0,
            grouping: widen_text(from.mon_grouping, &conversion),
            decimal_point: widen_byte(*from.mon_decimal_point, &conversion),
            thousands_sep: widen_byte(*from.mon_thousands_sep, &conversion),
            symbol: widen_text(symbol, &conversion),
            positive: sign(from.p_sign_posn, from.positive_sign, c"".as_ptr().cast()),
            negative: sign(from.n_sign_posn, from.negative_sign, c"-".as_ptr().cast()),
            fraction: if (0..i8::MAX).contains(&fraction) {
                fraction as i32
            } else {
                0
            },
            positive_format: format(from.p_sep_by_space, from.p_cs_precedes, from.p_sign_posn),
            negative_format: format(from.n_sep_by_space, from.n_cs_precedes, from.n_sign_posn),
        });
        this.cast()
    }
    unsafe fn standard(info: *mut Info) -> *mut Facet {
        let this = Self::new(info).cast::<Self>();
        (*this).positive_format = *b"$+xv";
        (*this).negative_format = *b"$+xv";
        this.cast()
    }
}

/// The order of the parts, from what the C library says: for each way of separating, whether the
/// symbol goes before, and where the sign goes.
fn pattern(space: i8, symbol_first: i8, sign: i8) -> Pattern {
    const PATTERNS: [[[&Pattern; 5]; 2]; 3] = [
        [
            [b"+v$x", b"+v$x", b"v$+x", b"v+$x", b"v$+x"],
            [b"+$vx", b"+$vx", b"$v+x", b"+$vx", b"$+vx"],
        ],
        [
            [b"+v $", b"+v $", b"v $+", b"v +$", b"v $+"],
            [b"+$ v", b"+$ v", b"$ v+", b"+$ v", b"$+ v"],
        ],
        [
            [b"+xv$", b"+ v$", b"v$ +", b"v+ $", b"v$ +"],
            [b"+x$v", b"+ $v", b"$v +", b"+ $v", b"$ +v"],
        ],
    ];
    let found = PATTERNS
        .get(space as usize)
        .and_then(|table| table.get(symbol_first as usize));
    **found
        .and_then(|row| row.get(sign as usize))
        .unwrap_or(&b"$+xv")
}

impl<K: Kind> Money<K> {
    unsafe fn of(locale: *const Locale, is_international: bool) -> *mut Self {
        if is_international {
            (*locale).facet::<MoneyPunct<K, true>>().cast()
        } else {
            (*locale).facet::<Self>().cast()
        }
    }
    unsafe fn text(this: *mut Self, slot: usize) -> Text<K::E> {
        text_of(this.cast(), slot)
    }
    unsafe fn format(this: *mut Self, slot: usize) -> Pattern {
        let mut pattern = [0; 4];
        call_virtual!(this, slot, fn(*mut Pattern) -> *mut Pattern, &mut pattern);
        pattern
    }
    unsafe fn elem(this: *mut Self, slot: usize) -> K::E {
        call_virtual!(this, slot, fn() -> K::E,)
    }
    unsafe fn fraction(this: *mut Self) -> i32 {
        call_virtual!(this, slot::FRACTION, fn() -> i32,)
    }
}

//= @moneypunct<E>::delete
pub unsafe extern "C" fn moneypunct_delete<K: Kind>(this: *mut Money<K>, flags: u32) -> *mut Facet {
    free((*this).grouping);
    free((*this).symbol.cast());
    free((*this).positive.cast());
    free((*this).negative.cast());
    facet_delete(this.cast(), flags)
}
//= @moneypunct<E>::do_decimal_point
pub unsafe extern "C" fn moneypunct_decimal_point<K: Kind>(this: *const Money<K>) -> K::E {
    (*this).decimal_point
}
//= @moneypunct<E>::do_thousands_sep
pub unsafe extern "C" fn moneypunct_thousands_sep<K: Kind>(this: *const Money<K>) -> K::E {
    (*this).thousands_sep
}
//= @moneypunct<E>::do_grouping
pub unsafe extern "C" fn moneypunct_grouping<K: Kind>(
    this: *const Money<K>,
    to: *mut Text<u8>,
) -> *mut Text<u8> {
    to.write(Text::from(text((*this).grouping)));
    to
}
//= @moneypunct<E>::do_curr_symbol
pub unsafe extern "C" fn moneypunct_symbol<K: Kind>(
    this: *const Money<K>,
    to: *mut Text<K::E>,
) -> *mut Text<K::E> {
    to.write(Text::from(text((*this).symbol)));
    to
}
//= @moneypunct<E>::do_positive_sign
pub unsafe extern "C" fn moneypunct_positive<K: Kind>(
    this: *const Money<K>,
    to: *mut Text<K::E>,
) -> *mut Text<K::E> {
    to.write(Text::from(text((*this).positive)));
    to
}
//= @moneypunct<E>::do_negative_sign
pub unsafe extern "C" fn moneypunct_negative<K: Kind>(
    this: *const Money<K>,
    to: *mut Text<K::E>,
) -> *mut Text<K::E> {
    to.write(Text::from(text((*this).negative)));
    to
}
//= @moneypunct<E>::do_frac_digits
pub unsafe extern "C" fn moneypunct_fraction<K: Kind>(this: *const Money<K>) -> i32 {
    (*this).fraction
}
//= @moneypunct<E>::do_pos_format
pub unsafe extern "C" fn moneypunct_positive_format<K: Kind>(
    this: *const Money<K>,
    to: *mut Pattern,
) -> *mut Pattern {
    to.write((*this).positive_format);
    to
}
//= @moneypunct<E>::do_neg_format
pub unsafe extern "C" fn moneypunct_negative_format<K: Kind>(
    this: *const Money<K>,
    to: *mut Pattern,
) -> *mut Pattern {
    to.write((*this).negative_format);
    to
}

// --- `std::money_get` ---

#[repr(C)]
pub struct MoneyGet<K: Kind> {
    base: Facet,
    _kind: PhantomData<K>,
}

class!(MoneyGet, 3, id_money_get, sv_money_get, |this, _info| {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_money_get.table(), 0));
});

/// The characters of an amount, as they are in the text.
struct Atoms<E>([E; 11]);

impl<E: Elem> Atoms<E> {
    const MINUS: usize = 10;

    unsafe fn of<K: Kind<E = E>>(locale: *const Locale) -> Self {
        let source = b"0123456789-".as_ptr_range();
        let mut atoms = [E::default(); 11];
        widen_many(
            Ctype::<K>::of(locale),
            source.start,
            source.end,
            atoms.as_mut_ptr(),
        );
        Self(atoms)
    }

    fn digit(&self, elem: E) -> Option<u8> {
        let found = self.0[..Self::MINUS].iter().position(|&atom| atom == elem);
        found.map(|at| b'0' + at as u8)
    }
}

/// An amount without its decorations: the digits, with those of the fraction, and maybe a minus.
unsafe fn read_money<K: Kind>(
    source: &mut Source<K>,
    is_international: bool,
    ios: *mut Base,
    atoms: &Atoms<K::E>,
) -> Option<Text<u8>> {
    let locale = (*ios).locale;
    let punct = Money::<K>::of(locale, is_international);
    let ctype = Ctype::<K>::of(locale);
    let mut is_negative = false;
    let mut sign = Text::<K::E>::new();
    let mut value = Text::<u8>::new();
    for (at, part) in Money::format(punct, slot::NEGATIVE_FORMAT)
        .into_iter()
        .enumerate()
    {
        let is_last = at == 3;
        match part {
            part::SYMBOL => {
                let symbol = Money::text(punct, slot::CURRENCY);
                let first = symbol.slice().first().copied().unwrap_or_default();
                let next = source.peek();
                let is_optional = (*ios).flags & flag::SHOWBASE == 0;
                let is_missing = (is_optional && next.is_some_and(|next| next != first))
                    || (is_last && sign.length() <= 1 && next != Some(first));
                if !is_missing {
                    for &elem in symbol.slice() {
                        if !source.accept(elem) {
                            return None;
                        }
                    }
                }
            }
            part::SIGN => {
                let Some(next) = source.peek() else {
                    continue;
                };
                let positive = Money::text(punct, slot::POSITIVE);
                let negative = Money::text(punct, slot::NEGATIVE);
                if positive.slice().first() == Some(&next) {
                    source.advance();
                    sign = positive;
                } else if negative.slice().first() == Some(&next) {
                    source.advance();
                    sign = negative;
                    is_negative = true;
                } else if positive.length() != 0 && negative.length() == 0 {
                    is_negative = true;
                }
            }
            part::VALUE => read_amount(source, punct, atoms, &mut value)?,
            _ if is_last => {}
            _ => {
                let mut any = false;
                while let Some(next) = source.peek()
                    && Ctype::is_space(ctype, next)
                {
                    source.advance();
                    any = true;
                }
                if part == part::SPACE && !any {
                    return None;
                }
            }
        }
    }
    for &elem in sign.slice().iter().skip(1) {
        if !source.accept(elem) {
            return None;
        }
    }
    if is_negative {
        value.insert(0, 1, b'-');
    }
    Some(value)
}

/// The number itself.
unsafe fn read_amount<K: Kind>(
    source: &mut Source<K>,
    punct: *mut Money<K>,
    atoms: &Atoms<K::E>,
    value: &mut Text<u8>,
) -> Option<()> {
    let fraction = Money::fraction(punct);
    let sizes = text_of::<u8>(punct.cast(), slot::GROUPING);
    let mut separator = K::E::default();
    if matches!(sizes.slice().first(), Some(0..=126)) {
        separator = Money::elem(punct, slot::THOUSANDS_SEP);
    }
    let has_groups = separator != K::E::default();
    let mut groups = Groups::new(false);
    while let Some(next) = source.peek() {
        if let Some(digit) = atoms.digit(next) {
            value.push(digit);
            groups.digit();
        } else if has_groups && next == separator && !groups.is_empty() {
            groups.separator();
        } else {
            break;
        }
        source.advance();
    }
    if has_groups && groups.is_wrong(sizes.slice()) {
        return None;
    }
    let point = Money::elem(punct, slot::DECIMAL_POINT);
    let mut seen = 0;
    if point != K::E::default() && source.accept(point) {
        while seen < fraction
            && let Some(digit) = source.peek().and_then(|next| atoms.digit(next))
        {
            value.push(digit);
            source.advance();
            seen += 1;
        }
        if seen < fraction {
            return None;
        }
    }
    if value.length() == 0 {
        return None;
    }
    value.repeat((fraction - seen).max(0) as usize, b'0');
    Some(())
}

/// Reads and says how the stream is left.
unsafe fn get_money<K: Kind>(
    first: *mut In<K>,
    last: *mut In<K>,
    is_international: bool,
    ios: *mut Base,
    state: *mut i32,
    keep: impl FnOnce(&Text<u8>, &Atoms<K::E>) -> bool,
) -> In<K> {
    let mut source = Source::new(first, last);
    let atoms = Atoms::of::<K>((*ios).locale);
    let value = read_money(&mut source, is_international, ios, &atoms);
    if source.is_end() {
        *state |= state::EOF;
    }
    if !value.is_some_and(|value| keep(&value, &atoms)) {
        *state |= state::FAIL;
    }
    source.position()
}

//= @money_get<E>::do_get(ldouble&)
pub unsafe extern "C" fn money_get_number<K: Kind>(
    _this: *const MoneyGet<K>,
    to: *mut In<K>,
    first: *mut In<K>,
    last: *mut In<K>,
    is_international: bool,
    ios: *mut Base,
    state: *mut i32,
    value: *mut f64,
) -> *mut In<K> {
    let end = get_money(first, last, is_international, ios, state, |digits, _| {
        let (mut end, mut error) = (ptr::null(), 0);
        let number = _Stodx(digits.pointer(), &mut end, 0, &mut error);
        let is_good = !ptr::eq(end, digits.pointer()) && error == 0;
        if is_good {
            *value = number;
        }
        is_good
    });
    to.write(end);
    to
}

//= @money_get<E>::do_get(string<E>&)
pub unsafe extern "C" fn money_get_text<K: Kind>(
    _this: *const MoneyGet<K>,
    to: *mut In<K>,
    first: *mut In<K>,
    last: *mut In<K>,
    is_international: bool,
    ios: *mut Base,
    state: *mut i32,
    value: *mut Text<K::E>,
) -> *mut In<K> {
    let end = get_money(
        first,
        last,
        is_international,
        ios,
        state,
        |digits, atoms| {
            (*value).clear();
            for &digit in digits.slice() {
                let at = if digit == b'-' {
                    Atoms::<K::E>::MINUS
                } else {
                    (digit - b'0') as usize
                };
                (*value).push(atoms.0[at]);
            }
            true
        },
    );
    to.write(end);
    to
}

// --- `std::money_put` ---

#[repr(C)]
pub struct MoneyPut<K: Kind> {
    base: Facet,
    _kind: PhantomData<K>,
}

class!(MoneyPut, 3, id_money_put, sv_money_put, |this, _info| {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_money_put.table(), 0));
});

unsafe fn write_money<K: Kind>(
    dest: &mut Out<K>,
    is_international: bool,
    ios: *mut Base,
    fill: K::E,
    is_negative: bool,
    mut value: Text<K::E>,
    zero: K::E,
) {
    let punct = Money::<K>::of((*ios).locale, is_international);
    let fraction = Money::fraction(punct).unsigned_abs() as usize;
    if value.length() <= fraction {
        value.insert(0, fraction - value.length() + 1, zero);
    } else {
        let sizes = text_of::<u8>(punct.cast(), slot::GROUPING);
        if matches!(sizes.slice().first(), Some(1..=126)) {
            let separator = Money::elem(punct, slot::THOUSANDS_SEP);
            let end = value.length() - fraction;
            crate::numput::group(&mut value, 0, end, sizes.slice(), separator);
        }
    }
    let (format, sign) = if is_negative {
        (slot::NEGATIVE_FORMAT, slot::NEGATIVE)
    } else {
        (slot::POSITIVE_FORMAT, slot::POSITIVE)
    };
    let (format, sign) = (Money::format(punct, format), Money::text(punct, sign));
    let symbol = if (*ios).flags & flag::SHOWBASE != 0 {
        Money::text(punct, slot::CURRENCY)
    } else {
        Text::new()
    };
    let has_space = format[..3].iter().any(|part| matches!(part, b' ' | b'x'));
    let spaces = format.iter().filter(|&&part| part == part::SPACE).count();
    let length =
        symbol.length() + sign.length() + value.length() + (fraction > 0) as usize + spaces;
    let mut left = ((*ios).width.max(0) as usize).saturating_sub(length);
    let adjust = (*ios).flags & flag::ADJUST;
    if adjust != flag::LEFT && !(adjust == flag::INTERNAL && has_space) {
        dest.fill(fill, left);
        left = 0;
    }
    for (at, part) in format.into_iter().enumerate() {
        match part {
            part::SYMBOL => dest.put_all(symbol.slice()),
            part::SIGN => dest.put_all(&sign.slice()[..sign.length().min(1)]),
            part::VALUE => {
                let (whole, rest) = value.slice().split_at(value.length() - fraction);
                dest.put_all(whole);
                if fraction > 0 {
                    dest.put(Money::elem(punct, slot::DECIMAL_POINT));
                    dest.put_all(rest);
                }
            }
            _ => {
                if part == part::SPACE {
                    dest.put(fill);
                }
                if at != 3 && adjust == flag::INTERNAL {
                    dest.fill(fill, left);
                    left = 0;
                }
            }
        }
    }
    // The sign can have more characters, which go at the end: "(5)".
    dest.put_all(&sign.slice()[sign.length().min(1)..]);
    dest.fill(fill, left);
    (*ios).width = 0;
}

//= @money_put<E>::do_put(ldouble)
pub unsafe extern "C" fn money_put_number<K: Kind>(
    _this: *const MoneyPut<K>,
    to: *mut Out<K>,
    dest: *mut Out<K>,
    is_international: bool,
    ios: *mut Base,
    fill: K::E,
    value: f64,
) -> *mut Out<K> {
    const STANDARD: u64 = 2;
    let mut dest = *dest;
    let is_negative = value < 0.0;
    let mut value = value.abs();
    // So that it fits; the zeros are put afterwards.
    let mut zeros = 0;
    while value >= 1e35 && zeros < 5000 {
        value /= 1e10;
        zeros += 10;
    }
    let mut digits = [0; 40];
    let (pointer, format) = (digits.as_mut_ptr(), c"%.0f".as_ptr().cast());
    let count =
        __stdio_common_vsprintf(STANDARD, pointer, digits.len(), format, 0, &value.to_bits());
    if count > 0 {
        let ctype = Ctype::<K>::of((*ios).locale);
        let zero = Ctype::widen(ctype, b'0');
        let mut text = Text::new();
        text.repeat(count as usize, zero);
        widen_many(
            ctype,
            digits.as_ptr(),
            digits.as_ptr().add(count as usize),
            text.pointer(),
        );
        text.repeat(zeros, zero);
        write_money(
            &mut dest,
            is_international,
            ios,
            fill,
            is_negative,
            text,
            zero,
        );
    }
    to.write(dest);
    to
}

//= @money_put<E>::do_put(const string<E>&)
pub unsafe extern "C" fn money_put_text<K: Kind>(
    _this: *const MoneyPut<K>,
    to: *mut Out<K>,
    dest: *mut Out<K>,
    is_international: bool,
    ios: *mut Base,
    fill: K::E,
    value: *const Text<K::E>,
) -> *mut Out<K> {
    let mut dest = *dest;
    let atoms = Atoms::of::<K>((*ios).locale);
    let digits = (*value).slice();
    let is_negative = digits.first() == Some(&atoms.0[Atoms::<K::E>::MINUS]);
    let digits = &digits[is_negative as usize..];
    let count = digits
        .iter()
        .take_while(|&&elem| atoms.digit(elem).is_some())
        .count();
    let zero = atoms.0[0];
    let mut text = Text::from(&digits[..count]);
    if count == 0 {
        text.push(zero);
    }
    write_money(
        &mut dest,
        is_international,
        ios,
        fill,
        is_negative,
        text,
        zero,
    );
    to.write(dest);
    to
}
