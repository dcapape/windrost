//! Apagar y reiniciar. Cómo se hace en cada máquina lo dicen las tablas ACPI del
//! firmware (especificación ACPI, capítulos 4, 5 y 7).

use crate::arch::cpu;
use crate::arch::port::{inb, inw, outb, outw};
use crate::memory::phys_to_virt;
use crate::{fs, limine, println, scheduler};
use comun::nt::{Status, power};
use core::arch::asm;
use core::slice;

/// Bits de los registros de control de energía.
const ACPI_MODE: u16 = 1;
const SLEEP_ENABLE: u16 = 1 << 13;
const SLEEP_TYPE_SHIFT: u16 = 10;
const SLEEP_TYPE: u16 = 0b111 << SLEEP_TYPE_SHIFT;

/// Lo que se espera a que la máquina haga caso.
const PATIENCE_MS: u64 = 3000;

/// Deja el disco al día y apaga o reinicia. Solo vuelve si no ha podido guardar.
pub fn shut_down(action: u32) -> Result<Status, Status> {
    if action > power::OFF {
        return Err(Status::INVALID_PARAMETER);
    }
    fs::shut_down()?;
    if action == power::REBOOT {
        println!("Reiniciando.");
        restart();
    } else {
        println!("Apagando.");
        turn_off();
    }
    println!("La máquina no hace caso. Ya puedes apagarla: el disco está guardado.");
    cpu::halt()
}

