//! `windrost-update.exe`: finds out which apps have a new version, keeps them pending and installs
//! them. It does it like Windows Update: a service that the system opens at the start does the work,
//! with `gestor`, and the window only shows it and asks it for things.

#![windows_subsystem = "windows"]

// It is shared with the registry editor, which uses other parts of it.
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
mod pipe;
mod service;
mod window;

ordenes::manifest!("manifest.xml");

const TITLE: &str = "Windrost Update";

/// That of the messages.
fn title() -> &'static str {
    TITLE
}
const CLASS: &str = "WindrostUpdate";
/// How the kernel opens the service.
const SERVICE: &str = "/servicio";

fn main() {
    if std::env::args().nth(1).as_deref() == Some(SERVICE) {
        return service::run();
    }
    ordenes::language::follow_user();
    match native::Window::find(CLASS, None) {
        Some(window) => window.bring_to_front(),
        None => window::run(),
    }
}
