//! Reserva de memoria, sobre el montón del proceso.

use crate::errno::{self, ENOMEM, ERANGE};
use comun::user::process_heap;
use core::ptr;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlAllocateHeap(heap: u64, flags: u32, size: usize) -> *mut u8;
    fn RtlReAllocateHeap(heap: u64, flags: u32, block: *mut u8, size: usize) -> *mut u8;
    fn RtlFreeHeap(heap: u64, flags: u32, block: *mut u8) -> u8;
}

const ZERO: u32 = 8;
const IN_PLACE: u32 = 0x10;

fn checked(block: *mut u8) -> *mut u8 {
    if block.is_null() {
        errno::set(ENOMEM);
    }
    block
}

#[unsafe(no_mangle)]
pub extern "C" fn malloc(size: usize) -> *mut u8 {
    // SAFETY: no tiene requisitos.
    checked(unsafe { RtlAllocateHeap(process_heap(), 0, size) })
}

#[unsafe(no_mangle)]
pub extern "C" fn calloc(count: usize, size: usize) -> *mut u8 {
    let total = count.checked_mul(size);
    // SAFETY: no tiene requisitos.
    checked(total.map_or(ptr::null_mut(), |total| unsafe {
        RtlAllocateHeap(process_heap(), ZERO, total)
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn realloc(block: *mut u8, size: usize) -> *mut u8 {
    if block.is_null() {
        return malloc(size);
    }
    if size == 0 {
        unsafe { free(block) };
        return ptr::null_mut();
    }
    checked(unsafe { RtlReAllocateHeap(process_heap(), 0, block, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _recalloc(block: *mut u8, count: usize, size: usize) -> *mut u8 {
    let Some(total) = count.checked_mul(size) else {
        return checked(ptr::null_mut());
    };
    if block.is_null() {
        return calloc(count, size);
    }
    checked(unsafe { RtlReAllocateHeap(process_heap(), ZERO, block, total) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _expand(block: *mut u8, size: usize) -> *mut u8 {
    unsafe { RtlReAllocateHeap(process_heap(), IN_PLACE, block, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(block: *mut u8) {
    if !block.is_null() {
        unsafe { RtlFreeHeap(process_heap(), 0, block) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _msize(block: *mut u8) -> usize {
    unsafe { crate::sys::HeapSize(process_heap(), 0, block) }
}

/// Delante del bloque alineado se guarda la dirección del bloque real.
#[unsafe(no_mangle)]
pub extern "C" fn _aligned_offset_malloc(size: usize, align: usize, offset: usize) -> *mut u8 {
    let align = align.max(8);
    if !align.is_power_of_two() {
        errno::set(errno::EINVAL);
        return ptr::null_mut();
    }
    let Some(total) = size.checked_add(align + 8) else {
        return checked(ptr::null_mut());
    };
    let block = malloc(total);
    if block.is_null() {
        return block;
    }
    let address = (block as usize + 8 + offset).next_multiple_of(align) - offset;
    let aligned = address as *mut u8;
    // SAFETY: hay ocho bytes propios delante.
    unsafe { aligned.sub(8).cast::<*mut u8>().write_unaligned(block) };
    aligned
}

#[unsafe(no_mangle)]
pub extern "C" fn _aligned_malloc(size: usize, align: usize) -> *mut u8 {
    _aligned_offset_malloc(size, align, 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _aligned_free(block: *mut u8) {
    if !block.is_null() {
        unsafe { free(block.sub(8).cast::<*mut u8>().read_unaligned()) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _aligned_realloc(block: *mut u8, size: usize, align: usize) -> *mut u8 {
    if block.is_null() {
        return _aligned_malloc(size, align);
    }
    unsafe {
        if size == 0 {
            _aligned_free(block);
            return ptr::null_mut();
        }
        let real = block.sub(8).cast::<*mut u8>().read_unaligned();
        let old = _msize(real) - (block as usize - real as usize);
        let new = _aligned_malloc(size, align);
        if !new.is_null() {
            new.copy_from_nonoverlapping(block, old.min(size));
            _aligned_free(block);
        }
        new
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_new_mode(_mode: i32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _callnewh(_size: usize) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy_s(to: *mut u8, room: usize, from: *const u8, count: usize) -> i32 {
    unsafe { memmove_s(to, room, from, count) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove_s(to: *mut u8, room: usize, from: *const u8, count: usize) -> i32 {
    if count == 0 {
        return 0;
    }
    if to.is_null() || from.is_null() {
        errno::set(errno::EINVAL);
        return errno::EINVAL;
    }
    if count > room {
        unsafe { to.write_bytes(0, room) };
        errno::set(ERANGE);
        return ERANGE;
    }
    unsafe { to.copy_from(from, count) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _memccpy(
    to: *mut u8,
    from: *const u8,
    stop: i32,
    count: usize,
) -> *mut u8 {
    for i in 0..count {
        unsafe {
            *to.add(i) = *from.add(i);
            if *from.add(i) == stop as u8 {
                return to.add(i + 1);
            }
        }
    }
    ptr::null_mut()
}

// Las versiones que no avisan a nadie cuando falta memoria: aquí ninguna avisa.

#[unsafe(no_mangle)]
pub extern "C" fn _malloc_base(size: usize) -> *mut u8 {
    malloc(size)
}

#[unsafe(no_mangle)]
pub extern "C" fn _calloc_base(count: usize, size: usize) -> *mut u8 {
    calloc(count, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _realloc_base(block: *mut u8, size: usize) -> *mut u8 {
    unsafe { realloc(block, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _free_base(block: *mut u8) {
    unsafe { free(block) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_heap_handle() -> u64 {
    process_heap()
}

/// `_HEAPOK`.
#[unsafe(no_mangle)]
pub extern "C" fn _heapchk() -> i32 {
    -2
}

#[unsafe(no_mangle)]
pub extern "C" fn _heapmin() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_new_handler(_handler: u64) -> u64 {
    0
}

/// En unidades de dos bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wmemcpy_s(to: *mut u8, room: usize, from: *const u8, count: usize) -> i32 {
    unsafe { memcpy_s(to, room.saturating_mul(2), from, count.saturating_mul(2)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wmemmove_s(
    to: *mut u8,
    room: usize,
    from: *const u8,
    count: usize,
) -> i32 {
    unsafe { memmove_s(to, room.saturating_mul(2), from, count.saturating_mul(2)) }
}
