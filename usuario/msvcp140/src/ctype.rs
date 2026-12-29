//! `std::ctype`: letters, digits, spaces, and changing the case.

use crate::call_virtual;
use crate::convert::*;
use crate::crt::{State, between, free, text};
use crate::deleting;
use crate::kind::{Address, Elem, Kind, Narrow};
use crate::locale::{Class, Facet, Locale, category};
use crate::locinfo::Info;
use crate::throw::allocate;
use core::marker::PhantomData;
use core::ptr;

/// The `wchar_t` one goes on with a `Conversion`.
#[repr(C)]
pub struct Ctype<K: Kind> {
    pub table: *const usize,
    _references: u64,
    ctypes: Ctypes,
    _kind: PhantomData<K>,
}

mod slot {
    // Those of `ctype<char>`, which are the ones of `wchar_t` minus the four that only it has.
    pub const TOLOWER: usize = 4;
    pub const TOUPPER: usize = 6;
    pub const WIDEN_MANY: usize = 7;
    pub const WIDEN: usize = 8;
    pub const NARROW_MANY: usize = 9;
    pub const NARROW: usize = 10;
    pub const ONLY_WIDE: usize = 4;
    pub const IS_MANY: usize = 3;
    pub const IS: usize = 4;
    pub const SCAN_IS: usize = 5;
    pub const SCAN_NOT: usize = 6;
}

const SPACE: i16 = 8 | 0x40;

impl<K: Kind> Class for Ctype<K> {
    const CATEGORY: i32 = 2;
    fn id() -> Address {
        K::tables().id_ctype
    }
    fn saved() -> Address {
        K::tables().sv_ctype
    }
    unsafe fn new(info: *mut Info) -> *mut Facet {
        let conversion = if K::WIDE { size_of::<Conversion>() } else { 0 };
        let this = allocate(size_of::<Self>() + conversion).cast::<Self>();
        ctor(this, info, 0).cast()
    }
}

impl<K: Kind> Ctype<K> {
    /// The place of a function in the table.
    const fn at(slot: usize) -> usize {
        if K::WIDE {
            slot + slot::ONLY_WIDE
        } else {
            slot
        }
    }

    unsafe fn conversion(this: *const Self) -> *mut Conversion {
        this.add(1).cast_mut().cast()
    }

    pub unsafe fn of(locale: *const Locale) -> *mut Self {
        (*locale).facet::<Self>().cast()
    }

    pub unsafe fn is(this: *mut Self, mask: i16, elem: K::E) -> bool {
        if K::WIDE {
            call_virtual!(this, slot::IS, fn(i16, K::E) -> bool, mask, elem)
        } else {
            *(*this).ctypes.table.add(elem.code() as usize) & mask as u16 != 0
        }
    }
    pub unsafe fn is_space(this: *mut Self, elem: K::E) -> bool {
        Self::is(this, SPACE, elem)
    }
    pub unsafe fn is_digit(this: *mut Self, elem: K::E) -> bool {
        const DIGIT: i16 = 4;
        Self::is(this, DIGIT, elem)
    }
    pub unsafe fn widen(this: *mut Self, byte: u8) -> K::E {
        call_virtual!(this, Self::at(slot::WIDEN), fn(u8) -> K::E, byte)
    }
    /// Its byte, or zero.
    pub unsafe fn narrow(this: *mut Self, elem: K::E) -> u8 {
        call_virtual!(this, Self::at(slot::NARROW), fn(K::E, u8) -> u8, elem, 0)
    }
    pub unsafe fn lower(this: *mut Self, elem: K::E) -> K::E {
        call_virtual!(this, Self::at(slot::TOLOWER), fn(K::E) -> K::E, elem)
    }
}

