//! `try`/`catch (...)` and cleanups that also run when a C++ exception goes by.
//!
//! Rust, built without unwinding, has neither. But the functions it generates do carry their
//! unwind information, so an exception can cross them: all that is missing is the two frames below,
//! with the tables the Microsoft compiler would have written for them. The handler runs *inside*
//! the `catch`, where throwing again what was caught makes sense.

use core::arch::global_asm;

#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    fn __CxxFrameHandler3();
}

unsafe extern "C" {
    fn mios_try(body: Step, handler: Step, data: *mut u8) -> u32;
    fn mios_finally(body: Step, cleanup: Step, data: *mut u8);
}

type Step = extern "C" fn(*mut u8);

global_asm!(
    ".text",
    ".globl mios_try",
    "mios_try:",
    ".seh_proc mios_try",
    ".seh_handler {personality}, @unwind, @except",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 64",
    ".seh_stackalloc 64",
    ".seh_endprologue",
    "mov qword ptr [rsp + 32], -2",
    "mov [rsp + 40], rdx",
    "mov [rsp + 48], r8",
    "mov rax, rcx",
    "mov rcx, r8",
    "mios_try_begin:",
    "call rax",
    "nop",
    "mios_try_end:",
    "xor eax, eax",
    "mios_try_leave:",
    "add rsp, 64",
    "pop rbp",
    "ret",
    "mios_try_caught:",
    "mov eax, 1",
    "jmp mios_try_leave",
    ".seh_handlerdata",
    ".long mios_try_info@IMGREL",
    ".text",
    ".seh_endproc",
    // The body of the `catch`: it receives in `rdx` the frame of the function and returns where to
    // go on.
    "mios_try_catch:",
    ".seh_proc mios_try_catch",
    ".seh_handler {personality}, @unwind, @except",
    "mov [rsp + 16], rdx",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 32",
    ".seh_stackalloc 32",
    ".seh_endprologue",
    "mov rcx, [rdx + 48]",
    "call [rdx + 40]",
    "lea rax, [rip + mios_try_caught]",
    "add rsp, 32",
    "pop rbp",
    "ret",
    ".seh_handlerdata",
    ".long mios_try_info@IMGREL",
    ".text",
    ".seh_endproc",
    ".globl mios_finally",
    "mios_finally:",
    ".seh_proc mios_finally",
    ".seh_handler {personality}, @unwind, @except",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 64",
    ".seh_stackalloc 64",
    ".seh_endprologue",
    "mov qword ptr [rsp + 32], -2",
    "mov [rsp + 40], rdx",
    "mov [rsp + 48], r8",
    "mov rax, rcx",
    "mov rcx, r8",
    "mios_finally_begin:",
    "call rax",
    "nop",
    "mios_finally_end:",
    "mov rcx, [rsp + 48]",
    "call [rsp + 40]",
    "nop",
    "add rsp, 64",
    "pop rbp",
    "ret",
    ".seh_handlerdata",
    ".long mios_finally_info@IMGREL",
    ".text",
    ".seh_endproc",
    "mios_finally_cleanup:",
    ".seh_proc mios_finally_cleanup",
    "mov [rsp + 16], rdx",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 32",
    ".seh_stackalloc 32",
    ".seh_endprologue",
    "mov rcx, [rdx + 48]",
    "call [rdx + 40]",
    "nop",
    "add rsp, 32",
    "pop rbp",
    "ret",
    ".seh_endproc",
    // The tables: states, `try` blocks and which state each address is in.
    ".section .rdata,\"dr\"",
    ".p2align 3",
    "mios_try_info:",
    ".long 0x19930522, 2, mios_try_states@IMGREL, 1, mios_try_blocks@IMGREL",
    ".long 4, mios_try_ranges@IMGREL, 32, 0, 1",
    "mios_try_states: .long -1, 0, -1, 0",
    "mios_try_blocks: .long 0, 0, 1, 1, mios_try_catches@IMGREL",
    "mios_try_catches: .long 0x40, 0, 0, mios_try_catch@IMGREL, 56",
    "mios_try_ranges: .long mios_try@IMGREL, -1, mios_try_begin@IMGREL, 0",
    ".long mios_try_end@IMGREL, -1, mios_try_catch@IMGREL, 1",
    "mios_finally_info:",
    ".long 0x19930522, 1, mios_finally_states@IMGREL, 0, 0",
    ".long 3, mios_finally_ranges@IMGREL, 32, 0, 1",
    "mios_finally_states: .long -1, mios_finally_cleanup@IMGREL",
    "mios_finally_ranges: .long mios_finally@IMGREL, -1, mios_finally_begin@IMGREL, 0",
    ".long mios_finally_end@IMGREL, -1",
    ".text",
    personality = sym __CxxFrameHandler3,
);

/// Runs `body` and, if it throws, `handler` inside the `catch`. Says whether it was needed.
pub fn catch<B: FnMut(), H: FnMut()>(body: B, handler: H) -> bool {
    extern "C" fn first<B: FnMut(), H>(data: *mut u8) {
        // SAFETY: it is the pair of this very call, and only one of its halves runs at a time.
        unsafe { (*data.cast::<(B, H)>()).0() };
    }
    extern "C" fn second<B, H: FnMut()>(data: *mut u8) {
        // SAFETY: as above.
        unsafe { (*data.cast::<(B, H)>()).1() };
    }
    let mut both = (body, handler);
    // SAFETY: the pair outlives the call.
    unsafe { mios_try(first::<B, H>, second::<B, H>, (&raw mut both).cast()) != 0 }
}

/// Runs `body` and then `cleanup`, also if `body` throws.
pub fn finally<B: FnMut(), C: FnMut()>(body: B, cleanup: C) {
    extern "C" fn first<B: FnMut(), C>(data: *mut u8) {
        // SAFETY: as in `catch`.
        unsafe { (*data.cast::<(B, C)>()).0() };
    }
    extern "C" fn second<B, C: FnMut()>(data: *mut u8) {
        // SAFETY: as in `catch`.
        unsafe { (*data.cast::<(B, C)>()).1() };
    }
    let mut both = (body, cleanup);
    // SAFETY: the pair outlives the call.
    unsafe { mios_finally(first::<B, C>, second::<B, C>, (&raw mut both).cast()) };
}
