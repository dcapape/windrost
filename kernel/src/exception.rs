//! Program exceptions: they are delivered to `ntdll`, which looks for someone to handle them. If
//! that is not possible, they terminate the process, never the system.

use crate::arch::cpu::FpuState;
use crate::arch::gdt;
use crate::arch::interrupts::TrapFrame;
use crate::memory::user::HIGHEST;
use crate::process::{self, Process};
use crate::{println, scheduler};
use comun::nt::{
    Context, ContextExtension, ExceptionFrame, ExceptionRecord, ExtendedRegisters, Status,
};

/// RFLAGS bits a program can change: the arithmetic ones, the direction one, the single-step one
/// and the alignment one.
const USER_FLAGS: u64 = 0x0004_0DD5;
const RFLAGS_FIXED: u64 = 1 << 9 | 1 << 1;

/// Makes the current thread continue in `ntdll`'s exception dispatcher.
pub fn raise(frame: &mut TrapFrame, code: Status, parameters: &[u64]) {
    let mut record = ExceptionRecord {
        code: code.0,
        address: frame.rip,
        parameter_count: parameters.len() as u32,
        ..ExceptionRecord::default()
    };
    record.parameters[..parameters.len()].copy_from_slice(parameters);
    let delivered = {
        let thread = scheduler::current_thread().expect("un hilo de usuario");
        deliver(&thread.process, frame, &record)
    };
    if delivered.is_err() {
        crash(&record);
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
    let state = ExceptionFrame::new(context(frame, &float), float.extended(), *record);
    process.space.lock().write_value(address, &state)?;
    frame.rsp = address;
    frame.rip = dispatcher;
    frame.rflags = RFLAGS_FIXED;
    Ok(())
}

pub fn context(frame: &TrapFrame, float: &FpuState) -> Context {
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
        debug: [0; 6],
        registers: [
            frame.rax, frame.rcx, frame.rdx, frame.rbx, frame.rsp, frame.rbp, frame.rsi, frame.rdi,
            frame.r8, frame.r9, frame.r10, frame.r11, frame.r12, frame.r13, frame.r14, frame.r15,
        ],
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
    if let Some(place) = extended_place(process, address, &asked)
        && let Some(registers) = float.extended()
    {
        process.space.lock().write_value(place, &registers)?;
        context.flags |= Context::EXTENDED;
    }
    process.space.lock().write_value(address, &context)
}

/// Leaves the current thread with the registers of the `CONTEXT` at that address.
pub fn resume(process: &Process, frame: &mut TrapFrame, address: u64) -> Result<(), Status> {
    // SAFETY: they are structures of integers.
    let context: Context = unsafe { process.space.lock().read_value(address)? };
    let extended: Option<ExtendedRegisters> = match extended_place(process, address, &context) {
        Some(place) => Some(unsafe { process.space.lock().read_value(place)? }),
        None => None,
    };
    // Returning to a non-canonical address would cause the fault inside the kernel.
    if context.rip >= HIGHEST {
        return Err(Status::ACCESS_VIOLATION);
    }
    [
        frame.rax, frame.rcx, frame.rdx, frame.rbx, frame.rsp, frame.rbp, frame.rsi, frame.rdi,
        frame.r8, frame.r9, frame.r10, frame.r11, frame.r12, frame.r13, frame.r14, frame.r15,
    ] = context.registers;
    frame.rip = context.rip;
    frame.rflags = context.rflags as u64 & USER_FLAGS | RFLAGS_FIXED;
    FpuState::load(context.float, context.mxcsr, extended.as_ref());
    Ok(())
}

/// Terminates the current process because of an exception nobody has handled.
pub fn crash(record: &ExceptionRecord) -> ! {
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
        }
        process.finish(Status(record.code));
    }
    process::exit_thread()
}
