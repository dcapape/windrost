//! C++ exceptions. There is no C++ compiler here, so the function that catches them is in assembly,
//! with the tables that one would make. It is equivalent to:
//!
//! ```cpp
//! try {
//!     Aviso a(1);
//!     try {
//!         Aviso b(2);
//!         lanza(caso);
//!     } catch (Valor v) {
//!         try { en_catch(v); } catch (Valor &otro) { dentro(otro); }
//!         despues(v); // may rethrow the exception
//!     }
//!     fin(3);
//! } catch (...) {
//!     fin(4);
//! }
//! ```

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};
use programas::say;

programas::comun::crt!();

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn LoadLibraryA(name: *const u8) -> u64;
    fn RaiseException(code: u32, flags: u32, count: u32, parameters: *const u64);
}

unsafe extern "system" {
    fn try_all(case: i32);
    static throw_info: [u32; 4];
}

/// Actual addresses of the handler and of `throw`, from the C library.
#[unsafe(no_mangle)]
static FRAME_HANDLER: AtomicU64 = AtomicU64::new(0);
static THROW: AtomicU64 = AtomicU64::new(0);

unsafe fn throw(value: *const i32, info: *const [u32; 4]) -> ! {
    // SAFETY: it is stored before starting.
    let function: extern "system" fn(*const i32, *const [u32; 4]) -> ! =
        unsafe { core::mem::transmute(THROW.load(Ordering::Relaxed)) };
    function(value, info)
}

/// What is thrown stays on the stack of whoever throws it, even though it will never return.
unsafe fn throw_value(value: i32) -> ! {
    say!("  lanzo {value}");
    unsafe { throw(&value, &raw const throw_info) }
}

#[unsafe(no_mangle)]
extern "system" fn destroy_value(value: *const i32) {
    // SAFETY: the library calls it with what was thrown.
    say!("  destruyo lo lanzado: {}", unsafe { *value });
}

#[unsafe(no_mangle)]
extern "system" fn finish(place: i32) {
    say!("  paso por {place}");
}

#[unsafe(no_mangle)]
unsafe extern "system" fn start(case: i32) {
    if case == 5 {
        // An exception that is not from C++.
        unsafe { RaiseException(0xE000_0001, 0, 0, ptr::null()) };
    }
    if case != 0 {
        unsafe { throw_value(case * 10) };
    }
}

#[unsafe(no_mangle)]
unsafe extern "system" fn in_catch(value: i32) {
    say!("  capturo {value}");
    match value {
        20 => unsafe { throw_value(21) },
        30 => unsafe { throw(ptr::null(), ptr::null()) },
        _ => {}
    }
}

#[unsafe(no_mangle)]
extern "system" fn in_inner_catch(value: *const i32) {
    // SAFETY: it is the reference the library gives.
    say!("  capturo dentro {}", unsafe { *value });
}

#[unsafe(no_mangle)]
unsafe extern "system" fn after(value: i32) {
    say!("  después de {value}");
    match value {
        40 => unsafe { throw(ptr::null(), ptr::null()) },
        60 => unsafe { throw_value(61) },
        _ => {}
    }
}

