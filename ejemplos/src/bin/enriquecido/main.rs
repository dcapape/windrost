//! Rich text box (`msftedit.dll`). With `compare`, it writes how it answers and what notifications
//! it sends, to compare it with Windows without anything being seen on screen. With nothing, it
//! opens a small editor and accounts for what the user does with it.
//!
//! The `ENRIQUECIDO_DLL` variable chooses another DLL: that is how the windrost one is tested on
//! Windows.

mod control;
mod formats;
mod keys;
mod model;
mod places;
mod services;
mod streams;
mod texts;
mod undoing;
mod window;

pub use control::*;

fn main() {
    let library = std::env::var("ENRIQUECIDO_DLL").unwrap_or("msftedit.dll".into());
    // SAFETY: the name is valid during the call.
    if unsafe { LoadLibraryW(wide(&library).as_ptr()) } == 0 {
        println!("no se puede cargar {library}: {}", error());
        std::process::exit(1);
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let only = arguments.get(1).map(String::as_str);
    register("madre", listener);
    if arguments.first().map(String::as_str) != Some("compare") {
        model::clipboard();
        model::second::own();
        return window::interactive();
    }
    for (name, test) in [
        ("texto", texts::compare as fn()),
        ("formato", formats::compare),
        ("deshacer", undoing::compare),
        ("teclado", keys::compare),
        ("sitios", places::compare),
        ("archivos", streams::compare),
        ("modelo", model::compare),
        ("modelo2", model::compare_second),
        ("servicios", services::compare),
    ] {
        if only.is_none_or(|only| only == name) {
            println!("== {name}");
            test();
        }
    }
}
