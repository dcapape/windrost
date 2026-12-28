//! Program exceptions: they are delivered to `ntdll`, which looks for someone to handle them. If
//! that is not possible, they terminate the process, never the system.

use crate::arch::cpu::FpuState;
use crate::arch::gdt;
use crate::arch::interrupts::TrapFrame;
use crate::memory::user::HIGHEST;
use crate::process::{self, Process};
use crate::{println, scheduler};
use comun::nt::{Context, ExceptionFrame, ExceptionRecord, Status};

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
    let state = ExceptionFrame::new(current_context(frame), *record);
    process.space.lock().write_value(address, &state)?;
    frame.rsp = address;
    frame.rip = dispatcher;
    frame.rflags = RFLAGS_FIXED;
    Ok(())
}

/// The registers of the program that entered the kernel with that frame.
pub fn current_context(frame: &TrapFrame) -> Context {
    // The floating-point ones are still its own: the kernel does not use them, and on switching
    // threads they are saved and restored.
    let mut float = FpuState::new();
    float.save();
    context(frame, float)
}

pub fn context(frame: &TrapFrame, float: FpuState) -> Context {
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
        float: float.into_bytes(),
        vector: [0; 26],
        vector_control: 0,
        debug_control: 0,
        last_branch: [0; 4],
    }
}

/// Leaves the current thread with the registers of a `CONTEXT`.
pub fn resume(frame: &mut TrapFrame, context: &Context) -> Result<(), Status> {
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
    FpuState::from_bytes(context.float, context.mxcsr).restore();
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
