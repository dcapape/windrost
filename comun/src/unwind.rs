//! x64 stack unwinding, with the `.pdata` and `.xdata` tables described in Microsoft's
//! documentation ("x64 exception handling"). `ntdll` uses it for the programs and the kernel for the
//! drivers.

use crate::nt::{Context, Dispatcher, ExceptionRecord, RuntimeFunction};

pub const EXCEPTION_HANDLER: u8 = 1;
pub const TERMINATION_HANDLER: u8 = 2;
const CHAINED: u8 = 4;

/// The function that has that offset, or null.
///
/// # Safety
/// It must be the table of an image, sorted, with that number of entries.
pub unsafe fn search(
    functions: *const RuntimeFunction,
    count: usize,
    offset: u32,
) -> *const RuntimeFunction {
    // SAFETY: the caller guarantees it.
    let functions = unsafe { core::slice::from_raw_parts(functions, count) };
    let next = functions.partition_point(|function| function.begin <= offset);
    match next.checked_sub(1).map(|index| &functions[index]) {
        Some(function) if offset < function.end => function,
        _ => core::ptr::null(),
    }
}

unsafe fn load<T: Copy>(address: u64) -> T {
    unsafe { (address as *const T).read_unaligned() }
}

fn pop(context: &mut Context) -> u64 {
    let rsp = &mut context.registers[Context::RSP];
    // SAFETY: it is the thread's stack; if it is damaged, it fails as on Windows.
    let value = unsafe { load(*rsp) };
    *rsp += 8;
    value
}

/// If `pc` is in the epilogue of a function, executes it. The compiler only uses these forms: `add
/// rsp` or `lea rsp`, several `pop` and a `ret` or a jump.
unsafe fn run_epilogue(
    pc: u64,
    function: (u64, u64),
    frame_register: usize,
    context: &mut Context,
) -> bool {
    let mut at = pc;
    let mut trial = context.registers;
    let byte = |address: u64| -> u8 { unsafe { load(address) } };
    let rsp = Context::RSP;

    // It can only go at the beginning, and only once.
    match [byte(at), byte(at + 1), byte(at + 2)] {
        [0x48, 0x83, 0xC4] => {
            trial[rsp] = trial[rsp].wrapping_add_signed(byte(at + 3) as i8 as i64);
            at += 4;
        }
        [0x48, 0x81, 0xC4] => {
            let amount: i32 = unsafe { load(at + 3) };
            trial[rsp] = trial[rsp].wrapping_add_signed(amount as i64);
            at += 7;
        }
        [prefix @ (0x48 | 0x49), 0x8D, modrm] if frame_register != 0 => {
            // lea rsp, [registro + desplazamiento]
            let register = (modrm & 7) as usize | ((prefix & 1) as usize) << 3;
            if modrm >> 3 & 7 != 4 || register != frame_register || modrm & 7 == 4 {
                return false;
            }
            let (amount, length): (i64, u64) = match modrm >> 6 {
                0 => (0, 3),
                1 => (byte(at + 3) as i8 as i64, 4),
                2 => (unsafe { load::<i32>(at + 3) } as i64, 7),
                _ => return false,
            };
            trial[rsp] = trial[register].wrapping_add_signed(amount);
            at += length;
        }
        _ => {}
    }

    loop {
        let (register, length) = match [byte(at), byte(at + 1)] {
            [op @ 0x58..=0x5F, _] => ((op & 7) as usize, 1),
            [0x41, op @ 0x58..=0x5F] => ((op & 7) as usize | 8, 2),
            _ => break,
        };
        trial[register] = unsafe { load(trial[rsp]) };
        trial[rsp] += 8;
        at += length;
    }

    let leaves = |target: u64| !(function.0..function.1).contains(&target);
    let ends = match [byte(at), byte(at + 1)] {
        [0xC3, _] | [0xF3, 0xC3] | [0xC2, _] => true,
        [0xEB, offset] => leaves((at + 2).wrapping_add_signed(offset as i8 as i64)),
        [0xE9, _] => {
            let offset: i32 = unsafe { load(at + 1) };
            leaves((at + 5).wrapping_add_signed(offset as i64))
        }
        [0xFF, 0x25] => true,
        [0x48, 0xFF] => byte(at + 2) >> 3 & 7 == 4, // jmp through register or memory
        _ => false,
    };
    if ends {
        context.registers = trial;
        context.rip = pop(context);
    }
    ends
}