/// `_Maklocchr`: a byte as a character, or zero.
pub unsafe fn widen_byte<E: Elem>(byte: u8, conversion: *const Conversion) -> E {
    if size_of::<E>() == 1 {
        return E::new(byte as u32);
    }
    let mut elem = 0;
    let mut state = State::default();
    _Mbrtowc(&mut elem, &byte, 1, &mut state, conversion);
    E::new(elem as u32)
}

/// `_Maklocstr`: a text of the C library as a new one.
pub unsafe fn widen_text<E: Elem>(from: *const u8, conversion: *const Conversion) -> *mut E {
    let from = text(from);
    // There are never more characters than bytes.
    let new = allocate((from.len() + 1) * size_of::<E>()).cast::<E>();
    let (mut at, mut count) = (0, 0);
    while at < from.len() {
        let (mut elem, mut bytes) = (from[at] as u16, 1);
        if size_of::<E>() > 1 {
            let mut state = State::default();
            let left = from.len() - at;
            bytes = _Mbrtowc(&mut elem, &from[at], left, &mut state, conversion);
        }
        if bytes <= 0 {
            break;
        }
        at += bytes as usize;
        new.add(count).write(E::new(elem as u32));
        count += 1;
    }
    new.add(count).write(E::default());
    new
}

//= ctype_base::ctor(u64)
pub unsafe extern "C" fn base(this: *mut Facet, references: usize) -> *mut Facet {
    unsafe extern "C" {
        static vt_ctype_base: usize;
    }
    this.write(Facet::new(&raw const vt_ctype_base, references));
    this
}
//= ctype_base::default ctor closure()
pub unsafe extern "C" fn base_default(this: *mut Facet) {
    base(this, 0);
}
//= ctype_base::dtor()
pub extern "C" fn base_end(_this: *mut Facet) {}

//= ctype<E>::ctor(const _Locinfo&,u64)
pub unsafe extern "C" fn ctor<K: Kind>(
    this: *mut Ctype<K>,
    info: *mut Info,
    references: usize,
) -> *mut Ctype<K> {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_ctype.table(), references));
    init(this, info);
    this
}

//= wg: ctype<E>::ctor(u64)
pub unsafe extern "C" fn ctor_wide<K: Kind>(
    this: *mut Ctype<K>,
    references: usize,
) -> *mut Ctype<K> {
    Info::with(c"C".as_ptr().cast(), |info| {
        ctor(this, info, references);
    });
    this
}

//= c: ctype<E>::ctor(const short*,bool,u64)
pub unsafe extern "C" fn ctor_table<K: Kind>(
    this: *mut Ctype<K>,
    table: *const u16,
    owned: bool,
    references: usize,
) -> *mut Ctype<K> {
    ctor_wide(this, references);
    tidy(this);
    (*this).ctypes.locale = ptr::null();
    let is_classic = table.is_null();
    (*this).ctypes.table = if is_classic {
        classic_table::<K>()
    } else {
        table
    };
    (*this).ctypes.owned = -((owned && !is_classic) as i32);
    this
}

//= ctype<E>::default ctor closure()
pub unsafe extern "C" fn ctor_default<K: Kind>(this: *mut Ctype<K>) {
    if K::WIDE {
        ctor_wide(this, 0);
    } else {
        ctor_table(this, ptr::null(), false, 0);
    }
}

//= ctype<E>::_Init(const _Locinfo&)
pub unsafe extern "C" fn init<K: Kind>(this: *mut Ctype<K>, _info: *mut Info) {
    (*this).ctypes = _Getctype();
    if K::WIDE {
        Ctype::conversion(this).write(_Getcvt());
    }
}

//= ctype<E>::dtor() | ctype<E>::_Tidy()
pub unsafe extern "C" fn tidy<K: Kind>(this: *mut Ctype<K>) {
    let ctypes = &(*this).ctypes;
    // `delete[]` is also `free`.
    if ctypes.owned != 0 {
        free(ctypes.table.cast_mut().cast());
    }
    free(ctypes.locale.cast_mut().cast());
}

