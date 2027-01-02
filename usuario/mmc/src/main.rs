//! `mmc.exe`: the management console, which opens files ending in `.msc`. Of all the consoles of
//! Windows there are only the ones of the services, `services.msc`, the scheduled tasks,
//! `taskschd.msc`, the Device Manager, `devmgmt.msc`, the local users and groups, `lusrmgr.msc`, and
//! the event log, `eventvwr.msc`, which also has a program: it is this one with another name.

#![windows_subsystem = "windows"]

// They are shared with the registry editor, which uses other parts of them.
#[allow(dead_code)]
mod action_dialog;
mod devices;
mod event_filter;
#[path = "../../regedit/src/form.rs"]
mod form;
mod icons;
mod log_dialogs;
mod model;
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
// And these with the firewall.
mod new_task;
#[allow(dead_code)]
#[path = "../../firewall/src/paint.rs"]
mod paint;
#[path = "../../firewall/src/pane.rs"]
mod pane;
mod properties;
mod rows;
mod schedule;
mod scheduler;
#[path = "../../firewall/src/table.rs"]
mod table;
mod tabs;
mod task_properties;
mod tree;
mod trigger_dialog;
mod users;
mod viewer;
mod window;

use native::Window;
use ordenes::either;
use std::path::Path;
use std::sync::OnceLock;

ordenes::manifest!("manifest.xml");

/// That of the window, which is the one of Windows.
const CLASS: &str = "MMCMainFrame";
/// The services among the parts that a console can have.
const SERVICES: &str = "{58221C66-EA27-11CF-ADCF-00AA00A80033}";
/// And the scheduled tasks.
const TASKS: &str = "{C7B8FB06-BFE1-4C2E-9217-7A69A95BBAC4}";
/// And the Device Manager.
const DEVICES: &str = "{74246BFC-4C96-11D0-ABEF-0020AF6B0B7A}";
/// And the event log, which has had two.
const EVENTS: [&str; 2] = [
    "{B05566AD-FE9C-4363-BE05-7A4CBB7CB510}",
    "{975797FC-4E2A-11D0-B702-00C04FD8DBF7}",
];
/// And the local users and groups.
const USERS: &str = "{5D6179C8-17EC-11D1-9AA9-00C04FD8FE93}";
/// The name of this program when it only opens the event log.
const VIEWER: &str = "eventvwr";
/// What it is told to open: a log or a file.
const CHANNEL: &str = "/c:";
const LOG_FILE: &str = "/l:";
/// The argument of the window that is opened as an administrator, so that it does not give way to
/// the one that opens it.
const ELEVATED: &str = "/elevated";
/// The service, the task, the account or the log that was chosen in it.
const SELECT: &str = "/select:";
/// Only the properties of a task, without the rest of the window: `EditWorkItem` of `mstask.dll`.
const PROPERTIES: &str = "/properties:";

#[derive(Clone, Copy)]
enum Console {
    Services,
    Tasks,
    Devices,
    Events,
    Users,
}

static CONSOLE: OnceLock<Console> = OnceLock::new();

/// That of the window and of the messages.
fn title() -> &'static str {
    match CONSOLE.get() {
        Some(Console::Services) => either!("Servicios", "Services"),
        Some(Console::Tasks) => either!("Programador de tareas", "Task Scheduler"),
        Some(Console::Devices) => either!("Administrador de dispositivos", "Device Manager"),
        Some(Console::Events) => either!("Visor de eventos", "Event Viewer"),
        Some(Console::Users) => {
            either!("Usuarios y grupos locales", "Local Users and Groups")
        }
        None => "mmc",
    }
}

/// What the console has. The error is for showing it.
fn read(file: &str) -> Result<Console, String> {
    let data = std::fs::read(file).map_err(|error| {
        either!(
            format!("No se puede abrir {file}:\r\n{error}"),
            format!("{file} cannot be opened:\r\n{error}")
        )
    })?;
    // They can also be in UTF-16, and for this it is the same.
    let text: Vec<u8> = data.into_iter().filter(|&byte| byte != 0).collect();
    let text = String::from_utf8_lossy(&text).to_ascii_uppercase();
    if text.contains(SERVICES) {
        return Ok(Console::Services);
    }
    if text.contains(TASKS) {
        return Ok(Console::Tasks);
    }
    if text.contains(DEVICES) {
        return Ok(Console::Devices);
    }
    if text.contains(USERS) {
        return Ok(Console::Users);
    }
    if EVENTS.iter().any(|one| text.contains(one)) {
        return Ok(Console::Events);
    }
    Err(either!(
        format!(
            "{file} usa complementos que windrost no tiene. Solo están los servicios, las tareas \
             programadas, los eventos, los usuarios y grupos locales y el Administrador de \
             dispositivos."
        ),
        format!(
            "{file} uses snap-ins that windrost does not have. There are only the services, the \
             scheduled tasks, the events, the local users and groups and the Device Manager."
        )
    ))
}

fn main() {
    ordenes::language::follow_user();
    let (mut is_elevated, mut chosen) = (false, None);
    let program = std::env::current_exe().unwrap_or_default();
    let name = program.file_stem().unwrap_or_default();
    let mut console = match name.eq_ignore_ascii_case(VIEWER) {
        true => Console::Events,
        false => Console::Services,
    };
    for argument in std::env::args().skip(1) {
        let lower = argument.to_lowercase();
        if lower == ELEVATED {
            is_elevated = true;
        } else if let Some(name) = argument.strip_prefix(SELECT) {
            chosen = Some(name.to_owned());
        } else if lower.starts_with(CHANNEL) || lower.starts_with(LOG_FILE) {
            chosen = Some(argument[CHANNEL.len()..].to_owned());
        } else if let Some(path) = argument.strip_prefix(PROPERTIES) {
            native::start_controls();
            _ = CONSOLE.set(Console::Tasks);
            let font = native::font("Segoe UI", 12);
            if let Err(code) = task_properties::open_for(Window(0), path, font) {
                Window(0).error(&schedule::words(code));
            }
            return;
        } else if lower.starts_with("/computer") {
            return Window(0).error(either!(
                "Solo se puede administrar este equipo.",
                "Only this computer can be managed."
            ));
        } else if !argument.starts_with('/') || Path::new(&argument).exists() {
            native::start_controls();
            console = match read(&argument) {
                Ok(console) => console,
                Err(problem) => return Window(0).error(&problem),
            };
        }
    }
    let console = *CONSOLE.get_or_init(|| console);
    match (Window::find(CLASS, Some(title())), console) {
        // The one that opens it as an administrator is about to close.
        (Some(window), _) if !is_elevated => window.bring_to_front(),
        (_, Console::Services) => window::run(chosen),
        (_, Console::Tasks) => scheduler::run(chosen),
        (_, Console::Devices) => devices::run(chosen),
        (_, Console::Events) => viewer::run(chosen),
        (_, Console::Users) => users::run(chosen),
    }
}
