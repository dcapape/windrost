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
    let (mut base, asked, mut size) = (address, size as usize, size);
    let mut free = || unsafe { NtFreeVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, kind) };
    let status = free();
    check(match release_secure(status, address, asked) {
        true => free(),
        false => status,
    })
}

/// When some memory cannot be changed, those who keep it for a device are asked to let it go.
/// Whether it is worth trying again.
fn release_secure(status: Status, address: u64, size: usize) -> bool {
    const INVALID_PAGE_PROTECTION: Status = Status(0xC000_0045);
    status == INVALID_PAGE_PROTECTION && unsafe { RtlFlushSecureMemoryCache(address, size) } != 0
}

#[unsafe(no_mangle)]
pub extern "system" fn AddSecureMemoryCacheCallback(callback: u64) -> Bool {
    check(unsafe { RtlRegisterSecureMemoryCacheCallback(callback) })
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveSecureMemoryCacheCallback(callback: u64) -> Bool {
    check(unsafe { RtlDeregisterSecureMemoryCacheCallback(callback) })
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
    let (mut base, asked, mut size) = (address, size as usize, size);
    let mut protect = || unsafe {
        NtProtectVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, protection, old)
    };
    let status = protect();
    check(match release_secure(status, address, asked) {
        true => protect(),
        false => status,
    })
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

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapCreate(flags: u32, initial: usize, maximum: usize) -> u64 {
    const GROWABLE: u32 = 2;
    let growable = if maximum == 0 { GROWABLE } else { 0 };
    let heap = unsafe { RtlCreateHeap(flags | growable, 0, maximum, initial, 0, 0) };
    if heap == 0 {
        fail(error::NOT_ENOUGH_MEMORY);
    }
    heap
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapDestroy(heap: u64) -> Bool {
    match unsafe { RtlDestroyHeap(heap) } {
        0 => TRUE,
        _ => fail(error::INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapSetInformation(
    heap: u64,
    class: u32,
    data: *const u32,
    size: usize,
) -> Bool {
    check(unsafe { RtlSetHeapInformation(heap, class, data, size) })
}

/// There are no large pages.
#[unsafe(no_mangle)]
pub extern "system" fn GetLargePageMinimum() -> usize {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapQueryInformation(
    heap: u64,
    class: u32,
    target: *mut u32,
    size: usize,
    needed: *mut usize,
) -> Bool {
    check(unsafe { RtlQueryHeapInformation(heap, class, target, size, needed) })
}

/// `PROCESS_HEAP_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HeapEntry {
    data: u64,
    size: u32,
    overhead: u8,
    region: u8,
    flags: u16,
    /// Of a region: how much it takes, how much could be added, and where its blocks start and end.
    sizes: [u32; 2],
    limits: [u64; 2],
}

/// The flags are not the ones of `ntdll`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapWalk(heap: u64, entry: *mut HeapEntry) -> Bool {
    const REGION: u16 = 1;
    const BUSY: u16 = 4;
    // SAFETY: the caller guarantees it.
    let entry = unsafe { &mut *entry };
    let mut walk = HeapWalkEntry {
        data: entry.data,
        size: 0,
        overhead: 0,
        region: 0,
        flags: if entry.flags & REGION != 0 { 2 } else { 0 },
        sizes: [0; 2],
        limits: [0; 2],
    };
    match unsafe { RtlWalkHeap(heap, &mut walk) } {
        Status::SUCCESS => {}
        Status::NO_MORE_ENTRIES => return fail(error::NO_MORE_ITEMS),
        status => return check(status),
    }
    *entry = HeapEntry {
        data: walk.data,
        size: walk.size.min(u32::MAX as u64) as u32,
        overhead: walk.overhead,
        region: walk.region,
        flags: walk.flags >> 1 & REGION | (walk.flags & 1) * BUSY,
        sizes: walk.sizes,
        limits: walk.limits,
    };
    TRUE
}

/// `HEAP_SUMMARY`.
#[repr(C)]
pub struct Summary {
    size: u32,
    allocated: u64,
    committed: u64,
    reserved: u64,
    maximum: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HeapSummary(heap: u64, _flags: u32, target: *mut Summary) -> Bool {
    let target = unsafe { &mut *target };
    if target.size as usize != size_of::<Summary>() {
        return fail(error::INVALID_PARAMETER);
    }
    let mut usage = [0_u64; 16];
    usage[0] = size_of_val(&usage) as u64;
    let status = unsafe { RtlUsageHeap(heap, 0, usage.as_mut_ptr()) };
    if status == Status::SUCCESS {
        target.allocated = usage[1];
        target.committed = usage[2];
        target.reserved = usage[3];
        target.maximum = usage[4];
    }
    check(status)
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapValidate(heap: u64, flags: u32, block: u64) -> Bool {
    unsafe { RtlValidateHeap(heap, flags, block) as Bool }
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapCompact(heap: u64, flags: u32) -> usize {
    unsafe { RtlCompactHeap(heap, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapLock(heap: u64) -> Bool {
    unsafe { RtlLockHeap(heap) as Bool }
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapUnlock(heap: u64) -> Bool {
    match unsafe { RtlUnlockHeap(heap) } {
        0 => fail(error::NOT_OWNER),
        _ => TRUE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessHeaps(room: u32, target: *mut u64) -> u32 {
    unsafe { RtlGetProcessHeaps(room, target) }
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
