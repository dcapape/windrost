//! Windows programs to test windrost. They use neither the C library nor Rust's: only the system DLLs
//! that each one declares.

#![no_std]

// Each program provides `memcpy` and company with `comun::crt!()`: they would otherwise come from the
// C library.
pub use comun;
use core::fmt::{self, Write};

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn GetLastError() -> u32;
    pub fn SetLastError(error: u32);
    fn GetStdHandle(which: u32) -> u64;
    fn WriteFile(file: u64, data: *const u8, size: u32, written: *mut u32, overlapped: u64) -> i32;
}

// `core` mentions this one, although here nothing unwinds the stack.
core::arch::global_asm!(
    ".globl rust_eh_personality",
    "rust_eh_personality:",
    "mov eax, 1",
    "ret",
);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it ends the process with a recognizable error.
    unsafe { core::arch::asm!("int 0x29", in("ecx") 7, options(noreturn)) }
}

pub struct Output;

impl Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut written = 0;
        // SAFETY: the text is valid during the call.
        let done = unsafe {
            let output = GetStdHandle(-11_i32 as u32);
            WriteFile(output, text.as_ptr(), text.len() as u32, &mut written, 0)
        };
        if done != 0 && written as usize == text.len() {
            Ok(())
        } else {
            Err(fmt::Error)
        }
    }
}

#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => {{
        use core::fmt::Write;
        let _ = write!($crate::Output, $($arg)*);
        let _ = $crate::Output.write_str("\r\n");
    }};
}

/// Writes the result of a call and the error it leaves, if it fails.
#[macro_export]
macro_rules! show {
    ($name:expr, $call:expr) => {{
        $crate::SetLastError(0);
        let result = $call;
        if result as i64 == 0 || result as i64 == -1 || result as i64 == 0xFFFF_FFFF {
            $crate::say!("{}: {:#x}, error {}", $name, result, $crate::GetLastError());
        } else {
            $crate::say!("{}: {:#x}", $name, result);
        }
        result
    }};
}

/// For handles and addresses, which change from one run to another.
#[macro_export]
macro_rules! show_valid {
    ($name:expr, $call:expr) => {{
        $crate::SetLastError(0);
        let result = $call;
        let valid = result != 0 && result != u64::MAX;
        $crate::say!(
            "{}: {}, error {}",
            $name,
            if valid { "sí" } else { "no" },
            $crate::GetLastError()
        );
        result
    }};
}

/// UTF-16 text ending in a null.
pub struct Wide(pub [u16; 300]);

pub fn w(text: &str) -> Wide {
    let mut wide = [0; 300];
    for (target, unit) in wide[..299].iter_mut().zip(text.encode_utf16()) {
        *target = unit;
    }
    Wide(wide)
}

impl Wide {
    pub fn ptr(&self) -> *const u16 {
        self.0.as_ptr()
    }
}

pub struct Text<'a>(pub &'a [u16]);

impl fmt::Display for Text<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let end = self.0.iter().position(|&c| c == 0).unwrap_or(self.0.len());
        char::decode_utf16(self.0[..end].iter().copied())
            .try_for_each(|c| f.write_char(c.unwrap_or('\u{FFFD}')))
    }
}
