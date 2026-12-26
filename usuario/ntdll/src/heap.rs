//! Montón del proceso. Delante de cada bloque va su tamaño, porque quien libera
//! no lo indica.
//!
//! Los bloques pequeños se reutilizan por tamaños, los medianos salen de una lista
//! de huecos y los grandes se piden directamente al núcleo.

use crate::sync::Lock;
use crate::syscalls::{NtAllocateVirtualMemory, NtFreeVirtualMemory};
use comun::holes::{HoleList, UNIT};
use comun::nt::{CURRENT_PROCESS, memory};
use core::alloc::{GlobalAlloc, Layout};
use core::ptr;

const ZERO_MEMORY: u32 = 8;
const IN_PLACE_ONLY: u32 = 0x10;
const GROWTH: usize = 1024 * 1024;
const HEADER: usize = UNIT;
/// Distinguen un bloque válido de cualquier otra cosa.
const IN_USE: usize = 0x4F_434F_4C42;
const IN_USE_LARGE: usize = 0x4C_434F_4C42;
/// Tamaños, con la cabecera, hasta los que se usa cada método.
const SMALL: usize = 1024;
const LARGE: usize = 512 * 1024;

struct Heap {
    holes: HoleList,
    /// Bloques libres de cada tamaño pequeño, enlazados entre sí.
    small: [*mut u8; SMALL / UNIT + 1],
}

static HEAP: Lock<Heap> = Lock::new(Heap {
    holes: HoleList::new(),
    small: [ptr::null_mut(); SMALL / UNIT + 1],
});

/// Identificador del único montón que hay.
pub fn handle() -> u64 {
    &raw const HEAP as u64
}

fn block_size(size: usize) -> Option<usize> {
    size.checked_add(HEADER)?.checked_next_multiple_of(UNIT)
}

/// Memoria nueva del núcleo, llena de ceros.
fn map(size: usize) -> Option<(usize, usize)> {
    let (mut base, mut length) = (0, size as u64);
    let kind = memory::RESERVE | memory::COMMIT;
    // SAFETY: los punteros son válidos durante la llamada.
    let status = unsafe {
        NtAllocateVirtualMemory(
            CURRENT_PROCESS,
            &mut base,
            0,
            &mut length,
            kind,
            memory::READ_WRITE,
        )
    };
    status
        .is_success()
        .then_some((base as usize, length as usize))
}

impl Heap {
    fn take(&mut self, total: usize) -> *mut u8 {
        if total <= SMALL {
            let first = &mut self.small[total / UNIT];
            if !first.is_null() {
                let block = *first;
                // SAFETY: un bloque libre empieza con el puntero al siguiente.
                *first = unsafe { *block.cast::<*mut u8>() };
                return block;
            }
        }
        let block = self.holes.take(total, UNIT);
        if !block.is_null() {
            return block;
        }
        // Con poca memoria, se conforma con lo justo.
        let Some((base, length)) = map(total.max(GROWTH)).or_else(|| map(total)) else {
            return ptr::null_mut();
        };
        // SAFETY: la memoria nueva no la usa nadie.
        unsafe { self.holes.insert(base, length) };
        self.holes.take(total, UNIT)
    }

    unsafe fn give(&mut self, block: *mut u8, total: usize) {
        unsafe {
            if total <= SMALL {
                let first = &mut self.small[total / UNIT];
                block.cast::<*mut u8>().write(*first);
                *first = block;
            } else {
                self.holes.insert(block as usize, total);
            }
        }
    }
}

pub fn allocate(size: usize) -> *mut u8 {
    let Some(total) = block_size(size) else {
        return ptr::null_mut();
    };
    let (block, mark) = if total >= LARGE {
        let mapped = map(total).map_or(ptr::null_mut(), |(base, _)| base as *mut u8);
        (mapped, IN_USE_LARGE)
    } else {
        (HEAP.lock().take(total), IN_USE)
    };
    if block.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: el bloque empieza con sitio para la cabecera.
    unsafe {
        block.cast::<[usize; 2]>().write([size, mark]);
        block.add(HEADER)
    }
}

/// Cabecera de un bloque en uso.
unsafe fn header(block: *mut u8) -> *mut [usize; 2] {
    let header = unsafe { block.sub(HEADER) }.cast::<[usize; 2]>();
    let mark = unsafe { (*header)[1] };
    assert!(mark == IN_USE || mark == IN_USE_LARGE, "bloque no válido");
    header
}

pub unsafe fn free(block: *mut u8) {
    unsafe {
        let header = header(block);
        let total = block_size((*header)[0]).expect("bloque dañado");
        let is_large = (*header)[1] == IN_USE_LARGE;
        (*header)[1] = 0;
        // SAFETY: el bloque salió de `allocate` con ese tamaño.
        if is_large {
            let (mut base, mut size) = (header as u64, 0);
            NtFreeVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, memory::RELEASE);
        } else {
            HEAP.lock().give(header.cast(), total);
        }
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
        let header = header(block);
        let old_size = (*header)[0];
        // Si ocupa lo mismo, basta con anotar el tamaño.
        if block_size(old_size) == block_size(size) {
            (*header)[0] = size;
            if flags & ZERO_MEMORY != 0 && size > old_size {
                block.add(old_size).write_bytes(0, size - old_size);
            }
            return block;
        }
        if flags & IN_PLACE_ONLY != 0 {
            return ptr::null_mut();
        }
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
