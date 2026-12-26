//! Prueba de apagar y reiniciar, en tres arranques. En el primero deja archivos a
//! medias y reinicia; en el segundo comprueba que no se ha perdido nada y reinicia con
//! la orden; en el tercero apaga.
//!
//! Solo usa órdenes que Windows no tiene: ejecutada ahí por error, no apaga nada.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;

const OPEN: &str = r"C:\Temp\abierto.bin";
const TEMPORARY: &str = r"C:\Temp\temporal.txt";
const CHECKED: &str = r"C:\Temp\comprobado.txt";
const DELETE_ON_CLOSE: u32 = 0x0400_0000;
const REBOOT: u32 = 2;
/// Ocupa varios sectores de la tabla de archivos.
const SIZE: u32 = 5_000_000;

#[link(name = "user32")]
unsafe extern "system" {
    fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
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
        // Lo último antes de reiniciar: abrir o cerrar otro archivo ya guardaría este.
        let mut open = File::create(OPEN)?;
        open.write_all(&data())?;
        // SAFETY: no recibe punteros. Si sale bien, no vuelve.
        unsafe { ExitWindowsEx(REBOOT, 0) };
        println!("no ha reiniciado: {}", io::Error::last_os_error());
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
