//! `fontview.exe`: the fonts of the system and what each one has, or those of a file, which it can
//! install. Every sample is drawn from the font file itself: a letter it does not have is seen as
//! missing, instead of coming from another font as in the rest of the programs.

#![windows_subsystem = "windows"]

extern crate alloc;

mod blocks;
mod buffer;
mod details;
#[path = "../../gdi32/src/folder.rs"]
mod folder;
mod font;
mod grid;
mod install;
mod library;
mod list;
// They are shared with the registry editor and the firewall, which use other parts of them.
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
#[allow(dead_code)]
#[path = "../../firewall/src/paint.rs"]
mod paint;
mod sample;
mod scroll;
mod window;

ordenes::manifest!("manifest.xml");

const CLASS: &str = "MiOsFuentes";

/// That of the window and of its boxes.
fn title() -> &'static str {
    ordenes::either!("Fuentes", "Fonts")
}

fn main() -> std::process::ExitCode {
    ordenes::language::follow_user();
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        // What it asks of itself with the rights of an administrator.
        [install::INSTALL, path] => install::install(path).into(),
        [install::REMOVE, name] => install::remove(name).into(),
        [] => {
            window::run(None);
            0.into()
        }
        // The path may come without its quotes.
        ref path => {
            window::run(Some(&path.join(" ")));
            0.into()
        }
    }
}