//= @ctype<E>::delete
deleting!(Ctype, tidy, delete);

//= static u64 ctype<E>::_Getcat(const locale::facet**,const locale*)
pub unsafe extern "C" fn getcat<K: Kind>(to: *mut *const Facet, locale: *const Locale) -> usize {
    category::<Ctype<K>>(to, locale)
}

//= c: ctype<E>::table()
pub unsafe extern "C" fn table<K: Kind>(this: *const Ctype<K>) -> *const u16 {
    (*this).ctypes.table
}

//= c: static const short* ctype<E>::classic_table()
pub unsafe extern "C" fn classic_table<K: Kind>() -> *const u16 {
    table(Ctype::<Narrow>::of(crate::locale::classic()))
}

// --- What the programs call ---

//= ctype<E>::is(short,E)
pub unsafe extern "C" fn is<K: Kind>(this: *mut Ctype<K>, mask: i16, elem: K::E) -> bool {
    Ctype::is(this, mask, elem)
}

//= ctype<E>::is(const E*,const E*,short*)
pub unsafe extern "C" fn is_many<K: Kind>(
    this: *mut Ctype<K>,
    first: *const K::E,
    last: *const K::E,
    to: *mut i16,
) -> *const K::E {
    type P<K> = *const <K as Kind>::E;
    if K::WIDE {
        return call_virtual!(
            this,
            slot::IS_MANY,
            fn(P<K>, P<K>, *mut i16) -> P<K>,
            first,
            last,
            to
        );
    }
    for (at, elem) in between(first, last).iter().enumerate() {
        *to.add(at) = *(*this).ctypes.table.add(elem.code() as usize) as i16;
    }
    last
}

/// The first one that is, or is not, of a class.
unsafe fn scan<K: Kind>(
    this: *mut Ctype<K>,
    mask: i16,
    first: *const K::E,
    last: *const K::E,
    wanted: bool,
) -> *const K::E {
    let mut found = between(first, last).iter();
    found
        .find(|&&elem| Ctype::is(this, mask, elem) == wanted)
        .map_or(last, |elem| elem)
}

//= ctype<E>::scan_is(short,const E*,const E*)
pub unsafe extern "C" fn scan_is<K: Kind>(
    this: *mut Ctype<K>,
    mask: i16,
    first: *const K::E,
    last: *const K::E,
) -> *const K::E {
    type P<K> = *const <K as Kind>::E;
    if K::WIDE {
        let slot = slot::SCAN_IS;
        return call_virtual!(this, slot, fn(i16, P<K>, P<K>) -> P<K>, mask, first, last);
    }
    scan(this, mask, first, last, true)
}

//= ctype<E>::scan_not(short,const E*,const E*)
pub unsafe extern "C" fn scan_not<K: Kind>(
    this: *mut Ctype<K>,
    mask: i16,
    first: *const K::E,
    last: *const K::E,
) -> *const K::E {
    type P<K> = *const <K as Kind>::E;
    if K::WIDE {
        let slot = slot::SCAN_NOT;
        return call_virtual!(this, slot, fn(i16, P<K>, P<K>) -> P<K>, mask, first, last);
    }
    scan(this, mask, first, last, false)
}

//= ctype<E>::tolower(E)
pub unsafe extern "C" fn tolower<K: Kind>(this: *mut Ctype<K>, elem: K::E) -> K::E {
    Ctype::lower(this, elem)
}

//= ctype<E>::toupper(E)
pub unsafe extern "C" fn toupper<K: Kind>(this: *mut Ctype<K>, elem: K::E) -> K::E {
    call_virtual!(this, Ctype::<K>::at(slot::TOUPPER), fn(K::E) -> K::E, elem)
}

unsafe fn change_many<K: Kind>(
    this: *mut Ctype<K>,
    slot: usize,
    first: *mut K::E,
    last: *const K::E,
) -> *const K::E {
    type P<K> = *const <K as Kind>::E;
    let slot = Ctype::<K>::at(slot);
    call_virtual!(this, slot, fn(*mut K::E, P<K>) -> P<K>, first, last)
}

