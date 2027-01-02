//! Program exceptions: they are delivered to `ntdll`, which looks for someone to handle them. If
//! that is not possible, they terminate the process, never the system.

use crate::arch::cpu::FpuState;
use crate::arch::gdt;
use crate::arch::interrupts::TrapFrame;
use crate::memory::user::HIGHEST;
use crate::process::{self, Process, UserThread};
use crate::{debug, println, scheduler};
use alloc::format;
use comun::nt::{
    Context, ContextExtension, ExceptionFrame, ExceptionRecord, ExtendedRegisters, Status,
};
use core::ptr;
use core::sync::atomic::Ordering;

/// RFLAGS bits a program can change: the arithmetic ones, the direction one, the single-step one
/// and the alignment one.
const USER_FLAGS: u64 = 0x0004_0DD5;
const RFLAGS_FIXED: u64 = 1 << 9 | 1 << 1;

/// Makes the current thread continue in `ntdll`'s exception dispatcher.
pub fn raise(frame: &mut TrapFrame, code: Status, parameters: &[u64]) {
    let mut record = ExceptionRecord {
        code: code.0,
        // Windows points to the instruction itself.
        address: frame.rip - (code == Status::BREAKPOINT) as u64,
        parameter_count: parameters.len() as u32,
        ..ExceptionRecord::default()
    };
    record.parameters[..parameters.len()].copy_from_slice(parameters);
    if code == Status::BREAKPOINT {
        // A debugger sees it past the instruction, and the program right at it.
        return raise_with(frame, &record, 1);
    }
    raise_with(frame, &record, 0);
}

/// The same with a description that is already made. What the program sees goes back `back` bytes.
pub fn raise_with(frame: &mut TrapFrame, record: &ExceptionRecord, back: u64) {
    let delivered = {
        let thread = scheduler::current_thread().expect("un hilo de usuario");
        if debug::exception(&thread, record, true) {
            return;
        }
        // The debugger may have changed the registers.
        let frame = core::hint::black_box(&mut *frame);
        frame.rip -= back;
        *thread.last_fault.lock() = Some((*record, registers(frame)));
        deliver(&thread.process, frame, record)
    };
    if delivered.is_err() && !debug::last_chance(record) {
        crash(record, frame.rsp);
    }
}

fn deliver(
    process: &Process,
    frame: &mut TrapFrame,
    record: &ExceptionRecord,
) -> Result<(), Status> {
    let dispatcher = process.entry_points.exception;
    if dispatcher == 0 {
        return Err(Status::NOT_SUPPORTED);
    }
    let size = size_of::<ExceptionFrame>() as u64;
    let address = frame.rsp.wrapping_sub(size + 0x80) & !63;
    // The registers are still its own: the kernel does not use the floating-point ones, and on
    // switching threads they are saved and restored.
    let float = FpuState::current();
    let debug = *scheduler::current_thread()
        .expect("un hilo de usuario")
        .debug_registers
        .lock();
    let state = ExceptionFrame::new(context(frame, &float, debug), float.extended(), *record);
    process.space.lock().write_value(address, &state)?;
    frame.rsp = address;
    frame.rip = dispatcher;
    frame.rflags = RFLAGS_FIXED;
    Ok(())
}

/// Makes the current thread go through a function of its program before continuing.
pub fn call(thread: &UserThread, frame: &mut TrapFrame, apc: &process::Apc) -> Result<(), Status> {
    let dispatcher = thread.process.entry_points.apc;
    let size = size_of::<ExceptionFrame>() as u64;
    let address = frame.rsp.wrapping_sub(size + 0x80) & !63;
    let float = FpuState::current();
    let debug = *thread.debug_registers.lock();
    let mut context = context(frame, &float, debug);
    let [a, b, c] = apc.arguments;
    context.home = [a, b, c, apc.routine, comun::nt::SPECIAL_APC, 0];
    let state = ExceptionFrame::new(context, float.extended(), ExceptionRecord::default());
    thread.process.space.lock().write_value(address, &state)?;
    frame.rsp = address;
    frame.rip = dispatcher;
    frame.rflags = RFLAGS_FIXED;
    Ok(())
}

