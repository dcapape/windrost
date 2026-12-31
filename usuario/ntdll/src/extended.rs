//! Contexts with the AVX registers (`CONTEXT_EX`), and the places where the kernel of Windows enters
//! a program.

use crate::syscalls::NtContinue;
use crate::unwind::RtlVirtualUnwind;
use comun::nt::{
    Context, ContextExtension, ContextPart, ExtendedRegisters, RuntimeFunction, Status,
};
use core::arch::naked_asm;
use core::ptr;

/// The registers go aligned to 64 from the start of the context.
const REGISTERS: usize =
    (size_of::<Context>() + size_of::<ContextExtension>()).next_multiple_of(64);
const AVX: u32 = 2;
/// The x87 and SSE ones, which are in the context itself.
const LEGACY: u64 = 3;

/// How much it takes up and how it is aligned.
fn measure(flags: u32) -> Result<(usize, usize), Status> {
    if flags & Context::EXTENDED != Context::EXTENDED {
        return Ok((size_of::<Context>() + size_of::<ContextExtension>(), 16));
    }
    match crate::system::RtlGetEnabledExtendedFeatures(ExtendedRegisters::AVX) {
        0 => Err(Status::NOT_SUPPORTED),
        _ => Ok((REGISTERS + size_of::<ExtendedRegisters>(), 64)),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetExtendedContextLength(flags: u32, length: *mut u32) -> Status {
    match measure(flags) {
        Ok((size, alignment)) => {
            unsafe { *length = (size + alignment - 1) as u32 };
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

/// With which registers there will be: only the AVX ones can be added.
fn check(compaction: u64) -> Result<(), Status> {
    match compaction & !(LEGACY | ExtendedRegisters::AVX) {
        0 => Ok(()),
        _ => Err(Status::NOT_SUPPORTED),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetExtendedContextLength2(
    flags: u32,
    length: *mut u32,
    compaction: u64,
) -> Status {
    match check(compaction) {
        Ok(()) => unsafe { RtlGetExtendedContextLength(flags, length) },
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeExtendedContext(
    buffer: *mut u8,
    flags: u32,
    target: *mut *mut ContextExtension,
) -> Status {
    let (size, alignment) = match measure(flags) {
        Ok(found) => found,
        Err(status) => return status,
    };
    unsafe {
        let context = buffer.add(buffer.align_offset(alignment)).cast::<Context>();
        (*context).flags = flags;
        let extension = context.add(1).cast::<ContextExtension>();
        let mut new = ContextExtension::new(REGISTERS);
        if alignment != 64 {
            new.all.length = size as u32;
            new.extended = ContextPart {
                offset: size_of::<ContextExtension>() as i32,
                length: 0,
            };
        }
        *extension = new;
        if let Some(registers) = registers(extension) {
            ((*registers).mask, (*registers).compaction) = (0, 0);
        }
        *target = extension;
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeExtendedContext2(
    buffer: *mut u8,
    flags: u32,
    target: *mut *mut ContextExtension,
    compaction: u64,
) -> Status {
    match check(compaction) {
        Ok(()) => unsafe { RtlInitializeExtendedContext(buffer, flags, target) },
        Err(status) => status,
    }
}

unsafe fn registers(extension: *mut ContextExtension) -> Option<*mut ExtendedRegisters> {
    unsafe {
        let distance = (*extension).registers()?;
        Some(extension.byte_offset(distance as isize).cast())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLocateLegacyContext(
    extension: *mut ContextExtension,
    length: *mut u32,
) -> *mut Context {
    unsafe {
        let part = (*extension).legacy;
        if !length.is_null() {
            *length = part.length;
        }
        extension.byte_offset(part.offset as isize).cast()
    }
}

/// Those that go in the context itself are not found here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLocateExtendedFeature(
    extension: *mut ContextExtension,
    feature: u32,
    length: *mut u32,
) -> *mut u8 {
    let registers = match feature {
        AVX => unsafe { registers(extension) },
        _ => None,
    };
    let Some(registers) = registers else {
        return ptr::null_mut();
    };
    unsafe {
        if !length.is_null() {
            *length = size_of_val(&(*registers).high) as u32;
        }
        (&raw mut (*registers).high).cast()
    }
}

/// The configuration is only that of the processor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLocateExtendedFeature2(
    extension: *mut ContextExtension,
    feature: u32,
    _configuration: u64,
    length: *mut u32,
) -> *mut u8 {
    unsafe { RtlLocateExtendedFeature(extension, feature, length) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetExtendedFeaturesMask(extension: *mut ContextExtension) -> u64 {
    unsafe { registers(extension).map_or(0, |registers| (*registers).mask & !LEGACY) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetExtendedFeaturesMask(
    extension: *mut ContextExtension,
    mask: u64,
) {
    unsafe {
        if let Some(registers) = registers(extension) {
            (*registers).mask = mask & ExtendedRegisters::AVX;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyExtendedContext(
    target: *mut ContextExtension,
    flags: u32,
    source: *mut ContextExtension,
) -> Status {
    unsafe {
        let [target, source] =
            [target, source].map(|one| RtlLocateLegacyContext(one, ptr::null_mut()) as u64);
        crate::more::RtlCopyContext(target, flags, source)
    }
}

/// The state with which a thread starts: its function, what it is given and its stack.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeContext(
    _process: u64,
    context: *mut Context,
    argument: u64,
    start: u64,
    stack: u64,
) {
    const RCX: usize = 1;
    const NO_FLOATING: u32 = Context::FULL & !8;
    unsafe {
        context.write_bytes(0, 1);
        let context = &mut *context;
        context.flags = NO_FLOATING;
        (context.cs, context.ss) = (0x33, 0x2B);
        context.rflags = 0x200;
        context.registers[RCX] = argument;
        // As after a call.
        context.registers[Context::RSP] = (stack & !15) - 8;
        context.rip = start;
    }
}

/// The same as `RtlVirtualUnwind`, and it also says if the stack is outside the given limits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlVirtualUnwind2(
    handler_type: u32,
    image_base: u64,
    pc: u64,
    function: *const RuntimeFunction,
    context: *mut Context,
    is_to_call: *mut u8,
    handler_data: *mut u64,
    frame: *mut u64,
    pointers: u64,
    low: *const u64,
    high: *const u64,
    handler: *mut u64,
    flags: u32,
) -> Status {
    const BAD_STACK: Status = Status(0xC000_0028);
    if flags != 0 {
        return Status::NOT_SUPPORTED;
    }
    unsafe {
        let stack = (*context).registers[Context::RSP];
        if !low.is_null() && !high.is_null() && !(*low..*high).contains(&stack) {
            return BAD_STACK;
        }
        let mut unused = 0;
        let data = if handler_data.is_null() {
            &raw mut unused
        } else {
            handler_data
        };
        let found = match function.is_null() {
            // A function that does not touch the stack: only its return is there.
            true => {
                (*context).rip = *(stack as *const u64);
                (*context).registers[Context::RSP] = stack + 8;
                *frame = stack;
                0
            }
            false => RtlVirtualUnwind(
                handler_type,
                image_base,
                pc,
                function,
                context,
                data,
                frame,
                pointers,
            ),
        };
        if !handler.is_null() {
            *handler = found;
        }
        if !is_to_call.is_null() {
            *is_to_call = 0;
        }
    }
    Status::SUCCESS
}

// --- Entrances ---

/// In windrost it is the wait itself that makes the pending calls. This one makes the one that is at
/// the start of a context on the stack, as in Windows, and continues with it.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "system" fn KiUserApcDispatcher() -> ! {
    naked_asm!(
        "mov rcx, [rsp]",
        "mov rdx, [rsp + 8]",
        "mov r8, [rsp + 16]",
        "mov r9, rsp",
        "call qword ptr [rsp + 24]",
        "mov rcx, rsp",
        // After a special one, the others keep waiting.
        "xor edx, edx",
        "cmp qword ptr [rsp + 32], {special}",
        "setne dl",
        "call {go}",
        "mov ecx, eax",
        "call {fail}",
        "int3",
        special = const comun::nt::SPECIAL_APC,
        go = sym NtContinue,
        fail = sym crate::exception::RtlRaiseStatus,
    )
}

/// The functions that the kernel asks `user32` for. In windrost there are none, because its windows are
/// not in the kernel.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "system" fn KiUserCallbackDispatcher() -> ! {
    naked_asm!(
        "mov rcx, [rsp + 0x20]",
        "mov edx, [rsp + 0x28]",
        "mov r8d, [rsp + 0x2C]",
        "mov rax, gs:[0x60]",
        "mov rax, [rax + 0x58]",
        "call qword ptr [rax + r8 * 8]",
        "xor ecx, ecx",
        "xor edx, edx",
        "mov r8d, eax",
        "call {back}",
        "mov ecx, eax",
        "call {fail}",
        "int3",
        back = sym NtCallbackReturn,
        fail = sym crate::exception::RtlRaiseStatus,
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn NtCallbackReturn(_result: u64, _length: u32, _status: u32) -> Status {
    Status(0xC000_0258) // STATUS_NO_CALLBACK_ACTIVE
}

/// With the code that the kernel left in the block of the thread.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn KiRaiseUserExceptionDispatcher() -> u32 {
    const CODE: usize = 0x2C0;
    unsafe {
        let code = *crate::teb().cast::<u8>().add(CODE).cast::<u32>();
        crate::exception::RtlRaiseStatus(Status(code))
    }
}
