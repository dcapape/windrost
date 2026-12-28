//! Exception dispatch: first the vectored handlers, then those of each function on the stack and,
//! if nobody handles it, the program's final filter.

use crate::sync::Lock;
use crate::syscalls::{NtContinue, NtRaiseException};
use crate::teb;
use crate::unwind::{
    EXCEPTION_HANDLER, RtlLookupFunctionEntry, RtlVirtualUnwind, TERMINATION_HANDLER,
};
use alloc::vec::Vec;
use comun::nt::{Context, Dispatcher, ExceptionFrame, ExceptionRecord, Status};
use core::arch::{global_asm, naked_asm};
use core::sync::atomic::{AtomicU64, Ordering};

const NONCONTINUABLE: u32 = ExceptionRecord::NONCONTINUABLE;
const UNWINDING: u32 = ExceptionRecord::UNWINDING;
const EXIT_UNWIND: u32 = ExceptionRecord::EXIT_UNWIND;
const TARGET_UNWIND: u32 = ExceptionRecord::TARGET_UNWIND;

const UNWIND: Status = Status(0xC000_0027);
const LONG_JUMP: Status = Status(0x8000_0026);
const UNWIND_CONSOLIDATE: Status = Status(0x8000_0029);

/// Answer of a function handler.
const CONTINUE_EXECUTION: i32 = 0;
// Answers of a filter and of a vectored handler.
const FILTER_CONTINUE_EXECUTION: i32 = -1;
const FILTER_EXECUTE_HANDLER: i32 = 1;

type Handler =
    unsafe extern "system" fn(*mut ExceptionRecord, u64, *mut Context, *mut Dispatcher) -> i32;

#[repr(C)]
pub struct ExceptionPointers {
    record: *mut ExceptionRecord,
    context: *mut Context,
}

type Filter = unsafe extern "system" fn(*const ExceptionPointers) -> i32;

struct Vectored {
    id: u64,
    filter: Filter,
}

static VECTORED: Lock<Vec<Vectored>> = Lock::new(Vec::new());
static UNHANDLED: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn RtlAddVectoredExceptionHandler(first: u32, filter: Filter) -> u64 {
    add(&VECTORED, first, filter)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlRemoveVectoredExceptionHandler(id: u64) -> u32 {
    remove(&VECTORED, id)
}

fn add(list: &Lock<Vec<Vectored>>, first: u32, filter: Filter) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed) * 16;
    let mut handlers = list.lock();
    let at = if first != 0 { 0 } else { handlers.len() };
    handlers.insert(at, Vectored { id, filter });
    id
}

fn remove(list: &Lock<Vec<Vectored>>, id: u64) -> u32 {
    let mut handlers = list.lock();
    let before = handlers.len();
    handlers.retain(|handler| handler.id != id);
    (handlers.len() < before) as u32
}

/// Returns the previous filter.
#[unsafe(no_mangle)]
pub extern "system" fn RtlSetUnhandledExceptionFilter(filter: u64) -> u64 {
    UNHANDLED.swap(filter, Ordering::Relaxed)
}

