//! `std::_Locinfo`: while it lives, the C library uses the locale it was given, and the facets
//! take from there what they need. It holds the lock of the locales meanwhile.

use crate::convert::*;
use crate::crt::*;
use crate::kind::{Elem, Kind};
use crate::lock;
use crate::throw::runtime_error;
use core::ffi::CStr;
use core::ptr;

/// `std::_Yarn`: a text of its own, ended in zero, or none.
#[repr(C)]
pub struct Yarn<E: Elem> {
    pointer: *mut E,
    empty: E,
}

impl<E: Elem> Yarn<E> {
    pub fn new() -> Self {
        Self {
            pointer: ptr::null_mut(),
            empty: E::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pointer.is_null()
    }

    /// Never null.
    pub fn text(&self) -> *const E {
        if self.is_empty() {
            &self.empty
        } else {
            self.pointer
        }
    }

    pub unsafe fn set(&mut self, text: *const E) {
        if ptr::eq(self.pointer, text) {
            return;
        }
        self.tidy();
        if !text.is_null() {
            let size = length(text) + 1;
            self.pointer = malloc(size * size_of::<E>()).cast();
            if !self.pointer.is_null() {
                ptr::copy_nonoverlapping(text, self.pointer, size);
            }
        }
    }

    pub fn tidy(&mut self) {
        // SAFETY: the text is its own.
        unsafe { free(self.pointer.cast()) };
        self.pointer = ptr::null_mut();
    }
}

impl<E: Elem> Drop for Yarn<E> {
    fn drop(&mut self) {
        self.tidy();
    }
}

//= _Yarn<E>::ctor()
pub unsafe extern "C" fn yarn<K: Kind>(this: *mut Yarn<K::E>) -> *mut Yarn<K::E> {
    this.write(Yarn::new());
    this
}
//= _Yarn<E>::ctor(const E*)
pub unsafe extern "C" fn yarn_text<K: Kind>(
    this: *mut Yarn<K::E>,
    text: *const K::E,
) -> *mut Yarn<K::E> {
    yarn_set::<K>(yarn::<K>(this), text)
}
//= _Yarn<E>::ctor(const _Yarn<E>&)
pub unsafe extern "C" fn yarn_copy<K: Kind>(
    this: *mut Yarn<K::E>,
    from: *const Yarn<K::E>,
) -> *mut Yarn<K::E> {
    yarn_text::<K>(this, (*from).pointer)
}
//= _Yarn<E>::dtor() | _Yarn<E>::_Tidy()
pub unsafe extern "C" fn yarn_tidy<K: Kind>(this: *mut Yarn<K::E>) {
    (*this).tidy();
}
//= _Yarn<E>::operator=(const E*)
pub unsafe extern "C" fn yarn_set<K: Kind>(
    this: *mut Yarn<K::E>,
    text: *const K::E,
) -> *mut Yarn<K::E> {
    (*this).set(text);
    this
}
//= _Yarn<E>::operator=(const _Yarn<E>&)
pub unsafe extern "C" fn yarn_assign<K: Kind>(
    this: *mut Yarn<K::E>,
    from: *const Yarn<K::E>,
) -> *mut Yarn<K::E> {
    yarn_set::<K>(this, (*from).pointer)
}
//= _Yarn<E>::_Empty() | _Yarn<E>::empty()
pub unsafe extern "C" fn yarn_is_empty<K: Kind>(this: *const Yarn<K::E>) -> bool {
    (*this).is_empty()
}
//= _Yarn<E>::_C_str() | _Yarn<E>::c_str()
pub unsafe extern "C" fn yarn_c_str<K: Kind>(this: *const Yarn<K::E>) -> *const K::E {
    (*this).text()
}

/// `std::_Timevec`: the names that `strftime` uses. Copying it hands it over.
#[repr(C)]
pub struct TimeNames(pub *mut u8);

impl TimeNames {
    pub fn current<K: Kind>() -> Self {
        // SAFETY: they receive nothing.
        Self(unsafe {
            if K::WIDE {
                _W_Gettnames()
            } else {
                _Gettnames()
            }
        })
    }
}

impl Drop for TimeNames {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe { free(self.0) };
    }
}

