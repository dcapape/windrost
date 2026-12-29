//! `std::locale`: a counted reference to a list of facets, each one with something that depends on
//! the language: how numbers are written, the names of the months, the encoding...

use crate::kind::{Address, Kind, Narrow, Short, Wide};
use crate::locinfo::{ALL, Info, Yarn, mask};
use crate::throw::boxed;
use crate::{call_virtual, crt, lock};
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

/// `std::locale::facet`: how all of them start.
#[repr(C)]
pub struct Facet {
    pub table: *const usize,
    references: AtomicU32,
    _unused: u32,
}

impl Facet {
    pub const fn new(table: *const usize, references: usize) -> Self {
        Self {
            table,
            references: AtomicU32::new(references as u32),
            _unused: 0,
        }
    }

    pub unsafe fn retain(this: *mut Self) {
        const RETAIN: usize = 1;
        call_virtual!(this, RETAIN, fn(),);
    }

    /// Releases it, and destroys it if it was the last reference.
    pub unsafe fn release(this: *mut Self) {
        const RELEASE: usize = 2;
        let last = call_virtual!(this, RELEASE, fn() -> *mut Facet,);
        if !last.is_null() {
            Self::delete(last);
        }
    }

    pub unsafe fn delete(this: *mut Self) {
        call_virtual!(this, 0, fn(u32) -> *mut Facet, 1);
    }
}

unsafe extern "C" {
    static vt_facet: usize;
    static vt_facet_base: usize;
    static vt_locimp: usize;
    /// `locale::id::_Id_cnt`.
    static mut id_count: i32;
    /// `locale::_Locimp::_Clocptr`: the classic one.
    static mut classic_list: *mut List;
}

//= _Facet_base::ctor() | _Facet_base::ctor(const _Facet_base&)
pub unsafe extern "C" fn facet_base(this: *mut *const usize) -> *mut *const usize {
    this.write(&raw const vt_facet_base);
    this
}
//= _Facet_base::dtor()
pub extern "C" fn facet_base_end(_this: *mut Facet) {}
//= _Facet_base::operator=(const _Facet_base&) | _Crt_new_delete::operator=(_Crt_new_delete&&)
//= _Crt_new_delete::operator=(const _Crt_new_delete&)
pub extern "C" fn facet_base_assign(this: *mut u8) -> *mut u8 {
    this
}

//= locale::facet::ctor(u64)
pub unsafe extern "C" fn facet(this: *mut Facet, references: usize) -> *mut Facet {
    this.write(Facet::new(&raw const vt_facet, references));
    this
}
//= locale::facet::default ctor closure()
pub unsafe extern "C" fn facet_default(this: *mut Facet) {
    facet(this, 0);
}
//= locale::facet::dtor()
pub extern "C" fn facet_end(_this: *mut Facet) {}

/// Deleting destructor of the ones that have nothing to free.
//= @facet::delete
pub unsafe extern "C" fn facet_delete(this: *mut Facet, flags: u32) -> *mut Facet {
    if flags & 1 != 0 {
        crt::free(this.cast());
    }
    this
}

/// Writes the deleting destructor of a class from its destructor.
#[macro_export]
macro_rules! deleting {
    ($type:ident, $dtor:ident, $delete:ident) => {
        pub unsafe extern "C" fn $delete<K: $crate::kind::Kind>(
            this: *mut $type<K>,
            flags: u32,
        ) -> *mut $type<K> {
            $dtor(this);
            if flags & 1 != 0 {
                $crate::crt::free(this.cast());
            }
            this
        }
    };
}

//= locale::facet::_Incref()
pub unsafe extern "C" fn facet_retain(this: *mut Facet) {
    (*this).references.fetch_add(1, Ordering::Relaxed);
}
//= locale::facet::_Decref()
pub unsafe extern "C" fn facet_release(this: *mut Facet) -> *mut Facet {
    if (*this).references.fetch_sub(1, Ordering::AcqRel) == 1 {
        this
    } else {
        ptr::null_mut()
    }
}
//= static u64 locale::facet::_Getcat(const locale::facet**,const locale*)
pub extern "C" fn facet_category(_to: *mut *const Facet, _locale: *const Locale) -> usize {
    usize::MAX
}

/// `std::locale::id`: the place of a kind of facet in the list.
#[repr(C)]
pub struct Id(usize);

//= locale::id::ctor(u64)
pub unsafe extern "C" fn id(this: *mut Id, value: usize) -> *mut Id {
    this.write(Id(value));
    this
}
//= locale::id::default ctor closure()
pub unsafe extern "C" fn id_default(this: *mut Id) {
    id(this, 0);
}
/// It is given the first time it is needed.
//= locale::id::operator u64()
pub unsafe extern "C" fn id_index(this: *mut Id) -> usize {
    if (*this).0 == 0 {
        lock::with(lock::LOCALE, || {
            if (*this).0 == 0 {
                id_count += 1;
                (*this).0 = id_count as usize;
            }
        });
    }
    (*this).0
}