/// In the order of `CONTEXT`.
fn registers(frame: &TrapFrame) -> [u64; 16] {
    [
        frame.rax, frame.rcx, frame.rdx, frame.rbx, frame.rsp, frame.rbp, frame.rsi, frame.rdi,
        frame.r8, frame.r9, frame.r10, frame.r11, frame.r12, frame.r13, frame.r14, frame.r15,
    ]
}

pub fn context(frame: &TrapFrame, float: &FpuState, debug: [u64; 6]) -> Context {
    Context {
        home: [0; 6],
        flags: Context::FULL,
        mxcsr: float.mxcsr(),
        cs: gdt::USER_CODE,
        ds: gdt::USER_DATA,
        es: gdt::USER_DATA,
        fs: 0x53,
        gs: gdt::USER_DATA,
        ss: gdt::USER_DATA,
        rflags: frame.rflags as u32,
        debug,
        registers: registers(frame),
        rip: frame.rip,
        float: float.legacy(),
        vector: [0; 26],
        vector_control: 0,
        debug_control: 0,
        last_branch: [0; 4],
    }
}

/// Where the program has the AVX registers of the `CONTEXT` it keeps at that address, if it says
/// that they come with it.
fn extended_place(process: &Process, address: u64, context: &Context) -> Option<u64> {
    if !context.is_extended() {
        return None;
    }
    let extension = address.wrapping_add(size_of::<Context>() as u64);
    // SAFETY: it is a structure of integers.
    let found: Result<ContextExtension, _> = unsafe { process.space.lock().read_value(extension) };
    let found = found.ok()?;
    // A program may have copied the context alone: what comes after it is then anything.
    if found.legacy.offset != -(size_of::<Context>() as i32) {
        return None;
    }
    Some(extension.wrapping_add_signed(found.registers()?))
}

/// Gives a program the registers of a thread, and the AVX ones if it has prepared a place for them.
pub fn give(
    process: &Process,
    address: u64,
    mut context: Context,
    float: &FpuState,
) -> Result<(), Status> {
    // SAFETY: it is a structure of integers.
    let asked: Context = unsafe { process.space.lock().read_value(address)? };
    context.flags |= asked.flags & Context::DEBUG;
    if let Some(place) = extended_place(process, address, &asked)
        && let Some(registers) = float.extended()
    {
        process.space.lock().write_value(place, &registers)?;
        context.flags |= Context::EXTENDED;
    }
    process.space.lock().write_value(address, &context)
}

/// Registers that a program gives, already checked.
pub struct Given {
    context: Context,
    extended: Option<ExtendedRegisters>,
}

impl Given {
    pub fn read(process: &Process, address: u64) -> Result<Self, Status> {
        // SAFETY: they are structures of integers.
        let context: Context = unsafe { process.space.lock().read_value(address)? };
        let extended: Option<ExtendedRegisters> = match extended_place(process, address, &context) {
            Some(place) => Some(unsafe { process.space.lock().read_value(place)? }),
            None => None,
        };
        // Returning to a non-canonical address would cause the fault inside the kernel.
        if context.rip >= HIGHEST && context.flags & Context::CONTROL == Context::CONTROL {
            return Err(Status::ACCESS_VIOLATION);
        }
        Ok(Self { context, extended })
    }

    fn has(&self, part: u32) -> bool {
        self.context.flags & part == part
    }

    /// Those that it says it brings.
    pub fn apply(&self, frame: &mut TrapFrame) {
        let context = &self.context;
        if self.has(Context::INTEGER) {
            let rsp = frame.rsp;
            [
                frame.rax, frame.rcx, frame.rdx, frame.rbx, frame.rsp, frame.rbp, frame.rsi,
                frame.rdi, frame.r8, frame.r9, frame.r10, frame.r11, frame.r12, frame.r13,
                frame.r14, frame.r15,
            ] = context.registers;
            frame.rsp = rsp;
        }
        if self.has(Context::CONTROL) {
            frame.rsp = context.registers[Context::RSP];
            frame.rip = context.rip;
            frame.rflags = context.rflags as u64 & USER_FLAGS | RFLAGS_FIXED;
        }
    }