//= _Timevec::ctor(void*)
pub unsafe extern "C" fn names(this: *mut TimeNames, names: *mut u8) -> *mut TimeNames {
    this.write(TimeNames(names));
    this
}
//= _Timevec::default ctor closure()
pub unsafe extern "C" fn names_empty(this: *mut TimeNames) {
    names(this, ptr::null_mut());
}
//= _Timevec::ctor(const _Timevec&)
pub unsafe extern "C" fn names_copy(this: *mut TimeNames, from: *mut TimeNames) -> *mut TimeNames {
    names(this, core::mem::replace(&mut (*from).0, ptr::null_mut()))
}
//= _Timevec::operator=(const _Timevec&)
pub unsafe extern "C" fn names_assign(
    this: *mut TimeNames,
    from: *mut TimeNames,
) -> *mut TimeNames {
    if !ptr::eq(this, from) {
        this.drop_in_place();
        names_copy(this, from);
    }
    this
}
//= _Timevec::dtor()
pub unsafe extern "C" fn names_end(this: *mut TimeNames) {
    this.drop_in_place();
}
//= _Timevec::_Getptr()
pub unsafe extern "C" fn names_pointer(this: *const TimeNames) -> *mut u8 {
    (*this).0
}

/// `std::_Locinfo`.
#[repr(C)]
pub struct Info {
    lock: i32,
    days: Yarn<u8>,
    months: Yarn<u8>,
    wide_days: Yarn<u16>,
    wide_months: Yarn<u16>,
    /// The name to return to, which is really in `wchar_t`.
    old: Yarn<u16>,
    name: Yarn<u8>,
}

const _: () = assert!(size_of::<Info>() == 104);

/// The name of a locale that has none.
const UNNAMED: &CStr = c"*";
/// All the categories, as bits.
pub const ALL: i32 = 0x3F;
/// The last one that the C library knows.
const LAST: i32 = 5;

/// The bit of a category of the C library.
pub const fn mask(category: i32) -> i32 {
    (1 << category) >> 1
}

fn bad_name() -> ! {
    runtime_error(c"bad locale name")
}

impl Info {
    /// Runs something with a locale set.
    pub unsafe fn with(name: *const u8, mut body: impl FnMut(*mut Info)) {
        let mut info = core::mem::MaybeUninit::uninit();
        let info: *mut Info = info.as_mut_ptr();
        ctor(info, name);
        crate::seh::finally(|| body(info), || dtor(info));
    }

    unsafe fn prepare(this: *mut Info) {
        lock::acquire(lock::LOCALE);
        this.write(Info {
            lock: lock::LOCALE,
            days: Yarn::new(),
            months: Yarn::new(),
            wide_days: Yarn::new(),
            wide_months: Yarn::new(),
            old: Yarn::new(),
            name: Yarn::new(),
        });
    }

    pub fn name(&self) -> *const u8 {
        self.name.text()
    }

    pub fn has_no_name(&self) -> bool {
        // SAFETY: it always ends in zero.
        unsafe { text(self.name()) == UNNAMED.to_bytes() }
    }
}

//= _Locinfo::ctor(const char*)
pub unsafe extern "C" fn ctor(this: *mut Info, name: *const u8) -> *mut Info {
    if name.is_null() {
        bad_name();
    }
    Info::prepare(this);
    start(this, name);
    this
}

//= _Locinfo::default ctor closure()
pub unsafe extern "C" fn ctor_default(this: *mut Info) {
    ctor(this, c"C".as_ptr().cast());
}

//= _Locinfo::ctor(int,const char*)
pub unsafe extern "C" fn ctor_categories(
    this: *mut Info,
    categories: i32,
    name: *const u8,
) -> *mut Info {
    if name.is_null() {
        bad_name();
    }
    Info::prepare(this);
    start_categories(this, categories, name);
    this
}

//= _Locinfo::dtor()
pub unsafe extern "C" fn dtor(this: *mut Info) {
    stop(this);
    let kind = (*this).lock;
    this.drop_in_place();
    lock::release(kind);
}

//= static void _Locinfo::_Locinfo_ctor(_Locinfo*,const char*)
pub unsafe extern "C" fn start(this: *mut Info, name: *const u8) {
    (*this).old.set(_wsetlocale(LC_ALL, ptr::null()));
    let name = if name.is_null() {
        name
    } else {
        setlocale(LC_ALL, name)
    };
    (*this).name.set(if name.is_null() {
        UNNAMED.as_ptr().cast()
    } else {
        name
    });
}

