//! Montón del proceso. Delante de cada bloque va su tamaño, porque quien libera
//! no lo indica.

use crate::syscalls::NtAllocateVirtualMemory;
use comun::holes::{HoleList, UNIT};
use comun::nt::{CURRENT_PROCESS, memory};
use core::alloc::{GlobalAlloc, Layout};
use core::ptr;

const ZERO_MEMORY: u32 = 8;
const GROWTH: usize = 256 * 1024;
const HEADER: usize = UNIT;
const IN_USE: usize = 0x4F_434F_4C42; // «BLOCO»: distingue un bloque válido

static mut HOLES: HoleList = HoleList::new();

/// Identificador del único montón que hay.
pub fn handle() -> u64 {
    &raw const HOLES as u64
}

fn block_size(size: usize) -> Option<usize> {
    size.checked_add(HEADER)?.checked_next_multiple_of(UNIT)
}

fn allocate(size: usize) -> *mut u8 {
    let Some(total) = block_size(size) else {
        return ptr::null_mut();
    };
    // SAFETY: el proceso tiene un solo hilo, y la referencia no sale de aquí.
    let holes = &raw mut HOLES;
    let holes = unsafe { &mut *holes };
    let mut block = holes.take(total, UNIT);
    if block.is_null() {
        let (mut base, mut length) = (0, total.max(GROWTH) as u64);
        let kind = memory::RESERVE | memory::COMMIT;
        // SAFETY: los punteros son válidos, y la memoria nueva no la usa nadie.
        unsafe {
            let status = NtAllocateVirtualMemory(
                CURRENT_PROCESS,
                &mut base,
                0,
                &mut length,
                kind,
                memory::READ_WRITE,
            );
            if !status.is_success() {
                return ptr::null_mut();
            }
            holes.insert(base as usize, length as usize);
        }
        block = holes.take(total, UNIT);
    }
    // SAFETY: el bloque empieza con sitio para la cabecera.
    unsafe {
        block.cast::<[usize; 2]>().write([size, IN_USE]);
        block.add(HEADER)
    }
}

/// Cabecera de un bloque en uso.
unsafe fn header(block: *mut u8) -> *mut [usize; 2] {
    let header = unsafe { block.sub(HEADER) }.cast::<[usize; 2]>();
    assert!(unsafe { (*header)[1] } == IN_USE, "bloque no válido");
    header
}

unsafe fn free(block: *mut u8) {
    unsafe {
        let header = header(block);
        let total = block_size((*header)[0]).expect("bloque dañado");
        (*header)[1] = 0;
        // SAFETY: el bloque salió de `allocate` con ese tamaño.
        let holes = &raw mut HOLES;
        (*holes).insert(header as usize, total);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAllocateHeap(_heap: u64, flags: u32, size: usize) -> *mut u8 {
    let block = allocate(size);
    if !block.is_null() && flags & ZERO_MEMORY != 0 {
        unsafe { block.write_bytes(0, size) };
    }
    block
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeHeap(_heap: u64, _flags: u32, block: *mut u8) -> u8 {
    if !block.is_null() {
        unsafe { free(block) };
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReAllocateHeap(
    heap: u64,
    flags: u32,
    block: *mut u8,
    size: usize,
) -> *mut u8 {
    unsafe {
        let old_size = (*header(block))[0];
        let new = RtlAllocateHeap(heap, flags, size);
        if !new.is_null() {
            new.copy_from_nonoverlapping(block, old_size.min(size));
            free(block);
        }
        new
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSizeHeap(_heap: u64, _flags: u32, block: *mut u8) -> usize {
    unsafe { (*header(block))[0] }
}

struct ProcessHeap;

#[global_allocator]
static ALLOCATOR: ProcessHeap = ProcessHeap;

// SAFETY: devuelve bloques disjuntos, alineados a 16 bytes.
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() > UNIT {
            return ptr::null_mut();
        }
        allocate(layout.size())
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        unsafe { free(block) };
    }
}
