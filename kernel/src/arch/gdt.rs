//! Segments and TSS, which each processor has of its own. The selectors are those of 64-bit
//! Windows, because some programs take them for granted.

use comun::nt::PROCESSOR_SEGMENT;
use core::arch::asm;
use core::mem::size_of;

pub const KERNEL_CODE: u16 = 0x10;
pub const KERNEL_DATA: u16 = 0x18;
/// The user ones carry the privilege level, 3, in the two low bits.
pub const USER_CODE_32: u16 = 0x20 | 3;
pub const USER_DATA: u16 = 0x28 | 3;
pub const USER_CODE: u16 = 0x30 | 3;
const TSS: u16 = 0x40;
/// The limit of this segment is the processor number: that is how programs find it out.
const PROCESSOR: u16 = PROCESSOR_SEGMENT as u16;
/// What FS has in the threads of 32-bit programs: all the memory, from their environment block on. On Windows
/// it is the previous one, but that one says the processor number here, and its limit would not let them
/// read anything.
pub const USER_THREAD: u16 = 0x58 | 3;
const ENTRIES: usize = USER_THREAD as usize / 8 + 1;

/// Dedicated stacks for the exceptions that can arrive with a broken stack.
pub const IST_DOUBLE_FAULT: u8 = 1;
pub const IST_NMI: u8 = 2;
pub const IST_MACHINE_CHECK: u8 = 3;

const IST_STACK_SIZE: usize = 16 * 1024;

#[repr(C, packed(4))]
struct TaskState {
    reserved0: u32,
    rsp: [u64; 3],
    reserved1: u64,
    ist: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    io_map_base: u16,
}

#[repr(C, align(16))]
struct Stack([u8; IST_STACK_SIZE]);

#[repr(C, packed)]
struct Pointer {
    limit: u16,
    base: u64,
}

/// The GDT and the TSS of a processor.
pub struct Segments {
    task: TaskState,
    table: [u64; ENTRIES],
}

impl Segments {
    pub const fn new() -> Self {
        Self {
            task: TaskState {
                reserved0: 0,
                rsp: [0; 3],
                reserved1: 0,
                ist: [0; 7],
                reserved2: 0,
                reserved3: 0,
                io_map_base: size_of::<TaskState>() as u16, // no port map
            },
            table: [0; ENTRIES],
        }
    }

    /// Stacks for `IST_DOUBLE_FAULT` and the following ones.
    pub fn set_stacks(&mut self, tops: [u64; 3]) {
        for (index, top) in tops.into_iter().enumerate() {
            self.task.ist[index] = top;
        }
    }

    /// Stack the CPU will use when interrupting user code.
    pub fn set_kernel_stack(&mut self, top: u64) {
        self.task.rsp[0] = top;
    }
}

/// Stacks for the exceptions of the first processor, which needs them when there is not yet
/// anywhere to allocate them from.
pub fn first_stacks() -> [u64; 3] {
    static mut STACKS: [Stack; 3] = [const { Stack([0; IST_STACK_SIZE]) }; 3];
    [0, 1, 2].map(|index| (&raw const STACKS) as u64 + (index + 1) * IST_STACK_SIZE as u64)
}

/// # Safety
/// Only once on each processor, with interrupts disabled. The segments cannot be moved or freed
/// afterwards.
pub unsafe fn init(segments: &mut Segments, stacks: [u64; 3], processor: usize) {
    segments.set_stacks(stacks);
    let base = &raw const segments.task as u64;
    let limit = size_of::<TaskState>() as u64 - 1;
    let table = &mut segments.table;
    table[KERNEL_CODE as usize / 8] = 0x00AF_9A00_0000_FFFF;
    table[KERNEL_DATA as usize / 8] = 0x00CF_9200_0000_FFFF;
    table[USER_CODE_32 as usize / 8] = 0x00CF_FA00_0000_FFFF;
    table[USER_DATA as usize / 8] = 0x00CF_F200_0000_FFFF;
    table[USER_CODE as usize / 8] = 0x00AF_FA00_0000_FFFF;
    // The TSS descriptor takes up two entries.
    table[TSS as usize / 8] =
        limit | (base & 0xFF_FFFF) << 16 | 0x89 << 40 | (base >> 24 & 0xFF) << 56;
    table[TSS as usize / 8 + 1] = base >> 32;
    table[USER_THREAD as usize / 8] = 0x00CF_F200_0000_FFFF;
    table[PROCESSOR as usize / 8] = 0x0040_F200_0000_0000 | processor as u64;

    let pointer = Pointer {
        limit: size_of::<[u64; ENTRIES]>() as u16 - 1,
        base: table.as_ptr() as u64,
    };
    // SAFETY: the table is complete, and the caller guarantees the rest.
    unsafe {
        asm!(
            "lgdt [{pointer}]",
            // CS is only changed with a far jump.
            "push {code}",
            "lea {tmp}, [rip + 2f]",
            "push {tmp}",
            "retfq",
            "2:",
            "mov ds, {data:x}",
            "mov es, {data:x}",
            "mov ss, {data:x}",
            "mov fs, {zero:x}",
            "mov gs, {zero:x}",
            "ltr {tss:x}",
            pointer = in(reg) &pointer,
            code = in(reg) KERNEL_CODE as u64,
            data = in(reg) KERNEL_DATA as u64,
            zero = in(reg) 0u64,
            tss = in(reg) TSS as u64,
            // Not `lateout`: it is written before the other operands are read.
            tmp = out(reg) _,
        );
    }
}