// The frame of `try_all`, counted from `rsp`: 0x20 a reference, 0x28 the value, 0x38 what the
// library records. The other functions receive that frame in `rdx`.
global_asm!(
    ".text",
    ".def frame_handler; .scl 2; .type 32; .endef",
    "frame_handler:",
    "jmp qword ptr [rip + FRAME_HANDLER]",
    // The body.
    ".globl try_all",
    ".def try_all; .scl 2; .type 32; .endef",
    ".seh_proc try_all",
    ".seh_handler frame_handler, @unwind, @except",
    "try_all:",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 0x40",
    ".seh_stackalloc 0x40",
    "lea rbp, [rsp + 0x40]",
    ".seh_setframe rbp, 0x40",
    ".seh_endprologue",
    "mov qword ptr [rbp - 8], -2",
    "body_3:",
    "call start",
    "nop",
    "body_1:",
    "mov ecx, 2",
    "call finish",
    "nop",
    "resume_1:",
    "mov ecx, 3",
    "call finish",
    "nop",
    "body_0:",
    "mov ecx, 1",
    "call finish",
    "nop",
    "body_end:",
    "resume_0:",
    "add rsp, 0x40",
    "pop rbp",
    "ret",
    ".seh_handlerdata",
    ".long function_info@IMGREL",
    ".text",
    ".seh_endproc",
    // catch (Valor v)
    ".def catch_1; .scl 3; .type 32; .endef",
    ".seh_proc catch_1",
    ".seh_handler frame_handler, @unwind, @except",
    "catch_1:",
    "mov [rsp + 0x10], rdx",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 0x20",
    ".seh_stackalloc 0x20",
    "lea rbp, [rdx + 0x40]",
    ".seh_endprologue",
    "catch_1_try:",
    "mov ecx, [rbp - 0x18]",
    "call in_catch",
    "nop",
    "catch_1_rest:",
    "nop",
    "resume_2:",
    "mov ecx, [rbp - 0x18]",
    "call after",
    "nop",
    "lea rax, [rip + resume_1]",
    "add rsp, 0x20",
    "pop rbp",
    "ret",
    ".seh_handlerdata",
    ".long function_info@IMGREL",
    ".text",
    ".seh_endproc",
    // catch (Valor &otro)
    ".def catch_2; .scl 3; .type 32; .endef",
    ".seh_proc catch_2",
    ".seh_handler frame_handler, @unwind, @except",
    "catch_2:",
    "mov [rsp + 0x10], rdx",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 0x20",
    ".seh_stackalloc 0x20",
    "lea rbp, [rdx + 0x40]",
    ".seh_endprologue",
    "mov rcx, [rbp - 0x20]",
    "call in_inner_catch",
    "nop",
    "lea rax, [rip + resume_2]",
    "add rsp, 0x20",
    "pop rbp",
    "ret",
    ".seh_handlerdata",
    ".long function_info@IMGREL",
    ".text",
    ".seh_endproc",
    // catch (...)
    ".def catch_0; .scl 3; .type 32; .endef",
    ".seh_proc catch_0",
    ".seh_handler frame_handler, @unwind, @except",
    "catch_0:",
    "mov [rsp + 0x10], rdx",
    "push rbp",
    ".seh_pushreg rbp",
    "sub rsp, 0x20",
    ".seh_stackalloc 0x20",
    "lea rbp, [rdx + 0x40]",
    ".seh_endprologue",
    "mov ecx, 4",
    "call finish",
    "nop",
    "lea rax, [rip + resume_0]",
    "add rsp, 0x20",
    "pop rbp",
    "ret",
    ".seh_handlerdata",
    ".long function_info@IMGREL",
    ".text",
    ".seh_endproc",
    // The `Aviso` objects, which here only say who they are.
    ".def destroy_a; .scl 3; .type 32; .endef",
    ".seh_proc destroy_a",
    "destroy_a:",
    "sub rsp, 0x28",
    ".seh_stackalloc 0x28",
    ".seh_endprologue",
    "mov ecx, 1",
    "call finish",
    "nop",
    "add rsp, 0x28",
    "ret",
    ".seh_endproc",
    ".def destroy_b; .scl 3; .type 32; .endef",
    ".seh_proc destroy_b",
    "destroy_b:",
    "sub rsp, 0x28",
    ".seh_stackalloc 0x28",
    ".seh_endprologue",
    "mov ecx, 2",
    "call finish",
    "nop",
    "add rsp, 0x28",
    "ret",
    ".seh_endproc",
    // The tables. States: 0 the outer `try`, 1 with `a`, 2 the inner one, 3 with `b`, 4 the first
    // `catch`, 5 its `try`, 6 the `catch` of that one and 7 the outer one.
    ".section .rdata,\"dr\"",
    ".balign 8",
    "function_info:",
    ".long 0x19930522, 8, states@IMGREL, 3, tries@IMGREL, 10, ranges@IMGREL, 0x38, 0, 0",
    "states:",
    ".long -1, 0",
    ".long 0, destroy_a@IMGREL",
    ".long 1, 0",
    ".long 2, destroy_b@IMGREL",
    ".long 1, 0",
    ".long 4, 0",
    ".long 4, 0",
    ".long -1, 0",
    "tries:",
    ".long 5, 5, 6, 1, catches_2@IMGREL",
    ".long 2, 3, 6, 2, catches_1@IMGREL",
    ".long 0, 6, 7, 1, catches_0@IMGREL",
    "catches_2:",
    ".long 8, value_type@IMGREL, 0x20, catch_2@IMGREL, 0x38",
    "catches_1:",
    ".long 0, other_type@IMGREL, 0x28, catch_0@IMGREL, 0x38",
    ".long 0, value_type@IMGREL, 0x28, catch_1@IMGREL, 0x38",
    "catches_0:",
    ".long 0, 0, 0, catch_0@IMGREL, 0x38",
    "ranges:",
    ".long try_all@IMGREL, -1",
    ".long body_3@IMGREL, 3",
    ".long body_1@IMGREL, 1",
    ".long body_0@IMGREL, 0",
    ".long body_end@IMGREL, -1",
    ".long catch_1@IMGREL, 4",
    ".long catch_1_try@IMGREL, 5",
    ".long catch_1_rest@IMGREL, 4",
    ".long catch_2@IMGREL, 6",
    ".long catch_0@IMGREL, 7",
    // What is thrown: a number with a destructor, to see when it is destroyed.
    ".globl throw_info",
    "throw_info:",
    ".long 0, destroy_value@IMGREL, 0, kinds@IMGREL",
    "kinds:",
    ".long 1, kind@IMGREL",
    "kind:",
    ".long 0, value_type@IMGREL, 0, -1, 0, 4, 0",
    ".data",
    ".balign 8",
    "value_type:",
    ".quad 0, 0",
    ".asciz \".?AUValor@@\"",
    ".balign 8",
    "other_type:",
    ".quad 0, 0",
    ".asciz \".?AUOtro@@\"",
    ".text",
);

#[unsafe(no_mangle)]
extern "system" fn inicio() -> u32 {
    // SAFETY: the functions exist in all versions of the library.
    unsafe {
        let library = LoadLibraryA(c"ucrtbase.dll".as_ptr().cast());
        let find = |name: &core::ffi::CStr| GetProcAddress(library, name.as_ptr().cast());
        FRAME_HANDLER.store(find(c"__CxxFrameHandler3"), Ordering::Relaxed);
        THROW.store(find(c"_CxxThrowException"), Ordering::Relaxed);
        for (case, what) in [
            (0, "sin excepción"),
            (1, "se captura"),
            (2, "otra dentro del catch"),
            (3, "se repite dentro del catch"),
            (4, "se repite hacia fuera"),
            (5, "no es de C++"),
            (6, "otra desde el catch hacia fuera"),
            (1, "se captura otra vez"),
        ] {
            say!("{what}:");
            try_all(case);
        }
    }
    0
}
