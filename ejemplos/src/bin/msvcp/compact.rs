//! `try` and `catch` with the compact tables that current C++ compilers write, for the handler that
//! programs take from `vcruntime140_1.dll`.
//!
//! The function has a `try` with four states inside: a cleanup of its own, an object to destroy and
//! another one behind a pointer. The first `catch` wants a `std::runtime_error&` and the second one
//! anything; each one says where to go on in a different way.

use core::arch::global_asm;

#[link(name = "vcruntime140_1", kind = "raw-dylib")]
unsafe extern "C" {
    fn __CxxFrameHandler4();
}

unsafe extern "C-unwind" {
    fn compact_try(body: Step, handler: Handler, data: *mut u8) -> u32;
}

type Step = extern "C-unwind" fn(*mut u8);
type Handler = extern "C-unwind" fn(*mut u8, u64);

global_asm!(
    ".text",
    ".globl compact_try",
    "compact_try:",
    ".seh_proc compact_try",
    ".seh_handler {personality}, @unwind, @except",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 96",
    ".seh_stackalloc 96",
    ".seh_endprologue",
    "mov [rsp + 40], rdx",
    "mov [rsp + 48], r8",
    "mov qword ptr [rsp + 56], 0",
    "mov qword ptr [rsp + 64], 111",
    "lea rax, [rsp + 80]",
    "mov [rsp + 72], rax",
    "mov qword ptr [rsp + 80], 222",
    "mov rax, rcx",
    "mov rcx, r8",
    "compact_begin:",
    "call rax",
    "nop",
    "compact_end:",
    "xor eax, eax",
    "compact_leave:",
    "add rsp, 96",
    "pop rbp",
    "ret",
    "compact_typed:",
    "mov eax, 1",
    "jmp compact_leave",
    "compact_wrong:",
    "mov eax, 99",
    "jmp compact_leave",
    "compact_any:",
    "mov eax, 2",
    "jmp compact_leave",
    ".seh_handlerdata",
    ".long compact_info@IMGREL",
    ".text",
    ".seh_endproc",
    // The bodies of the `catch` blocks receive the frame of the function in `rdx`.
    ".macro compact_catch name, result",
    "\\name:",
    ".seh_proc \\name",
    ".seh_handler {personality}, @unwind, @except",
    "mov [rsp + 16], rdx",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 32",
    ".seh_stackalloc 32",
    ".seh_endprologue",
    "mov rcx, [rdx + 48]",
    "mov rax, [rdx + 40]",
    "mov rdx, [rdx + 56]",
    "call rax",
    "mov eax, \\result",
    "add rsp, 32",
    "pop rbp",
    "ret",
    ".seh_handlerdata",
    ".long compact_catch_info@IMGREL",
    ".text",
    ".seh_endproc",
    ".endm",
    "compact_catch compact_catch_typed, 0",
    "compact_catch compact_catch_any, 1",
    "compact_cleanup:",
    ".seh_proc compact_cleanup",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 32",
    ".seh_stackalloc 32",
    ".seh_endprologue",
    "mov rcx, [rdx + 80]",
    "call {clean}",
    "nop",
    "add rsp, 32",
    "pop rbp",
    "ret",
    ".seh_endproc",
    ".data",
    ".p2align 3",
    "compact_type: .quad 0, 0",
    ".asciz \".?AVruntime_error@std@@\"",
    // Numbers below 128 take a byte, moved one place to the left.
    ".section .rdata,\"dr\"",
    "compact_info: .byte 0x38",
    ".long compact_states@IMGREL, compact_tries@IMGREL, compact_ranges@IMGREL",
    "compact_catch_info: .byte 0x21",
    ".long compact_nothing@IMGREL",
    ".byte 56 * 2",
    "compact_nothing: .byte 0",
    // How far back the next state is and what to do on the way there.
    "compact_states: .byte 5 * 2",
    ".byte (1 * 4) * 2",
    ".byte (1 * 4 + 3) * 2",
    ".long compact_cleanup@IMGREL",
    ".byte (5 * 4 + 1) * 2",
    ".long {destroy}@IMGREL",
    ".byte 64 * 2",
    ".byte (6 * 4 + 2) * 2",
    ".long {destroy}@IMGREL",
    ".byte 72 * 2",
    ".byte (19 * 4) * 2",
    "compact_tries: .byte 1 * 2, 0 * 2, 3 * 2, 4 * 2",
    ".long compact_catches@IMGREL",
    "compact_catches: .byte 2 * 2",
    // By reference, with a type, a place for the object and an address to go on at.
    ".byte 0x1F, 8 * 2",
    ".long compact_type@IMGREL",
    ".byte 56 * 2",
    ".long compact_catch_typed@IMGREL, compact_typed@IMGREL",
    // Anything, with two addresses.
    ".byte 0x29, 0x40 * 2",
    ".long compact_catch_any@IMGREL, compact_wrong@IMGREL, compact_any@IMGREL",
    // From where on it is in each state, plus one.
    "compact_ranges: .byte 2 * 2",
    ".byte (compact_begin - compact_try) * 2, 4 * 2",
    ".byte (compact_end - compact_begin) * 2, 0",
    ".text",
    personality = sym __CxxFrameHandler4,
    clean = sym clean,
    destroy = sym destroy,
);

extern "C" fn clean(value: u64) {
    println!("    limpieza: {value}");
}

extern "C" fn destroy(object: *const u64) {
    // SAFETY: the tables say where it is in the frame.
    println!("    destruido: {}", unsafe { *object });
}

#[derive(Debug, PartialEq)]
pub enum Ended {
    Whole,
    /// With a `std::runtime_error`.
    Typed,
    Any,
    Wrong(u32),
}

/// Runs `body` and, if it throws, `handler` inside the `catch`, with the object if it is of the type
/// it wants.
pub fn catch<B: FnMut(), H: FnMut(u64)>(body: B, handler: H) -> Ended {
    extern "C-unwind" fn first<B: FnMut(), H>(data: *mut u8) {
        // SAFETY: it is the pair of this call, and only one of its halves runs at a time.
        unsafe { (*data.cast::<(B, H)>()).0() };
    }
    extern "C-unwind" fn second<B, H: FnMut(u64)>(data: *mut u8, object: u64) {
        // SAFETY: as above.
        unsafe { (*data.cast::<(B, H)>()).1(object) };
    }
    let mut both = (body, handler);
    // SAFETY: the pair outlives the call.
    match unsafe { compact_try(first::<B, H>, second::<B, H>, (&raw mut both).cast()) } {
        0 => Ended::Whole,
        1 => Ended::Typed,
        2 => Ended::Any,
        other => Ended::Wrong(other),
    }
}
