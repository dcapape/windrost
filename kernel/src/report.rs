//! What windrost finds on a computer, on a screen that stays still so that it can be photographed. A real
//! computer has no serial port, and the desktop covers what the kernel says. Only with `limine::REPORT`.
//!
//! All that the kernel says is also kept in a file, if there is a drive for records: the one that is in
//! the image itself, once it is on a USB stick.
//!
//! It shows no names nor whole addresses of the devices around, since it may be shared.

use crate::arch::pci::{self, Device};
use crate::memory::{PAGE_SIZE, frames};
use crate::scheduler::{self, TICKS_PER_SECOND, ticks};
use crate::sync::Mutex;
use crate::{bluetooth, console, fs, input, limine, power, println, usb, wifi};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Status, bluetooth as radio, file};
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicUsize, Ordering};

pub fn is_on() -> bool {
    limine::has(limine::REPORT)
}

/// Says what is about to be done: if it hangs there, it is the last thing on the screen.
pub fn step(what: &str) {
    if is_on() {
        println!("Ahora: {what}");
    }
}

/// What the kernel has said since power-on. It cannot be in memory that is asked for: it starts before.
struct Said {
    text: [u8; 64 << 10],
    size: usize,
}

static SAID: Mutex<Said> = Mutex::new(Said {
    text: [0; 64 << 10],
    size: 0,
});

impl Write for Said {
    /// What no longer fits is lost.
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let room = &mut self.text[self.size..];
        let room = room.get_mut(..text.len()).ok_or(fmt::Error)?;
        room.copy_from_slice(text.as_bytes());
        self.size += text.len();
        Ok(())
    }
}

/// Whatever is said goes through here.
pub fn keep(args: fmt::Arguments) {
    if is_on() {
        _ = SAID.lock().write_fmt(args);
    }
}

/// How much of what has been said has reached the drive.
static SAVED: AtomicUsize = AtomicUsize::new(0);

/// Writes what is said as it is said, from the moment there is where.
fn keep_saving() {
    /// It is not worth going on with a drive that fails.
    const MOST_FAILURES: u32 = 5;
    let mut failures = 0;
    while failures < MOST_FAILURES {
        if let Some(letter) = fs::records()
            && let Err(error) = save_in(letter)
        {
            // Taken out while it was being written, first the writing fails.
            let is_gone = || fs::records().is_none();
            if error == Status::NO_SUCH_DEVICE || wait(2, is_gone) {
                println!("Registros: ya no está la memoria USB, y windrost sigue sin ella");
            } else {
                failures += 1;
                println!("Registros: error {:#x} al guardar", error.0);
            }
        }
        scheduler::sleep_ms(500);
    }
}

/// Only returns if it fails, such as when it is unplugged.
fn save_in(letter: char) -> fs::Result {
    /// How many of the previous times are kept apart.
    const MOST: u32 = 1000;
    let options = fs::OpenOptions {
        access: file::GENERIC_WRITE,
        share: file::SHARE_READ,
        disposition: file::CREATE,
        options: file::NON_DIRECTORY_FILE,
        attributes: 0,
    };
    let mut names = (1..MOST).map(|number| format!(r"{letter}:\registro-{number}.txt"));
    let (name, opened) = loop {
        let name = names.next().ok_or(Status::OBJECT_NAME_COLLISION)?;
        match fs::open(&format!(r"\??\{name}"), &options) {
            Ok((opened, _)) => break (name, opened),
            Err(Status::OBJECT_NAME_COLLISION) => {}
            Err(error) => return Err(error),
        }
    };
    println!("Registros: se guardan en {name}");
    let mut done = 0;
    loop {
        // It is let go of before writing, which may say something.
        let new = {
            let said = SAID.lock();
            said.text[done..said.size].to_vec()
        };
        if !new.is_empty() {
            opened.write(Some(done as u64), &new)?;
            opened.flush()?;
            done += new.len();
            SAVED.store(done, Ordering::Relaxed);
        }
        scheduler::sleep_ms(500);
    }
}

/// Until what has been said so far is on the drive for records, or a minute if there is none.
pub fn wait_until_saved() {
    let said = SAID.lock().size;
    if wait(60, || SAVED.load(Ordering::Relaxed) >= said) {
        // The screen of the report, and what the drive keeps for later.
        scheduler::sleep_ms(3000);
    }
}

/// Waits, up to that many seconds. Returns whether it has happened.
fn wait(seconds: u64, mut done: impl FnMut() -> bool) -> bool {
    let limit = ticks() + seconds * TICKS_PER_SECOND;
    while !done() {
        if ticks() >= limit {
            return false;
        }
        scheduler::sleep_ms(100);
    }
    true
}

