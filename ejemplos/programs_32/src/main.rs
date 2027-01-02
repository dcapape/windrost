//! A 32-bit program that checks what windrost does for those like it (`usuario/wow64`): calls with each kind
//! of argument, structures that change, functions of its own that Windows calls, exceptions, threads and
//! windows. It is for `i686-pc-windows-msvc`, and without the standard library, so that it is linked with
//! only what Rust brings. On the other targets it does nothing.

#![cfg_attr(target_arch = "x86", no_std, no_main)]

#[cfg(target_arch = "x86")]
mod compiler;
#[cfg(target_arch = "x86")]
mod program;
#[cfg(target_arch = "x86")]
mod windows;

#[cfg(not(target_arch = "x86"))]
fn main() {}
