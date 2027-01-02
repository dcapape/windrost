//! Functions that very few programs ask for, almost all the same as others with a different name or
//! arguments.

use crate::cxx::{__CxxFrameHandler3, terminate};
use crate::errno::{self, EINVAL, ERANGE};
use crate::math::{cos, sin};
use crate::time::Date;
use crate::{Global, strings};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::ExceptionRecord;
use core::f64::consts::PI;
use core::sync::atomic::{AtomicU64, Ordering};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: u64, target: *mut u16, size: u32) -> u32;
    fn InitializeCriticalSectionEx(section: u64, spins: u32, flags: u32) -> i32;
    fn LoadLibraryExW(name: *const u16, file: u64, flags: u32) -> u64;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn __C_specific_handler(record: u64, frame: u64, context: u64, dispatcher: u64) -> i32;
}

// --- Excepciones ---

/// The one of the first versions of the compiler. The tables say which one they belong to.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __CxxFrameHandler(
    record: *mut ExceptionRecord,
    frame: u64,
    context: u64,
    dispatcher: u64,
) -> i32 {
    unsafe { __CxxFrameHandler3(record, frame, context as *mut _, dispatcher as *mut _) }
}

/// Like `__C_specific_handler` in a `noexcept` function: if nobody inside handles the exception, it
/// cannot leave it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __C_specific_handler_noexcept(
    record: *const ExceptionRecord,
    frame: u64,
    context: u64,
    dispatcher: u64,
) -> i32 {
    const CONTINUE_SEARCH: i32 = 1;
    const LEAVING: u32 = ExceptionRecord::UNWINDING | ExceptionRecord::EXIT_UNWIND;
    unsafe {
        let answer = __C_specific_handler(record as u64, frame, context, dispatcher);
        if answer == CONTINUE_SEARCH && (*record).flags & LEAVING == 0 {
            terminate();
        }
        answer
    }
}

/// After running out of stack, prepares it so that it notifies again. Here the end of the stack is
/// not a page that is used up by the notification, so it is already done.
#[unsafe(no_mangle)]
pub extern "C" fn _resetstkoflw() -> i32 {
    1
}

