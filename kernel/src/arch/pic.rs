//! Los dos 8259, por donde llegan las interrupciones del teclado y del ratón. Sus
//! peticiones pasan al APIC local por la patilla LINT0, como en un PC antiguo.

use super::port::{inb, outb};

/// Vector de la primera de las 16 líneas.
pub const FIRST: u8 = 0x30;
pub const LAST: u8 = FIRST + 15;

const MASTER: u16 = 0x20;
const SLAVE: u16 = 0xA0;
const CASCADE: u16 = 1 << 2;
const KEYBOARD: u16 = 1 << 1;
const MOUSE: u16 = 1 << 12;

/// Deja pasar solo las líneas del teclado y del ratón.
pub fn init() {
    let enabled = CASCADE | KEYBOARD | MOUSE;
    let sequence = [
        (MASTER, 0x11), // empieza la configuración, en cascada
        (SLAVE, 0x11),
        (MASTER + 1, FIRST),
        (SLAVE + 1, FIRST + 8),
        (MASTER + 1, 4), // el esclavo está en la línea 2
        (SLAVE + 1, 2),
        (MASTER + 1, 1), // modo 8086
        (SLAVE + 1, 1),
        (MASTER + 1, !enabled as u8),
        (SLAVE + 1, (!enabled >> 8) as u8),
    ];
    for (port, value) in sequence {
        // SAFETY: es la secuencia de arranque del 8259. La lectura del puerto 0x80,
        // que nadie usa, le da tiempo.
        unsafe {
            outb(port, value);
            inb(0x80);
        }
    }
}

/// Da por atendida la interrupción de un vector.
pub fn end_of_interrupt(vector: u8) {
    const IN_SERVICE: u8 = 0x0B;
    const END: u8 = 0x20;
    let line = vector - FIRST;
    let chip = if line < 8 { MASTER } else { SLAVE };
    // SAFETY: son las órdenes normales del 8259.
    unsafe {
        outb(chip, IN_SERVICE);
        // Las líneas 7 y 15 también se usan para interrupciones espurias.
        let spurious = line % 8 == 7 && inb(chip) & 0x80 == 0;
        if !spurious {
            outb(chip, END);
        }
        if chip == SLAVE {
            outb(MASTER, END);
        }
    }
}
