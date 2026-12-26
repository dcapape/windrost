use core::arch::asm;

/// # Safety
/// Escribir en un puerto de E/S puede tener cualquier efecto en el hardware.
pub unsafe fn outb(port: u16, value: u8) {
    unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nostack, preserves_flags)) };
}

/// # Safety
/// Leer de un puerto de E/S puede cambiar el estado del dispositivo.
pub unsafe fn inb(port: u16) -> u8 {
    let value;
    unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nostack, preserves_flags)) };
    value
}