/// A class of facet: where its identifier is and how one is made.
pub trait Class {
    /// Category of the C library.
    const CATEGORY: i32;
    fn id() -> Address;
    /// Where the one made for those locales that do not have it is kept.
    fn saved() -> Address;
    /// One without references, with what the current locale says.
    unsafe fn new(info: *mut Info) -> *mut Facet;
    /// The one for the locales that do not have it.
    unsafe fn standard(info: *mut Info) -> *mut Facet {
        Self::new(info)
    }
}

/// `_Getcat`: the category and, if there is where to leave it, a new one for a locale.
pub unsafe fn category<C: Class>(to: *mut *const Facet, locale: *const Locale) -> usize {
    if !to.is_null() && (*to).is_null() {
        Info::with((*locale).name(), |info| *to = C::standard(info));
    }
    C::CATEGORY as usize
}

/// `std::locale`.
#[repr(C)]
pub struct Locale {
    _unused: u64,
    list: *mut List,
}

/// `std::locale::_Locimp`.
#[repr(C)]
pub struct List {
    base: Facet,
    facets: *mut *mut Facet,
    count: usize,
    categories: i32,
    /// What it does not have is looked for in the global one.
    is_transparent: bool,
    name: Yarn<u8>,
}

// SAFETY: it is only modified with the lock of the locales.
unsafe impl Sync for Locale {}

impl Clone for Locale {
    fn clone(&self) -> Self {
        // SAFETY: while there is one, its list is there.
        unsafe { Facet::retain(self.list.cast()) };
        Self::of(self.list)
    }
}

impl Drop for Locale {
    fn drop(&mut self) {
        if !self.list.is_null() {
            // SAFETY: it was its reference.
            unsafe { Facet::release(self.list.cast()) };
        }
    }
}

impl Locale {
    pub const NONE: Self = Self::of(ptr::null_mut());

    const fn of(list: *mut List) -> Self {
        Self { _unused: 0, list }
    }

    /// The global one.
    pub fn current() -> Self {
        Self::of(init(true))
    }

    /// Destroys one that is in a block of its own.
    pub unsafe fn delete(this: *mut Self) {
        if !this.is_null() {
            this.drop_in_place();
            crt::free(this.cast());
        }
    }

    pub fn name(&self) -> *const u8 {
        // SAFETY: as in `clone`.
        match unsafe { self.list.as_ref() } {
            Some(list) => list.name.text(),
            None => c"".as_ptr().cast(),
        }
    }

    /// `std::use_facet`. It is valid while the locale is, or forever if it did not have it.
    pub unsafe fn facet<C: Class>(&self) -> *mut Facet {
        let at = id_index(C::id().0.cast());
        // Without the lock in the usual case: the list of a locale in use does not change.
        let found = List::get(self.list, at);
        if !found.is_null() {
            return found;
        }
        lock::with(lock::LOCALE, || {
            if (*self.list).is_transparent {
                let found = List::get(global(), at);
                if !found.is_null() {
                    return found;
                }
            }
            let saved = C::saved().0.cast::<*const Facet>();
            if (*saved).is_null() {
                category::<C>(saved, self);
                Facet::retain((*saved).cast_mut());
            }
            (*saved).cast_mut()
        })
    }
}

impl List {
    unsafe fn get(this: *mut Self, at: usize) -> *mut Facet {
        if at < (*this).count {
            *(*this).facets.add(at)
        } else {
            ptr::null_mut()
        }
    }

    unsafe fn add<C: Class>(
        this: *mut Self,
        info: *mut Info,
        categories: i32,
        from: *const Locale,
    ) {
        if mask(C::CATEGORY) & categories == 0 {
            return;
        }
        let facet = match from.as_ref() {
            Some(from) => from.facet::<C>(),
            None => C::new(info),
        };
        list_add(this, facet, id_index(C::id().0.cast()));
    }
}

//= locale::_Locimp::ctor(bool)
pub unsafe extern "C" fn list(this: *mut List, is_transparent: bool) -> *mut List {
    this.write(List {
        base: Facet::new(&raw const vt_locimp, 1),
        facets: ptr::null_mut(),
        count: 0,
        categories: 0,
        is_transparent,
        name: Yarn::new(),
    });
    (*this).name.set(c"*".as_ptr().cast());
    this
}

