use crate::native::*;
use crate::{Bool, check, error, fail};
use comun::nt::{CURRENT_PROCESS, Status, memory};

const ZERO_INITIALIZED: u32 = 0x40;
const HEAP_ZERO_MEMORY: u32 = 8;
const NOT_ENOUGH_MEMORY: u32 = 8;

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessHeap() -> u64 {
    // SAFETY: `ntdll` rellena el campo antes de cargar esta DLL.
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

/// La memoria «movible» de Windows de 16 bits no se admite: el resultado siempre
/// es un puntero.
fn legacy_allocate(flags: u32, size: usize) -> *mut u8 {
    let zero = if flags & ZERO_INITIALIZED != 0 {
        HEAP_ZERO_MEMORY
    } else {
        0
    };
    // SAFETY: el montón es el del proceso.
    let block = unsafe { RtlAllocateHeap(GetProcessHeap(), zero, size) };
    if block.is_null() {
        fail(NOT_ENOUGH_MEMORY);
    }
    block
}

/// Devuelve nulo si todo va bien.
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
    // SAFETY: los punteros son válidos durante la llamada.
    let status = unsafe {
        NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut size, kind, protection)
    };
    if check(status) == 0 { 0 } else { base }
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