/// Those that are told when someone decides that the program continues.
static CONTINUE: Lock<Vec<Vectored>> = Lock::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "system" fn RtlAddVectoredContinueHandler(first: u32, filter: Filter) -> u64 {
    add(&CONTINUE, first, filter)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlRemoveVectoredContinueHandler(id: u64) -> u32 {
    remove(&CONTINUE, id)
}

fn vectored(list: &Lock<Vec<Vectored>>, pointers: &ExceptionPointers) -> bool {
    let filters: Vec<Filter> = list.lock().iter().map(|h| h.filter).collect();
    filters
        .into_iter()
        .any(|filter| unsafe { filter(pointers) } == FILTER_CONTINUE_EXECUTION)
}

fn stack_contains(address: u64) -> bool {
    // SAFETY: the environment block is always valid.
    let teb = unsafe { &*teb() };
    (teb.stack_limit..teb.stack_base).contains(&address)
}

/// One step of the stack walk: the handler of the function `context` is in, which is left as it was
/// in its caller.
struct Step {
    dispatcher: Dispatcher,
    frame: u64,
}

unsafe fn step(context: &mut Context, handler_type: u8) -> Option<Step> {
    let pc = context.rip;
    let mut base = 0;
    unsafe {
        let function = RtlLookupFunctionEntry(pc, &mut base, 0);
        if function.is_null() {
            // Function without a table: it does not touch the stack or save registers.
            let rsp = &mut context.registers[Context::RSP];
            if !stack_contains(*rsp) {
                return None;
            }
            context.rip = *(*rsp as *const u64);
            *rsp += 8;
            return Some(Step {
                dispatcher: core::mem::zeroed(),
                frame: 0,
            });
        }
        let (mut data, mut frame) = (0, 0);
        let handler = RtlVirtualUnwind(
            handler_type as u32,
            base,
            pc,
            function,
            context,
            &mut data,
            &mut frame,
            0,
        );
        Some(Step {
            dispatcher: Dispatcher {
                control_pc: pc,
                image_base: base,
                function,
                establisher_frame: frame,
                target_ip: 0,
                context: core::ptr::null_mut(),
                handler,
                handler_data: data,
                history: 0,
                scope_index: 0,
                fill: 0,
            },
            frame,
        })
    }
}

/// Looks for someone to handle an exception. It only returns if nobody wants it; `true` means that
/// execution must continue where `context` says.
unsafe fn dispatch(record: *mut ExceptionRecord, context: *mut Context) -> bool {
    let pointers = ExceptionPointers { record, context };
    let goes_on = vectored(&VECTORED, &pointers) || unsafe { search(&pointers) };
    if goes_on {
        vectored(&CONTINUE, &pointers);
    }
    goes_on
}

/// The same, only in the functions on the stack and in the final filter.
unsafe fn search(pointers: &ExceptionPointers) -> bool {
    let ExceptionPointers { record, context } = *pointers;
    let mut walk = unsafe { *context };
    while walk.rip != 0 && stack_contains(walk.registers[Context::RSP]) {
        let Some(mut found) = (unsafe { step(&mut walk, EXCEPTION_HANDLER) }) else {
            break;
        };
        if found.dispatcher.handler == 0 {
            continue;
        }
        found.dispatcher.context = &mut walk;
        // SAFETY: it is the handler declared by the function, which has this form.
        let answer = unsafe {
            let handler: Handler = core::mem::transmute(found.dispatcher.handler);
            handler(record, found.frame, context, &mut found.dispatcher)
        };
        if answer == CONTINUE_EXECUTION {
            return unsafe { (*record).flags } & NONCONTINUABLE == 0;
        }
    }

    let filter = UNHANDLED.load(Ordering::Relaxed);
    if filter == 0 {
        return false;
    }
    // SAFETY: the program registered it with this form.
    let filter: Filter = unsafe { core::mem::transmute(filter) };
    match unsafe { filter(pointers) } {
        FILTER_CONTINUE_EXECUTION => true,
        FILTER_EXECUTE_HANDLER => unsafe { crate::thread::RtlExitUserProcess((*record).code) },
        _ => false,
    }
}

/// Moves `context` to the caller of its function. `false` if nobody is left.
pub unsafe fn unwind_one(context: &mut Context) -> bool {
    const NO_HANDLER: u8 = 0;
    let is_inside = context.rip != 0 && stack_contains(context.registers[Context::RSP]);
    is_inside && unsafe { step(context, NO_HANDLER) }.is_some() && context.rip != 0
}

unsafe extern "system" fn dispatch_and_continue(
    record: *mut ExceptionRecord,
    context: *mut Context,
) -> ! {
    unsafe {
        if dispatch(record, context) {
            NtContinue(context, 0);
        }
        NtRaiseException(record, context, 0);
    }
    unreachable!()
}

// The kernel enters here. The stack has, in this order, 32 bytes of the calling convention, the
// `CONTEXT`, the `EXCEPTION_RECORD` and a frame like that of an interrupt. The `.seh` directives
// describe it so that unwinding can cross it. `consolidate` uses the same layout.
macro_rules! context_frame {
    ($name:literal, $body:literal) => {
        concat!(
            ".globl ",
            $name,
            "\n",
            ".def ",
            $name,
            "; .scl 2; .type 32; .endef\n",
            ".seh_proc ",
            $name,
            "\n",
            $name,
            ":\n",
            ".seh_pushframe\n",
            ".seh_stackalloc 0x590\n",
            ".seh_savereg rbx, 0xB0\n",
            ".seh_savereg rbp, 0xC0\n",
            ".seh_savereg rsi, 0xC8\n",
            ".seh_savereg rdi, 0xD0\n",
            ".seh_savereg r12, 0xF8\n",
            ".seh_savereg r13, 0x100\n",
            ".seh_savereg r14, 0x108\n",
            ".seh_savereg r15, 0x110\n",
            ".seh_savexmm xmm6, 0x220\n",
            ".seh_savexmm xmm7, 0x230\n",
            ".seh_savexmm xmm8, 0x240\n",
            ".seh_savexmm xmm9, 0x250\n",
            ".seh_savexmm xmm10, 0x260\n",
            ".seh_savexmm xmm11, 0x270\n",
            ".seh_savexmm xmm12, 0x280\n",
            ".seh_savexmm xmm13, 0x290\n",
            ".seh_savexmm xmm14, 0x2A0\n",
            ".seh_savexmm xmm15, 0x2B0\n",
            ".seh_endprologue\n",
            $body,
            "\n",
            "int3\n",
            ".seh_endproc\n",
        )
    };
}

global_asm!(
    ".text",
    context_frame!(
        "KiUserExceptionDispatcher",
        "nop\nlea rcx, [rsp + 0x4F0]\nlea rdx, [rsp + 0x20]\ncall {dispatch}"
    ),
    // Calls the consolidation function and continues where it says.
    context_frame!(
        "consolidate_frames",
        "nop\nlea rcx, [rsp + 0x4F0]\ncall qword ptr [rcx + 0x20]\nmov [rsp + 0x118], rax\nlea rcx, [rsp + 0x20]\nxor edx, edx\ncall NtContinue"
    ),
    // rcx: frame prepared with that layout.
    ".globl enter_consolidation",
    "enter_consolidation:",
    "mov rsp, rcx",
    "jmp consolidate_frames",
    dispatch = sym dispatch_and_continue,
);

unsafe extern "C" {
    fn enter_consolidation(frame: *mut ExceptionFrame) -> !;
}

// Forces the linker to export the entry point, which is in assembly.
global_asm!(
    ".section .drectve,\"yn\"",
    ".ascii \" -export:KiUserExceptionDispatcher\"",
    ".text"
);

/// Saves the caller's registers.
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCaptureContext(context: *mut Context) {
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
        "mov word ptr [rcx + 0x38], 0x33",
        "mov word ptr [rcx + 0x42], 0x2B",
        "mov rax, [rcx + 0x78]",
        "ret",
    )
}

