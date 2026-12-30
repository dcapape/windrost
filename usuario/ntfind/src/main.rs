//! `find.exe`, the DOS one, which searches for a text in files. It is only for `cmd`: elsewhere,
//! `find` is the Unix one.
//!
//! The rest is that of Microsoft's `coreutils` (<https://github.com/microsoft/coreutils>, folder
//! `deps/ntfind`), as it is there, with its MIT license, in `LICENSE`. Only this file is ours.

fn main() {
    std::process::exit(ntfind::ntfind_main());
}
