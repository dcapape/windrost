//! Changing the settings of the network: with `netsh`, which is what the settings window uses, and
//! the proxy with `wininet`. It says what does not go as expected and ends with an error. It leaves
//! everything automatic. With `internet`, it goes to a real server through its own proxy. It only
//! runs on windrost.

mod card;
mod confined;
mod proxy;

use std::cell::Cell;
use std::fmt::Debug;

thread_local! {
    static WRONG: Cell<u32> = const { Cell::new(0) };
}

fn check<T: PartialEq + Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: bien");
    } else {
        println!("{what}: MAL, da {found:?} y se esperaba {expected:?}");
        WRONG.set(WRONG.get() + 1);
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// # Safety
///
/// It ends in a null, or is a null pointer.
unsafe fn read(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let what = arguments.next();
    if what.as_deref() == Some("confined") {
        let internet = arguments.next().unwrap_or_default();
        std::process::exit(confined::child(&internet) as i32);
    }
    let is_online = what.as_deref() == Some("internet");
    if is_online {
        proxy::online();
        confined::run();
    } else {
        proxy::run();
        card::run();
    }
    if WRONG.get() != 0 {
        println!("{} mal", WRONG.get());
        std::process::exit(1);
    }
    println!(
        "{}: todo bien",
        if is_online { "internet" } else { "red elegida" }
    );
}