/// Una tabla del firmware.
#[derive(Clone, Copy)]
struct Table(&'static [u8]);

impl Table {
    /// # Safety
    /// Debe ser la dirección física de una tabla ACPI.
    unsafe fn at(address: u64) -> Self {
        const HEADER: usize = 36;
        let start: *const u8 = phys_to_virt(address);
        // SAFETY: Limine deja accesibles todas las tablas, y nadie las cambia. La
        // longitud va en la cabecera.
        unsafe {
            let length = start.add(4).cast::<u32>().read_unaligned() as usize;
            Self(slice::from_raw_parts(start, length.max(HEADER)))
        }
    }

    /// Un número de hasta ocho bytes; cero si la tabla es de una versión sin él.
    fn number(self, at: usize, size: usize) -> u64 {
        let bytes = self.0.get(at..at + size).unwrap_or_default();
        bytes.iter().rev().fold(0, |n, &byte| n << 8 | byte as u64)
    }

    fn is(self, signature: &[u8; 4]) -> bool {
        self.0.starts_with(signature)
    }

    /// Las tablas a las que apunta la principal, con direcciones de `size` bytes.
    fn children(self, size: usize) -> impl Iterator<Item = Table> {
        const FIRST: usize = 36;
        (FIRST..=self.0.len() - size)
            .step_by(size)
            .map(move |at| self.number(at, size))
            .filter(|&address| address != 0)
            // SAFETY: son direcciones de tablas.
            .map(|address| unsafe { Table::at(address) })
    }
}

/// La tabla que describe el hardware fijo: `FADT`.
fn hardware() -> Option<Table> {
    let pointer = limine::acpi()?;
    // SAFETY: la da Limine. Desde la revisión 2 mide 36 bytes.
    let (short, long) = unsafe {
        let short = pointer.add(16).cast::<u32>().read_unaligned();
        let long = match *pointer.add(15) {
            0 | 1 => 0,
            _ => pointer.add(24).cast::<u64>().read_unaligned(),
        };
        (short, long)
    };
    let (address, size) = match long {
        0 => (short as u64, 4),
        _ => (long, 8),
    };
    if address == 0 {
        return None;
    }
    // SAFETY: es la tabla principal.
    let root = unsafe { Table::at(address) };
    root.children(size).find(|table| table.is(b"FACP"))
}

/// Valores que apagan la máquina, uno para cada registro de control. Están en el
/// paquete `_S5_`, dentro del código de la tabla `DSDT`, que no se interpreta: es
/// siempre una constante.
fn off_types(hardware: Table) -> Option<[u16; 2]> {
    const NAME: u8 = 0x08;
    const PACKAGE: u8 = 0x12;
    const BYTE: u8 = 0x0A;
    let address = match hardware.number(140, 8) {
        0 => hardware.number(40, 4),
        long => long,
    };
    if address == 0 {
        return None;
    }
    // SAFETY: es la dirección de la `DSDT`.
    let code = unsafe { Table::at(address) }.0;
    let mut places = code.windows(4).enumerate().filter(|(_, w)| *w == b"_S5_");
    places.find_map(|(at, _)| {
        // El nombre puede llevar delante la barra de la raíz.
        if !matches!(code[..at], [.., NAME] | [.., NAME, b'\\']) {
            return None;
        }
        let [PACKAGE, length, rest @ ..] = &code[at + 4..] else {
            return None;
        };
        // Los dos bits altos dicen cuántos bytes más ocupa la longitud; después va el
        // número de elementos.
        let mut rest = rest.get((length >> 6) as usize + 1..)?;
        let mut next = || {
            let (value, used) = match *rest {
                [BYTE, value, ..] => (value, 2),
                [value @ 0..=1, ..] => (value, 1),
                _ => return None,
            };
            rest = &rest[used..];
            Some(value as u16)
        };
        Some([next()?, next()?])
    })
}

/// Apaga por ACPI. Si vuelve, es que no se ha podido.
fn turn_off() {
    let Some(hardware) = hardware() else { return };
    let Some(types) = off_types(hardware) else {
        return;
    };
    let ports = [64, 68].map(|at| hardware.number(at, 4) as u16);
    if ports[0] == 0 {
        return;
    }
    // SAFETY: son los puertos que da el firmware, usados como manda la especificación.
    unsafe {
        let (command, enable) = (hardware.number(48, 4) as u16, hardware.number(52, 1) as u8);
        if command != 0 && enable != 0 && inw(ports[0]) & ACPI_MODE == 0 {
            // Hasta ahora la energía la llevaba el firmware.
            outb(command, enable);
            wait_until(|| inw(ports[0]) & ACPI_MODE != 0);
        }
        for (port, kind) in ports.into_iter().zip(types) {
            if port != 0 {
                let rest = inw(port) & !(SLEEP_TYPE | SLEEP_ENABLE);
                outw(
                    port,
                    rest | kind << SLEEP_TYPE_SHIFT & SLEEP_TYPE | SLEEP_ENABLE,
                );
            }
        }
    }
    scheduler::sleep_ms(PATIENCE_MS);
}

/// Reinicia con lo que haya: el registro de ACPI, el controlador del teclado o, si
/// nada responde, un fallo que la CPU no puede atender.
fn restart() {
    const HAS_RESET: u64 = 1 << 10;
    const IN_PORTS: u64 = 1;
    const KEYBOARD: u16 = 0x64;
    const PULSE_RESET: u8 = 0xFE;
    if let Some(table) = hardware()
        && table.number(112, 4) & HAS_RESET != 0
        && table.number(116, 1) == IN_PORTS
    {
        // SAFETY: es el puerto que da el firmware para esto.
        unsafe { outb(table.number(120, 8) as u16, table.number(128, 1) as u8) };
        scheduler::sleep_ms(PATIENCE_MS);
    }
    // SAFETY: el controlador del teclado también maneja la línea de reinicio.
    unsafe {
        wait_until(|| inb(KEYBOARD) & 2 == 0);
        outb(KEYBOARD, PULSE_RESET);
    }
    scheduler::sleep_ms(PATIENCE_MS);
    cpu::disable_interrupts();
    let nothing = [0u8; 10];
    // SAFETY: sin tabla de interrupciones, la siguiente detiene la CPU y la reinicia.
    unsafe { asm!("lidt [{}]", "int3", in(reg) &nothing) };
}

fn wait_until(ready: impl Fn() -> bool) {
    let limit = scheduler::deadline(PATIENCE_MS);
    while !ready() && scheduler::ticks() < limit {
        core::hint::spin_loop();
    }
}