/// Leaves in `context` the registers the caller of the function had. Returns the function's
/// handler, if it has one of the requested type, or zero.
///
/// # Safety
/// The function must be of that image, and `context` a point of it with its stack.
pub unsafe fn virtual_unwind(
    handler_type: u32,
    image_base: u64,
    pc: u64,
    function: *const RuntimeFunction,
    context: &mut Context,
    handler_data: &mut u64,
    establisher_frame: &mut u64,
) -> u64 {
    let mut function = unsafe { *function };
    let mut offset = Some((pc - image_base) as u32 - function.begin);
    let mut frame = None;
    loop {
        // An entry can refer to another.
        while function.unwind & 1 != 0 {
            function = unsafe { load(image_base + (function.unwind & !1) as u64) };
        }
        let info = image_base + function.unwind as u64;
        let [first, prolog_size, count, frame_info]: [u8; 4] = unsafe { load(info) };
        let (version, flags) = (first & 7, first >> 3);
        let (frame_register, frame_offset) =
            ((frame_info & 15) as usize, (frame_info >> 4) as u64 * 16);
        let codes = info + 4;
        let code = |index: u64| -> u16 { unsafe { load(codes + 2 * index) } };
        let in_prolog = offset.is_some_and(|offset| offset < prolog_size as u32);

        // Reference for the saved positions: the top of the fixed part.
        let base = if frame_register == 0 {
            context.registers[Context::RSP]
        } else {
            let established = !in_prolog
                || (0..count as u64).any(|index| {
                    let code = code(index);
                    code >> 8 & 15 == 3 && (code & 0xFF) as u32 <= offset.unwrap_or(0)
                });
            if established {
                context.registers[frame_register] - frame_offset
            } else {
                context.registers[Context::RSP]
            }
        };
        let is_first = frame.is_none();
        *establisher_frame = *frame.get_or_insert(base);

        if is_first && !in_prolog && version == 1 {
            let limits = (
                image_base + function.begin as u64,
                image_base + function.end as u64,
            );
            if unsafe { run_epilogue(pc, limits, frame_register, context) } {
                return 0;
            }
        }

        let mut machine_frame = false;
        let mut index = 0;
        while index < count as u64 {
            let current = code(index);
            let (at, operation, operand) = (current & 0xFF, current >> 8 & 15, current >> 12);
            let short = || code(index + 1) as u64;
            let long = || code(index + 1) as u64 | (code(index + 2) as u64) << 16;
            // Inside the prologue only what has already been executed is undone.
            let apply = !in_prolog || at as u32 <= offset.unwrap_or(0);
            let register = operand as usize;
            let mut used = 1;
            match operation {
                0 if apply => context.registers[register] = pop(context),
                1 => {
                    let size = match operand {
                        0 => {
                            used = 2;
                            short() * 8
                        }
                        _ => {
                            used = 3;
                            long()
                        }
                    };
                    if apply {
                        context.registers[Context::RSP] += size;
                    }
                }
                2 if apply => context.registers[Context::RSP] += operand as u64 * 8 + 8,
                3 if apply => context.registers[Context::RSP] = base,
                4 | 5 => {
                    let place = if operation == 4 { short() * 8 } else { long() };
                    used = if operation == 4 { 2 } else { 3 };
                    if apply {
                        context.registers[register] = unsafe { load(base + place) };
                    }
                }
                8 | 9 => {
                    let place = if operation == 8 { short() * 16 } else { long() };
                    used = if operation == 8 { 2 } else { 3 };
                    if apply {
                        let value: [u8; 16] = unsafe { load(base + place) };
                        // The XMM registers start at byte 160 of `fxsave`.
                        context.float[160 + 16 * register..][..16].copy_from_slice(&value);
                    }
                }
                10 if apply => {
                    // Frame of an interrupt, with or without an error code.
                    let rsp = context.registers[Context::RSP] + operand as u64 * 8;
                    context.rip = unsafe { load(rsp) };
                    context.registers[Context::RSP] = unsafe { load(rsp + 24) };
                    machine_frame = true;
                }
                _ => {}
            }
            index += used;
        }

        let after = codes + 2 * (count as u64).next_multiple_of(2);
        if flags & CHAINED != 0 {
            function = unsafe { load(after) };
            offset = None;
            continue;
        }
        if !machine_frame {
            context.rip = pop(context);
        }
        if in_prolog || flags as u32 & handler_type == 0 {
            return 0;
        }
        *handler_data = after + 4;
        return image_base + unsafe { load::<u32>(after) } as u64;
    }
}

