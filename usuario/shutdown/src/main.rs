//! `shutdown.exe`: apaga o reinicia mi-os, con las opciones del de Windows. Con los
//! nombres `halt.exe`, `poweroff.exe` y `reboot.exe` hace lo que dice cada uno.

#![no_std]
#![no_main]

use comun::nt::{Status, power};
use core::fmt::Write;
use programas::{Text, say};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtShutdownSystem(action: u32) -> Status;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: u64, path: *mut u16, size: u32) -> u32;
    fn GetCommandLineW() -> *const u16;
    fn Sleep(ms: u32);
    fn ExitProcess(code: u32) -> !;
}

/// Como en Windows: diez años.
const MAX_SECONDS: u32 = 315_360_000;

/// Texto corto en minúsculas. Lo que no cabe se pierde.
struct Buffer {
    data: [u8; 512],
    length: usize,
}

impl Write for Buffer {
    fn write_char(&mut self, c: char) -> core::fmt::Result {
        // Aquí todo lo que significa algo es ASCII.
        let byte = if c.is_ascii() { c as u8 } else { b'?' };
        let place = self.data.get_mut(self.length).ok_or(core::fmt::Error)?;
        *place = byte.to_ascii_lowercase();
        self.length += 1;
        Ok(())
    }

    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        text.chars().try_for_each(|c| self.write_char(c))
    }
}

impl Buffer {
    fn new(text: &[u16]) -> Self {
        let mut buffer = Self {
            data: [0; 512],
            length: 0,
        };
        let _ = write!(buffer, "{}", Text(text));
        buffer
    }

    fn text(&self) -> &str {
        core::str::from_utf8(&self.data[..self.length]).unwrap_or_default()
    }
}

/// Qué hacer y dentro de cuántos segundos. Sin acción, solo se explica el uso.
struct Order {
    action: Option<u32>,
    seconds: u32,
}

fn parse(name: &str, arguments: &str) -> Option<Order> {
    let mut order = Order {
        action: match name {
            "halt" | "poweroff" => Some(power::OFF),
            "reboot" => Some(power::REBOOT),
            _ => None,
        },
        seconds: 0,
    };
    let mut words = arguments.split_ascii_whitespace();
    while let Some(word) = words.next() {
        let option = word.strip_prefix(['/', '-']).unwrap_or(word);
        match option {
            "s" | "p" => order.action = Some(power::OFF),
            "r" => order.action = Some(power::REBOOT),
            "t" => {
                let seconds = words.next()?.parse().ok();
                order.seconds = seconds.filter(|&seconds| seconds <= MAX_SECONDS)?;
            }
            // Los programas abiertos se cierran siempre sin preguntar.
            "f" | "now" => {}
            "?" => order.action = None,
            _ => return None,
        }
        if option == "?" {
            break;
        }
    }
    Some(order)
}

fn explain() {
    say!("Apaga o reinicia mi-os. Lo que no se haya guardado en los programas se pierde.");
    say!("");
    say!("  shutdown /s        apaga");
    say!("  shutdown /r        reinicia");
    say!("  shutdown /s /t 60  apaga dentro de 60 segundos; Ctrl+C lo cancela");
    say!("");
    say!("También: halt y poweroff apagan, y reboot reinicia.");
}

fn run() -> u32 {
    let mut path = [0; 300];
    // SAFETY: la línea de órdenes acaba en un nulo y dura lo que el proceso.
    let line = unsafe {
        GetModuleFileNameW(0, path.as_mut_ptr(), path.len() as u32);
        let line = GetCommandLineW();
        let length = (0..).take_while(|&at| *line.add(at) != 0).count();
        core::slice::from_raw_parts(line, length)
    };
    let path = Buffer::new(&path);
    let name = path.text().rsplit('\\').next().unwrap_or_default();
    let name = name.strip_suffix(".exe").unwrap_or(name);

    let line = Buffer::new(line);
    let line = line.text();
    // La primera palabra es el propio programa, y puede ir entre comillas.
    let arguments = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').map(|(_, rest)| rest),
        None => line.split_once(' ').map(|(_, rest)| rest),
    };

    let Some(order) = parse(name, arguments.unwrap_or_default()) else {
        explain();
        return 1;
    };
    let Some(action) = order.action else {
        explain();
        return 0;
    };
    if order.seconds > 0 {
        let verb = if action == power::REBOOT {
            "reiniciará"
        } else {
            "apagará"
        };
        say!(
            "mi-os se {verb} en {} segundos. Ctrl+C lo cancela.",
            order.seconds
        );
        for _ in 0..order.seconds {
            // SAFETY: solo espera.
            unsafe { Sleep(1000) };
        }
    }
    // SAFETY: si sale bien, no vuelve.
    let status = unsafe { NtShutdownSystem(action) };
    say!(
        "No se puede guardar el disco, y no se apaga: error {:#x}",
        status.0
    );
    1
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    let code = run();
    // SAFETY: termina el proceso.
    unsafe { ExitProcess(code) }
}
