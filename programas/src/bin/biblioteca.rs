//! The C library (`msvcrt.dll`): the result must be the same on Windows and on windrost. It writes
//! everything with its own `printf`.

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::ffi::CStr;
use core::ptr;
use core::sync::atomic::{AtomicI32, Ordering::SeqCst};
use programas as _;

programas::comun::crt!();

type File = *mut u64;
type Text = *const i8;

#[link(name = "msvcrt")]
#[allow(clashing_extern_declarations)]
unsafe extern "C" {
    fn __getmainargs(
        n: *mut i32,
        a: *mut *mut Text,
        e: *mut *mut Text,
        w: i32,
        m: *const i32,
    ) -> i32;
    fn __iob_func() -> File;
    fn _access(path: Text, mode: i32) -> i32;
    fn _beginthreadex(
        s: u64,
        stack: u32,
        f: extern "system" fn(u64) -> u32,
        a: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn _close(file: i32) -> i32;
    fn _errno() -> *mut i32;
    fn _fileno(file: File) -> i32;
    fn _findclose(search: i64) -> i32;
    fn _findfirst64(pattern: Text, data: *mut Found) -> i64;
    fn _findnext64(search: i64, data: *mut Found) -> i32;
    fn _fullpath(target: *mut u8, path: Text, size: usize) -> *mut u8;
    fn _gmtime64(time: *const i64) -> *mut Date;
    fn _i64toa(value: i64, target: *mut u8, base: i32) -> Text;
    fn _lseeki64(file: i32, distance: i64, origin: i32) -> i64;
    fn _makepath(t: *mut u8, drive: Text, dir: Text, name: Text, ext: Text);
    fn _mkdir(path: Text) -> i32;
    fn _mkgmtime64(date: *mut Date) -> i64;
    fn _open(path: Text, flags: i32, ...) -> i32;
    fn _putenv(text: Text) -> i32;
    fn _read(file: i32, target: *mut u8, size: u32) -> i32;
    fn _rmdir(path: Text) -> i32;
    fn _snprintf(target: *mut u8, size: usize, pattern: Text, ...) -> i32;
    fn _snwprintf(target: *mut u16, size: usize, pattern: *const u16, ...) -> i32;
    fn _splitpath(path: Text, a: *mut u8, b: *mut u8, c: *mut u8, d: *mut u8);
    fn _stat64(path: Text, status: *mut Status) -> i32;
    fn _strdup(text: Text) -> *mut u8;
    fn _stricmp(a: Text, b: Text) -> i32;
    fn _strrev(text: *mut u8) -> Text;
    fn _strtoui64(text: Text, end: *mut Text, base: i32) -> u64;
    fn _strupr(text: *mut u8) -> Text;
    fn _tell(file: i32) -> i32;
    fn _unlink(path: Text) -> i32;
    fn _vsnprintf(target: *mut u8, size: usize, pattern: Text, list: *const u64) -> i32;
    fn _write(file: i32, data: *const u8, size: u32) -> i32;
    fn acos(x: f64) -> f64;
    fn asctime(date: *const Date) -> Text;
    fn asin(x: f64) -> f64;
    fn atan(x: f64) -> f64;
    fn atan2(y: f64, x: f64) -> f64;
    fn atexit(f: extern "C" fn()) -> i32;
    fn atof(text: Text) -> f64;
    fn atoi(text: Text) -> i32;
    fn bsearch(k: *const i32, b: *const i32, n: usize, s: usize, f: Compare) -> *const i32;
    fn calloc(count: usize, size: usize) -> *mut u8;
    fn ceil(x: f64) -> f64;
    fn cos(x: f64) -> f64;
    fn cosh(x: f64) -> f64;
    fn exit(code: i32) -> !;
    fn exp(x: f64) -> f64;
    fn fclose(file: File) -> i32;
    fn feof(file: File) -> i32;
    fn ferror(file: File) -> i32;
    fn fflush(file: File) -> i32;
    fn fgetc(file: File) -> i32;
    fn fgets(target: *mut u8, size: i32, file: File) -> *mut u8;
    fn floor(x: f64) -> f64;
    fn fmod(x: f64, y: f64) -> f64;
    fn fopen(path: Text, mode: Text) -> File;
    fn fprintf(file: File, pattern: Text, ...) -> i32;
    fn fputs(text: Text, file: File) -> i32;
    fn fread(target: *mut u8, size: usize, count: usize, file: File) -> usize;
    fn free(block: *mut u8);
    fn freopen(path: Text, mode: Text, file: File) -> File;
    fn frexp(x: f64, exponent: *mut i32) -> f64;
    fn fscanf(file: File, pattern: Text, ...) -> i32;
    fn fseek(file: File, distance: i32, origin: i32) -> i32;
    fn ftell(file: File) -> i32;
    fn fwrite(data: *const u8, size: usize, count: usize, file: File) -> usize;
    fn getenv(name: Text) -> Text;
    fn isalnum(c: i32) -> i32;
    fn ispunct(c: i32) -> i32;
    fn isspace(c: i32) -> i32;
    fn isxdigit(c: i32) -> i32;
    fn ldexp(x: f64, power: i32) -> f64;
    fn log(x: f64) -> f64;
    fn log10(x: f64) -> f64;
    fn longjmp(buffer: *const u64, value: i32) -> !;
    fn malloc(size: usize) -> *mut u8;
    fn mbstowcs(target: *mut u16, text: Text, size: usize) -> usize;
    fn mbtowc(target: *mut u16, text: Text, size: usize) -> i32;
    fn modf(x: f64, whole: *mut f64) -> f64;
    fn pow(x: f64, y: f64) -> f64;
    fn printf(pattern: Text, ...) -> i32;
    fn putchar(c: i32) -> i32;
    fn puts(text: Text) -> i32;
    fn qsort(base: *mut i32, count: usize, size: usize, compare: Compare);
    fn raise(signal: i32) -> i32;
    fn rand() -> i32;
    fn realloc(block: *mut u8, size: usize) -> *mut u8;
    fn remove(path: Text) -> i32;
    fn rename(from: Text, to: Text) -> i32;
    fn rewind(file: File);
    fn setlocale(category: i32, name: Text) -> Text;
    fn signal(signal: i32, handler: extern "C" fn(i32)) -> u64;
    fn sin(x: f64) -> f64;
    fn sinh(x: f64) -> f64;
    fn sprintf(target: *mut u8, pattern: Text, ...) -> i32;
    fn sqrt(x: f64) -> f64;
    fn srand(seed: u32);
    fn sscanf(text: Text, pattern: Text, ...) -> i32;
    fn strcat(target: *mut u8, text: Text) -> Text;
    fn strchr(text: Text, c: i32) -> Text;
    fn strcmp(a: Text, b: Text) -> i32;
    fn strcpy(target: *mut u8, text: Text) -> Text;
    fn strcspn(text: Text, set: Text) -> usize;
    fn strerror(error: i32) -> Text;
    fn strftime(target: *mut u8, size: usize, pattern: Text, date: *const Date) -> usize;
    fn strncmp(a: Text, b: Text, count: usize) -> i32;
    fn strncpy(target: *mut u8, text: Text, count: usize) -> Text;
    fn strpbrk(text: Text, set: Text) -> Text;
    fn strrchr(text: Text, c: i32) -> Text;
    fn strspn(text: Text, set: Text) -> usize;
    fn strstr(text: Text, wanted: Text) -> Text;
    fn strtod(text: Text, end: *mut Text) -> f64;
    fn strtok(text: *mut u8, set: Text) -> Text;
    fn strtol(text: Text, end: *mut Text, base: i32) -> i32;
    fn strtoul(text: Text, end: *mut Text, base: i32) -> u32;
    fn swscanf(text: *const u16, pattern: *const u16, ...) -> i32;
    fn tan(x: f64) -> f64;
    fn tanh(x: f64) -> f64;
    fn tolower(c: i32) -> i32;
    fn toupper(c: i32) -> i32;
    fn ungetc(c: i32, file: File) -> i32;
    fn wcscmp(a: *const u16, b: *const u16) -> i32;
    fn wcstombs(target: *mut u8, text: *const u16, size: usize) -> usize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn WaitForSingleObject(object: u64, ms: u32) -> u32;
}

type Compare = extern "C" fn(*const i32, *const i32) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct Date([i32; 9]);

#[repr(C)]
struct Status {
    head: [u16; 12],
    size: i64,
    times: [i64; 3],
}

#[repr(C)]
struct Found {
    attributes: u32,
    times: [i64; 3],
    size: i64,
    name: [i8; 260],
}

/// `printf` with the pattern as a literal.
macro_rules! p {
    ($pattern:literal $(, $arg:expr)*) => {
        printf($pattern.as_ptr() $(, $arg)*)
    };
}

/// Formats and writes the result in brackets, with the length.
macro_rules! f {
    ($pattern:literal $(, $arg:expr)*) => {{
        let mut text = [0_u8; 600];
        let count = sprintf(text.as_mut_ptr(), $pattern.as_ptr() $(, $arg)*);
        p!(c"%s -> [%s] %d\n", $pattern.as_ptr(), text.as_ptr(), count);
    }};
}

const FOLDER: &CStr = c"prueba-c";
const FILE: &CStr = c"prueba-c\\uno.txt";

unsafe fn formats() {
    unsafe {
        f!(c"%d %5d %-5d| %05d %+d % d", 1, 2, 3, -4, 5, 6);
        f!(
            c"%i %u %x %X %#x %#X %o %#o",
            -1,
            -1,
            255,
            255,
            255,
            255,
            8,
            8
        );
        f!(c"%.3d %8.3d %-8.3d| %08.3d %.0d|", 5, 5, 5, 5, 0);
        f!(
            c"%I64d %I64x %lld %llu %I32d",
            i64::MIN,
            -1_i64,
            i64::MAX,
            -1_i64,
            7
        );
        f!(c"%hd %hu %ld %lu", 0x1_8000, 0x1_8000, -5, -5);
        f!(c"%*d %-*d| %.*d", 6, 7, 6, 7, 4, 7);
        f!(
            c"%c%c %5c %-5c|",
            'a' as i32,
            'b' as i32,
            'c' as i32,
            'd' as i32
        );
        f!(
            c"%s %10s %-10s| %.2s %10.2s",
            c"uno".as_ptr(),
            c"dos".as_ptr(),
            c"tres".as_ptr(),
            c"cuatro".as_ptr(),
            c"cinco".as_ptr()
        );
        f!(c"%p %%", 0x1234_ABCD_u64);
        f!(
            c"%s|%ls|%S|%hs",
            ptr::null::<i8>(),
            [104_u16, 0].as_ptr(),
            [105_u16, 0].as_ptr(),
            c"j".as_ptr()
        );
        for x in [
            0.0, 1.0, -1.5, 0.1, 123456.789, 1e100, 1e-7, 2.5, 9.995, 0.5, 1e15, 1e17,
        ] {
            f!(c"%f %e %g", x, x, x);
            f!(c"%.0f %.1f %.10f %.15g %.17g %G", x, x, x, x, x, x);
        }
        f!(
            c"%10.2f|%-10.2f|%010.2f|%+.2f|% .2f",
            2.71999,
            2.71999,
            2.71999,
            2.71999,
            2.71999
        );
        f!(c"%#.0f %#g %#x %.0e %#.0e", 3.0, 3.0, 0, 3.5, 3.5);
        f!(
            c"%f %g %e %.1f %10f",
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY
        );
        f!(c"%a %A %.2a %a", 1.0, 0.1, 1.999, 1e300);
        f!(c"%.20f %.25e %.30g", 0.1, 0.1, 0.1);
        f!(c"%g %g %g %g", 100000.0, 1000000.0, 0.0001, 0.00001);
        f!(c"%.300f|", 1.0);
        let mut small = [b'#'; 8];
        let count = _snprintf(small.as_mut_ptr(), 4, c"%d".as_ptr(), 123456);
        p!(c"_snprintf: %d %.8s\n", count, small.as_ptr());
        let count = _snprintf(small.as_mut_ptr(), 6, c"%d".as_ptr(), 123456);
        p!(c"_snprintf: %d %.8s\n", count, small.as_ptr());
        let list = [7_u64, c"siete".as_ptr() as u64];
        let mut text = [0; 40];
        let count = _vsnprintf(text.as_mut_ptr(), 40, c"%d=%s".as_ptr(), list.as_ptr());
        p!(c"_vsnprintf: %d %s\n", count, text.as_ptr());
        let pattern = [37_u16, 115, 45, 37, 100, 45, 37, 104, 115, 0]; // %s-%d-%hs
        let mut wide = [0_u16; 40];
        let word = [0x61_u16, 0x62, 0];
        let count = _snwprintf(
            wide.as_mut_ptr(),
            40,
            pattern.as_ptr(),
            word.as_ptr(),
            9,
            c"cd".as_ptr(),
        );
        p!(c"_snwprintf: %d %S\n", count, wide.as_ptr());
    }
}

unsafe fn numbers() {
    unsafe {
        let mut end: Text = ptr::null();
        for text in [
            c"12",
            c"  -34xyz",
            c"+0x1F",
            c"0x",
            c"077",
            c"zz",
            c"",
            c"99999999999",
            c"-99999999999",
            c"4294967295",
        ] {
            for base in [0, 10, 16, 36] {
                *_errno() = 0;
                let value = strtol(text.as_ptr(), &mut end, base);
                let used = end.offset_from(text.as_ptr()) as i32;
                p!(
                    c"strtol(%s, %d): %d, %d, %d;",
                    text.as_ptr(),
                    base,
                    value,
                    used,
                    *_errno()
                );
                *_errno() = 0;
                let value = strtoul(text.as_ptr(), &mut end, base);
                p!(
                    c" %u, %d; %I64u\n",
                    value,
                    *_errno(),
                    _strtoui64(text.as_ptr(), ptr::null_mut(), base)
                );
            }
        }
        for text in [
            c"1.5",
            c" -2.25e3x",
            c".5",
            c"5.",
            c".",
            c"1e",
            c"1e+",
            c"1e400",
            c"-1e400",
            c"1e-400",
            c"0x10",
            c"1d3",
            c"123456789012345678901234567890",
            c"4.9406564584124654e-324",
            c"0.1",
            c"2.2250738585072011e-308",
            c"17976931348623157e292",
        ] {
            *_errno() = 0;
            let value = strtod(text.as_ptr(), &mut end);
            let used = end.offset_from(text.as_ptr()) as i32;
            p!(
                c"strtod(%s): %.17g, %d, %d\n",
                text.as_ptr(),
                value,
                used,
                *_errno()
            );
        }
        p!(
            c"%d %d %g\n",
            atoi(c"42abc".as_ptr()),
            atoi(c"-7".as_ptr()),
            atof(c"2.5e2".as_ptr())
        );
        let mut text = [0; 70];
        for (value, base) in [
            (255, 16),
            (-255, 16),
            (-255, 10),
            (255, 2),
            (0, 10),
            (12345, 36),
        ] {
            p!(c"_i64toa: %s\n", _i64toa(value, text.as_mut_ptr(), base));
        }
        srand(1);
        p!(c"rand: %d %d %d", rand(), rand(), rand());
        srand(1234);
        p!(c", %d %d %d\n", rand(), rand(), rand());
    }
}

unsafe fn scanning() {
    unsafe {
        let (mut a, mut b, mut c) = (-1, -1, -1);
        let mut word = [0_u8; 40];
        let mut second = [0_u8; 40];
        let (mut x, mut y) = (0.0_f32, 0.0_f64);
        let n = sscanf(
            c"12 -5 0x1f".as_ptr(),
            c"%d %d %i".as_ptr(),
            &mut a,
            &mut b,
            &mut c,
        );
        p!(c"%d: %d %d %d\n", n, a, b, c);
        let n = sscanf(
            c"ff 17 9".as_ptr(),
            c"%x%o%2d".as_ptr(),
            &mut a,
            &mut b,
            &mut c,
        );
        p!(c"%d: %d %d %d\n", n, a, b, c);
        let n = sscanf(c"3.5 -1e2".as_ptr(), c"%f %lf".as_ptr(), &mut x, &mut y);
        p!(c"%d: %g %g\n", n, x as f64, y);
        let n = sscanf(
            c"hola mundo=7".as_ptr(),
            c"%s %[a-z]=%d".as_ptr(),
            word.as_mut_ptr(),
            second.as_mut_ptr(),
            &mut a,
        );
        p!(c"%d: %s|%s|%d\n", n, word.as_ptr(), second.as_ptr(), a);
        let n = sscanf(
            c"abc,def".as_ptr(),
            c"%[^,],%3c%n".as_ptr(),
            word.as_mut_ptr(),
            second.as_mut_ptr(),
            &mut a,
        );
        p!(c"%d: %s|%.3s|%d\n", n, word.as_ptr(), second.as_ptr(), a);
        let n = sscanf(
            c"2026-12-26".as_ptr(),
            c"%4d-%2d-%2d".as_ptr(),
            &mut a,
            &mut b,
            &mut c,
        );
        p!(c"%d: %d %d %d\n", n, a, b, c);
        p!(c"%d", sscanf(c"".as_ptr(), c"%d".as_ptr(), &mut a));
        p!(c" %d", sscanf(c"x".as_ptr(), c"%d".as_ptr(), &mut a));
        p!(
            c" %d",
            sscanf(c"5 x".as_ptr(), c"%d %d".as_ptr(), &mut a, &mut b)
        );
        p!(c" %d", sscanf(c"5 6".as_ptr(), c"%*d %d".as_ptr(), &mut a));
        p!(c" %d\n", a);
        let (mut short, mut long) = (0_i16, 0_i64);
        let n = sscanf(
            c"70000 9999999999 50%".as_ptr(),
            c"%hd %I64d %d%%".as_ptr(),
            &mut short,
            &mut long,
            &mut a,
        );
        p!(c"%d: %d %I64d %d\n", n, short as i32, long, a);
        let text = [0x37_u16, 0x20, 0x71, 0];
        let pattern = [37_u16, 100, 32, 37, 104, 115, 0]; // %d %hs
        let n = swscanf(text.as_ptr(), pattern.as_ptr(), &mut a, word.as_mut_ptr());
        p!(c"%d: %d %s\n", n, a, word.as_ptr());
    }
}

unsafe fn strings() {
    unsafe {
        let mut text = [0; 60];
        strcpy(text.as_mut_ptr(), c"Hola".as_ptr());
        strcat(text.as_mut_ptr(), c", mundo".as_ptr());
        let t = text.as_ptr().cast::<i8>();
        p!(
            c"%s %s %s %s\n",
            t,
            strchr(t, 'm' as i32),
            strrchr(t, 'o' as i32),
            strstr(t, c"la".as_ptr())
        );
        p!(
            c"%d %d %s\n",
            strspn(t, c"Halo".as_ptr()) as i32,
            strcspn(t, c",".as_ptr()) as i32,
            strpbrk(t, c"um".as_ptr())
        );
        p!(
            c"%d %d %d %d\n",
            strcmp(c"a".as_ptr(), c"c".as_ptr()),
            strcmp(c"b".as_ptr(), c"a".as_ptr()),
            (strncmp(c"abc".as_ptr(), c"abd".as_ptr(), 2)).signum(),
            _stricmp(c"HOLA".as_ptr(), c"hola".as_ptr())
        );
        p!(
            c"%s %s\n",
            _strupr(text.as_mut_ptr()),
            _strrev(_strdup(c"abc".as_ptr()))
        );
        let mut fixed = [b'#'; 8];
        strncpy(fixed.as_mut_ptr(), c"ab".as_ptr(), 5);
        p!(
            c"%s %d %c\n",
            fixed.as_ptr(),
            fixed[4] as i32,
            fixed[5] as i32
        );
        let mut list = *b"uno, dos,,tres\0";
        let mut token = strtok(list.as_mut_ptr(), c", ".as_ptr());
        while !token.is_null() {
            p!(c"<%s>", token);
            token = strtok(ptr::null_mut(), c", ".as_ptr());
        }
        for c in [0, 9, 32, 48, 65, 71, 95, 97, 127, 200, -1] {
            p!(
                c" %d%d%d%d",
                (isalnum(c) != 0) as i32,
                (ispunct(c) != 0) as i32,
                (isspace(c) != 0) as i32,
                (isxdigit(c) != 0) as i32
            );
        }
        p!(
            c"\n%c%c %d\n",
            toupper('q' as i32),
            tolower('Q' as i32),
            toupper(0xE1)
        );
        let mut wide = [0_u16; 10];
        p!(
            c"%d %S;",
            mbstowcs(wide.as_mut_ptr(), c"abc".as_ptr(), 10) as i32,
            wide.as_ptr()
        );
        p!(
            c" %d %d;",
            mbtowc(wide.as_mut_ptr(), c"\xE1".as_ptr(), 1),
            wide[0] as i32
        );
        let bad = [0x20AC_u16, 0];
        *_errno() = 0;
        p!(
            c" %d %d",
            wcstombs(text.as_mut_ptr(), bad.as_ptr(), 10) as i32,
            *_errno()
        );
        p!(c" %d\n", wcscmp(wide.as_ptr(), bad.as_ptr()));
        p!(
            c"%s %s\n",
            setlocale(0, ptr::null()),
            setlocale(0, c"C".as_ptr())
        );
        for error in [0, 1, 2, 9, 13, 17, 22, 33, 34, 40, 42, 43, 99, -1] {
            p!(c"%d: %s\n", error, strerror(error));
        }
    }
}

extern "C" fn compare(a: *const i32, b: *const i32) -> i32 {
    unsafe { (*a).cmp(&*b) as i32 }
}

unsafe fn memory() {
    unsafe {
        let block = calloc(10, 4);
        p!(c"%d", (0..40).all(|i| *block.add(i) == 0) as i32);
        for i in 0..40 {
            *block.add(i) = i as u8;
        }
        let block = realloc(block, 100_000);
        p!(c" %d", (0..40).all(|i| *block.add(i) == i as u8) as i32);
        free(block);
        free(ptr::null_mut());
        *_errno() = 0;
        p!(
            c" %d %d\n",
            malloc(usize::MAX / 2).is_null() as i32,
            *_errno()
        );

        let mut numbers = [5, 3, 9, 1, 7, 3, 8, 2, 6, 4];
        qsort(numbers.as_mut_ptr(), 10, 4, compare);
        for n in numbers {
            p!(c"%d ", n);
        }
        let found = bsearch(&7, numbers.as_ptr(), 10, 4, compare);
        let missing = bsearch(&10, numbers.as_ptr(), 10, 4, compare);
        let at = found.offset_from(numbers.as_ptr()) as i32;
        p!(c"%d %d\n", at, missing.is_null() as i32);
    }
}

unsafe fn mathematics() {
    unsafe {
        for x in [0.0, 0.5, 1.0, -0.7, 2.0, 10.0, 0.001, 1e6, 355.0] {
            p!(
                c"%g: %.14g %.14g %.13g %.14g %.13g\n",
                x,
                sin(x),
                cos(x),
                tan(x),
                atan(x),
                exp(x.min(300.0))
            );
        }
        for x in [0.5, 1.0, -0.25] {
            p!(
                c"%.15g %.15g %.14g %.14g %.14g\n",
                asin(x),
                acos(x),
                sinh(x),
                cosh(x),
                tanh(x)
            );
        }
        for x in [0.5, 1.0, 2.0, 10.0, 1e300, 1e-300] {
            p!(c"%.15g %.15g %.16g\n", log(x), log10(x), sqrt(x));
        }
        for (x, y) in [
            (2.0, 10.0),
            (2.0, 0.5),
            (-8.0, 3.0),
            (0.0, 0.0),
            (0.0, 5.0),
            (10.0, -3.0),
            (1.1, 100.0),
        ] {
            p!(c"%.15g %.15g\n", pow(x, y), atan2(x, y));
        }
        *_errno() = 0;
        p!(c"%f %d", sqrt(-1.0), *_errno());
        *_errno() = 0;
        p!(c" %f %d", log(0.0), *_errno());
        *_errno() = 0;
        p!(c" %f %d", exp(1000.0), *_errno());
        *_errno() = 0;
        p!(c" %f %d\n", pow(-8.0, 0.5), *_errno());
        for x in [1.5, -1.5, 2.0, 0.3, -0.3, 1e20] {
            let (mut exponent, mut whole) = (0, 0.0);
            let mantissa = frexp(x, &mut exponent);
            let rest = modf(x, &mut whole);
            p!(
                c"%g %g; %g %d; %g %g; %g %g\n",
                floor(x),
                ceil(x),
                mantissa,
                exponent,
                rest,
                whole,
                fmod(x, 0.4),
                ldexp(x, 3)
            );
        }
    }
}

unsafe fn show_file(mode: &CStr) {
    unsafe {
        let file = fopen(FILE.as_ptr(), mode.as_ptr());
        p!(c"%s:", mode.as_ptr());
        loop {
            let c = fgetc(file);
            if c < 0 {
                break;
            }
            p!(c" %02x", c);
        }
        p!(c" (%d %d)\n", (feof(file) != 0) as i32, ferror(file));
        fclose(file);
    }
}

unsafe fn files() {
    unsafe {
        p!(c"_mkdir: %d", _mkdir(FOLDER.as_ptr()));
        *_errno() = 0;
        p!(c" %d", _mkdir(FOLDER.as_ptr()));
        p!(c" %d\n", *_errno());

        let file = fopen(FILE.as_ptr(), c"w".as_ptr());
        p!(c"%d", fprintf(file, c"uno %d\ndos\n".as_ptr(), 1));
        p!(c" %d", fputs(c"tres\n\ncinco".as_ptr(), file).min(1));
        p!(c" %d", fwrite(b"\nseis\r\n".as_ptr(), 1, 7, file) as i32);
        p!(c" %d", ftell(file));
        p!(c" %d\n", fclose(file));
        show_file(c"rb");
        show_file(c"r");

        let file = fopen(FILE.as_ptr(), c"r+".as_ptr());
        let mut line = [0_u8; 40];
        while !fgets(line.as_mut_ptr(), 6, file).is_null() {
            p!(c"<%s>", line.as_ptr());
        }
        p!(c" fin\n");
        rewind(file);
        let mut n = 0;
        let read = fscanf(file, c"%s %d".as_ptr(), line.as_mut_ptr(), &mut n);
        p!(c"fscanf: %d %s %d;", read, line.as_ptr(), n);
        p!(c" ungetc: %c", ungetc('Z' as i32, file));
        p!(c" %c", fgetc(file));
        p!(c" %d;", fgetc(file));
        p!(c" fseek: %d", fseek(file, 7, 0));
        p!(c" %c", fgetc(file));
        fseek(file, 0, 2);
        p!(c" %d", ftell(file));
        fputs(c"final".as_ptr(), file);
        fseek(file, -3, 1);
        p!(c" %c %d\n", fgetc(file), ftell(file));
        fclose(file);

        let file = fopen(FILE.as_ptr(), c"ab".as_ptr());
        fputs(c"\x1Amas".as_ptr(), file);
        fclose(file);
        show_file(c"rb");
        show_file(c"r");

        let mut status = Status {
            head: [0; 12],
            size: 0,
            times: [0; 3],
        };
        p!(c"_stat64: %d", _stat64(FILE.as_ptr(), &mut status));
        p!(
            c" %o %I64d %d %d\n",
            status.head[3] as i32,
            status.size,
            status.head[4] as i32,
            (status.times[1] > 1_700_000_000) as i32
        );
        p!(c"_stat64: %d", _stat64(FOLDER.as_ptr(), &mut status));
        p!(c" %o %I64d\n", status.head[3] as i32, status.size);
        *_errno() = 0;
        p!(c"_stat64: %d", _stat64(c"no-existe".as_ptr(), &mut status));
        p!(c" %d; _access: %d", *_errno(), _access(FILE.as_ptr(), 6));
        p!(c" %d\n", _access(c"no-existe".as_ptr(), 0));
        *_errno() = 0;
        p!(
            c"fopen: %d",
            fopen(c"no-existe".as_ptr(), c"r".as_ptr()).is_null() as i32
        );
        p!(c" %d\n", *_errno());

        const NEW: &CStr = c"prueba-c\\dos.bin";
        p!(c"rename: %d\n", rename(FILE.as_ptr(), NEW.as_ptr()));
        let file = _open(NEW.as_ptr(), 0x8002);
        let mut data = [0; 8];
        p!(c"_read: %d", _read(file, data.as_mut_ptr(), 5));
        p!(c" %.5s %d", data.as_ptr(), _tell(file));
        p!(c" %d", _lseeki64(file, -2, 2) as i32);
        p!(c" %d", _write(file, b"!!".as_ptr(), 2));
        p!(c" %d", _read(file, data.as_mut_ptr(), 5));
        p!(c" %d", _close(file));
        *_errno() = 0;
        p!(c" %d", _write(99, data.as_ptr(), 1));
        p!(c" %d\n", *_errno());

        for (name, text) in [(c"prueba-c\\b.dat", c"bb"), (c"prueba-c\\a.dat", c"a")] {
            let file = fopen(name.as_ptr(), c"w".as_ptr());
            fputs(text.as_ptr(), file);
            fclose(file);
        }
        let mut found = Found {
            attributes: 0,
            times: [0; 3],
            size: 0,
            name: [0; 260],
        };
        let search = _findfirst64(c"prueba-c\\*.dat".as_ptr(), &mut found);
        let (mut count, mut total) = (0, 0);
        loop {
            count += 1;
            total += found.size;
            if _findnext64(search, &mut found) != 0 {
                break;
            }
        }
        p!(
            c"_findfirst64: %d %I64d %d\n",
            count,
            total,
            _findclose(search)
        );
        p!(
            c"borrar: %d %d",
            _unlink(c"prueba-c\\a.dat".as_ptr()),
            remove(c"prueba-c\\b.dat".as_ptr())
        );
        *_errno() = 0;
        p!(c" %d", _rmdir(FOLDER.as_ptr()));
        p!(c" %d", *_errno());
        p!(c" %d", _unlink(NEW.as_ptr()));
        p!(c" %d\n", _rmdir(FOLDER.as_ptr()));

        let (mut a, mut b, mut c, mut d) = ([0_u8; 9], [0_u8; 260], [0_u8; 260], [0_u8; 260]);
        for path in [c"C:\\uno\\dos.tar.gz", c"nombre", c"/a/b/", c".oculto"] {
            _splitpath(
                path.as_ptr(),
                a.as_mut_ptr(),
                b.as_mut_ptr(),
                c.as_mut_ptr(),
                d.as_mut_ptr(),
            );
            p!(
                c"<%s><%s><%s><%s>",
                a.as_ptr(),
                b.as_ptr(),
                c.as_ptr(),
                d.as_ptr()
            );
        }
        _makepath(
            b.as_mut_ptr(),
            c"d".as_ptr(),
            c"uno\\dos".as_ptr(),
            c"tres".as_ptr(),
            c"txt".as_ptr(),
        );
        p!(
            c"\n%s %s\n",
            b.as_ptr(),
            _fullpath(c.as_mut_ptr(), c"C:\\a\\..\\b\\.\\c".as_ptr(), 260)
        );
    }
}

unsafe fn dates() {
    unsafe {
        let mut text = [0_u8; 200];
        for time in [
            0_i64,
            951_782_400,
            1_798_243_200,
            4_102_444_799,
            1_609_459_199,
        ] {
            let mut date = *_gmtime64(&time);
            let count = strftime(
                text.as_mut_ptr(),
                200,
                c"%Y-%m-%d %H:%M:%S %a %A %b %B %I %p %j %U %W %w %y %x %X %c %%".as_ptr(),
                &date,
            );
            p!(c"%d %s\n", count as i32, text.as_ptr());
            p!(c"%s", asctime(&date));
            date.0[3] += 40; // the day is past the end of the month
            p!(c"%I64d", _mkgmtime64(&mut date));
            p!(c" %d-%d-%d\n", date.0[5], date.0[4], date.0[3]);
        }
        p!(c"%d\n", _gmtime64(&-1).is_null() as i32);
    }
}

static CALLS: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(signal: i32) {
    CALLS.fetch_add(signal, SeqCst);
}

extern "system" fn in_thread(argument: u64) -> u32 {
    unsafe {
        p!(c"hilo: %d %d", *_errno(), rand());
        *_errno() = argument as i32;
        p!(c" %d\n", *_errno());
    }
    0
}

#[repr(align(16))]
#[allow(dead_code)] // only `setjmp` uses it
struct Buffer([u64; 32]);
static mut BUFFER: Buffer = Buffer([0; 32]);

extern "C" fn jump() -> ! {
    unsafe { longjmp((&raw const BUFFER).cast(), 7) }
}

// `setjmp` returns twice, and Rust has no way to express that.
global_asm!(
    ".def probar_salto; .scl 2; .type 32; .endef",
    ".seh_proc probar_salto",
    "probar_salto:",
    "sub rsp, 40",
    ".seh_stackalloc 40",
    ".seh_endprologue",
    "mov rdx, rcx",
    "and rdx, rsp",
    "lea rcx, [rip + {buffer}]",
    "call _setjmp",
    "test eax, eax",
    "jnz 2f",
    "call {jump}",
    "2:",
    "add rsp, 40",
    "ret",
    ".seh_endproc",
    buffer = sym BUFFER,
    jump = sym jump,
);

unsafe extern "C" {
    /// With zero, the jump is direct. With -1, it goes through the `__finally` blocks on the way.
    fn probar_salto(mask: i64) -> i32;
}

unsafe fn others() {
    unsafe {
        p!(c"longjmp: %d %d\n", probar_salto(0), probar_salto(-1));
        signal(15, on_signal);
        p!(c"raise: %d %d\n", raise(15), CALLS.load(SeqCst));
        p!(c"%d", getenv(c"PRUEBA_C".as_ptr()).is_null() as i32);
        p!(c" %d", _putenv(c"PRUEBA_C=valor".as_ptr()));
        p!(c" %s", getenv(c"prueba_c".as_ptr()));
        p!(c" %d", _putenv(c"PRUEBA_C=".as_ptr()));
        p!(c" %d\n", getenv(c"PRUEBA_C".as_ptr()).is_null() as i32);
        *_errno() = 3;
        let mut id = 0;
        let thread = _beginthreadex(0, 0, in_thread, 55, 0, &mut id);
        WaitForSingleObject(thread, u32::MAX);
        CloseHandle(thread);
        p!(c"principal: %d\n", *_errno());

        let output = __iob_func().byte_add(48);
        p!(c"_fileno: %d\n", _fileno(output));
        let mut line = [0_u8; 20];
        let read = fread(line.as_mut_ptr(), 1, 20, __iob_func());
        p!(
            c"entrada: %d %d\n",
            read as i32,
            (feof(__iob_func()) != 0) as i32
        );
        fflush(output);
        // The output redirected to a file, and read afterwards.
        let file = freopen(
            c"salida.tmp".as_ptr(),
            c"w".as_ptr(),
            __iob_func().byte_add(96),
        );
        fprintf(file, c"desviada %d".as_ptr(), 1);
        fclose(file);
        let file = fopen(c"salida.tmp".as_ptr(), c"r".as_ptr());
        fgets(line.as_mut_ptr(), 20, file);
        fclose(file);
        p!(c"%s %d\n", line.as_ptr(), remove(c"salida.tmp".as_ptr()));
    }
}

extern "C" fn first() {
    unsafe { p!(c"atexit: primera\n") };
}

extern "C" fn second() {
    unsafe { puts(c"atexit: segunda".as_ptr()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn inicio() -> ! {
    // SAFETY: the calls follow the documentation of each function.
    unsafe {
        let (mut count, mut arguments, mut environment) = (0, ptr::null_mut(), ptr::null_mut());
        __getmainargs(&mut count, &mut arguments, &mut environment, 0, &0);
        for i in 1..count as usize {
            p!(c"argumento %d: [%s]\n", i as i32, *arguments.add(i));
        }
        p!(c"%d\n", (*arguments.add(count as usize)).is_null() as i32);
        formats();
        numbers();
        scanning();
        strings();
        memory();
        mathematics();
        files();
        dates();
        others();
        atexit(first);
        atexit(second);
        putchar('.' as i32);
        putchar('\n' as i32);
        exit(42)
    }
}
