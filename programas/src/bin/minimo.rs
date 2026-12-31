//! Program without any DLL: it calls the windrost kernel directly, so it does not work on Windows. It
//! tests the loader: sections, data and relocations.

#![no_std]
#![no_main]

use comun::nt::{CURRENT_PROCESS, IoStatus, syscall};
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};
use programas as _;

programas::comun::crt!();

/// First output handle that windrost gives.
const STANDARD_OUTPUT: u64 = 8;

// Pointers in data: they are only valid if the relocations have been applied.
#[used]
static WORDS: [&str; 3] = ["Hola desde ", "un .exe ", "sin DLL\r\n"];
static INITIALIZED: AtomicU64 = AtomicU64::new(0x1234_5678);
static ZEROED: [AtomicU64; 1000] = [const { AtomicU64::new(0) }; 1000];

/// Call with nine arguments, those of `NtWriteFile`.
unsafe fn system_call(number: u32, a: [u64; 9]) -> u32 {
    let status: u64;
    unsafe {
        asm!(
            "sub rsp, 0x50",
            "mov [rsp + 0x28], {e}",
            "mov [rsp + 0x30], {f}",
            "mov [rsp + 0x38], {g}",
            "mov [rsp + 0x40], {h}",
            "mov [rsp + 0x48], {i}",
            "syscall",
            "add rsp, 0x50",
            e = in(reg) a[4], f = in(reg) a[5], g = in(reg) a[6],
            h = in(reg) a[7], i = in(reg) a[8],
            inout("rax") number as u64 => status,
            in("r10") a[0], in("rdx") a[1], in("r8") a[2], in("r9") a[3],
            out("rcx") _, out("r11") _,
        );
    }
    status as u32
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    let mut code = 42;
    // SAFETY: it is read as volatile so that the compiler does not resolve ahead of time what the
    // loader has to do.
    for word in unsafe { (&raw const WORDS).read_volatile() } {
        let mut io = IoStatus::default();
        let (text, length) = (word.as_ptr() as u64, word.len() as u64);
        let io_at = &raw mut io as u64;
        // SAFETY: the pointers are valid during the call.
        let status = unsafe {
            system_call(
                syscall::WRITE_FILE,
                [STANDARD_OUTPUT, 0, 0, 0, io_at, text, length, 0, 0],
            )
        };
        if status != 0 || io.information != length {
            code = 1;
        }
    }
    if INITIALIZED.swap(5, Ordering::Relaxed) != 0x1234_5678 {
        code = 2;
    }
    if ZEROED
        .iter()
        .any(|v| v.fetch_add(1, Ordering::Relaxed) != 0)
    {
        code = 3;
    }
    // SAFETY: it ends the process.
    unsafe {
        system_call(
            syscall::TERMINATE_PROCESS,
            [CURRENT_PROCESS, code, 0, 0, 0, 0, 0, 0, 0],
        );
    }
    unreachable!()
}
