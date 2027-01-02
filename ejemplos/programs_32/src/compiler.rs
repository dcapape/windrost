//! What the compiler calls by itself, which in other programs is in the libraries of Microsoft.

use core::arch::{asm, naked_asm};
use core::ffi::{c_char, c_void};

#[unsafe(no_mangle)]
static _fltused: i32 = 0;

/// `core` mentions it, but nothing unwinds the stack.
#[unsafe(no_mangle)]
extern "C" fn __CxxFrameHandler3() {}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(to: *mut c_void, from: *const c_void, size: usize) -> *mut c_void {
    // SAFETY: the one who calls says what is valid. ESI is not for the program to choose.
    unsafe {
        asm!(
            "xchg esi, eax",
            "rep movsb",
            "mov esi, eax",
            inout("ecx") size => _,
            inout("edi") to => _,
            inout("eax") from => _,
            options(nostack),
        );
    }
    to
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memmove(to: *mut c_void, from: *const c_void, size: usize) -> *mut c_void {
    unsafe {
        if (to as usize).wrapping_sub(from as usize) >= size {
            return memcpy(to, from, size);
        }
        // They overlap: from the end.
        asm!(
            "xchg esi, eax",
            "std",
            "rep movsb",
            "cld",
            "mov esi, eax",
            inout("ecx") size => _,
            inout("edi") (to as usize + size).wrapping_sub(1) => _,
            inout("eax") (from as usize + size).wrapping_sub(1) => _,
            options(nostack),
        );
    }
    to
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(to: *mut c_void, value: i32, size: usize) -> *mut c_void {
    unsafe {
        asm!(
            "rep stosb",
            inout("ecx") size => _,
            inout("edi") to => _,
            in("al") value as u8,
            options(nostack),
        );
    }
    to
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(one: *const c_void, other: *const c_void, size: usize) -> i32 {
    let (one, other) = (one.cast::<u8>(), other.cast::<u8>());
    for index in 0..size {
        // Volatile, so that the compiler does not put a call to this same function here.
        let pair = unsafe { [one, other].map(|list| list.add(index).read_volatile()) };
        if pair[0] != pair[1] {
            return pair[0] as i32 - pair[1] as i32;
        }
    }
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn strlen(text: *const c_char) -> usize {
    let mut length = 0;
    while unsafe { text.add(length).read_volatile() } != 0 {
        length += 1;
    }
    length
}

/// Result and remainder, one bit at a time.
fn divide(value: u64, by: u64) -> (u64, u64) {
    let (mut result, mut rest) = (0, 0u64);
    for bit in (0..64).rev() {
        let is_over = rest >> 63 != 0;
        rest = rest << 1 | value >> bit & 1;
        if is_over || rest >= by {
            rest = rest.wrapping_sub(by);
            result |= 1 << bit;
        }
    }
    (result, rest)
}

extern "stdcall" fn quotient(value: u64, by: u64) -> u64 {
    divide(value, by).0
}

extern "stdcall" fn remainder(value: u64, by: u64) -> u64 {
    divide(value, by).1
}

/// The name of these does not say how much they take off the stack, as others do.
#[unsafe(no_mangle)]
#[unsafe(naked)]
extern "C" fn _aulldiv() {
    naked_asm!("jmp {}", sym quotient)
}

#[unsafe(no_mangle)]
#[unsafe(naked)]
extern "C" fn _aullrem() {
    naked_asm!("jmp {}", sym remainder)
}
