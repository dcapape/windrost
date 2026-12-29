//! `std::cin`, `std::cout` and the others. They are made when the library is loaded.

use crate::crt::{__acrt_iob_func, DecodePointer, EncodePointer, File, abort};
use crate::filebuf::{self, FileBuffer};
use crate::ios::{self, flag};
use crate::istream::{self, Istream};
use crate::kind::{Kind, Narrow, Short, Wide};
use crate::ostream::{self, Ostream, ios_of};
use core::mem::MaybeUninit;

/// The streams of a kind of character. The programs see them, and what they use to write is here.
struct Streams<K: Kind> {
    input: *mut Istream<K>,
    output: *mut Ostream<K>,
    error: *mut Ostream<K>,
    log: *mut Ostream<K>,
    files: *mut [MaybeUninit<FileBuffer<K>>; 4],
}

macro_rules! streams {
    ($($function:ident $kind:ident: $input:ident $output:ident $error:ident $log:ident;)*) => {
        $(fn $function() -> Streams<$kind> {
            unsafe extern "C" {
                static mut $input: u8;
                static mut $output: u8;
                static mut $error: u8;
                static mut $log: u8;
            }
            static mut FILES: [MaybeUninit<FileBuffer<$kind>>; 4] =
                [const { MaybeUninit::uninit() }; 4];
            Streams {
                input: (&raw mut $input).cast(),
                output: (&raw mut $output).cast(),
                error: (&raw mut $error).cast(),
                log: (&raw mut $log).cast(),
                files: &raw mut FILES,
            }
        })*
    };
}

streams! {
    narrow Narrow: cin_c cout_c cerr_c clog_c;
    wide Wide: cin_w cout_w cerr_w clog_w;
    short Short: cin_g cout_g cerr_g clog_g;
}

impl<K: Kind> Streams<K> {
    unsafe fn output(&self, at: usize, stream: *mut Ostream<K>, file: *mut File) {
        ostream::ctor(stream, self.file(at, file).cast(), false, 1);
    }

    unsafe fn file(&self, at: usize, file: *mut File) -> *mut FileBuffer<K> {
        let buffer = (&raw mut (*self.files)[at]).cast::<FileBuffer<K>>();
        filebuf::ctor(buffer, file);
        buffer
    }

    unsafe fn start(&self) {
        let [input, output, error] = [0, 1, 2].map(|index| __acrt_iob_func(index));
        istream::ctor(self.input, self.file(0, input).cast(), false, 1);
        self.output(1, self.output, output);
        self.output(2, self.error, error);
        self.output(3, self.log, error);
        (*ios_of::<K, _>(self.input)).tie = self.output;
        let ios = ios_of::<K, _>(self.error);
        (*ios).tie = self.output;
        ios::setf(ios.cast(), flag::UNITBUF);
    }

    unsafe fn flush(&self) {
        for stream in [self.output, self.error, self.log] {
            ostream::flush(stream);
        }
    }
}

pub unsafe fn start() {
    narrow().start();
    wide().start();
    short().start();
}

// --- `ios_base::Init`: the last one that goes writes what is left ---

unsafe extern "C" {
    static mut init_count: i32;
    static mut init_count_w: i32;
    static mut init_count_g: i32;
}

unsafe fn enter(count: *mut i32) {
    *count = if *count < 0 { 1 } else { *count + 1 };
}
unsafe fn leave(count: *mut i32) -> bool {
    *count -= 1;
    *count == 0
}

//= static void ios_base::Init::_Init_ctor(ios_base::Init*)
pub unsafe extern "C" fn init_enter(_this: *mut u8) {
    enter(&raw mut init_count);
}
//= static void ios_base::Init::_Init_dtor(ios_base::Init*) | ios_base::Init::dtor()
pub unsafe extern "C" fn init_leave(_this: *mut u8) {
    if leave(&raw mut init_count) {
        narrow().flush();
    }
}
//= ios_base::Init::ctor()
pub unsafe extern "C" fn init(this: *mut u8) -> *mut u8 {
    init_enter(this);
    this
}
//= static int& ios_base::Init::_Init_cnt_func()
pub extern "C" fn init_count_place() -> *mut i32 {
    &raw mut init_count
}
//= _Winit::ctor()
pub unsafe extern "C" fn init_wide(this: *mut u8) -> *mut u8 {
    enter(&raw mut init_count_w);
    this
}
//= _Winit::dtor()
pub unsafe extern "C" fn init_wide_end(_this: *mut u8) {
    if leave(&raw mut init_count_w) {
        wide().flush();
    }
}
//= _UShinit::ctor()
pub unsafe extern "C" fn init_short(this: *mut u8) -> *mut u8 {
    enter(&raw mut init_count_g);
    this
}
//= _UShinit::dtor()
pub unsafe extern "C" fn init_short_end(_this: *mut u8) {
    if leave(&raw mut init_count_g) {
        short().flush();
    }
}
//= ios_base::Init::operator=(const ios_base::Init&) | _Winit::operator=(const _Winit&)
//= _UShinit::operator=(const _UShinit&)
//= _Iosb<int>::operator=(const _Iosb<int>&) | _Iosb<int>::operator=(_Iosb<int>&&)
pub extern "C" fn init_assign(this: *mut u8) -> *mut u8 {
    this
}

// --- `_Atexit` ---

const MOST: usize = 10;
static mut AT_EXIT: [u64; MOST] = [0; MOST];
static mut AT_EXIT_COUNT: usize = 0;

//= ::_Atexit(void(*)())
pub unsafe extern "C" fn at_exit(function: u64) {
    if AT_EXIT_COUNT == MOST {
        abort();
    }
    AT_EXIT[AT_EXIT_COUNT] = EncodePointer(function);
    AT_EXIT_COUNT += 1;
}

/// Runs what was left for the end, the last one first.
pub unsafe fn end() {
    while AT_EXIT_COUNT > 0 {
        AT_EXIT_COUNT -= 1;
        let function = DecodePointer(AT_EXIT[AT_EXIT_COUNT]);
        if function != 0 {
            core::mem::transmute::<u64, extern "C" fn()>(function)();
        }
    }
}