//= locale::_Locimp::ctor(const locale::_Locimp&)
pub unsafe extern "C" fn list_copy(this: *mut List, from: *const List) -> *mut List {
    list(this, (*from).is_transparent);
    (*this).count = (*from).count;
    (*this).categories = (*from).categories;
    (*this).name.set((*from).name.text());
    list_fill(this, from);
    this
}

//= static locale::_Locimp* locale::_Locimp::_New_Locimp(bool)
pub unsafe extern "C" fn list_new(is_transparent: bool) -> *mut List {
    list(
        crate::throw::allocate(size_of::<List>()).cast(),
        is_transparent,
    )
}

//= static locale::_Locimp* locale::_Locimp::_New_Locimp(const locale::_Locimp&)
pub unsafe extern "C" fn list_new_copy(from: *const List) -> *mut List {
    list_copy(crate::throw::allocate(size_of::<List>()).cast(), from)
}

/// Second half of the copy constructor. The classic one is empty: its facets are made for whoever
/// copies it.
//= static void locale::_Locimp::_Locimp_ctor(locale::_Locimp*,const locale::_Locimp&)
pub unsafe extern "C" fn list_fill(this: *mut List, from: *const List) {
    if ptr::eq(from, classic_list) {
        Info::with(c"C".as_ptr().cast(), |info| {
            list_make(info, ALL, this, ptr::null());
        });
        return;
    }
    let count = (*this).count;
    if count == 0 {
        return;
    }
    let facets = crt::malloc(count * 8).cast::<*mut Facet>();
    (*this).facets = facets;
    if facets.is_null() {
        crate::throw::_Xbad_alloc();
    }
    lock::with(lock::LOCALE, || {
        for at in 0..count {
            let facet = *(*from).facets.add(at);
            facets.add(at).write(facet);
            if !facet.is_null() {
                Facet::retain(facet);
            }
        }
    });
}

//= static void locale::_Locimp::_Locimp_dtor(locale::_Locimp*)
pub unsafe extern "C" fn list_empty(this: *mut List) {
    lock::with(lock::LOCALE, || {
        for at in (0..(*this).count).rev() {
            let facet = *(*this).facets.add(at);
            if !facet.is_null() {
                Facet::release(facet);
            }
        }
        crt::free((*this).facets.cast());
    });
}

//= locale::_Locimp::dtor()
pub unsafe extern "C" fn list_end(this: *mut List) {
    list_empty(this);
    (*this).name.tidy();
}

//= @locimp::delete
pub unsafe extern "C" fn list_delete(this: *mut List, flags: u32) -> *mut List {
    list_end(this);
    if flags & 1 != 0 {
        crt::free(this.cast());
    }
    this
}

//= locale::_Locimp::_Addfac(locale::facet*,u64)
//= static void locale::_Locimp::_Locimp_Addfac(locale::_Locimp*,locale::facet*,u64)
pub unsafe extern "C" fn list_add(this: *mut List, facet: *mut Facet, at: usize) {
    /// They grow all at once, because there are always about this many.
    const LEAST: usize = 40;
    lock::with(lock::LOCALE, || {
        let old = (*this).count;
        if old <= at {
            let count = (at + 1).max(LEAST);
            let facets = crt::realloc((*this).facets.cast(), count * 8).cast::<*mut Facet>();
            if facets.is_null() {
                crate::throw::_Xbad_alloc();
            }
            for at in old..count {
                facets.add(at).write(ptr::null_mut());
            }
            (*this).facets = facets;
            (*this).count = count;
        }
        Facet::retain(facet);
        let old = (*this).facets.add(at).replace(facet);
        if !old.is_null() {
            Facet::release(old);
        }
    });
}

//= static locale::_Locimp* locale::_Locimp::_Makeloc(const _Locinfo&,int,locale::_Locimp*,const locale*)
pub unsafe extern "C" fn list_make(
    info: *mut Info,
    categories: i32,
    this: *mut List,
    from: *const Locale,
) -> *mut List {
    use crate::{codecvt, ctype, numget, numput, punct};
    List::add::<ctype::Ctype<Narrow>>(this, info, categories, from);
    List::add::<numget::NumGet<Narrow>>(this, info, categories, from);
    List::add::<numput::NumPut<Narrow>>(this, info, categories, from);
    List::add::<punct::NumPunct<Narrow>>(this, info, categories, from);
    List::add::<codecvt::Codecvt<Narrow>>(this, info, categories, from);
    list_make_rest(info, categories, this, from);
    list_make_wide(info, categories, this, from);
    list_make_short(info, categories, this, from);
    (*this).categories |= categories;
    (*this).name.set((*info).name());
    this
}

