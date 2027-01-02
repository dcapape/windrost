//! Powering off and rebooting, and the power button. How it is done on each machine is told by the
//! ACPI tables of the firmware (ACPI specification, chapters 4, 5 and 7).
//!
//! Programs are asked first, and told: a thread of its own takes care of it, because whoever asks
//! for it may be one of those that have to answer.

use crate::arch::cpu;
use crate::arch::port::{inb, inw, outb, outw};
use crate::inventory;
use crate::memory::phys_to_virt;
use crate::scheduler::WaitFor;
use crate::{fs, kept, limine, println, process, scheduler, window};
use alloc::format;
use alloc::string::String;
use comun::device::kind;
use comun::nt::{Status, power};
use core::arch::asm;
use core::slice;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

/// Bits of the power control registers.
const ACPI_MODE: u16 = 1;
const SLEEP_ENABLE: u16 = 1 << 13;
const SLEEP_TYPE_SHIFT: u16 = 10;
const SLEEP_TYPE: u16 = 0b111 << SLEEP_TYPE_SHIFT;

/// How long to wait for the machine to respond.
const PATIENCE_MS: u64 = 3000;

/// What has been asked for and nobody has handled yet.
static ORDER: AtomicU32 = AtomicU32::new(NOTHING);
const NOTHING: u32 = u32::MAX;
/// Next to the action: without asking the programs.
const FORCED: u32 = 1 << 8;
/// From when it is asked for until it is done or someone refuses.
static ENDING: AtomicBool = AtomicBool::new(false);

fn order_key() -> usize {
    ORDER.as_ptr() as usize
}

fn ending_key() -> usize {
    ENDING.as_ptr() as usize
}

/// Asks for the machine to be powered off or rebooted, and returns. With `forced`, the programs are
/// told but cannot refuse, not even if they were already being asked.
pub fn order(action: u32, forced: bool) -> Result<(), Status> {
    if action > power::SIGN_OUT {
        return Err(Status::INVALID_PARAMETER);
    }
    ENDING.store(true, SeqCst);
    ORDER.store(action | if forced { FORCED } else { 0 }, SeqCst);
    scheduler::wake(order_key());
    Ok(())
}

/// The machine is about to be turned off, or its programs are being asked.
pub fn is_ending() -> bool {
    ENDING.load(SeqCst)
}

/// If the machine is about to be turned off, waits. It only returns if in the end it is not.
pub fn wait_if_ending() {
    while is_ending() {
        scheduler::block_while(ending_key(), is_ending);
    }
}

/// The power button, when it is one of those of the fixed hardware.
struct Button {
    /// The status registers: one or two.
    ports: [u16; 2],
    /// The tick at which it was last pressed.
    pressed: Option<u64>,
}

impl Button {
    const PRESSED: u16 = 1 << 8;

    fn find() -> Option<Self> {
        const IS_NOT_FIXED: u64 = 1 << 4;
        let hardware = hardware()?;
        if hardware.number(112, 4) & IS_NOT_FIXED != 0 {
            return None;
        }
        let ports = [56, 60].map(|at| hardware.number(at, 4) as u16);
        // Without this mode, the firmware keeps the button for itself.
        if ports[0] == 0 || !enter_acpi(hardware) {
            return None;
        }
        let mut button = Self {
            ports,
            pressed: None,
        };
        // It may be the press that turned the machine on.
        button.take();
        Some(button)
    }

    /// Whether it has been pressed since the last time.
    fn take(&mut self) -> bool {
        let mut pressed = false;
        for port in self.ports.into_iter().filter(|&port| port != 0) {
            // SAFETY: they are the ports given by the firmware. Writing the bit clears it.
            unsafe {
                if inw(port) & Self::PRESSED != 0 {
                    outw(port, Self::PRESSED);
                    pressed = true;
                }
            }
        }
        pressed
    }

    /// What pressing it asks for. If the machine is still on a while after pressing it, because a
    /// program has refused or does not answer, pressing it again no longer asks. Several presses in
    /// a row count as one.
    fn order(&mut self) -> Option<u32> {
        const IN_A_ROW: u64 = 5 * scheduler::TICKS_PER_SECOND;
        const INSISTING: u64 = 60 * scheduler::TICKS_PER_SECOND;
        if !self.take() {
            return None;
        }
        let now = scheduler::ticks();
        let since = self.pressed.replace(now).map(|before| now - before);
        match since {
            Some(0..IN_A_ROW) => None,
            Some(IN_A_ROW..INSISTING) => Some(power::OFF | FORCED),
            _ => Some(power::OFF),
        }
    }
}

/// Starts the thread that turns the machine off.
pub fn init() -> Result<(), crate::memory::OutOfMemory> {
    scheduler::spawn("apagado", scheduler::NORMAL, serve).map(drop)
}

