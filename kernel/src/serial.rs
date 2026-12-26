//! Puerto serie COM1 (UART 16550). VirtualBox lo vuelca a un archivo.

use crate::arch::port::{inb, outb};
use core::sync::atomic::{AtomicBool, Ordering};

const COM1: u16 = 0x3F8;
const TRANSMIT_EMPTY: u8 = 1 << 5;

static PRESENT: AtomicBool = AtomicBool::new(false);

pub fn init() {
    // SAFETY: secuencia de inicio estándar de un 16550 en la dirección fija de COM1.
    unsafe {
        outb(COM1 + 1, 0x00); // sin interrupciones
        outb(COM1 + 3, 0x80); // acceso al divisor
        outb(COM1, 0x01); // 115200 baudios
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x03); // 8 bits, sin paridad, 1 de parada
        outb(COM1 + 2, 0xC7); // FIFO activada y vacía
        outb(COM1 + 4, 0x0F); // DTR, RTS y salidas auxiliares
        // El registro de pruebas devuelve lo escrito solo si hay un puerto.
        outb(COM1 + 7, 0xAE);
        if inb(COM1 + 7) != 0xAE {
            return;
        }
    }
    PRESENT.store(true, Ordering::Relaxed);
}

pub fn write_str(s: &str) {
    if !PRESENT.load(Ordering::Relaxed) {
        return;
    }
    for byte in s.bytes() {
        // SAFETY: `init` ha comprobado que el puerto existe.
        unsafe {
            while inb(COM1 + 5) & TRANSMIT_EMPTY == 0 {
                core::hint::spin_loop();
            }
            outb(COM1, byte);
        }
    }
}
