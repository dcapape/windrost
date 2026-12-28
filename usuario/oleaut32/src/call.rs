//! Calling a function that is only known at run time: its address and the types of its arguments.
//! Also an object by the name of what is asked of it (`IDispatch`).

use crate::object::method;
use crate::variant::{VariantInit, kind, kind_of};
use crate::{E_INVALIDARG, S_OK};
use alloc::vec::Vec;
use core::arch::naked_asm;

/// An argument goes in eight bytes. The first four, in the integer registers and also in the
/// floating-point ones: each function looks at those that correspond to it. Leaves in `result` what
/// is in the two registers in which the answer can come back.
#[unsafe(naked)]
pub unsafe extern "system" fn invoke(
    function: u64,
    arguments: *const u64,
    count: usize,
    result: *mut [u64; 2],
) {
    naked_asm!(
        "push rbp",
        "push rsi",
        "push rdi",
        "push rbx",
        "mov rbp, rsp",
        "mov rax, rcx",
        "mov rsi, rdx",
        "mov rcx, r8",
        "mov rbx, r9",
        "lea r10, [r8 * 8 + 32]",
        "sub rsp, r10",
        "and rsp, -16",
        "mov rdi, rsp",
        "cld",
        "rep movsq",
        "mov rcx, [rsp]",
        "mov rdx, [rsp + 8]",
        "mov r8, [rsp + 16]",
        "mov r9, [rsp + 24]",
        "movq xmm0, rcx",
        "movq xmm1, rdx",
        "movq xmm2, r8",
        "movq xmm3, r9",
        "call rax",
        "mov [rbx], rax",
        "movsd [rbx + 8], xmm0",
        "mov rsp, rbp",
        "pop rbx",
        "pop rdi",
        "pop rsi",
        "pop rbp",
        "ret",
    )
}

/// In 64 bits there is only one calling convention, so it does not matter which one is given.
pub unsafe extern "system" fn DispCallFunc(
    object: u64,
    offset: usize,
    _convention: u32,
    returns: u16,
    count: u32,
    kinds: *const u16,
    arguments: *const *const u8,
    result: *mut u8,
) -> i32 {
    /// With more, the stack would have to be touched little by little.
    const MAXIMUM: u32 = 255;
    if count > MAXIMUM || count > 0 && (kinds.is_null() || arguments.is_null()) {
        return E_INVALIDARG;
    }
    unsafe {
        // What does not fit in a register is left by the function where it is told.
        let is_large = matches!(returns, kind::VARIANT | kind::DECIMAL);
        let mut values = Vec::with_capacity(count as usize + 2);
        let mut large = [0u64; 3];
        let function = match object {
            0 => offset as u64,
            _ => {
                values.push(object);
                let table = *(object as *const u64);
                *((table + offset as u64) as *const u64)
            }
        };
        if is_large {
            values.push(&raw mut large as u64);
        }
        for at in 0..count as usize {
            let argument = *arguments.add(at);
            values.push(match *kinds.add(at) {
                // They do not fit either: their address goes.
                kind::VARIANT | kind::DECIMAL => argument as u64,
                _ => argument.add(8).cast::<u64>().read(),
            });
        }
        let mut answer = [0; 2];
        invoke(function, values.as_ptr(), values.len(), &mut answer);
        if result.is_null() {
            return S_OK;
        }
        if returns == kind::VARIANT {
            result.cast::<[u64; 3]>().write(large);
            return S_OK;
        }
        VariantInit(result);
        if returns == kind::DECIMAL {
            result.cast::<[u64; 3]>().write(large);
        } else {
            let is_real = matches!(returns, kind::R4 | kind::R8 | kind::DATE);
            result.add(8).cast::<u64>().write(answer[is_real as usize]);
        }
        result.cast::<u16>().write(returns);
        debug_assert!(kind_of(result) == returns);
    }
    S_OK
}

pub unsafe extern "system" fn DispGetIDsOfNames(
    info: u64,
    names: *const *const u16,
    count: u32,
    ids: *mut i32,
) -> i32 {
    type Names = unsafe extern "system" fn(u64, *const *const u16, u32, *mut i32) -> i32;
    // SAFETY: the caller guarantees it.
    unsafe { method::<Names>(info, 10)(info, names, count, ids) }
}

pub unsafe extern "system" fn DispInvoke(
    object: u64,
    info: u64,
    member: i32,
    how: u16,
    arguments: u64,
    result: u64,
    exception: u64,
    wrong: u64,
) -> i32 {
    type Invoke = unsafe extern "system" fn(u64, u64, i32, u16, u64, u64, u64, u64) -> i32;
    // SAFETY: the caller guarantees it.
    unsafe {
        let invoke = method::<Invoke>(info, 11);
        invoke(
            info, object, member, how, arguments, result, exception, wrong,
        )
    }
}