fn serve() {
    const LOOK_EVERY_MS: u64 = 100;
    let mut button = Button::find();
    if button.is_some() {
        inventory::add(kind::POWER_BUTTON, "acpi");
    }
    let mut next = || {
        let order = match ORDER.swap(NOTHING, SeqCst) {
            NOTHING => button.as_mut()?.order()?,
            order => order,
        };
        ENDING.store(true, SeqCst);
        Some(order)
    };
    loop {
        let Some(mut order) = next() else {
            let until = scheduler::deadline(LOOK_EVERY_MS);
            scheduler::block(WaitFor::Key(order_key()), Some(until), || {
                ORDER.load(SeqCst) == NOTHING
            });
            continue;
        };
        // Meanwhile someone may insist.
        let turns_off = |order: u32| order & !FORCED != power::SIGN_OUT;
        let were_all = turns_off(order);
        let mut gives_up = || {
            if let Some(new) = next() {
                // Signing out does not stop a machine that is already being turned off.
                let action = match turns_off(order) && !turns_off(new) {
                    true => order,
                    false => new,
                };
                order = action | (new | order) & FORCED;
            }
            order & FORCED != 0
        };
        if window::agree_to_end(were_all, &mut gives_up) {
            let is_all = turns_off(order);
            if is_all && !were_all {
                window::tell_rest_of_end();
            }
            process::tell_consoles_of_end(is_all);
            if !is_all {
                process::end_session();
                // What was copied is not for whoever comes in next.
                window::set_clipboard(0, Default::default());
            } else if let Err(status) = shut_down(order & !FORCED) {
                println!(
                    "No se puede guardar el disco, y no se apaga: error {:#x}",
                    status.0
                );
            }
        } else {
            println!("No se apaga: un programa no ha querido.");
        }
        ENDING.store(false, SeqCst);
        scheduler::wake(ending_key());
    }
}

/// Brings the disk up to date and powers off or reboots, without telling anyone. It only returns if
/// it could not save.
pub fn shut_down(action: u32) -> Result<Status, Status> {
    if action > power::OFF {
        return Err(Status::INVALID_PARAMETER);
    }
    // They may still have something to write.
    crate::driver::shut_down();
    kept::save();
    crate::trace::finish();
    fs::shut_down()?;
    if action == power::REBOOT {
        println!("Reiniciando.");
        restart();
    } else {
        println!("Apagando.");
        turn_off();
    }
    let disk = match limine::has(limine::IN_MEMORY) {
        true => "no se ha tocado ninguno de sus discos",
        false => "el disco está guardado",
    };
    println!("La máquina no hace caso. Ya puedes apagarla: {disk}.");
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

/// The port of a clock that counts `CLOCK_HZ` times per second, in 24 bits, if there is one.
pub fn clock_port() -> Option<u16> {
    let port = hardware()?.number(76, 4);
    u16::try_from(port).ok().filter(|&port| port != 0)
}

pub const CLOCK_HZ: u64 = 3_579_545;

/// The code of the firmware, which describes what the computer has: `DSDT` and each `SSDT`.
pub fn tables_with_code() -> impl Iterator<Item = &'static [u8]> {
    let first = hardware().and_then(described);
    let others = root()
        .into_iter()
        .flat_map(|(root, size)| root.children(size));
    first
        .into_iter()
        .chain(others.filter(|table| table.is(b"SSDT")))
        .map(|table| table.0)
}

/// The table that describes the fixed hardware: `FADT`.
fn hardware() -> Option<Table> {
    let (root, size) = root()?;
    root.children(size).find(|table| table.is(b"FACP"))
}

/// The `DSDT`, which the one of the hardware points to.
fn described(hardware: Table) -> Option<Table> {
    let address = match hardware.number(140, 8) {
        0 => hardware.number(40, 4),
        long => long,
    };
    // SAFETY: it is the address of the `DSDT`.
    (address != 0).then(|| unsafe { Table::at(address) })
}

/// The main table, and how many bytes each address takes up in it.
fn root() -> Option<(Table, usize)> {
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
    Some((unsafe { Table::at(address) }, size))
}

/// Values that power the machine off, one for each control register. They are in the `_S5_`
/// package, inside the code of the `DSDT` table, which is not interpreted: it is always a constant.
fn off_types(hardware: Table) -> Option<[u16; 2]> {
    const NAME: u8 = 0x08;
    const PACKAGE: u8 = 0x12;
    const BYTE: u8 = 0x0A;
    let code = described(hardware)?.0;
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

/// What powering off is going to use, without doing it.
pub fn describe() -> String {
    let Some(hardware) = hardware() else {
        return "no hay tablas de ACPI".into();
    };
    let [first, second] = [64, 68].map(|at| hardware.number(at, 4));
    match off_types(hardware) {
        Some([a, b]) => format!("puertos {first:#x} y {second:#x}, valores {a} y {b}"),
        None => format!("puertos {first:#x} y {second:#x}, sin los valores"),
    }
}

/// Takes charge of power, if the firmware still was.
fn enter_acpi(hardware: Table) -> bool {
    let control = hardware.number(64, 4) as u16;
    if control == 0 {
        return false;
    }
    let (command, enable) = (hardware.number(48, 4) as u16, hardware.number(52, 1) as u8);
    // SAFETY: they are the ports given by the firmware, used as the specification requires.
    unsafe {
        if command != 0 && enable != 0 && inw(control) & ACPI_MODE == 0 {
            outb(command, enable);
            wait_until(|| inw(control) & ACPI_MODE != 0);
        }
        inw(control) & ACPI_MODE != 0
    }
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
    enter_acpi(hardware);
    // SAFETY: they are the ports given by the firmware, used as the specification requires.
    unsafe {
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