/// Answers of a function handler.
pub const CONTINUE_EXECUTION: i32 = 0;
pub const CONTINUE_SEARCH: i32 = 1;

pub type Handler =
    unsafe extern "win64" fn(*mut ExceptionRecord, u64, *mut Context, *mut Dispatcher) -> i32;

/// `RtlUnwindEx`: up to which frame, where it continues, the exception, the result, room for the
/// registers and a history that nobody uses.
pub type Unwind =
    unsafe extern "win64" fn(u64, u64, *mut ExceptionRecord, u64, *mut Context, u64) -> !;

/// `EXCEPTION_POINTERS`.
#[repr(C)]
pub struct ExceptionPointers {
    pub record: *mut ExceptionRecord,
    pub context: *mut Context,
}

/// Table of the `__try` blocks of a function.
#[repr(C)]
struct Scope {
    begin: u32,
    end: u32,
    handler: u32,
    target: u32,
}

/// Handler of C functions with `__try` (`__C_specific_handler`).
///
/// # Safety
/// The arguments must be those that a handler is called with, and `unwind`, `RtlUnwindEx`.
pub unsafe fn c_handler(
    record: *mut ExceptionRecord,
    frame: u64,
    context: *mut Context,
    dispatcher: &mut Dispatcher,
    unwind: Unwind,
) -> i32 {
    const ALWAYS: u32 = 1;
    const EXECUTE_HANDLER: i32 = 1;
    const UNWINDING: u32 = ExceptionRecord::UNWINDING | ExceptionRecord::EXIT_UNWIND;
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
        if flags & UNWINDING == 0 {
            if scope.target == 0 {
                continue; // it is a `__finally`
            }
            let answer = if scope.handler == ALWAYS {
                EXECUTE_HANDLER
            } else {
                let pointers = ExceptionPointers { record, context };
                // SAFETY: it is the expression of an `__except`, which has this form.
                unsafe {
                    let filter: unsafe extern "win64" fn(*const ExceptionPointers, u64) -> i32 =
                        core::mem::transmute(base + scope.handler as u64);
                    filter(&pointers, frame)
                }
            };
            if answer < 0 {
                return CONTINUE_EXECUTION;
            }
            if answer > 0 {
                unsafe {
                    unwind(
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
                let finally: unsafe extern "win64" fn(u8, u64) =
                    core::mem::transmute(base + scope.handler as u64);
                finally(1, frame);
            }
        } else if flags & ExceptionRecord::TARGET_UNWIND != 0 {
            // The target is inside this block: the outer ones are not touched.
            let target = (dispatcher.target_ip - base) as u32;
            if scope.target == target || (scope.begin..scope.end).contains(&target) {
                break;
            }
        }
    }
    CONTINUE_SEARCH
}
