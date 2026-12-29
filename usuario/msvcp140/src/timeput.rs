//! `std::time_put`: writes dates and times, with the `strftime` of the C library.
//!
//! Adapted from `<xloctime>` of Microsoft's standard library.

use crate::call_virtual;
use crate::crt::{_Strftime, _Wcsftime, _errno, Tm, between};
use crate::ctype::Ctype;
use crate::deleting;
use crate::ios::{Base, state};
use crate::iterator::Out;
use crate::kind::{Address, Elem, Kind};
use crate::locale::{Class, Facet, Locale, category};
use crate::locinfo::{Info, TimeNames};
use crate::text::Text;
use crate::throw::allocate;
use core::marker::PhantomData;

#[repr(C)]
pub struct TimePut<K: Kind> {
    pub table: *const usize,
    _references: u64,
    names: TimeNames,
    _kind: PhantomData<K>,
}

impl<K: Kind> Class for TimePut<K> {
    const CATEGORY: i32 = 5;
    fn id() -> Address {
        K::tables().id_time_put
    }
    fn saved() -> Address {
        K::tables().sv_time_put
    }
    unsafe fn new(info: *mut Info) -> *mut Facet {
        ctor(allocate(size_of::<Self>()).cast::<Self>(), info, 0).cast()
    }
}

//= time_put<E>::ctor(const _Locinfo&,u64)
pub unsafe extern "C" fn ctor<K: Kind>(
    this: *mut TimePut<K>,
    _info: *mut Info,
    references: usize,
) -> *mut TimePut<K> {
    this.cast::<Facet>()
        .write(Facet::new(K::tables().vt_time_put.table(), references));
    (&raw mut (*this).names).write(TimeNames::current::<K>());
    this
}
//= time_put<E>::ctor(const char*,u64)
pub unsafe extern "C" fn ctor_name<K: Kind>(
    this: *mut TimePut<K>,
    name: *const u8,
    references: usize,
) -> *mut TimePut<K> {
    Info::with(name, |info| {
        ctor(this, info, references);
    });
    this
}
//= time_put<E>::ctor(u64)
pub unsafe extern "C" fn ctor_classic<K: Kind>(
    this: *mut TimePut<K>,
    references: usize,
) -> *mut TimePut<K> {
    ctor_name(this, c"C".as_ptr().cast(), references)
}
//= time_put<E>::default ctor closure()
pub unsafe extern "C" fn ctor_default<K: Kind>(this: *mut TimePut<K>) {
    ctor_classic(this, 0);
}
//= time_put<E>::_Init(const _Locinfo&)
pub unsafe extern "C" fn init<K: Kind>(this: *mut TimePut<K>, _info: *mut Info) {
    (*this).names = TimeNames::current::<K>();
}
//= time_put<E>::dtor()
pub unsafe extern "C" fn dtor<K: Kind>(this: *mut TimePut<K>) {
    (&raw mut (*this).names).drop_in_place();
}
//= @time_put<E>::delete
deleting!(TimePut, dtor, delete);

//= static u64 time_put<E>::_Getcat(const locale::facet**,const locale*)
pub unsafe extern "C" fn getcat<K: Kind>(to: *mut *const Facet, locale: *const Locale) -> usize {
    category::<TimePut<K>>(to, locale)
}

type Ios = *mut Base;
type Dest<K> = *mut Out<K>;

//= time_put<E>::put(out<E>,ios_base&,E,const tm*,E,E)
//= time_put<E>::put(out<E>,ios_base&,E,const tm*,char,char)
pub unsafe extern "C" fn put<K: Kind>(
    this: *mut TimePut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    time: *const Tm,
    letter: u8,
    modifier: u8,
) -> Dest<K> {
    const DO_PUT: usize = 3;
    let mut dest = *dest;
    type D<K> = Dest<K>;
    call_virtual!(
        this,
        DO_PUT,
        fn(D<K>, D<K>, Ios, K::E, *const Tm, u8, u8) -> D<K>,
        to,
        &mut dest,
        ios,
        fill,
        time,
        letter,
        modifier
    )
}

/// The letters that `strftime` knows, each with the fields it needs: what is out of place would
/// make it fail.
const LETTERS: &[(&[u8], &[u8])] = &[
    (b"VzZnt", b""),
    (b"S", b"S"),
    (b"M", b"M"),
    (b"HIp", b"H"),
    (b"de", b"d"),
    (b"bBmh", b"m"),
    (b"CyY", b"y"),
    (b"j", b"j"),
    (b"aAuw", b"w"),
    (b"UW", b"wj"),
    (b"R", b"HM"),
    (b"DxF", b"ymd"),
    (b"gG", b"ywj"),
    (b"rXT", b"HMS"),
    (b"c", b"wmdHMSy"),
];

