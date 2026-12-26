//! Lo que necesitan todas las DLL y los programas sin biblioteca de C.

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlAcquireSRWLockExclusive(lock: *mut u64);
    fn RtlReleaseSRWLockExclusive(lock: *mut u64);
    fn RtlGetCurrentPeb() -> *const crate::nt::Peb;
    fn RtlAllocateHeap(heap: u64, flags: u32, size: usize) -> *mut u8;
    fn RtlReAllocateHeap(heap: u64, flags: u32, block: *mut u8, size: usize) -> *mut u8;
    fn RtlFreeHeap(heap: u64, flags: u32, block: *mut u8) -> u8;
}

/// Cerrojo entre los hilos de un proceso.
pub struct Lock<T> {
    raw: UnsafeCell<u64>,
    value: UnsafeCell<T>,
}

// SAFETY: el cerrojo garantiza acceso exclusivo, y los punteros que se guarden
// dentro son de todo el proceso.
unsafe impl<T> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            raw: UnsafeCell::new(0),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: es un `SRWLOCK` inicializado.
        unsafe { RtlAcquireSRWLockExclusive(self.raw.get()) };
        Guard(self)
    }
}

pub struct Guard<'a, T>(&'a Lock<T>);

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: tener el guard implica tener el cerrojo.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: tener el guard implica tener el cerrojo.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: lo tiene este hilo.
        unsafe { RtlReleaseSRWLockExclusive(self.0.raw.get()) };
    }
}

/// El montón del proceso como asignador de Rust.
pub struct ProcessHeap;

pub fn process_heap() -> u64 {
    // SAFETY: `ntdll` rellena el campo antes de cargar ninguna DLL.
    unsafe { (*RtlGetCurrentPeb()).process_heap }
}

// SAFETY: `ntdll` devuelve bloques disjuntos, alineados a 16 bytes.
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() > 16 {
            return core::ptr::null_mut();
        }
        unsafe { RtlAllocateHeap(process_heap(), 0, layout.size()) }
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        unsafe { RtlFreeHeap(process_heap(), 0, block) };
    }

    unsafe fn realloc(&self, block: *mut u8, _: Layout, size: usize) -> *mut u8 {
        unsafe { RtlReAllocateHeap(process_heap(), 0, block, size) }
    }
}

/// Todo lo que pide Rust a una DLL sin su biblioteca estándar.
#[macro_export]
macro_rules! runtime {
    () => {
        #[global_allocator]
        static ALLOCATOR: $crate::user::ProcessHeap = $crate::user::ProcessHeap;

        // `alloc` viene compilada para poder desenrollar la pila y menciona estos
        // símbolos, aunque aquí un pánico termina el proceso. En ensamblador no
        // aparecen entre las funciones exportadas. Si una excepción de un programa
        // cruza una de esas funciones, la primera hace que siga buscando.
        core::arch::global_asm!(
            ".globl rust_eh_personality",
            ".globl _Unwind_Resume",
            "rust_eh_personality:",
            "mov eax, 1",
            "ret",
            "_Unwind_Resume:",
            "ud2"
        );

        #[panic_handler]
        fn panic(_: &core::panic::PanicInfo) -> ! {
            // SAFETY: es la forma de Windows de terminar en el acto (`__fastfail`).
            unsafe { core::arch::asm!("int 0x29", in("ecx") 7, options(noreturn)) }
        }
    };
}