unsafe fn make_common<K: Kind>(
    info: *mut Info,
    categories: i32,
    this: *mut List,
    from: *const Locale,
) {
    use crate::{punct, timeget, timeput};
    List::add::<punct::Collate<K>>(this, info, categories, from);
    List::add::<punct::Messages<K>>(this, info, categories, from);
    List::add::<punct::MoneyGet<K>>(this, info, categories, from);
    List::add::<punct::MoneyPut<K>>(this, info, categories, from);
    List::add::<punct::MoneyPunct<K, false>>(this, info, categories, from);
    List::add::<punct::MoneyPunct<K, true>>(this, info, categories, from);
    List::add::<timeget::TimeGet<K>>(this, info, categories, from);
    List::add::<timeput::TimePut<K>>(this, info, categories, from);
}

unsafe fn make_wide<K: Kind<E = u16>>(
    info: *mut Info,
    categories: i32,
    this: *mut List,
    from: *const Locale,
) {
    use crate::{codecvt, ctype, numget, numput, punct};
    List::add::<ctype::Ctype<K>>(this, info, categories, from);
    List::add::<numget::NumGet<K>>(this, info, categories, from);
    List::add::<numput::NumPut<K>>(this, info, categories, from);
    List::add::<punct::NumPunct<K>>(this, info, categories, from);
    make_common::<K>(info, categories, this, from);
    List::add::<codecvt::Codecvt<K>>(this, info, categories, from);
}

//= static void locale::_Locimp::_Makexloc(const _Locinfo&,int,locale::_Locimp*,const locale*)
pub unsafe extern "C" fn list_make_rest(
    info: *mut Info,
    categories: i32,
    this: *mut List,
    from: *const Locale,
) {
    make_common::<Narrow>(info, categories, this, from);
}

//= static void locale::_Locimp::_Makewloc(const _Locinfo&,int,locale::_Locimp*,const locale*)
pub unsafe extern "C" fn list_make_wide(
    info: *mut Info,
    categories: i32,
    this: *mut List,
    from: *const Locale,
) {
    make_wide::<Wide>(info, categories, this, from);
}

//= static void locale::_Locimp::_Makeushloc(const _Locinfo&,int,locale::_Locimp*,const locale*)
pub unsafe extern "C" fn list_make_short(
    info: *mut Info,
    categories: i32,
    this: *mut List,
    from: *const Locale,
) {
    make_wide::<Short>(info, categories, this, from);
}

// --- The global one and the classic one ---

static mut GLOBAL: *mut List = ptr::null_mut();
static mut CLASSIC: Locale = Locale::NONE;

//= static locale::_Locimp* locale::_Getgloballocale()
pub extern "C" fn global() -> *mut List {
    // SAFETY: an address is read whole.
    unsafe { GLOBAL }
}

//= static void locale::_Setgloballocale(void*)
pub unsafe extern "C" fn set_global(list: *mut List) {
    GLOBAL = list;
}

//= static locale::_Locimp* locale::_Init(bool)
pub extern "C" fn init(retain: bool) -> *mut List {
    // SAFETY: what is static is only touched with the lock.
    lock::with(lock::LOCALE, || unsafe {
        if global().is_null() {
            let new = list_new(false);
            (*new).categories = ALL;
            (*new).name.set(c"C".as_ptr().cast());
            Facet::retain(new.cast());
            set_global(new);
            (*(&raw mut CLASSIC)).list = new;
            classic_list = new;
        }
        if retain {
            Facet::retain(global().cast());
        }
        global()
    })
}

//= static const locale& locale::classic()
pub extern "C" fn classic() -> *const Locale {
    init(false);
    &raw const CLASSIC
}

//= static locale locale::empty()
pub unsafe extern "C" fn empty(to: *mut Locale) -> *mut Locale {
    init(false);
    to.write(Locale::of(list_new(true)));
    to
}

//= static locale locale::global(const locale&)
pub unsafe extern "C" fn replace_global(to: *mut Locale, new: *const Locale) -> *mut Locale {
    to.write(Locale::current());
    lock::with(lock::LOCALE, || {
        let (old, new) = (global(), (*new).list);
        if ptr::eq(old, new) {
            return;
        }
        Facet::retain(new.cast());
        set_global(new);
        Facet::release(old.cast());
        let name = (*new).name.text();
        let categories = (*new).categories & ALL;
        if categories == ALL {
            crt::setlocale(crt::LC_ALL, name);
            return;
        }
        for category in (0..=5).filter(|&category| mask(category) & categories != 0) {
            crt::setlocale(category, name);
        }
    });
    to
}

/// A locale in a block of its own, as the streams keep it.
pub fn boxed_current() -> *mut Locale {
    boxed(Locale::current())
}
