//! Las órdenes de las apps instaladas: `C:\Apps\bin` tiene un pequeño programa por
//! cada una, y esa carpeta está en el `PATH`. También se ponen ahí las bibliotecas, porque
//! es donde los programas las buscan al final.

use crate::catalog::App;
use crate::shortcut::{self, Target};
use crate::store::{self, Installed};
use crate::{Result, say, system};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const LAUNCHER: &str = "lanzador.exe";

/// Programas que llevan dentro varias órdenes: la que se quiere es su primer argumento.
const MULTIPLE: [(&str, &str); 2] = [
    (
        "coreutils",
        "arch b2sum base32 base64 basename basenc cat cksum comm cp csplit cut date dd df \
         dir dircolors dirname du echo env expand expr factor false fmt fold head hostid \
         hostname join kill link ln ls md5sum mkdir mktemp more mv nice nl nohup nproc \
         numfmt od paste pathchk pr printenv printf ptx pwd readlink realpath rm rmdir \
         seq sha1sum sha224sum sha256sum sha384sum sha512sum shred shuf sleep sort split \
         stdbuf sum sync tac tail tee test timeout touch tr true truncate tsort tty uname \
         unexpand uniq unlink uptime vdir wc whoami yes",
    ),
    ("diffutils", "cmp diff"),
];

fn folder() -> String {
    alloc::format!("{}\\bin", store::root())
}

/// Lo que abre una orden, si existe.
fn current(command: &str) -> Option<Target> {
    shortcut::target(&system::read(command).ok()?)
}

fn belongs(target: &Target, app: &App) -> bool {
    let start = store::folder(app) + "\\";
    let program = target.program.as_bytes().get(..start.len());
    program.is_some_and(|program| program.eq_ignore_ascii_case(start.as_bytes()))
}

/// El programa principal, los que vienen a su lado y las órdenes que lleva dentro.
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

/// Pone las órdenes de una app que se acaba de instalar o que quizá no las tenga.
/// Las que ya sean de otra app se respetan.
pub fn publish(app: &App, installed: &Installed) -> Result {
    if let Some(name) = app.library {
        let folder = folder();
        system::create_folder(&folder)?;
        let data = system::read(&installed.program)?;
        return system::write(&alloc::format!("{folder}\\{name}"), &data);
    }
    let Some(launcher) = system::find_beside(LAUNCHER) else {
        return Err(
            alloc::format!("falta {LAUNCHER}: las apps no se podrán llamar por su nombre").into(),
        );
    };
    let launcher = system::read(&launcher)?;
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
            // Las que han quedado sin app se pueden aprovechar.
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

/// Quita las órdenes de una app.
pub fn withdraw(app: &App) -> Result {
    let folder = folder();
    if let Some(name) = app.library {
        let path = alloc::format!("{folder}\\{name}");
        return match system::exists(&path) {
            true => system::delete_file(&path),
            false => Ok(()),
        };
    }
    for name in system::files(&folder) {
        let path = alloc::format!("{folder}\\{name}");
        if current(&path).is_some_and(|target| belongs(&target, app)) {
            system::delete_file(&path)?;
        }
    }
    Ok(())
}
