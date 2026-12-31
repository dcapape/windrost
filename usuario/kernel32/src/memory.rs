use crate::native::*;
use crate::{Bool, TRUE, check, error, fail};
use comun::nt::{CURRENT_PROCESS, MemoryBasicInformation, Status, memory};

const ZERO_INITIALIZED: u32 = 0x40;
const HEAP_ZERO_MEMORY: u32 = 8;

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessHeap() -> u64 {
    // SAFETY: `ntdll` fills in the field before loading this DLL.
    unsafe { (*peb()).process_heap }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut u8 {
    unsafe { RtlAllocateHeap(heap, flags, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapReAlloc(
    heap: u64,
    flags: u32,
    block: *mut u8,
    size: usize,
) -> *mut u8 {
    unsafe { RtlReAllocateHeap(heap, flags, block, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapFree(heap: u64, flags: u32, block: *mut u8) -> Bool {
    unsafe { RtlFreeHeap(heap, flags, block) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapSize(heap: u64, flags: u32, block: *mut u8) -> usize {
    unsafe { RtlSizeHeap(heap, flags, block) }
}

/// The "movable" memory of 16-bit Windows is not supported: the result is always a pointer.
fn legacy_allocate(flags: u32, size: usize) -> *mut u8 {
    let zero = if flags & ZERO_INITIALIZED != 0 {
        HEAP_ZERO_MEMORY
    } else {
        0
    };
    // SAFETY: the heap is that of the process.
    let block = unsafe { RtlAllocateHeap(GetProcessHeap(), zero, size) };
    if block.is_null() {
        fail(error::NOT_ENOUGH_MEMORY);
    }
    block
}

/// Returns null if all goes well.
unsafe fn legacy_free(block: *mut u8) -> *mut u8 {
    unsafe { RtlFreeHeap(GetProcessHeap(), 0, block) };
    core::ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalAlloc(flags: u32, size: usize) -> *mut u8 {
    legacy_allocate(flags, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocalFree(block: *mut u8) -> *mut u8 {
    unsafe { legacy_free(block) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocalSize(block: *mut u8) -> usize {
    match block.is_null() {
        true => 0,
        false => unsafe { HeapSize(GetProcessHeap(), 0, block) },
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalAlloc(flags: u32, size: usize) -> *mut u8 {
    legacy_allocate(flags, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalFree(block: *mut u8) -> *mut u8 {
    unsafe { legacy_free(block) }
}

#[unsafe(no_mangle)]
pub extern "system" fn VirtualAlloc(address: u64, size: u64, kind: u32, protection: u32) -> u64 {
    let (mut base, mut size) = (address, size);
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut size, kind, protection)
    };
    if check(status) == 0 { 0 } else { base }
}

/// `MAP_PROCESS`: the only list of pages that a program can use.
const OF_PROCESS: u32 = 1;

/// Keeps some pages out of the page file.
#[unsafe(no_mangle)]
pub extern "system" fn VirtualLock(address: u64, size: u64) -> Bool {
    let (mut base, mut size) = (address, size);
    // SAFETY: the pointers are valid during the call.
    check(unsafe { NtLockVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, OF_PROCESS) })
}

#[unsafe(no_mangle)]
pub extern "system" fn VirtualUnlock(address: u64, size: u64) -> Bool {
    let (mut base, mut size) = (address, size);
    // SAFETY: the pointers are valid during the call.
    check(unsafe { NtUnlockVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, OF_PROCESS) })
}

/// The pages written to in memory reserved with `MEM_WRITE_WATCH`. A zero is that it went well.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWriteWatch(
    flags: u32,
    base: u64,
    size: u64,
    pages: *mut u64,
    count: *mut u64,
    page: *mut u32,
) -> u32 {
    let get = NtGetWriteWatch;
    match check(unsafe { get(CURRENT_PROCESS, flags, base, size, pages, count, page) }) {
        0 => u32::MAX,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn ResetWriteWatch(base: u64, size: u64) -> u32 {
    // SAFETY: the kernel checks the addresses.
    match check(unsafe { NtResetWriteWatch(CURRENT_PROCESS, base, size) }) {
        0 => u32::MAX,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualFree(address: u64, size: u64, kind: u32) -> Bool {
    if kind == memory::RELEASE && size != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let (mut base, mut size) = (address, size);
    check(unsafe { NtFreeVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, kind) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualProtect(
    address: u64,
    size: u64,
    protection: u32,
    old: *mut u32,
) -> Bool {
    if old.is_null() {
        return check(Status::ACCESS_VIOLATION);
    }
    let (mut base, mut size) = (address, size);
    check(unsafe { NtProtectVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, protection, old) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualQuery(
    address: u64,
    buffer: *mut MemoryBasicInformation,
    length: usize,
) -> usize {
    let mut written = 0;
    let (process, buffer) = (CURRENT_PROCESS, buffer.cast());
    check(unsafe {
        NtQueryVirtualMemory(process, address, 0, buffer, length as u64, &mut written)
    });
    written as usize
}

/// Instruction and data caches are coherent on x86.
#[unsafe(no_mangle)]
pub extern "system" fn FlushInstructionCache(_process: u64, _address: u64, _size: usize) -> Bool {
    TRUE
}

/// All heaps are that of the process.
#[unsafe(no_mangle)]
pub extern "system" fn HeapCreate(_flags: u32, _initial: usize, _maximum: usize) -> u64 {
    GetProcessHeap()
}

/// Whatever is left unfreed is given back when the process ends.
#[unsafe(no_mangle)]
pub extern "system" fn HeapDestroy(_heap: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapSetInformation(_: u64, _: u32, _: u64, _: usize) -> Bool {
    TRUE
}

/// There are no large pages.
#[unsafe(no_mangle)]
pub extern "system" fn GetLargePageMinimum() -> usize {
    0
}

/// It can only be asked what type the heap is. Small blocks are reused by size, as in the Windows
/// low-fragmentation one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapQueryInformation(
    _heap: u64,
    class: u32,
    target: *mut u32,
    size: usize,
    needed: *mut usize,
) -> Bool {
    const COMPATIBILITY: u32 = 0;
    const LOW_FRAGMENTATION: u32 = 2;
    if class != COMPATIBILITY {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        if !needed.is_null() {
            *needed = size_of::<u32>();
        }
        if size < size_of::<u32>() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        *target = LOW_FRAGMENTATION;
    }
    TRUE
}

/// The heap cannot enumerate its blocks.
#[unsafe(no_mangle)]
pub extern "system" fn HeapWalk(_heap: u64, _entry: u64) -> Bool {
    fail(error::NOT_SUPPORTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapValidate(_heap: u64, _flags: u32, _block: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapCompact(_heap: u64, _flags: u32) -> usize {
    0
}

/// Changes the size, or allocates if there was no block.
unsafe fn legacy_resize(block: *mut u8, size: usize, flags: u32) -> *mut u8 {
    if block.is_null() {
        return legacy_allocate(flags, size);
    }
    let zero = if flags & ZERO_INITIALIZED != 0 {
        HEAP_ZERO_MEMORY
    } else {
        0
    };
    unsafe { RtlReAllocateHeap(GetProcessHeap(), zero, block, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocalReAlloc(block: *mut u8, size: usize, flags: u32) -> *mut u8 {
    unsafe { legacy_resize(block, size, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalReAlloc(block: *mut u8, size: usize, flags: u32) -> *mut u8 {
    unsafe { legacy_resize(block, size, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalSize(block: *mut u8) -> usize {
    unsafe { RtlSizeHeap(GetProcessHeap(), 0, block) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalLock(block: *mut u8) -> *mut u8 {
    block
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalUnlock(_block: *mut u8) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalLock(block: *mut u8) -> *mut u8 {
    block
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalUnlock(_block: *mut u8) -> Bool {
    TRUE
}