//= ctype<E>::tolower(E*,const E*)
pub unsafe extern "C" fn tolower_many<K: Kind>(
    this: *mut Ctype<K>,
    first: *mut K::E,
    last: *const K::E,
) -> *const K::E {
    // The one for many goes before the one for a single character.
    change_many(this, slot::TOLOWER - 1, first, last)
}

//= ctype<E>::toupper(E*,const E*)
pub unsafe extern "C" fn toupper_many<K: Kind>(
    this: *mut Ctype<K>,
    first: *mut K::E,
    last: *const K::E,
) -> *const K::E {
    change_many(this, slot::TOUPPER - 1, first, last)
}

//= ctype<E>::widen(char) | ctype<E>::widen(E)
pub unsafe extern "C" fn widen<K: Kind>(this: *mut Ctype<K>, byte: u8) -> K::E {
    Ctype::widen(this, byte)
}

//= ctype<E>::widen(const char*,const char*,E*) | ctype<E>::widen(const E*,const E*,E*)
pub unsafe extern "C" fn widen_many<K: Kind>(
    this: *mut Ctype<K>,
    first: *const u8,
    last: *const u8,
    to: *mut K::E,
) -> *const u8 {
    type B = *const u8;
    let slot = Ctype::<K>::at(slot::WIDEN_MANY);
    call_virtual!(this, slot, fn(B, B, *mut K::E) -> B, first, last, to)
}

//= ctype<E>::narrow(E,char) | ctype<E>::narrow(E,E)
pub unsafe extern "C" fn narrow<K: Kind>(this: *mut Ctype<K>, elem: K::E, default: u8) -> u8 {
    let slot = Ctype::<K>::at(slot::NARROW);
    call_virtual!(this, slot, fn(K::E, u8) -> u8, elem, default)
}

//= ctype<E>::narrow(const E*,const E*,char,char*) | ctype<E>::narrow(const E*,const E*,E,E*)
pub unsafe extern "C" fn narrow_many<K: Kind>(
    this: *mut Ctype<K>,
    first: *const K::E,
    last: *const K::E,
    default: u8,
    to: *mut u8,
) -> *const K::E {
    type P<K> = *const <K as Kind>::E;
    let slot = Ctype::<K>::at(slot::NARROW_MANY);
    call_virtual!(
        this,
        slot,
        fn(P<K>, P<K>, u8, *mut u8) -> P<K>,
        first,
        last,
        default,
        to
    )
}

// --- What its table has ---

//= wg: ctype<E>::do_is(short,E)
pub unsafe extern "C" fn do_is<K: Kind<E = u16>>(
    this: *mut Ctype<K>,
    mask: i16,
    elem: u16,
) -> bool {
    _Getwctype(elem, &(*this).ctypes) & mask != 0
}

//= wg: ctype<E>::do_is(const E*,const E*,short*)
pub unsafe extern "C" fn do_is_many<K: Kind<E = u16>>(
    this: *mut Ctype<K>,
    first: *const u16,
    last: *const u16,
    to: *mut i16,
) -> *const u16 {
    _Getwctypes(first, last, to, &(*this).ctypes)
}

//= wg: ctype<E>::do_scan_is(short,const E*,const E*)
pub unsafe extern "C" fn do_scan_is<K: Kind>(
    this: *mut Ctype<K>,
    mask: i16,
    first: *const K::E,
    last: *const K::E,
) -> *const K::E {
    scan(this, mask, first, last, true)
}

//= wg: ctype<E>::do_scan_not(short,const E*,const E*)
pub unsafe extern "C" fn do_scan_not<K: Kind>(
    this: *mut Ctype<K>,
    mask: i16,
    first: *const K::E,
    last: *const K::E,
) -> *const K::E {
    scan(this, mask, first, last, false)
}