//= static void _Locinfo::_Locinfo_ctor(_Locinfo*,int,const char*)
pub unsafe extern "C" fn start_categories(this: *mut Info, categories: i32, name: *const u8) {
    (*this).old.set(_wsetlocale(LC_ALL, ptr::null()));
    add(this, categories, name);
}

//= static void _Locinfo::_Locinfo_dtor(_Locinfo*)
pub unsafe extern "C" fn stop(this: *mut Info) {
    // Without a name, it goes back to that of the system.
    _wsetlocale(LC_ALL, (*this).old.text());
}

//= _Locinfo::_Addcats(int,const char*)
//= static _Locinfo& _Locinfo::_Locinfo_Addcats(_Locinfo*,int,const char*)
pub unsafe extern "C" fn add(this: *mut Info, categories: i32, name: *const u8) -> *mut Info {
    if name.is_null() {
        bad_name();
    }
    let mut whole = ptr::null();
    if text(name) != UNNAMED.to_bytes() {
        if categories == 0 {
            whole = setlocale(LC_ALL, ptr::null());
        } else {
            if categories != ALL {
                for category in (0..=LAST).filter(|&category| mask(category) & categories != 0) {
                    setlocale(category, name);
                }
            }
            whole = setlocale(LC_ALL, name);
        }
    }
    if whole.is_null() {
        (*this).name.set(UNNAMED.as_ptr().cast());
    } else if !(*this).has_no_name() {
        (*this).name.set(whole);
    }
    this
}

//= _Locinfo::_Getname()
pub unsafe extern "C" fn name(this: *const Info) -> *const u8 {
    (*this).name()
}
//= _Locinfo::_Getcoll()
pub unsafe extern "C" fn collation(_this: *const Info, to: *mut Collation) -> *mut Collation {
    to.write(_Getcoll());
    to
}
//= _Locinfo::_Getctype()
pub unsafe extern "C" fn ctypes(_this: *const Info, to: *mut Ctypes) -> *mut Ctypes {
    to.write(_Getctype());
    to
}
//= _Locinfo::_Getcvt()
pub unsafe extern "C" fn conversion(_this: *const Info, to: *mut Conversion) -> *mut Conversion {
    to.write(_Getcvt());
    to
}
//= _Locinfo::_Getlconv()
pub unsafe extern "C" fn conventions(_this: *const Info) -> *const Conventions {
    localeconv()
}
//= _Locinfo::_Getdateorder()
pub extern "C" fn date_order(_this: *const Info) -> i32 {
    _Getdateorder()
}
//= _Locinfo::_Getfalse()
pub extern "C" fn false_name(_this: *const Info) -> *const u8 {
    c"false".as_ptr().cast()
}
//= _Locinfo::_Gettrue()
pub extern "C" fn true_name(_this: *const Info) -> *const u8 {
    c"true".as_ptr().cast()
}
//= _Locinfo::_Gettnames()
pub unsafe extern "C" fn time_names(_this: *const Info, to: *mut TimeNames) -> *mut TimeNames {
    to.write(TimeNames::current::<crate::kind::Narrow>());
    to
}
//= _Locinfo::_W_Gettnames()
pub unsafe extern "C" fn wide_time_names(_this: *const Info, to: *mut TimeNames) -> *mut TimeNames {
    to.write(TimeNames::current::<crate::kind::Wide>());
    to
}

/// Keeps a text that the C library has just allocated.
unsafe fn keep<E: Elem>(yarn: &mut Yarn<E>, text: *mut E) -> *const E {
    if !text.is_null() {
        yarn.set(text);
        free(text.cast());
    }
    yarn.text()
}

//= _Locinfo::_Getdays()
pub unsafe extern "C" fn days(this: *mut Info) -> *const u8 {
    keep(&mut (*this).days, _Getdays())
}
//= _Locinfo::_Getmonths()
pub unsafe extern "C" fn months(this: *mut Info) -> *const u8 {
    keep(&mut (*this).months, _Getmonths())
}
//= _Locinfo::_W_Getdays()
pub unsafe extern "C" fn wide_days(this: *mut Info) -> *const u16 {
    keep(&mut (*this).wide_days, _W_Getdays())
}
//= _Locinfo::_W_Getmonths()
pub unsafe extern "C" fn wide_months(this: *mut Info) -> *const u16 {
    keep(&mut (*this).wide_months, _W_Getmonths())
}
