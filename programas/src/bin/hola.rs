//! Ordinary console "Hello world": it only imports `kernel32.dll`.

#![no_std]
#![no_main]

use core::ptr;
use programas as _;

programas::comun::crt!();

const STD_OUTPUT_HANDLE: u32 = -11_i32 as u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> u64;
    fn WriteFile(file: u64, data: *const u8, size: u32, written: *mut u32, overlapped: u64) -> i32;
    fn ExitProcess(code: u32) -> !;
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    let text = "¡Hola, mundo, desde kernel32.dll!\r\n";
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let output = GetStdHandle(STD_OUTPUT_HANDLE);
        let done = WriteFile(output, text.as_ptr(), text.len() as u32, ptr::null_mut(), 0);
        ExitProcess(if done != 0 { 0 } else { 1 })
    }
}
