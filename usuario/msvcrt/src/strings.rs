//! Null-terminated texts, of bytes and of UTF-16.

use crate::ctype::{tolower, toupper, towlower, towupper};
use crate::errno::{self, EINVAL, ERANGE, thread_data};
use crate::memory::malloc;
use core::cmp::Ordering;
use core::ptr;

/// Text unit: byte or UTF-16.
pub trait Unit: Copy + Default + Eq + Ord + 'static {
    fn code(self) -> u32;
    fn from_code(code: u32) -> Self;
    fn lower(self) -> Self;
    fn upper(self) -> Self;
}

impl Unit for u8 {
    fn code(self) -> u32 {
        self as u32
    }

    fn from_code(code: u32) -> Self {
        code as u8
    }

    fn lower(self) -> Self {
        tolower(self as i32) as u8
    }

    fn upper(self) -> Self {
        toupper(self as i32) as u8
    }
}

impl Unit for u16 {
    fn code(self) -> u32 {
        self as u32
    }

    fn from_code(code: u32) -> Self {
        code as u16
    }

    fn lower(self) -> Self {
        towlower(self)
    }

    fn upper(self) -> Self {
        towupper(self)
    }
}

pub unsafe fn length<T: Unit>(text: *const T, maximum: usize) -> usize {
    let mut count = 0;
    while count < maximum && unsafe { *text.add(count) } != T::default() {
        count += 1;
    }
    count
}

/// The text without the null; if the pointer is null, empty.
pub unsafe fn slice<'a, T: Unit>(text: *const T) -> &'a [T] {
    if text.is_null() {
        return &[];
    }
    unsafe { core::slice::from_raw_parts(text, length(text, usize::MAX)) }
}

pub unsafe fn bytes<'a>(text: *const u8) -> &'a [u8] {
    unsafe { slice(text) }
}

pub unsafe fn wide<'a>(text: *const u16) -> &'a [u16] {
    unsafe { slice(text) }
}

/// Copies a text and the null.
pub unsafe fn put<T: Unit>(target: *mut T, text: &[T]) {
    unsafe {
        target.copy_from(text.as_ptr(), text.len());
        *target.add(text.len()) = T::default();
    }
}

/// Copy in new memory, freed by whoever receives it.
pub fn duplicate<T: Unit>(text: &[T]) -> *mut T {
    let target = malloc((text.len() + 1) * size_of::<T>()).cast::<T>();
    if !target.is_null() {
        // SAFETY: it has just been reserved with that size.
        unsafe { put(target, text) };
    }
    target
}

fn sign(ordering: Ordering) -> i32 {
    ordering as i32
}

/// Compares up to the null or up to `maximum`, passing each unit through `key` first.
unsafe fn compare<T: Unit>(
    a: *const T,
    b: *const T,
    maximum: usize,
    key: impl Fn(T) -> T,
) -> (i32, i32) {
    for i in 0..maximum {
        let (x, y) = unsafe { (key(*a.add(i)), key(*b.add(i))) };
        if x != y || x == T::default() {
            return (x.code() as i32, y.code() as i32);
        }
    }
    (0, 0)
}

unsafe fn find<T: Unit>(text: *const T, wanted: T) -> *const T {
    let mut at = text;
    unsafe {
        loop {
            if *at == wanted {
                return at;
            }
            if *at == T::default() {
                return ptr::null();
            }
            at = at.add(1);
        }
    }
}

unsafe fn find_last<T: Unit>(text: *const T, wanted: T) -> *const T {
    unsafe {
        let count = length(text, usize::MAX) + 1;
        let mut positions = (0..count).rev();
        positions
            .find(|&i| *text.add(i) == wanted)
            .map_or(ptr::null(), |i| text.add(i))
    }
}

unsafe fn find_text<T: Unit>(text: *const T, wanted: *const T) -> *const T {
    unsafe {
        let (text, wanted) = (slice(text), slice(wanted));
        if wanted.is_empty() {
            return text.as_ptr();
        }
        let mut windows = text.windows(wanted.len());
        windows
            .position(|window| window[0] == wanted[0] && window == wanted)
            .map_or(ptr::null(), |i| text.as_ptr().add(i))
    }
}

