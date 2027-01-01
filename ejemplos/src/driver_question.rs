//! What windrost asks when a driver is not signed, or before going back to another one: someone has to
//! answer it, also when it is another program that asks.

use ordenes::line::wide;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::thread;
use std::time::Duration;

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn IsWindow(window: usize) -> i32;
    fn PostMessageW(window: usize, message: u32, first: usize, second: isize) -> i32;
}

static SAYS_YES: AtomicBool = AtomicBool::new(true);
static ASKED: AtomicU32 = AtomicU32::new(0);

/// From now on.
#[allow(dead_code)]
pub fn say(yes: bool) {
    SAYS_YES.store(yes, Relaxed);
}

/// How many times it has been asked since the last time.
#[allow(dead_code)]
pub fn asked() -> u32 {
    ASKED.swap(0, Relaxed)
}

/// Starts answering.
pub fn answer() {
    const COMMAND: u32 = 0x111;
    const YES: usize = 6;
    const NO: usize = 7;
    let titles = [
        "Seguridad de windrost",
        "windrost Security",
        "Revertir controlador",
        "Roll Back Driver",
    ];
    let titles = titles.map(wide);
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(50));
            for title in &titles {
                // SAFETY: the text ends in a null, and the others only take numbers.
                unsafe {
                    let window = FindWindowW(std::ptr::null(), title.as_ptr());
                    if window == 0 {
                        continue;
                    }
                    ASKED.fetch_add(1, Relaxed);
                    let button = if SAYS_YES.load(Relaxed) { YES } else { NO };
                    while IsWindow(window) != 0 {
                        PostMessageW(window, COMMAND, button, 0);
                        thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        }
    });
}
