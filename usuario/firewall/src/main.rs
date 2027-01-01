//! `firewall.exe`: the rules of the firewall, what is connected and what has been blocked. It is
//! arranged like "Windows Defender Firewall con seguridad avanzada". On windrost it manages the firewall
//! of its kernel and, on Windows, that of Windows.

#![windows_subsystem = "windows"]

mod com;
mod connections;
mod dialogs;
// They are shared with the registry editor, which uses other parts of them.
#[allow(dead_code)]
#[path = "../../regedit/src/form.rs"]
mod form;
mod icons;
mod mios;
mod model;
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
mod paint;
mod pane;
mod rows;
mod table;
mod tree;
mod window;
mod windows;

ordenes::manifest!("manifest.xml");

const TITLE: &str = "Firewall";

/// That of the messages.
fn title() -> &'static str {
    TITLE
}

const CLASS: &str = "MiOsFirewall";

fn main() {
    ordenes::language::follow_user();
    native::use_dark_colors();
    let is_elevated = std::env::args().any(|word| word == windows::ELEVATED);
    match native::Window::find(CLASS, None) {
        // The one that opens it as an administrator is about to close.
        Some(window) if !is_elevated => window.bring_to_front(),
        _ => window::run(),
    }
}
