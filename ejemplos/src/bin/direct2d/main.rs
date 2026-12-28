//! Prueba Direct2D (`d2d1.dll`): figuras, pinceles, capas, imágenes y letras.
//!
//! `direct2d.exe cuentas` y `direct2d.exe pintar [archivo]` dan lo mismo en Windows y en
//! mi-os. Detrás se puede decir otra DLL. Sin nada, dibuja en una ventana.

mod com;
mod context;
mod effects;
mod paint;
mod shapes;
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
        Some("cuentas") => shapes::run(factory),
        Some("efectos") => effects::list(factory),
        Some("dibujos") => effects::draw(factory),
        Some("contextos") => context::run(factory),
        Some("pintar") => paint::run(factory),
        Some(other) => {
            eprintln!("direct2d: no se conoce «{other}»");
            return ExitCode::FAILURE;
        }
    }
    println!("fábrica: quedan {}", com::release(factory));
    ExitCode::SUCCESS
}
