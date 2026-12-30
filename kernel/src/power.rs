//! Powering off and rebooting. How it is done on each machine is told by the ACPI tables of the
//! firmware (ACPI specification, chapters 4, 5 and 7).

use crate::arch::cpu;
use crate::arch::port::{inb, inw, outb, outw};
use crate::memory::phys_to_virt;
use crate::{fs, limine, println, scheduler, sound};
use comun::nt::{Status, power};
use core::arch::asm;
use core::slice;

/// Bits of the power control registers.
const ACPI_MODE: u16 = 1;
const SLEEP_ENABLE: u16 = 1 << 13;
const SLEEP_TYPE_SHIFT: u16 = 10;
const SLEEP_TYPE: u16 = 0b111 << SLEEP_TYPE_SHIFT;

/// How long to wait for the machine to respond.
const PATIENCE_MS: u64 = 3000;

/// Brings the disk up to date and powers off or reboots. It only returns if it could not save.
pub fn shut_down(action: u32) -> Result<Status, Status> {
    if action > power::OFF {
        return Err(Status::INVALID_PARAMETER);
    }
    sound::save();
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

/// A firmware table.
#[derive(Clone, Copy)]
struct Table(&'static [u8]);

impl Table {
    /// # Safety
    /// It must be the physical address of an ACPI table.
    unsafe fn at(address: u64) -> Self {
        const HEADER: usize = 36;
        let start: *const u8 = phys_to_virt(address);
        // SAFETY: Limine leaves all the tables accessible, and nobody changes them. The length is
        // in the header.
        unsafe {
            let length = start.add(4).cast::<u32>().read_unaligned() as usize;
            Self(slice::from_raw_parts(start, length.max(HEADER)))
        }
    }

    /// A number of up to eight bytes; zero if the table is of a version without it.
    fn number(self, at: usize, size: usize) -> u64 {
        let bytes = self.0.get(at..at + size).unwrap_or_default();
        bytes.iter().rev().fold(0, |n, &byte| n << 8 | byte as u64)
    }

    fn is(self, signature: &[u8; 4]) -> bool {
        self.0.starts_with(signature)
    }

    /// The tables that the main one points to, with addresses of `size` bytes.
    fn children(self, size: usize) -> impl Iterator<Item = Table> {
        const FIRST: usize = 36;
        (FIRST..=self.0.len() - size)
            .step_by(size)
            .map(move |at| self.number(at, size))
            .filter(|&address| address != 0)
            // SAFETY: they are addresses of tables.
            .map(|address| unsafe { Table::at(address) })
    }
}

/// The table that describes the fixed hardware: `FADT`.
fn hardware() -> Option<Table> {
    let pointer = limine::acpi()?;
    // SAFETY: Limine provides it. From revision 2 on it is 36 bytes long.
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
    // SAFETY: it is the main table.
    let root = unsafe { Table::at(address) };
    root.children(size).find(|table| table.is(b"FACP"))
}

/// Values that power the machine off, one for each control register. They are in the `_S5_`
/// package, inside the code of the `DSDT` table, which is not interpreted: it is always a constant.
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
    // SAFETY: it is the address of the `DSDT`.
    let code = unsafe { Table::at(address) }.0;
    let mut places = code.windows(4).enumerate().filter(|(_, w)| *w == b"_S5_");
    places.find_map(|(at, _)| {
        // The name may be preceded by the root backslash.
        if !matches!(code[..at], [.., NAME] | [.., NAME, b'\\']) {
            return None;
        }
        let [PACKAGE, length, rest @ ..] = &code[at + 4..] else {
            return None;
        };
        // The two high bits tell how many more bytes the length takes up; then comes the number of
        // elements.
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

/// Powers off through ACPI. If it returns, it was not possible.
fn turn_off() {
    let Some(hardware) = hardware() else { return };
    let Some(types) = off_types(hardware) else {
        return;
    };
    let ports = [64, 68].map(|at| hardware.number(at, 4) as u16);
    if ports[0] == 0 {
        return;
    }
    // SAFETY: they are the ports given by the firmware, used as the specification requires.
    unsafe {
        let (command, enable) = (hardware.number(48, 4) as u16, hardware.number(52, 1) as u8);
        if command != 0 && enable != 0 && inw(ports[0]) & ACPI_MODE == 0 {
            // Until now the firmware was in charge of power.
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

/// Reboots with whatever there is: the ACPI register, the keyboard controller or, if nothing
/// responds, a fault that the CPU cannot handle.
fn restart() {
    const HAS_RESET: u64 = 1 << 10;
    const IN_PORTS: u64 = 1;
    const KEYBOARD: u16 = 0x64;
    const PULSE_RESET: u8 = 0xFE;
    if let Some(table) = hardware()
        && table.number(112, 4) & HAS_RESET != 0
        && table.number(116, 1) == IN_PORTS
    {
        // SAFETY: it is the port that the firmware gives for this.
        unsafe { outb(table.number(120, 8) as u16, table.number(128, 1) as u8) };
        scheduler::sleep_ms(PATIENCE_MS);
    }
    // SAFETY: the keyboard controller also drives the reset line.
    unsafe {
        wait_until(|| inb(KEYBOARD) & 2 == 0);
        outb(KEYBOARD, PULSE_RESET);
    }
    scheduler::sleep_ms(PATIENCE_MS);
    cpu::disable_interrupts();
    let nothing = [0u8; 10];
    // SAFETY: without an interrupt table, the next one stops the CPU and resets it.
    unsafe { asm!("lidt [{}]", "int3", in(reg) &nothing) };
}

fn wait_until(ready: impl Fn() -> bool) {
    let limit = scheduler::deadline(PATIENCE_MS);
    while !ready() && scheduler::ticks() < limit {
        core::hint::spin_loop();
    }
}