/// Shows it all and waits for Enter.
pub fn show() {
    if !is_on() {
        return;
    }
    // Without memory for it, there is still the screen.
    _ = scheduler::spawn("registros", scheduler::NORMAL, keep_saving);
    // Loading a firmware takes a few seconds, and a port that does not answer also makes it wait.
    if !wait(60, usb::has_looked) {
        println!("USB: sigue sin terminar después de un minuto");
    }
    show_bluetooth();
    // It has been starting since before, and then it searches.
    if !wait(60, wifi::real::has_looked) {
        println!("Wifi: sigue sin terminar después de un minuto");
    }
    println!("--- Resultados ---");
    match limine::option(limine::COMMIT) {
        Some(commit) => println!("windrost {commit}"),
        None => println!("windrost sin commit"),
    }
    if let Some(screen) = limine::framebuffer() {
        let (width, height, pitch) = (screen.width, screen.height, screen.pitch);
        println!("Pantalla: {width}x{height}, {pitch} bytes por línea");
    }
    let low = (frames::free_below(1 << 32) as u64 * PAGE_SIZE) >> 20;
    println!("Memoria libre por debajo de 4 GiB: {low} MiB");
    println!("Apagado: {}", power::describe());
    show_pci();
    let size = SAID.lock().size;
    match wait(8, || SAVED.load(Ordering::Relaxed) >= size) {
        true => println!("Registros: guardados. Quita la memoria USB con el ordenador ya apagado"),
        false => println!("Registros: no se han podido guardar, solo queda la foto"),
    }
    wait_for_enter();
}

fn show_bluetooth() {
    /// What a search lasts, in seconds.
    const SEARCH: u64 = 10;
    let state = || bluetooth::information();
    if state().is_present == 0 {
        println!("Bluetooth: sin radio");
        return;
    }
    let is_ready = wait(15, || [radio::ON, radio::BROKEN].contains(&state().power));
    let now = state();
    if !is_ready || now.power != radio::ON {
        println!("Bluetooth: la radio no arranca, estado {}", now.power);
        return;
    }
    // Only who has made it.
    let maker = now.address >> 24 & 0xFF_FFFF;
    println!(
        "Bluetooth: en marcha, fabricante {}, versión {:#x}, dirección {maker:06x}…",
        now.maker, now.subversion
    );
    match bluetooth::control(radio::SEARCH, 0, SEARCH * 1000, &[]) {
        Ok(()) => {
            scheduler::sleep_ms(SEARCH * 1000);
            let is_seen = |device: &&comun::nt::BluetoothDevice| device.seen != 0;
            let count = bluetooth::devices().iter().filter(is_seen).count();
            println!("Bluetooth: {count} dispositivos alrededor");
        }
        Err(error) => println!("Bluetooth: no puede buscar, error {:#x}", error.0),
    }
}

/// Every device on the bus, several on each line, and the wifi ones in more detail. It only reads.
fn show_pci() {
    const WIRELESS: u16 = 0x0280;
    const WIDTH: usize = 25;
    let all: Vec<Device> = pci::devices().collect();
    let each = |device: &Device| {
        let ((vendor, model), (class, _)) = (device.id(), device.class());
        format!("{} {vendor:04x}:{model:04x} {class:04x}", device.place())
    };
    println!("PCI: {} dispositivos (sitio, modelo y clase)", all.len());
    let across = (console::columns() / WIDTH).max(1);
    for some in all.chunks(across) {
        let line: String = some.iter().map(|d| format!("{:WIDTH$}", each(d))).collect();
        println!("{}", line.trim_end());
    }
    for device in all.iter().filter(|device| device.class().0 == WIRELESS) {
        let (vendor, model) = device.id();
        let abilities = device
            .capabilities()
            .map(|at| device.read(at) as u8)
            .collect::<Vec<u8>>();
        let region = device.memory(0).unwrap_or(0);
        println!(
            "Wifi: {vendor:04x}:{model:04x}, región {region:#x}, capacidades {abilities:02x?}"
        );
    }
}

/// Until Enter is pressed or, in case there is no keyboard, for a while. Meanwhile it says what arrives.
/// With Escape the computer is turned off, without needing the desktop nor a mouse.
fn wait_for_enter() {
    const LONGEST: u64 = 180;
    const SOURCES: [(u8, &str); 4] = [
        (input::KEYS, "Teclado PS/2: funciona"),
        (input::MOUSE, "Ratón PS/2: funciona"),
        (input::OTHER_KEYS, "Teclado USB o Bluetooth: funciona"),
        (
            input::OTHER_MOUSE,
            "Ratón USB o Bluetooth, o panel táctil: funciona",
        ),
    ];
    input::forget_seen();
    println!("Pulsa una letra, mueve el ratón si lo hay y HAZ UNA FOTO.");
    println!("Intro abre el escritorio, y Esc apaga. Sin pulsar nada, se abre solo en 3 minutos.");
    let mut said = 0;
    wait(LONGEST, || {
        let seen = input::seen();
        for (source, text) in SOURCES {
            if seen & !said & source != 0 {
                println!("{text}");
            }
        }
        said |= seen;
        seen & (input::ENTER | input::ESCAPE) != 0
    });
    if said & input::ESCAPE != 0 {
        println!("Se apaga porque has pulsado Esc");
        // For that to be kept too.
        scheduler::sleep_ms(1500);
        if let Err(error) = power::shut_down(comun::nt::power::OFF) {
            println!("No se puede apagar: error {:#x}", error.0);
        }
    }
    // What has been typed is not for the first program.
    console::reset();
}
