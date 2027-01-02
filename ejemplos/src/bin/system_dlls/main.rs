//! The DLLs without which many programs did not start. This one asks for all of them in its file,
//! so that starting is already part of the test. It says what does not go as expected and ends
//! with an error. With `internet` it asks for DNS records and downloads an encrypted page with
//! `winhttp`. It only runs on windrost.

mod absent;
mod accessible;
mod apps;
mod chromium;
mod converters;
mod dns;
mod http;
mod images;
mod keys;
mod names;
mod services;
mod text;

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

/// A COM result or the like, which is read better this way.
#[derive(PartialEq)]
struct Hex(i32);

impl Debug for Hex {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

const fn hex(number: u32) -> Hex {
    Hex(number as i32)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe fn read(text: *const u16) -> String {
    if text.is_null() {
        return "(nulo)".into();
    }
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

fn main() {
    let is_online = std::env::args().nth(1).as_deref() == Some("internet");
    unsafe {
        if is_online {
            dns::online();
            http::encrypted();
        } else {
            apps::run();
            chromium::run();
            converters::run();
            absent::run();
            services::run();
            images::run();
            dns::run();
            names::run();
            accessible::run();
            text::run();
            keys::run();
            http::run();
        }
    }
    if WRONG.get() != 0 {
        println!("{} mal", WRONG.get());
        std::process::exit(1);
    }
    // Each one with its own text: whoever looks for it knows which one has ended well.
    println!(
        "{}: todo bien",
        if is_online { "internet" } else { "bibliotecas" }
    );
}
