//! The exceptions of the drivers. They touch the memory of the programs inside a `__try`, and that
//! is how they learn that it was not valid. Whoever does not handle one stops the system, as in
//! Windows.

use super::image;
use crate::arch::cpu::{self, FpuState};
use crate::arch::gdt;
use crate::arch::interrupts::TrapFrame;
use crate::memory::user::{HIGHEST, Touch};
use crate::scheduler;
use comun::nt::{Context, Dispatcher, ExceptionRecord, Status};
use comun::unwind::{
    CONTINUE_EXECUTION, EXCEPTION_HANDLER, Handler, TERMINATION_HANDLER, c_handler, virtual_unwind,
};
use core::arch::naked_asm;

const UNWIND: Status = Status(0xC000_0027);

/// What a `Context` takes up in the frames of below, with the 48 bytes of the arguments. After the
/// return address the stack is aligned.
const ROOM: usize = 0x508;
const _: () = assert!(size_of::<Context>() + 0x30 <= ROOM);

/// Saves the registers of whoever calls it.
#[unsafe(naked)]
pub unsafe extern "win64" fn capture(context: *mut Context) {
    naked_asm!(
        "mov [rcx + 0x78], rax",
        "mov [rcx + 0x80], rcx",
        "mov [rcx + 0x88], rdx",
        "mov [rcx + 0x90], rbx",
        "lea rax, [rsp + 8]",
        "mov [rcx + 0x98], rax",
        "mov [rcx + 0xA0], rbp",
        "mov [rcx + 0xA8], rsi",
        "mov [rcx + 0xB0], rdi",
        "mov [rcx + 0xB8], r8",
        "mov [rcx + 0xC0], r9",
        "mov [rcx + 0xC8], r10",
        "mov [rcx + 0xD0], r11",
        "mov [rcx + 0xD8], r12",
        "mov [rcx + 0xE0], r13",
        "mov [rcx + 0xE8], r14",
        "mov [rcx + 0xF0], r15",
        "mov rax, [rsp]",
        "mov [rcx + 0xF8], rax",
        "fxsave64 [rcx + 0x100]",
        "stmxcsr [rcx + 0x34]",
        "pushfq",
        "pop rax",
        "mov [rcx + 0x44], eax",
        "mov dword ptr [rcx + 0x30], 0x10000F",
        "mov word ptr [rcx + 0x38], cs",
        "mov word ptr [rcx + 0x42], ss",
        "mov rax, [rcx + 0x78]",
        "ret",
    )
}

/// Continues with those registers.
#[unsafe(naked)]
unsafe extern "win64" fn restore(context: *const Context) -> ! {
    naked_asm!(
        "fxrstor64 [rcx + 0x100]",
        "movzx eax, word ptr [rcx + 0x42]",
        "push rax",
        "push qword ptr [rcx + 0x98]",
        "mov eax, [rcx + 0x44]",
        "push rax",
        "movzx eax, word ptr [rcx + 0x38]",
        "push rax",
        "push qword ptr [rcx + 0xF8]",
        "mov rax, [rcx + 0x78]",
        "mov rdx, [rcx + 0x88]",
        "mov rbx, [rcx + 0x90]",
        "mov rbp, [rcx + 0xA0]",
        "mov rsi, [rcx + 0xA8]",
        "mov rdi, [rcx + 0xB0]",
        "mov r8, [rcx + 0xB8]",
        "mov r9, [rcx + 0xC0]",
        "mov r10, [rcx + 0xC8]",
        "mov r11, [rcx + 0xD0]",
        "mov r12, [rcx + 0xD8]",
        "mov r13, [rcx + 0xE0]",
        "mov r14, [rcx + 0xE8]",
        "mov r15, [rcx + 0xF0]",
        "mov rcx, [rcx + 0x80]",
        "iretq",
    )
}

/// `ExRaiseStatus`. The search starts in the driver that calls it.
#[unsafe(naked)]
pub unsafe extern "win64" fn raise_status(status: Status) -> ! {
    naked_asm!(
        "sub rsp, {room}",
        "mov [rsp + {room} + 8], rcx",
        "lea rcx, [rsp + 0x30]",
        "call {capture}",
        "mov rax, [rsp + {room}]",
        "mov [rsp + 0x30 + 0xF8], rax",
        "lea rax, [rsp + {room} + 8]",
        "mov [rsp + 0x30 + 0x98], rax",
        "mov rcx, [rsp + {room} + 8]",
        "lea rdx, [rsp + 0x30]",
        "call {raise}",
        "int3",
        room = const ROOM,
        capture = sym capture,
        raise = sym raise_captured,
    )
}

unsafe extern "win64" fn raise_captured(status: Status, context: *mut Context) -> ! {
    // SAFETY: it is what `raise_status` has just saved.
    let context = unsafe { &mut *context };
    let mut record = ExceptionRecord {
        code: status.0,
        flags: ExceptionRecord::NONCONTINUABLE,
        address: context.rip,
        ..ExceptionRecord::default()
    };
    raise(&mut record, context);
    super::blame(context.rip);
    panic!(
        "excepción {:#x} de un controlador que nadie trata (KMODE_EXCEPTION_NOT_HANDLED)",
        status.0
    );
}