// --- What is used by the code the compiler puts in every program ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn __vcrt_InitializeCriticalSectionEx(
    section: u64,
    spins: u32,
    flags: u32,
) -> i32 {
    unsafe { InitializeCriticalSectionEx(section, spins, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn __vcrt_GetModuleFileNameW(
    module: u64,
    target: *mut u16,
    size: u32,
) -> u32 {
    unsafe { GetModuleFileNameW(module, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn __vcrt_LoadLibraryExW(
    name: *const u16,
    file: u64,
    flags: u32,
) -> u64 {
    unsafe { LoadLibraryExW(name, file, flags) }
}

/// Usage data for Microsoft, which is not collected here.
#[unsafe(no_mangle)]
pub extern "C" fn __telemetry_main_invoke_trigger(_module: u64) {}

#[unsafe(no_mangle)]
pub extern "C" fn __telemetry_main_return_trigger(_module: u64) {}

// --- The internals of files ---

/// What Windows stores for each open file. Some programs change it by hand to open a handle as text
/// or as data: here the changes stay, without effect.
const FILES: usize = 32 * 128;

#[unsafe(no_mangle)]
pub static __badioinfo: Global<[u8; 128]> = Global::new([0; 128]);

static FILE_DATA: Global<[u8; FILES]> = Global::new([0; FILES]);

#[repr(transparent)]
pub struct Groups([*const Global<[u8; FILES]>; 64]);

// SAFETY: they are only addresses, and they do not change.
unsafe impl Sync for Groups {}

#[unsafe(no_mangle)]
pub static __pioinfo: Groups = Groups([&raw const FILE_DATA; 64]);

// --- Bessel functions ---

/// The one of the first kind and integer order, by its integral. The integrated function is
/// periodic, so with a few more points than `x` there is no error left.
fn bessel(order: i32, x: f64) -> f64 {
    const LARGE: f64 = 20_000.0;
    let order = order as f64;
    if !x.is_finite() {
        return if x.is_nan() { x } else { 0.0 };
    }
    if x.abs() > LARGE {
        // Far away it is a wave that fades out: the first two terms.
        let size = x.abs();
        let angle = size - order * PI / 2.0 - PI / 4.0;
        let second = (4.0 * order * order - 1.0) / (8.0 * size);
        let value = crate::math::sqrt(2.0 / (PI * size)) * (cos(angle) - second * sin(angle));
        let is_odd = order as i64 % 2 != 0;
        return if x < 0.0 && is_odd { -value } else { value };
    }
    let points = (x.abs() + order.abs()) as usize + 48;
    let step = 2.0 * PI / points as f64;
    let value = |at: usize| {
        let angle = at as f64 * step;
        cos(order * angle - x * sin(angle))
    };
    (0..points).map(value).sum::<f64>() / points as f64
}

#[unsafe(no_mangle)]
pub extern "C" fn _j0(x: f64) -> f64 {
    bessel(0, x)
}

#[unsafe(no_mangle)]
pub extern "C" fn _j1(x: f64) -> f64 {
    bessel(1, x)
}

#[unsafe(no_mangle)]
pub extern "C" fn _jn(order: i32, x: f64) -> f64 {
    bessel(order, x)
}

// --- Textos ---

/// How many letters a UTF-8 text has.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbstrlen(text: *const u8) -> usize {
    let text = unsafe { strings::bytes(text) };
    match core::str::from_utf8(text) {
        Ok(text) => text.chars().count(),
        Err(_) => usize::MAX,
    }
}

// --- Those that receive a locale, which is always the same ---

macro_rules! localized {
    ($($name:ident($($argument:ident: $kind:ty),*) -> $result:ty = $own:path;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name($($argument: $kind,)* _locale: u64) -> $result {
            #[allow(unused_unsafe)] // some are not `unsafe`
            unsafe { $own($($argument),*) }
        }
    )* };
}

localized! {
    _isctype_l(c: i32, mask: i32) -> i32 = crate::ctype::_isctype;
    _atoi_l(text: *const u8) -> i32 = crate::convert::atoi;
    _mbtowc_l(target: *mut u16, text: *const u8, size: usize) -> i32 = crate::locale::mbtowc;
    _mbstrlen_l(text: *const u8) -> usize = _mbstrlen;
    _mbsnbicmp_l(a: *const u8, b: *const u8, count: usize) -> i32 = strings::_strnicmp;
    _strcoll_l(a: *const u8, b: *const u8) -> i32 = strings::strcoll;
    _wcscoll_l(a: *const u16, b: *const u16) -> i32 = strings::wcscoll;
    _strxfrm_l(target: *mut u8, text: *const u8, count: usize) -> usize = strings::strxfrm;
    _wcsxfrm_l(target: *mut u16, text: *const u16, count: usize) -> usize = strings::wcsxfrm;
}

/// The Windows `long double` is a `double`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strtold(text: *const u8, end: *mut *const u8) -> f64 {
    unsafe { crate::convert::strtod(text, end) }
}

// --- Versions of others ---

/// Copies a whole text, or nothing if it does not fit.
unsafe fn fill<T: strings::Unit>(target: *mut T, size: usize, text: &[T]) -> i32 {
    if target.is_null() || size == 0 {
        errno::set(EINVAL);
        return EINVAL;
    }
    unsafe {
        if text.len() >= size {
            strings::put(target, &[]);
            errno::set(ERANGE);
            return ERANGE;
        }
        strings::put(target, text);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strtime_s(target: *mut u8, size: usize) -> i32 {
    let mut text = [0; 9];
    unsafe {
        crate::time::_strtime(text.as_mut_ptr());
        fill(target, size, &text[..8])
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wstrtime(target: *mut u16) -> *mut u16 {
    let mut text = [0; 9];
    unsafe {
        crate::time::_strtime(text.as_mut_ptr());
        for (at, c) in text.into_iter().enumerate() {
            target.add(at).write(c as u16);
        }
    }
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wasctime_s(target: *mut u16, size: usize, date: *const Date) -> i32 {
    unsafe {
        if date.is_null() {
            return fill(target, 0, &[]);
        }
        fill(target, size, strings::slice(crate::time::_wasctime(date)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcserror_s(target: *mut u16, size: usize, error: i32) -> i32 {
    unsafe {
        let text = strings::slice(errno::_wcserror(error));
        fill(
            target,
            size,
            &text[..text.len().min(size.saturating_sub(1))],
        )
    }
}

/// The last error, with something in front if given.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strerror(prefix: *const u8) -> *const u8 {
    let data = errno::thread_data();
    let mut text = Vec::new();
    let prefix = unsafe { strings::bytes(prefix) };
    if !prefix.is_empty() {
        text.extend(prefix);
        text.extend(b": ");
    }
    text.extend(errno::message(data.errno));
    text.extend(b"\n\0");
    data.message = text;
    data.message.as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wperror(prefix: *const u16) {
    let prefix = String::from_utf16_lossy(unsafe { strings::slice(prefix) });
    let prefix = [prefix.as_bytes(), &[0]].concat();
    unsafe { errno::perror(prefix.as_ptr()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcrtomb_s(
    count: *mut usize,
    target: *mut u8,
    size: usize,
    c: u16,
    state: *mut u32,
) -> i32 {
    let mut bytes = [0; 8];
    unsafe {
        let place = if target.is_null() {
            target
        } else {
            bytes.as_mut_ptr()
        };
        let length = crate::locale::wcrtomb(place, c, state);
        if !count.is_null() {
            count.write(length);
        }
        if length == usize::MAX {
            return errno::thread_data().errno;
        }
        if !target.is_null() {
            if length > size {
                errno::set(ERANGE);
                return ERANGE;
            }
            target.copy_from_nonoverlapping(bytes.as_ptr(), length);
        }
    }
    0
}

// Like the other `_mbs*`: in the "C" locale each character is a byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbspbrk(text: *const u8, wanted: *const u8) -> *const u8 {
    unsafe { strings::strpbrk(text, wanted) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsspn(text: *const u8, wanted: *const u8) -> usize {
    unsafe { strings::strspn(text, wanted) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbstok(text: *mut u8, separators: *const u8) -> *mut u8 {
    unsafe { strings::strtok(text, separators) }
}

/// What a byte is within a character: here always a whole one, or nothing if it is not printable.
#[unsafe(no_mangle)]
pub extern "C" fn _mbbtype(c: u8, _previous: i32) -> i32 {
    const ILLEGAL: i32 = -1;
    if c < 0x20 || c == 0x7F { ILLEGAL } else { 0 }
}

// --- The names of the days and months, for the C++ libraries ---

/// Each one short and long, with a colon in front. The caller frees it with `free`.
fn names(list: &[&str]) -> String {
    let both = |name: &&str| format!(":{}:{name}", &name[..3]);
    list.iter().map(both).collect()
}

unsafe fn block<T: strings::Unit>(text: &[T]) -> *mut T {
    unsafe {
        let block = crate::memory::malloc(size_of_val(text) + size_of::<T>()).cast::<T>();
        if !block.is_null() {
            strings::put(block, text);
        }
        block
    }
}

macro_rules! name_lists {
    ($($narrow:ident $wide:ident = $list:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $narrow() -> *mut u8 {
            unsafe { block(names($list).as_bytes()) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $wide() -> *mut u16 {
            let text: Vec<u16> = names($list).encode_utf16().collect();
            unsafe { block(&text) }
        }
    )* };
}

name_lists! {
    _Getdays _W_Getdays = &crate::time::DAYS;
    _Getmonths _W_Getmonths = &crate::time::MONTHS;
}

/// `strftime` with the names given by `_Gettnames`, which are the same. Only `%r` and `%c` change.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _Strftime(
    target: *mut u8,
    size: usize,
    pattern: *const u8,
    date: *const Date,
    _names: u64,
) -> usize {
    unsafe { crate::time::format(target, size, pattern, date, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _Wcsftime(
    target: *mut u16,
    size: usize,
    pattern: *const u16,
    date: *const Date,
    _names: u64,
) -> usize {
    unsafe { crate::time::format(target, size, pattern, date, true) }
}

/// What is passed to the two above. The caller only stores it and frees it.
#[unsafe(no_mangle)]
pub extern "C" fn _Gettnames() -> *mut u8 {
    crate::memory::calloc(1, 1024)
}

#[unsafe(no_mangle)]
pub extern "C" fn _W_Gettnames() -> *mut u8 {
    _Gettnames()
}

// --- Exceptions, in pieces ---

/// `_se_translator_function`: the program that converts CPU faults into C++ exceptions. It is
/// stored, but windrost does not call it: faults remain what they are.
#[unsafe(no_mangle)]
pub extern "C" fn _set_se_translator(new: u64) -> u64 {
    static TRANSLATOR: AtomicU64 = AtomicU64::new(0);
    TRANSLATOR.swap(new, Ordering::AcqRel)
}

/// Leaves any `__try` there is up to `frame`, and continues at `target`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _local_unwind(frame: u64, target: u64) {
    let mut record = ExceptionRecord {
        code: 0xC000_0027,
        flags: ExceptionRecord::UNWINDING,
        ..ExceptionRecord::default()
    };
    let mut context = core::mem::MaybeUninit::uninit();
    unsafe {
        crate::sys::RtlUnwindEx(frame, target, &mut record, 0, context.as_mut_ptr(), 0);
    }
}

/// `_ecvt` where the caller says: the digits, where the decimal point goes and the sign.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ecvt_s(
    target: *mut u8,
    size: usize,
    value: f64,
    count: i32,
    point: *mut i32,
    sign: *mut i32,
) -> i32 {
    unsafe {
        if point.is_null() || sign.is_null() || !value.is_finite() {
            return fill(target, 0, &[]);
        }
        let count = count.max(0) as usize;
        *sign = value.is_sign_negative() as i32;
        *point = 0;
        if count == 0 {
            return fill(target, size, &[]);
        }
        let text = format!("{:.*e}", count - 1, value.abs());
        let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        if value != 0.0 {
            *point = exponent.parse::<i32>().unwrap_or(0) + 1;
        }
        fill(target, size, digits.replace('.', "").as_bytes())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbscpy_s(target: *mut u8, size: usize, text: *const u8) -> i32 {
    unsafe { strings::strcpy_s(target, size, text) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _mbsncat_s(
    target: *mut u8,
    size: usize,
    text: *const u8,
    count: usize,
) -> i32 {
    unsafe { strings::strncat_s(target, size, text, count) }
}

/// The one of each thread. Here there is one for the whole program.
#[unsafe(no_mangle)]
pub extern "C" fn _set_thread_local_invalid_parameter_handler(new: u64) -> u64 {
    crate::process::_set_invalid_parameter_handler(new)
}

/// In the "C" locale, the limits for prices are not set: with unsigned `char` they are 255.
#[unsafe(no_mangle)]
pub extern "C" fn __initialize_lconv_for_unsigned_char() -> i32 {
    0
}

#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn __intrinsic_setjmpex(_buffer: *mut u64, _frame: u64) -> i32 {
    core::arch::naked_asm!("jmp {}", sym crate::jump::_setjmpex)
}
