//! `mmc.exe`: the management console, which opens files ending in `.msc`. Of all the consoles of
//! Windows there is only the one of the services, `services.msc`.

#![windows_subsystem = "windows"]

// They are shared with the registry editor, which uses other parts of them.
#[allow(dead_code)]
#[path = "../../regedit/src/form.rs"]
mod form;
mod icons;
mod model;
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
// And these with the firewall.
#[allow(dead_code)]
#[path = "../../firewall/src/paint.rs"]
mod paint;
#[path = "../../firewall/src/pane.rs"]
mod pane;
mod properties;
mod rows;
#[path = "../../firewall/src/table.rs"]
mod table;
mod tabs;
mod tree;
mod window;

use native::Window;
use ordenes::either;
use std::path::Path;

ordenes::manifest!("manifest.xml");

/// That of the messages.
const TITLE: &str = "services.msc";
/// That of the window, which is the one of Windows.
const CLASS: &str = "MMCMainFrame";
/// The services among the parts that a console can have.
const SERVICES: &str = "{58221C66-EA27-11CF-ADCF-00AA00A80033}";
/// The argument of the window that is opened as an administrator, so that it does not give way to
/// the one that opens it.
const ELEVATED: &str = "/elevated";
/// The service that was chosen in it.
const SELECT: &str = "/select:";

/// Whether the console has the services. The error is for showing it.
fn check(file: &str) -> Result<(), String> {
    let data = std::fs::read(file).map_err(|error| {
        either!(
            format!("No se puede abrir {file}:\r\n{error}"),
            format!("{file} cannot be opened:\r\n{error}")
        )
    })?;
    // They can also be in UTF-16, and for this it is the same.
    let text: Vec<u8> = data.into_iter().filter(|&byte| byte != 0).collect();
    let text = String::from_utf8_lossy(&text).to_ascii_uppercase();
    match text.contains(SERVICES) {
        true => Ok(()),
        false => Err(either!(
            format!("{file} usa complementos que mi-os no tiene. Solo están los servicios."),
            format!("{file} uses snap-ins that mi-os does not have. There are only the services.")
        )),
    }
}

fn main() {
    ordenes::language::follow_user();
    let (mut is_elevated, mut chosen) = (false, None);
    for argument in std::env::args().skip(1) {
        let lower = argument.to_lowercase();
        if lower == ELEVATED {
            is_elevated = true;
        } else if let Some(name) = argument.strip_prefix(SELECT) {
            chosen = Some(name.to_owned());
        } else if lower.starts_with("/computer") {
            return Window(0).error(either!(
                "Solo se pueden administrar los servicios de este equipo.",
                "Only the services of this computer can be managed."
            ));
        } else if !argument.starts_with('/') || Path::new(&argument).exists() {
            native::start_controls();
            if let Err(problem) = check(&argument) {
                return Window(0).error(&problem);
            }
        }
    }
    match Window::find(CLASS) {
        // The one that opens it as an administrator is about to close.
        Some(window) if !is_elevated => window.bring_to_front(),
        _ => window::run(chosen),
    }
}
