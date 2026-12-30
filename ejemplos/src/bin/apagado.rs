//! Test of shutting down and restarting, in three boots. In the first one it leaves files half done
//! and restarts; in the second one it checks that nothing has been lost and restarts with the
//! command; in the third one it shuts down.
//!
//! It only uses commands that Windows does not have: if run there by mistake, it does not shut
//! anything down.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

const OPEN: &str = r"C:\Temp\abierto.bin";
const TEMPORARY: &str = r"C:\Temp\temporal.txt";
const CHECKED: &str = r"C:\Temp\comprobado.txt";
const DELETE_ON_CLOSE: u32 = 0x0400_0000;
const REBOOT: u32 = 2;
/// Takes up several sectors of the file table.
const SIZE: u32 = 5_000_000;

#[link(name = "user32")]
unsafe extern "system" {
    fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
}

/// Without this, the notice that the machine is turned off would end the program.
extern "system" fn stay(event: u32) -> i32 {
    println!("aviso: {event}");
    1
}

fn data() -> Vec<u8> {
    (0..SIZE).map(|n| (n * 7 + (n >> 8)) as u8).collect()
}

fn main() -> io::Result<()> {
    if !Path::new(OPEN).exists() {
        let mut temporary = OpenOptions::new()
            .write(true)
            .create(true)
            .custom_flags(DELETE_ON_CLOSE)
            .open(TEMPORARY)?;
        temporary.write_all(b"no debe quedar")?;
        println!("hay un temporal: {}", Path::new(TEMPORARY).exists());
        // The last thing before restarting: opening or closing another file would already save this
        // one.
        let mut open = File::create(OPEN)?;
        open.write_all(&data())?;
        // SAFETY: the function lasts as long as the program, and the other takes no pointers.
        let is_asked = unsafe {
            SetConsoleCtrlHandler(stay, 1);
            ExitWindowsEx(REBOOT, 0) != 0
        };
        println!("pedido: {is_asked}");
        // With the files still open.
        sleep(Duration::from_secs(60));
        println!("no ha reiniciado");
        drop((open, temporary));
    } else if !Path::new(CHECKED).exists() {
        println!("sigue entero: {}", fs::read(OPEN)? == data());
        println!("queda el temporal: {}", Path::new(TEMPORARY).exists());
        let help = Command::new("shutdown").arg("/?").output()?;
        let help = String::from_utf8_lossy(&help.stdout).into_owned();
        println!("explica el uso: {}", help.contains("shutdown /s"));
        fs::write(CHECKED, "")?;
        Command::new("reboot").status()?;
        println!("no ha reiniciado");
    } else {
        println!("tercera vez");
        Command::new("poweroff").args(["/t", "1"]).status()?;
        println!("no se ha apagado");
    }
    Ok(())
}
