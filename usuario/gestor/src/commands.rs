//! The commands of the installed apps: `C:\Apps\bin` has a small program for each one, and that
//! folder is in the `PATH`. Libraries are put there too, because that is where programs look for
//! them last.

use crate::catalog::App;
use crate::shortcut::{self, Target};
use crate::store::{self, Installed};
use crate::{Result, say, system};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const LAUNCHER: &str = "lanzador.exe";

/// Programs that contain several commands: the one wanted is their first argument.
const MULTIPLE: [(&str, &str); 2] = [
    ("coreutils", shortcut::COREUTILS),
    ("diffutils", "cmp diff"),
];

fn folder() -> String {
    alloc::format!("{}\\bin", store::root())
}

/// What a command opens, if it exists.
fn current(command: &str) -> Option<Target> {
    shortcut::target(&system::read(command).ok()?)
}

fn belongs(target: &Target, app: &App) -> bool {
    let start = store::folder(app) + "\\";
    let program = target.program.as_bytes().get(..start.len());
    program.is_some_and(|program| program.eq_ignore_ascii_case(start.as_bytes()))
}

/// Whether a file of the app only repeats one of the commands the main program already contains.
/// coreutils also ships them all as separate files, and they take up ten times more.
pub fn is_repeated(app: &App, path: &str) -> bool {
    let name = path.rsplit('\\').next().unwrap_or_default();
    let inside = MULTIPLE.iter().find(|(id, _)| *id == app.id);
    let mut commands = inside.map_or("", |(_, commands)| commands).split(' ');
    commands.any(|command| {
        !command.is_empty() && alloc::format!("{command}.exe").eq_ignore_ascii_case(name)
    })
}

/// Deletes the repeated ones of an app installed before `gestor` stopped keeping them.
fn tidy(app: &App, installed: &Installed) -> Result {
    let main = &installed.program;
    let place = main.rsplit_once('\\').map_or("", |(place, _)| place);
    let mut deleted = 0;
    for name in system::files(place) {
        let path = alloc::format!("{place}\\{name}");
        if is_repeated(app, &name) && !path.eq_ignore_ascii_case(main) {
            system::delete_file(&path)?;
            deleted += 1;
        }
    }
    if deleted > 0 {
        say!("  Borradas {deleted} copias repetidas de sus órdenes");
    }
    Ok(())
}

/// The main program, those that come next to it and the commands it contains.
fn wanted(app: &App, installed: &Installed) -> Vec<(String, Target)> {
    let main = &installed.program;
    let place = main.rsplit_once('\\').map_or("", |(place, _)| place);
    let is_program = |name: &String| name.to_ascii_lowercase().ends_with(".exe");
    let programs = system::files(place).into_iter().filter(is_program);
    let mut wanted: Vec<_> = programs
        .map(|name| {
            let program = alloc::format!("{place}\\{name}");
            let argument = None;
            (name, Target { program, argument })
        })
        .collect();
    let inside = MULTIPLE.iter().find(|(id, _)| *id == app.id);
    for command in inside.map_or("", |(_, commands)| commands).split(' ') {
        if !command.is_empty() {
            let target = Target {
                program: main.clone(),
                argument: Some(command.to_string()),
            };
            wanted.push((alloc::format!("{command}.exe"), target));
        }
    }
    wanted
}

/// The path of another file in the same folder.
pub fn beside(path: &str, name: &str) -> String {
    match path.rsplit_once('\\') {
        Some((folder, _)) => alloc::format!("{folder}\\{name}"),
        None => name.to_string(),
    }
}

/// Adds the commands of an app that has just been installed or that may not have them. Those that
/// already belong to another app are respected.
pub fn publish(app: &App, installed: &Installed) -> Result {
    if app.library.is_some() {
        let folder = folder();
        system::create_folder(&folder)?;
        for (index, name) in app.libraries().enumerate() {
            let source = match index {
                0 => installed.program.clone(),
                _ => beside(&installed.program, name),
            };
            let data = system::read(&source)?;
            system::write(&alloc::format!("{folder}\\{name}"), &data)?;
        }
        return Ok(());
    }
    let Some(launcher) = system::find_beside(LAUNCHER) else {
        return Err(
            alloc::format!("falta {LAUNCHER}: las apps no se podrán llamar por su nombre").into(),
        );
    };
    let launcher = system::read(&launcher)?;
    tidy(app, installed)?;
    let folder = folder();
    system::create_folder(&folder)?;
    let mut others = Vec::new();
    for (name, target) in wanted(app, installed) {
        let path = alloc::format!("{folder}\\{name}");
        let data = shortcut::create(&launcher, &target);
        if system::exists(&path) {
            let old = system::read(&path)?;
            if old == data {
                continue;
            }
            // Those left without an app can be reused.
            let taken = |old: Target| !belongs(&old, app) && system::exists(&old.program);
            if shortcut::target(&old).is_some_and(taken) {
                others.push(name);
                continue;
            }
        }
        system::write(&path, &data)?;
    }
    if !others.is_empty() {
        say!("  Ya eran de otra app: {}", others.join(", "));
    }
    Ok(())
}

/// Removes the commands of an app.
pub fn withdraw(app: &App) -> Result {
    let folder = folder();
    if app.library.is_some() {
        for name in app.libraries() {
            let path = alloc::format!("{folder}\\{name}");
            if system::exists(&path) {
                system::delete_file(&path)?;
            }
        }
        return Ok(());
    }
    for name in system::files(&folder) {
        let path = alloc::format!("{folder}\\{name}");
        if current(&path).is_some_and(|target| belongs(&target, app)) {
            system::delete_file(&path)?;
        }
    }
    Ok(())
}
