//! Test of `C:\Pruebas\drivers\install.cmd`, which puts in the drivers that are not in the kernel by hand. It
//! installs drivers, so it is only for windrost.

#[path = "../driver_question.rs"]
mod driver_question;

use ordenes::devices::{Sheet, key, list};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

/// Whether there is a device with this service, and it works.
fn works(service: &str) -> bool {
    list(false).iter().any(|one| {
        one.problem == 0
            && Sheet::open(&one.id)
                .text(&key::SERVICE)
                .eq_ignore_ascii_case(service)
    })
}

fn main() -> ExitCode {
    driver_question::answer();
    let output = Command::new("cmd")
        .args(["/c", r"C:\Pruebas\drivers\install.cmd"])
        .output()
        .expect("the console");
    println!("{}", String::from_utf8_lossy(&output.stdout));
    let mut wrong = 0;
    for service in ["windrost_sd_host", "windrost_usb_camera"] {
        let start = Instant::now();
        while !works(service) && start.elapsed() < Duration::from_secs(30) {
            thread::sleep(Duration::from_millis(100));
        }
        let works = works(service);
        println!("{service}: {}", if works { "ok" } else { "WRONG" });
        wrong += u32::from(!works);
    }
    println!("packages: {wrong} wrong");
    ExitCode::from(u8::from(wrong != 0))
}
