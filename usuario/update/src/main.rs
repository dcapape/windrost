//! `windrost-update.exe`: finds out which apps have a new version, keeps them pending and installs
//! them. It does it like Windows Update: a service, `wuauserv`, does the work with `gestor`, and
//! the window only shows it and asks it for things.

#![windows_subsystem = "windows"]

// It is shared with the registry editor, which uses other parts of it.
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
mod pipe;
mod service;
// `lanman.exe` is two of them.
#[path = "../../lanman/src/service.rs"]
mod services;
mod window;

ordenes::manifest!("manifest.xml");

const TITLE: &str = "Windrost Update";

/// That of the messages.
fn title() -> &'static str {
    TITLE
}
const CLASS: &str = "WindrostUpdate";
/// How `services.exe` opens the service, and its name there.
const SERVICE: (&str, &str) = ("/servicio", "wuauserv");
/// Asks the service for what comes after it. The window opens it as an administrator for what it
/// cannot ask for itself.
const ASK: &str = "/pedir";

fn main() {
    let mut arguments = std::env::args().skip(1);
    match arguments.next().as_deref() {
        Some(which) if which == SERVICE.0 => {
            // It only fails if the one that has opened it is not `services.exe`.
            _ = services::run(SERVICE.1, service::start, || {});
            return;
        }
        Some(ASK) => {
            let request = arguments.collect::<Vec<_>>().join("\t");
            if let Some(request) = updates::Request::read(&request) {
                // The window shows how it is afterwards.
                _ = pipe::ask(&request);
            }
            return;
        }
        _ => {}
    }
    ordenes::language::follow_user();
    match native::Window::find(CLASS, None) {
        Some(window) => window.bring_to_front(),
        None => window::run(),
    }
}