// The next two functions save their caller's registers and move on to their Rust version, with the
// `CONTEXT` in their own frame: that way the stack walk starts outside `ntdll`.
global_asm!(
    ".text",
    ".globl RtlRaiseException",
    ".def RtlRaiseException; .scl 2; .type 32; .endef",
    ".seh_proc RtlRaiseException",
    "RtlRaiseException:",
    "sub rsp, 0x508",
    ".seh_stackalloc 0x508",
    ".seh_endprologue",
    "mov [rsp + 0x510], rcx",
    "lea rcx, [rsp + 0x30]",
    "call RtlCaptureContext",
    "mov rax, [rsp + 0x508]",
    "mov [rsp + 0x30 + 0xF8], rax",
    "lea rax, [rsp + 0x510]",
    "mov [rsp + 0x30 + 0x98], rax",
    "mov rcx, [rsp + 0x510]",
    "lea rdx, [rsp + 0x30]",
    "call {raise}",
    "int3",
    ".seh_endproc",
    ".globl RtlUnwindEx",
    ".def RtlUnwindEx; .scl 2; .type 32; .endef",
    ".seh_proc RtlUnwindEx",
    "RtlUnwindEx:",
    "sub rsp, 0x508",
    ".seh_stackalloc 0x508",
    ".seh_endprologue",
    "mov [rsp + 0x510], rcx",
    "mov [rsp + 0x518], rdx",
    "mov [rsp + 0x520], r8",
    "mov [rsp + 0x528], r9",
    "lea rcx, [rsp + 0x30]",
    "call RtlCaptureContext",
    "mov rax, [rsp + 0x508]",
    "mov [rsp + 0x30 + 0xF8], rax",
    "lea rax, [rsp + 0x510]",
    "mov [rsp + 0x30 + 0x98], rax",
    "mov rcx, [rsp + 0x510]",
    "mov rdx, [rsp + 0x518]",
    "mov r8, [rsp + 0x520]",
    "mov r9, [rsp + 0x528]",
    "mov rax, [rsp + 0x530]",
    "mov [rsp + 0x20], rax",
    "lea rax, [rsp + 0x30]",
    "mov [rsp + 0x28], rax",
    "call {unwind}",
    "int3",
    ".seh_endproc",
    ".section .drectve,\"yn\"",
    ".ascii \" -export:RtlRaiseException -export:RtlUnwindEx\"",
    ".text",
    raise = sym raise,
    unwind = sym unwind,
);