/// `RtlUnwindEx`.
#[unsafe(naked)]
pub unsafe extern "win64" fn unwind(
    target_frame: u64,
    target_ip: u64,
    record: *mut ExceptionRecord,
    value: u64,
    workspace: *mut Context,
    history: u64,
) -> ! {
    naked_asm!(
        "sub rsp, {room}",
        "mov [rsp + {room} + 8], rcx",
        "mov [rsp + {room} + 16], rdx",
        "mov [rsp + {room} + 24], r8",
        "mov [rsp + {room} + 32], r9",
        "lea rcx, [rsp + 0x30]",
        "call {capture}",
        "mov rax, [rsp + {room}]",
        "mov [rsp + 0x30 + 0xF8], rax",
        "lea rax, [rsp + {room} + 8]",
        "mov [rsp + 0x30 + 0x98], rax",
        "mov rcx, [rsp + {room} + 8]",
        "mov rdx, [rsp + {room} + 16]",
        "mov r8, [rsp + {room} + 24]",
        "mov r9, [rsp + {room} + 32]",
        "lea rax, [rsp + 0x30]",
        "mov [rsp + 0x20], rax",
        "call {go}",
        "int3",
        room = const ROOM,
        capture = sym capture,
        go = sym unwind_captured,
    )
}

/// Whether there can be a frame there.
fn stack_contains(address: u64) -> bool {
    scheduler::current_stack().is_none_or(|(bottom, top)| (bottom..top).contains(&address))
}

/// One step of the stack walk: the handler of the function `context` is in, which is left as it was
/// in its caller. `None` if that is no longer the code of a driver.
fn step(context: &mut Context, handler_type: u8) -> Option<(Dispatcher, u64)> {
    let pc = context.rip;
    let mut found = Dispatcher {
        control_pc: pc,
        image_base: 0,
        function: core::ptr::null(),
        establisher_frame: 0,
        target_ip: 0,
        context: core::ptr::null_mut(),
        handler: 0,
        handler_data: 0,
        history: 0,
        scope_index: 0,
        fill: 0,
    };
    if !stack_contains(context.registers[Context::RSP]) {
        return None;
    }
    let function = match image::function_at(pc) {
        Some((base, function)) => {
            found.image_base = base;
            function
        }
        None if super::leaf::contains(pc) => core::ptr::null(),
        None => return None,
    };
    if function.is_null() {
        // A function without a table: it does not touch the stack or save registers.
        let rsp = &mut context.registers[Context::RSP];
        // SAFETY: it is in the stack.
        context.rip = unsafe { *(*rsp as *const u64) };
        *rsp += 8;
        return Some((found, 0));
    }
    let (mut data, mut frame) = (0, 0);
    // SAFETY: it is the function of that image where that point is. If the stack is damaged, it fails
    // as in Windows.
    found.handler = unsafe {
        virtual_unwind(
            handler_type as u32,
            found.image_base,
            pc,
            function,
            context,
            &mut data,
            &mut frame,
        )
    };
    (found.function, found.handler_data) = (function, data);
    found.establisher_frame = frame;
    Some((found, frame))
}

/// Looks for whoever handles it, and continues there. It only returns if there is nobody.
fn raise(record: &mut ExceptionRecord, context: &mut Context) {
    let mut walk = *context;
    while let Some((mut found, frame)) = step(&mut walk, EXCEPTION_HANDLER) {
        if found.handler == 0 {
            continue;
        }
        found.context = &mut walk;
        // SAFETY: it is the handler declared by the function, which has this form.
        let answer = unsafe {
            let handler: Handler = core::mem::transmute(found.handler);
            handler(record, frame, context, &mut found)
        };
        if answer == CONTINUE_EXECUTION && record.flags & ExceptionRecord::NONCONTINUABLE == 0 {
            // SAFETY: they are the registers it had, with what the driver has changed.
            unsafe { restore(context) };
        }
    }
}

/// Lets each function clean up its own, up to `target_frame`, and continues at `target_ip` with
/// `value` as the result.
unsafe extern "win64" fn unwind_captured(
    target_frame: u64,
    target_ip: u64,
    record: *mut ExceptionRecord,
    value: u64,
    start: *mut Context,
) -> ! {
    // SAFETY: it is what `unwind` has just saved.
    let current = unsafe { &mut *start };
    let mut own = ExceptionRecord {
        code: UNWIND.0,
        address: current.rip,
        ..ExceptionRecord::default()
    };
    // SAFETY: the one of whoever calls it is valid.
    let record = unsafe { record.as_mut() }.unwrap_or(&mut own);
    record.flags |= ExceptionRecord::UNWINDING;
    loop {
        let mut next = *current;
        let Some((mut found, frame)) = step(&mut next, TERMINATION_HANDLER) else {
            super::blame(target_ip);
            panic!("un controlador deshace la pila hasta donde no hay nada");
        };
        let at_target = frame != 0 && frame == target_frame;
        if found.handler != 0 {
            if at_target {
                record.flags |= ExceptionRecord::TARGET_UNWIND;
            }
            found.target_ip = target_ip;
            current.registers[0] = value;
            found.context = current;
            // SAFETY: it is the handler declared by the function.
            unsafe {
                let handler: Handler = core::mem::transmute(found.handler);
                handler(record, frame, current, &mut found);
            }
            record.flags &= !ExceptionRecord::TARGET_UNWIND;
        }
        if at_target {
            break;
        }
        *current = next;
    }
    current.registers[0] = value;
    current.rip = target_ip;
    // SAFETY: they are the registers of that function when it called the one that failed.
    unsafe { restore(current) }
}

