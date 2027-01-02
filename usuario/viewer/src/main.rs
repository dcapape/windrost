//! `viewer.exe`: shows a picture, an animation or a video, and with the arrows the others of its
//! folder. Pictures are opened by GDI+ and videos by Media Foundation: it has no codecs of its own.

#![windows_subsystem = "windows"]

mod codec;
mod loader;
// They are shared with the registry editor and the firewall, which use other parts of them.
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
#[allow(dead_code)]
#[path = "../../firewall/src/paint.rs"]
mod paint;
mod surface;
mod theme;
mod video;
mod window;

ordenes::manifest!("manifest.xml");

/// That of the window and of its boxes.
fn title() -> &'static str {
    ordenes::either!("Visor de imágenes", "Image viewer")
}

fn main() {
    ordenes::language::follow_user();
    let words: Vec<String> = std::env::args().skip(1).collect();
    // The path may come without its quotes.
    let path = words.join(" ");
    window::run((!path.is_empty()).then_some(path.as_ref()));
}
