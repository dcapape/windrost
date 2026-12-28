//! Fibers: several stacks that take turns on the same thread, only when the program asks for it.

use crate::native::*;
use crate::thread::{ExitThread, teb};
use crate::{Bool, FALSE, TRUE, check, error, fail};
use alloc::boxed::Box;
use comun::nt::{CURRENT_PROCESS, Teb, memory};
use core::arch::global_asm;
use core::ptr;

/// The identifier of a fiber is its address. `GetFiberData` reads the first field directly, and
/// `switch` uses the position of the others.
#[repr(C)]
pub struct Fiber {
    data: u64,
    /// Top of the stack while it is stopped, with its registers on it.
    rsp: u64,
    exception_list: u64,
    stack_base: u64,
    stack_limit: u64,
    /// FLS table: each fiber has its own.
    fls: u64,
    /// Reservation that has to be freed with it. Zero if it is the stack of a thread.
    stack: u64,
    start: Option<extern "system" fn(u64)>,
}

/// Registers saved by `switch`: XMM6 to XMM15, the floating-point control ones, the eight integer
/// ones and the return address.
const SAVED: u64 = 10 * 16 + 8 + 8 * 8 + 8;

unsafe extern "system" {
    /// Saves the current fiber in `from` and continues in `to`.
    fn mi_os_switch(from: *mut Fiber, to: *const Fiber);
}

global_asm!(
    ".globl mi_os_switch",
    "mi_os_switch:",
    "push rbx",
    "push rbp",
    "push rdi",
    "push rsi",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "sub rsp, 168",
    "movups [rsp], xmm6",
    "movups [rsp + 16], xmm7",
    "movups [rsp + 32], xmm8",
    "movups [rsp + 48], xmm9",
    "movups [rsp + 64], xmm10",
    "movups [rsp + 80], xmm11",
    "movups [rsp + 96], xmm12",
    "movups [rsp + 112], xmm13",
    "movups [rsp + 128], xmm14",
    "movups [rsp + 144], xmm15",
    "stmxcsr [rsp + 160]",
    "fnstcw [rsp + 164]",
    // What the environment block says about the stack changes with it.
    "mov rax, gs:[0x30]",
    "mov [rcx + 8], rsp",
    "mov r8, [rax]",
    "mov [rcx + 16], r8",
    "mov r8, [rax + 8]",
    "mov [rcx + 24], r8",
    "mov r8, [rax + 16]",
    "mov [rcx + 32], r8",
    "mov r8, [rax + {fls}]",
    "mov [rcx + 40], r8",
    "mov r8, [rdx + 16]",
    "mov [rax], r8",
    "mov r8, [rdx + 24]",
    "mov [rax + 8], r8",
    "mov r8, [rdx + 32]",
    "mov [rax + 16], r8",
    "mov r8, [rdx + 40]",
    "mov [rax + {fls}], r8",
    "mov [rax + {fiber}], rdx",
    "mov rsp, [rdx + 8]",
    "movups xmm6, [rsp]",
    "movups xmm7, [rsp + 16]",
    "movups xmm8, [rsp + 32]",
    "movups xmm9, [rsp + 48]",
    "movups xmm10, [rsp + 64]",
    "movups xmm11, [rsp + 80]",
    "movups xmm12, [rsp + 96]",
    "movups xmm13, [rsp + 112]",
    "movups xmm14, [rsp + 128]",
    "movups xmm15, [rsp + 144]",
    "ldmxcsr [rsp + 160]",
    "fldcw [rsp + 164]",
    "add rsp, 168",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rsi",
    "pop rdi",
    "pop rbp",
    "pop rbx",
    "ret",
    fls = const Teb::FLS_SLOTS,
    fiber = const Teb::FIBER,
);

fn field(offset: usize) -> *mut u64 {
    teb().cast::<u8>().wrapping_add(offset).cast()
}

/// The running fiber, or null if the thread is not one.
fn current() -> *mut Fiber {
    // SAFETY: it is the environment block of this thread.
    match unsafe { *field(Teb::FIBER) } {
        0 | Teb::NO_FIBER => ptr::null_mut(),
        fiber => fiber as *mut Fiber,
    }
}