//= ctype<E>::do_tolower(E)
pub unsafe extern "C" fn do_tolower<K: Kind>(this: *mut Ctype<K>, elem: K::E) -> K::E {
    let ctypes = &raw const (*this).ctypes;
    K::E::new(if K::WIDE {
        _Towlower(elem.code() as u16, ctypes) as u32
    } else {
        _Tolower(elem.code() as i32, ctypes) as u32
    })
}

//= ctype<E>::do_toupper(E)
pub unsafe extern "C" fn do_toupper<K: Kind>(this: *mut Ctype<K>, elem: K::E) -> K::E {
    let ctypes = &raw const (*this).ctypes;
    K::E::new(if K::WIDE {
        _Towupper(elem.code() as u16, ctypes) as u32
    } else {
        _Toupper(elem.code() as i32, ctypes) as u32
    })
}

//= ctype<E>::do_tolower(E*,const E*)
pub unsafe extern "C" fn do_tolower_many<K: Kind>(
    this: *mut Ctype<K>,
    first: *mut K::E,
    last: *const K::E,
) -> *const K::E {
    for at in 0..between(first, last).len() {
        *first.add(at) = do_tolower(this, *first.add(at));
    }
    last
}

//= ctype<E>::do_toupper(E*,const E*)
pub unsafe extern "C" fn do_toupper_many<K: Kind>(
    this: *mut Ctype<K>,
    first: *mut K::E,
    last: *const K::E,
) -> *const K::E {
    for at in 0..between(first, last).len() {
        *first.add(at) = do_toupper(this, *first.add(at));
    }
    last
}

//= ctype<E>::do_widen(char) | ctype<E>::do_widen(E) | ctype<E>::_Dowiden(char)
pub unsafe extern "C" fn do_widen<K: Kind>(this: *mut Ctype<K>, byte: u8) -> K::E {
    const BAD: u32 = 0xFFFF;
    if !K::WIDE {
        return K::elem(byte);
    }
    let (mut elem, mut state) = (0, State::default());
    let bytes = _Mbrtowc(&mut elem, &byte, 1, &mut state, Ctype::conversion(this));
    K::E::new(if bytes < 0 { BAD } else { elem as u32 })
}

//= ctype<E>::do_widen(const char*,const char*,E*) | ctype<E>::do_widen(const E*,const E*,E*)
pub unsafe extern "C" fn do_widen_many<K: Kind>(
    this: *mut Ctype<K>,
    first: *const u8,
    last: *const u8,
    to: *mut K::E,
) -> *const u8 {
    for (at, &byte) in between(first, last).iter().enumerate() {
        *to.add(at) = do_widen(this, byte);
    }
    last
}

//= ctype<E>::do_narrow(E,char) | ctype<E>::do_narrow(E,E) | ctype<E>::_Donarrow(E,char)
pub unsafe extern "C" fn do_narrow<K: Kind>(this: *mut Ctype<K>, elem: K::E, default: u8) -> u8 {
    if !K::WIDE {
        return elem.code() as u8;
    }
    let (mut bytes, mut state) = ([0; 5], State::default());
    let elem = elem.code() as u16;
    match _Wcrtomb(
        bytes.as_mut_ptr(),
        elem,
        &mut state,
        Ctype::conversion(this),
    ) {
        1 => bytes[0],
        _ => default,
    }
}

//= ctype<E>::do_narrow(const E*,const E*,char,char*) | ctype<E>::do_narrow(const E*,const E*,E,E*)
pub unsafe extern "C" fn do_narrow_many<K: Kind>(
    this: *mut Ctype<K>,
    first: *const K::E,
    last: *const K::E,
    default: u8,
    to: *mut u8,
) -> *const K::E {
    for (at, &elem) in between(first, last).iter().enumerate() {
        *to.add(at) = do_narrow(this, elem, default);
    }
    last
}
