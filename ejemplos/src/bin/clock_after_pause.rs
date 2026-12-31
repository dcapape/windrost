//! Checks that the clock recovers what it missed while the machine was stopped, and that the time
//! chosen by hand is still the one that counts. Whoever runs the test stops the machine: only for
//! windrost, in VirtualBox.

use std::thread::sleep;
use std::time::{Duration, Instant};

/// `SYSTEMTIME`.
type Time = [u16; 8];

const PER_MS: i64 = 10_000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTimePreciseAsFileTime(units: *mut i64);
    fn GetSystemTime(time: *mut Time);
    fn SetSystemTime(time: *const Time) -> i32;
}

/// How far the clock is ahead of the counter that never jumps, in milliseconds.
fn ahead(start: Instant) -> i64 {
    let mut units = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTimePreciseAsFileTime(&mut units) };
    units / PER_MS - start.elapsed().as_millis() as i64
}

/// Waits for the clock to move, and returns how many milliseconds.
fn wait_for_move(start: Instant, before: i64, patience: Duration) -> i64 {
    const SMALLEST: i64 = 500;
    let from = Instant::now();
    loop {
        let moved = ahead(start) - before;
        if moved.abs() > SMALLEST || from.elapsed() > patience {
            return moved;
        }
        sleep(Duration::from_millis(100));
    }
}

fn main() {
    // Only the kernel of windrost starts programs from there.
    if !std::fs::exists(r"C:\Windows\System32\zonas.txt").unwrap() {
        std::process::exit(2);
    }
    let start = Instant::now();
    let quiet = wait_for_move(start, ahead(start), Duration::from_secs(12));
    println!("sin parar: {}", quiet.abs() < 500);

    let chosen: Time = [2028, 1, 0, 15, 12, 30, 0, 0];
    // SAFETY: the pointer is valid during the call.
    println!("a mano: {}", unsafe { SetSystemTime(&chosen) });
    let before = ahead(start);
    println!("para la máquina");
    let moved = wait_for_move(start, before, Duration::from_secs(60));
    println!("se ha movido {moved} ms");
    println!(
        "lo que ha estado parada: {}",
        (19_000..30_000).contains(&moved)
    );

    // Only once.
    let again = wait_for_move(start, ahead(start), Duration::from_secs(12));
    println!("otra vez: {}", again.abs() > 500);
    let mut now = Time::default();
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTime(&mut now) };
    println!("sigue la elegida: {}", now[0] == 2028 && now[4] == 12);
}
