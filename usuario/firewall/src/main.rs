//! `firewall.exe`: the rules of the firewall, what is connected and what has been blocked. It is
//! arranged like "Windows Defender Firewall con seguridad avanzada".

#![windows_subsystem = "windows"]

mod dialogs;
// They are shared with the registry editor, which uses other parts of them.
#[allow(dead_code)]
#[path = "../../regedit/src/form.rs"]
mod form;
mod icons;
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
mod paint;
mod pane;
mod rows;
mod table;
mod tree;
mod window;

const TITLE: &str = "Firewall";
const CLASS: &str = "MiOsFirewall";

fn main() {
    match native::Window::find(CLASS) {
        Some(window) => window.bring_to_front(),
        None => window::run(),
    }
}
