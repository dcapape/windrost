//! `player.exe`: plays a `.wav` file. It is what those files are opened with. While it sounds there
//! is a box with its name, which closes on its own at the end, or before to silence it.

#![windows_subsystem = "windows"]

use std::path::Path;
use std::process::exit;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

const TITLE: &str = "Reproductor";

mod icon {
    pub const ERROR: u32 = 0x10;
    pub const INFORMATION: u32 = 0x40;
}

#[link(name = "winmm", kind = "raw-dylib")]
unsafe extern "system" {
    fn PlaySoundW(name: *const u16, module: u64, flags: u32) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn MessageBoxW(owner: u64, text: *const u16, title: *const u16, kind: u32) -> i32;
}

fn terminated(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn show(text: &str, icon: u32) {
    let (text, title) = (terminated(text), terminated(TITLE));
    // SAFETY: the texts end in a null and last until the end of the call.
    unsafe { MessageBoxW(0, text.as_ptr(), title.as_ptr(), icon) };
}

/// Plays the whole file. Returns whether it could.
fn play(path: &str) -> bool {
    /// Nothing sounds in place of a file that cannot be played.
    const NO_DEFAULT: u32 = 2;
    const FILE: u32 = 0x2_0000;
    let path = terminated(path);
    // SAFETY: the path ends in a null and lasts until the end of the call.
    unsafe { PlaySoundW(path.as_ptr(), 0, NO_DEFAULT | FILE) != 0 }
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        show(
            "Escribe detrás el archivo .wav que quieres oír.",
            icon::INFORMATION,
        );
        return;
    };
    let name = Path::new(&path)
        .file_name()
        .map_or(path.clone(), |name| name.to_string_lossy().into_owned());
    let (failed, failure) = channel::<()>();
    let playing = format!("Suena «{name}».\n\nPulsa Aceptar para pararlo.");
    thread::spawn(move || {
        // What cannot be played fails at once, and has its own box.
        if failure.recv_timeout(Duration::from_millis(300)) == Err(RecvTimeoutError::Timeout) {
            show(&playing, icon::INFORMATION);
            exit(0);
        }
    });
    if !play(&path) {
        let _ = failed.send(());
        show(
            &format!(
                "No se puede oír «{name}»: no es un archivo .wav, o no hay tarjeta de sonido."
            ),
            icon::ERROR,
        );
        exit(1);
    }
}
