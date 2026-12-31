//! Tests Direct2D (`d2d1.dll`): figures, brushes, layers, images and glyphs.
//!
//! `direct2d.exe counts` and `direct2d.exe paint [file]` give the same on Windows and on windrost.
//! Another DLL can be named after them. With nothing, it draws in a window.

mod com;
mod context;
mod effects;
mod newer;
mod paint;
mod shapes;
mod svg;
mod window;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let what = arguments.next();
    if let Some(library) = arguments.next() {
        com::LIBRARY.set(library).expect("una sola vez");
    }
    let factory = com::factory();
    match what.as_deref() {
        None => window::run(factory),
        Some("counts") => shapes::run(factory),
        Some("effects") => effects::list(factory),
        Some("drawings") => effects::draw(factory),
        Some("contexts") => context::run(factory),
        Some("newer") => newer::run(factory),
        Some("svg") => svg::run(factory),
        Some("paint") => paint::run(factory),
        Some(other) => {
            eprintln!("direct2d: no se conoce «{other}»");
            return ExitCode::FAILURE;
        }
    }
    println!("fábrica: quedan {}", com::release(factory));
    ExitCode::SUCCESS
}