fn is_right(time: &Tm, field: u8) -> bool {
    match field {
        b'S' => (0..=60).contains(&time.sec),
        b'M' => (0..=59).contains(&time.min),
        b'H' => (0..=23).contains(&time.hour),
        b'd' => (1..=31).contains(&time.mday),
        b'm' => (0..=11).contains(&time.mon),
        b'y' => (-1900..=8099).contains(&time.year),
        b'j' => (0..=365).contains(&time.yday),
        _ => (0..=6).contains(&time.wday),
    }
}

//= time_put<E>::put(out<E>,ios_base&,E,const tm*,const E*,const E*)
pub unsafe extern "C" fn put_format<K: Kind>(
    this: *mut TimePut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    fill: K::E,
    time: *const Tm,
    format: *const K::E,
    format_end: *const K::E,
) -> Dest<K> {
    let ctype = Ctype::<K>::of((*ios).locale);
    let mut dest = *dest;
    let mut format = between(format, format_end);
    while let [elem, rest @ ..] = format {
        if Ctype::narrow(ctype, *elem) != b'%' {
            dest.put(*elem);
            format = rest;
            continue;
        }
        let byte = |at: usize| rest.get(at).map(|&elem| Ctype::narrow(ctype, elem));
        let has_modifier = matches!(byte(0), Some(b'E' | b'O' | b'Q' | b'#'));
        let count = 1 + has_modifier as usize;
        let known = byte(count - 1).and_then(|letter| {
            let known = LETTERS
                .iter()
                .find(|(letters, _)| letters.contains(&letter));
            known.map(|&(_, fields)| (letter, fields))
        });
        match known {
            Some((letter, fields)) => {
                let time = time.as_ref();
                if time.is_some_and(|time| fields.iter().all(|&field| is_right(time, field))) {
                    let modifier = if has_modifier {
                        byte(0).unwrap_or(0)
                    } else {
                        0
                    };
                    let time = time.map_or(core::ptr::null(), |time| time);
                    let mut next = dest;
                    put(
                        this, &mut next, &mut dest, ios, fill, time, letter, modifier,
                    );
                    dest = next;
                } else {
                    dest.put(K::elem(b'?'));
                }
            }
            None if !has_modifier && byte(0) == Some(b'%') => dest.put(*elem),
            // As it is, whether it is not known or not whole.
            None => {
                dest.put(*elem);
                dest.put_all(&rest[..count.min(rest.len())]);
            }
        }
        format = &rest[count.min(rest.len())..];
    }
    to.write(dest);
    to
}

//= time_put<E>::do_put(out<E>,ios_base&,E,const tm*,E,E)
//= time_put<E>::do_put(out<E>,ios_base&,E,const tm*,char,char)
pub unsafe extern "C" fn do_put<K: Kind>(
    this: *const TimePut<K>,
    to: Dest<K>,
    dest: Dest<K>,
    ios: Ios,
    _fill: K::E,
    time: *const Tm,
    letter: u8,
    modifier: u8,
) -> Dest<K> {
    const EINVAL: i32 = 22;
    let mut dest = *dest;
    // The mark is for telling an empty result from the lack of room.
    let mut format = [
        K::elem(b'!'),
        K::elem(b'%'),
        K::elem(letter),
        K::E::new(0),
        K::E::new(0),
    ];
    if modifier != 0 {
        format[2] = K::elem(modifier);
        format[3] = K::elem(letter);
    }
    let names = (*this).names.0;
    let error = _errno();
    let old = *error;
    let mut text = Text::<K::E>::new();
    let mut room = 16;
    loop {
        text.repeat(room, K::E::default());
        let (size, pointer) = (text.length(), text.pointer());
        *error = 0;
        let count = if K::WIDE {
            _Wcsftime(pointer.cast(), size, format.as_ptr().cast(), time, names)
        } else {
            _Strftime(pointer.cast(), size, format.as_ptr().cast(), time, names)
        };
        if count > 0 {
            *error = old;
            dest.put_all(&text.slice()[1..count]);
            break;
        }
        if *error == EINVAL {
            crate::ios::base_setstate(ios, state::BAD);
            break;
        }
        room *= 2;
    }
    to.write(dest);
    to
}
