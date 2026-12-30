//! What it takes to watch and control other programs, like a task manager: stopping them, giving
//! them priority, dumping their memory, and knowing their connections and how hard the disk works.
//! Also timers and simulated keys.
//!
//! It is not among those also run on Windows: the keys would end up in whatever was open.

mod dump;
mod launch;
mod system;
mod threads;
mod timers;
mod windows;

use std::env;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

type Handle = usize;

const NORMAL_CLASS: u32 = 0x20;
const IDLE_CLASS: u32 = 0x40;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: Handle) -> i32;
    fn GetLastError() -> u32;
}

static FAILED: AtomicBool = AtomicBool::new(false);

fn check(what: &str, passed: bool) {
    FAILED.fetch_or(!passed, Relaxed);
    println!("{what}: {}", if passed { "bien" } else { "MAL" });
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn child(mode: &str) -> Command {
    let mut command = Command::new(env::current_exe().unwrap());
    command.arg(mode).stdin(Stdio::null());
    command
}

fn finish(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn main() {
    if let Some(code) = launch::as_browser() {
        std::process::exit(code);
    }
    let arguments: Vec<String> = env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        Some("work") => loop {
            std::hint::spin_loop();
        },
        Some("wait") => {
            // It must not be in the executable as is.
            let secret: String = dump::SECRET.chars().rev().collect();
            sleep(60_000);
            println!("{secret}");
        }
        server => {
            threads::run();
            timers::run();
            system::run(server.and_then(|server| server.parse().ok()));
            dump::run();
            windows::run();
            launch::run();
            if FAILED.load(Relaxed) {
                std::process::exit(1);
            }
        }
    }
}
