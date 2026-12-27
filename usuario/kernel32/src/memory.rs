use crate::native::*;
use crate::{Bool, TRUE, check, error, fail};
use comun::nt::{CURRENT_PROCESS, MemoryBasicInformation, Status, memory};

const ZERO_INITIALIZED: u32 = 0x40;
const HEAP_ZERO_MEMORY: u32 = 8;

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
        fail(error::NOT_ENOUGH_MEMORY);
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

/// Las cachés de instrucciones y datos son coherentes en x86.
#[unsafe(no_mangle)]
pub extern "system" fn FlushInstructionCache(_process: u64, _address: u64, _size: usize) -> Bool {
    TRUE
}

/// Todos los montones son el del proceso.
#[unsafe(no_mangle)]
pub extern "system" fn HeapCreate(_flags: u32, _initial: usize, _maximum: usize) -> u64 {
    GetProcessHeap()
}

/// Lo que quede sin liberar se devuelve al terminar el proceso.
#[unsafe(no_mangle)]
pub extern "system" fn HeapDestroy(_heap: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn HeapSetInformation(_: u64, _: u32, _: u64, _: usize) -> Bool {
    TRUE
}

/// No hay páginas grandes.
#[unsafe(no_mangle)]
pub extern "system" fn GetLargePageMinimum() -> usize {
    0
}

/// Solo se puede preguntar de qué tipo es el montón. Los bloques pequeños se reutilizan
/// por tamaños, como en el de Windows de baja fragmentación.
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

/// El montón no sabe enumerar sus bloques.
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

/// Cambia el tamaño, o reserva si no había bloque.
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
