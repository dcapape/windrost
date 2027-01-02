//! What `ntdll.dll` asks of `wow64.dll`, which only 32-bit programs have loaded.

use crate::nt::{Context, ExceptionRecord};
use core::ffi::c_char;

/// Distance from the environment block of a thread to the one that its 32-bit code sees.
pub const TEB_32: u64 = 0x2000;
/// The same for the one of the process.
pub const PEB_32: u64 = 0x1000;
/// Selector of 32-bit code.
pub const CODE_32: u16 = 0x23;
/// Where the DLLs that only 32-bit programs use are.
pub const FOLDER: &str = r"C:\Windows\SysWOW64\";

/// The export `wow64_hooks`.
#[repr(C)]
pub struct Hooks {
    /// Address for 32-bit code of the function or variable with that name, which 64-bit DLLs have at
    /// `address`, or zero if they do not. It gives zero if it does not know how to call it.
    pub link: unsafe extern "system" fn(name: *const c_char, address: u64) -> u32,
    /// The same for one without arguments that does not return.
    pub plain: unsafe extern "system" fn(address: u64) -> u32,
    /// The current thread starts or ends.
    pub attach: unsafe extern "system" fn(),
    pub detach: unsafe extern "system" fn(),
    /// Prepares the thread-local storage of a 32-bit image, from its `IMAGE_TLS_DIRECTORY32`.
    pub add_tls: unsafe extern "system" fn(directory: u64),
    /// Notifies an image: the functions of its TLS table and its entry point, which can be zero.
    pub notify: unsafe extern "system" fn(
        base: u64,
        entry: u64,
        callbacks: u64,
        reason: u32,
        reserved: u64,
    ) -> i32,
    /// Runs the program.
    pub run: unsafe extern "system" fn(entry: u64) -> u32,
    /// Offers an exception to the 32-bit code. `stack` is where the 64-bit one was when it was
    /// called, or zero if it happened in the 32-bit one. Not zero if it continues.
    pub dispatch: unsafe extern "system" fn(
        record: *mut ExceptionRecord,
        context: *mut Context,
        stack: u64,
    ) -> i32,
    /// Address for 64-bit code of a function of a 32-bit DLL, or the same one if it is not known what it
    /// takes.
    pub export: unsafe extern "system" fn(name: *const c_char, address: u64) -> u64,
    /// Where 32-bit code calls 64-bit code from: the walk of the stack stops there.
    pub gate: [u64; 2],
}

// SAFETY: it does not change.
unsafe impl Sync for Hooks {}
