//! The page file chosen in the settings window, which is applied on restarting: a custom size, none,
//! and the one the system manages. It restarts the machine by itself.

#![allow(non_snake_case)]

#[path = "settings/window.rs"]
mod window;

use std::fs;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;
use window::{List, Result, after, choose, open, power, press, wait, wide};

/// How many times this has restarted the machine.
const MARK: &str = r"C:\Temp\settings-memory";
const SIZE: List = ("Tamaño", 210);

#[link(name = "user32")]
unsafe extern "system" {
    fn SendMessageW(window: usize, message: u32, w: usize, l: usize) -> isize;
    fn IsWindowEnabled(window: usize) -> i32;
}

fn write(name: &str, text: &str) {
    const SET_TEXT: u32 = 0xC;
    let text = wide(text);
    // SAFETY: the text ends in a null and lives until the message has been answered.
    unsafe { SendMessageW(after(name, 1).0, SET_TEXT, 0, text.as_ptr() as usize) };
}

fn is_enabled(control: usize) -> bool {
    // SAFETY: a window that does not exist is not enabled.
    unsafe { IsWindowEnabled(control) != 0 }
}

/// Whether the button is dimmed, which it is once everything has been saved.
fn is_saved() -> bool {
    !is_enabled(after("Guardar", 0).0)
}

fn save() -> bool {
    let is_pending = wait(|| !is_saved());
    press(after("Guardar", 0).0);
    is_pending && wait(is_saved)
}

fn state() -> String {
    let file = after("Archivo de paginación", 1).1;
    let sizes = ["Tamaño inicial (MB)", "Tamaño máximo (MB)"].map(|name| after(name, 1));
    let is_custom = sizes.iter().all(|(control, _)| is_enabled(*control));
    let sizes = sizes.map(|(_, text)| text);
    format!("{file}; tamaños {sizes:?}, se pueden cambiar: {is_custom}")
}

/// What the registry has, as `reg.exe` says it.
fn kept() -> Result<String> {
    let output = Command::new(r"C:\Windows\System32\reg.exe")
        .args([
            "query",
            r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
            "/v",
            "PagingFiles",
        ])
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text
        .lines()
        .find_map(|line| line.split_once("REG_MULTI_SZ"));
    Ok(line.map_or("nada".into(), |(_, value)| value.trim().into()))
}

fn main() -> Result {
    let times: u32 = fs::read_to_string(MARK).map_or(0, |text| text.parse().unwrap_or(0));
    let mut settings = open("sistema", "Sistema")?;
    println!("arranque {times}: {}", state());
    println!("existe: {}", fs::exists(r"C:\pagefile.sys")?);
    match times {
        0 => {
            choose(SIZE, 1);
            write("Tamaño inicial (MB)", "100");
            write("Tamaño máximo (MB)", "300");
            println!("personalizado: {} {}", save(), kept()?);
        }
        1 => {
            choose(SIZE, 2);
            println!("ninguno: {} «{}»", save(), kept()?);
        }
        2 => {
            choose(SIZE, 0);
            println!("automático: {} {}", save(), kept()?);
        }
        _ => {}
    }
    settings.kill()?;
    if times == 3 {
        fs::remove_file(MARK)?;
        return power("/s");
    }
    fs::write(MARK, (times + 1).to_string())?;
    // It is written a moment later.
    sleep(Duration::from_secs(3));
    power("/r")
}
