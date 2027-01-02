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
    fn RtlAdjustPrivilege(number: u32, enables: u8, of_thread: u8, before: *mut u8) -> Status;
    fn NtUserWindowControl(operation: u32, window: u64, a: u64, b: u64, c: u64, d: u64) -> Status;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn AbortSystemShutdownW(machine: *const u16) -> i32;
    fn InitiateSystemShutdownExW(
        machine: *const u16,
        message: *const u16,
        seconds: u32,
        is_forced: i32,
        restarts: i32,
        reason: u32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn GetUserDefaultUILanguage() -> u16;
    fn GetModuleFileNameW(module: u64, path: *mut u16, size: u32) -> u32;
    fn GetCommandLineW() -> *const u16;
    fn ExitProcess(code: u32) -> !;
    fn Sleep(milliseconds: u32);
}

fn is_spanish() -> bool {
    const SPANISH: u16 = 0xA;
    // SAFETY: it has no requirements.
    unsafe { GetUserDefaultUILanguage() & 0x3FF == SPANISH }
}

/// The same line in Spanish and in English.
macro_rules! tell {
    ($spanish:literal, $english:literal) => {
        match is_spanish() {
            true => say!($spanish),
            false => say!($english),
        }
    };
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
    /// The one that was waiting for its time does not happen.
    cancels: bool,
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
        cancels: false,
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
            "a" => order.cancels = true,
            "now" => {}
            "?" => order.action = None,
            _ => return None,
        }
        if option == "?" {
            break;
        }
    }
    // Signing out has no time.
    let is_wrong = order.seconds > 0 && order.action == Some(power::SIGN_OUT);
    (!is_wrong).then_some(order)
}

/// Turns on the privilege that the rest of this needs.
fn may_shut_down() {
    let mut before = 0;
    // SAFETY: the pointer is valid during the call. If it cannot, what comes next says so.
    unsafe { RtlAdjustPrivilege(comun::privilege::SHUTDOWN, 1, 0, &mut before) };
}

fn cancel() -> u32 {
    const NONE: u32 = 1116;
    may_shut_down();
    // SAFETY: it is this computer.
    if unsafe { AbortSystemShutdownW(core::ptr::null()) } != 0 {
        tell!("Cancelado.", "Cancelled.");
        return 0;
    }
    // SAFETY: it has no requirements.
    match unsafe { GetLastError() } {
        NONE => tell!(
            "No hay ningún apagado que cancelar.",
            "There is no shutdown to cancel."
        ),
        error => tell!(
            "No se puede cancelar: error {error}",
            "It cannot be cancelled: error {error}"
        ),
    }
    1
}

/// Leaves it to `wininit.exe`, which does it when the time comes even if this console is closed.
fn leave_for_later(action: u32, seconds: u32, is_forced: bool) -> u32 {
    const NOBODY: u32 = 31;
    const IN_PROGRESS: u32 = 1115;
    let restarts = (action == power::REBOOT) as i32;
    may_shut_down();
    // SAFETY: what is null is this computer, and that there is no message.
    let done = unsafe {
        let nothing = core::ptr::null();
        InitiateSystemShutdownExW(nothing, nothing, seconds, is_forced as i32, restarts, 0)
    };
    if done != 0 {
        match restarts != 0 {
            true => tell!(
                "windrost se reiniciará en {seconds} segundos. Con shutdown /a se cancela.",
                "windrost will restart in {seconds} seconds. shutdown /a cancels it."
            ),
            false => tell!(
                "windrost se apagará en {seconds} segundos. Con shutdown /a se cancela.",
                "windrost will turn off in {seconds} seconds. shutdown /a cancels it."
            ),
        }
        return 0;
    }
    // SAFETY: it has no requirements.
    match unsafe { GetLastError() } {
        IN_PROGRESS => tell!(
            "Ya hay otro apagado esperando. Con shutdown /a se cancela.",
            "Another shutdown is already waiting. shutdown /a cancels it."
        ),
        NOBODY => return wait_here(action, seconds, is_forced),
        error => tell!(
            "No se puede: error {error}",
            "It is not possible: error {error}"
        ),
    }
    1
}

/// Without `wininit.exe`, as when only some programs have been chosen to run, this one waits.
fn wait_here(action: u32, seconds: u32, is_forced: bool) -> u32 {
    match action == power::REBOOT {
        true => tell!(
            "windrost se reiniciará en {seconds} segundos. Con Ctrl+C se cancela.",
            "windrost will restart in {seconds} seconds. Ctrl+C cancels it."
        ),
        false => tell!(
            "windrost se apagará en {seconds} segundos. Con Ctrl+C se cancela.",
            "windrost will turn off in {seconds} seconds. Ctrl+C cancels it."
        ),
    }
    for _ in 0..seconds {
        // SAFETY: it has no requirements.
        unsafe { Sleep(1000) };
    }
    do_it(action, is_forced)
}

fn do_it(action: u32, is_forced: bool) -> u32 {
    let (action, forced) = (action.into(), is_forced.into());
    // SAFETY: it takes no pointers.
    let status = unsafe { NtUserWindowControl(operation::END, 0, action, forced, 0, 0) };
    if status.is_success() {
        return 0;
    }
    let error = status.0;
    tell!(
        "No se puede apagar: error {error:#x}",
        "It cannot be turned off: error {error:#x}"
    );
    1
}

fn explain() {
    tell!(
        "Apaga o reinicia windrost. Los programas abiertos pueden guardar lo suyo o negarse.",
        "Turns windrost off or restarts it. The open programs can save their things or refuse."
    );
    say!("");
    tell!(
        "  shutdown /s        apaga",
        "  shutdown /s        turns off"
    );
    tell!(
        "  shutdown /r        reinicia",
        "  shutdown /r        restarts"
    );
    tell!(
        "  shutdown /l        cierra la sesión",
        "  shutdown /l        signs out"
    );
    tell!(
        "  shutdown /s /t 60  apaga dentro de 60 segundos, aunque se cierre la consola",
        "  shutdown /s /t 60  turns off in 60 seconds, even if the console is closed"
    );
    tell!(
        "  shutdown /a        cancela el que está esperando",
        "  shutdown /a        cancels the one that is waiting"
    );
    tell!(
        "  shutdown /s /f     apaga aunque algún programa se niegue; con /t, siempre es así",
        "  shutdown /s /f     turns off even if a program refuses; with /t, it always does"
    );
    say!("");
    tell!(
        "También: halt y poweroff apagan, y reboot reinicia.",
        "Also: halt and poweroff turn off, and reboot restarts."
    );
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
    if order.cancels {
        return cancel();
    }
    let Some(action) = order.action else {
        explain();
        return 0;
    };
    if order.seconds > 0 {
        return leave_for_later(action, order.seconds, order.forced);
    }
    do_it(action, order.forced)
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    let code = run();
    // SAFETY: it ends the process.
    unsafe { ExitProcess(code) }
}