    pub fn apply_float(&self, state: &mut FpuState) {
        let legacy = self.has(Context::FLOAT);
        let legacy = legacy.then_some((self.context.float, self.context.mxcsr));
        state.set(legacy, self.extended.as_ref());
    }

    /// The debug ones, if they come.
    pub fn debug(&self) -> Option<[u64; 6]> {
        let debug = self.has(Context::DEBUG);
        debug.then(|| debug::clean_registers(self.context.debug))
    }
}

/// Leaves the current thread with the registers of the `CONTEXT` at that address.
pub fn resume(process: &Process, frame: &mut TrapFrame, address: u64) -> Result<(), Status> {
    let given = Given::read(process, address)?;
    given.apply(frame);
    let mut float = FpuState::current();
    given.apply_float(&mut float);
    float.restore();
    if let Some(debug) = given.debug() {
        set_debug(
            &scheduler::current_thread().expect("un hilo de usuario"),
            debug,
        );
    }
    Ok(())
}

/// Changes the debug registers of a thread that is not running, or of the current one.
pub fn set_debug(thread: &UserThread, new: [u64; 6]) {
    let is_used = new[5] & 0xFF != 0;
    *thread.debug_registers.lock() = new;
    thread
        .uses_debug_registers
        .store(is_used, Ordering::Release);
    if scheduler::current_thread().is_some_and(|one| ptr::eq(&*one, thread)) {
        scheduler::load_debug_registers(thread);
    }
}

/// Says in which program or DLL it was, and which calls seem to have led there: what the stack keeps that
/// points right after a call instruction. Some may be leftovers of calls that had already returned.
fn print_calls(process: &Process, address: u64, stack: u64) {
    const MOST: usize = 24;
    const WORDS: u64 = 1024;
    let space = process.space.lock();
    let images = space.images();
    let place = |address: u64| {
        let (base, image) = images
            .iter()
            .find(|(base, image)| (*base..*base + image.size() as u64).contains(&address))?;
        let path = image.path().unwrap_or_default();
        let name = path.rsplit('\\').next().unwrap_or_default();
        Some(format!("{name}+{:#x}", address - base))
    };
    if let Some(place) = place(address) {
        println!("  {place}");
    }
    let after_call = |address: u64| {
        let mut code = [0; 7];
        let is_read = space.read(address.wrapping_sub(7), &mut code).is_ok();
        // `call` to a fixed distance, or through a register or memory, which takes from 2 to 7 bytes.
        is_read
            && (code[2] == 0xE8 || (0..6).any(|at| code[at] == 0xFF && code[at + 1] & 0x38 == 0x10))
    };
    let words = (0..WORDS).map_while(|at| {
        let mut word = [0; 8];
        space.read(stack + at * 8, &mut word).ok()?;
        Some(u64::from_le_bytes(word))
    });
    let calls = words.filter_map(|word| place(word).filter(|_| after_call(word)));
    for call in calls.take(MOST) {
        println!("  < {call}");
    }
}

/// Terminates the current process because of an exception nobody has handled.
pub fn crash(record: &ExceptionRecord, stack: u64) -> ! {
    {
        let thread = scheduler::current_thread().expect("un hilo de usuario");
        let process = &thread.process;
        if !process.is_finished() {
            println!(
                "{}: error {:#x} en {:#x}",
                process.name, record.code, record.address
            );
            if record.code == Status::ACCESS_VIOLATION.0 && record.parameter_count >= 2 {
                println!("  al acceder a {:#x}", record.parameters[1]);
            }
            print_calls(process, record.address, stack);
            if let Some((fault, registers)) = *thread.last_fault.lock()
                && fault.address != record.address
            {
                println!(
                    "  antes de eso, error {:#x} en {:#x} {:x?}",
                    fault.code,
                    fault.address,
                    &fault.parameters[..fault.parameter_count as usize]
                );
                println!("  {registers:x?}");
                let mut code = [0; 16];
                if process.space.lock().read(fault.address, &mut code).is_ok() {
                    println!("  {code:02x?}");
                }
                print_calls(process, fault.address, registers[Context::RSP]);
            }
        }
        process.finish(Status(record.code));
    }
    process::exit_thread()
}