/// Each fiber starts here. When its function returns, the thread ends.
extern "system" fn begin() -> ! {
    // SAFETY: `mi_os_switch` has just set the fiber in the environment block.
    let fiber = unsafe { &*current() };
    if let Some(start) = fiber.start {
        start(fiber.data);
    }
    ExitThread(0)
}

/// Stack memory is provided as it is used, so `commit` is not needed. The floating-point registers
/// are always saved, whether or not the options ask for it.
#[unsafe(no_mangle)]
pub extern "system" fn CreateFiberEx(
    commit: usize,
    reserve: usize,
    _flags: u32,
    start: Option<extern "system" fn(u64)>,
    data: u64,
) -> u64 {
    const DEFAULT_STACK: usize = 1024 * 1024;
    let size = match reserve.max(commit) {
        0 => DEFAULT_STACK,
        size => size,
    };
    let (mut stack, mut size) = (0, size as u64);
    let kind = memory::RESERVE | memory::STACK;
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        NtAllocateVirtualMemory(
            CURRENT_PROCESS,
            &mut stack,
            0,
            &mut size,
            kind,
            memory::READ_WRITE,
        )
    };
    if check(status) == FALSE {
        return 0;
    }
    let top = stack + size;
    // `begin` expects the stack as after a `call`: 32 bytes for its arguments and a return address,
    // which is zero so that nobody looks further.
    let rsp = top - 64 - 8 - SAVED;
    // SAFETY: the stack is new and nobody else uses it. The rest is zero.
    unsafe {
        const DEFAULT_MXCSR: u32 = 0x1F80;
        const DEFAULT_CONTROL: u32 = 0x27F;
        *((rsp + 160) as *mut [u32; 2]) = [DEFAULT_MXCSR, DEFAULT_CONTROL];
        *((rsp + SAVED - 8) as *mut u64) = begin as *const () as u64;
    }
    Box::into_raw(Box::new(Fiber {
        data,
        rsp,
        exception_list: 0,
        stack_base: top,
        stack_limit: stack + 0x1000,
        fls: 0,
        stack,
        start,
    })) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateFiber(
    size: usize,
    start: Option<extern "system" fn(u64)>,
    data: u64,
) -> u64 {
    CreateFiberEx(size, 0, 0, start, data)
}

/// Deleting the running fiber ends the thread.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteFiber(fiber: *mut Fiber) {
    if fiber == current() {
        ExitThread(1);
    }
    const NOTIFY_AND_FREE: u32 = 3;
    // SAFETY: guaranteed by the caller: the fiber is stopped and will not be used again.
    unsafe {
        let fiber = Box::from_raw(fiber);
        RtlProcessFlsData(fiber.fls, NOTIFY_AND_FREE);
        if fiber.stack != 0 {
            let (mut base, mut size) = (fiber.stack, 0);
            NtFreeVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, memory::RELEASE);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SwitchToFiber(fiber: *mut Fiber) {
    let from = current();
    if from != fiber {
        unsafe { mi_os_switch(from, fiber) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn ConvertThreadToFiberEx(data: u64, _flags: u32) -> u64 {
    if !current().is_null() {
        return fail(error::ALREADY_FIBER) as u64;
    }
    // The rest is recorded when switching to another.
    let fiber = Box::into_raw(Box::new(Fiber {
        data,
        rsp: 0,
        exception_list: 0,
        stack_base: 0,
        stack_limit: 0,
        fls: 0,
        stack: 0,
        start: None,
    })) as u64;
    // SAFETY: it is the environment block of this thread.
    unsafe { *field(Teb::FIBER) = fiber };
    fiber
}

#[unsafe(no_mangle)]
pub extern "system" fn ConvertThreadToFiber(data: u64) -> u64 {
    ConvertThreadToFiberEx(data, 0)
}

/// The thread continues on whatever stack it is on and with its local memory.
#[unsafe(no_mangle)]
pub extern "system" fn ConvertFiberToThread() -> Bool {
    let fiber = current();
    if fiber.is_null() {
        return fail(error::ALREADY_THREAD);
    }
    // SAFETY: it is the running fiber, which can no longer be returned to.
    unsafe {
        *field(Teb::FIBER) = Teb::NO_FIBER;
        drop(Box::from_raw(fiber));
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsThreadAFiber() -> Bool {
    !current().is_null() as Bool
}
