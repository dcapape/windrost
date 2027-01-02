//! What all the DLLs and the programs without a C library need.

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

/// Lock between the threads of a process.
pub struct Lock<T> {
    raw: UnsafeCell<u64>,
    value: UnsafeCell<T>,
}

// SAFETY: the lock guarantees exclusive access, and any pointers stored inside belong to the whole
// process.
unsafe impl<T> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            raw: UnsafeCell::new(0),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: it is an initialized `SRWLOCK`.
        unsafe { RtlAcquireSRWLockExclusive(self.raw.get()) };
        Guard(self)
    }
}

impl<T: Default> Default for Lock<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

pub struct Guard<'a, T>(&'a Lock<T>);

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: having the guard implies holding the lock.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: having the guard implies holding the lock.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: this thread holds it.
        unsafe { RtlReleaseSRWLockExclusive(self.0.raw.get()) };
    }
}

/// The process heap as Rust's allocator.
pub struct ProcessHeap;

pub fn process_heap() -> u64 {
    // SAFETY: `ntdll` fills in the field before loading any DLL.
    unsafe { (*RtlGetCurrentPeb()).process_heap }
}

/// Alignment of the heap blocks.
const HEAP_ALIGNMENT: usize = 16;

// SAFETY: `ntdll` returns disjoint blocks, aligned to 16 bytes. For larger alignment, extra is
// requested and the original address is stored just before.
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() <= HEAP_ALIGNMENT {
            return unsafe { RtlAllocateHeap(process_heap(), 0, layout.size()) };
        }
        unsafe {
            let block = RtlAllocateHeap(process_heap(), 0, layout.size() + layout.align());
            if block.is_null() {
                return block;
            }
            // There is always room: the block was already aligned to 16.
            let aligned = block.add(layout.align() - block.addr() % layout.align());
            aligned.cast::<*mut u8>().sub(1).write(block);
            aligned
        }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        unsafe {
            let block = match layout.align() {
                ..=HEAP_ALIGNMENT => block,
                _ => block.cast::<*mut u8>().sub(1).read(),
            };
            RtlFreeHeap(process_heap(), 0, block);
        }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if layout.align() <= HEAP_ALIGNMENT {
            return unsafe { RtlReAllocateHeap(process_heap(), 0, block, size) };
        }
        unsafe {
            let new = self.alloc(Layout::from_size_align_unchecked(size, layout.align()));
            if !new.is_null() {
                new.copy_from_nonoverlapping(block, size.min(layout.size()));
                self.dealloc(block, layout);
            }
            new
        }
    }
}

/// Everything Rust asks of a DLL without its standard library.
#[macro_export]
macro_rules! runtime {
    () => {
        $crate::runtime!(|_| ());
    };
    // With what to do with the reason before terminating.
    ($tell:expr) => {
        $crate::crt!();

        #[global_allocator]
        static ALLOCATOR: $crate::user::ProcessHeap = $crate::user::ProcessHeap;

        // `alloc` comes compiled to be able to unwind the stack and mentions these symbols,
        // although here a panic terminates the process. In assembly they do not appear among the
        // exported functions. If a program's exception crosses one of those functions, the first
        // one makes the search continue.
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
        fn panic(info: &core::panic::PanicInfo) -> ! {
            let tell: fn(&core::panic::PanicInfo) = $tell;
            tell(info);
            // SAFETY: it is the Windows way of terminating on the spot (`__fastfail`).
            unsafe { core::arch::asm!("int 0x29", in("ecx") 7, options(noreturn)) }
        }
    };
}

/// Exports functions with the fixed number they have on Windows, by which many programs look them
/// up. `no_mangle` does not allow choosing it, so a jump to each one is exported.
#[macro_export]
macro_rules! numbered {
    ($($name:ident: $function:path = $number:literal;)*) => { $(
        core::arch::global_asm!(
            concat!(".globl numbered_", stringify!($name)),
            concat!("numbered_", stringify!($name), ": jmp {}"),
            ".section .drectve,\"yn\"",
            concat!(".ascii \" -export:", stringify!($name), "=numbered_", stringify!($name),
                ",@", $number, "\""),
            ".text",
            sym $function,
        );
    )* };
}

/// Exports, with their number, functions that another DLL has. Whoever asks for them gets those of
/// the other one directly, as on Windows.
#[macro_export]
macro_rules! forwarded {
    ($library:literal: $($name:ident = $number:literal;)*) => { $(
        core::arch::global_asm!(
            ".section .drectve,\"yn\"",
            concat!(".ascii \" -export:", stringify!($name), "=", $library, ".", stringify!($name),
                ",@", $number, "\""),
            ".text",
        );
    )* };
}

/// The linker gives functions without a fixed number the ones that follow the highest of the fixed
/// ones. Here it is given one above those of Windows: otherwise, whoever looks up by number a
/// function that does not exist would find another one.
#[macro_export]
macro_rules! numbers_above {
    ($number:literal) => {
        core::arch::global_asm!(
            "numbers_above: ret",
            ".globl numbers_above",
            ".section .drectve,\"yn\"",
            concat!(
                ".ascii \" -export:mios_numbers=numbers_above,@",
                $number,
                "\""
            ),
            ".text",
        );
    };
}
