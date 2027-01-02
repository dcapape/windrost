//! `shutdown.exe`: shuts down or restarts windrost, with the options of the Windows one. Under the
//! names `halt.exe`, `poweroff.exe` and `reboot.exe` it does what each one says.

#![no_std]
#![no_main]

use comun::nt::{Status, power};
use comun::window::operation;
use core::fmt::Write;
use programas::{Text, say};

programas::comun::crt!();

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtUserWindowControl(operation: u32, window: u64, a: u64, b: u64, c: u64, d: u64) -> Status;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: u64, path: *mut u16, size: u32) -> u32;
    fn GetCommandLineW() -> *const u16;
    fn Sleep(ms: u32);
    fn ExitProcess(code: u32) -> !;
}

/// As in Windows: ten years.
const MAX_SECONDS: u32 = 315_360_000;

/// Short lowercase text. What does not fit is lost.
struct Buffer {
    data: [u8; 512],
    length: usize,
}

impl Write for Buffer {
    fn write_char(&mut self, c: char) -> core::fmt::Result {
        // Here everything that means something is ASCII.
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

/// What to do, in how many seconds and whether the programs cannot refuse. Without an action, only
/// the usage is explained.
struct Order {
    action: Option<u32>,
    seconds: u32,
    forced: bool,
}

fn parse(name: &str, arguments: &str) -> Option<Order> {
    let mut order = Order {
        action: match name {
            "halt" | "poweroff" => Some(power::OFF),
            "reboot" => Some(power::REBOOT),
            _ => None,
        },
        seconds: 0,
        forced: false,
    };
    let mut words = arguments.split_ascii_whitespace();
    while let Some(word) = words.next() {
        let option = word.strip_prefix(['/', '-']).unwrap_or(word);
        match option {
            "s" | "p" => order.action = Some(power::OFF),
            "r" => order.action = Some(power::REBOOT),
            "l" => order.action = Some(power::SIGN_OUT),
            "t" => {
                let seconds = words.next()?.parse().ok();
                order.seconds = seconds.filter(|&seconds| seconds <= MAX_SECONDS)?;
                // As in Windows: after waiting, there may be nobody to answer.
                order.forced |= order.seconds > 0;
            }
            "f" => order.forced = true,
            "now" => {}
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
    say!("Apaga o reinicia windrost. Los programas abiertos pueden guardar lo suyo o negarse.");
    say!("");
    say!("  shutdown /s        apaga");
    say!("  shutdown /r        reinicia");
    say!("  shutdown /l        cierra la sesión");
    say!("  shutdown /s /t 60  apaga dentro de 60 segundos; Ctrl+C lo cancela");
    say!("  shutdown /s /f     apaga aunque algún programa se niegue; con /t, siempre es así");
    say!("");
    say!("También: halt y poweroff apagan, y reboot reinicia.");
}

fn run() -> u32 {
    let mut path = [0; 300];
    // SAFETY: the command line ends in a null and lasts as long as the process.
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
    // The first word is the program itself, and may be in quotes.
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
            "windrost se {verb} en {} segundos. Ctrl+C lo cancela.",
            order.seconds
        );
        for _ in 0..order.seconds {
            // SAFETY: it only waits.
            unsafe { Sleep(1000) };
        }
    }
    let forced = order.forced as u64;
    // SAFETY: it takes no pointers.
    let status = unsafe { NtUserWindowControl(operation::END, 0, action as u64, forced, 0, 0) };
    if status.is_success() {
        return 0;
    }
    say!("No se puede apagar: error {:#x}", status.0);
    1
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    let code = run();
    // SAFETY: it ends the process.
    unsafe { ExitProcess(code) }
}