/// How many consecutive units are (or are not) in the set.
unsafe fn span<T: Unit>(text: *const T, set: *const T, inside: bool) -> usize {
    unsafe {
        let (text, set) = (slice(text), slice(set));
        let mut units = text.iter();
        units
            .position(|c| set.contains(c) != inside)
            .unwrap_or(text.len())
    }
}

unsafe fn token<T: Unit>(text: *mut T, set: *const T, next: &mut u64) -> *mut T {
    unsafe {
        let mut start = if text.is_null() {
            *next as *mut T
        } else {
            text
        };
        if start.is_null() {
            return start;
        }
        start = start.add(span(start, set, true));
        if *start == T::default() {
            *next = 0;
            return ptr::null_mut();
        }
        let end = start.add(span(start, set, false));
        *next = 0;
        if *end != T::default() {
            *end = T::default();
            *next = end.add(1) as u64;
        }
        start
    }
}

/// Copies or appends with checks: `used` is what the destination already has.
unsafe fn checked<T: Unit>(target: *mut T, size: usize, used: usize, text: &[T]) -> i32 {
    if used + text.len() >= size {
        unsafe { *target = T::default() };
        errno::set(ERANGE);
        return ERANGE;
    }
    unsafe { put(target.add(used), text) };
    0
}

/// What the variants with a limit copy; `usize::MAX` is "whatever fits".
unsafe fn limited<'a, T: Unit>(from: *const T, count: usize, room: usize) -> (&'a [T], bool) {
    const TRUNCATE: usize = usize::MAX;
    unsafe {
        if count == TRUNCATE {
            let text = slice(from);
            let cut = text.len() >= room;
            return (&text[..text.len().min(room.saturating_sub(1))], cut);
        }
        (
            core::slice::from_raw_parts(from, length(from, count)),
            false,
        )
    }
}

const TRUNCATED: i32 = 80;

