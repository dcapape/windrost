//! Programas de Windows para probar mi-os. No usan la biblioteca de C ni la de
//! Rust: solo las DLL del sistema que declara cada uno.

#![no_std]

// Aporta `memcpy` y compañía, que si no vendrían de la biblioteca de C.
pub use comun;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: termina el proceso con un error reconocible.
    unsafe { core::arch::asm!("int 0x29", in("ecx") 7, options(noreturn)) }
}