pub unsafe extern "win64" fn c_specific_handler(
    record: *mut ExceptionRecord,
    frame: u64,
    context: *mut Context,
    dispatcher: *mut Dispatcher,
) -> i32 {
    // SAFETY: whoever calls it is `raise` or `unwind_captured`, through the driver.
    unsafe {
        // What has to be undone starts where the exception was, and not here: the functions of the
        // kernel have no tables.
        (*dispatcher).context = context;
        c_handler(record, frame, context, &mut *dispatcher, unwind_from)
    }
}

unsafe extern "win64" fn unwind_from(
    target_frame: u64,
    target_ip: u64,
    record: *mut ExceptionRecord,
    value: u64,
    start: *mut Context,
    _history: u64,
) -> ! {
    // SAFETY: the arguments are those of `c_handler`.
    unsafe { unwind_captured(target_frame, target_ip, record, value, start) }
}

/// Handles a fault of the processor in the code of a driver, or in a function that touches the
/// memory of a program for it. Returns whether what failed can be done again.
pub fn fault(vector: u8, address: u64, frame: &mut TrapFrame) -> bool {
    const WRITING: u64 = 2;
    const EXECUTING: u64 = 16;
    const INTERRUPTS: u64 = 1 << 9;
    const DIRECTION: u64 = 1 << 10;
    // The vectors.
    const DIVISION: u8 = 0;
    const INSTRUCTION: u8 = 6;
    const PROTECTION: u8 = 13;
    const PAGE: u8 = 14;
    let is_leaf = super::leaf::contains(frame.rip);
    // What fails in the memory of the kernel is not an exception: the driver is wrong.
    let is_exception = match vector {
        PAGE => address < HIGHEST,
        DIVISION | INSTRUCTION | PROTECTION => true,
        _ => false,
    };
    if !is_exception || !is_leaf && image::function_at(frame.rip).is_none() {
        return false;
    }
    let mut record = ExceptionRecord {
        address: frame.rip,
        ..ExceptionRecord::default()
    };
    let is_low = frame.rflags & INTERRUPTS != 0 && cpu::irql() < cpu::DISPATCH_LEVEL;
    if frame.rflags & INTERRUPTS != 0 {
        // SAFETY: they were enabled, so no lock is held.
        unsafe { cpu::enable_interrupts() };
    }
    match vector {
        PAGE => {
            let action = match frame.error {
                error if error & EXECUTING != 0 => 8,
                error if error & WRITING != 0 => 1,
                _ => 0,
            };
            let mut code = Status::ACCESS_VIOLATION;
            if is_low && let Some(thread) = scheduler::current_thread() {
                const FROM_USER: u64 = 4;
                // It is let go of before the device puts its page, which needs it.
                let touched = {
                    let mut space = thread.process.space.lock();
                    space.touch(address, frame.error | FROM_USER)
                };
                match touched {
                    Touch::Done => return true,
                    Touch::Device(device) => match device.touch(address, action == 1) {
                        Ok(true) => return true,
                        Ok(false) => {}
                        Err(error) => {
                            code = Status::IN_PAGE_ERROR;
                            record.parameters[2] = error.0 as u64;
                        }
                    },
                    Touch::Failed(error) => {
                        code = Status::IN_PAGE_ERROR;
                        record.parameters[2] = error.0 as u64;
                    }
                    Touch::Overflow | Touch::NotMine => {}
                }
            }
            record.code = code.0;
            record.parameter_count = 2 + (code == Status::IN_PAGE_ERROR) as u32;
            (record.parameters[0], record.parameters[1]) = (action, address);
        }
        PROTECTION => {
            record.code = Status::ACCESS_VIOLATION.0;
            record.parameter_count = 2;
            record.parameters[1] = u64::MAX;
        }
        DIVISION => record.code = Status::INTEGER_DIVIDE_BY_ZERO.0,
        _ => record.code = Status::ILLEGAL_INSTRUCTION.0,
    }
    let mut context = crate::exception::context(frame, &FpuState::current(), [0; 6]);
    (context.cs, context.ss) = (gdt::KERNEL_CODE, gdt::KERNEL_DATA);
    if is_leaf {
        super::leaf::repair(&mut context);
        context.rflags &= !DIRECTION as u32;
    }
    raise(&mut record, &mut context);
    false
}
