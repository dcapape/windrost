//! `msvcp140.dll`: the C++ standard library that the programs made with Visual Studio 2015 and
//! later use. The compiler puts most of it inside each program; here is what the programs do not
//! carry: streams, locales, threads, clocks, files, exceptions and some mathematics.
//!
//! Each `//=` says which C++ function the one below is, as its declaration without the result
//! needs to be. `E` is any kind of character. `exports.rs` has the list with the names that the
//! compiler gives them, and `tables.s` the data.
//!
//! What the headers of Microsoft's library (<https://github.com/microsoft/STL>, Apache License 2.0
//! with LLVM exceptions) say about how each thing is in memory has to be respected, since the
//! programs carry their half. Several modules are adapted from it, and say so.

#![no_std]
#![allow(
    unsafe_op_in_unsafe_fn,
    static_mut_refs,
    non_snake_case,
    non_upper_case_globals
)]
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod codecvt;
mod companions;
mod convert;
mod crt;
mod ctype;
mod errors;
mod exception_ptr;
mod exports;
mod filebuf;
mod filesystem;
mod ios;
mod istream;
mod iterator;
mod kind;
mod locale;
mod locinfo;
mod lock;
mod math;
mod numget;
mod numput;
mod ostream;
mod parallel;
mod punct;
mod seh;
mod special;
mod standard;
mod streambuf;
mod text;
mod thread;
mod throw;
mod timeget;
mod timeput;

comun::runtime!();

const DETACH: u32 = 0;
const ATTACH: u32 = 1;

/// # Safety
/// The loader calls it.
#[unsafe(no_mangle)]
unsafe extern "C" fn inicio_msvcp140(_module: u64, reason: u32, exiting: u64) -> i32 {
    match reason {
        ATTACH => standard::start(),
        DETACH => standard::end(),
        _ => {}
    }
    let _ = exiting;
    1
}