unsafe extern "system" {
    fn RtlRaiseException(record: *mut ExceptionRecord) -> !;
    fn RtlUnwindEx(
        target_frame: u64,
        target_ip: u64,
        record: *mut ExceptionRecord,
        value: u64,
        context: *mut Context,
        history: u64,
    ) -> !;
}

unsafe extern "system" fn raise(record: *mut ExceptionRecord, context: *mut Context) -> ! {
    unsafe {
        (*record).address = (*context).rip;
        dispatch_and_continue(record, context)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRaiseStatus(status: Status) -> ! {
    let mut record = ExceptionRecord {
        code: status.0,
        flags: NONCONTINUABLE,
        ..ExceptionRecord::default()
    };
    unsafe { RtlRaiseException(&mut record) }
}

/// Unwinds the stack up to `target_frame`, letting each function clean up its own, and continues at
/// `target_ip` with `value` as the result.
unsafe extern "system" fn unwind(
    target_frame: u64,
    target_ip: u64,
    record: *mut ExceptionRecord,
    value: u64,
    workspace: *mut Context,
    start: *mut Context,
) -> ! {
    let mut own_record = ExceptionRecord {
        code: UNWIND.0,
        address: unsafe { (*start).rip },
        ..ExceptionRecord::default()
    };
    let record = if record.is_null() {
        &mut own_record
    } else {
        unsafe { &mut *record }
    };
    record.flags |= UNWINDING;
    if target_frame == 0 {
        record.flags |= EXIT_UNWIND;
    }
    // Handlers can change the registers execution will continue with.
    let current = if workspace.is_null() {
        start
    } else {
        unsafe { *workspace = *start };
        workspace
    };
    let current = unsafe { &mut *current };

    loop {
        let mut next = *current;
        if !stack_contains(next.registers[Context::RSP]) || next.rip == 0 {
            // The target was not found.
            if target_frame == 0 {
                unsafe { NtContinue(current, 0) };
            }
            unsafe { NtRaiseException(record, current, 0) };
        }
        let Some(mut found) = (unsafe { step(&mut next, TERMINATION_HANDLER) }) else {
            unsafe { NtRaiseException(record, current, 0) };
            unreachable!();
        };
        let at_target = found.frame != 0 && found.frame == target_frame;
        if found.dispatcher.handler != 0 {
            if at_target {
                record.flags |= TARGET_UNWIND;
            }
            found.dispatcher.target_ip = target_ip;
            current.registers[0] = value;
            found.dispatcher.context = current;
            // SAFETY: it is the handler declared by the function.
            unsafe {
                let handler: Handler = core::mem::transmute(found.dispatcher.handler);
                handler(record, found.frame, current, &mut found.dispatcher);
            }
            record.flags &= !TARGET_UNWIND;
        }
        if at_target {
            break;
        }
        *current = next;
    }

    current.registers[0] = value;
    if Status(record.code) != UNWIND_CONSOLIDATE {
        current.rip = target_ip;
    }
    unsafe { RtlRestoreContext(current, record) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnwind(
    target_frame: u64,
    target_ip: u64,
    record: *mut ExceptionRecord,
    value: u64,
) {
    let mut context = core::mem::MaybeUninit::uninit();
    unsafe {
        RtlUnwindEx(
            target_frame,
            target_ip,
            record,
            value,
            context.as_mut_ptr(),
            0,
        )
    }
}

/// `_JUMP_BUFFER`, the `jmp_buf` of the C library.
#[repr(C)]
struct JumpBuffer {
    frame: u64,
    rbx: u64,
    rsp: u64,
    rbp: u64,
    rsi: u64,
    rdi: u64,
    high: [u64; 4],
    rip: u64,
    mxcsr: u32,
    fpcsr: u16,
    spare: u16,
    vector: [[u8; 16]; 10],
}

/// Continues with other registers. If it gets the exception of a `longjmp` or that of a C++
/// `catch`, it first applies what it carries.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRestoreContext(
    context: *mut Context,
    record: *mut ExceptionRecord,
) -> ! {
    unsafe {
        let code = if record.is_null() {
            Status::SUCCESS
        } else {
            Status((*record).code)
        };
        if code == LONG_JUMP && (*record).parameter_count >= 1 {
            let buffer = &*((*record).parameters[0] as *const JumpBuffer);
            let context = &mut *context;
            for (register, value) in [
                (3, buffer.rbx),
                (4, buffer.rsp),
                (5, buffer.rbp),
                (6, buffer.rsi),
                (7, buffer.rdi),
            ] {
                context.registers[register] = value;
            }
            context.registers[12..].copy_from_slice(&buffer.high);
            context.rip = buffer.rip;
            context.mxcsr = buffer.mxcsr;
            context.float[256..416].copy_from_slice(buffer.vector.as_flattened());
        }
        if code == UNWIND_CONSOLIDATE && (*record).parameter_count >= 1 {
            let mut frame = ExceptionFrame::new(*context, *record);
            enter_consolidation(&mut frame);
        }
        NtContinue(context, 0);
    }
    unreachable!()
}

/// Table of the `__try` blocks of a function.
#[repr(C)]
struct Scope {
    begin: u32,
    end: u32,
    handler: u32,
    target: u32,
}

/// Handler of C functions with `__try`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __C_specific_handler(
    record: *mut ExceptionRecord,
    frame: u64,
    context: *mut Context,
    dispatcher: *mut Dispatcher,
) -> i32 {
    const CONTINUE_SEARCH: i32 = 1;
    const ALWAYS: u32 = 1;
    let dispatcher = unsafe { &mut *dispatcher };
    let base = dispatcher.image_base;
    let pc = (dispatcher.control_pc - base) as u32;
    let count = unsafe { *(dispatcher.handler_data as *const u32) };
    let scopes = (dispatcher.handler_data + 4) as *const Scope;
    let flags = unsafe { (*record).flags };
    for index in dispatcher.scope_index..count {
        let scope = unsafe { &*scopes.add(index as usize) };
        if !(scope.begin..scope.end).contains(&pc) {
            continue;
        }
        if flags & (UNWINDING | EXIT_UNWIND) == 0 {
            if scope.target == 0 {
                continue; // it is a `__finally`
            }
            let answer = if scope.handler == ALWAYS {
                FILTER_EXECUTE_HANDLER
            } else {
                let pointers = ExceptionPointers { record, context };
                // SAFETY: it is the expression of an `__except`, which has this form.
                unsafe {
                    let filter: unsafe extern "system" fn(*const ExceptionPointers, u64) -> i32 =
                        core::mem::transmute(base + scope.handler as u64);
                    filter(&pointers, frame)
                }
            };
            if answer < 0 {
                return CONTINUE_EXECUTION;
            }
            if answer > 0 {
                unsafe {
                    RtlUnwindEx(
                        frame,
                        base + scope.target as u64,
                        record,
                        (*record).code as u64,
                        dispatcher.context,
                        0,
                    )
                };
            }
        } else if scope.target == 0 {
            // If repeating it passes through here again, it continues with the next one.
            dispatcher.scope_index = index + 1;
            // SAFETY: it is a `__finally` block, which has this form.
            unsafe {
                let finally: unsafe extern "system" fn(u8, u64) =
                    core::mem::transmute(base + scope.handler as u64);
                finally(1, frame);
            }
        } else if flags & TARGET_UNWIND != 0 {
            // The target is inside this block: the outer ones are not touched.
            let target = (dispatcher.target_ip - base) as u32;
            if scope.target == target || (scope.begin..scope.end).contains(&target) {
                break;
            }
        }
    }
    CONTINUE_SEARCH
}