/// The same functions for bytes and for UTF-16.
macro_rules! family {
    ($unit:ty, $token:ident, $nlen:ident $cpy:ident $ncpy:ident $cat:ident $ncat:ident
     $cmp:ident $ncmp:ident $coll:ident $icmp:ident $nicmp:ident $icoll:ident
     $icmp_l:ident $nicmp_l:ident $chr:ident $rchr:ident $str:ident $spn:ident $cspn:ident $pbrk:ident
     $tok:ident $tok_s:ident $dup:ident $lwr:ident $upr:ident $rev:ident $set:ident $nset:ident
     $cpy_s:ident $ncpy_s:ident $cat_s:ident $ncat_s:ident $lwr_s:ident $upr_s:ident
     $xfrm:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $nlen(text: *const $unit, maximum: usize) -> usize {
            unsafe { length(text, maximum) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $cpy(target: *mut $unit, text: *const $unit) -> *mut $unit {
            unsafe { put(target, slice(text)) };
            target
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ncpy(
            target: *mut $unit,
            text: *const $unit,
            count: usize,
        ) -> *mut $unit {
            unsafe {
                let size = length(text, count);
                target.copy_from(text, size);
                target.add(size).write_bytes(0, count - size);
            }
            target
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $cat(target: *mut $unit, text: *const $unit) -> *mut $unit {
            unsafe { put(target.add(length(target, usize::MAX)), slice(text)) };
            target
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ncat(
            target: *mut $unit,
            text: *const $unit,
            count: usize,
        ) -> *mut $unit {
            unsafe {
                let text = core::slice::from_raw_parts(text, length(text, count));
                put(target.add(length(target, usize::MAX)), text);
            }
            target
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $cmp(a: *const $unit, b: *const $unit) -> i32 {
            let (x, y) = unsafe { compare(a, b, usize::MAX, |c| c) };
            sign(x.cmp(&y))
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $coll(a: *const $unit, b: *const $unit) -> i32 {
            unsafe { $cmp(a, b) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ncmp(a: *const $unit, b: *const $unit, count: usize) -> i32 {
            let (x, y) = unsafe { compare(a, b, count, |c| c) };
            x - y
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $icmp(a: *const $unit, b: *const $unit) -> i32 {
            let (x, y) = unsafe { compare(a, b, usize::MAX, <$unit>::lower) };
            x - y
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $icoll(a: *const $unit, b: *const $unit) -> i32 {
            unsafe { $icmp(a, b) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $icmp_l(a: *const $unit, b: *const $unit, _locale: u64) -> i32 {
            unsafe { $icmp(a, b) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $nicmp(a: *const $unit, b: *const $unit, count: usize) -> i32 {
            let (x, y) = unsafe { compare(a, b, count, <$unit>::lower) };
            x - y
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $nicmp_l(
            a: *const $unit,
            b: *const $unit,
            count: usize,
            _locale: u64,
        ) -> i32 {
            unsafe { $nicmp(a, b, count) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $chr(text: *const $unit, c: i32) -> *const $unit {
            unsafe { find(text, c as $unit) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $rchr(text: *const $unit, c: i32) -> *const $unit {
            unsafe { find_last(text, c as $unit) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $str(text: *const $unit, wanted: *const $unit) -> *const $unit {
            unsafe { find_text(text, wanted) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $spn(text: *const $unit, set: *const $unit) -> usize {
            unsafe { span(text, set, true) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $cspn(text: *const $unit, set: *const $unit) -> usize {
            unsafe { span(text, set, false) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $pbrk(text: *const $unit, set: *const $unit) -> *const $unit {
            unsafe {
                let found = text.add(span(text, set, false));
                if *found == 0 { ptr::null() } else { found }
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $tok(text: *mut $unit, set: *const $unit) -> *mut $unit {
            unsafe { token(text, set, &mut thread_data().$token) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $tok_s(
            text: *mut $unit,
            set: *const $unit,
            next: *mut u64,
        ) -> *mut $unit {
            unsafe { token(text, set, &mut *next) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $dup(text: *const $unit) -> *mut $unit {
            if text.is_null() {
                return ptr::null_mut();
            }
            duplicate(unsafe { slice(text) })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $lwr(text: *mut $unit) -> *mut $unit {
            let units = unsafe { core::slice::from_raw_parts_mut(text, length(text, usize::MAX)) };
            units.iter_mut().for_each(|c| *c = c.lower());
            text
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $upr(text: *mut $unit) -> *mut $unit {
            let units = unsafe { core::slice::from_raw_parts_mut(text, length(text, usize::MAX)) };
            units.iter_mut().for_each(|c| *c = c.upper());
            text
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $lwr_s(text: *mut $unit, _size: usize) -> i32 {
            unsafe { $lwr(text) };
            0
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $upr_s(text: *mut $unit, _size: usize) -> i32 {
            unsafe { $upr(text) };
            0
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $rev(text: *mut $unit) -> *mut $unit {
            unsafe { core::slice::from_raw_parts_mut(text, length(text, usize::MAX)).reverse() };
            text
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $nset(text: *mut $unit, c: i32, count: usize) -> *mut $unit {
            unsafe { core::slice::from_raw_parts_mut(text, length(text, count)).fill(c as $unit) };
            text
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $set(text: *mut $unit, c: i32) -> *mut $unit {
            unsafe { $nset(text, c, usize::MAX) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $cpy_s(
            target: *mut $unit,
            size: usize,
            text: *const $unit,
        ) -> i32 {
            if target.is_null() || size == 0 {
                errno::set(EINVAL);
                return EINVAL;
            }
            if text.is_null() {
                unsafe { *target = 0 };
                errno::set(EINVAL);
                return EINVAL;
            }
            unsafe { checked(target, size, 0, slice(text)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $cat_s(
            target: *mut $unit,
            size: usize,
            text: *const $unit,
        ) -> i32 {
            if target.is_null() || text.is_null() || size == 0 {
                errno::set(EINVAL);
                return EINVAL;
            }
            unsafe { checked(target, size, length(target, size), slice(text)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ncpy_s(
            target: *mut $unit,
            size: usize,
            text: *const $unit,
            count: usize,
        ) -> i32 {
            if target.is_null() || size == 0 {
                let empty = target.is_null() && size == 0 && count == 0;
                return if empty { 0 } else { EINVAL };
            }
            unsafe {
                let (text, cut) = limited(text, count, size);
                match checked(target, size, 0, text) {
                    0 if cut => TRUNCATED,
                    result => result,
                }
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ncat_s(
            target: *mut $unit,
            size: usize,
            text: *const $unit,
            count: usize,
        ) -> i32 {
            if target.is_null() || size == 0 {
                return EINVAL;
            }
            unsafe {
                let used = length(target, size);
                let (text, cut) = limited(text, count, size - used);
                match checked(target, size, used, text) {
                    0 if cut => TRUNCATED,
                    result => result,
                }
            }
        }

        /// In the "C" locale, sorting is comparing the codes.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $xfrm(
            target: *mut $unit,
            text: *const $unit,
            count: usize,
        ) -> usize {
            unsafe {
                if count > 0 {
                    $ncpy(target, text, count);
                }
                length(text, usize::MAX)
            }
        }
    };
}

family!(u8, token, strnlen strcpy strncpy strcat strncat
    strcmp strncmp strcoll _stricmp _strnicmp _stricoll
    _stricmp_l _strnicmp_l strchr strrchr strstr strspn strcspn strpbrk
    strtok strtok_s _strdup _strlwr _strupr _strrev _strset _strnset
    strcpy_s strncpy_s strcat_s strncat_s _strlwr_s _strupr_s
    strxfrm);
family!(u16, wide_token, wcsnlen wcscpy wcsncpy wcscat wcsncat
    wcscmp wcsncmp wcscoll _wcsicmp _wcsnicmp _wcsicoll
    _wcsicmp_l _wcsnicmp_l wcschr wcsrchr wcsstr wcsspn wcscspn wcspbrk
    wcstok_own wcstok_s _wcsdup _wcslwr _wcsupr _wcsrev _wcsset _wcsnset
    wcscpy_s wcsncpy_s wcscat_s wcsncat_s _wcslwr_s _wcsupr_s
    wcsxfrm);

/// In `msvcrt` it receives two arguments. In `ucrtbase`, a third one that is only used if it is not
/// null; a program that calls the two-argument one leaves anything there, so it is not looked at.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcstok(text: *mut u16, set: *const u16) -> *mut u16 {
    unsafe { wcstok_own(text, set) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strcmpi(a: *const u8, b: *const u8) -> i32 {
    unsafe { _stricmp(a, b) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memchr(block: *const u8, c: i32, count: usize) -> *const u8 {
    let bytes = unsafe { core::slice::from_raw_parts(block, count) };
    let mut positions = bytes.iter();
    match positions.position(|&byte| byte == c as u8) {
        Some(at) => unsafe { block.add(at) },
        None => ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _memicmp(a: *const u8, b: *const u8, count: usize) -> i32 {
    for i in 0..count {
        let (x, y) = unsafe { ((*a.add(i)).lower() as i32, (*b.add(i)).lower() as i32) };
        if x != y {
            return x - y;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _swab(from: *const u8, to: *mut u8, count: i32) {
    for i in (0..count.max(0) as usize & !1).step_by(2) {
        unsafe {
            let (a, b) = (*from.add(i), *from.add(i + 1));
            (*to.add(i), *to.add(i + 1)) = (b, a);
        }
    }
}

// In the "C" locale each character is a byte, in these too.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbschr(text: *const u8, c: u32) -> *const u8 {
    unsafe { strchr(text, c as i32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsrchr(text: *const u8, c: u32) -> *const u8 {
    unsafe { strrchr(text, c as i32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsinc(text: *const u8) -> *const u8 {
    unsafe { text.add(1) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbscmp(a: *const u8, b: *const u8) -> i32 {
    unsafe { strcmp(a, b) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsicmp(a: *const u8, b: *const u8) -> i32 {
    unsafe { _stricmp(a, b) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsstr(text: *const u8, wanted: *const u8) -> *const u8 {
    unsafe { strstr(text, wanted) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbslwr(text: *mut u8) -> *mut u8 {
    unsafe { _strlwr(text) }
}
