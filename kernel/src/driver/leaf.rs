//! The functions that touch memory for the drivers. It may be that of a program, and then they can
//! fail: they do not use the stack, so that whoever calls them can handle it (`seh.rs`). Meanwhile
//! RDI and RSI are kept in R10 and R11.

use comun::nt::Context;
use core::arch::global_asm;

global_asm!(
    ".globl driver_leaf_start",
    "driver_leaf_start:",
    // (target, source, size). They may overlap.
    ".globl driver_move",
    "driver_move:",
    "mov rax, rcx",
    "mov r10, rdi",
    "mov r11, rsi",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    "mov rdx, rdi",
    "sub rdx, rsi",
    "cmp rdx, r8",
    "jb 2f",
    "rep movsb",
    "jmp 3f",
    // The target starts inside the source: from the end.
    "2:",
    "lea rdi, [rdi + rcx - 1]",
    "lea rsi, [rsi + rcx - 1]",
    "std",
    "rep movsb",
    "cld",
    "3:",
    "mov rdi, r10",
    "mov rsi, r11",
    "ret",
    // (target, byte, size).
    ".globl driver_set",
    "driver_set:",
    "mov r9, rcx",
    "mov r10, rdi",
    "mov r11, rsi",
    "mov rdi, rcx",
    "mov eax, edx",
    "mov rcx, r8",
    "rep stosb",
    "mov rdi, r10",
    "mov rax, r9",
    "ret",
    // (one, other, size). How many are equal from the start.
    ".globl driver_equal",
    "driver_equal:",
    "mov r10, rdi",
    "mov r11, rsi",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    "xor eax, eax",
    "cmp rcx, 0",
    "repe cmpsb",
    "je 4f",
    "inc rcx",
    "4:",
    "mov rax, r8",
    "sub rax, rcx",
    "mov rdi, r10",
    "mov rsi, r11",
    "ret",
    ".globl driver_leaf_end",
    "driver_leaf_end:",
);

unsafe extern "win64" {
    fn driver_leaf_start();
    fn driver_leaf_end();
    pub fn driver_move(target: *mut u8, source: *const u8, size: usize) -> *mut u8;
    pub fn driver_set(target: *mut u8, byte: i32, size: usize) -> *mut u8;
    pub fn driver_equal(one: *const u8, other: *const u8, size: usize) -> usize;
}

pub fn contains(address: u64) -> bool {
    let start = driver_leaf_start as *const () as u64;
    let end = driver_leaf_end as *const () as u64;
    (start..end).contains(&address)
}

/// Gives RDI and RSI back what they had when they were called. The only instructions that can fail
/// come after keeping them.
pub fn repair(context: &mut Context) {
    const RSI: usize = 6;
    const RDI: usize = 7;
    context.registers[RDI] = context.registers[10];
    context.registers[RSI] = context.registers[11];
}

/// `memcmp`.
pub unsafe extern "win64" fn compare(one: *const u8, other: *const u8, size: usize) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let equal = driver_equal(one, other, size);
        match equal == size {
            true => 0,
            false => *one.add(equal) as i32 - *other.add(equal) as i32,
        }
    }
}
