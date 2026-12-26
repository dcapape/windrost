//! `setjmp` y `longjmp`, con el `jmp_buf` de Windows para x64.

use crate::sys::RtlUnwindEx;
use comun::nt::ExceptionRecord;
use core::arch::naked_asm;

const STATUS_LONGJUMP: u32 = 0x8000_0026;

/// Recibe el buffer y el marco de quien llama.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn _setjmp(_buffer: *mut u64, _frame: u64) -> i32 {
    naked_asm!(
        "mov [rcx], rdx",
        "mov [rcx + 0x08], rbx",
        "lea rax, [rsp + 8]",
        "mov [rcx + 0x10], rax",
        "mov [rcx + 0x18], rbp",
        "mov [rcx + 0x20], rsi",
        "mov [rcx + 0x28], rdi",
        "mov [rcx + 0x30], r12",
        "mov [rcx + 0x38], r13",
        "mov [rcx + 0x40], r14",
        "mov [rcx + 0x48], r15",
        "mov rax, [rsp]",
        "mov [rcx + 0x50], rax",
        "stmxcsr [rcx + 0x58]",
        "fnstcw [rcx + 0x5C]",
        "movdqu [rcx + 0x60], xmm6",
        "movdqu [rcx + 0x70], xmm7",
        "movdqu [rcx + 0x80], xmm8",
        "movdqu [rcx + 0x90], xmm9",
        "movdqu [rcx + 0xA0], xmm10",
        "movdqu [rcx + 0xB0], xmm11",
        "movdqu [rcx + 0xC0], xmm12",
        "movdqu [rcx + 0xD0], xmm13",
        "movdqu [rcx + 0xE0], xmm14",
        "movdqu [rcx + 0xF0], xmm15",
        "xor eax, eax",
        "ret",
    )
}

#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn _setjmpex(_buffer: *mut u64, _frame: u64) -> i32 {
    naked_asm!("jmp {}", sym _setjmp)
}

/// El nombre que le da `vcruntime140.dll`.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn __intrinsic_setjmp(_buffer: *mut u64, _frame: u64) -> i32 {
    naked_asm!("jmp {}", sym _setjmp)
}

/// Sin marco guardado: vuelve sin avisar a nadie por el camino.
#[unsafe(naked)]
unsafe extern "C" fn restore(_buffer: *const u64, _value: i32) -> ! {
    naked_asm!(
        "mov eax, edx",
        "mov rbx, [rcx + 0x08]",
        "mov rbp, [rcx + 0x18]",
        "mov rsi, [rcx + 0x20]",
        "mov rdi, [rcx + 0x28]",
        "mov r12, [rcx + 0x30]",
        "mov r13, [rcx + 0x38]",
        "mov r14, [rcx + 0x40]",
        "mov r15, [rcx + 0x48]",
        "ldmxcsr [rcx + 0x58]",
        "fnclex",
        "fldcw [rcx + 0x5C]",
        "movdqu xmm6, [rcx + 0x60]",
        "movdqu xmm7, [rcx + 0x70]",
        "movdqu xmm8, [rcx + 0x80]",
        "movdqu xmm9, [rcx + 0x90]",
        "movdqu xmm10, [rcx + 0xA0]",
        "movdqu xmm11, [rcx + 0xB0]",
        "movdqu xmm12, [rcx + 0xC0]",
        "movdqu xmm13, [rcx + 0xD0]",
        "movdqu xmm14, [rcx + 0xE0]",
        "movdqu xmm15, [rcx + 0xF0]",
        "mov rsp, [rcx + 0x10]",
        "jmp qword ptr [rcx + 0x50]",
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn longjmp(buffer: *const u64, value: i32) -> ! {
    let value = if value == 0 { 1 } else { value };
    unsafe {
        let frame = *buffer;
        if frame != 0 {
            // Pasa por los `__finally` que haya entre medias.
            let mut record = ExceptionRecord {
                code: STATUS_LONGJUMP,
                parameter_count: 1,
                ..ExceptionRecord::default()
            };
            record.parameters[0] = buffer as u64;
            #[repr(align(16))]
            struct Space([u8; 0x4D0]);
            let mut context = Space([0; 0x4D0]);
            let target = *buffer.add(10);
            RtlUnwindEx(
                frame,
                target,
                &mut record,
                value as u64,
                context.0.as_mut_ptr(),
                0,
            );
        }
        restore(buffer, value)
    }
}
